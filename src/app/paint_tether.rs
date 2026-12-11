//! Native coordinate adapter for worker-produced stabilization previews.
use super::paint_input::{Action, Origin, Sample};
use crate::asset::stabilization::{
    InputPoint, LazyMouseSettings, StabilizationAlgorithm, StabilizationIntent,
    preview::PreviewWorker,
};
use eframe::egui::{Pos2, Rect};

#[derive(Clone, Copy)]
pub(super) enum Space {
    Uv([u32; 2]),
    Screen([u32; 2]),
}
impl Space {
    fn dimensions(self) -> [f64; 2] {
        match self {
            Self::Uv(size) | Self::Screen(size) => size.map(f64::from),
        }
    }
    fn point(self, sample: Sample, rect: Rect) -> InputPoint {
        let mut position = [
            (sample.position.x - rect.left()) / rect.width(),
            (sample.position.y - rect.top()) / rect.height(),
        ];
        match self {
            Self::Uv(_) => position[1] = 1. - position[1],
            Self::Screen(size) => {
                position[0] *= size[0] as f32;
                position[1] *= size[1] as f32;
            }
        }
        InputPoint {
            position,
            pressure: sample.pressure,
        }
    }
    fn screen(self, metric: [f64; 2], rect: Rect) -> Pos2 {
        let size = self.dimensions();
        let x = (metric[0] / size[0]) as f32;
        let y = (metric[1] / size[1]) as f32;
        let y = match self {
            Self::Uv(_) => 1. - y,
            Self::Screen(_) => y,
        };
        Pos2::new(
            rect.left() + x * rect.width(),
            rect.top() + y * rect.height(),
        )
    }
}
struct Gesture {
    id: u64,
    origin: Origin,
    rect: Rect,
    space: Space,
    cursor: Pos2,
    follower: Option<Pos2>,
}
#[derive(Default)]
pub(super) struct Tether {
    budget: Option<crate::asset::stabilization::control::ScratchBudget>,
    worker: Option<PreviewWorker>,
    next_id: u64,
    active: Option<Gesture>,
    reserved_ids: std::collections::VecDeque<u64>,
}
impl Tether {
    pub fn bind_budget(&mut self, budget: crate::asset::stabilization::control::ScratchBudget) {
        if self.budget.is_none() {
            self.budget = Some(budget);
        }
    }
    pub fn cancel(&mut self) {
        self.reserved_ids.clear();
        self.cancel_active();
    }
    fn cancel_active(&mut self) {
        if let Some(active) = self.active.take()
            && let Some(worker) = &self.worker
        {
            worker.cancel(active.id);
        }
    }
    pub fn reserve_id(&mut self, id: u64) -> Result<(), String> {
        if id <= self.next_id || self.reserved_ids.len() >= 64 {
            return Err(
                "Preview gesture identity or queue capacity exhausted. Start a new stroke.".into(),
            );
        }
        self.next_id = id;
        self.reserved_ids.push_back(id);
        Ok(())
    }
    pub fn cancel_native(&mut self) {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.origin == Origin::Native)
        {
            self.cancel();
        }
    }
    fn flush(&self, points: &mut Vec<InputPoint>) -> Result<(), String> {
        if !points.is_empty()
            && let Some(active) = &self.active
            && let Some(worker) = &self.worker
        {
            worker.push(active.id, std::mem::take(points))?;
        }
        points.clear();
        Ok(())
    }
    pub fn update(
        &mut self,
        actions: &[Action],
        intent: StabilizationIntent,
        rect: Rect,
        space: Space,
    ) -> Result<Option<[Pos2; 2]>, String> {
        let result = self.update_inner(actions, intent, rect, space);
        if result.is_err() {
            self.cancel();
        }
        result
    }
    fn update_inner(
        &mut self,
        actions: &[Action],
        intent: StabilizationIntent,
        rect: Rect,
        space: Space,
    ) -> Result<Option<[Pos2; 2]>, String> {
        let mut points = Vec::new();
        for &action in actions {
            match action {
                Action::Begin(sample, origin) => {
                    self.flush(&mut points)?;
                    self.cancel_active();
                    if !intent.enabled {
                        continue;
                    }
                    let id = if let Some(id) = self.reserved_ids.pop_front() {
                        id
                    } else {
                        self.next_id
                            .checked_add(1)
                            .ok_or("Preview gesture limit reached. Save and restart.")?
                    };
                    self.next_id = id;
                    let (distance, scale) = match space {
                        Space::Uv(_) => (intent.uv_distance, space.dimensions()),
                        Space::Screen(_) => (intent.screen_distance, [1., 1.]),
                    };
                    let worker = self.worker.get_or_insert_with(|| {
                        PreviewWorker::with_budget(self.budget.clone().unwrap_or_default())
                    });
                    worker.begin(
                        id,
                        LazyMouseSettings {
                            algorithm: StabilizationAlgorithm::LazyMouseV1,
                            distance,
                            finish: intent.finish,
                        },
                        scale,
                    )?;
                    self.active = Some(Gesture {
                        id,
                        origin,
                        rect,
                        space,
                        cursor: sample.position,
                        follower: None,
                    });
                    points.push(space.point(sample, rect));
                }
                Action::Sample(sample) => {
                    if let Some(active) = &mut self.active {
                        active.cursor = sample.position;
                        points.push(active.space.point(sample, active.rect));
                    }
                }
                Action::End => {
                    self.flush(&mut points)?;
                    if let Some(active) = &self.active
                        && let Some(worker) = &self.worker
                    {
                        worker.end(active.id)?;
                    }
                }
                Action::Cancel => {
                    points.clear();
                    self.cancel();
                }
                Action::CancelNative => {
                    if self
                        .active
                        .as_ref()
                        .is_some_and(|active| active.origin == Origin::Native)
                    {
                        points.clear();
                    }
                    self.cancel_native();
                }
            }
        }
        self.flush(&mut points)?;
        if let Some(worker) = &self.worker
            && let Some(update) = worker.poll()
            && let Some(active) = &mut self.active
            && update.gesture_id == active.id
        {
            if let Some(point) = update.result? {
                active.follower = Some(active.space.screen(point.position, active.rect));
            }
            if update.finished {
                self.active = None;
            }
        }
        Ok(self
            .active
            .as_ref()
            .and_then(|active| active.follower.map(|point| [point, active.cursor])))
    }
    pub fn active(&self) -> bool {
        self.active.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn captured_coordinate_adapters_preserve_uv_orientation_and_rounded_screen_scale() {
        let rect = Rect::from_min_max(Pos2::new(10., 20.), Pos2::new(210., 120.));
        let sample = Sample {
            position: Pos2::new(60., 95.),
            pressure: 0.3,
        };
        assert_eq!(
            Space::Uv([80, 40]).point(sample, rect),
            InputPoint {
                position: [0.25, 0.25],
                pressure: 0.3
            }
        );
        assert_eq!(
            Space::Screen([202, 102]).point(sample, rect),
            InputPoint {
                position: [50.5, 76.5],
                pressure: 0.3
            }
        );
        assert_eq!(
            Space::Uv([80, 40]).screen([20., 10.], rect),
            sample.position
        );
        assert_eq!(
            Space::Screen([202, 102]).screen([50.5, 76.5], rect),
            sample.position
        );
    }

    #[test]
    fn off_creates_no_worker_and_checked_identity_rejects_exhaustion() {
        let mut tether = Tether::default();
        let rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(100., 100.));
        let begin = Action::Begin(
            Sample {
                position: Pos2::new(10., 10.),
                pressure: 1.,
            },
            Origin::Injected,
        );
        assert!(
            tether
                .update(
                    &[begin],
                    Default::default(),
                    rect,
                    Space::Screen([100, 100])
                )
                .unwrap()
                .is_none()
        );
        assert!(tether.worker.is_none());
        assert_eq!(tether.next_id, 0);
        tether.next_id = u64::MAX;
        let intent = StabilizationIntent {
            enabled: true,
            ..Default::default()
        };
        assert!(
            tether
                .update(&[begin], intent, rect, Space::Screen([100, 100]))
                .is_err()
        );
        assert!(tether.worker.is_none());
        assert!(!tether.active());
    }

    #[test]
    fn worker_tether_batches_share_follower_and_keep_injected_origin_on_focus_cancel() {
        let rect = Rect::from_min_max(Pos2::new(10., 20.), Pos2::new(210., 120.));
        let space = Space::Uv([80, 40]);
        let intent = StabilizationIntent {
            enabled: true,
            uv_distance: 2.,
            ..Default::default()
        };
        let point = |x| Sample {
            position: Pos2::new(x, 70.),
            pressure: 0.7,
        };
        let begin = Action::Begin(point(35.), Origin::Injected);
        let middle = Action::Sample(point(110.));
        let end = Action::Sample(point(185.));
        for split in [false, true] {
            let mut tether = Tether::default();
            if split {
                tether
                    .update(&[begin, middle], intent, rect, space)
                    .unwrap();
                tether.update(&[end], intent, rect, space).unwrap();
            } else {
                tether
                    .update(&[begin, middle, end], intent, rect, space)
                    .unwrap();
            }
            // Source x70 reference texels, trailing2 -> x68 -> logical x180.
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                if let Some([follower, cursor]) = tether.update(&[], intent, rect, space).unwrap()
                    && (follower.x - 180.).abs() < 0.0001
                {
                    assert_eq!(follower.y, 70.);
                    assert_eq!(cursor, point(185.).position);
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "Worker did not return the independent follower endpoint"
                );
                std::thread::yield_now();
            }
            tether.cancel_native();
            assert!(tether.active());
            tether.cancel();
            assert!(!tether.active());
            assert!(tether.update(&[], intent, rect, space).unwrap().is_none());
        }
    }
}
