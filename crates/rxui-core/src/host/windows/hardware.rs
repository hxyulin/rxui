//! Stands in for pictures in the memory of a decoder, which nothing here can show yet. No value of
//! these types exists.
use crate::host::hardware::VideoError;
use std::{convert::Infallible, marker::PhantomData};

/// The place of a picture of a decoder. Windows has none yet, so
/// [`VideoWriter::import`](crate::video::VideoWriter::import) cannot be called there. Use
/// [`VideoWriter::send`](crate::video::VideoWriter::send).
#[derive(Clone, Copy, Debug)]
pub struct HardwarePicture<'a> {
    _never: Infallible,
    _picture: PhantomData<&'a ()>,
}
#[derive(Debug)]
pub(in crate::host) struct Buffer(Infallible);
impl Buffer {
    pub fn size(&self) -> [u32; 2] {
        match self.0 {}
    }
}
pub(in crate::host) struct Importer(Infallible);
impl Importer {
    pub fn import(&self, _: HardwarePicture<'_>) -> Result<Buffer, VideoError> {
        match self.0 {}
    }
}
