//! Frames of the host without a window.
#![cfg(all(any(target_os = "macos", target_os = "linux"), feature = "window"))]
#[cfg(target_os = "macos")]
use rxui_slice::metal::{MetalError, OffscreenTexture};
use rxui_slice::{
    Entity, FrameCounts, Ui, Value, View, Window,
    cpu::{CpuError, CpuTarget, Format},
    engine::Engine,
    host::{Canvas, Graphics, GraphicsError, Picture, Renderer, VideoStream, VideoWriter},
    scene::{Paint, VideoId},
};
use std::rc::Rc;

const FONT: &[u8] = include_bytes!("../../rxui-draw/tests/fonts/SourceSans3-Regular.otf");
const SIZE: [u32; 2] = [200, 100];

struct Hud {
    text: Value<String>,
}
impl View for Hud {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(10.).show(|ui| {
            ui.label(&self.text).width(100.);
            ui.block()
                .width(30.)
                .height(10.)
                .background(Paint::rgba(200, 40, 40, 255));
        });
    }
}
enum Memory {
    #[cfg(target_os = "macos")]
    Metal(OffscreenTexture),
    Cpu(Vec<u8>),
}
impl Memory {
    #[cfg_attr(not(target_os = "macos"), expect(unused_variables))]
    fn new(renderer: &mut Renderer) -> Self {
        #[cfg(target_os = "macos")]
        if let Some(metal) = renderer.metal() {
            return Self::Metal(OffscreenTexture::new(metal, SIZE).unwrap());
        }
        Self::Cpu(vec![0; (SIZE[0] * SIZE[1] * 4) as usize])
    }
    fn draw(
        &mut self,
        renderer: &mut Renderer,
        canvas: &mut Canvas,
        size: [u32; 2],
    ) -> Result<Option<FrameCounts>, GraphicsError> {
        let pixels = match self {
            #[cfg(target_os = "macos")]
            Self::Metal(texture) => return renderer.draw(canvas, size, 1., texture.target()),
            Self::Cpu(pixels) => pixels,
        };
        let target = CpuTarget {
            pixels,
            stride: SIZE[0] as usize * 4,
            format: Format::Rgba,
            age: 1,
            newest: None,
            is_layer: false,
        };
        renderer.draw(canvas, size, 1., target)
    }
}
struct Test {
    renderer: Renderer,
    canvases: [Canvas; 2],
    targets: [Memory; 2],
    text: Value<String>,
    video: VideoWriter,
}
impl Test {
    /// Two windows with one entity. The first one also has a video.
    fn new(graphics: Graphics) -> Self {
        let mut engine = Engine::new();
        engine.load_font(FONT.to_vec()).unwrap();
        let mut renderer = Renderer::new(engine, graphics).unwrap();
        let text = Value::new("One".to_owned());
        let view = Entity::new(Hud { text: text.clone() });
        let (stream, video) = VideoStream::new(VideoId(1), || ());
        let mut streams = [Some(Rc::new(stream)), None].into_iter();
        let canvases = [(); 2].map(|()| {
            let window = Window::new(&view, SIZE.map(|v| v as f32), 1.);
            Canvas::new(window, streams.next().flatten())
        });
        let targets = [(); 2].map(|()| Memory::new(&mut renderer));
        Self {
            renderer,
            canvases,
            targets,
            text,
            video,
        }
    }
    fn draw(&mut self, at: usize) -> Result<Option<FrameCounts>, GraphicsError> {
        self.targets[at].draw(&mut self.renderer, &mut self.canvases[at], SIZE)
    }
    /// The size of the target is wrong, which the backend refuses.
    fn fail(&mut self, at: usize) -> GraphicsError {
        // The CPU can draw a frame that is smaller than its target.
        let size = SIZE.map(|v| v + 1);
        (self.targets[at])
            .draw(&mut self.renderer, &mut self.canvases[at], size)
            .unwrap_err()
    }
    fn pictures(&mut self) -> [Vec<u8>; 2] {
        #[cfg(target_os = "macos")]
        let renderer = &mut self.renderer;
        self.targets.each_ref().map(|target| match target {
            #[cfg(target_os = "macos")]
            Memory::Metal(texture) => texture.read(renderer.metal().unwrap()),
            Memory::Cpu(pixels) => pixels.clone(),
        })
    }
}
fn picture(luma: u8) -> Picture {
    Picture {
        size: [32, 16],
        luma: vec![luma; 32 * 16],
        chroma: vec![128; 32 * 8],
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_new_picture_runs_no_view_and_no_layout_with_metal() {
    a_new_picture_runs_no_view_and_no_layout(Graphics::Metal);
}
#[test]
fn a_new_picture_runs_no_view_and_no_layout_with_the_cpu() {
    a_new_picture_runs_no_view_and_no_layout(Graphics::Cpu);
}
fn a_new_picture_runs_no_view_and_no_layout(graphics: Graphics) {
    let mut t = Test::new(graphics);
    assert!(t.draw(0).unwrap().is_some() && t.draw(1).unwrap().is_some());
    assert!(!t.canvases[0].needs_frame());
    // Nothing changed, so nothing is drawn.
    assert_eq!(t.draw(0), Ok(None));
    let before = t.pictures();
    t.video.send(picture(200));
    assert!(t.canvases[0].needs_frame() && !t.canvases[1].needs_frame());
    let counts = t.draw(0).unwrap().unwrap();
    let expected = FrameCounts {
        draws: 1,
        ..FrameCounts::default()
    };
    assert_eq!(counts, expected);
    let after = t.pictures();
    assert!(before[0] != after[0] && before[1] == after[1]);
    // A picture and a value that waited together are one frame.
    t.video.send(picture(90));
    t.text.set("Two".into());
    let counts = t.draw(0).unwrap().unwrap();
    assert_eq!((counts.bindings, counts.parts), (1, 0));
    assert_eq!(t.draw(0), Ok(None));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn errors_restore_all_windows_and_end_when_they_go_on_with_metal() {
    errors_restore_all_windows_and_end_when_they_go_on(Graphics::Metal);
}
#[test]
fn errors_restore_all_windows_and_end_when_they_go_on_with_the_cpu() {
    errors_restore_all_windows_and_end_when_they_go_on(Graphics::Cpu);
}
fn errors_restore_all_windows_and_end_when_they_go_on(graphics: Graphics) {
    let mut t = Test::new(graphics);
    t.video.send(picture(200));
    for at in [0, 1] {
        t.draw(at).unwrap();
    }
    let before = t.pictures();
    // The first error keeps the backend. The second one replaces it, with the glyphs and the
    // last picture.
    for expected in [false, true] {
        let error = t.fail(1);
        let invalid = match graphics {
            #[cfg(target_os = "macos")]
            Graphics::Metal => MetalError::InvalidTarget.into(),
            _ => CpuError::InvalidTarget.into(),
        };
        assert_eq!(error, invalid);
        let is_new = t.renderer.recover(error, &mut t.canvases).unwrap();
        assert_eq!(is_new, expected);
        t.targets = [(); 2].map(|()| Memory::new(&mut t.renderer));
        for at in [0, 1] {
            assert!(t.canvases[at].needs_frame());
            assert!(t.draw(at).unwrap().is_some());
        }
        assert!(t.pictures() == before, "new backend: {is_new}");
    }
    let error = GraphicsError::from(CpuError::InvalidTarget);
    let mut tries = 0;
    while (t.renderer.recover(error.clone(), &mut t.canvases)).is_ok() {
        tries += 1;
        assert!(tries < 10, "the renderer never gives up");
    }
    assert_eq!(tries, 3);
}
