//! A renderer change belongs to all windows. Keep drawing until the new device is ready.
//! There is at most one discovery in flight, even if several requests arrive in one turn.
use super::{Message, State, graphics::AnyBackend, now, video, waker};
use crate::{Rendering, RenderingError, app::Change};
use winit::event_loop::ActiveEventLoop;

#[cfg(all(not(target_os = "macos"), feature = "wgpu"))]
use super::system::gpu::Prepared as Device;
#[cfg(target_os = "macos")]
use crate::metal::Prepared as Device;
#[cfg(not(any(target_os = "macos", feature = "wgpu")))]
type Device = std::convert::Infallible;

pub(super) type Prepared = Result<Box<Device>, RenderingError>;

fn unavailable(error: impl std::fmt::Display) -> RenderingError {
    RenderingError::Unavailable(error.to_string())
}

#[cfg(target_os = "macos")]
fn prepare(rounds: bool) -> Prepared {
    Device::new(super::system::layer::FORMAT, rounds)
        .map(Box::new)
        .map_err(unavailable)
}
#[cfg(all(not(target_os = "macos"), feature = "wgpu"))]
fn prepare(rounds: bool) -> Prepared {
    Device::new(Some(rounds)).map(Box::new).map_err(unavailable)
}
#[cfg(not(any(target_os = "macos", feature = "wgpu")))]
fn prepare(_: bool) -> Prepared {
    Err(unavailable(
        "enable RXUI's wgpu feature to draw with the GPU",
    ))
}

fn finish(result: Prepared) -> Result<AnyBackend, RenderingError> {
    let device = result?;
    #[cfg(target_os = "macos")]
    {
        Ok(AnyBackend::Metal(Box::new(
            device.finish().map_err(unavailable)?,
        )))
    }
    #[cfg(all(not(target_os = "macos"), feature = "wgpu"))]
    {
        AnyBackend::usable_gpu(device.finish()).map_err(unavailable)
    }
    #[cfg(not(any(target_os = "macos", feature = "wgpu")))]
    match *device {}
}

#[derive(Default)]
pub(super) enum Switch {
    #[default]
    Idle,
    /// None if a CPU request superseded the last GPU request.
    Preparing(Option<Change>),
}

impl State {
    pub(super) fn request_rendering(&mut self, event_loop: &ActiveEventLoop, change: Change) {
        self.shell.adaptive = (change.rendering == Rendering::Adaptive)
            .then(|| Adaptive::new(self.shell.renderer.rendering(), now()));
        self.change(event_loop, change);
    }

    pub(super) fn adapt(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let Some(policy) = &mut self.shell.adaptive else {
            return false;
        };
        let Some(target) = policy.next(now()) else {
            return false;
        };
        if !matches!(self.shell.switching, Switch::Idle)
            || self.shell.renderer.has_videos()
            || self.has_video()
        {
            return false;
        }
        self.change(event_loop, Change::new(target));
        true
    }

    fn change(&mut self, event_loop: &ActiveEventLoop, change: Change) {
        let switching = &mut self.shell.switching;
        if let Switch::Preparing(waiting) = switching
            && let Some(previous) = waiting.take()
        {
            previous.finish(Err(RenderingError::Superseded));
        }
        let current = self.shell.renderer.rendering();
        let gpu = change.rendering == Rendering::Gpu;
        if change.rendering == Rendering::Adaptive || gpu == (current == Rendering::Gpu) {
            change.finish(Ok(current));
        } else if self.shell.renderer.has_videos() {
            change.finish(Err(RenderingError::VideoInUse));
        } else if !gpu {
            change.finish(self.install(event_loop, AnyBackend::Cpu(Box::default())));
        } else if let Switch::Preparing(waiting) = switching {
            *waiting = Some(change);
        } else {
            let proxy = self.shell.proxy.clone();
            let rounds = self.has_rounds();
            let started = std::thread::Builder::new()
                .name("rxui-gpu".into())
                .spawn(move || {
                    let result = std::panic::catch_unwind(|| prepare(rounds))
                        .unwrap_or_else(|_| Err(unavailable("GPU initialization panicked")));
                    let _ = proxy.send_event(Message::Gpu(result));
                });
            match started {
                Ok(_) => self.shell.switching = Switch::Preparing(Some(change)),
                Err(error) => {
                    self.shell.adaptive = None;
                    change.finish(Err(unavailable(error)));
                }
            }
        }
    }

    pub(super) fn gpu_ready(&mut self, event_loop: &ActiveEventLoop, result: Prepared) {
        if let Switch::Preparing(Some(change)) = std::mem::take(&mut self.shell.switching) {
            let result = finish(result).and_then(|backend| self.install(event_loop, backend));
            // Do not keep probing a missing GPU while a busy application runs.
            if matches!(result, Err(RenderingError::Unavailable(_))) {
                self.shell.adaptive = None;
            }
            change.finish(result);
        }
    }

    fn install(
        &mut self,
        event_loop: &ActiveEventLoop,
        mut backend: AnyBackend,
    ) -> Result<Rendering, RenderingError> {
        // An application can create a stream while the other thread is working.
        if self.shell.renderer.has_videos() || self.has_video() {
            return Err(RenderingError::VideoInUse);
        }
        self.replace_outputs(event_loop, &mut backend)
            .map_err(unavailable)?;
        let rendering = backend.rendering();
        // A factory may hold an additional reference to the old GPU.
        video::forget_maker();
        self.shell.renderer.replace(backend);
        if let Some(policy) = &mut self.shell.adaptive {
            *policy = Adaptive::new(rendering, now());
        }
        self.shell.renderer.publish();
        let proxy = self.shell.proxy.clone();
        video::set_maker(self.video_maker(), move || Box::new(waker(proxy.clone())));
        Ok(rendering)
    }
}

/// Large charts cost several milliseconds of CPU time per million pixels. Count actual
/// damage across the application for two consecutive half seconds. The GPU has no damage
/// map, so give it up after five seconds without a sustained stream of frames.
pub(super) enum Adaptive {
    Cpu {
        since: f64,
        pixels: u64,
        frames: u32,
        busy: bool,
    },
    Gpu {
        since: f64,
        frames: u32,
        until: f64,
    },
}

const SAMPLE: f64 = 0.5;
const QUIET: f64 = 5.;

impl Adaptive {
    pub fn new(renderer: Rendering, now: f64) -> Self {
        if renderer == Rendering::Gpu {
            Self::Gpu {
                since: now,
                frames: 0,
                until: now + QUIET,
            }
        } else {
            Self::Cpu {
                since: now,
                frames: 0,
                pixels: 0,
                busy: false,
            }
        }
    }

    pub fn frame(&mut self, now: f64, damage: &[crate::cpu::Area]) {
        match self {
            Self::Cpu { pixels, frames, .. } => {
                *frames += 1;
                *pixels += damage.iter().map(|area| area.pixels() as u64).sum::<u64>();
            }
            Self::Gpu {
                since,
                frames,
                until,
            } => {
                *frames += 1;
                if now - *since >= SAMPLE {
                    if f64::from(*frames) >= 8. * (now - *since) {
                        *until = now + QUIET;
                    }
                    *since = now;
                    *frames = 0;
                }
            }
        }
    }

    pub fn deadline(&self) -> Option<f64> {
        match self {
            Self::Gpu { until, .. } => Some(*until),
            Self::Cpu { .. } => None,
        }
    }

    fn next(&mut self, now: f64) -> Option<Rendering> {
        match self {
            Self::Cpu {
                since,
                pixels,
                frames,
                busy,
            } if now - *since >= SAMPLE => {
                let elapsed = now - *since;
                let large = elapsed < 2. * SAMPLE
                    && *frames >= 5
                    && *pixels as f64 >= 100_000_000. * elapsed;
                let promote = large && *busy;
                *since = now;
                *pixels = 0;
                *frames = 0;
                *busy = large && !promote;
                promote.then_some(Rendering::Gpu)
            }
            Self::Gpu { until, .. } if now >= *until => {
                // A live stream may prevent the change. Never spin on an expired deadline.
                *until = now + QUIET;
                Some(Rendering::Cpu)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::Area;

    #[test]
    fn large_changes_must_last_and_small_ones_never_promote() {
        let mut policy = Adaptive::new(Rendering::Cpu, 0.);
        let big = Area([0, 0, 3000, 2000]);
        let small = Area([0, 0, 30, 20]);
        for (at, area) in [big, small, small, big, big].into_iter().enumerate() {
            for frame in 1..=10 {
                let now = (at * 10 + frame) as f64 / 20.;
                policy.frame(now, &[area]);
                let expected = (at == 4 && frame == 10).then_some(Rendering::Gpu);
                assert_eq!(policy.next(now), expected);
            }
        }
        assert_eq!(policy.deadline(), None);
    }

    #[test]
    fn a_caret_can_blink_without_keeping_the_gpu_alive() {
        let mut policy = Adaptive::new(Rendering::Gpu, 0.);
        for frame in 1..=120 {
            let now = f64::from(frame) / 20.;
            policy.frame(now, &[]);
            assert_eq!(policy.next(now), None);
        }
        assert_eq!(policy.deadline(), Some(11.));
        for blink in 1..10 {
            let now = 6. + f64::from(blink) / 2.;
            policy.frame(now, &[]);
            assert_eq!(policy.next(now), None);
        }
        assert_eq!(policy.next(11.), Some(Rendering::Cpu));
        assert_eq!(policy.next(11.), None);
    }
}
