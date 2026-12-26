//! An application shader under an RXUI overlay. Run with --features wgpu.
//! The buttons change the renderer of the window. The picture stays the same.
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), rxui::AppError> {
    use rxui::*;
    App::new("org.example.viewport")
        .rendering(Rendering::Gpu)
        .run(|cx| {
            let (device, queue) = Rendering::wgpu_device().unwrap_or_else(desktop::own_device);
            // Make one image at startup. For a live viewport, keep the pipeline and
            // target on a worker and send back a new image when the scene changes.
            let view = desktop::Viewport(desktop::triangle(&device, &queue));
            cx.open_window(
                WindowOptions::new("Viewport").size([480., 360.]),
                &Entity::new(view),
            );
        })
}

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    use rxui::{render::wgpu, *};

    pub struct Viewport(pub Image);
    impl View for Viewport {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().fill().padding(16.).gap(12.).show(|ui| {
                ui.canvas(|this, c| {
                    let [w, h] = c.size();
                    c.image(&this.0, [0., 0., w, h], 12.);
                    c.circle(
                        [w * 0.5, h * 0.5],
                        9.,
                        Stroke::new(2., Color::rgb(255, 255, 255)),
                    );
                })
                .fill()
                .accessibility_label("Triangle with a target");
                ui.row().gap(8.).show(|ui| {
                    ui.button("CPU")
                        .on_click(|_, cx| cx.set_rendering(Rendering::Cpu));
                    ui.button("GPU")
                        .on_click(|_, cx| cx.set_rendering(Rendering::Gpu));
                });
            });
        }
    }

    pub fn own_device() -> (wgpu::Device, wgpu::Queue) {
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&Default::default())).expect("a GPU");
        pollster::block_on(adapter.request_device(&Default::default())).expect("a wgpu device")
    }

    pub fn triangle(device: &wgpu::Device, queue: &wgpu::Queue) -> Image {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Viewport"),
            size: wgpu::Extent3d {
                width: 448,
                height: 288,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                r#"
                @vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
                    let p = array(vec2f(-0.65, -0.7), vec2f(0.65, -0.7), vec2f(0, 0.79));
                    return vec4f(p[i], 0, 1);
                }
                @fragment fn fragment(@builtin(position) p: vec4f) -> @location(0) vec4f {
                    return mix(vec4f(0.05, 0.85, 0.6, 1), vec4f(0.15, 0.2, 1, 1), p.y / 288.0);
                }
            "#
                .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: None,
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let view = target.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.012,
                            g: 0.025,
                            b: 0.055,
                            a: 1.,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        Image::from_wgpu(device, queue, &target).expect("the finished triangle")
    }

    #[test]
    #[ignore = "requires a native GPU"]
    fn the_shader_and_the_overlay_are_both_visible() {
        let (device, queue) = own_device();
        let mut t = TestUi::new(Viewport(triangle(&device, &queue)), [480., 360.]);
        let rect = t.find((Role::Image, "Triangle with a target")).rect;
        let [x, y, w, h] = rect;
        let center = [(x + w * 0.5) as u32, (y + h * 0.5) as u32];
        let frame = t.picture(1.);
        assert!(frame.pixel(center)[2] > 150);
        assert!(frame.pixel([center[0] + 9, center[1]])[0] > 200);
        assert!(frame.pixel([32, 32])[2] < 100);
    }
}
