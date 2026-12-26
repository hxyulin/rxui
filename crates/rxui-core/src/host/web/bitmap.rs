//! A canvas that the CPU draws.
use super::{WebError, renderer::WindowCanvas, translate::write_straight};
use crate::cpu::{Area, CpuTarget, Format};
use wasm_bindgen::{Clamped, JsCast, JsValue};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData, js_sys::Reflect};

/// The pixels of a canvas. One picture is enough, because the browser copies what changed before
/// it gives control back.
#[derive(Debug)]
pub struct Bitmap {
    element: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    /// The page shows through where no element is.
    is_above: bool,
    size: [u32; 2],
    pixels: Vec<u32>,
    /// `pixels` has the last frame.
    is_current: bool,
    /// An area with straight alpha.
    straight: Vec<u32>,
}
impl Bitmap {
    /// Takes the canvas, or returns `None` if it already belongs to WebGL or WebGPU.
    pub fn new(element: &HtmlCanvasElement, is_above: bool) -> Result<Option<Self>, JsValue> {
        let options = web_sys::js_sys::Object::new();
        Reflect::set(&options, &"alpha".into(), &is_above.into())?;
        // The browser then keeps the canvas in its own memory. In Chromium, a frame that changes
        // everything needs a fifth of the CPU time, and a small change needs the same.
        Reflect::set(&options, &"willReadFrequently".into(), &true.into())?;
        let context = element.get_context_with_context_options("2d", &options)?;
        Ok(context.map(|context| Self {
            element: element.clone(),
            context: context.unchecked_into(),
            is_above,
            size: [0; 2],
            pixels: Vec::new(),
            is_current: false,
            straight: Vec::new(),
        }))
    }
    /// Lets `draw` change the pixels, and shows where `canvas` then has other ones. `draw`
    /// returns `None` if it did nothing.
    pub fn draw<R, E: Into<WebError>>(
        &mut self,
        size: [u32; 2],
        canvas: &mut WindowCanvas,
        draw: impl FnOnce(&mut WindowCanvas, CpuTarget<'_>) -> Result<Option<R>, E>,
    ) -> Result<Option<R>, WebError> {
        if size != self.size {
            self.size = size;
            self.is_current = false;
            self.pixels.clear();
            self.pixels.resize(size[0] as usize * size[1] as usize, 0);
            // This also clears the canvas.
            self.element.set_width(size[0]);
            self.element.set_height(size[1]);
        }
        let target = CpuTarget {
            pixels: bytemuck::cast_slice_mut(&mut self.pixels),
            stride: size[0] as usize * 4,
            format: Format::Rgba,
            age: self.is_current.into(),
            newest: None,
            is_layer: false,
        };
        let was_current = std::mem::take(&mut self.is_current);
        let drawn = draw(canvas, target).map_err(Into::into)?;
        // Without a change, the pixels are still those of the last frame.
        self.is_current = drawn.is_some() || was_current;
        if drawn.is_some() {
            match was_current {
                true => self.show(canvas.damage())?,
                false => self.show_all()?,
            }
        }
        Ok(drawn)
    }
    /// Gives all pixels to the browser again, after it lost them.
    pub fn show_all(&mut self) -> Result<(), JsValue> {
        self.show(&[Area([0, 0, self.size[0] as i32, self.size[1] as i32])])
    }
    fn show(&mut self, areas: &[Area]) -> Result<(), JsValue> {
        let width = self.size[0] as usize;
        for &area in areas.iter().filter(|a| !a.is_empty()) {
            let Area([left, top, right, bottom]) = area;
            let [x, y] = [left, top].map(f64::from);
            if !self.is_above {
                // The browser reads directly from the memory of the program.
                let rows = &self.pixels[top as usize * width..bottom as usize * width];
                let image = image(rows, width as u32)?;
                self.context
                    .put_image_data_with_dirty_x_and_dirty_y_and_dirty_width_and_dirty_height(
                        &image,
                        0.,
                        y,
                        x,
                        0.,
                        f64::from(right - left),
                        f64::from(bottom - top),
                    )?;
                continue;
            }
            self.straight.clear();
            for row in self.pixels[top as usize * width..bottom as usize * width].chunks(width) {
                write_straight(&row[left as usize..right as usize], &mut self.straight);
            }
            let image = image(&self.straight, (right - left) as u32)?;
            self.context.put_image_data(&image, x, y)?;
        }
        Ok(())
    }
}
fn image(pixels: &[u32], width: u32) -> Result<ImageData, JsValue> {
    ImageData::new_with_u8_clamped_array(Clamped(bytemuck::cast_slice(pixels)), width)
}
