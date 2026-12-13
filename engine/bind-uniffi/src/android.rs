use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, MutexGuard};

use engine::Sky;
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use render::SurfaceRenderer;

use crate::{Command, FrameOutcome, GpuInfo, GraphicsBackend, Place, SkyError};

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

struct NativeWindow(NonNull<c_void>);

/// `ANativeWindow` is reference-counted by the platform and may be used and released from any
/// thread.
unsafe impl Send for NativeWindow {}

/// `ANativeWindow` is reference-counted by the platform and may be used and released from any
/// thread.
unsafe impl Sync for NativeWindow {}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        // SAFETY: this value owns exactly one reference to a non-null window, and drop runs
        // once, so the reference is released exactly once.
        unsafe { ANativeWindow_release(self.0.as_ptr()) }
    }
}

#[derive(uniffi::Object)]
pub struct SkyView {
    sky: Mutex<Sky>,
    pixels_per_dp: f64,
    renderer: Mutex<SurfaceRenderer>,
    _window: NativeWindow,
}

#[uniffi::export]
impl SkyView {
    #[uniffi::constructor]
    #[expect(
        clippy::too_many_arguments,
        reason = "UniFFI constructors take each value as its own argument"
    )]
    pub fn new(
        native_window: u64,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f32,
        backend: GraphicsBackend,
        core_pack: Vec<u8>,
        utc_unix_ms: i64,
        place: Option<Place>,
        time_zone: String,
    ) -> Result<Arc<Self>, SkyError> {
        let address = crate::window_address(native_window)?;
        let window = NonNull::new(std::ptr::with_exposed_provenance_mut::<c_void>(address))
            .map(NativeWindow)
            .ok_or_else(|| SkyError::InvalidArgument {
                reason: "native_window is 0".to_owned(),
            })?;
        let utc = crate::sky_time(utc_unix_ms)?;
        let stars = crate::core_star_points(&core_pack)?;
        let bodies = crate::core_bodies(&core_pack)?;
        let observer = crate::core_observer(&core_pack, place, &time_zone)?;
        // SAFETY: `window` holds a reference that keeps the native window alive, and it is
        // stored after `renderer` in `SkyView`, so it is dropped after the renderer.
        let renderer = unsafe {
            SurfaceRenderer::new(
                RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(window.0)),
                RawDisplayHandle::Android(AndroidDisplayHandle::new()),
                width_px,
                height_px,
                pixels_per_dp,
                backend.into(),
                &stars,
            )
        }?;
        Ok(Arc::new(Self {
            sky: Mutex::new(Sky::new(
                width_px,
                height_px,
                f64::from(pixels_per_dp),
                utc,
                observer,
                bodies,
            )),
            pixels_per_dp: f64::from(pixels_per_dp),
            renderer: Mutex::new(renderer),
            _window: window,
        }))
    }

    pub fn resize(&self, width_px: u32, height_px: u32) -> Result<(), SkyError> {
        self.renderer()?.resize(width_px, height_px);
        self.sky()?.handle(engine::Command::Resize {
            width_px,
            height_px,
            pixels_per_dp: self.pixels_per_dp,
        });
        Ok(())
    }

    pub fn send(&self, command: Command) -> Result<(), SkyError> {
        self.sky()?.handle(crate::to_engine(command)?);
        Ok(())
    }

    pub fn frame(&self, now_ns: u64, utc_unix_ms: i64) -> Result<FrameOutcome, SkyError> {
        let utc = crate::sky_time(utc_unix_ms)?;
        let (camera, bodies, animating, next_frame_ns) = {
            let mut sky = self.sky()?;
            let camera = sky.frame(now_ns, utc);
            (
                camera,
                sky.body_points(),
                sky.is_animating(),
                sky.next_frame_ns(),
            )
        };
        if let Some(camera) = camera {
            self.renderer()?.render(&camera, &bodies)?;
        }
        Ok(FrameOutcome {
            drew: camera.is_some(),
            animating,
            next_frame_ns,
        })
    }

    pub fn gpu_info(&self) -> Result<GpuInfo, SkyError> {
        Ok(self.renderer()?.gpu_info().into())
    }
}

impl SkyView {
    fn sky(&self) -> Result<MutexGuard<'_, Sky>, SkyError> {
        self.sky.lock().map_err(|_| SkyError::GraphicsSetup {
            reason: "the sky failed earlier and can't be used".to_owned(),
        })
    }

    fn renderer(&self) -> Result<MutexGuard<'_, SurfaceRenderer>, SkyError> {
        self.renderer.lock().map_err(|_| SkyError::GraphicsSetup {
            reason: "the renderer failed earlier and can't be used".to_owned(),
        })
    }
}
