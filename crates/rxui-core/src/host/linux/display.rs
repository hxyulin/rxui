//! Our own objects on the Wayland connection of winit.
//!
//! They have a queue of their own. winit reads the connection, which also fills this queue, and
//! [`Display::dispatch`] takes its events. It never waits.
#![allow(unsafe_code)]
use super::{
    card,
    dmabuf::{Colors, Dmabuf, DmabufFormat, DmabufPlane, Matrix},
    pointer::Mouse,
    text_input::Texts,
};
use crate::cpu::Converter;
use std::{
    os::fd::AsFd,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_compositor::WlCompositor,
        wl_region::WlRegion,
        wl_registry::{self, WlRegistry},
        wl_seat::{Capability, WlSeat},
        wl_shm::{self, WlShm},
        wl_shm_pool::WlShmPool,
        wl_subcompositor::WlSubcompositor,
        wl_subsurface::WlSubsurface,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::{
    color_representation::v1::client::{
        wp_color_representation_manager_v1::{
            self as representation, WpColorRepresentationManagerV1,
        },
        wp_color_representation_surface_v1::{Coefficients, Range, WpColorRepresentationSurfaceV1},
    },
    linux_dmabuf::zv1::client::{
        zwp_linux_buffer_params_v1::{self, Flags, ZwpLinuxBufferParamsV1},
        zwp_linux_dmabuf_v1::{self, ZwpLinuxDmabufV1},
    },
    pointer_constraints::zv1::client::zwp_pointer_constraints_v1::ZwpPointerConstraintsV1,
    presentation_time::client::{
        wp_presentation::{self, WpPresentation},
        wp_presentation_feedback::{self, WpPresentationFeedback},
    },
    text_input::zv3::client::{
        zwp_text_input_manager_v3::ZwpTextInputManagerV3, zwp_text_input_v3::ZwpTextInputV3,
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};
use winit::{
    event_loop::OwnedDisplayHandle,
    raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle},
    window::Window,
};

/// What the compositor told since the last look.
#[derive(Debug, Default)]
pub(in crate::host) struct Events {
    formats: Vec<wl_shm::Format>,
    /// What `zwp_linux_dmabuf_v1` takes.
    dmabufs: Vec<DmabufFormat>,
    /// What the compositor can be told about the values of a picture.
    colors: Vec<Colors>,
    /// The compositor uses the clock of [`now`](super::now).
    is_our_clock: bool,
    /// Frame and time, or zero if the frame was never shown.
    pub presented: Vec<(u64, f64)>,
    /// Seconds between two refreshes.
    pub interval: Option<f64>,
    pub mouse: Mouse,
    pub(super) texts: Texts,
    /// The devices of the first seat.
    pub(super) capabilities: Option<Capability>,
}
/// What is needed for a video below the content.
#[derive(Debug)]
pub(in crate::host) struct Layers {
    pub compositor: WlCompositor,
    pub subcompositor: WlSubcompositor,
    pub viewporter: WpViewporter,
}
/// Where a picture for the compositor lies.
#[derive(Clone, Debug)]
pub(in crate::host) enum Pictures {
    /// Its planes in shared memory.
    Shared,
    /// Its planes on this card.
    Card(PathBuf),
    /// Red, green and blue in shared memory.
    Converted,
}
/// A picture on a card, in rows.
const NV12_ROWS: DmabufFormat = DmabufFormat {
    format: DmabufFormat::NV12,
    modifier: 0,
};
/// The buffer of an import, or nothing if the compositor refused it.
type Answer = Arc<OnceLock<Option<WlBuffer>>>;

type Queue = (EventQueue<Events>, Events);
/// Looks for the texts of an input method on another thread.
pub(super) struct Looker {
    pub connection: Connection,
    queue: Arc<Mutex<Queue>>,
}
impl Looker {
    /// Handles what somebody has read.
    pub fn has_texts(&self) -> bool {
        !dispatch(&self.queue).1.texts.is_empty()
    }
}
fn dispatch(queue: &Mutex<Queue>) -> MutexGuard<'_, Queue> {
    let mut queue = queue.lock().expect("lock poisoned");
    let (events, state) = &mut *queue;
    if let Err(error) = events.dispatch_pending(state) {
        // winit has the same connection and ends the program.
        log::error!("the Wayland connection failed: {error}");
    }
    queue
}

/// The connection. Its fields end before the handle, which keeps it alive.
#[derive(Debug)]
pub(in crate::host) struct Display {
    pub handle: QueueHandle<Events>,
    pub shm: WlShm,
    pub layers: Option<Layers>,
    presentation: Option<WpPresentation>,
    pictures: OnceLock<Pictures>,
    dmabuf: Option<ZwpLinuxDmabufV1>,
    /// The layouts of a dmabuf that the compositor takes for a video.
    pub formats: Vec<DmabufFormat>,
    /// If the compositor can lock the pointer.
    pub constraints: Option<ZwpPointerConstraintsV1>,
    seat: Option<WlSeat>,
    /// It gets the events for input methods.
    text_input: Option<ZwpTextInputV3>,
    representation: Option<WpColorRepresentationManagerV1>,
    /// What `representation` knows.
    colors: Vec<Colors>,
    pub converter: Mutex<Converter>,
    queue: Arc<Mutex<Queue>>,
    connection: Connection,
    owner: OwnedDisplayHandle,
}
impl Display {
    /// Returns `None` if this is not Wayland. Waits for the compositor, so it is only for the
    /// start.
    pub fn new(owner: OwnedDisplayHandle) -> Option<Result<Arc<Self>, String>> {
        let Ok(RawDisplayHandle::Wayland(raw)) = owner.display_handle().map(|h| h.as_raw()) else {
            return None;
        };
        // SAFETY: The pointer is a display of libwayland. `owner` keeps it alive, and the result
        // drops it after everything that uses the backend.
        let backend = unsafe { Backend::from_foreign_display(raw.display.as_ptr().cast()) };
        Some(Self::bind(Connection::from_backend(backend), owner).map_err(|e| e.to_string()))
    }
    fn bind(
        connection: Connection,
        owner: OwnedDisplayHandle,
    ) -> Result<Arc<Self>, Box<dyn std::error::Error>> {
        let (globals, mut queue) = registry_queue_init::<Events>(&connection)?;
        let handle = queue.handle();
        let shm = globals.bind(&handle, 1..=1, ())?;
        let layers = (|| {
            Some(Layers {
                // Version 4 has `damage_buffer`.
                compositor: globals.bind(&handle, 4..=4, ()).ok()?,
                subcompositor: globals.bind(&handle, 1..=1, ()).ok()?,
                viewporter: globals.bind(&handle, 1..=1, ()).ok()?,
            })
        })();
        let presentation = globals.bind(&handle, 1..=1, ()).ok();
        let representation = globals.bind(&handle, 1..=1, ()).ok();
        // Version 3 tells all formats at once.
        let dmabuf = globals.bind(&handle, 3..=3, ()).ok();
        let mut events = Events::default();
        // The seat uses it when it tells about its mouse.
        events.mouse.manager = globals.bind(&handle, 1..=1, ()).ok();
        let seat: Option<WlSeat> = globals.bind(&handle, 1..=5, ()).ok();
        let texts: Option<ZwpTextInputManagerV3> = globals.bind(&handle, 1..=1, ()).ok();
        let text_input =
            (seat.as_ref().zip(texts)).map(|(seat, texts)| texts.get_text_input(seat, &handle, ()));
        // The formats and the clock.
        queue.roundtrip(&mut events)?;
        let mut formats = std::mem::take(&mut events.dmabufs);
        if layers.is_none() {
            formats.clear();
        }
        Ok(Arc::new(Self {
            shm,
            layers,
            presentation: presentation.filter(|_| events.is_our_clock),
            pictures: OnceLock::new(),
            dmabuf,
            formats,
            constraints: globals.bind(&handle, 1..=1, ()).ok(),
            seat,
            text_input,
            representation,
            colors: std::mem::take(&mut events.colors),
            converter: Mutex::default(),
            queue: Arc::new(Mutex::new((queue, events))),
            handle,
            connection,
            owner,
        }))
    }
    /// The best place for pictures. The first call can wait for the compositor.
    pub fn pictures(&self) -> &Pictures {
        self.pictures.get_or_init(|| {
            if (self.dispatch().1.formats).contains(&wl_shm::Format::Nv12) {
                return Pictures::Shared;
            }
            if !self.formats.contains(&NV12_ROWS) {
                return Pictures::Converted;
            }
            // Not every compositor can use the memory of every card.
            let found = card::all().into_iter().find(|card| {
                let memory = card::Memory::new(card, [64, 96])
                    .inspect_err(|error| log::debug!("no pictures on {}: {error}", card.display()));
                let buffer = memory.ok().and_then(|memory| {
                    self.import(&Dmabuf {
                        size: [64, 64],
                        format: NV12_ROWS,
                        planes: &planes(&memory, 64),
                        colors: None,
                    })
                });
                buffer.inspect(WlBuffer::destroy).is_some()
            });
            found.map_or(Pictures::Converted, Pictures::Card)
        })
    }
    /// Asks the compositor to use the memory of somebody else, and waits for its answer. The format
    /// has to be one of [`Self::formats`]. Any thread can do it.
    pub fn import(&self, source: &Dmabuf<'_>) -> Option<WlBuffer> {
        let answer = Answer::default();
        let params = self.params(source.format, source.planes, answer.clone())?;
        let [width, height] = source.size.map(|v| v as i32);
        // With `create_immed`, a compositor that refuses may end the connection.
        params.create(width, height, source.format.format, Flags::empty());
        // This holds no lock while it waits, so the UI thread goes on.
        while answer.get().is_none() {
            if let Err(error) = self.connection.roundtrip() {
                log::error!("the Wayland connection failed: {error}");
                break;
            }
            drop(self.dispatch());
        }
        params.destroy();
        answer.get().cloned().flatten()
    }
    fn params(
        &self,
        format: DmabufFormat,
        planes: &[DmabufPlane<'_>],
        answer: Answer,
    ) -> Option<ZwpLinuxBufferParamsV1> {
        let params = (self.dmabuf.as_ref()?).create_params(&self.handle, answer);
        let [high, low] = [format.modifier >> 32, format.modifier].map(|v| v as u32);
        for (index, plane) in planes.iter().enumerate() {
            params.add(
                plane.file,
                index as u32,
                plane.offset,
                plane.stride,
                high,
                low,
            );
        }
        Some(params)
    }
    /// Makes a buffer for a picture of memory on a card that [`Self::pictures`] has found.
    pub fn picture(
        &self,
        memory: &card::Memory,
        size: [u32; 2],
        is_busy: Arc<AtomicBool>,
    ) -> Option<WlBuffer> {
        let params = self.params(NV12_ROWS, &planes(memory, size[1]), Answer::default())?;
        let [width, height] = size.map(|v| v as i32);
        let flags = Flags::empty();
        let buffer = params.create_immed(
            width,
            height,
            NV12_ROWS.format,
            flags,
            &self.handle,
            is_busy,
        );
        params.destroy();
        Some(buffer)
    }
    /// Whether a compositor that takes planes knows that they are BT.709.
    pub fn knows_bt709(&self) -> bool {
        self.colors.contains(&Colors::BT709)
    }
    /// Whether the compositor shows these colors, because it can be told, or because it assumes
    /// them.
    pub fn takes(&self, colors: Colors) -> bool {
        self.colors.contains(&colors) || self.representation.is_none() && colors == Colors::BT601
    }
    /// The object that says what the values of a surface mean, if the compositor has one.
    pub fn representation(&self, surface: &WlSurface) -> Option<WpColorRepresentationSurfaceV1> {
        let manager = self.representation.as_ref()?;
        Some(manager.get_surface(surface, &self.handle, ()))
    }
    /// The clipboard of the seats. It must not be used after this display.
    pub fn clipboard(&self) -> Option<smithay_clipboard::Clipboard> {
        let Ok(RawDisplayHandle::Wayland(raw)) = self.owner.display_handle().map(|h| h.as_raw())
        else {
            return None;
        };
        // SAFETY: The pointer is the display of this connection, which lives as long as `self`.
        // Dropping the clipboard ends its thread.
        Some(unsafe { smithay_clipboard::Clipboard::new(raw.display.as_ptr()) })
    }
    /// The surface of a window. It must not be used after the window.
    pub fn surface(&self, window: &Window) -> Option<WlSurface> {
        let Ok(RawWindowHandle::Wayland(raw)) = window.window_handle().map(|h| h.as_raw()) else {
            return None;
        };
        // SAFETY: The pointer is a `wl_surface` of this connection, which lives as long as the
        // window.
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), raw.surface.as_ptr().cast()) };
        WlSurface::from_id(&self.connection, id.ok()?).ok()
    }
    /// Handles what winit has read for our objects. Any thread can do it.
    pub fn dispatch(&self) -> MutexGuard<'_, Queue> {
        dispatch(&self.queue)
    }
    pub(super) fn looker(&self) -> Looker {
        Looker {
            connection: self.connection.clone(),
            queue: self.queue.clone(),
        }
    }
    pub(super) fn text_input(&self) -> Option<ZwpTextInputV3> {
        self.text_input.clone()
    }
    /// Lets the queue have a mark for each key from now on.
    pub(super) fn mark_keys(&self) {
        let devices = self.dispatch().1.capabilities;
        let has_keyboard = devices.is_some_and(|d| d.contains(Capability::Keyboard));
        if let Some(seat) = self.seat.as_ref().filter(|_| has_keyboard) {
            seat.get_keyboard(&self.handle, ());
        }
    }
    /// Sends all requests, unless the socket is full. Then the next call does it.
    pub fn flush(&self) {
        self.connection.flush().ok();
    }
    /// Asks when the next commit of a surface is on the screen.
    pub fn watch(&self, surface: &WlSurface, frame: u64) {
        if let Some(presentation) = &self.presentation {
            presentation.feedback(surface, &self.handle, frame);
        }
    }
}

/// The two planes of a picture with a height, one below the other.
fn planes(memory: &card::Memory, height: u32) -> [DmabufPlane<'_>; 2] {
    [0, memory.stride * height].map(|offset| DmabufPlane {
        file: memory.file.as_fd(),
        offset,
        stride: memory.stride,
    })
}

impl Dispatch<WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<WlShm, ()> for Events {
    fn event(
        this: &mut Self,
        _: &WlShm,
        event: wl_shm::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_shm::Event::Format {
            format: WEnum::Value(format),
        } = event
        {
            this.formats.push(format);
        }
    }
}
/// The flag says whether the compositor may still read the buffer.
impl Dispatch<WlBuffer, Arc<AtomicBool>> for Events {
    fn event(
        _: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        is_busy: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            is_busy.store(false, Ordering::Release);
        }
    }
}
impl Dispatch<ZwpLinuxDmabufV1, ()> for Events {
    fn event(
        this: &mut Self,
        _: &ZwpLinuxDmabufV1,
        event: zwp_linux_dmabuf_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_dmabuf_v1::Event::Modifier {
            format,
            modifier_hi,
            modifier_lo,
        } = event
        {
            this.dmabufs.push(DmabufFormat {
                format,
                modifier: u64::from(modifier_hi) << 32 | u64::from(modifier_lo),
            });
        }
    }
}
impl Dispatch<ZwpLinuxBufferParamsV1, Answer> for Events {
    fn event(
        _: &mut Self,
        _: &ZwpLinuxBufferParamsV1,
        event: zwp_linux_buffer_params_v1::Event,
        answer: &Answer,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let buffer = match event {
            zwp_linux_buffer_params_v1::Event::Created { buffer } => Some(buffer),
            _ => None,
        };
        // There is only one answer.
        answer.set(buffer).ok();
    }
    event_created_child!(Events, ZwpLinuxBufferParamsV1, [
        zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (WlBuffer, Arc::default()),
    ]);
}
impl Dispatch<WpColorRepresentationManagerV1, ()> for Events {
    fn event(
        this: &mut Self,
        _: &WpColorRepresentationManagerV1,
        event: representation::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let representation::Event::SupportedCoefficientsAndRanges {
            coefficients: WEnum::Value(coefficients),
            range: WEnum::Value(range),
        } = event
        {
            let matrix = match coefficients {
                Coefficients::Bt601 => Matrix::Bt601,
                Coefficients::Bt709 => Matrix::Bt709,
                Coefficients::Bt2020 => Matrix::Bt2020,
                _ => return,
            };
            this.colors.push(Colors {
                matrix,
                is_full_range: range == Range::Full,
            });
        }
    }
}
impl Dispatch<WpPresentation, ()> for Events {
    fn event(
        this: &mut Self,
        _: &WpPresentation,
        event: wp_presentation::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            this.is_our_clock = clk_id == rustix::time::ClockId::Monotonic as u32;
        }
    }
}
impl Dispatch<WpPresentationFeedback, u64> for Events {
    fn event(
        this: &mut Self,
        _: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        frame: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wp_presentation_feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                ..
            } => {
                let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
                let time = seconds as f64 + f64::from(tv_nsec) / 1e9;
                this.presented.push((*frame, time));
                if refresh > 0 {
                    this.interval = Some(f64::from(refresh) / 1e9);
                }
            }
            wp_presentation_feedback::Event::Discarded => this.presented.push((*frame, 0.)),
            _ => {}
        }
    }
}
delegate_noop!(Events: ignore WlCompositor);
delegate_noop!(Events: ignore WpColorRepresentationSurfaceV1);
delegate_noop!(Events: ignore WlRegion);
delegate_noop!(Events: ignore WlShmPool);
delegate_noop!(Events: ignore WlSubcompositor);
delegate_noop!(Events: ignore WlSubsurface);
delegate_noop!(Events: ignore WlSurface);
delegate_noop!(Events: ignore WpViewport);
delegate_noop!(Events: ignore WpViewporter);
