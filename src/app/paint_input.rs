//! Transient ordered paint input. Authored stroke data stays in the asset model.
use eframe::egui::{self, Pos2, Rect};

pub(super) const MAX_FRAME_EVENTS: usize = 4096;
pub(super) const MAX_STROKE_SAMPLES: usize = 100_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Origin {
    #[default]
    Native,
    Injected,
}

/// Captured before egui processing loses the native/injected queue boundary.
/// A consumed frame remains a tombstone until the next raw hook, including
/// repeated egui passes. Untagged input never acquires injected privileges.
pub(super) struct Frame {
    viewport: egui::ViewportId,
    events: Option<Vec<(Origin, egui::Event)>>,
    overflow: bool,
}

impl Frame {
    pub(super) fn released_pointer_origin(&self, position: Pos2) -> Option<Origin> {
        let mut matched = None;
        for (origin, event) in self.events.as_ref()? {
            let released = match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } => *pos == position,
                egui::Event::Touch {
                    pos,
                    phase: egui::TouchPhase::End,
                    ..
                } => *pos == position,
                _ => false,
            };
            if released {
                if *origin == Origin::Native {
                    return Some(Origin::Native);
                }
                matched = Some(*origin);
            }
        }
        matched
    }
    pub fn pending(&self) -> bool {
        self.overflow
            || self
                .events
                .as_ref()
                .is_some_and(|events| !events.is_empty())
    }
    pub fn capture(input: &egui::RawInput, native_count: usize) -> Self {
        let overflow = input.events.len() > MAX_FRAME_EVENTS;
        Self {
            viewport: input.viewport_id,
            events: Some(if overflow {
                vec![]
            } else {
                input
                    .events
                    .iter()
                    .enumerate()
                    .filter(|(_, event)| {
                        // Only retain paint-relevant events; in particular do not
                        // copy text, dropped files or screenshot payloads.
                        matches!(
                            event,
                            egui::Event::Touch { .. }
                                | egui::Event::PointerButton { .. }
                                | egui::Event::PointerMoved(_)
                                | egui::Event::PointerGone
                                | egui::Event::WindowFocused(_)
                                | egui::Event::Key {
                                    key: egui::Key::Escape,
                                    ..
                                }
                        )
                    })
                    .map(|(index, event)| {
                        (
                            if index < native_count {
                                Origin::Native
                            } else {
                                Origin::Injected
                            },
                            event.clone(),
                        )
                    })
                    .collect()
            }),
            overflow,
        }
    }
    pub fn discard(&mut self) {
        self.events = None;
        self.overflow = false;
    }
    pub fn take(&mut self, viewport: egui::ViewportId) -> (Vec<(Origin, egui::Event)>, bool) {
        if viewport != self.viewport {
            return (vec![], false);
        }
        (
            self.events.take().unwrap_or_default(),
            std::mem::take(&mut self.overflow),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    pub position: Pos2,
    pub pressure: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Begin(Sample, Origin),
    Sample(Sample),
    End,
    Cancel,
    CancelNative,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Mouse(Origin),
    Contact(Origin, egui::TouchDeviceId, egui::TouchId),
}
impl Source {
    fn origin(self) -> Origin {
        match self {
            Self::Mouse(origin) | Self::Contact(origin, ..) => origin,
        }
    }
}

#[derive(Default)]
pub(super) struct PaintInput {
    owner: Option<Source>,
    contacts: Vec<Source>,
    binding: Option<(egui::ViewportId, Rect)>,
    pixels_per_point: f32,
    last: Option<Sample>,
    count: usize,
    blocked_samples: Vec<Pos2>,
}

impl PaintInput {
    pub fn set_pixel_density(&mut self, pixels_per_point: f32) -> bool {
        let changed = self.owner.is_some() && self.pixels_per_point != pixels_per_point;
        self.pixels_per_point = pixels_per_point;
        if changed {
            self.cancel();
        }
        changed
    }

    pub fn set_blocked_samples(&mut self, samples: Vec<Pos2>) {
        self.blocked_samples = samples;
    }
    pub fn cancel(&mut self) {
        self.owner = None;
        self.binding = None;
        self.last = None;
        self.count = 0;
    }

    pub fn cancel_native(&mut self) -> bool {
        let cancelled = self
            .owner
            .is_some_and(|source| source.origin() == Origin::Native);
        if cancelled {
            self.cancel();
        }
        self.contacts
            .retain(|source| source.origin() != Origin::Native);
        cancelled
    }

    fn abort(&mut self, actions: &mut Vec<Action>) {
        self.cancel();
        actions.push(Action::Cancel);
    }

    fn append(&mut self, sample: Sample, actions: &mut Vec<Action>) {
        if self.last == Some(sample) {
            return;
        }
        if self.count == MAX_STROKE_SAMPLES {
            self.abort(actions);
        } else {
            self.count += 1;
            self.last = Some(sample);
            actions.push(Action::Sample(sample));
        }
    }

    fn begin(
        &mut self,
        source: Source,
        sample: Sample,
        binding: (egui::ViewportId, Rect),
        actions: &mut Vec<Action>,
    ) {
        self.owner = Some(source);
        self.binding = Some(binding);
        self.last = Some(sample);
        self.count = 1;
        actions.push(Action::Begin(sample, source.origin()));
    }
    #[cfg(test)]
    pub fn frame(
        &mut self,
        viewport: egui::ViewportId,
        events: &[egui::Event],
        focused: bool,
        rect: Rect,
        enabled: bool,
    ) -> Vec<Action> {
        if events.len() > MAX_FRAME_EVENTS {
            return self.tagged_frame(viewport, &[], true, focused, rect, enabled);
        }
        let tagged: Vec<_> = events
            .iter()
            .cloned()
            .map(|event| (Origin::Native, event))
            .collect();
        self.tagged_frame(viewport, &tagged, false, focused, rect, enabled)
    }

    pub fn tagged_frame(
        &mut self,
        viewport: egui::ViewportId,
        events: &[(Origin, egui::Event)],
        overflow: bool,
        focused: bool,
        rect: Rect,
        enabled: bool,
    ) -> Vec<Action> {
        use egui::{Event, TouchPhase};
        let mut actions = Vec::new();
        if overflow || events.len() > MAX_FRAME_EVENTS {
            self.abort(&mut actions);
            self.contacts.clear();
            return actions;
        }
        if !focused && self.cancel_native() {
            actions.push(Action::CancelNative);
        }
        if self.owner.is_some() && (!enabled || self.binding != Some((viewport, rect))) {
            self.abort(&mut actions);
        }
        // egui-winit reports Touch plus mouse emulation. Never author both.
        let mut contact_frame = [false; 2];
        for (origin, event) in events {
            if matches!(event, Event::Touch { .. }) {
                contact_frame[*origin as usize] = true;
            }
        }
        let mut native_focused = focused;
        let mut native_ended = false;
        for (origin, event) in events {
            let origin = *origin;
            if origin == Origin::Native && matches!(event, Event::WindowFocused(false)) {
                native_focused = false;
                self.cancel_native();
                actions.push(Action::CancelNative);
            }
            if origin == Origin::Native
                && !native_focused
                && !matches!(
                    event,
                    Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        ..
                    }
                )
            {
                continue;
            }
            match *event {
                Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos,
                    force,
                } => {
                    let source = Source::Contact(origin, device_id, id);
                    let valid = pos.x.is_finite()
                        && pos.y.is_finite()
                        && !self.blocked_samples.contains(&pos)
                        && force.is_none_or(|p| p.is_finite() && (0. ..=1.).contains(&p));
                    match phase {
                        TouchPhase::Start => {
                            let was_empty =
                                !self.contacts.iter().any(|item| item.origin() == origin);
                            if self.contacts.contains(&source) {
                                if self.owner == Some(source) {
                                    self.abort(&mut actions);
                                }
                                continue;
                            }
                            if self.contacts.len() >= 64 {
                                self.abort(&mut actions);
                                continue;
                            }
                            self.contacts.push(source);
                            let mouse_owned = self.owner == Some(Source::Mouse(origin));
                            if mouse_owned {
                                self.abort(&mut actions);
                            }
                            if was_empty
                                && !mouse_owned
                                && self.owner.is_none()
                                && enabled
                                && valid
                                && rect.contains(pos)
                            {
                                self.begin(
                                    source,
                                    Sample {
                                        position: pos,
                                        pressure: force.unwrap_or(1.),
                                    },
                                    (viewport, rect),
                                    &mut actions,
                                );
                                if origin == Origin::Native {
                                    native_ended = false;
                                }
                            }
                        }
                        TouchPhase::Move | TouchPhase::End => {
                            if self.owner == Some(source) {
                                if !valid || !rect.contains(pos) {
                                    self.abort(&mut actions);
                                } else {
                                    let pressure = force
                                        .unwrap_or(self.last.map_or(1., |sample| sample.pressure));
                                    self.append(
                                        Sample {
                                            position: pos,
                                            pressure,
                                        },
                                        &mut actions,
                                    );
                                    if phase == TouchPhase::End && self.owner.is_some() {
                                        self.cancel();
                                        actions.push(Action::End);
                                        native_ended |= origin == Origin::Native;
                                    }
                                }
                            }
                            if phase == TouchPhase::End {
                                self.contacts.retain(|item| *item != source);
                            }
                        }
                        TouchPhase::Cancel => {
                            if self.owner == Some(source) {
                                self.abort(&mut actions);
                            }
                            self.contacts.retain(|item| *item != source);
                        }
                    }
                }
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    ..
                } if !contact_frame[origin as usize]
                    && !self.contacts.iter().any(|item| item.origin() == origin) =>
                {
                    if self.owner.is_some_and(|source| source.origin() != origin) {
                        continue;
                    }
                    let valid = pos.x.is_finite()
                        && pos.y.is_finite()
                        && rect.contains(pos)
                        && !self.blocked_samples.contains(&pos);
                    if pressed {
                        if self.owner.is_some() {
                            self.abort(&mut actions);
                        }
                        if enabled && valid {
                            self.begin(
                                Source::Mouse(origin),
                                Sample {
                                    position: pos,
                                    pressure: 1.,
                                },
                                (viewport, rect),
                                &mut actions,
                            );
                            if origin == Origin::Native {
                                native_ended = false;
                            }
                        }
                    } else if self.owner == Some(Source::Mouse(origin)) {
                        if valid {
                            self.append(
                                Sample {
                                    position: pos,
                                    pressure: 1.,
                                },
                                &mut actions,
                            );
                            if self.owner.is_some() {
                                self.cancel();
                                actions.push(Action::End);
                                native_ended |= origin == Origin::Native;
                            }
                        } else {
                            self.abort(&mut actions);
                        }
                    }
                }
                Event::PointerMoved(pos)
                    if !contact_frame[origin as usize]
                        && !self.contacts.iter().any(|item| item.origin() == origin)
                        && self.owner == Some(Source::Mouse(origin)) =>
                {
                    if pos.x.is_finite()
                        && pos.y.is_finite()
                        && rect.contains(pos)
                        && !self.blocked_samples.contains(&pos)
                    {
                        self.append(
                            Sample {
                                position: pos,
                                pressure: 1.,
                            },
                            &mut actions,
                        );
                    } else {
                        self.abort(&mut actions);
                    }
                }
                Event::PointerGone if origin == Origin::Native => {
                    if !native_ended {
                        self.cancel_native();
                        actions.push(Action::CancelNative);
                        // An unexplained disappearance also invalidates queued
                        // native work after its owner released in an earlier
                        // frame. Native release tails cannot rebegin here.
                        native_focused = false;
                    }
                }
                Event::PointerGone
                    if self.owner.is_some_and(|source| source.origin() == origin) =>
                {
                    self.abort(&mut actions);
                }
                Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                } => self.abort(&mut actions),
                _ => {}
            }
        }
        if actions.contains(&Action::Cancel) {
            self.cancel();
            vec![Action::Cancel]
        } else {
            actions
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn polygon_apply_release_origin_preserves_native_and_injected_provenance() {
        let position = egui::pos2(10., 20.);
        let release = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        for origin in [Origin::Native, Origin::Injected] {
            let frame = Frame {
                viewport: egui::ViewportId::ROOT,
                events: Some(vec![(origin, release(position))]),
                overflow: false,
            };
            assert_eq!(frame.released_pointer_origin(position), Some(origin));
            assert_eq!(frame.released_pointer_origin(egui::pos2(11., 20.)), None);
        }
        let frame = Frame {
            viewport: egui::ViewportId::ROOT,
            events: Some(vec![
                (Origin::Injected, release(position)),
                (Origin::Native, release(position)),
            ]),
            overflow: false,
        };
        assert_eq!(
            frame.released_pointer_origin(position),
            Some(Origin::Native)
        );
        let frame = Frame {
            viewport: egui::ViewportId::ROOT,
            events: Some(vec![
                (Origin::Native, release(egui::pos2(11., 20.))),
                (Origin::Injected, release(position)),
            ]),
            overflow: false,
        };
        assert_eq!(
            frame.released_pointer_origin(position),
            Some(Origin::Injected)
        );
    }
    use super::*;
    use egui::{Event, PointerButton, TouchDeviceId, TouchId, TouchPhase};

    fn contact(id: u64, phase: TouchPhase, x: f32, force: Option<f32>) -> Event {
        Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(id),
            phase,
            pos: egui::pos2(x, 20.),
            force,
        }
    }
    fn button(x: f32, pressed: bool) -> Event {
        Event::PointerButton {
            pos: egui::pos2(x, 20.),
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }
    fn run(input: &mut PaintInput, events: &[Event]) -> Vec<Action> {
        input.frame(
            egui::ViewportId::ROOT,
            events,
            true,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(100., 50.)),
            true,
        )
    }
    fn sample(x: f32, pressure: f32) -> Sample {
        Sample {
            position: egui::pos2(x, 20.),
            pressure,
        }
    }

    #[test]
    fn ordered_contact_force_survives_one_frame_and_pointer_emulation() {
        let events = vec![
            contact(7, TouchPhase::Start, 10., Some(0.2)),
            button(10., true),
            contact(7, TouchPhase::Move, 40., Some(0.8)),
            Event::PointerMoved(egui::pos2(40., 20.)),
            contact(7, TouchPhase::End, 40., None),
            button(40., false),
            Event::PointerGone,
        ];
        assert_eq!(
            run(&mut PaintInput::default(), &events),
            vec![
                Action::Begin(sample(10., 0.2), Origin::Native),
                Action::Sample(sample(40., 0.8)),
                Action::End
            ]
        );
        let mut split = PaintInput::default();
        let mut actual = Vec::new();
        for event in events {
            actual.extend(run(&mut split, &[event]));
        }
        assert_eq!(
            actual,
            vec![
                Action::Begin(sample(10., 0.2), Origin::Native),
                Action::Sample(sample(40., 0.8)),
                Action::End,
                // Here every event was split into its own raw frame. The
                // later disappearance retires uncommitted native work; an
                // already committed stroke is never undone.
                Action::CancelNative
            ]
        );
    }

    #[test]
    fn stationary_zero_and_missing_force_are_not_full_pressure() {
        assert_eq!(
            run(
                &mut PaintInput::default(),
                &[
                    contact(1, TouchPhase::Start, 10., Some(0.)),
                    contact(1, TouchPhase::Move, 10., Some(0.7)),
                    contact(1, TouchPhase::Move, 10., None),
                    contact(1, TouchPhase::End, 10., None)
                ]
            ),
            vec![
                Action::Begin(sample(10., 0.), Origin::Native),
                Action::Sample(sample(10., 0.7)),
                Action::End
            ]
        );
    }

    #[test]
    fn second_contact_cannot_change_or_finish_owner_or_take_over_after_release() {
        let mut input = PaintInput::default();
        assert_eq!(
            run(
                &mut input,
                &[
                    contact(1, TouchPhase::Start, 10., Some(0.2)),
                    contact(2, TouchPhase::Start, 90., Some(0.9)),
                    contact(2, TouchPhase::Move, 80., Some(1.)),
                    contact(1, TouchPhase::End, 10., None),
                    contact(2, TouchPhase::Move, 70., Some(1.)),
                    contact(2, TouchPhase::End, 70., None)
                ]
            ),
            vec![Action::Begin(sample(10., 0.2), Origin::Native), Action::End]
        );
        assert_eq!(
            run(
                &mut input,
                &[
                    contact(1, TouchPhase::Start, 30., None),
                    contact(1, TouchPhase::End, 30., None)
                ]
            ),
            vec![Action::Begin(sample(30., 1.), Origin::Native), Action::End]
        );
    }

    #[test]
    fn mouse_retains_order_and_pressure_one() {
        assert_eq!(
            run(
                &mut PaintInput::default(),
                &[
                    button(10., true),
                    Event::PointerMoved(egui::pos2(30., 20.)),
                    button(50., false)
                ]
            ),
            vec![
                Action::Begin(sample(10., 1.), Origin::Native),
                Action::Sample(sample(30., 1.)),
                Action::Sample(sample(50., 1.)),
                Action::End
            ]
        );
    }

    #[test]
    fn focus_loss_clears_lost_contacts_and_new_mouse_press_recovers() {
        let mut input = PaintInput::default();
        run(&mut input, &[contact(1, TouchPhase::Start, 10., Some(0.4))]);
        input.frame(
            egui::ViewportId::ROOT,
            &[],
            false,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(100., 50.)),
            true,
        );
        assert_eq!(
            run(&mut input, &[button(20., true), button(20., false)]),
            vec![Action::Begin(sample(20., 1.), Origin::Native), Action::End]
        );
    }

    #[test]
    fn cancelled_frame_cannot_complete_a_replacement_gesture() {
        let mut input = PaintInput::default();
        run(&mut input, &[button(10., true)]);
        assert_eq!(
            run(&mut input, &[button(20., true), button(30., false)]),
            vec![Action::Cancel]
        );
        assert_eq!(
            run(&mut input, &[button(40., true), button(40., false)]),
            vec![Action::Begin(sample(40., 1.), Origin::Native), Action::End]
        );
    }

    #[test]
    fn occluded_owner_sample_cancels_without_completing_behind_foreground_ui() {
        let mut input = PaintInput::default();
        run(&mut input, &[contact(1, TouchPhase::Start, 10., Some(0.2))]);
        input.set_blocked_samples(vec![egui::pos2(30., 20.)]);
        assert_eq!(
            run(
                &mut input,
                &[
                    contact(1, TouchPhase::Move, 30., Some(0.9)),
                    contact(1, TouchPhase::End, 30., None)
                ]
            ),
            vec![Action::Cancel]
        );
    }

    #[test]
    fn cancellation_focus_rect_and_viewport_changes_never_finish() {
        for reason in 0..6 {
            let mut input = PaintInput::default();
            run(&mut input, &[contact(1, TouchPhase::Start, 10., Some(0.4))]);
            let actual = match reason {
                0 => run(&mut input, &[contact(1, TouchPhase::Cancel, 10., None)]),
                1 => input.frame(
                    egui::ViewportId::ROOT,
                    &[],
                    false,
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(100., 50.)),
                    true,
                ),
                2 => run(&mut input, &[contact(1, TouchPhase::Move, 110., Some(0.8))]),
                3 => input.frame(
                    egui::ViewportId::ROOT,
                    &[],
                    true,
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(200., 50.)),
                    true,
                ),
                4 => input.frame(
                    egui::ViewportId::from_hash_of("another"),
                    &[],
                    true,
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(100., 50.)),
                    true,
                ),
                _ => run(&mut input, &[Event::PointerGone]),
            };
            assert_eq!(
                actual,
                vec![if reason == 1 || reason == 5 {
                    Action::CancelNative
                } else {
                    Action::Cancel
                }],
                "reason {reason}"
            );
            assert!(run(&mut input, &[contact(1, TouchPhase::End, 10., None)]).is_empty());
        }
    }

    fn tagged(input: &mut PaintInput, events: &[(Origin, Event)], focused: bool) -> Vec<Action> {
        input.tagged_frame(
            egui::ViewportId::ROOT,
            events,
            false,
            focused,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(100., 50.)),
            true,
        )
    }
    #[test]
    fn pixel_density_cancels_each_origin_and_fresh_contact_recovers() {
        for origin in [Origin::Native, Origin::Injected] {
            let mut input = PaintInput::default();
            assert!(!input.set_pixel_density(1.));
            let begin = (origin, contact(7, TouchPhase::Start, 10., Some(0.3)));
            assert!(
                matches!(tagged(&mut input, &[begin], true).as_slice(), [Action::Begin(_, actual)] if *actual == origin)
            );
            assert!(!input.set_pixel_density(1.));
            assert!(input.set_pixel_density(2.));
            assert!(
                tagged(
                    &mut input,
                    &[(origin, contact(7, TouchPhase::End, 20., Some(0.7)))],
                    true
                )
                .is_empty()
            );
            let begin = (origin, contact(8, TouchPhase::Start, 10., Some(0.4)));
            assert!(
                matches!(tagged(&mut input, &[begin], true).as_slice(), [Action::Begin(sample, actual)] if *actual == origin && sample.pressure == 0.4)
            );
        }
    }
    #[test]
    fn matching_contact_ids_and_mouse_events_cannot_cross_origin_ownership() {
        for owner in [Origin::Native, Origin::Injected] {
            let other = if owner == Origin::Native {
                Origin::Injected
            } else {
                Origin::Native
            };
            let mut input = PaintInput::default();
            assert_eq!(
                tagged(
                    &mut input,
                    &[(owner, contact(7, TouchPhase::Start, 10., Some(0.2)))],
                    true
                ),
                vec![Action::Begin(sample(10., 0.2), owner)]
            );
            let unrelated = tagged(
                &mut input,
                &[
                    (other, contact(7, TouchPhase::Start, 80., Some(1.))),
                    (other, contact(7, TouchPhase::Move, 90., Some(1.))),
                    (other, contact(7, TouchPhase::Cancel, 90., None)),
                    (other, button(90., true)),
                    (other, Event::PointerMoved(egui::pos2(90., 20.))),
                    (other, button(90., false)),
                    (other, Event::PointerGone),
                ],
                true,
            );
            assert_eq!(
                unrelated,
                if other == Origin::Native {
                    vec![Action::CancelNative]
                } else {
                    vec![]
                }
            );
            assert_eq!(
                tagged(
                    &mut input,
                    &[(owner, contact(7, TouchPhase::End, 30., Some(0.8)))],
                    true
                ),
                vec![Action::Sample(sample(30., 0.8)), Action::End]
            );
        }
    }
    #[test]
    fn physical_focus_and_disappearance_do_not_cancel_injected_capture() {
        let mut input = PaintInput::default();
        tagged(&mut input, &[(Origin::Injected, button(10., true))], true);
        assert_eq!(
            tagged(
                &mut input,
                &[
                    (Origin::Native, Event::WindowFocused(false)),
                    (Origin::Native, Event::PointerGone),
                    (Origin::Native, button(90., true)),
                ],
                false
            ),
            vec![Action::CancelNative]
        );
        assert!(tagged(&mut input, &[], false).is_empty());
        assert_eq!(
            tagged(&mut input, &[(Origin::Injected, button(40., false))], false),
            vec![Action::Sample(sample(40., 1.)), Action::End]
        );
        assert!(
            tagged(
                &mut input,
                &[
                    (Origin::Native, button(50., true)),
                    (Origin::Native, button(60., false))
                ],
                false
            )
            .is_empty()
        );
        assert_eq!(
            tagged(
                &mut input,
                &[
                    (Origin::Native, button(50., true)),
                    (Origin::Native, button(60., false))
                ],
                true
            ),
            vec![
                Action::Begin(sample(50., 1.), Origin::Native),
                Action::Sample(sample(60., 1.)),
                Action::End
            ]
        );
    }
    #[test]
    fn native_disappearance_blocks_rebegin_but_preserves_injected_suffix() {
        let mut input = PaintInput::default();
        let events = [
            (Origin::Native, button(10., true)),
            (Origin::Native, Event::PointerGone),
            (Origin::Native, button(20., true)),
            (Origin::Native, button(30., false)),
            (Origin::Injected, button(50., true)),
            (Origin::Injected, button(60., false)),
        ];
        assert_eq!(
            tagged(&mut input, &events, true),
            vec![
                Action::Begin(sample(10., 1.), Origin::Native),
                Action::CancelNative,
                Action::Begin(sample(50., 1.), Origin::Injected),
                Action::Sample(sample(60., 1.)),
                Action::End,
            ]
        );
    }
    #[test]
    fn provenance_is_bounded_viewport_bound_and_consumed_once() {
        let event = button(10., true);
        let mut frame = Frame::capture(
            &egui::RawInput {
                events: vec![event.clone(), event],
                ..Default::default()
            },
            1,
        );
        assert!(
            frame
                .take(egui::ViewportId::from_hash_of("foreign"))
                .0
                .is_empty()
        );
        let (events, overflow) = frame.take(egui::ViewportId::ROOT);
        assert!(!overflow);
        assert_eq!(
            events.iter().map(|(origin, _)| *origin).collect::<Vec<_>>(),
            [Origin::Native, Origin::Injected]
        );
        assert!(frame.take(egui::ViewportId::ROOT).0.is_empty());
        let mut frame = Frame::capture(
            &egui::RawInput {
                events: vec![button(10., true); MAX_FRAME_EVENTS + 1],
                ..Default::default()
            },
            1,
        );
        let (events, overflow) = frame.take(egui::ViewportId::ROOT);
        assert!(events.is_empty() && overflow);
        assert!(!frame.take(egui::ViewportId::ROOT).1);
    }

    #[test]
    fn frame_and_gesture_overflow_cancel_without_late_commit() {
        let mut input = PaintInput::default();
        run(&mut input, &[button(10., true)]);
        assert_eq!(
            run(
                &mut input,
                &vec![Event::PointerMoved(egui::pos2(10., 20.)); MAX_FRAME_EVENTS + 1]
            ),
            vec![Action::Cancel]
        );
        assert!(run(&mut input, &[button(10., false)]).is_empty());
        assert_eq!(
            run(&mut input, &[button(20., true), button(20., false)]),
            vec![Action::Begin(sample(20., 1.), Origin::Native), Action::End]
        );
        let mut input = PaintInput::default();
        run(&mut input, &[button(10., true)]);
        let mut cancelled = false;
        for i in 0..=MAX_STROKE_SAMPLES {
            let x = 10. + (i % 2) as f32;
            cancelled |= run(&mut input, &[Event::PointerMoved(egui::pos2(x, 20.))])
                .contains(&Action::Cancel);
        }
        assert!(cancelled);
        assert!(run(&mut input, &[button(10., false)]).is_empty());
    }
}
