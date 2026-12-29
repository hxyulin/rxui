//! Views inside of another program, without a window.
use rxui::{
    Color, Entity, PointerButton, ScrollBars, ScrollHandle, Spring, TestUi, Transform, Ui, Value,
    View,
    embed::{Embedded, Painter},
    render::{
        cpu::{CpuTarget, Format},
        engine::Engine,
    },
    theme,
};
use std::time::Duration;

/// A blue button in the middle of nothing.
struct Panel(Value<u32>);
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(10.).show(|ui| {
            ui.button("More")
                .width(80.)
                .height(30.)
                .background(Color::rgba(0, 0, 255, 255))
                .on_click(|this, _| this.0.update(|n| *n += 1));
        });
    }
}
fn engine() -> Engine {
    Engine::new()
}
fn target(pixels: &mut [u8], width: usize) -> CpuTarget<'_> {
    CpuTarget {
        pixels,
        stride: width * 4,
        format: Format::Rgba,
        age: 0,
        newest: None,
        is_layer: false,
    }
}

#[test]
fn a_test_sees_the_picture_that_a_program_gets() {
    let count = Value::new(0);
    let entity = Entity::new_with(|_| Panel(count.clone()));
    let mut painter = Painter::cpu(engine());
    let mut panel = Embedded::new(&entity, [100., 50.], 2.);
    assert!(panel.needs_frame());
    assert_eq!(panel.physical_size(), [200, 100]);
    let mut pixels = vec![9; 200 * 100 * 4];
    panel.draw(&mut painter, target(&mut pixels, 200)).unwrap();
    assert!(!panel.needs_frame());
    assert_eq!(pixels[..4], [0; 4], "nothing is behind the elements");

    // A window has a color of the theme behind everything.
    panel.set_background(theme::BACKGROUND);
    assert!(panel.needs_frame());
    panel.draw(&mut painter, target(&mut pixels, 200)).unwrap();
    let mut ui = TestUi::with_engine(&entity, [100., 50.], engine());
    let picture = ui.picture(2.);
    assert_eq!(picture.size, [200, 100]);
    assert_eq!(picture.pixel([30, 30]), [0, 0, 255, 255]);
    assert!(picture.pixels == pixels);
}

#[test]
fn a_target_of_another_size_fails_until_the_next_right_one() {
    let entity = Entity::new_with(|_| Panel(Value::new(0)));
    let mut painter = Painter::cpu(engine());
    let mut panel = Embedded::new(&entity, [100., 50.], 1.);
    let mut small = vec![0; 40];
    assert!(panel.draw(&mut painter, target(&mut small, 100)).is_err());
    assert!(panel.needs_frame());
    let mut pixels = vec![0; 100 * 50 * 4];
    panel.draw(&mut painter, target(&mut pixels, 100)).unwrap();
    assert_eq!(pixels[(20 * 100 + 20) * 4..][..4], [0, 0, 255, 255]);
}

#[test]
fn a_program_gives_the_time() {
    struct Later(Value<bool>);
    impl View for Later {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("Wait").width(10.).height(10.).on_click(|_, cx| {
                cx.after(Duration::from_secs(2), |this, _| this.0.set(true))
                    .detach();
            });
        }
    }
    let done = Value::new(false);
    let entity = Entity::new_with(|_| Later(done.clone()));
    let mut painter = Painter::cpu(engine());
    let mut panel = Embedded::new(&entity, [10., 10.], 1.);
    let mut pixels = vec![0; 400];
    panel.set_time(Duration::from_secs(5));
    panel.draw(&mut painter, target(&mut pixels, 10)).unwrap();
    panel.pointer_moved([5., 5.]);
    panel.pointer_pressed(PointerButton::Primary);
    panel.pointer_released(PointerButton::Primary);
    assert_eq!(panel.wakes_at(), Some(Duration::from_secs(7)));
    panel.draw(&mut painter, target(&mut pixels, 10)).unwrap();
    assert!(!panel.needs_frame());
    panel.set_time(Duration::from_secs(7));
    assert!(panel.needs_frame());
    panel.draw(&mut painter, target(&mut pixels, 10)).unwrap();
    assert!(done.get());
}

#[test]
fn an_idle_host_wakes_for_values_and_transitions() {
    struct BoxView(Value<f32>, Value<f32>);
    impl View for BoxView {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block()
                .width(&self.0)
                .height(8.)
                .background(Color::rgb(255, 0, 0))
                .transition(Spring::default())
                .opacity(&self.1);
        }
    }
    let width = Value::new(4.);
    let opacity = Value::new(1.);
    let view = Entity::new(BoxView(width.clone(), opacity.clone()));
    let mut panel = Embedded::new(&view, [16., 8.], 1.);
    let mut painter = Painter::cpu(engine());
    let mut pixels = vec![0; 16 * 8 * 4];
    let mut now = Duration::from_secs(1);
    panel.set_time(now);
    panel.draw(&mut painter, target(&mut pixels, 16)).unwrap();
    for moving_value in [true, false] {
        if moving_value {
            width.animate_to(12., Spring::default());
        } else {
            opacity.set(0.25);
        }
        panel.draw(&mut painter, target(&mut pixels, 16)).unwrap();
        let next = panel.wakes_at().expect("motion needs another frame");
        assert!(next > now);
        panel.set_time(next);
        assert!(panel.needs_frame());
        panel.draw(&mut painter, target(&mut pixels, 16)).unwrap();
        now += Duration::from_secs(5);
        panel.set_time(now);
        panel.draw(&mut painter, target(&mut pixels, 16)).unwrap();
        assert_eq!(panel.wakes_at(), None);
    }
}

#[test]
fn an_idle_host_wakes_to_hide_overlay_scrollbars() {
    struct Pane(ScrollHandle);
    impl View for Pane {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll()
                .bars(ScrollBars::Overlay)
                .scroll_handle(&self.0)
                .fill()
                .show(|ui| {
                    ui.block().width(80.).height(400.);
                });
        }
    }
    let scroll = ScrollHandle::new();
    let view = Entity::new(Pane(scroll.clone()));
    let mut panel = Embedded::new(&view, [100., 100.], 1.);
    let mut painter = Painter::cpu(engine());
    let mut pixels = vec![0; 100 * 100 * 4];
    panel.set_time(Duration::from_secs(1));
    panel.draw(&mut painter, target(&mut pixels, 100)).unwrap();
    scroll.scroll_to_end();
    panel.draw(&mut painter, target(&mut pixels, 100)).unwrap();
    let next = panel.wakes_at().expect("the bars hide after scrolling");
    assert!(next > Duration::from_secs(1));
    panel.set_time(next);
    assert!(panel.needs_frame());
    panel.draw(&mut painter, target(&mut pixels, 100)).unwrap();
    assert_eq!(panel.wakes_at(), None);
}

#[test]
fn a_scaled_target_and_its_pixels_move_together() {
    struct Shape {
        x: Value<f32>,
        hit: Value<Option<u32>>,
    }
    impl View for Shape {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|this, canvas| {
                canvas.transformed(Transform::offset([this.x.get(), 4.]), |c| {
                    c.target(7, |c| {
                        c.fill_rect([0., 0., 8., 8.], 0., Color::rgb(255, 0, 0))
                    });
                });
            })
            .fill()
            .on_pointer_down(|this, e, _| this.hit.set(e.target));
        }
    }
    let x = Value::new(0.);
    let hit = Value::new(None);
    let view = Entity::new(Shape {
        x: x.clone(),
        hit: hit.clone(),
    });
    let mut panel = Embedded::new(&view, [40., 16.], 1.);
    let mut painter = Painter::cpu(engine());
    for (scale, left) in [(1, 4), (2, 24), (1, 4)] {
        panel.resize([40., 16.], scale as f32);
        x.set(left as f32);
        let stride = 40 * scale * 4;
        let mut pixels = vec![0; stride * 16 * scale];
        panel
            .draw(&mut painter, target(&mut pixels, 40 * scale))
            .unwrap();
        for px in [8, 28] {
            let offset = (8 * stride + px * 4) * scale;
            let inside = px == left + 4;
            assert_eq!(pixels[offset], if inside { 255 } else { 0 });
            hit.set(Some(99));
            panel.pointer_moved([px as f32, 8.]);
            panel.pointer_pressed(PointerButton::Primary);
            panel.pointer_released(PointerButton::Primary);
            assert_eq!(hit.get(), inside.then_some(7));
        }
    }
}

#[cfg(feature = "wgpu")]
mod wgpu_program {
    use super::*;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    const SIZE: [u32; 2] = [256, 128];
    /// Where the program shows the panel, in physical pixels.
    const PLACE: [u32; 2] = [64, 16];
    const PANEL: [u32; 2] = [128, 64];
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
    const SHADER: &str = "
        @group(0) @binding(0) var picture: texture_2d<f32>;
        @vertex fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
            return vec4f(f32(i & 1) * 4. - 1., f32(i >> 1) * 4. - 1., 0., 1.);
        }
        @fragment fn above(@builtin(position) at: vec4f) -> @location(0) vec4f {
            return textureLoad(picture, vec2i(at.xy) - vec2i(64, 16), 0);
        }";

    fn texture(device: &wgpu::Device, size: [u32; 2], usage: wgpu::TextureUsages) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    /// A program with a red picture, which shows a panel above it.
    struct Program {
        device: wgpu::Device,
        queue: wgpu::Queue,
        errors: Arc<Mutex<Vec<String>>>,
        screen: wgpu::Texture,
        panel: wgpu::Texture,
        pipeline: wgpu::RenderPipeline,
    }
    /// Holds back the other tests with a device. A driver for Linux can hang if one thread destroys a
    /// device while another one makes its own. Take it first, so that it goes last.
    fn one_at_a_time() -> MutexGuard<'static, ()> {
        static TURN: Mutex<()> = Mutex::new(());
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }
    impl Program {
        fn new() -> Self {
            let graphics =
                pollster::block_on(rxui_draw_02::GraphicsContext::headless()).expect("a GPU");
            let (device, queue) = (graphics.device().clone(), graphics.queue().clone());
            let errors = Arc::<Mutex<Vec<String>>>::default();
            device.on_uncaptured_error({
                let errors = errors.clone();
                Arc::new(move |error: wgpu::Error| {
                    errors.lock().unwrap().push(error.to_string());
                })
            });
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
            let screen = texture(&device, SIZE, usage | wgpu::TextureUsages::COPY_SRC);
            let panel = texture(&device, PANEL, usage | wgpu::TextureUsages::TEXTURE_BINDING);
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(SHADER.into()),
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: None,
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: None,
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
            Self {
                device,
                queue,
                errors,
                screen,
                panel,
                pipeline,
            }
        }
        /// Draws the own picture and the texture of the panel, and reads the screen.
        fn frame(&self) -> impl Fn([u32; 2]) -> [u8; 4] {
            let view = |texture: &wgpu::Texture| texture.create_view(&Default::default());
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view(&self.panel)),
                }],
            });
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(SIZE[0] * SIZE[1] * 4),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut commands = self.device.create_command_encoder(&Default::default());
            {
                let mut pass = commands.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view(&self.screen),
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.set_scissor_rect(PLACE[0], PLACE[1], PANEL[0], PANEL[1]);
                pass.draw(0..3, 0..1);
            }
            commands.copy_texture_to_buffer(
                self.screen.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(SIZE[0] * 4),
                        rows_per_image: None,
                    },
                },
                self.screen.size(),
            );
            self.queue.submit([commands.finish()]);
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, |result| result.unwrap());
            self.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            let pixels = buffer.slice(..).get_mapped_range().unwrap().to_vec();
            move |[x, y]| {
                let start = ((y * SIZE[0] + x) * 4) as usize;
                pixels[start..start + 4].try_into().unwrap()
            }
        }
    }

    /// Says how often it was clicked with its color.
    struct Lamp(Value<bool>);
    impl View for Lamp {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let size = ui.window_size();
            ui.column().padding(8.).show(|ui| {
                ui.column()
                    .pressable()
                    .width(size[0] - 16.)
                    .height(size[1] - 16.)
                    .background(self.0.derive(|on| match *on {
                        true => Color::rgba(0, 255, 0, 255),
                        false => Color::rgba(0, 0, 255, 255),
                    }))
                    .on_click(|this, _| this.0.toggle())
                    .show(|_| {});
            });
        }
    }

    #[test]
    fn a_program_shows_a_panel_above_its_picture() {
        let _turn = one_at_a_time();
        let program = Program::new();
        let entity = Entity::new_with(|_| Lamp(Value::new(false)));
        let mut painter = Painter::wgpu(engine(), &program.device, &program.queue);
        let mut panel = Embedded::new(&entity, PANEL.map(|side| side as f32 / 2.), 2.);
        assert_eq!(panel.physical_size(), PANEL);
        let view = program.panel.create_view(&Default::default());
        const RED: [u8; 4] = [255, 0, 0, 255];
        // In the panel, 16 physical pixels at each side are empty.
        let (outside, border, inside) = ([10, 10], [70, 20], [128, 48]);

        panel.draw(&mut painter, &view).unwrap();
        let pixel = program.frame();
        assert_eq!(pixel(outside), RED);
        assert_eq!(pixel(border), RED, "the panel is transparent there");
        assert_eq!(pixel(inside), [0, 0, 255, 255]);
        assert!(!panel.needs_frame());

        // The program turns its places into places of the panel.
        let mut click = |panel: &mut Embedded<_>, at: [u32; 2]| {
            panel.pointer_moved([0, 1].map(|i| (at[i] as f32 - PLACE[i] as f32) / 2.));
            panel.pointer_pressed(PointerButton::Primary);
            panel.pointer_released(PointerButton::Primary);
            if panel.needs_frame() {
                panel.draw(&mut painter, &view).unwrap();
            }
            program.frame()(inside)
        };
        assert_eq!(click(&mut panel, border), [0, 0, 255, 255]);
        assert_eq!(click(&mut panel, inside), [0, 255, 0, 255]);
        assert_eq!(*program.errors.lock().unwrap(), [""; 0]);
    }

    #[test]
    fn errors_go_to_the_one_who_made_them() {
        let _turn = one_at_a_time();
        let program = Program::new();
        let entity = Entity::new_with(|_| Lamp(Value::new(false)));
        let mut painter = Painter::wgpu(engine(), &program.device, &program.queue);
        let mut panel = Embedded::new(&entity, PANEL.map(|side| side as f32), 1.);
        // Nobody can draw into this one.
        let wrong = texture(&program.device, PANEL, wgpu::TextureUsages::TEXTURE_BINDING);
        let wrong = wrong.create_view(&Default::default());
        assert!(panel.draw(&mut painter, &wrong).is_err());
        assert_eq!(program.errors.lock().unwrap().len(), 0);
        assert!(panel.needs_frame());
        let view = program.panel.create_view(&Default::default());
        panel.draw(&mut painter, &view).unwrap();
        assert_eq!(program.frame()([128, 48]), [0, 0, 255, 255]);

        // A mistake of the program.
        texture(&program.device, [0, 0], wgpu::TextureUsages::COPY_SRC);
        assert_eq!(program.errors.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_panel_goes_on_with_another_device() {
        let _turn = one_at_a_time();
        let [old, new] = [Program::new(), Program::new()];
        let entity = Entity::new_with(|_| Lamp(Value::new(false)));
        let mut painter = Painter::wgpu(engine(), &old.device, &old.queue);
        let mut panel = Embedded::new(&entity, PANEL.map(|side| side as f32), 1.);
        let view = |program: &Program| program.panel.create_view(&Default::default());
        panel.draw(&mut painter, &view(&old)).unwrap();
        painter.set_device(&new.device, &new.queue);
        panel.draw(&mut painter, &view(&new)).unwrap();
        assert_eq!(new.frame()([128, 48]), [0, 0, 255, 255]);
        assert_eq!(new.errors.lock().unwrap().len(), 0);
    }
}
