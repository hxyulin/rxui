use super::image_gpu_tests::{Page, pixels, read_pixel};
use super::*;
use crate::*;
use rxui_draw::{FramebufferOptions, wgpu};

/// The first frame, right after its pipelines started or without any other thread.
fn first_frame(graphics: &GraphicsContext, background: bool) -> Vec<u8> {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
    let mut target = graphics
        .create_framebuffer(FramebufferOptions::new(64, 64).usage(usage))
        .unwrap();
    let format = target.render_format();
    let mut painter = UiPainter::with_graphics(graphics);
    if background {
        painter.prepare_in_background(&format).unwrap();
    }
    painter
        .register_font(&include_bytes!("../tests/fonts/SourceSans3-Regular.otf")[..])
        .unwrap();
    let mut runtime = Runtime::new();
    let page = column()
        .background([0., 0., 1., 1.])
        .child(label("Text").color([1., 1., 1., 1.]));
    let root = runtime.update(|cx| cx.new(|_| Page(page.into_element())));
    let mut ui = Ui::new(&mut runtime, root).unwrap();
    ui.prepare(&mut runtime, [64., 64.], &mut painter).unwrap();
    painter.prepare(&ui, &format, 1.).unwrap();
    let texture = target.color_texture().unwrap().clone();
    let mut frame = target.begin_frame().unwrap();
    let mut pass = (frame.render_pass().clear_color(wgpu::Color::BLACK))
        .begin()
        .unwrap();
    painter.paint(&ui, &mut pass, 1.).unwrap();
    drop(pass);
    let buffer = read_pixel(graphics, &mut frame, &texture);
    pixels(graphics, &buffer, frame.finish().unwrap())
}

#[test]
#[ignore = "requires a native GPU; run with --features native -- --ignored"]
fn the_first_frame_is_complete_while_threads_create_its_pipelines() {
    let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
    let expected = first_frame(&graphics, false);
    assert!(expected.as_chunks::<4>().0.contains(&[255; 4]), "no text");
    assert!(first_frame(&graphics, true) == expected);
    assert!(graphics.take_gpu_events().is_empty());
}
