//! Provenance of the desktop image evaluator's result during a continuous edit.
//! A completed sample may trail the pointer within the same gesture.
use super::{Workbench, live_frames::LiveSource};
use crate::document::SourceAsset;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct ImageDrag {
    submitted: Option<Sample>,
    accepted: Option<Sample>,
}

struct Sample {
    generation: u64,
    revision: u64,
    drag: u64,
    layer: u64,
    source: Weak<SourceAsset>,
}

impl Sample {
    fn matches(&self, drag: u64, layer: Option<u64>, source: Option<&Arc<SourceAsset>>) -> bool {
        self.drag == drag
            && Some(self.layer) == layer
            && source.is_some_and(|source| self.source.ptr_eq(&Arc::downgrade(source)))
    }
}

impl ImageDrag {
    pub(super) fn finish(&mut self, generation: u64, success: bool) {
        // A result dequeued by the main worker poll replaces self.evaluation.
        // Discard any provenance for the previous result, including on errors.
        self.accepted = self
            .submitted
            .take()
            .filter(|s| s.generation == generation && success);
    }
}

impl Workbench {
    pub(super) fn bind_live_image_evaluation(&mut self, generation: u64) {
        self.live_image_drag.submitted = match (
            self.live_control_drag_id(),
            self.selected,
            self.document.source.as_ref(),
        ) {
            (Some(drag), Some(layer), Some(source)) => Some(Sample {
                generation,
                revision: self.revision,
                drag,
                layer,
                source: Arc::downgrade(source),
            }),
            _ => None,
        };
    }

    pub(super) fn live_drag_evaluation_pending(&self) -> bool {
        let Some(drag) = self.live_control_drag_id() else {
            return false;
        };
        self.live_image_drag
            .submitted
            .as_ref()
            .is_some_and(|sample| {
                sample.generation == self.worker.latest()
                    && sample.matches(drag, self.selected, self.document.source.as_ref())
            })
    }

    pub(super) fn accepted_live_drag_image(&self, drag: u64) -> Option<(u64, LiveSource)> {
        let sample = self.live_image_drag.accepted.as_ref()?;
        if self.live_control_drag_id() != Some(drag)
            || !sample.matches(drag, self.selected, self.document.source.as_ref())
            || self.rendered_generation != sample.generation
            || self.session.document.asset.is_some()
        {
            return None;
        }
        let pixels = self.evaluation.as_ref()?.output.clone();
        Some((
            sample.revision,
            LiveSource::image_drag(pixels, sample.revision),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_successful_matching_native_generation_can_belong_to_drag() {
        let source = Arc::new(SourceAsset {
            name: "source".into(),
            original_path: None,
            encoded_base64: String::new(),
            sha256: "a".into(),
        });
        let sample = || Sample {
            generation: 12,
            revision: 65,
            drag: 3,
            layer: 7,
            source: Arc::downgrade(&source),
        };
        let mut state = ImageDrag {
            submitted: Some(sample()),
            accepted: None,
        };
        state.finish(12, true);
        let accepted = state.accepted.as_ref().unwrap();
        assert!(accepted.matches(3, Some(7), Some(&source)));
        // A re-opened source can have identical bytes and a different binding.
        assert!(!accepted.matches(3, Some(7), Some(&Arc::new((*source).clone()))));
        assert!(!accepted.matches(4, Some(7), Some(&source)));
        assert!(!accepted.matches(3, Some(8), Some(&source)));
        for (generation, success) in [(12, false), (13, true)] {
            state.submitted = Some(sample());
            state.finish(generation, success);
            assert!(state.accepted.is_none());
        }
    }
}
