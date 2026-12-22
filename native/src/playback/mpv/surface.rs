//! Native view that shows the video. It sits below the web content, which leaves a
//! transparent hole over it and can so draw controls on top. Only the webview is
//! transparent: the window stays opaque, which is cheaper to compose.
//!
//! AppKit deprecates OpenGL, but it is the only GPU API this libmpv renders to.
#![allow(deprecated)]

use std::cell::RefCell;
use std::ffi::{c_void, CString};
use std::mem::ManuallyDrop;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};

use dispatch2::DispatchQueue;
use libmpv2::render::{
    mpv_render_update, OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType,
};
use libmpv2::Mpv;
use objc2::rc::Retained;
use objc2::{msg_send, AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSOpenGLContext, NSOpenGLContextParameter, NSOpenGLPFAAccelerated,
    NSOpenGLPFAColorSize, NSOpenGLPFADoubleBuffer, NSOpenGLPFAOpenGLProfile, NSOpenGLPixelFormat,
    NSOpenGLProfileVersion3_2Core, NSView, NSWindowOrderingMode,
};
use objc2_foundation::{ns_string, NSNumber, NSPoint, NSRect, NSSize};

use crate::playback::{EngineError, VideoBounds};

const OPENGL_LIBRARY: &std::ffi::CStr =
    c"/System/Library/Frameworks/OpenGL.framework/Versions/Current/OpenGL";

/// Handle of the OpenGL library, where libmpv looks up its functions.
type OpenGlLibrary = *mut c_void;

struct VideoSurface {
    webview: Retained<NSView>,
    view: Retained<NSView>,
    context: Retained<NSOpenGLContext>,
    /// Never freed: that needs a current OpenGL context, which is not guaranteed
    /// when thread locals are destroyed at exit.
    renderer: ManuallyDrop<RenderContext<'static>>,
}

thread_local! {
    /// Only set on the main thread, the only one allowed to touch views.
    static SURFACE: RefCell<Option<VideoSurface>> = const { RefCell::new(None) };
}

static IS_REDRAW_QUEUED: AtomicBool = AtomicBool::new(false);

/// Creates the hidden video view and connects `player` to it.
///
/// # Safety
/// `webview` must point to a live `WKWebView`.
pub unsafe fn attach(webview: *mut c_void, player: &'static Mpv) -> Result<(), EngineError> {
    let main_thread =
        MainThreadMarker::new().ok_or_else(|| surface_error("not on the main thread"))?;
    // SAFETY: a WKWebView is an NSView, and the caller guarantees it is alive.
    let webview = unsafe { Retained::retain(webview.cast::<NSView>()) }
        .ok_or_else(|| surface_error("the webview is gone"))?;
    // SAFETY: the superview is retained for as long as it is used.
    let parent = unsafe { webview.superview() }
        .ok_or_else(|| surface_error("the webview has no parent view"))?;

    let view = NSView::initWithFrame(main_thread.alloc(), NSRect::ZERO);
    view.setHidden(true);
    view.setWantsBestResolutionOpenGLSurface(true);
    // Follows the top edge while the window resizes, until the frontend reports
    // the new layout.
    view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);

    let context = create_context()?;
    context.setView(Some(&view), main_thread);
    context.makeCurrentContext();
    let mut renderer = create_renderer(player)?;
    renderer.set_update_callback(queue_redraw);
    make_transparent(&webview);
    // Last, so a failure above leaves no view behind.
    parent.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(&webview));

    SURFACE.set(Some(VideoSurface {
        webview,
        view,
        context,
        renderer: ManuallyDrop::new(renderer),
    }));
    Ok(())
}

/// The page paints its own background everywhere but over the video.
fn make_transparent(webview: &NSView) {
    let draws_background = NSNumber::new_bool(false);
    // SAFETY: WKWebView has this key, although undocumented; wry relies on it for
    // transparent windows too.
    unsafe {
        let _: () =
            msg_send![webview, setValue: &*draws_background, forKey: ns_string!("drawsBackground")];
    }
}

/// Moves the video to `bounds`, or hides it. Does nothing until the first channel
/// creates the surface.
pub fn set_bounds(bounds: Option<VideoBounds>) {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    SURFACE.with_borrow(|surface| {
        let Some(surface) = surface else { return };
        let Some(bounds) = bounds.filter(|bounds| bounds.width >= 1.0 && bounds.height >= 1.0)
        else {
            surface.view.setHidden(true);
            return;
        };
        // The webview reaches under the title bar, but the page starts below it.
        let insets = surface.webview.safeAreaInsets();
        let rect = NSRect::new(
            NSPoint::new(bounds.x + insets.left, bounds.y + insets.top),
            NSSize::new(bounds.width, bounds.height),
        );
        // SAFETY: the superview is retained for as long as it is used.
        let parent = unsafe { surface.view.superview() };
        // The webview's origin is its top left corner; its parent's is not.
        let frame = surface.webview.convertRect_toView(rect, parent.as_deref());
        surface.view.setFrame(frame);
        surface.view.setHidden(false);
        surface.context.update(main_thread);
        surface.draw();
    });
}

impl VideoSurface {
    fn draw(&self) {
        if self.view.isHidden() {
            return;
        }
        let size = self.view.convertSizeToBacking(self.view.bounds().size);
        self.context.makeCurrentContext();
        // Framebuffer 0 is the view. OpenGL's origin is at the bottom, hence the flip.
        let result =
            self.renderer
                .render::<OpenGlLibrary>(0, size.width as i32, size.height as i32, true);
        if let Err(error) = result {
            log::error!("Cannot draw a video frame: {error}");
            return;
        }
        self.context.flushBuffer();
        self.renderer.report_swap();
    }
}

/// Runs on an mpv thread, where calling mpv is not allowed.
fn queue_redraw() {
    if IS_REDRAW_QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    DispatchQueue::main().exec_async(|| {
        IS_REDRAW_QUEUED.store(false, Ordering::Release);
        SURFACE.with_borrow(|surface| {
            let Some(surface) = surface else { return };
            // Every renderer call needs the context to be current.
            surface.context.makeCurrentContext();
            if matches!(surface.renderer.update(), Ok(flags) if flags & mpv_render_update::Frame != 0)
            {
                surface.draw();
            }
        });
    });
}

fn create_context() -> Result<Retained<NSOpenGLContext>, EngineError> {
    let attributes = [
        NSOpenGLPFAOpenGLProfile,
        NSOpenGLProfileVersion3_2Core,
        NSOpenGLPFAAccelerated,
        NSOpenGLPFADoubleBuffer,
        NSOpenGLPFAColorSize,
        24,
        0,
    ];
    // SAFETY: the attribute list is valid and zero-terminated.
    let format = unsafe {
        NSOpenGLPixelFormat::initWithAttributes(
            NSOpenGLPixelFormat::alloc(),
            NonNull::from(&attributes).cast(),
        )
    }
    .ok_or_else(|| surface_error("no suitable OpenGL pixel format"))?;
    let context =
        NSOpenGLContext::initWithFormat_shareContext(NSOpenGLContext::alloc(), &format, None)
            .ok_or_else(|| surface_error("cannot create an OpenGL context"))?;
    // mpv already paces frames; waiting for vsync would block the main thread.
    let mut swap_interval = 0;
    // SAFETY: the parameter takes a single integer.
    unsafe {
        context.setValues_forParameter(
            NonNull::from(&mut swap_interval),
            NSOpenGLContextParameter::SwapInterval,
        );
    }
    Ok(context)
}

fn create_renderer(player: &'static Mpv) -> Result<RenderContext<'static>, EngineError> {
    // SAFETY: loads a system library that stays loaded.
    let library = unsafe { libc::dlopen(OPENGL_LIBRARY.as_ptr(), libc::RTLD_LAZY) };
    if library.is_null() {
        return Err(surface_error("cannot load OpenGL"));
    }
    player
        .create_render_context([
            RenderParam::ApiType(RenderParamApiType::OpenGl),
            RenderParam::InitParams(OpenGLInitParams {
                get_proc_address: opengl_function,
                ctx: library,
            }),
        ])
        .map_err(|error| surface_error(&format!("cannot create the video renderer: {error}")))
}

fn opengl_function(library: &OpenGlLibrary, name: &str) -> *mut c_void {
    let Ok(name) = CString::new(name) else {
        return std::ptr::null_mut();
    };
    // SAFETY: `library` is a handle returned by `dlopen` that is never closed.
    unsafe { libc::dlsym(*library, name.as_ptr()) }
}

fn surface_error(message: &str) -> EngineError {
    EngineError(message.to_string())
}
