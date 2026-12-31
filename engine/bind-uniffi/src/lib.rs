use std::os::fd::RawFd;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, MutexGuard};

use engine::Sky;
use memmap2::{Mmap, MmapOptions, UncheckedAdvice};

uniffi::setup_scaffolding!();

#[cfg(target_os = "android")]
mod android;
mod memory;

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
    #[error("corrupt sky data pack: {reason}")]
    CorruptPack { reason: String },
}

const MAX_PACK_BYTES: u64 = 64 * 1024 * 1024;
const LOST_FRAME_RETRY_NS: u64 = 100_000_000;
const PACK_FAULT_PAGES: usize = 4;

fn sky_time(utc_unix_ms: i64) -> Result<astro::Utc, SkyError> {
    astro::Utc::from_unix_ms(utc_unix_ms).ok_or_else(|| SkyError::InvalidArgument {
        reason: format!("utc_unix_ms {utc_unix_ms} is outside 1900–2100"),
    })
}

fn check_size(length: u64) -> Result<(), SkyError> {
    if length > MAX_PACK_BYTES {
        return Err(SkyError::InvalidArgument {
            reason: format!("a pack is {length} bytes, over the {MAX_PACK_BYTES}-byte limit"),
        });
    }
    Ok(())
}

fn open_core(
    core_pack: Mmap,
    deep_sky_pack: Mmap,
    time_zone: &str,
) -> Result<(engine::Core, Option<astro::Observer>), SkyError> {
    let (mut core, zone) = engine::open_core(core_pack, time_zone)?;
    core.add_deep_sky(deep_sky_pack)?;
    Ok((core, zone))
}

fn observer_from_place(place: Place) -> Result<astro::Observer, SkyError> {
    if place.latitude_deg.abs() <= 90.0 && place.longitude_east_deg.abs() <= 180.0 {
        Ok(astro::Observer {
            latitude_rad: place.latitude_deg.to_radians(),
            longitude_east_rad: place.longitude_east_deg.to_radians(),
        })
    } else {
        Err(SkyError::InvalidArgument {
            reason: "place is not finite or out of range".to_owned(),
        })
    }
}

fn core_observer(
    zone: Option<astro::Observer>,
    place: Option<Place>,
) -> Result<astro::Observer, SkyError> {
    match place {
        Some(place) => observer_from_place(place),
        None => Ok(zone.unwrap_or(engine::DEFAULT_OBSERVER)),
    }
}

#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "only the Android JNI entry points call it")
)]
fn address_to_jlong(address: usize) -> i64 {
    u64::try_from(address).map_or(0, u64::cast_signed)
}

#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "only the Android attach calls it")
)]
fn window_address(native_window: u64) -> Result<usize, SkyError> {
    usize::try_from(native_window).map_err(|_| SkyError::InvalidArgument {
        reason: format!("native_window {native_window} is not an address"),
    })
}

fn map_pixels(
    [width_px, height_px]: [u32; 2],
    address: u64,
) -> Result<(NonNull<u8>, usize), SkyError> {
    let length = width_px
        .checked_mul(height_px)
        .and_then(|count| usize::try_from(count).ok()?.checked_mul(4));
    let start = usize::try_from(address)
        .ok()
        .and_then(|address| NonNull::new(std::ptr::with_exposed_provenance_mut(address)));
    start.zip(length).ok_or_else(|| SkyError::InvalidArgument {
        reason: format!("no pixels for a {width_px}×{height_px} map at {address}"),
    })
}

impl From<engine::PackError> for SkyError {
    fn from(error: engine::PackError) -> Self {
        Self::CorruptPack {
            reason: error.to_string(),
        }
    }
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

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct Place {
    pub latitude_deg: f64,
    pub longitude_east_deg: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Source {
    pub title: String,
    pub credit: String,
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
    SetPlace {
        place: Place,
    },
    Select {
        x_px: f32,
        y_px: f32,
    },
    SetTime {
        unix_ms: i64,
        animated: bool,
    },
    ShiftTime {
        by_ms: i64,
    },
    SetRate {
        rate: f64,
    },
    Now {
        animated: bool,
    },
    SetLayer {
        layer: SkyLayer,
        on: bool,
        animated: bool,
    },
    Centre {
        animated: bool,
    },
    SelectObject {
        id: u32,
    },
    Deselect,
    LookCloser {
        animated: bool,
    },
    LookWide {
        animated: bool,
    },
    Point {
        x: f32,
        y: f32,
        z: f32,
        w: f32,
        quarter_turns: u8,
        declination_deg: f32,
    },
    StopPointing {
        animated: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct TimeState {
    pub unix_ms: i64,
    pub rate: f64,
    pub live: bool,
    pub at_limit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TimeJump {
    Sunset,
    Darkness,
    Moonrise,
    Highest,
}

impl From<TimeJump> for engine::TimeJump {
    fn from(jump: TimeJump) -> Self {
        match jump {
            TimeJump::Sunset => Self::Sunset,
            TimeJump::Darkness => Self::Darkness,
            TimeJump::Moonrise => Self::Moonrise,
            TimeJump::Highest => Self::Highest,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SkyLayer {
    Atmosphere,
    Ground,
    Names,
    Constellations,
    MilkyWay,
    DeepSky,
    AzimuthalGrid,
    EquatorialGrid,
    Night,
    Satellites,
}

impl From<SkyLayer> for engine::Layer {
    fn from(layer: SkyLayer) -> Self {
        match layer {
            SkyLayer::Atmosphere => Self::Atmosphere,
            SkyLayer::Ground => Self::Ground,
            SkyLayer::Names => Self::Names,
            SkyLayer::Constellations => Self::Constellations,
            SkyLayer::MilkyWay => Self::MilkyWay,
            SkyLayer::DeepSky => Self::DeepSky,
            SkyLayer::AzimuthalGrid => Self::AzimuthalGrid,
            SkyLayer::EquatorialGrid => Self::EquatorialGrid,
            SkyLayer::Night => Self::Night,
            SkyLayer::Satellites => Self::Satellites,
        }
    }
}

const MAX_RATE: f64 = 31_557_600.0;

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FrameOutcome {
    pub drew: bool,
    pub animating: bool,
    pub next_frame_ns: Option<u64>,
    pub label_requests: Vec<LabelRequest>,
    pub map_requests: Vec<u32>,
}

fn to_engine(command: Command) -> Result<engine::Command, SkyError> {
    let (fields, command) = match command {
        Command::SetPlace { place } => {
            return observer_from_place(place)
                .map(|observer| engine::Command::SetObserver { observer });
        }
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
        Command::SetTime { unix_ms, animated } => {
            return Ok(engine::Command::SetTime { unix_ms, animated });
        }
        Command::ShiftTime { by_ms } => return Ok(engine::Command::ShiftTime { by_ms }),
        Command::Now { animated } => return Ok(engine::Command::Now { animated }),
        Command::SetLayer {
            layer,
            on,
            animated,
        } => {
            return Ok(engine::Command::SetLayer {
                layer: layer.into(),
                on,
                animated,
            });
        }
        Command::SelectObject { id } => return Ok(engine::Command::SelectObject { id }),
        Command::Deselect => return Ok(engine::Command::Deselect),
        Command::Centre { animated } => return Ok(engine::Command::Centre { animated }),
        Command::LookCloser { animated } => return Ok(engine::Command::LookCloser { animated }),
        Command::LookWide { animated } => return Ok(engine::Command::LookWide { animated }),
        Command::StopPointing { animated } => {
            return Ok(engine::Command::StopPointing { animated });
        }
        Command::Point {
            x,
            y,
            z,
            w,
            quarter_turns,
            declination_deg,
        } => {
            let quaternion = [x, y, z, w].map(f64::from);
            let length = quaternion
                .iter()
                .map(|part| part * part)
                .sum::<f64>()
                .sqrt();
            if !(0.5..=1.5).contains(&length) || quarter_turns > 3 || !declination_deg.is_finite() {
                return Err(SkyError::InvalidArgument {
                    reason: format!("{command:?} is not an orientation"),
                });
            }
            return Ok(engine::Command::Point {
                quaternion,
                quarter_turns,
                declination_rad: f64::from(declination_deg).to_radians(),
            });
        }
        Command::SetRate { rate } if rate.is_finite() && rate.abs() <= MAX_RATE => {
            return Ok(engine::Command::SetRate { rate });
        }
        Command::SetRate { rate } => {
            return Err(SkyError::InvalidArgument {
                reason: format!("rate {rate} is not a finite value within {MAX_RATE}"),
            });
        }
        Command::Zoom { scale } => (
            &[scale][..],
            engine::Command::Zoom {
                scale: f64::from(scale),
            },
        ),
        Command::Select { x_px, y_px } => (
            &[x_px, y_px][..],
            engine::Command::Select {
                x_px: f64::from(x_px),
                y_px: f64::from(y_px),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum BodyKind {
    Sun,
    Moon,
    Mercury,
    Venus,
    Mars,
    Jupiter,
    Saturn,
    Uranus,
    Neptune,
}

impl From<astro::Body> for BodyKind {
    fn from(body: astro::Body) -> Self {
        match body {
            astro::Body::Sun => Self::Sun,
            astro::Body::Moon => Self::Moon,
            astro::Body::Mercury => Self::Mercury,
            astro::Body::Venus => Self::Venus,
            astro::Body::Mars => Self::Mars,
            astro::Body::Jupiter => Self::Jupiter,
            astro::Body::Saturn => Self::Saturn,
            astro::Body::Uranus => Self::Uranus,
            astro::Body::Neptune => Self::Neptune,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum LabelText {
    Body {
        body: BodyKind,
    },
    Name {
        text: String,
    },
    Constellation {
        name: String,
    },
    Satellite {
        number: u32,
        name: String,
        kind: SatelliteKind,
    },
    Grid {
        mark: GridMark,
        arcmin: i32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum GridMark {
    Azimuth,
    Height,
    Hour,
    Declination,
}

impl From<engine::GridMark> for GridMark {
    fn from(mark: engine::GridMark) -> Self {
        match mark {
            engine::GridMark::Azimuth => Self::Azimuth,
            engine::GridMark::Height => Self::Height,
            engine::GridMark::Hour => Self::Hour,
            engine::GridMark::Declination => Self::Declination,
        }
    }
}

impl From<engine::LabelText<'_>> for LabelText {
    fn from(text: engine::LabelText<'_>) -> Self {
        match text {
            engine::LabelText::Body(body) => Self::Body { body: body.into() },
            engine::LabelText::Name(text) => Self::Name {
                text: text.to_owned(),
            },
            engine::LabelText::Constellation(name) => Self::Constellation {
                name: name.to_owned(),
            },
            engine::LabelText::Satellite { number, kind, name } => Self::Satellite {
                number,
                name: name.to_owned(),
                kind: kind.into(),
            },
            engine::LabelText::Grid { mark, arcmin } => Self::Grid {
                mark: mark.into(),
                arcmin,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LabelStyle {
    Planet,
    BrightStar,
    FaintStar,
    Constellation,
    Grid,
    Direction,
}

impl From<engine::LabelStyle> for LabelStyle {
    fn from(style: engine::LabelStyle) -> Self {
        match style {
            engine::LabelStyle::Planet => Self::Planet,
            engine::LabelStyle::BrightStar => Self::BrightStar,
            engine::LabelStyle::FaintStar => Self::FaintStar,
            engine::LabelStyle::Constellation => Self::Constellation,
            engine::LabelStyle::Grid => Self::Grid,
            engine::LabelStyle::Direction => Self::Direction,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LabelRequest {
    pub id: u32,
    pub text: LabelText,
    pub style: LabelStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Designation {
    Hipparcos {
        number: u32,
    },
    Tycho2 {
        region: u16,
        number: u16,
        component: u8,
    },
    GaiaDr3 {
        source_id: u64,
    },
}

impl From<engine::Designation> for Designation {
    fn from(designation: engine::Designation) -> Self {
        match designation {
            engine::Designation::Hipparcos(number) => Self::Hipparcos { number },
            engine::Designation::Tycho2 {
                region,
                number,
                component,
            } => Self::Tycho2 {
                region,
                number,
                component,
            },
            engine::Designation::GaiaDr3(source_id) => Self::GaiaDr3 { source_id },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DeepSkyKind {
    Galaxy,
    GalaxyGroup,
    OpenCluster,
    GlobularCluster,
    ClusterWithNebula,
    Nebula,
    PlanetaryNebula,
    SupernovaRemnant,
    DarkNebula,
    StarGroup,
}

impl From<engine::DeepSkyKind> for DeepSkyKind {
    fn from(kind: engine::DeepSkyKind) -> Self {
        match kind {
            engine::DeepSkyKind::Galaxy => Self::Galaxy,
            engine::DeepSkyKind::GalaxyGroup => Self::GalaxyGroup,
            engine::DeepSkyKind::OpenCluster => Self::OpenCluster,
            engine::DeepSkyKind::GlobularCluster => Self::GlobularCluster,
            engine::DeepSkyKind::ClusterWithNebula => Self::ClusterWithNebula,
            engine::DeepSkyKind::Nebula => Self::Nebula,
            engine::DeepSkyKind::PlanetaryNebula => Self::PlanetaryNebula,
            engine::DeepSkyKind::SupernovaRemnant => Self::SupernovaRemnant,
            engine::DeepSkyKind::DarkNebula => Self::DarkNebula,
            engine::DeepSkyKind::StarGroup => Self::StarGroup,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SatelliteKind {
    Station,
    RocketBody,
    Other,
}

impl From<engine::SatelliteKind> for SatelliteKind {
    fn from(kind: engine::SatelliteKind) -> Self {
        match kind {
            engine::SatelliteKind::Station => Self::Station,
            engine::SatelliteKind::RocketBody => Self::RocketBody,
            engine::SatelliteKind::Other => Self::Other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SkyObject {
    Body {
        body: BodyKind,
    },
    Star {
        name: Option<String>,
        designation: Designation,
    },
    Constellation {
        name: String,
    },
    DeepSky {
        kind: DeepSkyKind,
        name: Option<String>,
        designations: Vec<String>,
        major_arcmin: Option<f64>,
        minor_arcmin: Option<f64>,
        blue_mag: Option<f64>,
    },
    Asteroid {
        number: u32,
        name: Option<String>,
    },
    Satellite {
        number: u32,
        name: String,
        kind: SatelliteKind,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct VisibleObject {
    pub id: u32,
    pub object: SkyObject,
    pub altitude_deg: f64,
    pub azimuth_deg: f64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Hit {
    pub id: u32,
    pub object: SkyObject,
    pub up: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Selected {
    pub object: SkyObject,
    pub v_mag: Option<f64>,
    pub altitude_deg: f64,
    pub azimuth_deg: f64,
    pub rise_unix_ms: Option<i64>,
    pub transit_unix_ms: Option<i64>,
    pub set_unix_ms: Option<i64>,
    pub up: bool,
    pub constellation: Option<String>,
    pub close: bool,
}

fn to_satellite(satellite: &engine::Satellite, name: &str) -> SkyObject {
    SkyObject::Satellite {
        number: satellite.number,
        name: name.to_owned(),
        kind: satellite.kind.into(),
    }
}

fn to_object(core: &engine::Core, target: engine::Target) -> Option<SkyObject> {
    Some(match target {
        engine::Target::Body(body) => SkyObject::Body { body: body.into() },
        engine::Target::Star(index) => {
            let star = core.star(index)?;
            SkyObject::Star {
                name: star.name.map(str::to_owned),
                designation: star.designation.into(),
            }
        }
        engine::Target::FaintStar(index) => SkyObject::Star {
            name: None,
            designation: core.faint_designation(index)?.into(),
        },
        engine::Target::Asteroid(index) => {
            let (number, name) = core.asteroid(index)?;
            SkyObject::Asteroid {
                number,
                name: name.map(str::to_owned),
            }
        }
        engine::Target::Satellite(index) => {
            let (satellite, name) = core.satellite(index)?;
            to_satellite(&satellite, name)
        }
        engine::Target::Constellation(index) => SkyObject::Constellation {
            name: core.constellation_name(index)?.to_owned(),
        },
        engine::Target::DeepSky(index) => {
            let engine::DeepSkyIdentity {
                object,
                name,
                designations,
            } = core.deep_sky(index)?;
            to_deep_sky(
                &object,
                name.map(str::to_owned),
                designations.into_iter().map(str::to_owned).collect(),
            )
        }
        engine::Target::Galaxy(index) => {
            to_deep_sky(&core.galaxy(index)?, None, vec![core.galaxy_name(index)?])
        }
    })
}

fn to_deep_sky(
    object: &engine::DeepSkyObject,
    name: Option<String>,
    designations: Vec<String>,
) -> SkyObject {
    let arcmin = |size_rad: f64| (size_rad.to_degrees() * 6_000.0).round() / 100.0;
    SkyObject::DeepSky {
        kind: object.kind.into(),
        name,
        designations,
        major_arcmin: object.major_rad.map(arcmin),
        minor_arcmin: object.minor_rad.map(arcmin),
        blue_mag: match object.magnitude {
            Some(engine::Magnitude::Blue(mag)) => Some(mag),
            Some(engine::Magnitude::Visual(_)) | None => None,
        },
    }
}

fn to_selected(core: &engine::Core, selected: engine::Selected) -> Option<Selected> {
    Some(Selected {
        object: to_object(core, selected.target)?,
        v_mag: selected.v_mag,
        altitude_deg: selected.altitude_rad.to_degrees(),
        azimuth_deg: selected.azimuth_rad.to_degrees(),
        rise_unix_ms: selected.events.rise_ms,
        transit_unix_ms: selected.events.transit_ms,
        set_unix_ms: selected.events.set_ms,
        up: selected.up,
        constellation: selected
            .constellation
            .and_then(|index| core.constellation_name(index))
            .map(str::to_owned),
        close: selected.close,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Distance {
    LightYears { value: f64, exact: bool },
    Kilometres { value: f64 },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Curve {
    pub from_unix_ms: i64,
    pub until_unix_ms: i64,
    pub altitudes_deg: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct SatelliteFacts {
    pub height_km: f64,
    pub launch_year: u16,
    pub orbit_unix_ms: i64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Details {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub distance: Option<Distance>,
    pub spectral_type: Option<String>,
    pub size_arcsec: Option<f64>,
    pub lit: Option<f64>,
    pub phase: Option<MoonPhase>,
    pub other_names: Vec<String>,
    pub rise_unix_ms: Option<i64>,
    pub transit_unix_ms: Option<i64>,
    pub set_unix_ms: Option<i64>,
    pub curve: Option<Curve>,
    pub satellite: Option<SatelliteFacts>,
}

impl From<engine::Details<'_>> for Details {
    fn from(details: engine::Details<'_>) -> Self {
        Self {
            ra_deg: details.ra_rad.to_degrees(),
            dec_deg: details.dec_rad.to_degrees(),
            distance: details.distance.map(|distance| match distance {
                engine::Distance::LightYears { value, exact } => {
                    Distance::LightYears { value, exact }
                }
                engine::Distance::Kilometres(value) => Distance::Kilometres { value },
            }),
            spectral_type: details.spectral_type.map(str::to_owned),
            size_arcsec: details.size_rad.map(|size| size.to_degrees() * 3_600.0),
            lit: details.lit,
            phase: details.phase.map(MoonPhase::from),
            other_names: details.other_names,
            rise_unix_ms: details.pass.rise_ms,
            transit_unix_ms: details.pass.transit_ms,
            set_unix_ms: details.pass.set_ms,
            curve: details.curve.map(|curve| Curve {
                from_unix_ms: curve.span.from_ms,
                until_unix_ms: curve.span.until_ms,
                altitudes_deg: curve.altitudes_rad.map(f64::to_degrees).to_vec(),
            }),
            satellite: details.satellite.map(|facts| SatelliteFacts {
                height_km: facts.height_km,
                launch_year: facts.launch_year,
                orbit_unix_ms: facts.orbit_unix_ms,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MoonPhase {
    New,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
    Full,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
}

impl From<engine::MoonPhase> for MoonPhase {
    fn from(phase: engine::MoonPhase) -> Self {
        match phase {
            engine::MoonPhase::New => Self::New,
            engine::MoonPhase::WaxingCrescent => Self::WaxingCrescent,
            engine::MoonPhase::FirstQuarter => Self::FirstQuarter,
            engine::MoonPhase::WaxingGibbous => Self::WaxingGibbous,
            engine::MoonPhase::Full => Self::Full,
            engine::MoonPhase::WaningGibbous => Self::WaningGibbous,
            engine::MoonPhase::LastQuarter => Self::LastQuarter,
            engine::MoonPhase::WaningCrescent => Self::WaningCrescent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TimeSpan {
    pub from_unix_ms: i64,
    pub until_unix_ms: i64,
}

impl From<engine::Span> for TimeSpan {
    fn from(span: engine::Span) -> Self {
        Self {
            from_unix_ms: span.from_ms,
            until_unix_ms: span.until_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct MoonNight {
    pub id: u32,
    pub phase: MoonPhase,
    pub illuminated: f64,
    pub rise_unix_ms: Option<i64>,
    pub set_unix_ms: Option<i64>,
    pub up_unix_ms: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PlanetNight {
    pub id: u32,
    pub body: BodyKind,
    pub seen: TimeSpan,
    pub best_unix_ms: i64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SkyEvent {
    Meeting {
        body: BodyKind,
        near: BodyKind,
        separation_deg: f64,
        covered: bool,
    },
    Shower {
        name: String,
        constellation: String,
        moonlit: bool,
    },
    WellPlaced {
        object: SkyObject,
        needs_aid: bool,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Highlight {
    pub id: u32,
    pub best_unix_ms: i64,
    pub event: SkyEvent,
}

fn to_highlight(sky: &Sky, highlight: engine::Highlight) -> Option<Highlight> {
    let (target, best_unix_ms, event) = match highlight {
        engine::Highlight::Meeting {
            bodies: [near, body],
            separation_rad,
            covered,
            best_ms,
        } => {
            let event = SkyEvent::Meeting {
                body: body.into(),
                near: near.into(),
                separation_deg: separation_rad.to_degrees(),
                covered,
            };
            (engine::Target::Body(near), best_ms, event)
        }
        engine::Highlight::Shower {
            index,
            hourly_rate: _,
            moonlit,
            best_ms,
        } => {
            let (name, constellation) = sky.core().shower(index)?;
            let event = SkyEvent::Shower {
                name: name.to_owned(),
                constellation: sky.core().constellation_name(constellation)?.to_owned(),
                moonlit,
            };
            (engine::Target::Constellation(constellation), best_ms, event)
        }
        engine::Highlight::WellPlaced {
            index,
            needs_aid,
            best_ms,
        } => {
            let target = engine::Target::DeepSky(sky.core().candidate_object(index)?);
            let object = to_object(sky.core(), target)?;
            (target, best_ms, SkyEvent::WellPlaced { object, needs_aid })
        }
    };
    Some(Highlight {
        id: sky.object_id(target)?,
        best_unix_ms,
        event,
    })
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TonightReport {
    pub window: TimeSpan,
    pub sun_down: Option<TimeSpan>,
    pub dark: Option<TimeSpan>,
    pub moon: MoonNight,
    pub planets: Vec<PlanetNight>,
    pub highlights: Vec<Highlight>,
}

fn to_tonight(
    sky: &Sky,
    night: engine::Night,
    highlights: Vec<engine::Highlight>,
) -> Option<TonightReport> {
    let id = |body| sky.object_id(engine::Target::Body(body));
    Some(TonightReport {
        window: night.window.into(),
        sun_down: night.sun_down.map(TimeSpan::from),
        dark: night.dark.map(TimeSpan::from),
        moon: MoonNight {
            id: id(astro::Body::Moon)?,
            phase: night.moon.phase.into(),
            illuminated: night.moon.illuminated,
            rise_unix_ms: night.moon.rise_ms,
            set_unix_ms: night.moon.set_ms,
            up_unix_ms: night.moon.up_ms,
        },
        planets: night
            .planets
            .into_iter()
            .map(|planet| {
                Some(PlanetNight {
                    id: id(planet.body)?,
                    body: planet.body.into(),
                    seen: planet.seen.into(),
                    best_unix_ms: planet.best_ms,
                })
            })
            .collect::<Option<_>>()?,
        highlights: highlights
            .into_iter()
            .filter_map(|highlight| to_highlight(sky, highlight))
            .collect(),
    })
}

#[derive(uniffi::Object)]
pub struct SmallerMaps(render::SmallerMaps);

#[uniffi::export]
impl SmallerMaps {
    #[uniffi::constructor]
    pub fn new(width_px: u32, height_px: u32, rgba_address: u64) -> Result<Arc<Self>, SkyError> {
        let size_px = [width_px, height_px];
        let (start, length) = map_pixels(size_px, rgba_address)?;
        // SAFETY: `rgba_address` comes from `NativeWindows.lockPixels`, and the bitmap of this
        // size stays locked and unchanged until this call returns.
        let rgba = unsafe { std::slice::from_raw_parts(start.as_ptr(), length) };
        Ok(Arc::new(Self(render::SmallerMaps::new(size_px, rgba)?)))
    }
}

struct Attached {
    renderer: render::SurfaceRenderer,
    _window: Box<dyn Send + Sync>,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GlassLens {
    pub left_px: f32,
    pub top_px: f32,
    pub width_px: f32,
    pub height_px: f32,
    pub radius_px: f32,
    pub edge_dp: f32,
    pub alpha: f32,
    pub panel: bool,
}

fn to_lenses(lenses: &[GlassLens]) -> Result<Vec<render::LensInstance>, SkyError> {
    let usable = |lens: &GlassLens| {
        [lens.left_px, lens.top_px].iter().all(|px| px.is_finite())
            && [lens.width_px, lens.height_px, lens.radius_px, lens.edge_dp]
                .iter()
                .all(|size| size.is_finite() && *size > 0.0)
            && (0.0..=1.0).contains(&lens.alpha)
    };
    if lenses.len() >= render::MAX_LENSES || !lenses.iter().all(usable) {
        return Err(SkyError::InvalidArgument {
            reason: format!("unusable glass: {lenses:?}"),
        });
    }
    Ok(lenses
        .iter()
        .map(|lens| render::LensInstance {
            rect_px: [lens.left_px, lens.top_px, lens.width_px, lens.height_px],
            radius_px: lens.radius_px,
            edge_dp: lens.edge_dp,
            alpha: lens.alpha,
            kind: if lens.panel {
                render::LensKind::Panel
            } else {
                render::LensKind::Bar
            },
        })
        .collect())
}

fn unusable(error: &impl ToString) -> SkyError {
    SkyError::InvalidArgument {
        reason: error.to_string(),
    }
}

fn map_pack(fd: RawFd, offset: u64, length: u64) -> Result<Mmap, SkyError> {
    let length = usize::try_from(length).map_err(|error| unusable(&error))?;
    // SAFETY: `fd` is a pack inside the installed app, which Android never changes in place, or
    // the satellite file, which the app only replaces by renaming a new file over it. `offset`
    // and `length` are the ones of that pack.
    unsafe { MmapOptions::new().offset(offset).len(length).map(fd) }
        .map_err(|error| unusable(&error))
}

fn give_back(map: &Mmap) -> Result<(), SkyError> {
    // SAFETY: the map is read-only and backed by a file, so a page given back is read from
    // the file again, with the same bytes, when it is next needed.
    unsafe { map.unchecked_advise(UncheckedAdvice::DontNeed) }.map_err(|error| unusable(&error))
}

fn give_back_packs(core: &engine::Core) -> Result<(), SkyError> {
    core.pack_maps().try_for_each(give_back)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PackFile {
    pub fd: RawFd,
    pub offset: u64,
    pub length: u64,
}

impl PackFile {
    fn map(self) -> Result<Mmap, SkyError> {
        check_size(self.length)?;
        map_pack(self.fd, self.offset, self.length)
    }
}

#[derive(uniffi::Object)]
pub struct AsteroidPack(Arc<engine::AsteroidPack>);

#[uniffi::export]
impl AsteroidPack {
    #[uniffi::constructor]
    pub fn open(fd: RawFd, offset: u64, length: u64) -> Result<Arc<Self>, SkyError> {
        let pack = engine::AsteroidPack::open(map_pack(fd, offset, length)?)?;
        give_back(pack.bytes())?;
        Ok(Arc::new(Self(Arc::new(pack))))
    }
}

#[derive(uniffi::Object)]
pub struct FaintPack(Arc<engine::FaintPack>);

#[uniffi::export]
impl FaintPack {
    #[uniffi::constructor]
    pub fn open(fd: RawFd, offset: u64, length: u64) -> Result<Arc<Self>, SkyError> {
        let pack = engine::FaintPack::open(map_pack(fd, offset, length)?)?;
        give_back(pack.bytes())?;
        Ok(Arc::new(Self(Arc::new(pack))))
    }
}

#[derive(uniffi::Object)]
pub struct GalaxyPack(Arc<engine::GalaxyPack>);

#[uniffi::export]
impl GalaxyPack {
    #[uniffi::constructor]
    pub fn open(fd: RawFd, offset: u64, length: u64) -> Result<Arc<Self>, SkyError> {
        let pack = engine::GalaxyPack::open(map_pack(fd, offset, length)?)?;
        give_back(pack.bytes())?;
        Ok(Arc::new(Self(Arc::new(pack))))
    }
}

#[derive(uniffi::Object)]
pub struct SatellitePack(Arc<engine::SatellitePack>);

#[uniffi::export]
impl SatellitePack {
    #[uniffi::constructor]
    pub fn open(fd: RawFd, offset: u64, length: u64) -> Result<Arc<Self>, SkyError> {
        let pack = engine::SatellitePack::open(map_pack(fd, offset, length)?)?;
        give_back(pack.bytes())?;
        Ok(Arc::new(Self(Arc::new(pack))))
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SatellitePass {
    pub id: u32,
    pub object: SkyObject,
    pub from_unix_ms: i64,
    pub until_unix_ms: i64,
    pub highest_unix_ms: i64,
    pub highest_deg: f64,
    pub from_azimuth_deg: f64,
    pub highest_azimuth_deg: f64,
    pub v_mag: f64,
    pub ends_in_shadow: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PassNews {
    Passes { passes: Vec<SatellitePass> },
    NoData,
    Old { days: u32 },
    TooFar,
}

#[derive(uniffi::Object)]
pub struct PassFinder(engine::PassFinder);

#[uniffi::export]
impl PassFinder {
    pub fn tonight(&self) -> PassNews {
        match self.0.tonight() {
            engine::PassNews::Passes(passes) => PassNews::Passes {
                passes: passes
                    .into_iter()
                    .filter_map(|(index, pass)| self.to_pass(index, pass))
                    .collect(),
            },
            engine::PassNews::NoData => PassNews::NoData,
            engine::PassNews::Old { days } => PassNews::Old { days },
            engine::PassNews::TooFar => PassNews::TooFar,
        }
    }

    pub fn next(&self, number: u32) -> Option<SatellitePass> {
        let (index, pass) = self.0.next(number)?;
        self.to_pass(index, pass)
    }
}

impl PassFinder {
    fn to_pass(&self, index: usize, pass: engine::Pass) -> Option<SatellitePass> {
        let (satellite, name) = self.0.satellite(index)?;
        Some(SatellitePass {
            id: engine::satellite_id(satellite.number)?,
            object: to_satellite(&satellite, name),
            from_unix_ms: pass.from_ms,
            until_unix_ms: pass.until_ms,
            highest_unix_ms: pass.highest_ms,
            highest_deg: pass.highest_rad.to_degrees(),
            from_azimuth_deg: pass.from_azimuth_rad.to_degrees(),
            highest_azimuth_deg: pass.highest_azimuth_rad.to_degrees(),
            v_mag: pass.brightest_mag,
            ends_in_shadow: pass.ends_in_shadow,
        })
    }
}

#[derive(uniffi::Object)]
pub struct SkyEngine {
    sky: Mutex<Sky>,
    pixels_per_dp: f32,
    surface: Mutex<Option<Attached>>,
}

#[uniffi::export]
impl SkyEngine {
    #[uniffi::constructor]
    pub fn new(
        core_pack: PackFile,
        deep_sky_pack: PackFile,
        utc_unix_ms: i64,
        place: Option<Place>,
        time_zone: String,
        pixels_per_dp: f32,
    ) -> Result<Arc<Self>, SkyError> {
        render::check_pixels_per_dp(pixels_per_dp)?;
        sky_time(utc_unix_ms)?;
        let (core, zone) = open_core(core_pack.map()?, deep_sky_pack.map()?, &time_zone)?;
        for map in core.pack_maps() {
            let start = map.as_ptr().expose_provenance();
            memory::narrow_page_faults(&(start..start + map.len()), PACK_FAULT_PAGES);
        }
        give_back_packs(&core)?;
        let observer = core_observer(zone, place)?;
        Ok(Arc::new(Self {
            sky: Mutex::new(Sky::new(
                core,
                0,
                0,
                f64::from(pixels_per_dp),
                utc_unix_ms,
                observer,
            )),
            pixels_per_dp,
            surface: Mutex::new(None),
        }))
    }

    pub fn detach(&self) -> Result<(), SkyError> {
        *self.surface()? = None;
        Ok(())
    }

    pub fn resize(&self, width_px: u32, height_px: u32) -> Result<(), SkyError> {
        self.sky()?.handle(self.resize_command(width_px, height_px));
        if let Some(attached) = self.surface()?.as_mut() {
            attached.renderer.resize(width_px, height_px);
        }
        Ok(())
    }

    pub fn send(&self, command: Command) -> Result<(), SkyError> {
        self.sky()?.handle(to_engine(command)?);
        Ok(())
    }

    pub fn set_glass(&self, lenses: Vec<GlassLens>, solid: bool) -> Result<(), SkyError> {
        let lenses = to_lenses(&lenses)?;
        self.sky()?.set_glass(lenses, solid);
        Ok(())
    }

    pub fn give_back_packs(&self) -> Result<(), SkyError> {
        give_back_packs(self.sky()?.core())
    }

    pub fn add_faint_stars(&self, pack: &FaintPack) -> Result<(), SkyError> {
        self.sky()?.add_faint_stars(Arc::clone(&pack.0));
        Ok(())
    }

    pub fn add_asteroids(&self, pack: &AsteroidPack) -> Result<(), SkyError> {
        self.sky()?.add_asteroids(Arc::clone(&pack.0));
        Ok(())
    }

    pub fn add_galaxies(&self, pack: &GalaxyPack) -> Result<(), SkyError> {
        self.sky()?.add_galaxies(Arc::clone(&pack.0));
        Ok(())
    }

    pub fn add_satellites(&self, pack: &SatellitePack) -> Result<(), SkyError> {
        self.sky()?.add_satellites(Arc::clone(&pack.0));
        Ok(())
    }

    pub fn pass_finder(&self, now_unix_ms: i64) -> Result<Arc<PassFinder>, SkyError> {
        Ok(Arc::new(PassFinder(self.sky()?.pass_finder(now_unix_ms))))
    }

    pub fn sources(&self) -> Result<Vec<Source>, SkyError> {
        Ok(self
            .sky()?
            .sources()
            .map(|(title, credit)| Source {
                title: title.to_owned(),
                credit: credit.to_owned(),
            })
            .collect())
    }

    pub fn place(&self) -> Result<Place, SkyError> {
        let observer = self.sky()?.observer();
        Ok(Place {
            latitude_deg: observer.latitude_rad.to_degrees(),
            longitude_east_deg: observer.longitude_east_rad.to_degrees(),
        })
    }

    pub fn time(&self) -> Result<TimeState, SkyError> {
        let time = self.sky()?.time();
        Ok(TimeState {
            unix_ms: time.unix_ms,
            rate: time.rate,
            live: time.live,
            at_limit: time.at_limit,
        })
    }

    pub fn heading_unix_ms(&self) -> Result<i64, SkyError> {
        Ok(self.sky()?.heading_unix_ms())
    }

    pub fn find_time(
        &self,
        jump: TimeJump,
        first_unix_ms: i64,
        last_unix_ms: i64,
    ) -> Result<Option<i64>, SkyError> {
        Ok(self
            .sky()?
            .find_time(jump.into(), first_unix_ms..=last_unix_ms))
    }

    pub fn tonight(&self) -> Result<Option<TonightReport>, SkyError> {
        let sky = self.sky()?;
        Ok(sky.tonight().and_then(|night| {
            let highlights = sky.highlights(&night);
            to_tonight(&sky, night, highlights)
        }))
    }

    pub fn search(&self, text: String, body_names: Vec<String>) -> Result<Vec<Hit>, SkyError> {
        let count = body_names.len();
        let [
            sun,
            moon,
            mercury,
            venus,
            mars,
            jupiter,
            saturn,
            uranus,
            neptune,
        ] = <[String; 9]>::try_from(body_names).map_err(|_| SkyError::InvalidArgument {
            reason: format!("{count} body names, expected 9"),
        })?;
        let names = [
            sun, mercury, venus, mars, jupiter, saturn, uranus, neptune, moon,
        ];
        let mut sky = self.sky()?;
        let hits = sky.search(&text, &names);
        Ok(hits
            .into_iter()
            .filter_map(|hit| {
                Some(Hit {
                    id: hit.id,
                    object: to_object(sky.core(), hit.target)?,
                    up: hit.up,
                })
            })
            .collect())
    }

    pub fn whats_up(&self) -> Result<Vec<VisibleObject>, SkyError> {
        let mut sky = self.sky()?;
        let seen = sky.whats_up();
        Ok(seen
            .into_iter()
            .filter_map(|seen| {
                Some(VisibleObject {
                    id: seen.id,
                    object: to_object(sky.core(), seen.target)?,
                    altitude_deg: seen.altitude_rad.to_degrees(),
                    azimuth_deg: seen.azimuth_rad.to_degrees(),
                })
            })
            .collect())
    }

    pub fn selected(&self) -> Result<Option<Selected>, SkyError> {
        let sky = self.sky()?;
        Ok(sky
            .selected()
            .and_then(|selected| to_selected(sky.core(), selected)))
    }

    pub fn details(&self) -> Result<Option<Details>, SkyError> {
        Ok(self.sky()?.details().map(Details::from))
    }

    pub fn finish_last_frame(&self) -> Result<(), SkyError> {
        if let Some(attached) = self.surface()?.as_ref() {
            attached.renderer.finish_last_frame()?;
        }
        Ok(())
    }

    pub fn prepare_unseen(&self) -> Result<(), SkyError> {
        let mut sky = self.sky()?;
        if let Some(attached) = self.surface()?.as_mut() {
            attached.renderer.draw_everything();
            sky.redraw_at(0);
        }
        Ok(())
    }

    pub fn frame(&self, now_ns: u64, utc_unix_ms: i64) -> Result<FrameOutcome, SkyError> {
        sky_time(utc_unix_ms)?;
        let mut sky = self.sky()?;
        let mut surface = self.surface()?;
        let Some(attached) = surface.as_mut() else {
            return Ok(FrameOutcome {
                drew: false,
                animating: sky.is_animating(),
                next_frame_ns: None,
                label_requests: Vec::new(),
                map_requests: Vec::new(),
            });
        };
        let mut drew = false;
        if let Some(draw) = sky.frame(now_ns, utc_unix_ms) {
            drew = attached.renderer.render(draw)?;
            if drew {
                sky.forget_sent_points();
            } else {
                sky.redraw_at(now_ns.saturating_add(LOST_FRAME_RETRY_NS));
            }
        }
        let label_requests = if drew {
            sky.label_requests()
                .iter()
                .filter_map(|&id| {
                    Some(LabelRequest {
                        id,
                        text: sky.label_text(id)?.into(),
                        style: sky.label_style(id)?.into(),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok(FrameOutcome {
            drew,
            animating: sky.is_animating(),
            next_frame_ns: sky.next_frame_ns(),
            label_requests,
            map_requests: if drew {
                sky.map_requests().to_vec()
            } else {
                Vec::new()
            },
        })
    }

    pub fn map_image(&self, id: u32) -> Result<Option<Vec<u8>>, SkyError> {
        Ok(self.sky()?.map_image(id).map(<[u8]>::to_vec))
    }

    pub fn add_map(
        &self,
        id: u32,
        rgba_address: u64,
        smaller: &SmallerMaps,
    ) -> Result<(), SkyError> {
        if let Some(attached) = self.surface()?.as_mut() {
            let (start, length) = map_pixels(smaller.0.size_px(), rgba_address)?;
            // SAFETY: `rgba_address` comes from `NativeWindows.lockPixels`, and the bitmap of
            // this size stays locked and unchanged until this call returns.
            let rgba = unsafe { std::slice::from_raw_parts(start.as_ptr(), length) };
            attached
                .renderer
                .upload_map(id as usize, rgba, &smaller.0)?;
        }
        self.sky()?.map_loaded(id);
        Ok(())
    }

    pub fn add_label(
        &self,
        id: u32,
        width_px: u32,
        height_px: u32,
        ink_and_halo: Vec<u8>,
    ) -> Result<(), SkyError> {
        let expected = width_px
            .checked_mul(height_px)
            .and_then(|count| usize::try_from(count).ok()?.checked_mul(2));
        if expected != Some(ink_and_halo.len()) {
            return Err(SkyError::InvalidArgument {
                reason: format!(
                    "{} ink and halo bytes for a {width_px}×{height_px} label",
                    ink_and_halo.len()
                ),
            });
        }
        if self.surface()?.is_none() {
            return Ok(());
        }
        let Some(rect) = self.sky()?.add_label(id, width_px, height_px) else {
            return Ok(());
        };
        if let Some(attached) = self.surface()?.as_mut() {
            attached.renderer.upload_label(rect, &ink_and_halo)?;
        }
        Ok(())
    }
}

impl SkyEngine {
    fn resize_command(&self, width_px: u32, height_px: u32) -> engine::Command {
        engine::Command::Resize {
            width_px,
            height_px,
            pixels_per_dp: f64::from(self.pixels_per_dp),
        }
    }

    fn sky(&self) -> Result<MutexGuard<'_, Sky>, SkyError> {
        self.sky.lock().map_err(|_| SkyError::GraphicsSetup {
            reason: "the sky failed earlier and can't be used".to_owned(),
        })
    }

    fn surface(&self) -> Result<MutexGuard<'_, Option<Attached>>, SkyError> {
        self.surface.lock().map_err(|_| SkyError::GraphicsSetup {
            reason: "the renderer failed earlier and can't be used".to_owned(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct City {
    pub name: String,
    pub region: Option<String>,
    pub country_code: String,
    pub place: Place,
    pub time_zone: String,
    pub population: u32,
}

impl From<engine::City<'_>> for City {
    fn from(city: engine::City<'_>) -> Self {
        Self {
            name: city.name.to_string(),
            region: city.region.map(str::to_owned),
            country_code: city.country_code.to_string(),
            place: Place {
                latitude_deg: city.latitude_deg,
                longitude_east_deg: city.longitude_east_deg,
            },
            time_zone: city.time_zone.to_string(),
            population: city.population,
        }
    }
}

#[derive(Debug, uniffi::Object)]
pub struct Cities(engine::Cities);

#[uniffi::export]
impl Cities {
    #[uniffi::constructor]
    pub fn open(pack: Vec<u8>) -> Result<Arc<Self>, SkyError> {
        check_size(pack.len() as u64)?;
        Ok(Arc::new(Self(engine::Cities::open(pack)?)))
    }

    pub fn search(&self, text: String) -> Vec<City> {
        self.0.search(&text).into_iter().map(City::from).collect()
    }

    pub fn near(&self, place: Place) -> Option<City> {
        let near = self.0.near(place.latitude_deg, place.longitude_east_deg);
        near.map(City::from)
    }

    pub fn time_zone(&self, place: Place) -> Option<String> {
        let zone = self
            .0
            .time_zone(place.latitude_deg, place.longitude_east_deg);
        zone.map(str::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::RenderError;
    use std::f64::consts::PI;
    use std::os::fd::AsRawFd;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    #[test]
    fn tagged_arm64_heap_address_survives_the_jni_round_trip() {
        let tagged_address = 0xB400_007A_1234_5678_usize;
        let from_kotlin = address_to_jlong(tagged_address).cast_unsigned();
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
        assert!(matches!(
            to_engine(Command::SetPlace {
                place: Place {
                    latitude_deg: -33.867,
                    longitude_east_deg: 151.217
                }
            }),
            Ok(engine::Command::SetObserver { observer })
                if near(observer, degrees(-33.867, 151.217), 1e-15)
        ));
        assert_eq!(
            to_engine(Command::Select {
                x_px: 5.5,
                y_px: 6.0
            }),
            Ok(engine::Command::Select {
                x_px: 5.5,
                y_px: 6.0
            })
        );
        assert_eq!(
            to_engine(Command::SetTime {
                unix_ms: -5,
                animated: true
            }),
            Ok(engine::Command::SetTime {
                unix_ms: -5,
                animated: true
            })
        );
        assert_eq!(
            to_engine(Command::ShiftTime { by_ms: i64::MAX }),
            Ok(engine::Command::ShiftTime { by_ms: i64::MAX })
        );
        assert_eq!(
            to_engine(Command::SetRate { rate: 60.0 }),
            Ok(engine::Command::SetRate { rate: 60.0 })
        );
        assert_eq!(
            to_engine(Command::SelectObject { id: 7 }),
            Ok(engine::Command::SelectObject { id: 7 })
        );
        assert_eq!(
            to_engine(Command::Now { animated: true }),
            Ok(engine::Command::Now { animated: true })
        );
        assert_eq!(to_engine(Command::Deselect), Ok(engine::Command::Deselect));
        for on in [true, false] {
            for (layer, expected) in [
                (SkyLayer::Atmosphere, engine::Layer::Atmosphere),
                (SkyLayer::Ground, engine::Layer::Ground),
                (SkyLayer::Names, engine::Layer::Names),
                (SkyLayer::Constellations, engine::Layer::Constellations),
                (SkyLayer::MilkyWay, engine::Layer::MilkyWay),
                (SkyLayer::DeepSky, engine::Layer::DeepSky),
                (SkyLayer::AzimuthalGrid, engine::Layer::AzimuthalGrid),
                (SkyLayer::EquatorialGrid, engine::Layer::EquatorialGrid),
                (SkyLayer::Night, engine::Layer::Night),
                (SkyLayer::Satellites, engine::Layer::Satellites),
            ] {
                assert_eq!(
                    to_engine(Command::SetLayer {
                        layer,
                        on,
                        animated: !on
                    }),
                    Ok(engine::Command::SetLayer {
                        layer: expected,
                        on,
                        animated: !on
                    })
                );
            }
            assert_eq!(
                to_engine(Command::Centre { animated: on }),
                Ok(engine::Command::Centre { animated: on })
            );
            assert_eq!(
                to_engine(Command::LookCloser { animated: on }),
                Ok(engine::Command::LookCloser { animated: on })
            );
            assert_eq!(
                to_engine(Command::LookWide { animated: on }),
                Ok(engine::Command::LookWide { animated: on })
            );
            assert_eq!(
                to_engine(Command::StopPointing { animated: on }),
                Ok(engine::Command::StopPointing { animated: on })
            );
        }
    }

    fn point([x, y, z, w]: [f32; 4], quarter_turns: u8, declination_deg: f32) -> Command {
        Command::Point {
            x,
            y,
            z,
            w,
            quarter_turns,
            declination_deg,
        }
    }

    #[test]
    fn orientations_convert_to_engine_units() {
        assert_eq!(
            to_engine(point([0.5, -0.5, 0.25, 0.75], 3, 90.0)),
            Ok(engine::Command::Point {
                quaternion: [0.5, -0.5, 0.25, 0.75],
                quarter_turns: 3,
                declination_rad: std::f64::consts::FRAC_PI_2,
            })
        );
    }

    #[test]
    fn broken_orientations_are_refused() {
        for command in [
            point([f32::NAN, 0.0, 0.0, 1.0], 0, 0.0),
            point([0.0, 0.0, f32::INFINITY, 1.0], 0, 0.0),
            point([0.0, 0.0, 0.0, 1.0], 0, f32::NAN),
            point([0.0; 4], 0, 0.0),
            point([0.0, 0.0, 0.0, 2.0], 0, 0.0),
            point([0.0, 0.0, 0.0, 1.0], 4, 0.0),
        ] {
            assert!(
                matches!(to_engine(command), Err(SkyError::InvalidArgument { .. })),
                "{command:?}"
            );
        }
    }

    #[test]
    fn place_is_the_observer_in_use() -> Result<(), SkyError> {
        let engine = golden_engine();
        let near = |latitude_deg: f64, longitude_east_deg: f64| {
            engine.place().is_ok_and(|place| {
                (place.latitude_deg - latitude_deg).abs() <= 1e-9
                    && (place.longitude_east_deg - longitude_east_deg).abs() <= 1e-9
            })
        };
        assert!(near(51.4769, -0.0005));
        engine.send(Command::SetPlace {
            place: Place {
                latitude_deg: -33.867,
                longitude_east_deg: 151.217,
            },
        })?;
        assert!(near(-33.867, 151.217));
        Ok(())
    }

    #[test]
    fn rejects_bad_rates() {
        for rate in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 4e7, -4e7] {
            assert!(matches!(
                to_engine(Command::SetRate { rate }),
                Err(SkyError::InvalidArgument { .. })
            ));
        }
        assert_eq!(
            to_engine(Command::SetRate { rate: -3600.0 }),
            Ok(engine::Command::SetRate { rate: -3600.0 })
        );
    }

    #[test]
    fn time_needs_no_surface() {
        let engine = golden_engine();
        assert_eq!(
            engine.time(),
            Ok(TimeState {
                unix_ms: OPEN_MS,
                rate: 1.0,
                live: true,
                at_limit: false
            })
        );
        engine
            .send(Command::ShiftTime { by_ms: 3_600_000 })
            .expect("send");
        assert_eq!(engine.time().expect("time").unix_ms, OPEN_MS + 3_600_000);
    }

    #[test]
    fn find_time_needs_no_surface() {
        let engine = golden_engine();
        assert!(matches!(
            engine.find_time(TimeJump::Sunset, OPEN_MS, OPEN_MS + 86_400_000),
            Ok(Some(unix_ms)) if unix_ms > OPEN_MS
        ));
        assert_eq!(
            engine.find_time(TimeJump::Highest, OPEN_MS, OPEN_MS + 86_400_000),
            Ok(None)
        );
    }

    #[test]
    fn time_jumps_convert() {
        for (jump, expected) in [
            (TimeJump::Sunset, engine::TimeJump::Sunset),
            (TimeJump::Darkness, engine::TimeJump::Darkness),
            (TimeJump::Moonrise, engine::TimeJump::Moonrise),
            (TimeJump::Highest, engine::TimeJump::Highest),
        ] {
            assert_eq!(engine::TimeJump::from(jump), expected);
        }
    }

    #[test]
    fn details_convert_to_foreign_records() {
        let details = |distance| engine::Details {
            ra_rad: std::f64::consts::PI,
            dec_rad: -std::f64::consts::FRAC_PI_4,
            distance: Some(distance),
            spectral_type: Some("M2Ib"),
            size_rad: Some(std::f64::consts::PI / 648_000.0),
            lit: Some(0.5),
            phase: Some(engine::MoonPhase::Full),
            other_names: vec!["HD 1".to_owned()],
            pass: engine::Events {
                rise_ms: Some(1),
                transit_ms: Some(2),
                set_ms: None,
            },
            curve: None,
            satellite: Some(engine::SatelliteFacts {
                height_km: 421.0,
                launch_year: 1998,
                orbit_unix_ms: 3,
            }),
        };
        let light = engine::Distance::LightYears {
            value: 498.0,
            exact: false,
        };
        let found = Details::from(details(light));
        assert!((found.ra_deg - 180.0).abs() < 1e-9 && (found.dec_deg + 45.0).abs() < 1e-9);
        assert!(
            found
                .size_arcsec
                .is_some_and(|size| (size - 1.0).abs() < 1e-9)
        );
        assert_eq!(
            found.distance,
            Some(Distance::LightYears {
                value: 498.0,
                exact: false
            })
        );
        assert_eq!(found.spectral_type.as_deref(), Some("M2Ib"));
        assert_eq!((found.lit, found.phase), (Some(0.5), Some(MoonPhase::Full)));
        assert_eq!(
            (found.rise_unix_ms, found.transit_unix_ms, found.set_unix_ms),
            (Some(1), Some(2), None)
        );
        let satellite = SatelliteFacts {
            height_km: 421.0,
            launch_year: 1998,
            orbit_unix_ms: 3,
        };
        assert_eq!(found.satellite, Some(satellite));
        assert_eq!(
            Details::from(details(engine::Distance::Kilometres(5.0))).distance,
            Some(Distance::Kilometres { value: 5.0 })
        );
    }

    #[test]
    fn selected_converts_to_foreign_records() {
        let engine = golden_engine();
        let sky = engine.sky.lock().expect("sky");
        let convert_in = |target, constellation| {
            to_selected(
                sky.core(),
                engine::Selected {
                    target,
                    v_mag: Some(1.0),
                    altitude_rad: PI / 6.0,
                    azimuth_rad: 2.0 * PI - 0.1,
                    events: engine::Events {
                        rise_ms: Some(1),
                        transit_ms: None,
                        set_ms: Some(3),
                    },
                    up: true,
                    constellation,
                    close: true,
                },
            )
        };
        let convert = |target| convert_in(target, Some(1));
        let sirius = convert(engine::Target::Star(0)).expect("star 0 has an identity");
        assert_eq!(
            sirius.object,
            SkyObject::Star {
                name: Some("Sirius".to_owned()),
                designation: Designation::Hipparcos { number: 32349 }
            }
        );
        assert!((sirius.altitude_deg - 30.0).abs() <= 1e-9);
        assert!((sirius.azimuth_deg - 354.27).abs() <= 1e-2);
        assert_eq!(sirius.v_mag, Some(1.0));
        assert_eq!(sirius.rise_unix_ms, Some(1));
        assert_eq!(sirius.transit_unix_ms, None);
        assert_eq!(sirius.set_unix_ms, Some(3));
        assert!(sirius.up && sirius.close);
        assert_eq!(sirius.constellation.as_deref(), Some("Orion"));
        for unknown in [None, Some(2)] {
            assert_eq!(
                convert_in(engine::Target::Star(0), unknown).map(|selected| selected.constellation),
                Some(None)
            );
        }
        assert_eq!(
            convert(engine::Target::Star(3)).map(|selected| selected.object),
            Some(SkyObject::Star {
                name: None,
                designation: Designation::GaiaDr3 { source_id: 3 }
            })
        );
        assert_eq!(
            convert(engine::Target::Body(astro::Body::Jupiter)).map(|selected| selected.object),
            Some(SkyObject::Body {
                body: BodyKind::Jupiter
            })
        );
        assert_eq!(
            convert(engine::Target::Constellation(1)).map(|selected| selected.object),
            Some(SkyObject::Constellation {
                name: "Orion".to_owned()
            })
        );
        assert_eq!(convert(engine::Target::Star(99)), None);
        assert_eq!(convert(engine::Target::Constellation(2)), None);
    }

    #[test]
    fn deep_sky_objects_cross_whole() {
        let engine = golden_engine();
        let sky = engine.sky.lock().expect("sky");
        let expected = [
            (
                DeepSkyKind::OpenCluster,
                Some("Test Cluster"),
                &["M 201", "NGC 9001"][..],
                [Some(100.0), None, None],
            ),
            (
                DeepSkyKind::Galaxy,
                Some("Test Galaxy"),
                &["M 202", "NGC 9002", "M 203"],
                [Some(180.0), Some(60.0), None],
            ),
            (
                DeepSkyKind::GlobularCluster,
                None,
                &["NGC 9003"],
                [Some(20.0), Some(20.0), None],
            ),
            (
                DeepSkyKind::DarkNebula,
                Some("Test Darkness"),
                &["B 901"],
                [None, None, None],
            ),
            (
                DeepSkyKind::Galaxy,
                None,
                &["NGC 9004"],
                [Some(2.0), Some(1.0), Some(12.76)],
            ),
        ];
        for (index, (kind, name, designations, [major_arcmin, minor_arcmin, blue_mag])) in
            expected.into_iter().enumerate()
        {
            assert_eq!(
                to_object(sky.core(), engine::Target::DeepSky(index)),
                Some(SkyObject::DeepSky {
                    kind,
                    name: name.map(str::to_owned),
                    designations: designations.iter().map(ToString::to_string).collect(),
                    major_arcmin,
                    minor_arcmin,
                    blue_mag,
                })
            );
        }
        assert_eq!(to_object(sky.core(), engine::Target::DeepSky(5)), None);
    }

    const BODY_KINDS: [BodyKind; 9] = [
        BodyKind::Sun,
        BodyKind::Moon,
        BodyKind::Mercury,
        BodyKind::Venus,
        BodyKind::Mars,
        BodyKind::Jupiter,
        BodyKind::Saturn,
        BodyKind::Uranus,
        BodyKind::Neptune,
    ];

    fn body_names() -> Vec<String> {
        BODY_KINDS.iter().map(|kind| format!("{kind:?}")).collect()
    }

    #[test]
    fn search_returns_foreign_records() {
        let engine = golden_engine();
        let hits = engine.search("sirius".to_owned(), body_names());
        let objects: Vec<_> = hits
            .expect("nine names")
            .into_iter()
            .map(|hit| (hit.id, hit.object))
            .collect();
        assert_eq!(
            objects,
            [(
                9,
                SkyObject::Star {
                    name: Some("Sirius".to_owned()),
                    designation: Designation::Hipparcos { number: 32349 }
                }
            )]
        );
    }

    #[test]
    fn visible_objects_are_in_degrees() -> Result<(), SkyError> {
        let engine = golden_engine();
        let seen = engine.whats_up()?;
        assert!(!seen.is_empty());
        for object in seen {
            engine.send(Command::SelectObject { id: object.id })?;
            let card = engine.selected()?.expect("a card");
            assert_eq!(card.object, object.object);
            assert!((card.altitude_deg - object.altitude_deg).abs() <= 1e-9);
            assert!((card.azimuth_deg - object.azimuth_deg).abs() <= 1e-9);
        }
        Ok(())
    }

    #[test]
    fn every_body_is_found_by_its_own_name() {
        let engine = golden_engine();
        for body in BODY_KINDS {
            let hits = engine
                .search(format!("{body:?}"), body_names())
                .expect("nine names");
            assert_eq!(hits[0].object, SkyObject::Body { body });
            engine
                .send(Command::SelectObject { id: hits[0].id })
                .expect("a known id");
            let selected = engine.selected().expect("an engine");
            assert_eq!(
                selected.map(|selected| selected.object),
                Some(SkyObject::Body { body })
            );
        }
    }

    #[test]
    fn search_needs_nine_body_names() {
        for count in [0, 8, 10] {
            assert!(matches!(
                golden_engine().search("mars".to_owned(), vec![String::new(); count]),
                Err(SkyError::InvalidArgument { .. })
            ));
        }
    }

    #[test]
    fn tonight_returns_foreign_records() {
        let engine = golden_engine();
        let report = engine.tonight().expect("an engine").expect("a night");
        assert!(report.window.from_unix_ms <= OPEN_MS && OPEN_MS < report.window.until_unix_ms);
        assert!(!report.planets.is_empty());
        let objects = report
            .planets
            .iter()
            .map(|planet| (planet.id, planet.body))
            .chain([(report.moon.id, BodyKind::Moon)]);
        for (id, body) in objects {
            engine
                .send(Command::SelectObject { id })
                .expect("a known id");
            let selected = engine.selected().expect("an engine");
            assert_eq!(
                selected.map(|selected| selected.object),
                Some(SkyObject::Body { body })
            );
            let hits = engine
                .search(format!("{body:?}"), body_names())
                .expect("nine names");
            assert_eq!(hits[0].id, id);
        }
    }

    #[test]
    fn every_part_of_the_night_converts() {
        let engine = golden_engine();
        let sky = engine.sky.lock().expect("sky");
        let span = |from_ms, until_ms| engine::Span { from_ms, until_ms };
        let night = engine::Night {
            window: span(1, 2),
            sun_down: Some(span(3, 4)),
            dark: Some(span(5, 6)),
            moon: engine::MoonNight {
                phase: engine::MoonPhase::LastQuarter,
                illuminated: 0.25,
                rise_ms: Some(7),
                set_ms: Some(8),
                up_ms: Some(9),
            },
            planets: vec![
                engine::PlanetNight {
                    body: astro::Body::Saturn,
                    seen: span(10, 11),
                    best_ms: 12,
                },
                engine::PlanetNight {
                    body: astro::Body::Mars,
                    seen: span(13, 14),
                    best_ms: 15,
                },
            ],
        };
        let highlights = vec![
            engine::Highlight::Meeting {
                bodies: [astro::Body::Jupiter, astro::Body::Moon],
                separation_rad: std::f64::consts::FRAC_PI_2,
                covered: false,
                best_ms: 16,
            },
            engine::Highlight::Meeting {
                bodies: [astro::Body::Saturn, astro::Body::Moon],
                separation_rad: 0.0,
                covered: true,
                best_ms: 20,
            },
            engine::Highlight::Shower {
                index: 1,
                hourly_rate: 25.0,
                moonlit: true,
                best_ms: 17,
            },
            engine::Highlight::Shower {
                index: 0,
                hourly_rate: 20.0,
                moonlit: false,
                best_ms: 18,
            },
            engine::Highlight::Shower {
                index: 2,
                hourly_rate: 15.0,
                moonlit: false,
                best_ms: 19,
            },
        ];
        let time_span = |from_unix_ms, until_unix_ms| TimeSpan {
            from_unix_ms,
            until_unix_ms,
        };
        let expected = TonightReport {
            window: time_span(1, 2),
            sun_down: Some(time_span(3, 4)),
            dark: Some(time_span(5, 6)),
            moon: MoonNight {
                id: 8,
                phase: MoonPhase::LastQuarter,
                illuminated: 0.25,
                rise_unix_ms: Some(7),
                set_unix_ms: Some(8),
                up_unix_ms: Some(9),
            },
            planets: vec![
                PlanetNight {
                    id: 5,
                    body: BodyKind::Saturn,
                    seen: time_span(10, 11),
                    best_unix_ms: 12,
                },
                PlanetNight {
                    id: 3,
                    body: BodyKind::Mars,
                    seen: time_span(13, 14),
                    best_unix_ms: 15,
                },
            ],
            highlights: vec![
                Highlight {
                    id: 4,
                    best_unix_ms: 16,
                    event: SkyEvent::Meeting {
                        body: BodyKind::Moon,
                        near: BodyKind::Jupiter,
                        separation_deg: 90.0,
                        covered: false,
                    },
                },
                Highlight {
                    id: 5,
                    best_unix_ms: 20,
                    event: SkyEvent::Meeting {
                        body: BodyKind::Moon,
                        near: BodyKind::Saturn,
                        separation_deg: 0.0,
                        covered: true,
                    },
                },
                Highlight {
                    id: 14,
                    best_unix_ms: 17,
                    event: SkyEvent::Shower {
                        name: "Southern Delta Aquariids".to_owned(),
                        constellation: "Orion".to_owned(),
                        moonlit: true,
                    },
                },
                Highlight {
                    id: 13,
                    best_unix_ms: 18,
                    event: SkyEvent::Shower {
                        name: "Lyrids".to_owned(),
                        constellation: "Boötes".to_owned(),
                        moonlit: false,
                    },
                },
            ],
        };
        assert_eq!(to_tonight(&sky, night, highlights), Some(expected));
    }

    #[test]
    fn a_suggestion_carries_its_object() {
        let engine = golden_engine();
        let highlight = {
            let sky = engine.sky.lock().expect("sky");
            let suggest = |index| {
                let highlight = engine::Highlight::WellPlaced {
                    index,
                    needs_aid: true,
                    best_ms: 21,
                };
                to_highlight(&sky, highlight)
            };
            assert_eq!(suggest(2), None);
            suggest(1).expect("a suggestion")
        };
        assert_eq!(highlight.best_unix_ms, 21);
        engine
            .send(Command::SelectObject { id: highlight.id })
            .expect("select");
        let object = engine
            .selected()
            .expect("sky")
            .map(|selected| selected.object);
        let Some(object @ SkyObject::DeepSky { .. }) = object else {
            panic!("{object:?}");
        };
        let needs_aid = true;
        assert_eq!(highlight.event, SkyEvent::WellPlaced { object, needs_aid });
    }

    #[test]
    fn moon_phases_keep_their_names() {
        for (phase, expected) in [
            (engine::MoonPhase::New, MoonPhase::New),
            (engine::MoonPhase::WaxingCrescent, MoonPhase::WaxingCrescent),
            (engine::MoonPhase::FirstQuarter, MoonPhase::FirstQuarter),
            (engine::MoonPhase::WaxingGibbous, MoonPhase::WaxingGibbous),
            (engine::MoonPhase::Full, MoonPhase::Full),
            (engine::MoonPhase::WaningGibbous, MoonPhase::WaningGibbous),
            (engine::MoonPhase::LastQuarter, MoonPhase::LastQuarter),
            (engine::MoonPhase::WaningCrescent, MoonPhase::WaningCrescent),
        ] {
            assert_eq!(MoonPhase::from(phase), expected);
        }
    }

    #[test]
    fn tonight_is_missing_after_the_supported_years() {
        let engine = golden_engine();
        engine
            .send(Command::SetTime {
                unix_ms: 4_133_980_799_999,
                animated: false,
            })
            .expect("send");
        assert_eq!(engine.tonight(), Ok(None));
    }

    #[test]
    fn rejects_non_finite_select() {
        assert!(matches!(
            to_engine(Command::Select {
                x_px: f32::NAN,
                y_px: 0.0
            }),
            Err(SkyError::InvalidArgument { .. })
        ));
    }

    #[test]
    fn selection_needs_no_surface() {
        let engine = golden_engine();
        assert_eq!(
            engine.send(Command::Select {
                x_px: 10.0,
                y_px: 10.0
            }),
            Ok(())
        );
        assert_eq!(engine.selected(), Ok(None));
    }

    fn degrees(latitude_deg: f64, longitude_east_deg: f64) -> astro::Observer {
        astro::Observer {
            latitude_rad: latitude_deg * PI / 180.0,
            longitude_east_rad: longitude_east_deg * PI / 180.0,
        }
    }

    fn arcseconds(latitude_arcsec: f64, longitude_east_arcsec: f64) -> astro::Observer {
        degrees(latitude_arcsec / 3600.0, longitude_east_arcsec / 3600.0)
    }

    fn near(observer: astro::Observer, expected: astro::Observer, tolerance_rad: f64) -> bool {
        (observer.latitude_rad - expected.latitude_rad).abs() <= tolerance_rad
            && (observer.longitude_east_rad - expected.longitude_east_rad).abs() <= tolerance_rad
    }

    #[test]
    fn places_are_checked_and_converted() {
        assert!(
            observer_from_place(Place {
                latitude_deg: 51.5,
                longitude_east_deg: -0.1
            })
            .is_ok_and(|observer| near(observer, degrees(51.5, -0.1), 1e-15))
        );
        for (latitude_deg, longitude_east_deg) in [
            (90.0001, 0.0),
            (0.0, 180.5),
            (f64::NAN, 0.0),
            (0.0, f64::NAN),
        ] {
            assert!(matches!(
                observer_from_place(Place {
                    latitude_deg,
                    longitude_east_deg
                }),
                Err(SkyError::InvalidArgument { .. })
            ));
        }
        assert!(
            observer_from_place(Place {
                latitude_deg: -90.0,
                longitude_east_deg: -180.0
            })
            .is_ok_and(|observer| near(observer, degrees(-90.0, -180.0), 1e-15))
        );
    }

    #[test]
    fn observer_falls_back_from_place_to_zone_to_greenwich() {
        let place = Place {
            latitude_deg: 51.5,
            longitude_east_deg: -0.1,
        };
        let core_observer = |place, time_zone: &str| {
            let (_, zone) = open_core(mapped(GOLDEN)?, mapped(GOLDEN_DEEP_SKY)?, time_zone)?;
            core_observer(zone, place)
        };
        assert!(
            core_observer(Some(place), "Australia/Sydney").is_ok_and(|observer| near(
                observer,
                degrees(51.5, -0.1),
                1e-15
            ))
        );
        assert!(
            core_observer(None, "Australia/Sydney").is_ok_and(|observer| near(
                observer,
                arcseconds(-121_920.0, 544_380.0),
                1e-12
            ))
        );
        assert!(
            core_observer(None, "Asia/Calcutta").is_ok_and(|observer| near(
                observer,
                arcseconds(81_120.0, 318_120.0),
                1e-12
            ))
        );
        for time_zone in ["Etc/UTC", "", &"A".repeat(200)] {
            assert!(core_observer(None, time_zone).is_ok_and(|observer| near(
                observer,
                engine::DEFAULT_OBSERVER,
                1e-15
            )));
        }
        assert!(matches!(
            open_packs(b"nope", GOLDEN_DEEP_SKY).map(|_| ()),
            Err(SkyError::CorruptPack { .. })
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

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden.syzp");
    const GOLDEN_DEEP_SKY: &[u8] = include_bytes!("../../skydata/tests/data/golden-deep-sky.syzp");
    const OPEN_MS: i64 = 1_796_760_000_000;

    fn file_of(bytes: &[u8]) -> std::fs::File {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "syzygy-pack-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, bytes).expect("a pack is written");
        let file = std::fs::File::open(&path).expect("the pack opens");
        std::fs::remove_file(&path).expect("the pack's name goes");
        file
    }

    fn pack_file(file: &std::fs::File) -> PackFile {
        PackFile {
            fd: file.as_raw_fd(),
            offset: 0,
            length: file.metadata().expect("the pack has a size").len(),
        }
    }

    fn mapped(bytes: &[u8]) -> Result<Mmap, SkyError> {
        pack_file(&file_of(bytes)).map()
    }

    fn open_packs(core: &[u8], deep_sky: &[u8]) -> Result<Arc<SkyEngine>, SkyError> {
        SkyEngine::new(
            pack_file(&file_of(core)),
            pack_file(&file_of(deep_sky)),
            OPEN_MS,
            None,
            "Etc/UTC".to_owned(),
            2.0,
        )
    }

    fn golden_engine() -> Arc<SkyEngine> {
        open_packs(GOLDEN, GOLDEN_DEEP_SKY).expect("golden packs open")
    }

    fn faint_pack(offset: u64, length: u64) -> Result<Arc<FaintPack>, SkyError> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../skydata/tests/data/golden-faint-stars.syzp"
        );
        let file = std::fs::File::open(path).expect("the golden faint pack is there");
        FaintPack::open(file.as_raw_fd(), offset, length)
    }

    #[test]
    fn faint_stars_cross_the_binding() -> Result<(), SkyError> {
        let engine = golden_engine();
        let pack = faint_pack(0, 516)?;
        assert!(!engine.sky()?.is_animating());
        engine.add_faint_stars(&pack)?;
        drop(pack);
        assert!(engine.sky()?.is_animating());
        let hits = engine.search("HIP 4".to_owned(), vec!["Sun".to_owned(); 9])?;
        let objects: Vec<SkyObject> = hits.into_iter().map(|hit| hit.object).collect();
        assert_eq!(
            objects,
            [SkyObject::Star {
                name: None,
                designation: Designation::Hipparcos { number: 4 },
            }]
        );
        assert!(matches!(
            faint_pack(4, 512),
            Err(SkyError::CorruptPack { .. })
        ));
        assert!(matches!(
            FaintPack::open(-1, 0, 516),
            Err(SkyError::InvalidArgument { .. })
        ));
        Ok(())
    }

    #[test]
    fn asteroids_cross_the_binding() -> Result<(), SkyError> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../skydata/tests/data/golden-asteroids.syzp"
        );
        let file = std::fs::File::open(path).expect("the golden asteroid pack is there");
        let length = file.metadata().expect("the file has a length").len();
        let pack = AsteroidPack::open(file.as_raw_fd(), 0, length)?;
        let engine = golden_engine();
        let sources = engine.sources()?.len();
        engine.add_asteroids(&pack)?;
        assert_eq!(engine.sources()?.len(), sources + 1);
        let asteroid = |number, name: Option<&str>| SkyObject::Asteroid {
            number,
            name: name.map(str::to_owned),
        };
        for (text, expected) in [
            ("ceres", asteroid(1, Some("Ceres"))),
            ("5000", asteroid(5000, None)),
        ] {
            let hits = engine.search(text.to_owned(), vec!["Sun".to_owned(); 9])?;
            assert_eq!(hits[0].object, expected);
            assert!(hits[0].up.is_some());
        }
        Ok(())
    }

    #[test]
    fn satellites_cross_the_binding() -> Result<(), SkyError> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../skydata/tests/data/golden-satellites.syzp"
        );
        let file = std::fs::File::open(path).expect("the golden satellite pack is there");
        let length = file.metadata().expect("the file has a length").len();
        assert!(SatellitePack::open(file.as_raw_fd(), 0, length / 2).is_err());
        let pack = SatellitePack::open(file.as_raw_fd(), 0, length)?;
        let engine = golden_engine();
        let sources = engine.sources()?.len();
        engine.add_satellites(&pack)?;
        let with_satellites = engine.sources()?.len();
        assert!(with_satellites > sources);
        engine.add_satellites(&pack)?;
        assert_eq!(engine.sources()?.len(), with_satellites);
        engine.send(Command::SetTime {
            unix_ms: 1_796_731_200_000,
            animated: false,
        })?;
        let hits = engine.search("space station".to_owned(), vec![String::new(); 9])?;
        let station = SkyObject::Satellite {
            number: 25_544,
            name: "ISS (ZARYA)".to_owned(),
            kind: SatelliteKind::Station,
        };
        assert_eq!(hits[0].object, station);
        assert!(hits[0].up.is_some());
        Ok(())
    }

    #[test]
    fn passes_cross_the_binding() -> Result<(), SkyError> {
        const DAY_MS: i64 = 86_400_000;
        const NOON_MS: i64 = 1_796_731_200_000;
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../skydata/tests/data/golden-satellites.syzp"
        );
        let file = std::fs::File::open(path).expect("the golden satellite pack is there");
        let length = file.metadata().expect("the file has a length").len();
        let pack = SatellitePack::open(file.as_raw_fd(), 0, length)?;
        let engine = golden_engine();
        engine.send(Command::SetPlace {
            place: Place {
                latitude_deg: 23.0,
                longitude_east_deg: 26.0,
            },
        })?;
        engine.send(Command::SetTime {
            unix_ms: NOON_MS,
            animated: false,
        })?;
        assert_eq!(engine.pass_finder(NOON_MS)?.tonight(), PassNews::NoData);
        engine.add_satellites(&pack)?;
        let finder = engine.pass_finder(NOON_MS)?;
        let PassNews::Passes { passes } = finder.tonight() else {
            panic!("no passes");
        };
        let station = SkyObject::Satellite {
            number: 25_544,
            name: "ISS (ZARYA)".to_owned(),
            kind: SatelliteKind::Station,
        };
        let pass = passes
            .iter()
            .find(|pass| pass.object == station)
            .expect("the station passes");
        assert_eq!(finder.next(25_544).as_ref(), Some(pass));
        assert_eq!(finder.next(1), None);
        assert!((pass.from_unix_ms..pass.until_unix_ms).contains(&pass.highest_unix_ms));
        assert!((10.0..=90.0).contains(&pass.highest_deg));
        for azimuth_deg in [pass.from_azimuth_deg, pass.highest_azimuth_deg] {
            assert!((0.0..360.0).contains(&azimuth_deg));
        }
        engine.send(Command::SelectObject { id: pass.id })?;
        let selected = engine.selected()?.map(|selected| selected.object);
        assert_eq!(selected, Some(station));
        engine.send(Command::SetTime {
            unix_ms: NOON_MS + 30 * DAY_MS,
            animated: false,
        })?;
        for (days, news) in [(0, PassNews::TooFar), (12, PassNews::Old { days: 12 })] {
            let finder = engine.pass_finder(NOON_MS + days * DAY_MS)?;
            assert_eq!(finder.tonight(), news);
        }
        Ok(())
    }

    #[test]
    fn galaxies_cross_the_binding() -> Result<(), SkyError> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../skydata/tests/data/golden-galaxies.syzp"
        );
        let file = std::fs::File::open(path).expect("the golden galaxy pack is there");
        let length = file.metadata().expect("the file has a length").len();
        let pack = GalaxyPack::open(file.as_raw_fd(), 0, length)?;
        let engine = golden_engine();
        let sources = engine.sources()?.len();
        engine.add_galaxies(&pack)?;
        assert_eq!(engine.sources()?.len(), sources + 1);
        let galaxy = |name: &str, major_arcmin, minor_arcmin| SkyObject::DeepSky {
            kind: DeepSkyKind::Galaxy,
            name: None,
            designations: vec![name.to_owned()],
            major_arcmin,
            minor_arcmin,
            blue_mag: None,
        };
        for (text, expected) in [
            ("pgc 101", galaxy("PGC 101", Some(1.5), Some(0.5))),
            (
                "WISEA J100004.80+100100.0",
                galaxy("WISEA J100004.80+100100.0", None, None),
            ),
        ] {
            let hits = engine.search(text.to_owned(), vec!["Sun".to_owned(); 9])?;
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].object, expected);
        }
        Ok(())
    }

    #[test]
    fn cities_cross_the_binding() -> Result<(), SkyError> {
        const PACK: &[u8] = include_bytes!("../../skydata/tests/data/golden-cities.syzp");
        let cities = Cities::open(PACK.to_vec())?;
        let koln = City {
            name: "Köln".to_owned(),
            region: Some("Rhine".to_owned()),
            country_code: "DE".to_owned(),
            place: Place {
                latitude_deg: 50.93,
                longitude_east_deg: 6.95,
            },
            time_zone: "Europe/Berlin".to_owned(),
            population: 1_000_000,
        };
        assert_eq!(
            cities.search("cologne".to_owned()),
            std::slice::from_ref(&koln)
        );
        assert_eq!(cities.near(koln.place), Some(koln.clone()));
        assert_eq!(cities.time_zone(koln.place), Some(koln.time_zone));
        let nowhere = Place {
            latitude_deg: f64::NAN,
            longitude_east_deg: 0.0,
        };
        assert_eq!(cities.near(nowhere), None);
        assert!(matches!(
            Cities::open(GOLDEN.to_vec()),
            Err(SkyError::CorruptPack { .. })
        ));
        Ok(())
    }

    #[test]
    fn sources_come_from_both_packs() -> Result<(), SkyError> {
        assert_eq!(
            golden_engine().sources()?,
            ["Test stars, CC0 1.0", "Test objects, CC0 1.0"].map(|title| Source {
                title: title.to_owned(),
                credit: "Syzygy".to_owned(),
            })
        );
        Ok(())
    }

    #[test]
    fn engine_opens_without_a_surface() {
        let engine = golden_engine();
        let outcome = engine.frame(0, OPEN_MS).expect("frame");
        assert!(!outcome.drew);
        assert_eq!(outcome.next_frame_ns, None);
    }

    #[test]
    fn commands_apply_without_a_surface() {
        let engine = golden_engine();
        assert_eq!(engine.resize(64, 64), Ok(()));
        for command in [
            Command::DragStart {
                x_px: 10.0,
                y_px: 10.0,
            },
            Command::DragTo {
                x_px: 40.0,
                y_px: 10.0,
            },
            Command::DragEnd {
                velocity_x_px_per_s: 3000.0,
                velocity_y_px_per_s: 0.0,
            },
        ] {
            assert_eq!(engine.send(command), Ok(()));
        }
        let outcome = engine.frame(0, OPEN_MS).expect("frame");
        assert!(!outcome.drew && outcome.animating);
    }

    #[test]
    fn frame_without_a_surface_keeps_the_sky_dirty() {
        let engine = golden_engine();
        engine.frame(0, OPEN_MS).expect("frame");
        assert!(engine.sky.lock().expect("sky").frame(0, OPEN_MS).is_some());
    }

    #[test]
    fn add_label_checks_its_input() {
        let engine = golden_engine();
        assert!(matches!(
            engine.add_label(9, 8, 4, vec![0; 63]),
            Err(SkyError::InvalidArgument { .. })
        ));
        assert!(matches!(
            engine.add_label(9, u32::MAX, 2, Vec::new()),
            Err(SkyError::InvalidArgument { .. })
        ));
        assert_eq!(engine.add_label(u32::MAX, 8, 4, vec![0; 64]), Ok(()));
    }

    #[test]
    fn add_label_without_a_surface_is_ignored() {
        let engine = golden_engine();
        assert_eq!(engine.add_label(9, 8, 4, vec![0; 64]), Ok(()));
        let outcome = engine.frame(0, OPEN_MS).expect("frame");
        assert!(!outcome.drew);
        assert!(outcome.label_requests.is_empty());
    }

    #[test]
    fn a_map_needs_pixels_of_its_size() {
        let address = [0_u8; 4].as_ptr().expose_provenance() as u64;
        assert_eq!(
            map_pixels([2, 3], address).map(|(_, length)| length),
            Ok(24)
        );
        for (size_px, address) in [([2, 3], 0), ([u32::MAX, u32::MAX], address)] {
            assert!(
                matches!(
                    map_pixels(size_px, address),
                    Err(SkyError::InvalidArgument { .. })
                ),
                "{size_px:?}"
            );
        }
    }

    #[test]
    fn maps_are_read_from_the_pack() {
        let engine = golden_engine();
        assert_eq!(engine.map_image(4), Ok(Some(b"Jupiter".to_vec())));
        assert_eq!(engine.map_image(1), Ok(None));
        assert_eq!(engine.map_image(u32::MAX), Ok(None));
        let smaller = SmallerMaps(render::SmallerMaps::new([1, 1], &[0; 4]).expect("a map"));
        assert_eq!(engine.add_map(4, 0, &smaller), Ok(()));
        let outcome = engine.frame(0, OPEN_MS).expect("frame");
        assert!(outcome.map_requests.is_empty());
    }

    #[test]
    fn label_texts_convert() {
        let engine = golden_engine();
        let sky = engine.sky.lock().expect("sky");
        let convert = |id| sky.label_text(id).map(LabelText::from);
        assert_eq!(
            convert(4),
            Some(LabelText::Body {
                body: BodyKind::Jupiter
            })
        );
        assert_eq!(
            convert(8),
            Some(LabelText::Body {
                body: BodyKind::Moon
            })
        );
        assert_eq!(
            convert(9),
            Some(LabelText::Name {
                text: "Sirius".to_owned()
            })
        );
        assert_eq!(
            convert(13),
            Some(LabelText::Constellation {
                name: "Boötes".to_owned()
            })
        );
    }

    #[test]
    fn detach_without_attach_is_harmless() {
        let engine = golden_engine();
        assert_eq!(engine.detach(), Ok(()));
        assert_eq!(engine.detach(), Ok(()));
    }

    #[test]
    fn rejects_bad_density_size_and_time() {
        let open = |pack: &[u8], utc_unix_ms, pixels_per_dp| {
            SkyEngine::new(
                pack_file(&file_of(pack)),
                pack_file(&file_of(GOLDEN_DEEP_SKY)),
                utc_unix_ms,
                None,
                "Etc/UTC".to_owned(),
                pixels_per_dp,
            )
            .map(|_| ())
        };
        let too_big = vec![0; usize::try_from(MAX_PACK_BYTES).expect("it fits") + 1];
        for pixels_per_dp in [0.0, -1.0, f32::NAN] {
            assert!(matches!(
                open(GOLDEN, OPEN_MS, pixels_per_dp),
                Err(SkyError::InvalidArgument { .. })
            ));
        }
        assert!(matches!(
            open(&too_big, OPEN_MS, 2.0),
            Err(SkyError::InvalidArgument { .. })
        ));
        assert!(matches!(
            open(GOLDEN, -2_240_524_800_000, 2.0),
            Err(SkyError::InvalidArgument { .. })
        ));
        assert!(matches!(
            open(b"nope", OPEN_MS, 2.0),
            Err(SkyError::CorruptPack { .. })
        ));
        assert!(matches!(
            open_packs(GOLDEN, &too_big).map(|_| ()),
            Err(SkyError::InvalidArgument { .. })
        ));
        assert!(matches!(
            open_packs(GOLDEN, GOLDEN).map(|_| ()),
            Err(SkyError::CorruptPack { .. })
        ));
    }

    #[test]
    fn bad_glass_is_refused() {
        let good = GlassLens {
            left_px: -4.0,
            top_px: 0.0,
            width_px: 100.0,
            height_px: 50.0,
            radius_px: 25.0,
            edge_dp: 16.0,
            alpha: 1.0,
            panel: true,
        };
        let engine = golden_engine();
        assert!(engine.set_glass(vec![good; 7], false).is_ok());
        for bad in [
            vec![good; 8],
            vec![GlassLens {
                left_px: f32::NAN,
                ..good
            }],
            vec![GlassLens {
                width_px: -1.0,
                ..good
            }],
            vec![GlassLens {
                edge_dp: 0.0,
                ..good
            }],
            vec![GlassLens { alpha: 1.5, ..good }],
        ] {
            assert!(matches!(
                engine.set_glass(bad, false),
                Err(SkyError::InvalidArgument { .. })
            ));
        }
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
            Command::SetPlace {
                place: Place {
                    latitude_deg: f64::NAN,
                    longitude_east_deg: 0.0,
                },
            },
            Command::SetPlace {
                place: Place {
                    latitude_deg: 91.0,
                    longitude_east_deg: 0.0,
                },
            },
        ] {
            assert!(matches!(
                to_engine(command),
                Err(SkyError::InvalidArgument { .. })
            ));
        }
    }
}
