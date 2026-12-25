//! Pictures from a hardware decoder in another program, see `decoder.c`.
//!
//! An application would call its decoder library here. RXUI only sees file descriptors and numbers.
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendFlags, SocketFlags,
    SocketType, recvmsg, send, socketpair,
};
use rxui_slice::video::{
    Colors, Dmabuf, DmabufFormat, DmabufPlane, Matrix, Picture, VideoBuffer, VideoError,
    VideoWriter,
};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, IoSliceMut},
    mem::MaybeUninit,
    os::{
        fd::{AsFd, OwnedFd},
        unix::fs::FileExt,
    },
    process::{Child, Command, Stdio},
    sync::Arc,
};

/// The packet of `decoder.c`.
struct Message {
    kind: u32,
    index: u32,
    size: [u32; 2],
    format: DmabufFormat,
    planes: usize,
    offsets: [u32; 4],
    strides: [u32; 4],
    colors: Colors,
}
impl Message {
    const SIZE: usize = 72;
    fn read(bytes: &[u8; Self::SIZE]) -> Self {
        let word = |i: usize| u32::from_ne_bytes(bytes.as_chunks().0[i]);
        Self {
            kind: word(0),
            index: word(1),
            size: [word(2), word(3)],
            format: DmabufFormat {
                format: word(4),
                modifier: u64::from(word(7)) << 32 | u64::from(word(6)),
            },
            planes: word(5) as usize,
            offsets: [8, 9, 10, 11].map(word),
            strides: [12, 13, 14, 15].map(word),
            colors: Colors {
                matrix: match word(16) {
                    709 => Matrix::Bt709,
                    _ => Matrix::Bt601,
                },
                is_full_range: word(17) != 0,
            },
        }
    }
}
/// A buffer of the decoder. Dropping it tells the decoder that it can write again.
struct Frame {
    socket: Arc<OwnedFd>,
    index: u32,
}
impl Drop for Frame {
    fn drop(&mut self) {
        // The decoder can have ended.
        send(&self.socket, &self.index.to_ne_bytes(), SendFlags::NOSIGNAL).ok();
    }
}

struct Decoder {
    child: Child,
    socket: Arc<OwnedFd>,
}
impl Decoder {
    fn start(command: &str, options: &str) -> io::Result<Self> {
        let flags = SocketFlags::CLOEXEC;
        let (ours, its) = socketpair(AddressFamily::UNIX, SocketType::SEQPACKET, flags, None)?;
        let mut words = command.split_whitespace().chain(options.split_whitespace());
        let child = Command::new(words.next().unwrap_or_default())
            .args(words)
            .stdin(Stdio::from(its))
            .spawn()?;
        Ok(Self {
            child,
            socket: Arc::new(ours),
        })
    }
    /// The next packet and its files, or `None` if the decoder has ended.
    fn next(&self) -> io::Result<Option<(Message, Vec<OwnedFd>)>> {
        let mut bytes = [0; Message::SIZE];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(4))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let mut data = [IoSliceMut::new(&mut bytes)];
        let got = recvmsg(
            &self.socket,
            &mut data,
            &mut control,
            RecvFlags::CMSG_CLOEXEC,
        )?;
        let files = control.drain().filter_map(|message| match message {
            RecvAncillaryMessage::ScmRights(files) => Some(files),
            _ => None,
        });
        let files = files.flatten().collect();
        Ok((got.bytes == Message::SIZE).then(|| (Message::read(&bytes), files)))
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        rustix::net::shutdown(&self.socket, rustix::net::Shutdown::Both).ok();
        self.child.wait().ok();
    }
}

/// Seconds of CPU time of this thread.
fn cpu_time() -> f64 {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
}

fn import(
    video: &VideoWriter,
    message: &Message,
    files: &[OwnedFd],
    accepts_colors: bool,
) -> Result<VideoBuffer, VideoError> {
    let planes: Vec<_> = (files.iter().zip(message.offsets).zip(message.strides))
        .take(message.planes)
        .map(|((file, offset), stride)| DmabufPlane {
            file: file.as_fd(),
            offset,
            stride,
        })
        .collect();
    video.import(&Dmabuf {
        size: message.size,
        format: message.format,
        planes: &planes,
        colors: (!accepts_colors).then_some(message.colors),
    })
}

/// Shows pictures until `goes_on` says no, which gets their number. After a refusal, it asks the
/// decoder for other pictures, and at last for copies.
pub fn play(
    video: &VideoWriter,
    command: &str,
    accepts_colors: bool,
    mut goes_on: impl FnMut(u32) -> bool,
) -> io::Result<u32> {
    let mut options = String::new();
    let mut count = 0;
    let mut reading = 0.;
    println!(
        "the system takes {} layouts of a dmabuf",
        video.formats().len()
    );
    'start: loop {
        let decoder = Decoder::start(command, &options)?;
        let mut buffers = HashMap::new();
        let mut memory: HashMap<u32, File> = HashMap::new();
        let mut spare = None;
        while let Some((message, mut files)) = decoder.next()? {
            match message.kind {
                1 => match import(video, &message, &files, accepts_colors) {
                    Ok(buffer) => {
                        buffers.insert(message.index, buffer);
                    }
                    Err(refusal) => {
                        let next = match refusal {
                            VideoError::Colors if !options.contains("--bt601") => " --bt601",
                            VideoError::Format if !options.contains("--linear") => " --linear",
                            _ => " --copy",
                        };
                        println!("refused, because {refusal}. Trying{next}");
                        options += next;
                        continue 'start;
                    }
                },
                2 => {
                    let frame = Frame {
                        socket: decoder.socket.clone(),
                        index: message.index,
                    };
                    video
                        .show(&buffers[&message.index], frame)
                        .map_err(io::Error::other)?;
                }
                3 => {
                    memory.insert(message.index, File::from(files.remove(0)));
                }
                _ => {
                    let _frame = Frame {
                        socket: decoder.socket.clone(),
                        index: message.index,
                    };
                    let bytes = message.size[0] as usize * message.size[1] as usize;
                    let mut picture: Picture = spare.take().unwrap_or_else(|| Picture {
                        size: message.size,
                        luma: vec![0; bytes],
                        chroma: vec![0; bytes / 2],
                    });
                    // Only this test copies here. A decoder in the same program writes into the
                    // picture.
                    let before = cpu_time();
                    let file = &memory[&message.index];
                    file.read_exact_at(&mut picture.luma, 0)?;
                    file.read_exact_at(&mut picture.chroma, bytes as u64)?;
                    reading += cpu_time() - before;
                    spare = video.send(picture);
                }
            }
            if matches!(message.kind, 2 | 4) {
                count += 1;
                if !goes_on(count) {
                    if reading > 0. {
                        let each = reading / f64::from(count) * 1e3;
                        println!("the extra copy of this test took {each:.3} ms per picture");
                    }
                    return Ok(count);
                }
            }
        }
        return Err(io::Error::other("the decoder has ended"));
    }
}
