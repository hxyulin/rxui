//! A real desktop and GPU are required. Set RXUI_TEST_SWITCH=gpu for a round trip or
//! RXUI_TEST_SWITCH=cpu to check the fallback on a system without a usable GPU.
use rxui::{embed::Report, *};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

struct Page {
    mounts: Rc<Cell<usize>>,
    text: Value<String>,
    image: Value<Option<Image>>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|this, _| this.mounts.set(this.mounts.get() + 1));
        ui.row().show(|ui| {
            ui.image(&self.image).width(24.).height(24.);
            ui.text_input(&self.text).accessibility_label("Text");
        });
    }
}

#[derive(Default)]
struct Run {
    frames: Cell<[usize; 2]>,
    mounts: Rc<Cell<usize>>,
    finished: Cell<bool>,
    image: Value<Option<Image>>,
}

fn main() {
    let gpu = match std::env::var("RXUI_TEST_SWITCH").as_deref() {
        Ok("gpu") => true,
        Ok("cpu") => false,
        _ => {
            println!("skipped, set RXUI_TEST_SWITCH=gpu or cpu to run");
            return;
        }
    };
    let mut host = App::new("org.example.switching").host().unwrap();
    let run = Rc::new(Run::default());
    host.on_report({
        let run = run.clone();
        move |report| match report {
            Report::Frame { window, .. } => {
                let mut counts = run.frames.get();
                counts[window] += 1;
                run.frames.set(counts);
            }
            Report::Failed => panic!("a frame failed"),
            _ => {}
        }
    });
    let stop = host.stopper();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(15));
        stop.stop();
    });
    let check = run.clone();
    host.run(move |cx| {
        let windows = [0, 1].map(|index| {
            let options = WindowOptions::new(format!("Switch {index}"))
                .size([260., 90.])
                .position([40. + index as f32 * 300., 560.])
                .always_on_top(true);
            cx.open_window(
                options,
                &Entity::new(Page {
                    mounts: run.mounts.clone(),
                    image: run.image.clone(),
                    text: Value::new(format!("Document {index}")),
                }),
            )
        });
        let run = run.clone();
        cx.after(Duration::from_millis(350), move |_, cx| {
            assert!(
                run.frames.get().iter().all(|&n| n > 0),
                "both windows must be visible"
            );
            assert_eq!(cx.rendering(), Rendering::Cpu);
            let (stream, _writer) = video::stream();
            cx.try_set_rendering(Rendering::Gpu, move |_, result, cx| {
                assert_eq!(result, Err(RenderingError::VideoInUse));
                drop(stream);
                cx.try_set_rendering(Rendering::Gpu, |_, result, _| {
                    assert_eq!(result, Err(RenderingError::Superseded));
                });
                cx.set_rendering(Rendering::Cpu);
            });
            let run = run.clone();
            let windows = windows.clone();
            cx.after(Duration::from_millis(30), move |_, cx| {
                change(cx, run.clone(), windows.clone(), gpu, 0);
            })
            .detach();
        })
        .detach();
    })
    .unwrap();
    assert!(check.finished.get(), "timed out");
    assert_eq!(check.mounts.get(), 2);
    println!("ok, frames per window {:?}", check.frames.get());
}

fn change(cx: &mut Cx<'_, ()>, run: Rc<Run>, windows: [WindowHandle; 2], gpu: bool, step: usize) {
    let target = if step.is_multiple_of(2) {
        Rendering::Gpu
    } else {
        Rendering::Cpu
    };
    let start = Instant::now();
    cx.try_set_rendering(target, move |_, result, cx| {
        println!("{target:?} {result:?} after {:?}", start.elapsed());
        if !gpu {
            assert!(matches!(result, Err(RenderingError::Unavailable(_))));
            assert_eq!(cx.rendering(), Rendering::Cpu);
            run.finished.set(true);
            cx.quit();
            return;
        }
        assert_eq!(result, Ok(target));
        assert_eq!(cx.rendering(), target);
        #[cfg(feature = "wgpu")]
        assert_eq!(
            Rendering::wgpu_device().is_some(),
            target == Rendering::Gpu && !cfg!(target_os = "macos")
        );
        // Publish once on the first GPU. Both windows must keep drawing the
        // same snapshot through CPU fallback and a second, distinct device.
        #[cfg(feature = "wgpu")]
        if step == 0
            && let Some((device, queue)) = Rendering::wgpu_device()
        {
            use render::wgpu::{self, util::DeviceExt};
            let texture = device.create_texture_with_data(
                &queue,
                &wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d::default(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                },
                Default::default(),
                &[0, 255, 0, 255],
            );
            run.image
                .set(Some(Image::from_wgpu(&device, &queue, &texture).unwrap()));
        }
        let before = run.frames.get();
        cx.after(Duration::from_millis(350), move |_, cx| {
            assert!(windows.iter().all(WindowHandle::is_open));
            let after = run.frames.get();
            assert!(
                (0..2).all(|i| after[i] > before[i]),
                "{target:?} did not draw both windows: {before:?} to {after:?}"
            );
            if step == 3 {
                check_quiet(cx, run.clone());
            } else {
                change(cx, run.clone(), windows.clone(), gpu, step + 1);
            }
        })
        .detach();
    });
}

// Adopting the policy keeps the current device until the quiet deadline.
fn check_quiet(cx: &mut Cx<'_, ()>, run: Rc<Run>) {
    cx.try_set_rendering(Rendering::Gpu, move |_, result, cx| {
        assert_eq!(result, Ok(Rendering::Gpu));
        cx.try_set_rendering(Rendering::Adaptive, move |_, result, cx| {
            assert_eq!(result, Ok(Rendering::Gpu));
            let before = run.frames.get();
            cx.after(Duration::from_secs(6), move |_, cx| {
                assert_eq!(cx.rendering(), Rendering::Cpu);
                assert!((0..2).all(|i| run.frames.get()[i] >= before[i] + 2));
                run.finished.set(true);
                cx.quit();
            })
            .detach();
        });
    });
}
