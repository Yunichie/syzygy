uniffi::setup_scaffolding!();

#[cfg(target_os = "android")]
mod android;

#[uniffi::export]
pub fn engine_version() -> String {
    engine::VERSION.to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum GraphicsBackend {
    Auto,
    Vulkan,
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

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct GpuInfo {
    pub backend: GraphicsBackend,
    pub adapter_name: String,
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

#[derive(Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum SkyError {
    #[error("invalid argument: {reason}")]
    InvalidArgument { reason: String },
    #[error("no compatible GPU for {backend:?}")]
    NoGpu { backend: GraphicsBackend },
    #[error("graphics setup failed: {reason}")]
    GraphicsSetup { reason: String },
    #[error("corrupt star pack: {reason}")]
    CorruptPack { reason: String },
}

const MAX_CORE_PACK_BYTES: usize = 64 * 1024 * 1024;

#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "only the Android SkyView calls it")
)]
fn sky_time(utc_unix_ms: i64) -> Result<astro::Utc, SkyError> {
    astro::Utc::from_unix_ms(utc_unix_ms).ok_or_else(|| SkyError::InvalidArgument {
        reason: format!("utc_unix_ms {utc_unix_ms} is outside 1900–2100"),
    })
}

#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "only the Android SkyView calls it")
)]
fn core_star_points(core_pack: &[u8]) -> Result<Vec<render::PointInstance>, SkyError> {
    if core_pack.len() > MAX_CORE_PACK_BYTES {
        return Err(SkyError::InvalidArgument {
            reason: format!(
                "core pack is {} bytes, over the {MAX_CORE_PACK_BYTES}-byte limit",
                core_pack.len()
            ),
        });
    }
    engine::star_points(core_pack).map_err(|error| SkyError::CorruptPack {
        reason: error.to_string(),
    })
}

#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "only the Android SkyView calls it")
)]
fn core_bodies(core_pack: &[u8]) -> Result<engine::Bodies, SkyError> {
    engine::bodies(core_pack).map_err(|error| SkyError::CorruptPack {
        reason: error.to_string(),
    })
}

#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "only the Android JNI entry point calls it")
)]
fn window_to_jlong(address: usize) -> i64 {
    u64::try_from(address).map_or(0, u64::cast_signed)
}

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

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Command {
    DragStart {
        x_px: f32,
        y_px: f32,
    },
    DragTo {
        x_px: f32,
        y_px: f32,
    },
    DragEnd {
        velocity_x_px_per_s: f32,
        velocity_y_px_per_s: f32,
    },
    Zoom {
        scale: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FrameOutcome {
    pub drew: bool,
    pub animating: bool,
    pub next_frame_ns: Option<u64>,
}

#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "only the Android SkyView calls it")
)]
fn to_engine(command: Command) -> Result<engine::Command, SkyError> {
    let (fields, command) = match command {
        Command::DragStart { x_px, y_px } => (
            &[x_px, y_px][..],
            engine::Command::DragStart {
                x_px: f64::from(x_px),
                y_px: f64::from(y_px),
            },
        ),
        Command::DragTo { x_px, y_px } => (
            &[x_px, y_px][..],
            engine::Command::DragTo {
                x_px: f64::from(x_px),
                y_px: f64::from(y_px),
            },
        ),
        Command::DragEnd {
            velocity_x_px_per_s,
            velocity_y_px_per_s,
        } => (
            &[velocity_x_px_per_s, velocity_y_px_per_s][..],
            engine::Command::DragEnd {
                velocity_x_px_per_s: f64::from(velocity_x_px_per_s),
                velocity_y_px_per_s: f64::from(velocity_y_px_per_s),
            },
        ),
        Command::Zoom { scale } => (
            &[scale][..],
            engine::Command::Zoom {
                scale: f64::from(scale),
            },
        ),
    };
    let positive = !matches!(command, engine::Command::Zoom { scale } if scale <= 0.0);
    if positive && fields.iter().all(|field| field.is_finite()) {
        Ok(command)
    } else {
        Err(SkyError::InvalidArgument {
            reason: format!("{command:?} has a non-finite field or a non-positive scale"),
        })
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

    #[test]
    fn commands_convert_to_engine_units() {
        assert_eq!(
            to_engine(Command::DragStart {
                x_px: 1.5,
                y_px: -2.0
            }),
            Ok(engine::Command::DragStart {
                x_px: 1.5,
                y_px: -2.0
            })
        );
        assert_eq!(
            to_engine(Command::DragTo {
                x_px: 3.0,
                y_px: 4.5
            }),
            Ok(engine::Command::DragTo {
                x_px: 3.0,
                y_px: 4.5
            })
        );
        assert_eq!(
            to_engine(Command::DragEnd {
                velocity_x_px_per_s: 100.0,
                velocity_y_px_per_s: -50.0
            }),
            Ok(engine::Command::DragEnd {
                velocity_x_px_per_s: 100.0,
                velocity_y_px_per_s: -50.0
            })
        );
        assert_eq!(
            to_engine(Command::Zoom { scale: 2.0 }),
            Ok(engine::Command::Zoom { scale: 2.0 })
        );
    }

    #[test]
    fn pack_errors_become_corrupt_pack() {
        assert!(matches!(
            core_star_points(b"nope"),
            Err(SkyError::CorruptPack { .. })
        ));
        assert!(matches!(
            core_bodies(b"nope"),
            Err(SkyError::CorruptPack { .. })
        ));
    }

    #[test]
    fn oversized_pack_is_rejected() {
        assert!(matches!(
            core_star_points(&vec![0; MAX_CORE_PACK_BYTES + 1]),
            Err(SkyError::InvalidArgument { .. })
        ));
    }

    #[test]
    fn time_outside_supported_years_is_rejected() {
        assert!(matches!(
            sky_time(i64::MAX),
            Err(SkyError::InvalidArgument { .. })
        ));
        assert!(matches!(
            sky_time(4_133_980_800_000),
            Err(SkyError::InvalidArgument { .. })
        ));
        assert!(sky_time(4_133_980_799_999).is_ok());
        assert!(sky_time(0).is_ok());
    }

    #[test]
    fn rejects_non_finite_and_non_positive_commands() {
        for command in [
            Command::DragTo {
                x_px: f32::NAN,
                y_px: 0.0,
            },
            Command::DragEnd {
                velocity_x_px_per_s: f32::INFINITY,
                velocity_y_px_per_s: 0.0,
            },
            Command::Zoom { scale: 0.0 },
            Command::Zoom { scale: -2.0 },
            Command::Zoom { scale: f32::NAN },
        ] {
            assert!(matches!(
                to_engine(command),
                Err(SkyError::InvalidArgument { .. })
            ));
        }
    }
}
