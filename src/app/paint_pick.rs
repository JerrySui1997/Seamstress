//! Bounded cancellable CPU picking. Only the editor owner commits its result.
use super::paint_input::Sample;
use crate::asset::{
    SurfaceSample,
    mesh::SurfacePoint,
    render::{PickSnapshot, ViewSettings},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct Request {
    pub snapshot: Arc<PickSnapshot>,
    pub pixels: Vec<Sample>,
    pub material: u32,
    pub size: [u32; 2],
    pub settings: ViewSettings,
}
pub(super) struct Output {
    pub samples: Vec<SurfaceSample>,
    pub picked: Option<SurfacePoint>,
}
pub(super) struct Completion {
    pub id: u64,
    pub result: Result<Output, String>,
}
pub(super) fn process_request(request: Request, cancel: &AtomicBool) -> Result<Output, String> {
    map_samples(
        &request.pixels,
        request.material,
        false,
        |pixel| {
            request
                .snapshot
                .pick_cancellable(pixel, request.size, &request.settings, &|| {
                    cancel.load(Ordering::Relaxed)
                })
        },
        || cancel.load(Ordering::Relaxed),
    )
}
pub(super) fn map_samples(
    pixels: &[Sample],
    material: u32,
    has_points: bool,
    mut pick: impl FnMut([f32; 2]) -> Result<Option<SurfacePoint>, String>,
    cancel: impl Fn() -> bool,
) -> Result<Output, String> {
    let mut output = Output {
        samples: Vec::new(),
        picked: None,
    };
    for sample in pixels {
        if cancel() {
            return Err("Surface picking cancelled".into());
        }
        match pick([sample.position.x,sample.position.y])? {
            Some(hit) if hit.material==material => {
                let point=SurfaceSample {triangle:hit.triangle,barycentric:hit.barycentric,pressure:sample.pressure};
                if output.samples.last()!=Some(&point) {output.samples.push(point);}
                if output.picked.is_none() {output.picked=Some(hit);}
            }
            None if !has_points && output.samples.is_empty()=>{},
            _=>return Err("Stroke cancelled after leaving its surface or texture set. Start a new stroke on the selected surface.".into()),
        }
    }
    Ok(output)
}

struct Packet {
    id: u64,
    request: Request,
    cancel: Arc<AtomicBool>,
}
struct InFlight {
    id: u64,
    cancel: Arc<AtomicBool>,
    snapshot: Arc<PickSnapshot>,
    points: usize,
}
pub(super) struct PickWorker {
    requests: std::sync::mpsc::SyncSender<Packet>,
    results: std::sync::mpsc::Receiver<Completion>,
    in_flight: Option<InFlight>,
    next_id: u64,
}
impl PickWorker {
    pub(super) fn spawn(
        mut process: impl FnMut(Request, &AtomicBool) -> Result<Output, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (requests, inbox) = std::sync::mpsc::sync_channel::<Packet>(1);
        let (outbox, results) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("native-paint-pick".into())
            .spawn(move || {
                while let Ok(packet) = inbox.recv() {
                    let result = process(packet.request, &packet.cancel);
                    let result = if packet.cancel.load(Ordering::Relaxed) {
                        Err("Surface picking cancelled".into())
                    } else {
                        result
                    };
                    if outbox
                        .send(Completion {
                            id: packet.id,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|error| format!("Could not start surface picking worker: {error}"))?;
        Ok(Self {
            requests,
            results,
            in_flight: None,
            next_id: 0,
        })
    }
    #[cfg(not(test))]
    pub fn new() -> Result<Self, String> {
        Self::spawn(process_request)
    }
    #[cfg(test)]
    pub(super) fn new_with_gate(gate: crate::acceptance::DeliveryGate) -> Result<Self, String> {
        Self::spawn(move |request, cancel| {
            let result = process_request(request, cancel);
            gate.pause();
            result
        })
    }
    pub fn start(&mut self, request: Request) -> Result<u64, String> {
        if self.busy() {
            return Err("Surface picking worker is busy".into());
        }
        if request.pixels.is_empty() || request.pixels.len() > 100_000 {
            return Err("Surface picking requires 1–100000 samples".into());
        }
        let id = self
            .next_id
            .checked_add(1)
            .ok_or("Surface picking identity limit reached")?;
        let cancel = Arc::new(AtomicBool::new(false));
        let lease = InFlight {
            id,
            cancel: cancel.clone(),
            snapshot: request.snapshot.clone(),
            points: request.pixels.len(),
        };
        self.requests
            .try_send(Packet {
                id,
                request,
                cancel,
            })
            .map_err(|error| format!("Could not queue surface picking: {error}"))?;
        self.in_flight = Some(lease);
        self.next_id = id;
        Ok(id)
    }
    pub fn poll(&mut self) -> Option<Completion> {
        match self.results.try_recv() {
            Ok(completion) => {
                if self
                    .in_flight
                    .as_ref()
                    .is_some_and(|active| active.id == completion.id)
                {
                    self.in_flight = None;
                    Some(completion)
                } else {
                    None
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.in_flight.take().map(|active| Completion {
                    id: active.id,
                    result: Err("Surface picking worker stopped".into()),
                })
            }
        }
    }
    pub fn busy(&self) -> bool {
        self.in_flight.is_some()
    }
    pub fn cancel(&mut self) {
        if let Some(active) = &self.in_flight {
            active.cancel.store(true, Ordering::Relaxed);
        }
    }
    pub fn point_count(&self) -> usize {
        self.in_flight.as_ref().map_or(0, |active| active.points)
    }
    pub fn opacity_leases(&self) -> Vec<(usize, u64)> {
        self.in_flight
            .as_ref()
            .map_or_else(Vec::new, |active| active.snapshot.opacity_leases())
    }
}
impl Drop for PickWorker {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mapping_preserves_force_and_gaps_and_cancellation_are_not_partial_success() {
        let pixels = vec![
            Sample {
                position: eframe::egui::pos2(10., 20.),
                pressure: 0.2,
            },
            Sample {
                position: eframe::egui::pos2(30., 20.),
                pressure: 0.8,
            },
        ];
        let hit = |pixel: [f32; 2]| {
            Ok(Some(SurfacePoint {
                mesh_hash: "mesh".into(),
                triangle: 0,
                barycentric: [1., 0., 0.],
                position: [0.; 3],
                normal: [0., 0., 1.],
                uv: pixel,
                material: 2,
                part: 0,
            }))
        };
        let output = map_samples(&pixels, 2, false, hit, || false).unwrap();
        assert_eq!(
            output
                .samples
                .iter()
                .map(|point| point.pressure)
                .collect::<Vec<_>>(),
            vec![0.2, 0.8]
        );
        assert_eq!(output.picked.unwrap().uv, [10., 20.]);
        assert!(
            map_samples(
                &pixels,
                2,
                false,
                |pixel| if pixel[0] == 10. {
                    hit(pixel)
                } else {
                    Ok(None)
                },
                || false
            )
            .is_err()
        );
        assert!(map_samples(&pixels, 2, false, hit, || true).is_err());
    }
    fn request() -> Request {
        let mesh = crate::asset::mesh::from_obj(
            b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt .5 1\nf 1/1 2/2 3/3\n",
            "worker",
        )
        .unwrap();
        let project = crate::asset::AssetProject::new(mesh, [8, 8]).unwrap();
        let maps = crate::asset::runtime::MaterialMaps::from([(
            1,
            Arc::new(crate::asset::evaluator::EvaluatedSet {
                texture_set_id: 1,
                resolution: [8, 8],
                maps: std::collections::BTreeMap::from([(
                    crate::asset::Channel::Opacity,
                    Arc::new(crate::pixels::Pixels::new(8, 8, 4, vec![1.; 256]).unwrap()),
                )]),
            }),
        )]);
        Request {
            snapshot: PickSnapshot::from_scene(&project, &maps, false, 0).unwrap(),
            pixels: vec![
                Sample {
                    position: eframe::egui::pos2(50., 50.),
                    pressure: 0.2,
                },
                Sample {
                    position: eframe::egui::pos2(50., 50.),
                    pressure: 0.8,
                },
            ],
            material: 0,
            size: [100, 100],
            settings: ViewSettings::framed(&project.mesh),
        }
    }
    #[test]
    fn worker_submit_and_cancel_do_not_wait_and_lease_survives_until_retirement() {
        let (release, gate) = std::sync::mpsc::channel();
        let (started, waiting) = std::sync::mpsc::channel();
        let mut worker = PickWorker::spawn(move |_, cancel| {
            started.send(()).unwrap();
            gate.recv_timeout(std::time::Duration::from_secs(2))
                .map_err(|_| "gate timed out".to_string())?;
            if cancel.load(Ordering::Relaxed) {
                Err("Surface picking cancelled".into())
            } else {
                Ok(Output {
                    samples: vec![],
                    picked: None,
                })
            }
        })
        .unwrap();
        let id = worker.start(request()).unwrap();
        assert!(worker.busy());
        waiting
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert!(worker.poll().is_none());
        assert_eq!(worker.point_count(), 2);
        assert_eq!(
            worker
                .opacity_leases()
                .iter()
                .map(|(_, bytes)| bytes)
                .sum::<u64>(),
            1024
        );
        assert!(
            worker.start(request()).is_err(),
            "one in-flight request is the hard bound"
        );
        worker.cancel();
        assert!(worker.busy());
        assert_eq!(worker.point_count(), 2);
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let completion = loop {
            if let Some(result) = worker.poll() {
                break result;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert_eq!(completion.id, id);
        assert!(completion.result.is_err());
        assert!(!worker.busy() && worker.opacity_leases().is_empty());
    }
    #[test]
    fn dropping_worker_cancels_without_joining_a_blocked_processor() {
        let (release, gate) = std::sync::mpsc::channel();
        let (started, waiting) = std::sync::mpsc::channel();
        let done = Arc::new(AtomicBool::new(false));
        let finished = done.clone();
        let mut worker = PickWorker::spawn(move |_, _| {
            started.send(()).unwrap();
            let _ = gate.recv_timeout(std::time::Duration::from_secs(2));
            finished.store(true, Ordering::Relaxed);
            Ok(Output {
                samples: vec![],
                picked: None,
            })
        })
        .unwrap();
        worker.start(request()).unwrap();
        waiting
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        drop(worker);
        assert!(
            !done.load(Ordering::Relaxed),
            "drop must not join the processor"
        );
        release.send(()).unwrap();
    }
}
