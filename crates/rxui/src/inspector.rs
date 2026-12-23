//! Records frame times for [`Ui::inspect`].
use super::{
    inspection::{Phase, Recorder},
    *,
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// What an inspected placement keeps.
#[derive(Default)]
pub(crate) struct State {
    /// Records frame times; set once the inspector is enabled.
    pub(super) recorder: Option<Box<Recorder>>,
}
impl State {
    /// The start of a timed phase, once the inspector is enabled.
    pub(crate) fn clock(&self) -> Option<Instant> {
        self.recorder.as_ref().map(|_| Instant::now())
    }
    pub(crate) fn record(&self, phase: Phase, started: Option<Instant>) {
        if let (Some(recorder), Some(started)) = (&self.recorder, started) {
            recorder.add(phase, started.elapsed());
        }
    }
    #[cfg(feature = "rendering")]
    pub(crate) fn painted(&self) {
        if let Some(recorder) = &self.recorder {
            recorder.painted.set(Some(Instant::now()));
        }
    }
}

impl<T: View> Ui<T> {
    /// Records frame times for [`Self::inspect`] from now on.
    pub fn enable_inspector(&mut self) {
        if self.inspector.recorder.is_none() {
            let recorder = Recorder::new(self.work(), self.stats.component_evaluations);
            self.inspector.recorder = Some(Box::new(recorder));
        }
    }
    /// Counters that change with every evaluation, layout, restyling or scroll.
    fn work(&self) -> [u64; 4] {
        [
            self.stats.component_evaluations,
            self.stats.layout_passes,
            self.stats.style_resolutions,
            self.geometry_revision,
        ]
    }
    pub(super) fn begin_inspected_prepare(&mut self) -> Option<Instant> {
        self.inspector.recorder.as_mut()?.begin();
        self.inspector.clock()
    }
    /// Records the preparation that just ended.
    pub(super) fn update_inspector(&mut self, runtime: &Runtime, started: Option<Instant>) {
        let Some(started) = started else {
            return;
        };
        let elapsed = started.elapsed();
        let continues = self.is_animating()
            || self
                .mount_ids()
                .any(|mount| runtime.inner.frame_requested(mount));
        let (work, evaluations) = (self.work(), self.stats.component_evaluations);
        if let Some(recorder) = &mut self.inspector.recorder {
            recorder.prepared(elapsed, work, evaluations, continues);
        }
    }
}
