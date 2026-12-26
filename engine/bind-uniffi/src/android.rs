use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::thread::{Builder, JoinHandle};

use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use render::{EarlyRenderer, RenderError, SurfaceRenderer};

use crate::{Attached, GpuInfo, GraphicsBackend, SkyEngine, SkyError};

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: *mut c_void, surface: *mut c_void) -> *mut c_void;
    fn ANativeWindow_release(window: *mut c_void);
}

/// # Safety
///
/// Only the JVM calls this, as `app.syzygy.NativeWindows.fromSurface`, with a valid `JNIEnv*`
/// and a live `Surface` reference, which is what `ANativeWindow_fromSurface` requires.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_app_syzygy_NativeWindows_fromSurface(
    env: *mut c_void,
    _class: *mut c_void,
    surface: *mut c_void,
) -> i64 {
    // SAFETY: the JVM passes a valid `JNIEnv*` and a live `Surface` reference, as this
    // function's contract requires.
    std::panic::catch_unwind(|| unsafe { ANativeWindow_fromSurface(env, surface) })
        .map_or(0, |window| {
            crate::window_to_jlong(window.expose_provenance())
        })
}

struct Opening {
    backend: render::Backend,
    thread: JoinHandle<Result<EarlyRenderer, RenderError>>,
}

static OPENING: Mutex<Option<Opening>> = Mutex::new(None);

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syzygy_NativeWindows_openRenderer(
    _env: *mut c_void,
    _class: *mut c_void,
    backend: i32,
) {
    let backend = match backend {
        1 => render::Backend::Vulkan,
        2 => render::Backend::Gles,
        _ => render::Backend::Auto,
    };
    std::panic::catch_unwind(|| {
        let thread = Builder::new().spawn(move || EarlyRenderer::open(backend));
        if let (Ok(thread), Ok(mut opening)) = (thread, OPENING.lock()) {
            *opening = Some(Opening { backend, thread });
        }
    })
    .unwrap_or_default();
}

fn take_early_renderer(backend: render::Backend) -> Option<EarlyRenderer> {
    let opening = OPENING.lock().ok()?.take()?;
    let renderer = opening.thread.join().ok()?.ok()?;
    (opening.backend == backend).then_some(renderer)
}

struct NativeWindow(NonNull<c_void>);

// SAFETY: `ANativeWindow` is reference-counted by the platform and may be used and released
// from any thread.
unsafe impl Send for NativeWindow {}

// SAFETY: `ANativeWindow` is reference-counted by the platform and may be used and released
// from any thread.
unsafe impl Sync for NativeWindow {}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        // SAFETY: this value owns exactly one reference to a non-null window, and drop runs
        // once, so the reference is released exactly once.
        unsafe { ANativeWindow_release(self.0.as_ptr()) }
    }
}

#[uniffi::export]
impl SkyEngine {
    pub fn attach(
        &self,
        native_window: u64,
        width_px: u32,
        height_px: u32,
        backend: GraphicsBackend,
    ) -> Result<GpuInfo, SkyError> {
        let address = crate::window_address(native_window)?;
        let window = NonNull::new(std::ptr::with_exposed_provenance_mut::<c_void>(address))
            .map(NativeWindow)
            .ok_or_else(|| SkyError::InvalidArgument {
                reason: "native_window is 0".to_owned(),
            })?;
        let mut sky = self.sky()?;
        let mut surface = self.surface()?;
        *surface = None;
        // SAFETY: `window` holds a reference that keeps the native window alive, and it is
        // stored after `renderer` in `Attached`, so it is dropped after the renderer.
        let renderer = unsafe {
            SurfaceRenderer::new(
                RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(window.0)),
                RawDisplayHandle::Android(AndroidDisplayHandle::new()),
                [width_px, height_px],
                self.pixels_per_dp,
                backend.into(),
                take_early_renderer(backend.into()),
                sky.geometry(),
            )
        }?;
        sky.handle(self.resize_command(width_px, height_px));
        sky.clear_labels();
        sky.clear_maps();
        let info = renderer.gpu_info().into();
        *surface = Some(Attached {
            renderer,
            _window: Box::new(window),
        });
        Ok(info)
    }
}
