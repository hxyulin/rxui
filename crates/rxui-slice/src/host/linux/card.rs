//! Memory of a graphics card that the CPU can write and that compositors take as a picture.
//!
//! This is for compositors that take no planes in shared memory. It uses the simple buffers that
//! every card has for a screen without a driver in the process. `/dev/udmabuf` would turn shared
//! memory into the same kind of handle, but not every user may open it.
#![allow(unsafe_code)]
use memmap2::{MmapMut, MmapOptions};
use rustix::{
    io::Errno,
    ioctl::{self, Opcode, Updater, opcode},
};
use std::{
    fs::File,
    io,
    os::fd::{FromRawFd, OwnedFd},
    path::{Path, PathBuf},
};

#[derive(Debug, Default)]
#[repr(C)]
struct Create {
    height: u32,
    width: u32,
    bits: u32,
    flags: u32,
    handle: u32,
    stride: u32,
    bytes: u64,
}
#[derive(Debug, Default)]
#[repr(C)]
struct Map {
    handle: u32,
    pad: u32,
    offset: u64,
}
#[derive(Debug, Default)]
#[repr(C)]
struct Export {
    handle: u32,
    flags: u32,
    file: i32,
}
const DROP_MASTER: Opcode = opcode::none(b'd', 0x1f);
const CREATE: Opcode = opcode::read_write::<Create>(b'd', 0xb2);
const MAP: Opcode = opcode::read_write::<Map>(b'd', 0xb3);
const EXPORT: Opcode = opcode::read_write::<Export>(b'd', 0x2d);

/// Rows of bytes on a card.
pub(in crate::host) struct Memory {
    pub pixels: MmapMut,
    /// Bytes from one row to the next.
    pub stride: u32,
    /// What the compositor gets. It keeps the memory.
    pub file: OwnedFd,
}
impl Memory {
    pub fn new(card: &Path, [width, height]: [u32; 2]) -> io::Result<Self> {
        let card = File::options().read(true).write(true).open(card)?;
        // The first process that opens a card controls its screens. That must not be this one.
        // SAFETY: The request has no data.
        let _: Result<(), Errno> =
            unsafe { ioctl::ioctl(&card, ioctl::NoArg::<DROP_MASTER>::new()) };
        let mut create = Create {
            height,
            width,
            bits: 8,
            ..Create::default()
        };
        // SAFETY: `Create` is `drm_mode_create_dumb`, which belongs to this request.
        unsafe { ioctl::ioctl(&card, Updater::<CREATE, _>::new(&mut create)) }?;
        let handle = create.handle;
        let mut map = Map {
            handle,
            ..Map::default()
        };
        // SAFETY: `Map` is `drm_mode_map_dumb`, which belongs to this request.
        unsafe { ioctl::ioctl(&card, Updater::<MAP, _>::new(&mut map)) }?;
        let mut export = Export {
            handle,
            // Read, write and close on exec.
            flags: 0o2_000_002,
            file: -1,
        };
        // SAFETY: `Export` is `drm_prime_handle`, which belongs to this request.
        unsafe { ioctl::ioctl(&card, Updater::<EXPORT, _>::new(&mut export)) }?;
        // SAFETY: The request has succeeded, so this is a new file that nobody else has.
        let file = unsafe { OwnedFd::from_raw_fd(export.file) };
        let mut options = MmapOptions::new();
        options.offset(map.offset).len(create.bytes as usize);
        // SAFETY: The memory is new, and the compositor only reads it. The mapping keeps it
        // after the card is closed.
        let pixels = unsafe { options.map_mut(&card) }?;
        Ok(Self {
            pixels,
            stride: create.stride,
            file,
        })
    }
}
/// All cards that this process may open.
pub(super) fn all() -> Vec<PathBuf> {
    let files = std::fs::read_dir("/dev/dri")
        .into_iter()
        .flatten()
        .flatten();
    let is_card = |path: &PathBuf| {
        (path.file_name()).is_some_and(|name| name.as_encoded_bytes().starts_with(b"card"))
    };
    let mut all: Vec<_> = files.map(|file| file.path()).filter(is_card).collect();
    all.sort();
    all
}
