//! What the backend keeps between frames.
use super::*;
#[cfg(target_os = "macos")]
use crate::metal::OffscreenTexture;
use crate::{
    Entity, Ui, Value, View,
    cpu::{CpuTarget, Format},
    host::video::Picture,
};

/// Shows one stream, or none.
struct Camera(Value<Option<u32>>);
impl View for Camera {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.switch(&self.0, |_, id, ui| {
            if let Some(id) = id {
                ui.video(&VideoId(*id)).width(32.).height(16.);
            }
        });
    }
}
fn video_count(renderer: &Renderer) -> usize {
    match &renderer.backend {
        #[cfg(target_os = "macos")]
        AnyBackend::Metal(metal) => metal.video_count(),
        #[cfg(all(any(target_os = "linux", windows), feature = "wgpu"))]
        AnyBackend::Wgpu(_) => unreachable!("not tested"),
        AnyBackend::Cpu(cpu) => cpu.video_count(),
    }
}
fn a_video_ends_with_its_stream(graphics: Rendering) {
    let mut renderer = Renderer::new(Engine::new(), graphics).unwrap();
    let shown = [(); 2].map(|()| Value::new(None));
    let mut windows = shown.each_ref().map(|shown| {
        let view = Entity::new(Camera(shown.clone()));
        (Window::new(&view, [64., 32.], 1.), WindowCanvas::default())
    });
    let mut draw = |renderer: &mut Renderer, at: usize| {
        let (window, canvas) = &mut windows[at];
        #[cfg(target_os = "macos")]
        if let Some(metal) = renderer.metal() {
            let target = OffscreenTexture::new(metal, [64, 32]).unwrap();
            let target = target.target();
            renderer.draw(canvas, window, [64, 32], 1., target).unwrap();
            return;
        }
        let target = CpuTarget {
            pixels: &mut vec![0; 64 * 32 * 4],
            stride: 64 * 4,
            format: Format::Rgba,
            age: 0,
            newest: None,
            is_layer: false,
        };
        renderer.draw(canvas, window, [64, 32], 1., target).unwrap();
    };
    let picture = |luma| Picture {
        size: [32, 16],
        luma: vec![luma; 32 * 16],
        chroma: vec![128; 32 * 8],
    };
    for id in 1..=5 {
        let (stream, writer) = VideoStream::new(VideoId(id), || ());
        let stream = Rc::new(stream);
        renderer.add_video(&stream);
        writer.send(picture(100));
        for at in [0, 1] {
            shown[at].set(Some(id));
            draw(&mut renderer, at);
        }
        assert_eq!(video_count(&renderer), 1, "stream {id}");
        drop(stream);
        // The second window still shows it.
        shown[0].set(None);
        draw(&mut renderer, 0);
        assert_eq!(video_count(&renderer), 1);
        shown[1].set(None);
        draw(&mut renderer, 1);
        assert_eq!(video_count(&renderer), 0);
    }
    // A stream that takes the name of one that ended is not removed with it.
    let [old, new] = [(); 2].map(|()| {
        let (stream, writer) = VideoStream::new(VideoId(9), || ());
        writer.send(picture(100));
        Rc::new(stream)
    });
    renderer.add_video(&old);
    shown[0].set(Some(9));
    draw(&mut renderer, 0);
    drop(old);
    shown[0].set(None);
    renderer.add_video(&new);
    shown[1].set(Some(9));
    draw(&mut renderer, 1);
    draw(&mut renderer, 0);
    assert_eq!(video_count(&renderer), 1);
}
#[test]
fn a_video_ends_with_its_stream_with_the_cpu() {
    a_video_ends_with_its_stream(Rendering::Cpu);
}
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_video_ends_with_its_stream_with_metal() {
    a_video_ends_with_its_stream(Rendering::Gpu);
}
