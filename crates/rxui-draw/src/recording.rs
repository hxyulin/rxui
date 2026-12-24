//! Command recording into an application-owned encoder.
use crate::{Error, Framebuffer, GraphicsContext, RenderPass, RenderPassDescriptor};
use crate::{frame::AttachmentWrites, uploads::DrawUploads};

/// Records RXUI passes into a command encoder of the application.
///
/// It never acquires a surface, submits or presents. After [`Self::finish`], keep the
/// returned [`RecordingResources`] until the encoder is submitted.
///
/// ```no_run
/// use rxui_draw::{Error, GraphicsContext, Recording, RenderPassDescriptor, wgpu};
/// fn record(
///     graphics: &GraphicsContext,
///     descriptor: &RenderPassDescriptor<'_>,
/// ) -> Result<(), Error> {
///     let mut encoder = graphics.device().create_command_encoder(&Default::default());
///     let mut recording = Recording::new(graphics, &mut encoder);
///     drop(recording.begin_render_pass(descriptor)?);
///     let resources = recording.finish()?;
///     graphics.queue().submit([encoder.finish()]);
///     resources.after_submit(graphics.queue());
///     Ok(())
/// }
/// ```
pub struct Recording<'a> {
    encoder: &'a mut wgpu::CommandEncoder,
    graphics: &'a GraphicsContext,
    uploads: DrawUploads,
    writes: AttachmentWrites,
}

impl<'a> Recording<'a> {
    /// Begins recording using an existing encoder on this device.
    pub fn new(graphics: &'a GraphicsContext, encoder: &'a mut wgpu::CommandEncoder) -> Self {
        Self {
            encoder,
            graphics,
            uploads: DrawUploads::new(&graphics.upload_pool),
            writes: Default::default(),
        }
    }

    /// Begins a pass over caller-owned attachments.
    pub fn begin_render_pass<'p>(
        &'p mut self,
        descriptor: &RenderPassDescriptor<'_>,
    ) -> Result<RenderPass<'p>, Error> {
        RenderPass::from_descriptor(
            self.encoder,
            self.graphics,
            &mut self.writes,
            &mut self.uploads,
            descriptor,
        )
    }

    /// Clears and renders an internal offscreen layer in the same recording.
    pub fn render_to<'p>(
        &'p mut self,
        target: &'p mut Framebuffer,
    ) -> crate::RenderPassBuilder<'p> {
        crate::RenderPassBuilder::for_framebuffer(
            self.encoder,
            self.graphics,
            target,
            &mut self.writes,
        )
        .with_uploads(&mut self.uploads)
    }

    /// Uploads recording-exclusive draw parameters, without submitting commands.
    /// Keep the returned resources alive until this encoder has been submitted or discarded.
    pub fn finish(mut self) -> Result<RecordingResources, Error> {
        self.writes.validate_submission()?;
        self.uploads.upload(self.graphics.queue());
        Ok(RecordingResources {
            uploads: self.uploads,
            writes: self.writes,
        })
    }
}

/// Resources pinned by commands in an external encoder.
///
/// After submitting that encoder, call `after_submit` on its queue. If discarding
/// the encoder, drop it before dropping this value. Do not release this value
/// while retaining unsubmitted commands: later preparation may recycle storage.
#[must_use = "retain until submission, then call after_submit; discard the encoder before dropping"]
pub struct RecordingResources {
    uploads: DrawUploads,
    writes: AttachmentWrites,
}
impl RecordingResources {
    /// Commits managed writes and retains allocations until queued work completes.
    /// Call immediately after submitting the owning encoder to this queue.
    pub fn after_submit(self, queue: &wgpu::Queue) {
        self.writes.commit();
        retain_until_done(queue, self.uploads);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn retain_until_done(queue: &wgpu::Queue, uploads: DrawUploads) {
    queue.on_submitted_work_done(move || drop(uploads));
}

/// Browser wgpu buffers are `!Send`, but the completion callback must be `Send`.
/// The callback runs on the thread that submitted, so it carries a key into a
/// thread-local table instead of the buffers.
#[cfg(target_arch = "wasm32")]
fn retain_until_done(queue: &wgpu::Queue, uploads: DrawUploads) {
    use std::{cell::RefCell, collections::HashMap};
    thread_local! {
        static PENDING: RefCell<(u64, HashMap<u64, DrawUploads>)> = RefCell::default();
    }
    let key = PENDING.with_borrow_mut(|(next, pending)| {
        *next += 1;
        pending.insert(*next, uploads);
        *next
    });
    queue.on_submitted_work_done(move || {
        // Drop outside the borrow: releasing pages may run other drop code.
        let done = PENDING.with_borrow_mut(|(_, pending)| pending.remove(&key));
        drop(done);
    });
}
