//! Keep the arboard connection alive to serve selections on Linux. Wayland
//! text uses the seat of the window even without a data control protocol.
use crate::{Image, edit::Clipboard};
use std::path::PathBuf;

pub(super) struct Desktop {
    text: Option<Box<dyn Clipboard>>,
    board: Option<arboard::Clipboard>,
}
impl Desktop {
    pub fn new(text: Option<Box<dyn Clipboard>>) -> Self {
        Self { text, board: None }
    }
    fn open(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        match &mut self.board {
            Some(board) => Ok(board),
            slot => Ok(slot.insert(arboard::Clipboard::new()?)),
        }
    }
}
impl Clipboard for Desktop {
    fn read(&mut self) -> Option<String> {
        if let Some(text) = &mut self.text {
            return text.read();
        }
        self.open().ok()?.get_text().ok()
    }
    fn write(&mut self, text: &str) -> bool {
        if let Some(board) = &mut self.text {
            return board.write(text);
        }
        self.open()
            .and_then(|b| b.set_text(text))
            .inspect_err(|error| log::warn!("the clipboard did not take a text: {error}"))
            .is_ok()
    }
    fn read_image(&mut self) -> Option<Image> {
        let image = self.open().ok()?.get_image().ok()?;
        let size = [image.width.try_into().ok()?, image.height.try_into().ok()?];
        Image::from_rgba(size, image.bytes.into_owned()).ok()
    }
    fn write_image(&mut self, image: &Image) -> bool {
        let [width, height] = image.size();
        self.open()
            .and_then(|b| {
                b.set_image(arboard::ImageData {
                    width: width as usize,
                    height: height as usize,
                    bytes: image.straight_pixels().into(),
                })
            })
            .is_ok()
    }
    fn read_files(&mut self) -> Option<Vec<PathBuf>> {
        self.open()
            .ok()?
            .get()
            .file_list()
            .ok()
            .filter(|v| !v.is_empty())
    }
    fn write_files(&mut self, files: &[PathBuf]) -> bool {
        self.open().and_then(|b| b.set().file_list(files)).is_ok()
    }
}
