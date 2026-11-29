uniffi::setup_scaffolding!();

#[cfg(target_os = "android")]
mod android;

/// Engine version, shown on the About screen and in bug reports.
#[uniffi::export]
pub fn engine_version() -> String {
    engine::VERSION.to_owned()
}

/// The graphics API to draw the sky with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum GraphicsBackend {
    /// Vulkan if the device offers a working Vulkan driver, otherwise OpenGL ES.
    Auto,
    /// Vulkan only.
    Vulkan,
    /// OpenGL ES 3.0 only.
    Gles,
}

impl From<GraphicsBackend> for render::Backend {
    fn from(backend: GraphicsBackend) -> Self {
        match backend {
            GraphicsBackend::Auto => Self::Auto,
            GraphicsBackend::Vulkan => Self::Vulkan,
            GraphicsBackend::Gles => Self::Gles,
        }
    }
}

impl From<render::Backend> for GraphicsBackend {
    fn from(backend: render::Backend) -> Self {
        match backend {
            render::Backend::Auto => Self::Auto,
            render::Backend::Vulkan => Self::Vulkan,
            render::Backend::Gles => Self::Gles,
        }
    }
}

/// The GPU and driver the sky is drawn on, for logs and bug reports.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct GpuInfo {
    /// The API in use: `Vulkan` or `Gles`, never `Auto`.
    pub backend: GraphicsBackend,
    /// The GPU's name as the driver reports it.
    pub adapter_name: String,
    /// The driver's name and version, as the driver reports them.
    pub driver: String,
}

impl From<render::GpuInfo> for GpuInfo {
    fn from(info: render::GpuInfo) -> Self {
        Self {
            backend: info.backend.into(),
            adapter_name: info.adapter_name,
            driver: info.driver,
        }
    }
}

/// Why the sky could not be shown.
#[derive(Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum SkyError {
    /// The caller passed a value outside its valid range.
    #[error("invalid argument: {reason}")]
    InvalidArgument {
        /// Which value was wrong and why.
        reason: String,
    },
    /// No GPU on this device offers the requested backend.
    #[error("no compatible GPU for {backend:?}")]
    NoGpu {
        /// The backend that was requested.
        backend: GraphicsBackend,
    },
    /// The GPU was found but could not be set up or drawn to.
    #[error("graphics setup failed: {reason}")]
    GraphicsSetup {
        /// The driver's description of the failure.
        reason: String,
    },
}

/// The JNI `long` that carries a native window `address` to Kotlin.
#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "only the Android JNI entry point calls it")
)]
fn window_to_jlong(address: usize) -> i64 {
    u64::try_from(address).map_or(0, u64::cast_signed)
}

/// The native window address carried by `native_window`, the JNI `long` read back as unsigned
/// by Kotlin.
#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "only the Android SkyView calls it")
)]
fn window_address(native_window: u64) -> Result<usize, SkyError> {
    usize::try_from(native_window).map_err(|_| SkyError::InvalidArgument {
        reason: format!("native_window {native_window} is not an address"),
    })
}

impl From<render::RenderError> for SkyError {
    fn from(error: render::RenderError) -> Self {
        match error {
            render::RenderError::InvalidArgument { reason } => Self::InvalidArgument { reason },
            render::RenderError::NoGpu { backend } => Self::NoGpu {
                backend: backend.into(),
            },
            render::RenderError::Setup { reason } => Self::GraphicsSetup { reason },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::RenderError;

    #[test]
    fn tagged_arm64_heap_address_survives_the_jni_round_trip() {
        let tagged_address = 0xB400_007A_1234_5678_usize;
        let from_kotlin = window_to_jlong(tagged_address).cast_unsigned();
        assert_eq!(window_address(from_kotlin), Ok(tagged_address));
    }

    #[test]
    fn backends_round_trip_between_kotlin_and_render() {
        for backend in [
            GraphicsBackend::Auto,
            GraphicsBackend::Vulkan,
            GraphicsBackend::Gles,
        ] {
            assert_eq!(
                GraphicsBackend::from(render::Backend::from(backend)),
                backend
            );
        }
    }

    #[test]
    fn render_errors_keep_their_kind_across_the_boundary() {
        assert_eq!(
            SkyError::from(RenderError::InvalidArgument {
                reason: "bad".to_owned()
            }),
            SkyError::InvalidArgument {
                reason: "bad".to_owned()
            }
        );
        assert_eq!(
            SkyError::from(RenderError::NoGpu {
                backend: render::Backend::Gles
            }),
            SkyError::NoGpu {
                backend: GraphicsBackend::Gles
            }
        );
        assert_eq!(
            SkyError::from(RenderError::Setup {
                reason: "lost".to_owned()
            }),
            SkyError::GraphicsSetup {
                reason: "lost".to_owned()
            }
        );
    }
}
