//! Memory that the CPU and the GPU share.
use super::{Device, MetalError};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_metal::{MTLBuffer, MTLDevice, MTLResourceOptions};

/// A buffer in shared memory. Shaders only read it.
#[derive(Debug)]
pub(super) struct SharedBuffer {
    raw: Retained<ProtocolObject<dyn MTLBuffer>>,
    len: usize,
}
impl SharedBuffer {
    /// Creates a buffer of zeros.
    pub fn new(device: &Device, len: usize) -> Result<Self, MetalError> {
        let len = len.max(16);
        let raw = device
            .newBufferWithLength_options(len, MTLResourceOptions::StorageModeShared)
            .ok_or(MetalError::OutOfMemory)?;
        Ok(Self { raw, len })
    }
    pub fn raw(&self) -> &ProtocolObject<dyn MTLBuffer> {
        &self.raw
    }
    pub fn len(&self) -> usize {
        self.len
    }
    /// The content, also while the GPU reads it.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: Metal keeps `len` bytes at this address while the buffer exists, and
        // cleared them at the start. No shader writes to the buffer, and the CPU needs
        // `&mut self` for that.
        unsafe { std::slice::from_raw_parts(self.raw.contents().cast().as_ptr(), self.len) }
    }
    /// The content for writing.
    ///
    /// # Safety
    ///
    /// No command buffer that reads this buffer may be running, or be committed before the
    /// last use of the slice.
    pub unsafe fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: As in `bytes`. `&mut self` keeps the CPU from using it twice, and the
        // caller does so for the GPU.
        unsafe { std::slice::from_raw_parts_mut(self.raw.contents().cast().as_ptr(), self.len) }
    }
}
