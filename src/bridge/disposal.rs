//! Intrusive retirement nodes are allocated before ownership crosses to an owner.
//! Reply nodes retain their preparation permits. Incoming nodes retain their
//! transport connection slot until destruction acknowledges completion.
use super::reply::Body;
use serde_json::Value;
use std::sync::{
    Arc, Condvar, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[derive(Default)]
enum Item {
    #[default]
    Empty,
    Reply(Body),
    Params(Value),
}
#[derive(Default)]
struct Node {
    item: Item,
    next: Option<Box<Node>>,
    complete: Option<Arc<AtomicBool>>,
    #[cfg(test)]
    gate: Option<crate::acceptance::DeliveryGate>,
}
#[derive(Default)]
struct Queue {
    head: Mutex<Option<Box<Node>>>,
    wake: Condvar,
    pending: AtomicUsize,
}
static QUEUE: OnceLock<Result<Arc<Queue>, String>> = OnceLock::new();
fn queue() -> Result<&'static Arc<Queue>, String> {
    QUEUE
        .get_or_init(|| {
            let queue = Arc::new(Queue::default());
            let worker = queue.clone();
            std::thread::Builder::new()
                .name("prepared-disposal".into())
                .spawn(move || {
                    loop {
                        let mut head = worker
                            .head
                            .lock()
                            .unwrap_or_else(|error| error.into_inner());
                        while head.is_none() {
                            head = worker
                                .wake
                                .wait(head)
                                .unwrap_or_else(|error| error.into_inner());
                        }
                        let mut pending = head.take();
                        drop(head);
                        while let Some(mut node) = pending {
                            pending = node.next.take();
                            #[cfg(test)]
                            if let Some(gate) = node.gate.take() {
                                gate.pause();
                            }
                            // Release the recursive payload before its completion signal.
                            let capacity = match std::mem::take(&mut node.item) {
                                Item::Reply(body) => body.destroy(),
                                Item::Params(params) => {
                                    drop(params);
                                    None
                                }
                                Item::Empty => None,
                            };
                            let complete = node.complete.take();
                            drop(node);
                            drop(capacity);
                            if let Some(complete) = complete {
                                complete.store(true, Ordering::Release);
                            }
                            worker.pending.fetch_sub(1, Ordering::AcqRel);
                        }
                    }
                })
                .map_err(|error| format!("Cannot start prepared disposal: {error}"))?;
            Ok(queue)
        })
        .as_ref()
        .map_err(Clone::clone)
}
fn enqueue(mut node: Box<Node>) {
    let queue = queue().expect("A retirement ticket already initialized its worker");
    queue.pending.fetch_add(1, Ordering::AcqRel);
    let mut head = queue.head.lock().unwrap_or_else(|error| error.into_inner());
    node.next = head.take();
    *head = Some(node);
    drop(head);
    queue.wake.notify_one();
}
pub(crate) struct Ticket(Option<Box<Node>>);
impl Ticket {
    pub(crate) fn new() -> Result<Self, String> {
        queue()?;
        Ok(Self(Some(Box::new(Node::default()))))
    }
    pub(crate) fn incoming() -> Result<(Self, Completion), String> {
        let mut ticket = Self::new()?;
        let complete = Arc::new(AtomicBool::new(false));
        ticket.0.as_mut().unwrap().complete = Some(complete.clone());
        Ok((ticket, Completion(complete)))
    }
    #[cfg(test)]
    pub(crate) fn held(gate: crate::acceptance::DeliveryGate) -> Result<Self, String> {
        let mut ticket = Self::new()?;
        ticket.0.as_mut().unwrap().gate = Some(gate);
        Ok(ticket)
    }
    pub(crate) fn bytes() -> usize {
        std::mem::size_of::<Node>()
    }
    pub(super) fn reply(mut self, body: Body) {
        let mut node = self.0.take().unwrap();
        node.item = Item::Reply(body);
        enqueue(node);
    }
    pub(crate) fn params(mut self, params: Value) {
        let mut node = self.0.take().unwrap();
        node.item = Item::Params(params);
        enqueue(node);
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some(node) = self.0.take()
            && node.complete.is_some()
        {
            // Incoming tickets acknowledge disposal to their transport. An
            // unused response ticket contains no recursive payload and is
            // reclaimed directly before its producer releases the permit.
            enqueue(node);
        }
    }
}
pub(crate) struct Completion(Arc<AtomicBool>);
impl Completion {
    pub(crate) fn wait(self) {
        while !self.0.load(Ordering::Acquire) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}
/// A failed thread spawn also sends the still-owned JSON to its prepaid node.
pub(crate) struct WorkerParams {
    pub value: Value,
    pub ticket: Option<Ticket>,
}
impl WorkerParams {
    pub(crate) fn into_value(mut self) -> Value {
        std::mem::take(&mut self.value)
    }
}
impl Drop for WorkerParams {
    fn drop(&mut self) {
        if let Some(ticket) = self.ticket.take() {
            ticket.params(std::mem::take(&mut self.value));
        }
    }
}

pub(crate) struct Drain;
impl Drop for Drain {
    fn drop(&mut self) {
        drain();
    }
}
pub(crate) fn drain() {
    if let Some(Ok(queue)) = QUEUE.get() {
        while queue.pending.load(Ordering::Acquire) != 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_response_ticket_is_reclaimed_without_queueing_uncharged_nodes() {
        let gate = crate::acceptance::DeliveryGate::default();
        let mut held = gate.arm();
        Ticket::held(gate).unwrap().params(Value::Null);
        held.wait_entered(std::time::Duration::from_secs(3))
            .unwrap();
        let queue = queue().unwrap();
        let before = queue.pending.load(Ordering::Acquire);
        for _ in 0..128 {
            drop(Ticket::new().unwrap());
        }
        let after = queue.pending.load(Ordering::Acquire);
        held.release();
        drain();
        assert_eq!(
            after, before,
            "Unused response tickets escaped their released permits into the queue"
        );
    }
}
