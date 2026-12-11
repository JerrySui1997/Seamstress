//! Process-local delivery barriers used only by acceptance tests.
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

#[derive(Clone, Default)]
pub(crate) struct DeliveryGate(Arc<Mutex<Option<PendingGate>>>);

struct PendingGate {
    entered: mpsc::SyncSender<()>,
    release: mpsc::Receiver<()>,
}

pub(crate) struct GateHold {
    entered: mpsc::Receiver<()>,
    release: Option<mpsc::SyncSender<()>>,
}

impl DeliveryGate {
    pub(crate) fn arm(&self) -> GateHold {
        let (entered, waiting) = mpsc::sync_channel(1);
        let (release, held) = mpsc::sync_channel(1);
        let mut pending = self.0.lock().unwrap();
        assert!(pending.is_none(), "Delivery gate already armed");
        *pending = Some(PendingGate {
            entered,
            release: held,
        });
        GateHold {
            entered: waiting,
            release: Some(release),
        }
    }

    pub(crate) fn pause(&self) {
        let pending = self.0.lock().unwrap().take();
        if let Some(pending) = pending {
            let _ = pending.entered.send(());
            // A controller panic drops its sender. A stalled controller cannot
            // leave the owned worker permanently blocked.
            let _ = pending.release.recv_timeout(Duration::from_secs(120));
        }
    }
}

impl GateHold {
    pub(crate) fn wait_entered(&self, timeout: Duration) -> Result<(), String> {
        self.entered
            .recv_timeout(timeout)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn release(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release.try_send(());
        }
    }
}

impl Drop for GateHold {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn delivery_gate_holds_once_and_drop_releases_worker() {
        let gate = DeliveryGate::default();
        let hold = gate.arm();
        let worker_gate = gate.clone();
        let (sent, received) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            worker_gate.pause();
            sent.send(()).unwrap();
        });
        hold.wait_entered(Duration::from_secs(2)).unwrap();
        assert!(received.try_recv().is_err());
        drop(hold);
        received.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.join().unwrap();
        gate.pause();
    }

    #[test]
    fn independent_gate_does_not_delay_other_instance() {
        let first = DeliveryGate::default();
        let hold = first.arm();
        DeliveryGate::default().pause();
        assert!(hold.wait_entered(Duration::from_millis(1)).is_err());
        drop(hold);
        first.pause();
    }

    #[test]
    fn controller_panic_releases_held_delivery() {
        let gate = DeliveryGate::default();
        let worker_gate = gate.clone();
        let (done, finished) = mpsc::channel();
        let result = std::panic::catch_unwind(|| {
            let hold = gate.arm();
            std::thread::spawn(move || {
                worker_gate.pause();
                done.send(()).unwrap();
            });
            hold.wait_entered(Duration::from_secs(2)).unwrap();
            panic!("Controller fixture failure");
        });
        assert!(result.is_err());
        finished.recv_timeout(Duration::from_secs(2)).unwrap();
    }
}
