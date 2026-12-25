//! Memory of a card in the content of a window, without a window.
use super::super::{
    Importer, card,
    dmabuf::{Colors, Dmabuf, DmabufFormat, DmabufPlane, Matrix},
};
use crate::{
    Entity, Rendering, Ui, View, Window,
    engine::Engine,
    host::{
        Renderer, VideoError, WindowCanvas,
        video::{Picture, VideoStream, VideoWriter},
    },
    scene::VideoId,
};
use std::{
    os::fd::AsFd as _,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

const SIZE: [u32; 2] = [256, 128];

struct Empty;
impl View for Empty {
    fn build(&self, _: &mut Ui<'_, Self>) {}
}
struct Counted(Arc<AtomicU32>);
impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}
/// Differs in each row and column.
fn picture() -> Picture {
    let [width, height] = SIZE.map(|v| v as usize);
    Picture {
        size: SIZE,
        luma: (0..width * height)
            .map(|i| (20 + i % width / 2 + i / width / 2) as u8)
            .collect(),
        chroma: (0..width * height / 2)
            .map(|i| (90 + i % 2 * 40 + i / width / 2) as u8)
            .collect(),
    }
}
fn memory(card: &std::path::Path) -> std::io::Result<card::Memory> {
    let mut memory = card::Memory::new(card, [SIZE[0], SIZE[1] / 2 * 3])?;
    let (stride, picture) = (memory.stride as usize, picture());
    let rows = [&picture.luma, &picture.chroma].into_iter();
    let rows = rows.flat_map(|plane| plane.as_chunks::<{ SIZE[0] as usize }>().0);
    for (to, from) in memory.pixels.chunks_exact_mut(stride).zip(rows) {
        to[..from.len()].copy_from_slice(from);
    }
    Ok(memory)
}
fn vendor_of(card: &std::path::Path) -> Option<u32> {
    let name = card.file_name()?.to_str()?;
    let text = std::fs::read_to_string(format!("/sys/class/drm/{name}/device/vendor")).ok()?;
    u32::from_str_radix(text.trim().strip_prefix("0x")?, 16).ok()
}
fn import(
    writer: &VideoWriter,
    memory: &card::Memory,
    modifier: u64,
    colors: Colors,
) -> Result<crate::host::VideoBuffer, VideoError> {
    writer.import(&Dmabuf {
        size: SIZE,
        format: DmabufFormat {
            format: DmabufFormat::NV12,
            modifier,
        },
        planes: &[0, memory.stride * SIZE[1]].map(|offset| DmabufPlane {
            file: memory.file.as_fd(),
            offset,
            stride: memory.stride,
        }),
        colors: Some(colors),
    })
}
/// Draws a frame and returns its pixels, or `None` if nothing changed.
fn draw(renderer: &mut Renderer, (canvas, window): &mut (WindowCanvas, Window)) -> Option<Vec<u8>> {
    let gpu = renderer.gpu().unwrap();
    let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
    let size = wgpu::Extent3d {
        width: SIZE[0],
        height: SIZE[1],
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&Default::default());
    renderer.draw(canvas, window, SIZE, 1., &view).unwrap()?;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(SIZE[0] * SIZE[1] * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE[0] * 4),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    Some(buffer.slice(..).get_mapped_range().unwrap().to_vec())
}

#[test]
#[ignore = "requires a native GPU and its card; run with -- --ignored"]
fn wgpu_draws_the_memory_of_a_card() {
    let mut renderer = Renderer::new(Engine::new(), Rendering::Gpu).unwrap();
    let importer = renderer.gpu().unwrap().importer().clone();
    let vendor = renderer.gpu().unwrap().adapter.get_info().vendor;
    println!("{:?}", importer.formats());
    let (stream, writer) = VideoStream::for_content(VideoId(1), Importer::Gpu(importer), || ());
    let window = Window::new(&Entity::new(Empty), SIZE.map(|v| v as f32), 1.);
    let mut shown = (WindowCanvas::new(Some(Rc::new(stream))), window);
    writer.send(picture());
    let right = draw(&mut renderer, &mut shown).unwrap();
    let returned = Arc::new(AtomicU32::new(0));
    let count = || returned.load(Ordering::Relaxed);
    let mut tried = 0;
    for path in card::all() {
        // The driver may take memory of another card and lose the device later.
        if vendor_of(&path) != Some(vendor) {
            continue;
        }
        let Ok(memory) = memory(&path) else { continue };
        let refused = import(&writer, &memory, 0x7f00_0000_0000_0001, Colors::BT709);
        assert!(matches!(
            refused,
            Err(VideoError::Format | VideoError::NoPlace)
        ));
        let buffer = match import(&writer, &memory, 0, Colors::BT709) {
            Ok(buffer) => buffer,
            Err(refusal) => {
                println!("{}: {refusal}", path.display());
                continue;
            }
        };
        let strange = Colors {
            matrix: Matrix::Bt601,
            is_full_range: false,
        };
        let refused = import(&writer, &memory, 0, strange);
        assert_eq!(refused.unwrap_err(), VideoError::Colors);
        let before = count();
        for index in 0..5 {
            writer.show(&buffer, Counted(returned.clone())).unwrap();
            let pixels = draw(&mut renderer, &mut shown).unwrap();
            assert!(pixels == right, "{} shows something else", path.display());
            renderer.free_finished();
            assert_eq!(count(), before + index);
        }
        // A new device reads the same memory again.
        let error = crate::host::GraphicsError::from(crate::cpu::CpuError::InvalidTarget);
        while !(renderer.recover(error.clone(), [&mut shown.0])).unwrap() {}
        assert!(draw(&mut renderer, &mut shown).unwrap() == right);
        // Later buffers are for the new device.
        import(&writer, &memory, 0, Colors::BT709).unwrap();
        writer.send(picture());
        assert!(draw(&mut renderer, &mut shown).unwrap() == right);
        renderer.free_finished();
        assert_eq!(count(), before + 5);
        println!("{}: works", path.display());
        tried += 1;
    }
    println!("{tried} cards");
}
