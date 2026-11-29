use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, MutexGuard};

use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use render::SurfaceRenderer;

use crate::{GpuInfo, GraphicsBackend, SkyError};

const TEST_PATTERN_POINTS: usize = 1000;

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
    std::panic::catch_unwind(|| unsafe { ANativeWindow_fromSurface(env, surface) })
        .map_or(0, |window| {
            crate::window_to_jlong(window.expose_provenance())
        })
}

struct NativeWindow(NonNull<c_void>);

/// `ANativeWindow` is reference-counted by the platform and may be used and released from any
/// thread.
unsafe impl Send for NativeWindow {}

/// `ANativeWindow` is reference-counted by the platform and may be used and released from any
/// thread.
unsafe impl Sync for NativeWindow {}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        unsafe { ANativeWindow_release(self.0.as_ptr()) }
    }
}

#[derive(uniffi::Object)]
pub struct SkyView {
    renderer: Mutex<SurfaceRenderer>,
    _window: NativeWindow,
}

#[uniffi::export]
impl SkyView {
    #[uniffi::constructor]
    pub fn new(
        native_window: u64,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f32,
        backend: GraphicsBackend,
    ) -> Result<Arc<Self>, SkyError> {
        let address = crate::window_address(native_window)?;
        let window = NonNull::new(std::ptr::with_exposed_provenance_mut::<c_void>(address))
            .map(NativeWindow)
            .ok_or_else(|| SkyError::InvalidArgument {
                reason: "native_window is 0".to_owned(),
            })?;
        let renderer = unsafe {
            SurfaceRenderer::new(
                RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(window.0)),
                RawDisplayHandle::Android(AndroidDisplayHandle::new()),
                width_px,
                height_px,
                pixels_per_dp,
                backend.into(),
                &engine::test_pattern(TEST_PATTERN_POINTS),
            )
        }?;
        Ok(Arc::new(Self {
            renderer: Mutex::new(renderer),
            _window: window,
        }))
    }

    pub fn resize(&self, width_px: u32, height_px: u32) -> Result<(), SkyError> {
        self.renderer()?.resize(width_px, height_px);
        Ok(())
    }

    pub fn render(&self) -> Result<(), SkyError> {
        Ok(self.renderer()?.render()?)
    }

    pub fn gpu_info(&self) -> Result<GpuInfo, SkyError> {
        Ok(self.renderer()?.gpu_info().into())
    }
}

impl SkyView {
    fn renderer(&self) -> Result<MutexGuard<'_, SurfaceRenderer>, SkyError> {
        self.renderer.lock().map_err(|_| SkyError::GraphicsSetup {
            reason: "the renderer failed earlier and can't be used".to_owned(),
        })
    }
}
