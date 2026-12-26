//! A panel of RXUI in a program that has a window and draws with wgpu itself.
//!
//! The panel draws into a texture, and the program puts it above its own picture. The program
//! passes on the pointer, the wheel and the time.
//!
//! ```sh
//! cargo run -p rxui --features wgpu --example embed
//! ```
use rxui::{
    controls::slider,
    embed::{Embedded, Painter},
    render::{engine::Engine, webgpu::WebGpu},
    *,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent as Event},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId as Id},
};

/// The size and the place of the panel in the window.
const PANEL: [f32; 2] = [260., 150.];
const PLACE: [f32; 2] = [24., 24.];

/// Changes the color of the program.
struct Panel {
    /// Red, green and blue, from 0 to 1.
    color: [Value<f32>; 3],
}

impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .fill_width()
            .fill_height()
            .padding(16.)
            .gap(14.)
            .radius(theme::RADIUS_LARGE)
            .border(1.)
            .border_color(theme::BORDER)
            .background(theme::SURFACE)
            .show(|ui| {
                for (name, value) in ["Red", "Green", "Blue"].into_iter().zip(&self.color) {
                    ui.row().gap(12.).align(Align::Center).show(|ui| {
                        ui.label(name).width(48.);
                        ui.add(slider(value).step(0.01))
                            .fill_width()
                            .accessibility_label(name);
                    });
                }
            });
    }
}

/// Draws a texture into the area that the viewport covers.
const SHADER: &str = "
@group(0) @binding(0) var picture: texture_2d<f32>;
struct Corner { @builtin(position) at: vec4f, @location(0) uv: vec2f }
@vertex fn vertex(@builtin(vertex_index) i: u32) -> Corner {
    let uv = vec2f(vec2u((i << 1) & 2, i & 2));
    return Corner(vec4f(uv * vec2f(2, -2) + vec2f(-1, 1), 0, 1), uv);
}
@fragment fn fragment(corner: Corner) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(picture));
    return textureLoad(picture, vec2u(min(corner.uv, vec2f(0.9999)) * size), 0);
}";

struct Program {
    window: Arc<Window>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    /// The picture of the panel.
    texture: wgpu::Texture,
    color: [Value<f32>; 3],
    painter: Painter<WebGpu>,
    panel: Embedded<WebGpu>,
    start: Instant,
}

impl Program {
    fn new(window: Window) -> Self {
        let window = Arc::new(window);
        let size = window.inner_size();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone()).expect("a surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .expect("a GPU");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).expect("a device");
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("the surface fits the GPU");
        config.format = config.format.add_srgb_suffix();
        surface.configure(&device, &config);

        let color = [0.1, 0.2, 0.35].map(Value::new);
        let view = Entity::new(Panel {
            color: color.clone(),
        });
        let mut engine = Engine::new();
        engine.load_system_fonts();
        let panel = Embedded::new(&view, PANEL, window.scale_factor() as f32);
        Self {
            pipeline: pipeline(&device, config.format),
            texture: texture(&device, panel.physical_size()),
            painter: Painter::wgpu(engine, &device, &queue),
            window,
            device,
            queue,
            surface,
            config,
            color,
            panel,
            start: Instant::now(),
        }
    }
    fn resize(&mut self) {
        let size = self.window.inner_size();
        (self.config.width, self.config.height) = (size.width.max(1), size.height.max(1));
        self.surface.configure(&self.device, &self.config);
        self.panel.resize(PANEL, self.window.scale_factor() as f32);
        self.texture = texture(&self.device, self.panel.physical_size());
        self.window.request_redraw();
    }
    fn draw(&mut self) {
        use wgpu::CurrentSurfaceTexture::{Suboptimal, Success};
        self.panel.set_time(self.start.elapsed());
        let picture = self.texture.create_view(&Default::default());
        // An unchanged panel keeps its texture.
        if self.panel.needs_frame()
            && let Err(error) = self.panel.draw(&mut self.painter, &picture)
        {
            eprintln!("the panel cannot draw: {error}");
        }
        let (Success(frame) | Suboptimal(frame)) = self.surface.get_current_texture() else {
            return;
        };
        let target = frame.texture.create_view(&Default::default());
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&picture),
            }],
        });
        let [r, g, b] = [0, 1, 2].map(|i| f64::from(self.color[i].get()));
        let mut commands = self.device.create_command_encoder(&Default::default());
        {
            // The program would draw its own picture here.
            let mut pass = commands.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1. }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let scale = self.window.scale_factor() as f32;
            let [x, y] = PLACE.map(|at| (at * scale).round());
            let [width, height] = self.panel.physical_size().map(|side| side as f32);
            // A window smaller than the panel shows only the color.
            if x + width <= self.config.width as f32 && y + height <= self.config.height as f32 {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.set_viewport(x, y, width, height, 0., 1.);
                pass.draw(0..3, 0..1);
            }
        }
        self.queue.submit([commands.finish()]);
        self.window.pre_present_notify();
        self.queue.present(frame);
    }
    fn on_event(&mut self, event: &Event) {
        match event {
            Event::CursorMoved { position, .. } => {
                let at = position.to_logical::<f32>(self.window.scale_factor());
                self.panel.pointer_moved([at.x - PLACE[0], at.y - PLACE[1]]);
            }
            Event::CursorLeft { .. } => self.panel.pointer_left(),
            Event::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    _ => return,
                };
                match state {
                    ElementState::Pressed => self.panel.pointer_pressed(button),
                    ElementState::Released => self.panel.pointer_released(button),
                }
            }
            Event::MouseWheel { delta, .. } => {
                let [x, y] = match delta {
                    MouseScrollDelta::LineDelta(x, y) => [x * 40., y * 40.],
                    MouseScrollDelta::PixelDelta(by) => {
                        let by = by.to_logical::<f32>(self.window.scale_factor());
                        [by.x, by.y]
                    }
                };
                self.panel.wheel([x, y]);
            }
            _ => return,
        }
        if self.panel.needs_frame() {
            self.window.request_redraw();
        }
    }
}

fn texture(device: &wgpu::Device, [width, height]: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                format,
                // The colors of the panel are already multiplied with its alpha.
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[derive(Default)]
struct Events(Option<Program>);

impl ApplicationHandler for Events {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.0.is_none() {
            let options = Window::default_attributes().with_title("A program with a panel");
            let window = events.create_window(options).expect("a window");
            self.0 = Some(Program::new(window));
        }
    }
    fn window_event(&mut self, events: &ActiveEventLoop, _: Id, event: Event) {
        let Some(program) = &mut self.0 else {
            return;
        };
        match event {
            Event::CloseRequested => events.exit(),
            Event::Resized(_) | Event::ScaleFactorChanged { .. } => program.resize(),
            Event::RedrawRequested => program.draw(),
            event => program.on_event(&event),
        }
    }
    /// The panel can want a frame later, for example while something moves.
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(program) = &self.0 else {
            return;
        };
        let now = program.start.elapsed();
        match program.panel.wakes_at() {
            Some(time) if time <= now => program.window.request_redraw(),
            Some(time) => {
                let wait = (time - now).max(Duration::from_millis(1));
                events.set_control_flow(ControlFlow::WaitUntil(Instant::now() + wait));
            }
            None => events.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn main() -> Result<(), winit::error::EventLoopError> {
    EventLoop::new()?.run_app(&mut Events::default())
}

#[test]
fn a_slider_changes_the_color() {
    let color = [0., 0., 0.].map(Value::new);
    let mut t = TestUi::new(
        Panel {
            color: color.clone(),
        },
        PANEL,
    );
    t.click((Role::Slider, "Red"));
    assert!((color[0].get() - 0.5).abs() < 0.02);
    assert_eq!(t.unnamed(), []);
    assert_eq!(t.warnings(), []);
}
