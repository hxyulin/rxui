use crate::{AppContext, CloseResponse, RunError, WindowInfo};
use rxui_draw::{Frame, wgpu};
use winit::{
    event::{DeviceEvent, DeviceId, WindowEvent},
    window::WindowId,
};

/// Decision after preparation, before any swapchain image is acquired.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrepareAction {
    /// Acquire a frame and invoke render.
    #[default]
    Render,
    /// Acquire nothing; wait for the next invalidation, including in Continuous.
    Skip,
    /// The frame would look like the last one submitted. It is drawn only if the window
    /// needs it: after a resize or another change of the surface, when the window system
    /// asked for it, in Continuous, and always on X11, which may drop window contents.
    Unchanged,
}

/// What the runner does after an error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ErrorAction {
    /// Stop the loop and return the original error.
    #[default]
    Exit,
    /// Abandon failed work and continue. Fatal device/loop failures still exit.
    Continue,
}

/// The application side of a [`crate::Runner`].
///
/// The runner calls [`Self::prepare`] before it acquires a frame: update layout, upload
/// data and create pipelines there. It then calls [`Self::render`] to record the frame's
/// passes, and submits the frame once. Errors go to [`Self::error`].
///
/// `run` borrows the handler, so it remains available after the event loop ends.
///
/// ```no_run
/// use rxui_host::winit::{dpi::LogicalSize, window::Window};
/// use rxui_host::{AppContext, Handler, Runner, SurfaceSettings, WindowInfo};
/// use rxui_host::drawing::{Error as DrawError, Frame, wgpu};
///
/// struct App;
/// impl Handler for App {
///     type Message = ();
///     type Error = Box<dyn std::error::Error>;
///     fn resumed(&mut self, cx: &mut AppContext<'_, ()>) -> Result<(), Self::Error> {
///         let window = Window::default_attributes().with_inner_size(LogicalSize::new(640., 480.));
///         cx.create_window(window, SurfaceSettings::new())?;
///         Ok(())
///     }
///     fn render(
///         &mut self,
///         _: WindowInfo<'_>,
///         frame: &mut Frame<'_, 'static>,
///     ) -> Result<(), Self::Error> {
///         drop(frame.render_pass().clear_color(wgpu::Color::WHITE).begin()?);
///         Ok(())
///     }
/// }
/// fn main() -> Result<(), Box<dyn std::error::Error>> {
///     Runner::new()?.run(&mut App)?;
///     Ok(())
/// }
/// ```
pub trait Handler {
    /// The event loop's user event type, sent with [`crate::Runner::proxy`].
    type Message: 'static;
    /// The error type of the handler's methods, such as `Box<dyn Error>`.
    type Error: Into<Box<dyn std::error::Error>>;
    /// Decides whether to go on after a failure.
    ///
    /// By default, a surface that must be acquired or recreated again continues, and every
    /// other error exits. Return [`ErrorAction::Continue`] to drop a failed frame and keep
    /// running. Device loss and out-of-memory exit even then, unless
    /// [`rxui_draw::GraphicsContext::set_device_lost_callback`] hands recovery to the
    /// application.
    ///
    /// No frame is borrowed during the call, so `cx` can close windows, request redraws and
    /// send messages.
    fn error(&mut self, _cx: &mut AppContext<'_, Self::Message>, error: &RunError) -> ErrorAction {
        match error {
            RunError::SurfaceRecovery { .. } => ErrorAction::Continue,
            RunError::Acquisition {
                source: rxui_draw::FrameError::Retry | rxui_draw::FrameError::SurfaceLost,
                ..
            } => ErrorAction::Continue,
            _ => ErrorAction::Exit,
        }
    }
    /// The application became active, and existing windows have surfaces again.
    ///
    /// Create the first windows here. Some platforms call it more than once.
    fn resumed(&mut self, _cx: &mut AppContext<'_, Self::Message>) -> Result<(), Self::Error> {
        Ok(())
    }
    /// The application was suspended and all surfaces were released. Can happen repeatedly.
    fn suspended(&mut self, _cx: &mut AppContext<'_, Self::Message>) -> Result<(), Self::Error> {
        Ok(())
    }
    /// A registration completed, before a newly created managed window is shown.
    /// Native adapters can be installed here. Adoption preserves caller visibility.
    fn window_created(
        &mut self,
        _cx: &mut AppContext<'_, Self::Message>,
        _id: WindowId,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    /// Any native window event, after the runner has handled it.
    ///
    /// This includes redraw and close events, and events of windows the runner does not manage.
    fn window_event(
        &mut self,
        _cx: &mut AppContext<'_, Self::Message>,
        _id: WindowId,
        _event: WindowEvent,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    /// A message sent through the event loop's proxy.
    fn user_event(
        &mut self,
        _cx: &mut AppContext<'_, Self::Message>,
        _message: Self::Message,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    /// A raw winit device event.
    fn device_event(
        &mut self,
        _cx: &mut AppContext<'_, Self::Message>,
        _id: DeviceId,
        _event: DeviceEvent,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    /// Updates layout and GPU resources before a frame is acquired.
    ///
    /// A frame that is retried calls it again.
    fn prepare(
        &mut self,
        _cx: &mut AppContext<'_, Self::Message>,
        _id: WindowId,
    ) -> Result<PrepareAction, Self::Error> {
        Ok(PrepareAction::Render)
    }
    /// Records the frame's passes and GPU commands.
    ///
    /// The runner submits and presents after success. An error drops the frame.
    ///
    /// The surface must be cleared, normally with a pass from `frame.render_pass()`. If it is
    /// not, the runner reports [`crate::RunError::Handler`] for [`crate::Callback::Render`]
    /// with [`rxui_draw::Error::UninitializedFrame`], because presenting would show undefined
    /// contents. To draw nothing this time, return [`PrepareAction::Skip`] from
    /// [`Self::prepare`] instead.
    fn render(
        &mut self,
        window: WindowInfo<'_>,
        frame: &mut Frame<'_, 'static>,
    ) -> Result<(), Self::Error>;
    /// The frame was submitted and handed to the window system.
    ///
    /// This does not mean that the GPU has finished or that the frame is on screen.
    fn submitted(
        &mut self,
        _cx: &mut AppContext<'_, Self::Message>,
        _id: WindowId,
        _submission: wgpu::SubmissionIndex,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    /// The user asked to close the window; return whether to close it.
    ///
    /// [`crate::AppContext::close_window`] closes without asking.
    fn close_requested(
        &mut self,
        _cx: &mut AppContext<'_, Self::Message>,
        _id: WindowId,
    ) -> Result<CloseResponse, Self::Error> {
        Ok(CloseResponse::Close)
    }
    /// The runner removed the window. Also called while shutting down, before `exiting`.
    fn window_closed(
        &mut self,
        _cx: &mut AppContext<'_, Self::Message>,
        _id: WindowId,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    /// The event loop is ending. All managed windows are closed.
    fn exiting(&mut self, _cx: &mut AppContext<'_, Self::Message>) -> Result<(), Self::Error> {
        Ok(())
    }
}
