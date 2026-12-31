use std::f64::consts::{FRAC_PI_2, TAU};
use std::ops::RangeInclusive;
use std::sync::Arc;

use almanac::{Crossing, Events, Sight};
use astro::rotate;
use render::{AtlasRect, LensInstance, LensKind, MAX_LABELS, MAX_LENSES};
use skydata::Magnitude;

use crate::asteroids::{AsteroidPack, AsteroidView, Asteroids};
use crate::atmosphere::{self, NIGHT_LIMIT_MAG};
use crate::bodies::BodyPlace;
use crate::camera::{Camera, azimuth_rad};
use crate::clock::{Clock, TimeState};
use crate::details::Outlook;
use crate::discs::{self, Drawn};
use crate::fades::{Fades, Layer};
use crate::faint::{self, FaintPack};
use crate::galaxies::{self, GalaxyPack};
use crate::grids;
use crate::labels::{self, LabelStyle, LabelText, Labels, Surroundings};
use crate::maps::Maps;
use crate::pointing::view_from_phone;
use crate::satellites::{SatelliteDots, SatellitePack, Satellites};
use crate::scene::{Scene, apparent_horizontal};
use crate::search;
use crate::select::{Hit, Selected, Tap, Target, Visible};
use crate::tiles::TileView;
use crate::{BODY_COUNT, Core, STAR_EPOCH_JD, deep_sky, satellites, to_f32};

const EARTH_ROTATION_RAD_PER_S: f64 = 7.292_115_146_706_979e-5;
const CARD_REFRESH_S: f64 = 1.0;
const TICK_PX: f64 = 0.5;
const CLOSE_TICK_PX: f64 = 0.1;
const TIME_REST_NS: u64 = 400_000_000;
const SELECT_RADIUS_DP: f64 = 24.0;
const MAX_LISTED: usize = 20;
const FAINTEST_LISTED_BODY_MAG: f64 = 5.0;
const FAINTEST_LISTED_STAR_MAG: f64 = 1.5;
const RING_EDGE_DP: f32 = 9.0;
const EVENTS_MAX_AGE_MS: i64 = almanac::WINDOW_MS - 86_400_000;
const REVERSE_EVENTS_INTERVAL_MS: f64 = 250.0;
const CLOSE_SHARE: f64 = 0.4;
const CLOSEST_DEEP_SKY_FOV_RAD: f64 = std::f64::consts::PI / 180.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Resize {
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f64,
    },
    DragStart {
        x_px: f64,
        y_px: f64,
    },
    DragTo {
        x_px: f64,
        y_px: f64,
    },
    DragEnd {
        velocity_x_px_per_s: f64,
        velocity_y_px_per_s: f64,
    },
    Zoom {
        scale: f64,
    },
    SetObserver {
        observer: astro::Observer,
    },
    Select {
        x_px: f64,
        y_px: f64,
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
        layer: Layer,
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
        quaternion: [f64; 4],
        quarter_turns: u8,
        declination_rad: f64,
    },
    StopPointing {
        animated: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeJump {
    Sunset,
    Darkness,
    Moonrise,
    Highest,
}

#[derive(Debug)]
pub struct Sky {
    pub(crate) camera: Camera,
    clock: Clock,
    observer: astro::Observer,
    pub(crate) scene: Scene,
    selection: Option<Target>,
    follows: bool,
    is_pinched: bool,
    events: Option<(Target, i64, Events)>,
    pub(crate) outlook: Option<Outlook>,
    pub(crate) index: Option<search::Index>,
    pub(crate) core: Core,
    draw: render::DrawList,
    glass: Vec<LensInstance>,
    labels: Labels,
    maps: Maps,
    faint: TileView,
    galaxies: TileView,
    pub(crate) asteroids: AsteroidView,
    pub(crate) satellites: SatelliteDots,
    check_at_ns: Option<u64>,
    dirty: bool,
    deadline_ns: Option<u64>,
    is_time_moved: bool,
    time_rests_ns: Option<u64>,
}

impl Sky {
    pub fn new(
        core: Core,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f64,
        wall_unix_ms: i64,
        observer: astro::Observer,
    ) -> Self {
        let clock = Clock::new(wall_unix_ms);
        let scene = Scene::new(
            &core.bodies,
            astro::Utc::clamped(clock.state().unix_ms),
            observer,
            Fades::new(),
        );
        Self {
            camera: Camera::new(width_px, height_px, pixels_per_dp),
            clock,
            observer,
            scene,
            selection: None,
            follows: false,
            is_pinched: false,
            events: None,
            outlook: None,
            index: None,
            maps: Maps::new(|id| core.map_image(id).is_some()),
            core,
            draw: render::DrawList {
                camera: render::Camera {
                    view_from_icrs: [[0.0; 3]; 3],
                    fov_rad: 0.0,
                    zenith_view: [0.0; 3],
                },
                star_motion: render::StarMotion {
                    earth_beta: [0.0; 3],
                    years: 0.0,
                },
                bodies: Vec::with_capacity(BODY_COUNT),
                faint_stars: Vec::new(),
                faint_version: 0,
                galaxies: Vec::new(),
                galaxy_version: 0,
                discs: Vec::with_capacity(BODY_COUNT),
                labels: Vec::with_capacity(MAX_LABELS),
                sky_linear: [0.0; 3],
                sun: None,
                ground_linear: atmosphere::GROUND_NIGHT_LINEAR.map(to_f32),
                limit_mag: to_f32(NIGHT_LIMIT_MAG),
                full_brightness_mag: 0.0,
                arcs: Vec::with_capacity(render::MAX_ARCS),
                line_alpha: 0.0,
                figure: None,
                milky_way_alpha: 0.0,
                deep_sky_count: 0,
                deep_sky_alpha: 0.0,
                deep_sky_limit_mag: 0.0,
                atmosphere: 1.0,
                ground_level: 0.0,
                line_reach: 1.0,
                grid: 0.0,
                night: 0.0,
                lenses: Vec::with_capacity(MAX_LENSES),
                glass_shade: 0.0,
                glass_solid: false,
            },
            glass: Vec::new(),
            labels: Labels::new(),
            faint: TileView::default(),
            galaxies: TileView::default(),
            asteroids: AsteroidView::default(),
            satellites: SatelliteDots::default(),
            check_at_ns: None,
            dirty: true,
            deadline_ns: None,
            is_time_moved: false,
            time_rests_ns: None,
        }
    }

    pub fn add_faint_stars(&mut self, pack: Arc<FaintPack>) {
        self.core.faint = Some(pack);
        self.scene.layers.set(Layer::FaintStars, true, true);
        self.dirty = true;
    }

    pub fn add_asteroids(&mut self, pack: Arc<AsteroidPack>) {
        self.core.sources.extend(pack.credits().iter().cloned());
        self.core.asteroids = Some(Asteroids::new(pack));
        self.index = None;
        self.dirty = true;
    }

    pub fn add_galaxies(&mut self, pack: Arc<GalaxyPack>) {
        self.core.sources.extend(pack.credits().iter().cloned());
        self.core.galaxies = Some(pack);
        self.dirty = true;
    }

    pub fn add_satellites(&mut self, pack: Arc<SatellitePack>) {
        if let Some(Target::Satellite(index)) = self.selection {
            let known = self.core.satellite(index);
            let index = known.and_then(|(satellite, _)| pack.find(satellite.number));
            self.selection = index.map(Target::Satellite);
        }
        self.core.satellites = Some(Satellites::new(pack));
        self.satellites = SatelliteDots::default();
        self.index = None;
        self.dirty = true;
    }

    pub fn handle(&mut self, command: Command) {
        match command {
            Command::Resize {
                width_px,
                height_px,
                pixels_per_dp,
            } => {
                self.camera.width_px = width_px;
                self.camera.height_px = height_px;
                self.camera.pixels_per_dp = pixels_per_dp;
                self.camera.hold(None);
                self.dirty = true;
            }
            Command::DragStart { x_px, y_px } => {
                self.dirty |= self.camera.is_travelling();
                self.camera.drag_start([x_px, y_px]);
            }
            Command::DragTo { x_px, y_px } => self.dirty |= self.camera.drag_to([x_px, y_px]),
            Command::DragEnd {
                velocity_x_px_per_s,
                velocity_y_px_per_s,
            } => {
                self.camera
                    .drag_end([velocity_x_px_per_s, velocity_y_px_per_s]);
                self.follows &= std::mem::take(&mut self.is_pinched);
                if self.follows {
                    self.camera.start_turn(true, None);
                }
            }
            Command::Zoom { scale } => {
                self.is_pinched |= self.camera.is_dragged();
                self.dirty |= self.camera.zoom(scale);
            }
            Command::SetObserver { observer } => {
                self.observer = observer;
                self.follows = false;
                self.events = None;
                self.dirty = true;
            }
            Command::Select { x_px, y_px } => {
                if self.dirty {
                    self.refresh_scene();
                }
                self.selection = self.object_at([x_px, y_px]);
                self.follows = false;
                self.camera.hold(None);
                self.events = None;
                self.dirty = true;
            }
            Command::SetTime { unix_ms, animated } => {
                self.clock.set_time(unix_ms, animated);
                self.is_time_moved = true;
                self.dirty = true;
            }
            Command::ShiftTime { by_ms } => {
                self.clock.shift(by_ms);
                self.is_time_moved = true;
                self.dirty = true;
            }
            Command::SetRate { rate } => {
                self.clock.set_rate(rate);
                self.dirty = true;
            }
            Command::Now { animated } => {
                self.clock.follow_wall(animated);
                self.dirty = true;
            }
            Command::SetLayer {
                layer,
                on,
                animated,
            } => {
                self.scene.layers.set(layer, on, animated);
                self.dirty = true;
            }
            Command::SelectObject { id } => {
                if let Some(target) = self.core.target(id) {
                    self.selection = Some(target);
                    self.follows = false;
                    self.camera.hold(None);
                    self.events = None;
                    self.dirty = true;
                }
            }
            Command::Deselect => {
                self.selection = None;
                self.follows = false;
                self.camera.hold(None);
                self.events = None;
                self.dirty = true;
            }
            Command::Centre { animated } => {
                if self.dirty {
                    self.refresh_scene();
                }
                if let Some(target) = self.selection {
                    self.camera
                        .start_turn(animated, self.showing_fov_rad(target));
                    self.follows = matches!(target, Target::Satellite(_));
                    self.dirty = true;
                }
            }
            Command::LookCloser { animated } => {
                if self.dirty {
                    self.refresh_scene();
                }
                if let Some(fov_rad) = self.close_fov_rad() {
                    self.camera.start_turn(animated, Some(fov_rad));
                    self.dirty = true;
                }
            }
            Command::LookWide { animated } => {
                self.camera.start_zoom(animated, FRAC_PI_2);
                self.dirty = true;
            }
            Command::Point {
                quaternion,
                quarter_turns,
                declination_rad,
            } => {
                self.follows = false;
                self.camera
                    .point(view_from_phone(quaternion, quarter_turns, declination_rad));
            }
            Command::StopPointing { animated } => self.camera.stop_pointing(animated),
        }
    }

    fn object_at(&self, at_px: [f64; 2]) -> Option<Target> {
        let (core, scene, camera) = (&self.core, &self.scene, &self.camera);
        let radius_px = SELECT_RADIUS_DP * camera.pixels_per_dp;
        let star_limit_mag = scene.star_limit_mag(camera.fov_rad);
        let mut tap = Tap::new(at_px, radius_px);
        let offer_star = |tap: &mut Tap, (target, icrs, v_mag, reach_px)| {
            if let Some(px) = scene.screen_px(camera, icrs)
                && tap.is_close(px, reach_px)
                && scene.dimmed_mag(icrs, v_mag) < star_limit_mag
            {
                tap.offer(target, px, v_mag, reach_px);
            }
        };
        for (index, (body, place)) in astro::Body::ALL.into_iter().zip(scene.places).enumerate() {
            let reach_px = match discs::drawn(scene, camera, index) {
                Drawn::Disc { radius_px } => discs::reach_px(index, radius_px),
                Drawn::Dot => 0.0,
                Drawn::Hidden => continue,
            };
            if let Some(place) = place {
                let body = (Target::Body(body), place.direction, place.v_mag, reach_px);
                offer_star(&mut tap, body);
            }
        }
        for spot in self.satellites.shown() {
            if let Some(v_mag) = spot.v_mag {
                let target = Target::Satellite(spot.index);
                offer_star(&mut tap, (target, spot.place.direction, v_mag, 0.0));
            }
        }
        let (centre, reach_rad) = scene.catalogue_cone(camera, at_px, radius_px)?;
        let near = scene.near(camera, at_px, radius_px);
        for (index, star) in core.stars_around(centre, reach_rad, star_limit_mag) {
            let v_mag = f64::from(crate::shown_v_mag(&star));
            if v_mag > tap.faintest_mag() {
                break;
            }
            let star = crate::vectors(&star);
            if v_mag < star_limit_mag && near(star.position) {
                let icrs = scene.moved(&star);
                offer_star(&mut tap, (Target::Star(index), icrs, v_mag, 0.0));
            }
        }
        let is_faint = tap.faintest_mag() > NIGHT_LIMIT_MAG;
        let faint_stars = is_faint.then(|| faint::near(core, scene, camera, at_px, radius_px));
        let faint_stars = faint_stars.into_iter().flatten();
        faint_stars.for_each(|star| offer_star(&mut tap, star));
        let limit_mag = scene.deep_sky_limit_mag(camera.fov_rad);
        let objects =
            core.deep_sky
                .visible(scene, limit_mag, 0..core.deep_sky.object_count(), near);
        for seen in objects {
            if let Some(px) = scene.screen_px_at(camera, seen.horizontal) {
                tap.offer(Target::DeepSky(seen.index), px, seen.mag, 0.0);
            }
        }
        let galaxies = is_faint.then(|| galaxies::near(core, scene, camera, at_px, radius_px));
        let asteroids = self.asteroids.shown().iter();
        let asteroids = asteroids
            .map(|&(index, place)| (Target::Asteroid(index), place.direction, place.v_mag, 0.0));
        galaxies.into_iter().flatten().chain(asteroids).for_each(
            |(target, icrs, v_mag, reach_px)| {
                if let Some(px) = scene.screen_px(camera, icrs) {
                    tap.offer(target, px, v_mag, reach_px);
                }
            },
        );
        tap.target()
    }

    pub fn set_glass(&mut self, lenses: Vec<LensInstance>, solid: bool) {
        if self.glass != lenses || self.draw.glass_solid != solid {
            self.glass = lenses;
            self.draw.glass_solid = solid;
            self.dirty = true;
        }
    }

    pub fn frame(&mut self, now_ns: u64, wall_unix_ms: i64) -> Option<&render::DrawList> {
        self.dirty |= self.camera.step_glide(now_ns) || self.is_animating();
        let shown_ms = self.clock.advance(wall_unix_ms);
        let due = self
            .deadline_ns
            .is_some_and(|deadline_ns| now_ns >= deadline_ns);
        let is_changed = self.check_satellites(now_ns);
        if !self.dirty && !due && !is_changed {
            return None;
        }
        self.dirty = false;
        if std::mem::take(&mut self.is_time_moved) {
            self.time_rests_ns = now_ns.checked_add(TIME_REST_NS);
        }
        self.time_rests_ns = self.time_rests_ns.filter(|&rests_ns| rests_ns > now_ns);
        let is_steady = self.time_rests_ns.is_none()
            && !self.clock.is_gliding()
            && self.clock.state().rate.abs() <= 1.0;
        let layers = &mut self.scene.layers;
        let is_shown =
            is_steady || !layers.shows(Layer::Satellites) || self.core.satellites.is_none();
        layers.set(Layer::SatelliteTime, is_shown, is_shown);
        layers.step(now_ns);
        self.refresh_scene();
        self.refresh_events(shown_ms);
        let selected = self
            .selection
            .and_then(|target| self.place(target))
            .map(|(icrs, _)| icrs);
        let selected_horizontal = selected.map(|icrs| self.scene.drawn_horizontal(icrs));
        let towards_rad = selected_horizontal.map(azimuth_altitude_rad);
        self.camera
            .step_turn(now_ns, towards_rad, self.clock.is_gliding());
        self.camera.step_zoom(now_ns);
        self.camera.step_point(now_ns);
        self.follows &= towards_rad.is_some_and(|[_, altitude_rad]| altitude_rad >= 0.0);
        if let Some(towards_rad) = towards_rad.filter(|_| self.follows) {
            self.camera.keep_on(towards_rad);
        }
        let object = selected_horizontal.zip(self.selection);
        self.camera.hold(selected_horizontal);
        let scene = &self.scene;
        let layers = &scene.layers;
        self.draw.camera = self.camera.to_render(scene.horizontal_from_icrs);
        self.draw.star_motion = render::StarMotion {
            earth_beta: scene.epoch.earth_beta.map(to_f32),
            years: to_f32(scene.epoch.years),
        };
        discs::fill(
            scene,
            &self.camera,
            &self.core.bodies,
            &mut self.maps,
            &mut self.draw.bodies,
            &mut self.draw.discs,
        );
        self.asteroids.refresh(
            &self.core,
            scene,
            &self.camera,
            self.selection,
            &mut self.draw,
        );
        self.satellites.refresh(
            &self.core,
            scene,
            &self.camera,
            self.selection,
            &mut self.draw,
        );
        let tick_ns = self
            .tick_interval_ns()
            .and_then(|interval_ns| now_ns.checked_add(interval_ns));
        let rests_ns = self
            .time_rests_ns
            .filter(|_| self.core.satellites.is_some());
        self.deadline_ns = tick_ns.into_iter().chain(rests_ns).min();
        let is_checked = self.core.satellites.as_ref().is_some_and(|satellites| {
            is_steady && satellites.may_be_seen(scene, &self.camera, shown_ms)
        });
        let next_check_ns = || now_ns.checked_add(satellites::CHECK_NS);
        self.check_at_ns = self
            .check_at_ns
            .or_else(next_check_ns)
            .filter(|_| is_checked);
        self.draw.milky_way_alpha = to_f32(
            layers.amount(Layer::MilkyWay)
                * atmosphere::milky_way_alpha(scene.limit_mag, self.camera.fov_rad),
        );
        if self.draw.milky_way_alpha > 0.0 {
            self.maps.want(render::MILKY_WAY_MAP);
        }
        let deep_sky_limit_mag = scene.deep_sky_limit_mag(self.camera.fov_rad);
        self.draw.deep_sky_alpha = to_f32(scene.deep_sky_alpha());
        self.draw.deep_sky_limit_mag = to_f32(deep_sky_limit_mag);
        let drawn = self.core.deep_sky.drawn_count(scene, deep_sky_limit_mag);
        self.draw.deep_sky_count = u32::try_from(drawn).unwrap_or(0);
        faint::refresh(
            &mut self.faint,
            &self.core,
            scene,
            &self.camera,
            &mut self.draw,
        );
        galaxies::refresh(
            &mut self.galaxies,
            &self.core,
            scene,
            &self.camera,
            &mut self.draw,
        );
        self.draw.limit_mag = to_f32(scene.star_limit_mag(self.camera.fov_rad));
        self.draw.full_brightness_mag = to_f32(scene.full_brightness_mag(self.camera.fov_rad));
        let sky_linear = atmosphere::sky_linear(scene.sun_altitude_rad);
        let ground_linear = atmosphere::ground_linear(scene.sun_altitude_rad);
        self.draw.sky_linear = sky_linear.map(to_f32);
        self.draw.ground_linear = ground_linear.map(to_f32);
        self.draw.sun = scene.sun_horizontal.map(|sun| render::SkySun {
            direction_view: astro::rotate(self.camera.view_from_horizontal(), sun).map(to_f32),
            low: to_f32(atmosphere::low_sun(scene.sun_altitude_rad)),
        });
        let night = layers.amount(Layer::Night);
        self.draw.night = to_f32(night);
        self.draw.glass_shade = to_f32(atmosphere::glass_shade(scene.sun_altitude_rad, night));
        self.draw.arcs.clear();
        for grid in grids::shown(scene, &self.camera) {
            grid.add_arcs(scene, &self.camera, &mut self.draw.arcs);
        }
        self.draw.arcs.truncate(render::MAX_ARCS);
        self.draw.line_alpha = to_f32(scene.line_alpha());
        self.draw.line_reach = to_f32(layers.amount(Layer::Constellations));
        self.draw.grid = to_f32(
            layers
                .amount(Layer::AzimuthalGrid)
                .max(layers.amount(Layer::EquatorialGrid)),
        );
        self.draw.atmosphere = to_f32(layers.amount(Layer::Atmosphere));
        self.draw.ground_level = to_f32(scene.ground_level);
        let figure = self
            .selection
            .zip(selected)
            .and_then(|(target, icrs)| match target {
                Target::Constellation(index) => Some(index),
                Target::Satellite(_) => None,
                _ => self.core.constellations.at(icrs),
            });
        self.draw.figure = figure.and_then(|index| u32::try_from(index).ok());
        self.draw.lenses.clear();
        self.draw
            .lenses
            .extend(object.and_then(|(horizontal, target)| {
                let is_lit = matches!(target, Target::Constellation(_))
                    && scene.line_alpha() > 0.0
                    && !scene.is_under_ground(horizontal)
                    && self
                        .core
                        .lines
                        .iter()
                        .any(|line| Some(line.constellation) == self.draw.figure);
                if is_lit {
                    return None;
                }
                let centre_px = self.camera.project(horizontal)?;
                let radius_px = discs::ring_radius_px(&self.core, scene, &self.camera, target);
                let [left_px, top_px] = centre_px.map(|centre_px| to_f32(centre_px - radius_px));
                let side_px = to_f32(2.0 * radius_px);
                Some(LensInstance {
                    rect_px: [left_px, top_px, side_px, side_px],
                    radius_px: to_f32(radius_px),
                    edge_dp: RING_EDGE_DP,
                    alpha: 1.0,
                    kind: LensKind::Ring,
                })
            }));
        self.draw.lenses.extend_from_slice(&self.glass);
        self.labels.place(
            &self.core,
            scene,
            &self.camera,
            &Surroundings {
                selection: self.selection,
                figure,
                lenses: &self.glass,
                asteroids: self.asteroids.shown(),
                satellites: self.satellites.shown(),
            },
            &mut self.draw.labels,
        );
        self.labels
            .place_marks(scene, &self.camera, &self.glass, &mut self.draw.labels);
        Some(&self.draw)
    }

    pub fn selected(&self) -> Option<Selected> {
        let target = self.selection?;
        let (icrs, v_mag) = self.place(target)?;
        let [azimuth_rad, altitude_rad] = self.apparent_direction(icrs);
        Some(Selected {
            target,
            v_mag,
            altitude_rad,
            azimuth_rad,
            events: self
                .events
                .filter(|&(of, ..)| of == target)
                .map_or_else(Events::default, |(.., events)| events),
            up: self.is_up(target, icrs),
            constellation: match target {
                Target::Constellation(_) | Target::Satellite(_) => None,
                _ => self.core.constellations.at(icrs),
            },
            close: self.camera.is_close()
                || self
                    .close_fov_rad()
                    .is_some_and(|fov_rad| self.camera.fov_rad <= fov_rad * 1.001),
        })
    }

    pub fn search(&mut self, text: &str, body_names: &[String]) -> Vec<Hit> {
        if self.dirty {
            self.refresh_scene();
        }
        let ids = self
            .index
            .get_or_insert_with(|| search::Index::new(&self.core))
            .find(&self.core, text, body_names);
        ids.into_iter()
            .filter_map(|id| {
                let target = self.core.target(id)?;
                let up = self.is_clearly_up(target).or_else(|| {
                    let (icrs, _) = self.place(target)?;
                    Some(self.is_up(target, icrs))
                });
                Some(Hit { id, target, up })
            })
            .collect()
    }

    pub fn whats_up(&mut self) -> Vec<Visible> {
        if self.dirty {
            self.refresh_scene();
        }
        let settled = self.scene_with(self.scene.layers.settled());
        let bodies = astro::Body::ALL
            .into_iter()
            .filter(|&body| {
                self.body_place(body).is_some_and(|place| {
                    body == astro::Body::Sun || !discs::is_covered(&self.scene, &place)
                })
            })
            .map(|body| (Target::Body(body), FAINTEST_LISTED_BODY_MAG));
        let stars = self
            .core
            .named_stars
            .iter()
            .filter(|star| f64::from(star.v_mag) <= FAINTEST_LISTED_STAR_MAG)
            .map(|star| (Target::Star(star.index), FAINTEST_LISTED_STAR_MAG));
        let satellites = self.satellites.shown().iter();
        let satellites =
            satellites.map(|spot| (Target::Satellite(spot.index), FAINTEST_LISTED_STAR_MAG));
        let mut seen: Vec<(f64, Visible)> = bodies
            .chain(stars)
            .chain(satellites)
            .filter_map(|(target, faintest_mag)| {
                let (icrs, v_mag) = self.place(target)?;
                let v_mag = v_mag.filter(|&v_mag| v_mag <= faintest_mag)?;
                let [azimuth_rad, altitude_rad] = self.apparent_direction(icrs);
                let visible = Visible {
                    id: self.core.id(target)?,
                    target,
                    altitude_rad,
                    azimuth_rad,
                };
                (altitude_rad > 0.0 && settled.visible(icrs, v_mag)).then_some((v_mag, visible))
            })
            .collect();
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        seen.truncate(MAX_LISTED);
        seen.into_iter().map(|(_, visible)| visible).collect()
    }

    pub fn time(&self) -> TimeState {
        self.clock.state()
    }

    pub fn heading_unix_ms(&self) -> i64 {
        self.clock.heading_ms()
    }

    pub(crate) fn is_time_gliding(&self) -> bool {
        self.clock.is_gliding()
    }

    pub fn find_time(&self, jump: TimeJump, day: RangeInclusive<i64>) -> Option<i64> {
        let from_ms = *day.start();
        let ephemeris = self.core.bodies.ephemeris();
        let sun_sets_to = |level_rad| {
            almanac::sun_crossing(
                ephemeris,
                self.observer,
                level_rad,
                Crossing::Setting,
                from_ms,
            )
        };
        let found = match jump {
            TimeJump::Sunset => sun_sets_to(almanac::SUN_MOON_RISE_RAD),
            TimeJump::Darkness => sun_sets_to(almanac::ASTRONOMICAL_RAD),
            TimeJump::Moonrise => {
                let moon = Sight::Body(astro::Body::Moon);
                almanac::events(ephemeris, moon, self.observer, from_ms).rise_ms
            }
            TimeJump::Highest => {
                let sight = self.sight(self.selection?)?;
                almanac::highest(ephemeris, sight, self.observer, from_ms)
            }
        };
        found.filter(|unix_ms| day.contains(unix_ms))
    }

    pub fn tonight(&self) -> Option<almanac::Night> {
        almanac::night(
            self.core.bodies.ephemeris(),
            self.observer,
            self.clock.heading_ms(),
        )
    }

    pub fn highlights(&self, night: &almanac::Night) -> Vec<almanac::Highlight> {
        almanac::highlights(
            self.core.bodies.ephemeris(),
            self.observer,
            night,
            &self.core.showers,
            &self.core.deep_sky.candidates,
        )
    }

    pub fn object_id(&self, target: Target) -> Option<u32> {
        self.core.id(target)
    }

    pub fn label_requests(&self) -> &[u32] {
        self.labels.requests()
    }

    pub fn label_text(&self, id: u32) -> Option<LabelText<'_>> {
        labels::text(&self.core, id)
    }

    pub fn label_style(&self, id: u32) -> Option<LabelStyle> {
        labels::style(&self.core, id)
    }

    pub fn add_label(&mut self, id: u32, width_px: u32, height_px: u32) -> Option<AtlasRect> {
        self.label_text(id)?;
        let rect = self.labels.insert(id, width_px, height_px)?;
        self.dirty = true;
        Some(rect)
    }

    pub fn clear_labels(&mut self) {
        self.labels.clear();
        self.dirty = true;
    }

    pub fn map_requests(&self) -> &[u32] {
        self.maps.requests()
    }

    pub fn map_image(&mut self, id: u32) -> Option<&[u8]> {
        let id = usize::try_from(id).ok()?;
        let image = self.core.map_image(id)?;
        self.maps.asked(id);
        Some(image)
    }

    pub fn map_loaded(&mut self, id: u32) {
        self.maps.load(id as usize);
        self.dirty = true;
    }

    pub fn clear_maps(&mut self) {
        self.maps.clear();
        self.dirty = true;
    }

    pub fn clear_points(&mut self) {
        self.faint = TileView::default();
        self.galaxies = TileView::default();
        self.dirty = true;
    }

    pub fn forget_sent_points(&mut self) {
        if !self.is_animating() {
            self.draw.faint_stars = Vec::new();
            self.draw.galaxies = Vec::new();
        }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    pub fn sources(&self) -> impl Iterator<Item = (&str, &str)> {
        let satellites = self.core.satellites.iter();
        let satellites = satellites.flat_map(|satellites| satellites.pack().credits());
        let sources = self.core.sources.iter().chain(satellites);
        sources.map(|(title, credit)| (&**title, &**credit))
    }

    pub fn with_geometry<T>(&self, work: impl FnOnce(render::Geometry<'_>) -> T) -> T {
        work(render::Geometry {
            points: &self.core.star_points(),
            lines: &self.core.lines,
            deep_sky: &self.core.deep_sky.instances(),
        })
    }

    #[must_use]
    pub fn observer(&self) -> astro::Observer {
        self.observer
    }

    pub fn next_frame_ns(&self) -> Option<u64> {
        self.deadline_ns.into_iter().chain(self.check_at_ns).min()
    }

    pub fn redraw_at(&mut self, now_ns: u64) {
        self.deadline_ns = Some(now_ns);
    }

    pub fn is_animating(&self) -> bool {
        self.camera.is_gliding()
            || self.camera.is_travelling()
            || self.clock.is_gliding()
            || self.scene.layers.is_moving()
    }

    pub(crate) fn selection(&self) -> Option<Target> {
        self.selection
    }

    pub(crate) fn place(&self, target: Target) -> Option<([f64; 3], Option<f64>)> {
        match target {
            Target::Body(body) => {
                let place = self.body_place(body)?;
                Some((place.direction, Some(place.v_mag)))
            }
            Target::Star(index) => Some((
                self.core.star_direction(index, &self.scene.epoch)?,
                Some(self.core.star_v_mag(index)?),
            )),
            Target::Constellation(index) => {
                let directions = &self.core.constellations.label_directions;
                Some((*directions.get(index)?, None))
            }
            Target::DeepSky(index) => {
                let v_mag = match self.core.deep_sky.object(index)?.magnitude {
                    Some(Magnitude::Visual(v_mag)) => Some(v_mag),
                    Some(Magnitude::Blue(_)) | None => None,
                };
                Some((
                    self.core.deep_sky.direction(index, &self.scene.epoch)?,
                    v_mag,
                ))
            }
            Target::FaintStar(index) => faint::place(&self.core, &self.scene, index)
                .map(|(icrs, v_mag)| (icrs, Some(v_mag))),
            Target::Asteroid(index) => {
                let place = self.asteroid_place(index)?;
                Some((place.direction, Some(place.v_mag)))
            }
            Target::Galaxy(index) => galaxies::place(&self.core, &self.scene, index)
                .map(|(icrs, v_mag)| (icrs, Some(v_mag))),
            Target::Satellite(index) => satellites::place(&self.core, &self.scene, index)
                .map(|spot| (spot.place.direction, spot.v_mag)),
        }
    }

    pub(crate) fn asteroid_place(&self, index: usize) -> Option<BodyPlace> {
        self.asteroids.place(&self.core, &self.scene.vantage, index)
    }

    fn showing_fov_rad(&self, target: Target) -> Option<f64> {
        let (icrs, Some(v_mag)) = self.place(target)? else {
            return None;
        };
        let fov_rad = match target {
            Target::FaintStar(_) => self.scene.fov_showing_rad(icrs, v_mag),
            Target::Satellite(_) => {
                let fov_rad = self.scene.fov_showing_rad(icrs, v_mag);
                let dimmed_mag = self.scene.dimmed_mag(icrs, v_mag);
                let is_shown_at = |fov_rad| dimmed_mag < self.scene.star_limit_mag(fov_rad);
                if is_shown_at(self.camera.fov_rad) || !is_shown_at(fov_rad) {
                    return None;
                }
                fov_rad
            }
            Target::Asteroid(_) => self.scene.fov_showing_asteroid_rad(icrs, v_mag),
            Target::Galaxy(_) => deep_sky::fov_showing_rad(v_mag),
            _ => return None,
        };
        (fov_rad < self.camera.fov_rad).then_some(fov_rad)
    }

    fn close_fov_rad(&self) -> Option<f64> {
        let framing = |radius_rad: f64| 4.0 * (2.0 * radius_rad / (4.0 * CLOSE_SHARE)).atan();
        match self.selection? {
            Target::Body(body) => Some(framing(self.body_place(body)?.radius_rad)),
            Target::DeepSky(index) => {
                let major_rad = self.core.deep_sky.object(index)?.major_rad;
                let fov_rad = framing(major_rad.unwrap_or(0.0) / 2.0);
                Some(fov_rad.clamp(CLOSEST_DEEP_SKY_FOV_RAD, FRAC_PI_2))
            }
            Target::Galaxy(index) => {
                let galaxy = self.core.galaxy(index)?;
                let fov_rad = framing(galaxy.major_rad.unwrap_or(0.0) / 2.0);
                Some(
                    fov_rad
                        .clamp(CLOSEST_DEEP_SKY_FOV_RAD, FRAC_PI_2)
                        .min(deep_sky::fov_showing_rad(galaxy.display_mag)),
                )
            }
            Target::Star(_)
            | Target::Constellation(_)
            | Target::FaintStar(_)
            | Target::Asteroid(_)
            | Target::Satellite(_) => None,
        }
    }

    pub(crate) fn body_place(&self, body: astro::Body) -> Option<BodyPlace> {
        let index = astro::Body::ALL.iter().position(|&each| each == body)?;
        self.scene.places[index]
    }

    fn apparent_direction(&self, icrs: [f64; 3]) -> [f64; 2] {
        azimuth_altitude_rad(apparent_horizontal(rotate(
            self.scene.horizontal_from_icrs,
            icrs,
        )))
    }

    fn is_clearly_up(&self, target: Target) -> Option<bool> {
        let Target::Asteroid(index) = target else {
            return None;
        };
        let vantage = &self.scene.vantage;
        let (icrs, margin_rad) = self.asteroids.rough_direction(&self.core, vantage, index)?;
        let above_rad = self.true_altitude_rad(icrs) - almanac::RISE_RAD;
        (above_rad.abs() > margin_rad).then_some(above_rad > 0.0)
    }

    fn true_altitude_rad(&self, icrs: [f64; 3]) -> f64 {
        let horizontal = rotate(self.scene.horizontal_from_icrs, icrs);
        horizontal[2].clamp(-1.0, 1.0).asin()
    }

    fn is_up(&self, target: Target, icrs: [f64; 3]) -> bool {
        let rise_level_rad = match target {
            Target::Body(body) => almanac::rise_level_rad(Sight::Body(body)),
            _ => almanac::RISE_RAD,
        };
        self.true_altitude_rad(icrs) >= rise_level_rad
    }

    fn check_satellites(&mut self, now_ns: u64) -> bool {
        if self.check_at_ns.is_none_or(|at_ns| now_ns < at_ns) {
            return false;
        }
        self.check_at_ns = now_ns.checked_add(satellites::CHECK_NS);
        self.refresh_scene();
        self.satellites
            .check_next(&self.core, &self.scene, &self.camera, self.selection)
    }

    fn refresh_scene(&mut self) {
        self.scene = self.scene_with(self.scene.layers);
    }

    fn scene_with(&self, layers: Fades) -> Scene {
        Scene::new(
            &self.core.bodies,
            astro::Utc::clamped(self.clock.state().unix_ms),
            self.observer,
            layers,
        )
    }

    pub(crate) fn events_from_ms(&self) -> Option<i64> {
        self.events.map(|(_, from_ms, _)| from_ms)
    }

    fn refresh_events(&mut self, shown_ms: i64) {
        let Some(target) = self.selection else {
            return;
        };
        if self.clock.is_gliding() && self.events.is_some_and(|(of, ..)| of == target) {
            return;
        }
        let reverse_slack_ms = -self.clock.state().rate * REVERSE_EVENTS_INTERVAL_MS;
        let fresh = self.events.is_some_and(|(of, from_ms, events)| {
            let stale_ms = [events.rise_ms, events.transit_ms, events.set_ms]
                .into_iter()
                .flatten()
                .fold(from_ms + EVENTS_MAX_AGE_MS, i64::min);
            of == target
                && shown_ms < stale_ms
                && (shown_ms >= from_ms || ((from_ms - shown_ms) as f64) < reverse_slack_ms)
        });
        if fresh {
            return;
        }
        self.events = self.sight(target).map(|sight| {
            let ephemeris = self.core.bodies.ephemeris();
            let events = almanac::events(ephemeris, sight, self.observer, shown_ms);
            (target, shown_ms, events)
        });
    }

    pub(crate) fn sight(&self, target: Target) -> Option<Sight> {
        let star = match target {
            Target::Body(body) => return Some(Sight::Body(body)),
            Target::Asteroid(index) => {
                let asteroids = self.core.asteroids.as_ref()?;
                let tdb_jd = astro::tdb_jd(self.scene.vantage.utc);
                let orbit = asteroids.orbit(self.core.bodies.ephemeris(), index, tdb_jd)?;
                return Some(Sight::Orbit(orbit));
            }
            Target::Star(index) => self.core.star_vectors(index)?,
            Target::Constellation(index) => astro::StarVectors {
                position: *self.core.constellations.label_directions.get(index)?,
                motion_rad_per_year: [0.0; 3],
            },
            Target::DeepSky(index) => self.core.deep_sky.vectors(index)?,
            Target::FaintStar(index) => faint::vectors(&self.core.faint_star(index)?),
            Target::Galaxy(index) => deep_sky::vectors(&self.core.galaxy(index)?),
            Target::Satellite(_) => return None,
        };
        Some(Sight::Star {
            star,
            epoch_jd: STAR_EPOCH_JD,
        })
    }

    fn tick_interval_ns(&self) -> Option<u64> {
        let px_per_s = EARTH_ROTATION_RAD_PER_S * self.camera.fastest_px_per_rad()?;
        let tick_px = if self.camera.is_close() {
            CLOSE_TICK_PX
        } else {
            TICK_PX
        };
        let rate = self.clock.state().rate.abs();
        let mut interval_s = tick_px / (px_per_s * rate);
        if self.selection.is_some() && rate > 0.0 {
            interval_s = interval_s.min(CARD_REFRESH_S);
        }
        let satellite_px_per_s = self.satellites.fastest_px_per_s(&self.scene, &self.camera);
        interval_s = interval_s.min(TICK_PX / (satellite_px_per_s * rate));
        let interval = std::time::Duration::try_from_secs_f64(interval_s).ok()?;
        u64::try_from(interval.as_nanos()).ok()
    }
}

pub(crate) fn azimuth_altitude_rad(horizontal: [f64; 3]) -> [f64; 2] {
    [
        azimuth_rad(horizontal).rem_euclid(TAU),
        horizontal[2].atan2(horizontal[0].hypot(horizontal[1])),
    ]
}

#[cfg(test)]
pub(crate) mod tests {
    use std::f64::consts::PI;

    use super::*;
    use crate::camera::{
        GLIDE_DECAY_S, GLIDE_STOP_DP_PER_S, angles_from_view, rotate_back, view_from_horizontal,
    };
    use crate::pointing::angle_between;

    const FRAME_NS: u64 = 16_700_000;
    const EVENING_UNIX_MS: i64 = 1_796_760_000_000;

    pub(crate) fn wall_at(now_ns: u64) -> i64 {
        let Some(wall_ms) = i64::try_from(now_ns / 1_000_000)
            .ok()
            .and_then(|ms| EVENING_UNIX_MS.checked_add(ms))
        else {
            panic!("{now_ns} ns after the evening is out of range");
        };
        wall_ms
    }

    pub(crate) fn utc(unix_ms: i64) -> astro::Utc {
        let Some(utc) = astro::Utc::from_unix_ms(unix_ms) else {
            panic!("{unix_ms} ms is out of range");
        };
        utc
    }

    pub(crate) fn golden_core() -> Core {
        let pack = include_bytes!("../../skydata/tests/data/golden.syzp");
        let Ok((core, _)) = crate::open_core(crate::tests::mapped(pack), "Etc/UTC") else {
            panic!("the golden pack did not read");
        };
        core
    }

    pub(crate) fn sky(width_px: u32, height_px: u32, pixels_per_dp: f64) -> Sky {
        Sky::new(
            golden_core(),
            width_px,
            height_px,
            pixels_per_dp,
            wall_at(0),
            crate::DEFAULT_OBSERVER,
        )
    }

    fn observer_at(latitude_deg: f64, longitude_east_deg: f64) -> astro::Observer {
        astro::Observer {
            latitude_rad: latitude_deg.to_radians(),
            longitude_east_rad: longitude_east_deg.to_radians(),
        }
    }

    fn draw_at(sky: &mut Sky, now_ns: u64) -> bool {
        sky.frame(now_ns, wall_at(now_ns)).is_some()
    }

    fn deadline_after(sky: &Sky, now_ns: u64) -> f64 {
        let Some(deadline_ns) = sky.next_frame_ns() else {
            panic!("no deadline");
        };
        (deadline_ns - now_ns) as f64 / 1e9
    }

    fn phone() -> Sky {
        let mut sky = sky(1080, 2400, 2.625);
        sky.core.lines.clear();
        sky
    }

    fn assert_near(actual: [f64; 2], expected: [f64; 2], tolerance: f64) {
        assert!(
            (actual[0] - expected[0]).abs() <= tolerance
                && (actual[1] - expected[1]).abs() <= tolerance,
            "{actual:?} is not within {tolerance} of {expected:?}"
        );
    }

    fn drag(sky: &mut Sky, from: [f64; 2], to: [f64; 2]) {
        sky.handle(Command::DragStart {
            x_px: from[0],
            y_px: from[1],
        });
        sky.handle(Command::DragTo {
            x_px: to[0],
            y_px: to[1],
        });
    }

    #[test]
    fn lost_frame_is_redrawn_while_paused() {
        let mut sky = phone();
        sky.handle(Command::SetRate { rate: 0.0 });
        assert!(draw_at(&mut sky, 0));
        assert_eq!(sky.next_frame_ns(), None);
        sky.redraw_at(FRAME_NS);
        assert_eq!(sky.next_frame_ns(), Some(FRAME_NS));
        assert!(!draw_at(&mut sky, FRAME_NS - 1));
        assert!(draw_at(&mut sky, FRAME_NS));
        assert_eq!(sky.next_frame_ns(), None);
    }

    #[test]
    fn frame_places_the_bodies() {
        let mut sky = phone();
        let Some(draw) = sky.frame(0, wall_at(0)) else {
            panic!("the first frame did not draw");
        };
        assert_eq!(draw.bodies.len(), BODY_COUNT - 2);
        let discs = draw.discs.clone();
        let Some(sun_px) = sky
            .camera
            .project(sky.scene.drawn_horizontal([-1.0, 0.0, 0.0]))
        else {
            panic!("the Sun did not project");
        };
        assert_near(discs[0].centre_px.map(f64::from), sun_px, 1.0);
    }

    #[test]
    fn frame_reuses_its_draw_list() {
        let mut sky = phone();
        let Some(draw) = sky.frame(0, wall_at(0)) else {
            panic!("the first frame did not draw");
        };
        let buffers = |draw: &render::DrawList| {
            [
                [draw.bodies.as_ptr() as usize, draw.bodies.capacity()],
                [draw.discs.as_ptr() as usize, draw.discs.capacity()],
                [draw.lenses.as_ptr() as usize, draw.lenses.capacity()],
            ]
        };
        let before = buffers(draw);
        drag(&mut sky, [540.0, 1200.0], [440.0, 1200.0]);
        let Some(draw) = sky.frame(FRAME_NS, wall_at(FRAME_NS)) else {
            panic!("the drag did not draw");
        };
        assert_eq!(buffers(draw), before);
        assert_eq!(draw.bodies.len() + draw.discs.len(), BODY_COUNT);
    }

    #[test]
    fn glass_redraws_only_when_it_changes() {
        let bar = |left_px| render::LensInstance {
            rect_px: [left_px, 40.0, 300.0, 126.0],
            radius_px: 63.0,
            edge_dp: 16.0,
            alpha: 1.0,
            kind: render::LensKind::Bar,
        };
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        sky.set_glass(vec![bar(10.0)], false);
        let drawn = sky.frame(1, wall_at(1)).map(|draw| draw.lenses.clone());
        assert_eq!(drawn, Some(vec![bar(10.0)]));
        sky.set_glass(vec![bar(10.0)], false);
        assert!(!draw_at(&mut sky, 2));
        sky.set_glass(vec![bar(11.0)], false);
        assert!(draw_at(&mut sky, 3));
        sky.set_glass(vec![bar(11.0)], true);
        assert!(draw_at(&mut sky, 4));
        assert!(!draw_at(&mut sky, 5));
    }

    #[test]
    fn idle_sky_draws_only_at_deadlines() {
        let mut sky = phone();
        let mut draws = 0;
        for index in 0..=60_000_000_000 / FRAME_NS {
            if draw_at(&mut sky, index * FRAME_NS) {
                draws += 1;
            }
            assert!(!sky.is_animating());
        }
        assert!((11..=13).contains(&draws), "{draws} draws in 60 s");
    }

    #[test]
    fn a_paused_close_view_stays_idle() {
        let mut sky = phone();
        sky.camera.fov_rad = 0.5_f64.to_radians();
        sky.handle(Command::SetRate { rate: 0.0 });
        assert!(draw_at(&mut sky, 0));
        assert_eq!(sky.next_frame_ns(), None);
        assert!(!draw_at(&mut sky, 60_000_000_000));
    }

    #[test]
    fn tick_interval_matches_hand_values() {
        for (fov_deg, expected_s, within_s) in [
            (180.0_f64, 3.6602, 1e-3),
            (90.0, 5.2104, 1e-3),
            (5.0, 0.110_52, 1e-4),
            (1.0, 0.022_16, 1e-4),
        ] {
            let mut sky = phone();
            sky.camera.fov_rad = fov_deg.to_radians();
            let Some(interval_ns) = sky.tick_interval_ns() else {
                panic!("no interval at {fov_deg}°");
            };
            let interval_s = interval_ns as f64 / 1e9;
            assert!(
                (interval_s - expected_s).abs() <= within_s,
                "{interval_s} s at {fov_deg}°"
            );
        }
        let Some(interval_ns) = sky(64, 64, 1.0).tick_interval_ns() else {
            panic!("no interval on the small surface");
        };
        assert!(
            (interval_ns as f64 / 1e9 - 132.2).abs() <= 0.1,
            "{interval_ns}"
        );
    }

    #[test]
    fn camera_follows_the_clock() {
        let mut sky = phone();
        let Some(first) = sky.frame(0, wall_at(0)).map(|draw| draw.camera) else {
            panic!("the first frame did not draw");
        };
        let Some(tick_ns) = sky.next_frame_ns() else {
            panic!("no deadline");
        };
        let Some(ticked) = sky.frame(tick_ns, wall_at(tick_ns)).map(|draw| draw.camera) else {
            panic!("the tick did not draw");
        };
        let expected = render::Camera {
            view_from_icrs: astro::multiply(
                view_from_horizontal(sky.camera.azimuth_rad, sky.camera.altitude_rad, 0.0),
                astro::horizontal_from_icrs(utc(wall_at(tick_ns)), crate::DEFAULT_OBSERVER),
            )
            .map(|row| row.map(to_f32)),
            fov_rad: to_f32(sky.camera.fov_rad),
            zenith_view: view_from_horizontal(sky.camera.azimuth_rad, sky.camera.altitude_rad, 0.0)
                .map(|row| to_f32(row[2])),
        };
        assert_eq!(ticked, expected);
        let hour_ns = tick_ns + 3_600_000_000_000;
        let Some(later) = sky.frame(hour_ns, wall_at(hour_ns)).map(|draw| draw.camera) else {
            panic!("an hour later did not draw");
        };
        let image_of_x =
            |camera: render::Camera| camera.view_from_icrs.map(|row| f64::from(row[0]));
        let [a, b] = [image_of_x(first), image_of_x(later)];
        let angle_deg = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2])
            .acos()
            .to_degrees();
        assert!((angle_deg - 15.04).abs() <= 0.1, "{angle_deg}°");
    }

    #[test]
    fn ticks_move_no_point_more_than_half_a_pixel() {
        for fov_deg in [90.0_f64, 1.0, 180.0] {
            let mut sky = phone();
            sky.camera.fov_rad = fov_deg.to_radians();
            let Some(interval_ns) = sky.tick_interval_ns() else {
                panic!("no interval at {fov_deg}°");
            };
            let before = astro::horizontal_from_icrs(utc(wall_at(0)), crate::DEFAULT_OBSERVER);
            let after =
                astro::horizontal_from_icrs(utc(wall_at(interval_ns)), crate::DEFAULT_OBSERVER);
            let mut largest_px = 0.0_f64;
            for row in 0..=8 {
                for column in 0..=8 {
                    let pixel = [
                        f64::from(column) * 1080.0 / 8.0,
                        f64::from(row) * 2400.0 / 8.0,
                    ];
                    let Some(horizontal) = sky.camera.unproject(pixel) else {
                        panic!("{pixel:?} did not unproject");
                    };
                    let icrs = rotate_back(&before, horizontal);
                    let moved =
                        after.map(|row| row[0] * icrs[0] + row[1] * icrs[1] + row[2] * icrs[2]);
                    let Some(moved_px) = sky.camera.project(moved) else {
                        panic!("{pixel:?} did not project after the tick at {fov_deg}°");
                    };
                    largest_px =
                        largest_px.max((moved_px[0] - pixel[0]).hypot(moved_px[1] - pixel[1]));
                }
            }
            assert!(
                (0.05..=0.5 + 1e-3).contains(&largest_px),
                "{largest_px} px at {fov_deg}°"
            );
        }
    }

    #[test]
    fn zooming_in_shortens_the_deadline() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        assert!((deadline_after(&sky, 0) - 5.2104).abs() <= 1e-3);
        sky.handle(Command::Zoom { scale: 90.0 });
        assert!(draw_at(&mut sky, FRAME_NS));
        assert!(deadline_after(&sky, FRAME_NS) <= 0.111);
    }

    #[test]
    fn late_frame_draws_once_and_sets_a_fresh_deadline() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        let late_ns = 100_000_000_000;
        assert!(draw_at(&mut sky, late_ns));
        assert!(!draw_at(&mut sky, late_ns + FRAME_NS));
        assert!((deadline_after(&sky, late_ns) - 5.2104).abs() <= 1e-3);
    }

    #[test]
    fn zero_viewport_has_no_deadline() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        sky.handle(Command::Resize {
            width_px: 0,
            height_px: 0,
            pixels_per_dp: 2.625,
        });
        assert!(draw_at(&mut sky, FRAME_NS));
        assert_eq!(sky.next_frame_ns(), None);
        for index in 2..=601 {
            assert!(!draw_at(&mut sky, index * FRAME_NS));
        }
    }

    #[test]
    fn gesture_frame_resets_the_deadline() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        drag(&mut sky, [540.0, 1200.0], [600.0, 1200.0]);
        let drag_ns = 2_000_000_000;
        assert!(draw_at(&mut sky, drag_ns));
        assert!((deadline_after(&sky, drag_ns) - 5.2104).abs() <= 1e-3);
    }

    #[test]
    fn projection_matches_renderer_convention() {
        let mut sky = sky(64, 64, 1.0);
        sky.camera.azimuth_rad = 0.0;
        sky.camera.altitude_rad = 0.0;
        sky.camera.fov_rad = FRAC_PI_2;
        let angle_rad = 20.0_f64.to_radians();
        let cases = [
            ([1.0, 0.0, 0.0], [32.0, 32.0]),
            ([angle_rad.cos(), -angle_rad.sin(), 0.0], [45.622, 32.0]),
            ([angle_rad.cos(), angle_rad.sin(), 0.0], [18.378, 32.0]),
            ([angle_rad.cos(), 0.0, angle_rad.sin()], [32.0, 18.378]),
        ];
        for (horizontal, expected_px) in cases {
            let Some(actual_px) = sky.camera.project(horizontal) else {
                panic!("{horizontal:?} did not project");
            };
            assert_near(actual_px, expected_px, 1e-3);
        }
        let scale = 32.0 / (PI / 8.0).tan();
        let offset_px = (angle_rad / 2.0).tan() * scale;
        let Some(east_px) = sky.camera.project(cases[1].0) else {
            panic!("east did not project");
        };
        assert_near(east_px, [32.0 + offset_px, 32.0], 1e-6);
    }

    #[test]
    fn landscape_projection_uses_the_shorter_side() {
        let mut sky = sky(128, 64, 1.0);
        sky.camera.azimuth_rad = 0.0;
        sky.camera.altitude_rad = 0.0;
        sky.camera.fov_rad = FRAC_PI_2;
        let angle_rad = 20.0_f64.to_radians();
        let east = [angle_rad.cos(), -angle_rad.sin(), 0.0];
        let expected_px = [
            64.0 + 32.0 * (angle_rad / 2.0).tan() / (PI / 8.0).tan(),
            32.0,
        ];
        let Some(actual_px) = sky.camera.project(east) else {
            panic!("east did not project");
        };
        assert_near(actual_px, expected_px, 1e-6);
        let Some(horizontal) = sky.camera.unproject(expected_px) else {
            panic!("east did not unproject");
        };
        for axis in 0..3 {
            assert!(
                (horizontal[axis] - east[axis]).abs() < 1e-9,
                "{horizontal:?}"
            );
        }
    }

    #[test]
    fn drag_end_without_drag_does_not_glide() {
        let mut sky = phone();
        sky.handle(Command::Resize {
            width_px: 0,
            height_px: 0,
            pixels_per_dp: 2.625,
        });
        sky.handle(Command::DragStart {
            x_px: 540.0,
            y_px: 1200.0,
        });
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 3000.0,
            velocity_y_px_per_s: 0.0,
        });
        assert!(!sky.is_animating());
    }

    #[test]
    fn unproject_inverts_project() {
        let sky = phone();
        for row in 0..9 {
            for column in 0..9 {
                let pixel = [
                    (f64::from(column) + 0.5) * 1080.0 / 9.0,
                    (f64::from(row) + 0.5) * 2400.0 / 9.0,
                ];
                let Some(horizontal) = sky.camera.unproject(pixel) else {
                    panic!("{pixel:?} did not unproject");
                };
                let Some(back) = sky.camera.project(horizontal) else {
                    panic!("{pixel:?} did not project back");
                };
                assert_near(back, pixel, 1e-6);
            }
        }
    }

    #[test]
    fn drag_keeps_anchor_under_finger() {
        let start = [540.0, 1200.0];
        for end in [
            [900.0, 1200.0],
            [540.0, 600.0],
            [100.0, 1700.0],
            [1000.0, 300.0],
        ] {
            let mut sky = phone();
            assert!(sky.frame(0, wall_at(0)).is_some());
            let Some(anchor) = sky.camera.unproject(start) else {
                panic!("the start did not unproject");
            };
            drag(&mut sky, start, end);
            let Some(actual) = sky.camera.project(anchor) else {
                panic!("the anchor went behind the camera for {end:?}");
            };
            assert_near(actual, end, 0.01);
            assert!(sky.frame(FRAME_NS, wall_at(FRAME_NS)).is_some());
            assert_eq!(sky.frame(2 * FRAME_NS, wall_at(2 * FRAME_NS)), None);
        }
    }

    #[test]
    fn dragging_past_the_zenith_keeps_altitude_in_range() {
        let mut sky = phone();
        sky.camera.altitude_rad = 80.0_f64.to_radians();
        sky.handle(Command::DragStart {
            x_px: 540.0,
            y_px: 1200.0,
        });
        for step in 1..=50 {
            sky.handle(Command::DragTo {
                x_px: 540.0,
                y_px: 1200.0 + 100.0 * f64::from(step),
            });
            assert!(
                sky.camera.altitude_rad.abs() <= FRAC_PI_2,
                "{}",
                sky.camera.altitude_rad
            );
            let camera = sky.camera.to_render(sky.scene.horizontal_from_icrs);
            assert!(camera.fov_rad.is_finite());
            assert!(
                camera
                    .view_from_icrs
                    .iter()
                    .flatten()
                    .all(|value| value.is_finite())
            );
        }
        assert!(
            (sky.camera.altitude_rad - FRAC_PI_2).abs() < 1e-9,
            "{}",
            sky.camera.altitude_rad
        );
    }

    #[test]
    fn zoom_clamps_field_of_view() {
        let mut sky = phone();
        sky.handle(Command::Zoom { scale: 1e6 });
        assert!((sky.camera.fov_rad - 0.05_f64.to_radians()).abs() < 1e-12);
        sky.handle(Command::Zoom { scale: 1e-6 });
        assert!((sky.camera.fov_rad - PI).abs() < 1e-12);
    }

    #[test]
    fn pinch_keeps_focus_point_fixed() {
        let mut sky = phone();
        let focus = [300.0, 500.0];
        let Some(anchor) = sky.camera.unproject(focus) else {
            panic!("the focus did not unproject");
        };
        sky.handle(Command::DragStart {
            x_px: focus[0],
            y_px: focus[1],
        });
        sky.handle(Command::Zoom { scale: 2.0 });
        sky.handle(Command::DragTo {
            x_px: focus[0],
            y_px: focus[1],
        });
        let Some(actual) = sky.camera.project(anchor) else {
            panic!("the anchor went behind the camera");
        };
        assert_near(actual, focus, 0.01);
        assert!((sky.camera.fov_rad - 45.0_f64.to_radians()).abs() < 1e-12);
    }

    #[test]
    fn fling_glides_then_stops() {
        let mut sky = phone();
        assert!(sky.frame(0, wall_at(0)).is_some());
        drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 3000.0,
            velocity_y_px_per_s: 0.0,
        });
        let Some(horizontal) = sky.camera.unproject([740.0, 1200.0]) else {
            panic!("the probe did not unproject");
        };
        for index in 1..=3 {
            assert!(
                sky.frame(index * FRAME_NS, wall_at(index * FRAME_NS))
                    .is_some()
            );
        }
        let Some(moved) = sky.camera.project(horizontal) else {
            panic!("the probe went behind the camera");
        };
        assert!(moved[0] > 740.0 + 1.0, "{moved:?}");
        let mut stopped_at = None;
        for index in 4..=360 {
            let drew = sky
                .frame(index * FRAME_NS, wall_at(index * FRAME_NS))
                .is_some();
            match stopped_at {
                None if !sky.is_animating() => {
                    assert!(drew);
                    stopped_at = Some(index);
                }
                None => assert!(drew),
                Some(_) => assert!(!drew),
            }
        }
        let Some(stopped_at) = stopped_at else {
            panic!("the glide never stopped");
        };
        assert!(stopped_at * FRAME_NS <= 3_000_000_000);
    }

    #[test]
    fn glide_stops_on_time_at_any_frame_rate() {
        let stop_s = GLIDE_DECAY_S * (3000.0 / (GLIDE_STOP_DP_PER_S * 2.625)).ln();
        for frame_ns in [16_700_000, 300_000_000] {
            let mut sky = phone();
            assert!(sky.frame(0, wall_at(0)).is_some());
            drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
            sky.handle(Command::DragEnd {
                velocity_x_px_per_s: 3000.0,
                velocity_y_px_per_s: 0.0,
            });
            let mut now_ns = 0;
            while sky.is_animating() {
                now_ns += frame_ns;
                assert!(sky.frame(now_ns, wall_at(now_ns)).is_some());
                assert!(now_ns < 10_000_000_000, "the glide never stopped");
            }
            let stopped_s = now_ns as f64 / 1e9;
            let frame_s = frame_ns as f64 / 1e9;
            assert!(
                stopped_s >= stop_s && stopped_s <= stop_s + 2.0 * frame_s,
                "stopped at {stopped_s} s with {frame_s} s frames, expected {stop_s} s"
            );
        }
    }

    fn azimuth_turn_rad(from_rad: f64, to_rad: f64) -> f64 {
        (to_rad - from_rad + PI).rem_euclid(TAU) - PI
    }

    fn view_rad(sky: &Sky) -> [f64; 2] {
        [sky.camera.azimuth_rad, sky.camera.altitude_rad]
    }

    fn view_turn_rad(from_rad: [f64; 2], to_rad: [f64; 2]) -> [f64; 2] {
        [
            azimuth_turn_rad(from_rad[0], to_rad[0]),
            to_rad[1] - from_rad[1],
        ]
    }

    fn assert_fades(before_rad: [f64; 2], after_rad: [f64; 2]) {
        for (before, after) in before_rad.into_iter().zip(after_rad) {
            assert!(
                (0.9 * before - 1e-9..=before + 1e-9).contains(&after),
                "{after} after {before}"
            );
        }
    }

    #[test]
    fn the_sky_keeps_its_speed_when_the_finger_lifts() {
        for (fov_deg, altitude_deg, finger_y_px, velocity) in [
            (180.0_f64, 18.0_f64, 1900.0, [0.0, 1000.0]),
            (90.0, 69.0, 1800.0, [1000.0, 0.0]),
            (90.0, 80.0, 1800.0, [600.0, 0.0]),
        ] {
            let mut sky = phone();
            sky.camera.fov_rad = fov_deg.to_radians();
            sky.camera.altitude_rad = altitude_deg.to_radians();
            let finger_px = [540.0, finger_y_px];
            let frame_s = FRAME_NS as f64 / 1e9;
            let before_px = [0, 1].map(|axis| finger_px[axis] - velocity[axis] * frame_s);
            drag(&mut sky, before_px, before_px);
            let from_rad = view_rad(&sky);
            sky.handle(Command::DragTo {
                x_px: finger_px[0],
                y_px: finger_px[1],
            });
            let dragged_rad = view_turn_rad(from_rad, view_rad(&sky)).map(f64::abs);
            sky.handle(Command::DragEnd {
                velocity_x_px_per_s: velocity[0],
                velocity_y_px_per_s: velocity[1],
            });
            assert!(draw_at(&mut sky, 0));
            let from_rad = view_rad(&sky);
            assert!(draw_at(&mut sky, FRAME_NS));
            let glided_rad = view_turn_rad(from_rad, view_rad(&sky)).map(f64::abs);
            for (dragged, glided) in dragged_rad.into_iter().zip(glided_rad) {
                assert!(
                    (dragged - glided).abs() <= 0.1 * dragged + 1e-3,
                    "{fov_deg} {altitude_deg}: {dragged} then {glided}"
                );
            }
        }
    }

    #[test]
    fn a_glide_never_turns_more_than_a_quarter() {
        for fov_deg in [30.0_f64, 90.0, 180.0] {
            for altitude_deg in [30.0_f64, 85.0] {
                for [x, y] in [
                    [1000.0, 1000.0],
                    [3000.0, 0.0],
                    [3000.0, 3000.0],
                    [0.0, 3000.0],
                ] {
                    let mut sky = phone();
                    sky.camera.fov_rad = fov_deg.to_radians();
                    sky.camera.altitude_rad = altitude_deg.to_radians();
                    assert!(draw_at(&mut sky, 0));
                    drag(&mut sky, MIDDLE_PX, MIDDLE_PX);
                    sky.handle(Command::DragEnd {
                        velocity_x_px_per_s: x,
                        velocity_y_px_per_s: y,
                    });
                    assert!(draw_at(&mut sky, FRAME_NS));
                    let (mut turned_rad, mut last_rad) = ([0.0; 2], None);
                    let mut now_ns = FRAME_NS;
                    while sky.is_animating() {
                        now_ns += FRAME_NS;
                        let from_rad = view_rad(&sky);
                        assert!(draw_at(&mut sky, now_ns));
                        let turn_rad = view_turn_rad(from_rad, view_rad(&sky)).map(f64::abs);
                        for axis in 0..2 {
                            turned_rad[axis] += turn_rad[axis];
                        }
                        if let Some(last_rad) = last_rad {
                            assert_fades(last_rad, turn_rad);
                        }
                        last_rad = Some(turn_rad);
                    }
                    assert!(
                        turned_rad.iter().all(|turn| *turn <= 90.1_f64.to_radians()),
                        "{fov_deg} {altitude_deg} {x} {y}: {turned_rad:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_drag_past_the_zenith_turns_gently() {
        for (fov_deg, altitude_deg, from, to, most_deg) in [
            (
                180.0_f64,
                30.0_f64,
                [540.0, 800.0],
                [640.0, 1700.0],
                5.0_f64,
            ),
            (180.0, 30.0, [300.0, 700.0], [800.0, 1900.0], 5.0),
            (90.0, 60.0, [500.0, 400.0], [580.0, 2200.0], 20.0),
        ] {
            let mut sky = phone();
            sky.camera.fov_rad = fov_deg.to_radians();
            sky.camera.altitude_rad = altitude_deg.to_radians();
            drag(&mut sky, from, from);
            let moves = ((to[0] - from[0]).hypot(to[1] - from[1]) / 4.0_f64).ceil();
            let mut share = 0.0;
            while share < 1.0 {
                share += 1.0 / moves;
                let before_rad = sky.camera.azimuth_rad;
                sky.handle(Command::DragTo {
                    x_px: from[0] + share * (to[0] - from[0]),
                    y_px: from[1] + share * (to[1] - from[1]),
                });
                let turn_rad = azimuth_turn_rad(before_rad, sky.camera.azimuth_rad);
                assert!(
                    turn_rad.abs() <= most_deg.to_radians(),
                    "{from:?} at {share}: {}",
                    turn_rad.to_degrees()
                );
            }
        }
    }

    #[test]
    fn stall_finishes_the_glide_in_one_step() {
        let mut sky = phone();
        drag(&mut sky, MIDDLE_PX, MIDDLE_PX);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 2000.0,
            velocity_y_px_per_s: 0.0,
        });
        let before_rad = [sky.camera.azimuth_rad, sky.camera.altitude_rad];
        let start_ns = 1_000_000_000;
        assert!(sky.frame(start_ns, wall_at(start_ns)).is_some());
        assert!(
            sky.frame(start_ns + FRAME_NS, wall_at(start_ns + FRAME_NS))
                .is_some()
        );
        assert!(sky.is_animating());
        let Some(camera) = sky
            .frame(
                start_ns + FRAME_NS + 10_000_000_000,
                wall_at(start_ns + FRAME_NS + 10_000_000_000),
            )
            .map(|draw| draw.camera)
        else {
            panic!("the glide did not draw");
        };
        assert!(
            camera
                .view_from_icrs
                .iter()
                .flatten()
                .all(|value| value.is_finite())
        );
        assert_near(
            [sky.camera.azimuth_rad, sky.camera.altitude_rad],
            [
                before_rad[0] - sideways_glide_rad(10.0 + FRAME_NS as f64 / 1e9),
                before_rad[1],
            ],
            1e-4,
        );
        assert!(!sky.is_animating());
    }

    const TURN_STEP_NS: u64 = 16_000_000;

    fn sirius_px(sky: &Sky) -> [f64; 2] {
        let Some(px) = sky.scene.screen_px(&sky.camera, sirius(sky)) else {
            panic!("Sirius is not on the screen plane");
        };
        px
    }

    fn sky_with_sirius_selected() -> Sky {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        assert!(draw_at(&mut sky, TAP_NS + 1));
        sky
    }

    fn turn_until_settled(sky: &mut Sky, animated: bool) -> u64 {
        sky.handle(Command::Centre { animated });
        for step in 1..=200 {
            let now_ns = TAP_NS + step * TURN_STEP_NS;
            assert!(draw_at(sky, now_ns), "step {step} did not draw");
            if !sky.is_animating() {
                return now_ns;
            }
        }
        panic!("the turn never ended");
    }

    fn sideways_glide_rad(after_s: f64) -> f64 {
        let px_per_rad = 540.0 / 22.5_f64.to_radians().tan() / 2.0;
        let rate_rad_per_s = 2000.0 / px_per_rad / 30.0_f64.to_radians().cos();
        rate_rad_per_s * GLIDE_DECAY_S * (1.0 - (-after_s / GLIDE_DECAY_S).exp())
    }

    #[test]
    fn centre_turns_the_view_to_the_selection() {
        let mut sky = sky_with_sirius_selected();
        let fov_rad = sky.camera.fov_rad;
        let before = sirius_px(&sky);
        assert!((before[0] - 540.0).hypot(before[1] - 1200.0) > 50.0);
        let ended_ns = turn_until_settled(&mut sky, true);
        assert_eq!(ended_ns - TAP_NS, 51 * TURN_STEP_NS);
        assert_near(sirius_px(&sky), [540.0, 1200.0], 1.0);
        assert!((sky.camera.fov_rad - fov_rad).abs() <= f64::EPSILON);
    }

    #[test]
    fn centre_follows_the_true_place_without_an_atmosphere() {
        let mut sky = sky_with_sirius_selected();
        sky.handle(Command::SetLayer {
            layer: Layer::Atmosphere,
            on: false,
            animated: false,
        });
        turn_until_settled(&mut sky, true);
        assert_near(sirius_px(&sky), [540.0, 1200.0], 1e-3);
    }

    #[test]
    fn turn_lands_on_a_moving_object() {
        let mut sky = sky_with_sirius_selected();
        sky.handle(Command::SetRate { rate: 3600.0 });
        turn_until_settled(&mut sky, true);
        assert_near(sirius_px(&sky), [540.0, 1200.0], 1.0);
    }

    #[test]
    fn a_turn_lands_after_a_long_time_jump() {
        let mut sky = sky_with_sirius_selected();
        sky.handle(Command::SetTime {
            unix_ms: wall_at(TAP_NS) + 7_200_000,
            animated: true,
        });
        turn_until_settled(&mut sky, true);
        assert_eq!(sky.clock.heading_ms(), sky.time().unix_ms);
        assert_near(sirius_px(&sky), [540.0, 1200.0], 1.0);
    }

    #[test]
    fn an_animated_jump_draws_every_frame_until_it_lands() {
        let mut sky = phone();
        sky.handle(Command::SetRate { rate: 0.0 });
        assert!(draw_at(&mut sky, 0));
        let to_ms = EVENING_UNIX_MS + 36_000_000;
        sky.handle(Command::SetTime {
            unix_ms: to_ms,
            animated: true,
        });
        let mut last_ms = EVENING_UNIX_MS;
        let mut frames = 1;
        assert!(draw_at(&mut sky, FRAME_NS));
        while sky.is_animating() {
            frames += 1;
            assert!(frames < 200 && draw_at(&mut sky, frames * FRAME_NS));
            let shown_ms = sky.time().unix_ms;
            assert!(shown_ms >= last_ms && shown_ms - last_ms < 1_500_000);
            last_ms = shown_ms;
        }
        assert_eq!(last_ms, to_ms);
        assert!(frames > 50, "{frames}");
        assert!(!draw_at(&mut sky, (frames + 1) * FRAME_NS));
    }

    #[test]
    fn rise_and_set_wait_until_an_animated_jump_lands() {
        for by_ms in [-36_000_000, 172_800_000] {
            let mut sky = sky_with_sirius_selected();
            let before = sky.events_from_ms();
            assert!(before.is_some() && sky.details().is_some());
            let curve_from_ms = |sky: &mut Sky| {
                let curve = sky.details().and_then(|details| details.curve);
                curve.map(|curve| curve.fits.from_ms)
            };
            let curve_before = curve_from_ms(&mut sky);
            sky.handle(Command::SetTime {
                unix_ms: wall_at(TAP_NS) + by_ms,
                animated: true,
            });
            let mut step = 1;
            assert!(draw_at(&mut sky, TAP_NS + step * FRAME_NS));
            while sky.is_animating() {
                assert_eq!(sky.events_from_ms(), before);
                assert_eq!(curve_from_ms(&mut sky), curve_before);
                step += 1;
                assert!(draw_at(&mut sky, TAP_NS + step * FRAME_NS));
            }
            assert_eq!(sky.events_from_ms(), Some(sky.time().unix_ms));
            assert_ne!(curve_from_ms(&mut sky), curve_before);
        }
    }

    #[test]
    fn the_next_jump_starts_from_where_the_last_one_is_going() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        let unix_ms = found(&sky, TimeJump::Sunset);
        sky.handle(Command::SetTime {
            unix_ms,
            animated: true,
        });
        assert!(draw_at(&mut sky, FRAME_NS));
        assert!(sky.is_time_gliding());
        assert_eq!(sky.heading_unix_ms(), unix_ms);
    }

    #[test]
    fn centre_without_animation_jumps() {
        let mut sky = sky_with_sirius_selected();
        assert_eq!(turn_until_settled(&mut sky, false), TAP_NS + TURN_STEP_NS);
        assert_near(sirius_px(&sky), [540.0, 1200.0], 1.0);
    }

    #[test]
    fn centre_without_a_selection_does_nothing() {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::Centre { animated: true });
        assert!(!sky.is_animating());
        assert!(!draw_at(&mut sky, TAP_NS + TURN_STEP_NS));
    }

    #[test]
    fn stall_finishes_the_turn_in_one_step() {
        let mut sky = sky_with_sirius_selected();
        sky.handle(Command::Centre { animated: true });
        assert!(draw_at(&mut sky, TAP_NS + TURN_STEP_NS));
        assert!(sky.is_animating());
        assert!(draw_at(&mut sky, TAP_NS + 5_000_000_000));
        assert!(!sky.is_animating());
        assert_near(sirius_px(&sky), [540.0, 1200.0], 1.0);
    }

    #[test]
    fn touch_cancels_a_turn() {
        let mut sky = sky_with_sirius_selected();
        sky.handle(Command::Centre { animated: true });
        for step in 1..=25 {
            assert!(draw_at(&mut sky, TAP_NS + step * TURN_STEP_NS));
        }
        assert!(sky.is_animating());
        let Some(held) = sky.camera.unproject([300.0, 900.0]) else {
            panic!("the finger did not unproject");
        };
        drag(&mut sky, [300.0, 900.0], [420.0, 1000.0]);
        assert!(!sky.is_animating());
        assert!(draw_at(&mut sky, TAP_NS + 26 * TURN_STEP_NS));
        let Some(px) = sky.camera.project(held) else {
            panic!("the held point did not project");
        };
        assert_near(px, [420.0, 1000.0], 1e-6);
    }

    #[test]
    fn losing_the_selection_ends_a_turn_where_it_is() {
        let mut sky = sky_with_sirius_selected();
        sky.handle(Command::Centre { animated: true });
        for step in 1..=25 {
            assert!(draw_at(&mut sky, TAP_NS + step * TURN_STEP_NS));
        }
        let at = [sky.camera.azimuth_rad, sky.camera.altitude_rad];
        sky.selection = None;
        assert!(draw_at(&mut sky, TAP_NS + 26 * TURN_STEP_NS));
        assert!(!sky.is_animating());
        assert_near([sky.camera.azimuth_rad, sky.camera.altitude_rad], at, 0.0);
    }

    const JUPITER: u32 = 4;
    const MOON: u32 = 8;
    const MIDDLE_PX: [f64; 2] = [540.0, 1200.0];

    fn sky_with(id: u32, fov_deg: f64) -> (Sky, u64) {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::SelectObject { id });
        let now_ns = turn_until_settled(&mut sky, false);
        sky.camera.fov_rad = fov_deg.to_radians();
        sky.dirty = true;
        assert!(draw_at(&mut sky, now_ns));
        (sky, now_ns)
    }

    fn selected_px(sky: &Sky) -> [f64; 2] {
        let Some((icrs, _)) = sky.selection.and_then(|target| sky.place(target)) else {
            panic!("nothing is selected");
        };
        let Some(px) = sky.camera.project(sky.scene.drawn_horizontal(icrs)) else {
            panic!("the selection is behind the viewer");
        };
        px
    }

    fn run(sky: &mut Sky, from_ns: u64, for_ns: u64, mut check: impl FnMut(&Sky)) -> usize {
        let mut frames = 0;
        while let Some(next_ns) = sky.next_frame_ns().filter(|&next| next < from_ns + for_ns) {
            let next_ns = next_ns.max(from_ns);
            assert!(draw_at(sky, next_ns));
            check(sky);
            frames += 1;
        }
        frames
    }

    #[test]
    fn a_map_is_asked_for_once_per_surface() {
        let (mut sky, now_ns) = sky_with(JUPITER, 0.05);
        assert_eq!(sky.map_requests(), [4]);
        sky.dirty = true;
        assert!(draw_at(&mut sky, now_ns + 1));
        assert_eq!(sky.map_requests(), [4]);
        assert_eq!(sky.map_image(4), Some(b"Jupiter".as_slice()));
        assert_eq!(sky.map_image(3), None);
        assert_eq!(sky.map_image(u32::MAX), None);
        sky.dirty = true;
        assert!(draw_at(&mut sky, now_ns + 2));
        assert!(sky.map_requests().is_empty());

        sky.map_loaded(4);
        assert!(draw_at(&mut sky, now_ns + 3), "an arriving map redraws");
        assert!(sky.draw.discs.iter().any(|disc| disc.map == Some(4)));

        sky.clear_maps();
        assert!(draw_at(&mut sky, now_ns + 4));
        assert_eq!(sky.map_requests(), [4]);
        assert!(sky.draw.discs.iter().all(|disc| disc.map.is_none()));
    }

    #[test]
    fn night_switches_on_and_off() {
        let mut sky = phone();
        for on in [true, false] {
            sky.handle(Command::SetLayer {
                layer: Layer::Night,
                on,
                animated: false,
            });
            assert!(draw_at(&mut sky, 0));
            assert_eq!(sky.draw.night > 0.0, on);
        }
    }

    fn carry_a_milky_way(sky: &mut Sky) {
        sky.maps = Maps::new(|id| id == render::MILKY_WAY_MAP || sky.core.map_image(id).is_some());
    }

    #[test]
    fn the_milky_way_shows_on_a_dark_night_until_switched_off() {
        let (mut sky, _) = sky_when(|sun_z, _| sun_z < -0.35);
        carry_a_milky_way(&mut sky);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Atmosphere,
                on: false,
                animated: false,
            },
        );
        assert_eq!(sky.map_requests(), [10]);
        assert!((sky.draw.milky_way_alpha - 0.16).abs() <= 1e-6);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::MilkyWay,
                on: false,
                animated: false,
            },
        );
        assert!(sky.map_requests().is_empty() && sky.draw.milky_way_alpha <= 0.0);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::MilkyWay,
                on: true,
                animated: false,
            },
        );
        assert_eq!(sky.map_requests(), [10]);
        sky.map_loaded(10);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Ground,
                on: false,
                animated: false,
            },
        );
        assert!(sky.map_requests().is_empty() && sky.draw.milky_way_alpha > 0.0);
    }

    #[test]
    fn daylight_asks_for_no_milky_way() {
        let mut sky = noon();
        carry_a_milky_way(&mut sky);
        sky.dirty = true;
        let now_ns = sky.deadline_ns.unwrap_or_default();
        assert!(sky.frame(now_ns, sky.clock.state().unix_ms).is_some());
        assert!(sky.map_requests().is_empty() && sky.draw.milky_way_alpha <= 0.0);
    }

    fn dark_deep_sky() -> Sky {
        let (mut sky, _) = sky_when(|sun_z, _| sun_z < -0.35);
        add_deep_sky(&mut sky);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Atmosphere,
                on: false,
                animated: false,
            },
        );
        sky
    }

    fn add_deep_sky(sky: &mut Sky) {
        sky.camera.fov_rad = FRAC_PI_2;
        let pack = crate::tests::GOLDEN_DEEP_SKY;
        assert_eq!(sky.core.add_deep_sky(crate::tests::mapped(pack)), Ok(()));
        sky.labels.forget_held();
    }

    fn move_sirius(sky: &mut Sky, [x, y, z]: [f64; 3], v_mag: f64) {
        let star = skydata::Star {
            ra_rad: y.atan2(x),
            dec_rad: z.atan2(x.hypot(y)),
            pm_ra_cosdec_mas_per_yr: 0.0,
            pm_dec_mas_per_yr: 0.0,
            v_mag,
            b_v_mag: None,
        };
        sky.core.edited_stars.insert(0, star);
        sky.core.named_stars[0] = crate::named_star(0, &star);
    }

    #[test]
    fn zooming_in_draws_more_deep_sky() {
        let mut sky = dark_deep_sky();
        assert_eq!(sky.with_geometry(|geometry| geometry.deep_sky.len()), 5);
        assert_eq!(sky.draw.deep_sky_count, 3);
        assert!((sky.draw.deep_sky_limit_mag - 6.0).abs() <= 1e-6);
        switch(&mut sky, Command::Zoom { scale: 45.0 });
        assert_eq!(sky.draw.deep_sky_count, 5);
    }

    #[test]
    fn deep_sky_switches_off_and_on() {
        let mut sky = dark_deep_sky();
        for (on, alpha, count) in [(false, 0.0, 0), (true, 1.0, 3)] {
            switch(
                &mut sky,
                Command::SetLayer {
                    layer: Layer::DeepSky,
                    on,
                    animated: false,
                },
            );
            assert!((sky.draw.deep_sky_alpha - alpha).abs() <= 1e-6);
            assert_eq!(sky.draw.deep_sky_count, count);
        }
    }

    #[test]
    fn daylight_draws_no_deep_sky() {
        let mut sky = noon();
        add_deep_sky(&mut sky);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Ground,
                on: true,
                animated: false,
            },
        );
        assert_eq!(sky.draw.deep_sky_count, 0);
        assert!(sky.draw.deep_sky_alpha <= 0.0);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Atmosphere,
                on: false,
                animated: false,
            },
        );
        assert_eq!(sky.draw.deep_sky_count, 3);
        assert!((sky.draw.deep_sky_alpha - 1.0).abs() <= 1e-6);
    }

    const CLUSTER: u32 = 15;
    const GALAXY: u32 = 16;
    const GLOBULAR: u32 = 17;
    const DARKNESS: u32 = 18;
    const FAINT_GALAXY: u32 = 19;

    fn facing(id: u32, fov_deg: f64) -> Sky {
        let mut sky = dark_deep_sky();
        sky.handle(Command::SetLayer {
            layer: Layer::Ground,
            on: false,
            animated: false,
        });
        sky.handle(Command::SelectObject { id });
        switch(&mut sky, Command::Centre { animated: false });
        sky.camera.fov_rad = fov_deg.to_radians();
        sky.selection = None;
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Ground,
                on: false,
                animated: false,
            },
        );
        sky
    }

    fn tap_middle(sky: &mut Sky) -> Option<u32> {
        let [x_px, y_px] = MIDDLE_PX;
        sky.handle(Command::Select { x_px, y_px });
        sky.selection.and_then(|target| sky.object_id(target))
    }

    #[test]
    fn ids_round_trip() {
        let sky = dark_deep_sky();
        for id in 0..20 {
            let target = sky.core.target(id);
            assert!(target.is_some(), "{id}");
            assert_eq!(target.and_then(|target| sky.object_id(target)), Some(id));
        }
        assert_eq!(sky.core.target(GALAXY), Some(Target::DeepSky(1)));
        assert_eq!(sky.core.target(20), None);
        assert_eq!(sky.label_text(GALAXY), Some(LabelText::Name("Test Galaxy")));
        assert_eq!(sky.label_text(GLOBULAR), Some(LabelText::Name("NGC 9003")));
    }

    #[test]
    fn tapping_a_glow_selects_it() {
        for id in [CLUSTER, GALAXY, GLOBULAR] {
            assert_eq!(tap_middle(&mut facing(id, 90.0)), Some(id));
        }
        for id in [DARKNESS, FAINT_GALAXY] {
            assert_eq!(tap_middle(&mut facing(id, 2.0)), Some(id));
        }
    }

    #[test]
    fn a_star_at_the_edge_of_the_screen_may_be_on_it() {
        let mut sky = sky(1080, 2400, 3.0);
        draw_at(&mut sky, 0);
        let [mut on_screen, mut left_out] = [0, 0];
        for years in [-116.0, 0.0, 85.0] {
            sky.scene.epoch.years = years;
            sky.scene.epoch.earth_beta = [1.01e-4, 0.0, 0.0];
            for step in 0..9_000_u32 {
                let shares = [0.618_034, 0.754_878, 0.569_84].map(|by| f64::from(step) * by % 1.0);
                let around_edge = f64::from(step / 2 % 2) + 0.04 * (shares[1] - 0.5);
                let mut place = [shares[0], around_edge];
                place.rotate_left(step as usize % 2);
                sky.camera.fov_rad = [0.01, 0.3, 1.5, 3.0][step as usize / 4 % 4];
                sky.camera.altitude_rad = f64::from(step % 90).to_radians();
                let at_px = [1080.0 * place[0], 2400.0 * place[1]];
                let position = icrs_at(&sky, at_px);
                let (sin, cos) = (TAU * shares[2]).sin_cos();
                let east = astro::cross(position, [0.0, 0.0, 1.0]);
                let north = astro::cross(position, east);
                let length = astro::dot(east, east).sqrt();
                let star = astro::StarVectors {
                    position,
                    motion_rad_per_year: [0, 1, 2]
                        .map(|axis| (east[axis] * sin + north[axis] * cos) / length * 5.05e-5),
                };
                let shown = sky.scene.screen_px(&sky.camera, sky.scene.moved(&star));
                let is_shown = shown.is_some_and(|[x_px, y_px]| {
                    (0.0..=1080.0).contains(&x_px) && (0.0..=2400.0).contains(&y_px)
                });
                let may = sky.scene.may_be_on_screen(&sky.camera).unwrap()(position);
                assert!(may || !is_shown, "{years} {step} {shown:?}");
                on_screen += u32::from(is_shown);
                left_out += u32::from(!may);
            }
        }
        assert!(
            on_screen > 5_000 && left_out > 1_000,
            "{on_screen} {left_out}"
        );
    }

    #[test]
    fn a_tap_reaches_every_star_in_its_circle() {
        let radius_px = SELECT_RADIUS_DP * 3.0;
        let mut seen = 0;
        let mut sky = sky(1080, 2400, 3.0);
        draw_at(&mut sky, 0);
        for years in [-116.0, 0.0, 85.0] {
            sky.scene.epoch.years = years;
            sky.scene.epoch.earth_beta = [1.01e-4, 0.0, 0.0];
            for step in 0..5_000_u32 {
                let shares = [0.618_034, 0.754_878, 0.569_84].map(|by| f64::from(step) * by % 1.0);
                let at_px = [1080.0 * shares[0], 2400.0 * shares[1]];
                let (sin, cos) = (TAU * shares[2]).sin_cos();
                sky.camera.fov_rad = [0.01, 0.3, 1.5][step as usize % 3];
                sky.camera.altitude_rad = f64::from(step % 90).to_radians();
                let shown = sky.camera.unproject(at_px).unwrap();
                let position = rotate_back(&sky.scene.horizontal_from_icrs, shown);
                let east = astro::cross(position, [0.0, 0.0, 1.0]);
                let north = astro::cross(position, east);
                let length = astro::dot(east, east).sqrt();
                let motion =
                    |axis: usize| (east[axis] * sin + north[axis] * cos) / length * 5.05e-5;
                let star = astro::StarVectors {
                    position,
                    motion_rad_per_year: [motion(0), motion(1), motion(2)],
                };
                let icrs = sky.scene.moved(&star);
                let Some(px) = sky.scene.screen_px(&sky.camera, icrs) else {
                    continue;
                };
                for turn in 0..8_u32 {
                    let (sin, cos) = (f64::from(turn) * TAU / 8.0).sin_cos();
                    let tap_px = [px[0] + radius_px * cos, px[1] + radius_px * sin];
                    let near = sky.scene.near(&sky.camera, tap_px, radius_px);
                    assert!(near(position), "{years} {step} {turn}");
                    seen += 1;
                }
            }
        }
        assert!(seen > 50_000, "{seen}");
    }

    #[test]
    fn the_brightest_wins() {
        for (star_mag, expected) in [(1.0, 9), (3.0, CLUSTER)] {
            let mut sky = facing(CLUSTER, 90.0);
            let Some(cluster) = sky.core.deep_sky.vectors(0) else {
                panic!("no cluster");
            };
            move_sirius(&mut sky, cluster.position, star_mag);
            assert_eq!(tap_middle(&mut sky), Some(expected), "{star_mag}");
        }
    }

    #[test]
    fn what_is_not_drawn_is_not_tapped() {
        assert_eq!(tap_middle(&mut facing(FAINT_GALAXY, 90.0)), None);
        let mut off = facing(CLUSTER, 90.0);
        switch(
            &mut off,
            Command::SetLayer {
                layer: Layer::DeepSky,
                on: false,
                animated: false,
            },
        );
        assert_eq!(tap_middle(&mut off), None);
        let mut day = noon();
        add_deep_sky(&mut day);
        day.handle(Command::SetLayer {
            layer: Layer::Ground,
            on: false,
            animated: false,
        });
        day.handle(Command::SelectObject { id: CLUSTER });
        switch(&mut day, Command::Centre { animated: false });
        assert!(day.draw.deep_sky_alpha <= 0.0);
        assert_eq!(tap_middle(&mut day), None);
    }

    #[test]
    fn a_hidden_object_can_be_selected() {
        let mut sky = noon();
        add_deep_sky(&mut sky);
        switch(&mut sky, Command::SelectObject { id: CLUSTER });
        let Some(selected) = sky.selected() else {
            panic!("nothing is selected");
        };
        assert_eq!(selected.target, Target::DeepSky(0));
        assert_eq!(selected.v_mag, Some(2.0));
        assert!(selected.constellation.is_some());
        assert!(selected.events.rise_ms.is_some() && selected.events.set_ms.is_some());
        assert!(ring(&sky).is_some());
    }

    #[test]
    fn blue_magnitudes_are_not_visual() {
        let mut sky = dark_deep_sky();
        for (id, v_mag) in [(GALAXY, Some(3.5)), (DARKNESS, None), (FAINT_GALAXY, None)] {
            sky.handle(Command::SelectObject { id });
            assert_eq!(sky.selected().and_then(|selected| selected.v_mag), v_mag);
        }
    }

    #[test]
    fn labels_need_more_light_than_glows() {
        for (fov_deg, labelled) in [(90.0, false), (40.0, true)] {
            let sky = facing(GLOBULAR, fov_deg);
            assert_eq!(sky.draw.deep_sky_count, 3);
            assert_eq!(sky.label_requests().contains(&GLOBULAR), labelled);
        }
    }

    #[test]
    fn a_crowd_of_labels_settles() {
        let mut sky = facing(CLUSTER, 90.0);
        let deep_sky = &mut sky.core.deep_sky;
        let Some(cluster) = deep_sky.object(0) else {
            panic!("no cluster");
        };
        let crowd = 120;
        deep_sky.directions = vec![deep_sky.directions[0]; crowd];
        deep_sky.edited = vec![(cluster, "Crowd"); crowd];
        for _ in 0..40 {
            switch(
                &mut sky,
                Command::SetLayer {
                    layer: Layer::DeepSky,
                    on: true,
                    animated: false,
                },
            );
            let requests = sky.label_requests().to_vec();
            if requests.is_empty() {
                return;
            }
            for id in requests {
                assert!(sky.add_label(id, 440, 130).is_some());
            }
        }
        panic!("still asking for {:?}", sky.label_requests());
    }

    #[test]
    fn the_brightest_keeps_its_label() {
        for (star_mag, width_px) in [(1.0, 60.0), (3.0, 90.0)] {
            let mut sky = facing(CLUSTER, 40.0);
            let Some(cluster) = sky.core.deep_sky.vectors(0) else {
                panic!("no cluster");
            };
            move_sirius(&mut sky, cluster.position, star_mag);
            assert!(sky.add_label(9, 60, 20).is_some());
            assert!(sky.add_label(CLUSTER, 90, 20).is_some());
            switch(
                &mut sky,
                Command::SetLayer {
                    layer: Layer::DeepSky,
                    on: true,
                    animated: false,
                },
            );
            let mut labels = sky.draw.labels.iter();
            let right = labels.find(|label| label.offset_px[0] > 0.0);
            assert_eq!(right.map(|label| label.size_px[0]), Some(width_px));
        }
    }

    #[test]
    fn haze_hides_low_objects() {
        for (altitude_deg, seen) in [(1.0_f64, false), (30.0, true)] {
            let (mut sky, _) = sky_when(|sun_z, _| sun_z < -0.35);
            add_deep_sky(&mut sky);
            let (sin, cos) = altitude_deg.to_radians().sin_cos();
            let icrs = rotate_back(&sky.scene.horizontal_from_icrs, [cos, 0.0, sin]);
            sky.core.deep_sky.directions[0] = icrs.map(to_f32);
            sky.labels.forget_held();
            sky.handle(Command::SelectObject { id: CLUSTER });
            switch(&mut sky, Command::Centre { animated: false });
            assert_eq!(sky.label_requests().contains(&CLUSTER), seen);
            assert_eq!(
                tap_middle(&mut sky) == Some(CLUSTER),
                seen,
                "{altitude_deg}"
            );
        }
    }

    #[test]
    fn labels_leave_with_the_layer() {
        let mut sky = facing(GALAXY, 90.0);
        assert!(sky.add_label(GALAXY, 60, 20).is_some());
        for (on, labels) in [(true, 1), (false, 0)] {
            switch(
                &mut sky,
                Command::SetLayer {
                    layer: Layer::DeepSky,
                    on,
                    animated: false,
                },
            );
            let direction = sky.core.deep_sky.directions[1];
            let near = |label: &&render::LabelInstance| {
                (0..3).all(|axis| (label.direction[axis] - direction[axis]).abs() <= 1e-3)
            };
            assert_eq!(sky.draw.labels.iter().filter(near).count(), labels);
        }
    }

    #[test]
    fn looking_closer_frames_the_object() {
        for (id, expected_deg) in [(GALAXY, 7.5), (FAINT_GALAXY, 1.0), (DARKNESS, 1.0)] {
            let mut sky = facing(id, 90.0);
            sky.handle(Command::SelectObject { id });
            switch(&mut sky, Command::LookCloser { animated: false });
            let fov_deg = sky.camera.fov_rad.to_degrees();
            assert!((fov_deg - expected_deg).abs() <= 0.01, "{id}: {fov_deg}");
        }
    }

    #[test]
    fn a_framed_giant_counts_as_close() {
        let mut sky = facing(GALAXY, 90.0);
        let deep_sky = &mut sky.core.deep_sky;
        deep_sky.edited = (0..2)
            .filter_map(|index| Some((deep_sky.object(index)?, "Giant")))
            .collect();
        deep_sky.edited[1].0.major_rad = Some(11.0_f64.to_radians());
        sky.handle(Command::SelectObject { id: GALAXY });
        for (command, close) in [
            (Command::LookCloser { animated: false }, true),
            (Command::Zoom { scale: 0.9 }, false),
        ] {
            switch(&mut sky, command);
            assert!(sky.camera.fov_rad > 20.0_f64.to_radians());
            assert_eq!(sky.selected().map(|selected| selected.close), Some(close));
        }
    }

    #[test]
    fn a_selected_object_moves_like_any_other() {
        for fov_deg in [5.0, 1.0, 0.1] {
            let [selected, unselected] = [true, false].map(|is_selected| {
                let (mut sky, now_ns) = sky_with(JUPITER, fov_deg);
                let selection = sky.selection;
                if !is_selected {
                    sky.selection = None;
                }
                run(&mut sky, now_ns, 5_000_000_000, |_| ());
                sky.dirty = true;
                assert!(draw_at(&mut sky, now_ns + 5_000_000_000));
                sky.selection = selection;
                selected_px(&sky)
            });
            assert_near(selected, unselected, 0.01);
            let moved_px = (selected[0] - 540.0).hypot(selected[1] - 1200.0);
            assert!(moved_px > 15.0 / fov_deg, "{fov_deg}: {moved_px}");
        }
    }

    #[test]
    fn look_closer_stays_centred_in_fast_time() {
        let mut sky = sky_with_moon_selected();
        sky.handle(Command::SetRate { rate: 3600.0 });
        sky.handle(Command::LookCloser { animated: true });
        let (mut now_ns, mut last_px) = (TAP_NS, [0.0; 2]);
        while sky.is_animating() {
            last_px = selected_px(&sky);
            now_ns += FRAME_NS;
            assert!(draw_at(&mut sky, now_ns));
        }
        assert_near(last_px, MIDDLE_PX, 1.0);
        assert!(draw_at(&mut sky, now_ns + 10 * FRAME_NS));
        let [x_px, y_px] = selected_px(&sky);
        assert!((x_px - 540.0).hypot(y_px - 1200.0) > 10.0);
    }

    fn settle(sky: &mut Sky, command: Command) -> u64 {
        sky.handle(command);
        for step in 1..=400 {
            let now_ns = TAP_NS + step * TURN_STEP_NS;
            assert!(draw_at(sky, now_ns), "step {step} did not draw");
            if !sky.is_animating() {
                return now_ns;
            }
        }
        panic!("the zoom never ended");
    }

    fn sky_with_moon_selected() -> Sky {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::SelectObject { id: MOON });
        assert!(draw_at(&mut sky, TAP_NS + 1));
        sky
    }

    #[test]
    fn look_closer_frames_the_moon() {
        let mut sky = sky_with_moon_selected();
        let ended_ns = settle(&mut sky, Command::LookCloser { animated: true });
        assert!((1.9..=2.2).contains(&((ended_ns - TAP_NS) as f64 / 1e9)));
        let Some(moon) = sky.scene.places[8] else {
            panic!("the Moon has no place");
        };
        let expected_rad = 4.0 * (2.0 * moon.radius_rad / 1.6).atan();
        assert!(
            (sky.camera.fov_rad - expected_rad).abs() <= 1e-5,
            "{}°",
            sky.camera.fov_rad.to_degrees()
        );
        assert_near(selected_px(&sky), MIDDLE_PX, 1.0);
        let Some(disc) = sky.draw.discs.last() else {
            panic!("no Moon was drawn");
        };
        let across = 2.0 * f64::from(disc.right_px[0]).hypot(f64::from(disc.right_px[1])) / 1080.0;
        assert!((across - 0.4).abs() <= 0.005, "{across}");
    }

    #[test]
    fn look_closer_keeps_the_moon_in_the_middle() {
        let mut sky = sky_with_moon_selected();
        sky.handle(Command::LookCloser { animated: true });
        let mut widths = Vec::new();
        for step in 1..=130 {
            assert!(draw_at(&mut sky, TAP_NS + step * TURN_STEP_NS) || !sky.is_animating());
            if step > 51 {
                assert_near(selected_px(&sky), MIDDLE_PX, 1.0);
                widths.push(sky.camera.fov_rad);
            }
        }
        assert!(widths.iter().zip(&widths[1..]).all(|(a, b)| b <= a));
    }

    #[test]
    fn look_closer_stops_at_the_limit() {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::SelectObject { id: 7 });
        settle(&mut sky, Command::LookCloser { animated: true });
        assert!((sky.camera.fov_rad - 0.05_f64.to_radians()).abs() <= 1e-12);
    }

    #[test]
    fn look_closer_needs_a_body() {
        for id in [Some(9), None] {
            let mut sky = sky_at_the_tap();
            if let Some(id) = id {
                sky.handle(Command::SelectObject { id });
            }
            assert_eq!(draw_at(&mut sky, TAP_NS + 1), id.is_some());
            sky.handle(Command::LookCloser { animated: true });
            assert!(!sky.is_animating());
            assert!(!draw_at(&mut sky, TAP_NS + 2));
        }
    }

    #[test]
    fn look_wide_returns_to_ninety_degrees() {
        for selected in [true, false] {
            let (mut sky, _) = sky_with(JUPITER, 0.05);
            if !selected {
                sky.selection = None;
            }
            let view = [sky.camera.azimuth_rad, sky.camera.altitude_rad];
            settle(&mut sky, Command::LookWide { animated: true });
            assert!((sky.camera.fov_rad - FRAC_PI_2).abs() <= 1e-12);
            assert_near(
                [sky.camera.azimuth_rad, sky.camera.altitude_rad],
                view,
                1e-2,
            );
        }
    }

    #[test]
    fn look_wide_keeps_the_view_where_it_is() {
        for (to, animated) in [
            ([740.0, 700.0], true),
            ([740.0, 700.0], false),
            ([540.0, -2100.0], true),
        ] {
            let (mut sky, now_ns) = sky_with(JUPITER, 1.0);
            let_go_at(&mut sky, to);
            assert!(draw_at(&mut sky, now_ns));
            let view = [sky.camera.azimuth_rad, sky.camera.altitude_rad];
            settle(&mut sky, Command::LookWide { animated });
            assert_near(
                [sky.camera.azimuth_rad, sky.camera.altitude_rad],
                view,
                1e-3,
            );
        }
    }

    fn let_go_at(sky: &mut Sky, to: [f64; 2]) {
        drag(sky, MIDDLE_PX, to);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 0.0,
            velocity_y_px_per_s: 0.0,
        });
    }

    #[test]
    fn touch_cancels_look_closer() {
        let mut sky = sky_with_moon_selected();
        sky.handle(Command::LookCloser { animated: true });
        for step in 1..=80 {
            assert!(draw_at(&mut sky, TAP_NS + step * TURN_STEP_NS));
        }
        assert!(sky.is_animating());
        let fov_rad = sky.camera.fov_rad;
        assert!(fov_rad < FRAC_PI_2);
        sky.handle(Command::DragStart {
            x_px: 540.0,
            y_px: 1200.0,
        });
        assert!(!sky.is_animating());
        draw_at(&mut sky, TAP_NS + 81 * TURN_STEP_NS);
        assert!((sky.camera.fov_rad - fov_rad).abs() <= f64::EPSILON);
    }

    #[test]
    fn look_closer_without_animation_jumps() {
        let mut sky = sky_with_moon_selected();
        let ended_ns = settle(&mut sky, Command::LookCloser { animated: false });
        assert_eq!(ended_ns, TAP_NS + TURN_STEP_NS);
        assert!(sky.camera.fov_rad < 2.0_f64.to_radians());
        assert_near(selected_px(&sky), MIDDLE_PX, 1.0);
    }

    #[test]
    fn idle_returns_after_look_closer() {
        let mut sky = sky_with_moon_selected();
        let ended_ns = settle(&mut sky, Command::LookCloser { animated: true });
        assert!(!draw_at(&mut sky, ended_ns + 1));
        assert!(deadline_after(&sky, ended_ns) > 0.02);
    }

    #[test]
    fn selected_says_when_the_view_is_close() {
        for (fov_deg, close) in [(9.9, true), (10.0, false)] {
            let (sky, _) = sky_with(JUPITER, fov_deg);
            assert_eq!(
                sky.selected().map(|selected| selected.close),
                Some(close),
                "{fov_deg}"
            );
        }
    }

    fn switched(sky: &mut Sky, layer: Layer, on: bool) -> Vec<render::DrawList> {
        let mut now_ns = 0;
        while draw_at(sky, now_ns) && now_ns < 100 * FRAME_NS {
            now_ns += FRAME_NS;
        }
        sky.handle(Command::SetLayer {
            layer,
            on,
            animated: true,
        });
        let mut frames = Vec::new();
        for _ in 0..200 {
            now_ns += FRAME_NS;
            assert!(draw_at(sky, now_ns));
            frames.push(sky.draw.clone());
            if !sky.is_animating() {
                break;
            }
        }
        assert!(!sky.is_animating() && frames.len() > 10, "{layer:?}");
        assert!(!draw_at(sky, now_ns + 1), "{layer:?} never rests");
        frames
    }

    fn halfway(sky: &mut Sky, layer: Layer, on: bool) -> (render::DrawList, render::DrawList) {
        let mut frames = switched(sky, layer, on);
        let last = frames[frames.len() - 1].clone();
        (frames.swap_remove(frames.len() / 2), last)
    }

    #[test]
    fn the_ground_sinks_away_and_uncovers_the_sky() {
        let mut sky = phone();
        let (middle, last) = halfway(&mut sky, Layer::Ground, false);
        assert!((-0.95..-0.3).contains(&middle.ground_level));
        assert!(last.ground_level <= -1.0);
        let below = |degrees: f64| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            [cos, 0.0, -sin]
        };
        sky.handle(Command::SetLayer {
            layer: Layer::Ground,
            on: true,
            animated: false,
        });
        sky.scene.ground_level = f64::from(middle.ground_level);
        assert!(!sky.scene.is_under_ground(below(5.0)) && sky.scene.is_under_ground(below(85.0)));
    }

    #[test]
    fn the_atmosphere_leaves_through_dusk() {
        for (unix_ms, sun_deg) in [
            (1_796_731_200_000, 3.0..12.0),
            (1_796_716_800_000, 25.0..60.0),
        ] {
            let mut sky = sky(1080, 2400, 2.625);
            sky.handle(Command::SetTime {
                unix_ms,
                animated: false,
            });
            assert!(draw_at(&mut sky, 0));
            let height_deg = sky.scene.sun_altitude_rad.to_degrees();
            assert!(sun_deg.contains(&height_deg), "{height_deg}");
            let day_blue = sky.draw.sky_linear[2];
            let frames = switched(&mut sky, Layer::Atmosphere, false);
            let blues = frames.iter().map(|draw| draw.sky_linear[2] / day_blue);
            let dusk = blues.filter(|left| (0.05..0.95).contains(left)).count();
            assert!(dusk * 4 > frames.len(), "{height_deg}: {dusk}");
            let pairs = frames.iter().zip(&frames[1..]);
            assert!(pairs.clone().all(|(a, b)| a.limit_mag <= b.limit_mag));
            let largest = pairs.map(|(a, b)| (a.sky_linear[2] - b.sky_linear[2]) / day_blue);
            assert!(largest.fold(0.0, f32::max) < 0.12, "{height_deg}");
            let last = &frames[frames.len() - 1];
            assert!(last.sun.is_none() && last.sky_linear[2] <= 0.0 && last.atmosphere <= 0.0);
        }
    }

    #[test]
    fn layers_come_and_go_gradually() {
        type Value = fn(&render::DrawList) -> f32;
        let cases: [(Layer, bool, Value); 5] = [
            (Layer::Constellations, false, |draw| draw.line_reach),
            (Layer::MilkyWay, false, |draw| draw.milky_way_alpha / 0.16),
            (Layer::AzimuthalGrid, true, |draw| draw.grid),
            (Layer::EquatorialGrid, true, |draw| draw.grid),
            (Layer::Night, true, |draw| draw.night),
        ];
        for (layer, on, value) in cases {
            let mut sky = sky(1080, 2400, 2.625);
            let (middle, last) = halfway(&mut sky, layer, on);
            assert!((0.2..0.8).contains(&value(&middle)), "{layer:?}");
            assert!((value(&last) - f32::from(on)).abs() <= 1e-6, "{layer:?}");
        }
    }

    #[test]
    fn grid_lines_grow_from_their_middle() {
        let mut sky = phone();
        let (middle, last) = halfway(&mut sky, Layer::AzimuthalGrid, true);
        assert!(!last.arcs.is_empty() && middle.arcs.len() == last.arcs.len());
        for (growing, grown) in middle.arcs.iter().zip(&last.arcs) {
            let share = growing.half_span_rad / grown.half_span_rad;
            assert!((0.2..0.8).contains(&share), "{share}");
        }
    }

    #[test]
    fn the_brightest_deep_sky_objects_come_first() {
        let mut sky = phone();
        let (middle, last) = halfway(&mut sky, Layer::DeepSky, false);
        assert!((0.0..5.0).contains(&middle.deep_sky_limit_mag) && middle.deep_sky_alpha > 0.0);
        assert_eq!(last.deep_sky_count, 0);
    }

    #[test]
    fn a_card_refreshes_every_second_until_time_stops() {
        let mut sky = sky_with_sirius_selected();
        sky.camera.fov_rad = FRAC_PI_2;
        let draws = |sky: &mut Sky, from_s: u64| {
            (1..=10_000_000_000 / FRAME_NS)
                .filter(|index| draw_at(sky, TAP_NS + from_s * 1_000_000_000 + index * FRAME_NS))
                .count()
        };
        let running = draws(&mut sky, 0);
        assert!((9..=11).contains(&running), "{running}");
        sky.handle(Command::SetRate { rate: 0.0 });
        assert!(draws(&mut sky, 10) <= 1);
    }

    #[test]
    fn idle_returns_after_a_turn() {
        let mut sky = sky_with_sirius_selected();
        let ended_ns = turn_until_settled(&mut sky, true);
        let draws = (1..=60_000_000_000 / FRAME_NS)
            .filter(|index| draw_at(&mut sky, ended_ns + index * FRAME_NS))
            .count();
        assert!((58..=61).contains(&draws), "{draws} draws in 60 s");
    }

    fn turn_path(from_rad: [f64; 2], target_at: impl Fn(u64) -> [f64; 2]) -> Vec<[f64; 2]> {
        let mut camera = Camera::new(1080, 2400, 2.625);
        [camera.azimuth_rad, camera.altitude_rad] = from_rad;
        camera.start_turn(true, None);
        let mut path = Vec::new();
        for step in 0..200 {
            camera.step_turn(step * TURN_STEP_NS, Some(target_at(step)), false);
            assert!(
                camera
                    .to_render([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]])
                    .view_from_icrs
                    .iter()
                    .flatten()
                    .all(|value| value.is_finite())
            );
            path.push([camera.azimuth_rad, camera.altitude_rad]);
            if !camera.is_travelling() {
                return path;
            }
        }
        panic!("the turn never ended");
    }

    fn largest_step(path: &[[f64; 2]]) -> f64 {
        path.windows(2)
            .map(|pair| {
                let azimuth = (pair[1][0] - pair[0][0] + PI).rem_euclid(TAU) - PI;
                azimuth.hypot(pair[1][1] - pair[0][1])
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn turn_starts_and_ends_gently() {
        let path = turn_path([0.0, 0.0], |_| [1.0, 0.5]);
        assert_eq!(path.len(), 51);
        assert_near(path[0], [0.0, 0.0], 0.0);
        let gentle = largest_step(&path) / 10.0;
        assert!(largest_step(&path[..2]) < gentle && largest_step(&path[49..]) < gentle);
        assert_near(path[50], [1.0, 0.5], 1e-12);
    }

    #[test]
    fn turn_takes_the_shorter_way() {
        let [from, to] = [350.0_f64, 10.0].map(f64::to_radians);
        for [start, end] in [[from, to], [to, from]] {
            for [azimuth, _] in turn_path([start, 0.0], |_| [end, 0.0]) {
                assert!(
                    !(11.0..=349.0).contains(&azimuth.to_degrees()),
                    "passed {}°",
                    azimuth.to_degrees()
                );
            }
        }
    }

    #[test]
    fn turn_does_not_leap_when_the_shorter_way_changes() {
        let path = turn_path([0.0, 0.0], |step| [PI - 0.05 + step as f64 * 0.004, 0.0]);
        assert!(largest_step(&path) < 0.2, "{}", largest_step(&path));
    }

    #[test]
    fn repeated_frame_at_the_end_of_a_turn_is_finite() {
        let mut camera = Camera::new(1080, 2400, 2.625);
        camera.start_turn(true, None);
        for now_ns in [0, 799_999_999, 799_999_999, 800_000_000] {
            camera.step_turn(now_ns, Some([1.0, 0.5]), false);
            assert!(camera.azimuth_rad.is_finite(), "at {now_ns} ns");
        }
        assert!(!camera.is_travelling());
        assert_near([camera.azimuth_rad, camera.altitude_rad], [1.0, 0.5], 1e-12);
    }

    fn turn_between(from_rad: f64, to_rad: f64) -> f64 {
        ((to_rad - from_rad + PI).rem_euclid(TAU) - PI).abs()
    }

    pub(crate) fn largest_difference(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> f64 {
        a.iter()
            .flatten()
            .zip(b.iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn roll_turns_the_horizon() {
        let mut camera = Camera::new(1080, 2400, 2.625);
        camera.azimuth_rad = 0.0;
        camera.altitude_rad = 0.0;
        camera.roll_rad = FRAC_PI_2;
        let zenith = view_from_horizontal(0.0, 0.0, FRAC_PI_2).map(|row| row[2]);
        let drawn = camera.to_render([[0.0; 3]; 3]).zenith_view.map(f64::from);
        for (axis, expected) in [1.0, 0.0, 0.0].into_iter().enumerate() {
            assert!((zenith[axis] - expected).abs() <= 1e-12, "{zenith:?}");
            assert!((drawn[axis] - expected).abs() <= 1e-7, "{drawn:?}");
        }
    }

    #[test]
    fn the_matrix_gives_its_angles_back() {
        for azimuth in (0..360).step_by(30) {
            for altitude in (-80..=80).step_by(20) {
                for roll in (-150..=180).step_by(30) {
                    let expected = [azimuth, altitude, roll].map(|deg| f64::from(deg).to_radians());
                    let [a, b, c] = expected;
                    let actual = angles_from_view(&view_from_horizontal(a, b, c));
                    for axis in 0..3 {
                        assert!(
                            turn_between(actual[axis], expected[axis]) <= 1e-9,
                            "{actual:?} is not {expected:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_matrix_survives_the_zenith() {
        for altitude_rad in [FRAC_PI_2, -FRAC_PI_2] {
            for step in 0..12 {
                let azimuth_rad = f64::from(step) * PI / 6.0;
                let view = view_from_horizontal(azimuth_rad, altitude_rad, 1.0 - azimuth_rad);
                let [azimuth_rad, altitude_rad, roll_rad] = angles_from_view(&view);
                let back = view_from_horizontal(azimuth_rad, altitude_rad, roll_rad);
                assert!(
                    largest_difference(&view, &back) <= 1e-9,
                    "{view:?} {back:?}"
                );
            }
        }
    }

    #[test]
    fn taps_land_where_the_sky_is_drawn() {
        let mut camera = Camera::new(1080, 2400, 2.625);
        for roll_deg in [0.0_f64, 40.0, 90.0, 180.0] {
            camera.roll_rad = roll_deg.to_radians();
            for step in 0..10_u32 {
                let at_px = [f64::from(step * 107 % 1080), f64::from(step * 239)];
                let Some(back_px) = camera
                    .unproject(at_px)
                    .and_then(|horizontal| camera.project(horizontal))
                else {
                    panic!("{at_px:?} at {roll_deg}° has no place in the sky");
                };
                assert_near(back_px, at_px, 1e-6);
            }
        }
    }

    #[test]
    fn a_rolled_view_selects_the_star_under_the_finger() {
        let mut sky = sky_at_the_tap();
        sky.camera.roll_rad = 70.0_f64.to_radians();
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
    }

    #[test]
    fn turning_to_an_object_levels_the_view() {
        for animated in [true, false] {
            let mut sky = sky_with_sirius_selected();
            sky.camera.roll_rad = 50.0_f64.to_radians();
            turn_until_settled(&mut sky, animated);
            assert!(sky.camera.roll_rad.abs() <= 0.0);
            assert_near(sirius_px(&sky), MIDDLE_PX, 0.5);
        }
    }

    #[test]
    fn levelling_a_close_view_does_not_jump() {
        let (mut sky, now_ns) = sky_with(JUPITER, 1.0);
        sky.camera.altitude_rad += 0.2_f64.to_radians();
        sky.camera.roll_rad = 50.0_f64.to_radians();
        sky.camera.hold(None);
        sky.camera.start_zoom(true, 1.0_f64.to_radians());
        let mut before_px = selected_px(&sky);
        for step in 1..=80 {
            draw_at(&mut sky, now_ns + step * TURN_STEP_NS);
            let px = selected_px(&sky);
            assert_near(px, before_px, 10.0);
            before_px = px;
        }
        assert!(!sky.is_animating() && sky.camera.roll_rad.abs() <= 0.0);
    }

    #[test]
    fn turn_to_the_zenith_is_finite() {
        let path = turn_path([1.0, 0.3], |_| [2.0, FRAC_PI_2]);
        assert_near(path[path.len() - 1], [2.0, FRAC_PI_2], 1e-6);
    }

    #[test]
    fn large_glide_step_turns_by_the_integrated_angle() {
        let mut sky = phone();
        drag(&mut sky, MIDDLE_PX, MIDDLE_PX);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 2000.0,
            velocity_y_px_per_s: 0.0,
        });
        assert!(draw_at(&mut sky, 0));
        let before_rad = sky.camera.azimuth_rad;
        assert!(draw_at(&mut sky, 300_000_000));
        let turned_rad = azimuth_turn_rad(sky.camera.azimuth_rad, before_rad);
        assert!(
            (turned_rad - sideways_glide_rad(0.3)).abs() <= 1e-4,
            "turned {}°",
            turned_rad.to_degrees()
        );
    }

    #[test]
    fn glide_after_a_stall_turns_the_view_at_most_a_quarter_turn() {
        let mut sky = phone();
        drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 21_000.0,
            velocity_y_px_per_s: 0.0,
        });
        assert!(draw_at(&mut sky, 0));
        let centre = [540.0, 1200.0];
        let Some(before) = sky.camera.unproject(centre) else {
            panic!("the centre did not unproject");
        };
        let Some(camera) = sky
            .frame(10_000_000_000, wall_at(10_000_000_000))
            .map(|draw| draw.camera)
        else {
            panic!("the glide did not draw");
        };
        assert!(
            camera
                .view_from_icrs
                .iter()
                .flatten()
                .all(|value| value.is_finite())
        );
        let Some(after) = sky.camera.unproject(centre) else {
            panic!("the centre did not unproject");
        };
        let turned_deg = (before[0] * after[0] + before[1] * after[1] + before[2] * after[2])
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        assert!(turned_deg <= 90.0 + 1e-6, "the view turned {turned_deg}°");
        assert!(!sky.is_animating());
    }

    #[test]
    fn zero_viewport_ignores_drags_and_zooms() {
        let mut sky = phone();
        let Some(before) = sky.frame(0, wall_at(0)).map(|draw| draw.camera) else {
            panic!("the first frame did not draw");
        };
        sky.handle(Command::Resize {
            width_px: 0,
            height_px: 0,
            pixels_per_dp: 2.625,
        });
        assert_eq!(sky.camera.project([1.0, 0.0, 0.0]), None);
        assert_eq!(sky.camera.unproject([0.0, 0.0]), None);
        drag(&mut sky, [540.0, 1200.0], [900.0, 300.0]);
        sky.handle(Command::Zoom { scale: 3.0 });
        assert_eq!(sky.camera.to_render(sky.scene.horizontal_from_icrs), before);
        sky.handle(Command::Resize {
            width_px: 1080,
            height_px: 2400,
            pixels_per_dp: 2.625,
        });
        assert_eq!(
            sky.frame(FRAME_NS, wall_at(0)).map(|draw| draw.camera),
            Some(before)
        );
    }

    #[test]
    fn celestial_pole_sits_at_centre_when_facing_north() {
        let mut sky = phone();
        sky.camera.azimuth_rad = 0.0;
        sky.camera.altitude_rad = 51.4769_f64.to_radians();
        sky.camera.fov_rad = FRAC_PI_2;
        let Some(pixels_per_unit) = sky.camera.pixels_per_unit() else {
            panic!("the phone has no viewport");
        };
        let [x, y, z] = sky
            .camera
            .to_render(sky.scene.horizontal_from_icrs)
            .view_from_icrs
            .map(|row| f64::from(row[2]));
        assert!(z < 0.0, "the pole is behind the camera");
        let offset_px = pixels_per_unit * x.hypot(y) / (1.0 - z);
        let offset_rad = 2.0 * (offset_px / pixels_per_unit).atan();
        assert!(
            offset_px <= 7.0,
            "the pole is {offset_px} px from the centre"
        );
        assert!(
            offset_rad <= 0.5_f64.to_radians(),
            "the pole is {offset_rad} rad from the centre"
        );
    }

    #[test]
    fn camera_zenith_points_up_the_screen() {
        let zenith_view = phone().camera.to_render([[0.0; 3]; 3]).zenith_view;
        for (actual, expected) in zenith_view.into_iter().zip([0.0, 0.866_025, -0.5]) {
            assert!(
                (f64::from(actual) - expected).abs() <= 1e-6,
                "{zenith_view:?}"
            );
        }
    }

    #[test]
    fn set_observer_redraws_for_the_new_place() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        assert!(!draw_at(&mut sky, FRAME_NS));
        let sydney = observer_at(-33.867, 151.217);
        sky.handle(Command::SetObserver { observer: sydney });
        let now_ns = 2 * FRAME_NS;
        let Some(camera) = sky.frame(now_ns, wall_at(now_ns)).map(|draw| draw.camera) else {
            panic!("the new place did not draw");
        };
        let mut fresh = Sky::new(golden_core(), 1080, 2400, 2.625, wall_at(now_ns), sydney);
        let Some(expected) = fresh.frame(now_ns, wall_at(now_ns)).map(|draw| draw.camera) else {
            panic!("the fresh sky did not draw");
        };
        for (actual, expected) in camera
            .view_from_icrs
            .iter()
            .flatten()
            .zip(expected.view_from_icrs.iter().flatten())
        {
            assert!(
                (actual - expected).abs() <= 1e-6,
                "{camera:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn poles_and_date_line_give_a_finite_sky() {
        for (latitude_deg, longitude_east_deg) in [
            (90.0, 0.0),
            (-90.0, 0.0),
            (0.0, 180.0),
            (0.0, -180.0),
            (89.9999, -179.9999),
        ] {
            let mut sky = phone();
            sky.handle(Command::SetObserver {
                observer: observer_at(latitude_deg, longitude_east_deg),
            });
            let Some(draw) = sky.frame(0, wall_at(0)) else {
                panic!("({latitude_deg}, {longitude_east_deg}) did not draw");
            };
            assert!(
                draw.camera
                    .view_from_icrs
                    .iter()
                    .flatten()
                    .chain(&draw.camera.zenith_view)
                    .chain(draw.bodies.iter().flat_map(|point| &point.direction))
                    .all(|value| value.is_finite()),
                "({latitude_deg}, {longitude_east_deg}) gave {draw:?}"
            );
        }
    }

    const TAP_NS: u64 = 961_200_000_000_000;

    fn sky_at_the_tap() -> Sky {
        let mut sky = phone();
        assert!(draw_at(&mut sky, TAP_NS));
        sky
    }

    fn held_at(azimuth_deg: f64, altitude_deg: f64, roll_deg: f64) -> Command {
        let [azimuth, altitude, roll] =
            [azimuth_deg, altitude_deg, roll_deg].map(|deg| (deg.to_radians() / 2.0).sin_cos());
        let times = |[a, b, c, d]: [f64; 4], [x, y, z, w]: [f64; 4]| {
            [
                d * x + a * w + b * z - c * y,
                d * y - a * z + b * w + c * x,
                d * z + a * y - b * x + c * w,
                d * w - a * x - b * y - c * z,
            ]
        };
        let upright = std::f64::consts::FRAC_1_SQRT_2;
        let facing = times(
            [0.0, 0.0, -azimuth.0, azimuth.1],
            [upright, 0.0, 0.0, upright],
        );
        let raised = times(facing, [altitude.0, 0.0, 0.0, altitude.1]);
        Command::Point {
            quaternion: times(raised, [0.0, 0.0, roll.0, roll.1]),
            quarter_turns: 0,
            declination_rad: 0.0,
        }
    }

    fn view_of(sky: &Sky) -> [[f64; 3]; 3] {
        let camera = &sky.camera;
        view_from_horizontal(camera.azimuth_rad, camera.altitude_rad, camera.roll_rad)
    }

    fn degrees_from(sky: &Sky, [azimuth, altitude, roll]: [f64; 3]) -> f64 {
        let [azimuth, altitude, roll] = [azimuth, altitude, roll].map(f64::to_radians);
        angle_between(
            &view_of(sky),
            &view_from_horizontal(azimuth, altitude, roll),
        )
        .to_degrees()
    }

    fn settle_view(sky: &mut Sky, from_ns: u64) -> u64 {
        for step in 1..=100 {
            let now_ns = from_ns + step * TURN_STEP_NS;
            assert!(draw_at(sky, now_ns), "step {step} did not draw");
            assert!(view_of(sky).iter().flatten().all(|value| value.is_finite()));
            if !sky.is_animating() {
                return now_ns;
            }
        }
        panic!("the view never settled");
    }

    fn pointing_at(at_deg: [f64; 3]) -> (Sky, u64) {
        let mut sky = sky_at_the_tap();
        sky.handle(held_at(at_deg[0], at_deg[1], at_deg[2]));
        let now_ns = settle_view(&mut sky, TAP_NS);
        assert!(degrees_from(&sky, at_deg) <= 1e-6);
        (sky, now_ns)
    }

    #[test]
    fn pointing_settles_on_the_phone() {
        let mut sky = sky_at_the_tap();
        sky.handle(held_at(100.0, 40.0, 25.0));
        let mut left_deg = degrees_from(&sky, [100.0, 40.0, 25.0]);
        assert!(draw_at(&mut sky, TAP_NS));
        for step in 1..=62 {
            let now_ns = TAP_NS + step * TURN_STEP_NS;
            if !sky.is_animating() {
                assert!(degrees_from(&sky, [100.0, 40.0, 25.0]) <= 1e-6);
                assert!(!draw_at(&mut sky, now_ns));
                return;
            }
            assert!(draw_at(&mut sky, now_ns));
            let now_deg = degrees_from(&sky, [100.0, 40.0, 25.0]);
            assert!(now_deg < left_deg, "{now_deg}° after {left_deg}°");
            left_deg = now_deg;
        }
        panic!("still {left_deg}° away after a second");
    }

    #[test]
    fn jitter_draws_nothing() {
        let (mut sky, now_ns) = pointing_at([100.0, 40.0, 0.0]);
        for step in 1..=200_u32 {
            let off_deg = 0.04 * f64::from(step).sin();
            sky.handle(held_at(100.0 + off_deg, 40.0 - off_deg, off_deg));
            let now_ns = now_ns + u64::from(step) * TURN_STEP_NS;
            assert!(!draw_at(&mut sky, now_ns), "drew at step {step}");
        }
    }

    #[test]
    fn slow_drift_is_followed() {
        let (mut sky, now_ns) = pointing_at([100.0, 0.0, 0.0]);
        for step in 1..=100_u32 {
            sky.handle(held_at(100.0 + 0.02 * f64::from(step), 0.0, 0.0));
            draw_at(&mut sky, now_ns + u64::from(step) * TURN_STEP_NS);
        }
        for step in 101..=200 {
            draw_at(&mut sky, now_ns + step * TURN_STEP_NS);
        }
        let left_deg = degrees_from(&sky, [102.0, 0.0, 0.0]);
        assert!(left_deg <= 0.15, "{left_deg}°");
    }

    #[test]
    fn sweeping_over_the_zenith_stays_smooth() {
        let (mut sky, now_ns) = pointing_at([0.0, 80.0, 0.0]);
        for step in 1..=120_u32 {
            sky.handle(held_at(0.0, 80.0 + f64::from(step.min(20)), 0.0));
            let before = view_of(&sky);
            draw_at(&mut sky, now_ns + u64::from(step) * TURN_STEP_NS);
            let turned_deg = angle_between(&before, &view_of(&sky)).to_degrees();
            assert!(turned_deg <= 3.0, "{turned_deg}° at step {step}");
        }
        assert!(degrees_from(&sky, [180.0, 80.0, 180.0]) <= 0.15);
    }

    #[test]
    fn an_opposite_view_is_reached() {
        let mut sky = sky_at_the_tap();
        [sky.camera.azimuth_rad, sky.camera.altitude_rad] = [0.0, 0.0];
        sky.handle(held_at(180.0, 0.0, 0.0));
        settle_view(&mut sky, TAP_NS);
        assert!(degrees_from(&sky, [180.0, 0.0, 0.0]) <= 1e-6);
    }

    #[test]
    fn dragging_is_ignored_and_pinching_zooms_while_pointing() {
        let (mut sky, now_ns) = pointing_at([100.0, 40.0, 25.0]);
        drag(&mut sky, MIDDLE_PX, [100.0, 300.0]);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 3_000.0,
            velocity_y_px_per_s: 0.0,
        });
        assert!(!draw_at(&mut sky, now_ns + 1));
        sky.handle(Command::Zoom { scale: 2.0 });
        assert!(draw_at(&mut sky, now_ns + 2));
        assert!((sky.camera.fov_rad - FRAC_PI_2 / 2.0).abs() <= 1e-12);
        assert!(degrees_from(&sky, [100.0, 40.0, 25.0]) <= 1e-6);
    }

    #[test]
    fn selecting_while_pointing_keeps_pointing() {
        let mut sky = sky_with_sirius_selected();
        let now_ns = turn_until_settled(&mut sky, false);
        let at_deg = [sky.camera.azimuth_rad, sky.camera.altitude_rad].map(f64::to_degrees);
        sky.handle(Command::Select {
            x_px: 0.0,
            y_px: 0.0,
        });
        sky.handle(held_at(at_deg[0], at_deg[1], 30.0));
        let now_ns = settle_view(&mut sky, now_ns);
        sky.camera.fov_rad = 5.0_f64.to_radians();
        tap_beside_sirius(&mut sky, 0.0);
        selected_star(&sky);
        assert!(draw_at(&mut sky, now_ns + 1));
        sky.handle(held_at(at_deg[0] + 1.0, at_deg[1], 30.0));
        settle_view(&mut sky, now_ns + 1);
        assert!(degrees_from(&sky, [at_deg[0] + 1.0, at_deg[1], 30.0]) <= 1e-6);
    }

    #[test]
    fn stop_pointing_levels_the_view() {
        for animated in [true, false] {
            let (mut sky, now_ns) = pointing_at([100.0, 40.0, 50.0]);
            sky.handle(Command::StopPointing { animated });
            let now_ns = settle_view(&mut sky, now_ns);
            assert!(degrees_from(&sky, [100.0, 40.0, 0.0]) <= 1e-6);
            assert!((sky.camera.fov_rad - FRAC_PI_2).abs() <= 1e-12);
            sky.handle(Command::StopPointing { animated });
            assert!(!draw_at(&mut sky, now_ns + 1));
        }
    }

    #[test]
    fn a_drag_after_pointing_starts_level() {
        let (mut sky, now_ns) = pointing_at([100.0, 40.0, 50.0]);
        sky.handle(Command::StopPointing { animated: true });
        assert!(draw_at(&mut sky, now_ns + TURN_STEP_NS));
        sky.handle(Command::DragStart {
            x_px: 540.0,
            y_px: 1200.0,
        });
        assert!(
            draw_at(&mut sky, now_ns + 2 * TURN_STEP_NS),
            "the levelled view was not drawn"
        );
        let Some(anchor) = sky.camera.unproject(MIDDLE_PX) else {
            panic!("the middle has no place in the sky");
        };
        sky.handle(Command::DragTo {
            x_px: 700.0,
            y_px: 1100.0,
        });
        assert!(sky.camera.roll_rad.abs() <= 0.0);
        let Some(anchor_px) = sky.camera.project(anchor) else {
            panic!("the anchor is behind the viewer");
        };
        assert_near(anchor_px, [700.0, 1100.0], 1e-6);
    }

    fn ring(sky: &Sky) -> Option<render::LensInstance> {
        let mut rings = sky.draw.lenses.iter();
        rings
            .find(|lens| lens.kind == render::LensKind::Ring)
            .copied()
    }

    fn sirius(sky: &Sky) -> [f64; 3] {
        let Some(direction) = sky.core().star_direction(0, &sky.scene.epoch) else {
            panic!("core index 0 has no direction");
        };
        direction
    }

    fn tap_beside_sirius(sky: &mut Sky, offset_dp: f64) {
        tap_beside(sky, sirius(sky), offset_dp);
    }

    fn tap_beside(sky: &mut Sky, icrs: [f64; 3], offset_dp: f64) {
        let Some([x_px, y_px]) = sky.camera.project(sky.scene.drawn_horizontal(icrs)) else {
            panic!("{icrs:?} did not project");
        };
        sky.handle(Command::Select {
            x_px: x_px + offset_dp * sky.camera.pixels_per_dp,
            y_px,
        });
    }

    fn selected_star(sky: &Sky) -> Selected {
        let Some(selected) = sky.selected() else {
            panic!("nothing is selected");
        };
        assert_eq!(selected.target, Target::Star(0));
        selected
    }

    #[test]
    fn tap_selects_the_star_under_the_finger() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        let selected = selected_star(&sky);
        assert!(
            selected
                .v_mag
                .is_some_and(|v_mag| (v_mag + 1.46).abs() <= 1e-3),
            "{selected:?}"
        );
        let direction = sirius(&sky);
        let h = sky
            .scene
            .horizontal_from_icrs
            .map(|row| (0..3).map(|axis| row[axis] * direction[axis]).sum::<f64>());
        let true_rad = h[2].asin();
        assert!(
            h[2] > 0.0
                && (selected.altitude_rad - (true_rad + astro::refraction_rad(true_rad))).abs()
                    <= 1e-9
                && (selected.azimuth_rad - (-h[1]).atan2(h[0]).rem_euclid(TAU)).abs() <= 1e-9,
            "{selected:?}"
        );
    }

    #[test]
    fn tap_reaches_the_whole_finger_radius_at_every_zoom() {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::SetLayer {
            layer: Layer::Atmosphere,
            on: false,
            animated: false,
        });
        assert!(draw_at(&mut sky, TAP_NS));
        for fov_deg in [1.0_f64, 90.0, 180.0] {
            sky.camera.fov_rad = fov_deg.to_radians();
            for (offset_dp, reached) in [(-23.9, true), (23.9, true), (24.1, false)] {
                tap_beside_sirius(&mut sky, offset_dp);
                let found = sky.selected().map(|selected| selected.target);
                assert_eq!(
                    found == Some(Target::Star(0)),
                    reached,
                    "{offset_dp} dp at {fov_deg} deg found {found:?}"
                );
            }
        }
    }

    #[test]
    fn tap_selects_the_body_under_the_finger() {
        let mut sky = sky_at_the_tap();
        let Some(jupiter) = sky.scene.places[4] else {
            panic!("Jupiter has no place");
        };
        tap_beside(&mut sky, jupiter.direction, 0.0);
        let Some(selected) = sky.selected() else {
            panic!("nothing is selected");
        };
        assert_eq!(selected.target, Target::Body(astro::Body::Jupiter));
        assert!(
            selected
                .v_mag
                .is_some_and(|v_mag| (v_mag - jupiter.v_mag).abs() <= 1e-12)
                && selected.altitude_rad > 0.0,
            "{selected:?}"
        );
    }

    fn sky_with_a_close_moon() -> (Sky, [f64; 2], f64) {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::SelectObject { id: 8 });
        turn_until_settled(&mut sky, false);
        sky.camera.fov_rad = 1.0_f64.to_radians();
        sky.selection = None;
        sky.dirty = true;
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        let Some(moon) = sky.scene.places[8] else {
            panic!("the Moon has no place");
        };
        let centre_px = [540.0, 1200.0];
        let Some(px_per_rad) = sky.camera.px_per_rad_at(centre_px) else {
            panic!("no scale at the centre");
        };
        (sky, centre_px, moon.radius_rad * px_per_rad)
    }

    #[test]
    fn tap_on_the_moons_edge_selects_it() {
        let (mut sky, [x_px, y_px], radius_px) = sky_with_a_close_moon();
        assert!(radius_px > 60.0 * 2.625, "{radius_px}");
        for (beyond_dp, expected) in [
            (-5.0, Some(Target::Body(astro::Body::Moon))),
            (20.0, Some(Target::Body(astro::Body::Moon))),
            (30.0, None),
        ] {
            sky.handle(Command::Select {
                x_px: x_px + radius_px + beyond_dp * 2.625,
                y_px,
            });
            assert_eq!(sky.selection, expected, "{beyond_dp} dp beyond the edge");
        }
    }

    #[test]
    fn ring_and_label_clear_the_disc() {
        let (mut sky, _, radius_px) = sky_with_a_close_moon();
        assert!(sky.add_label(8, 60, 20).is_some());
        for (selection, expected_px) in [
            (None, radius_px),
            (
                Some(Target::Body(astro::Body::Moon)),
                radius_px + 12.0 * 2.625,
            ),
        ] {
            sky.selection = selection;
            sky.dirty = true;
            assert!(draw_at(&mut sky, TAP_NS + 2 * FRAME_NS));
            assert_eq!(ring(&sky).is_some(), selection.is_some());
            if let Some(ring) = ring(&sky) {
                let ring_px = f64::from(ring.radius_px);
                assert!(
                    (ring_px - radius_px - 12.0 * 2.625).abs() <= 1.0,
                    "{ring_px}"
                );
            }
            let offset_px = f64::from(sky.draw.labels[0].offset_px[0]);
            assert!((offset_px - expected_px).abs() <= 1.0, "{offset_px}");
        }
    }

    #[test]
    fn card_constellation_follows_the_moon() {
        let mut sky = sky_at_the_tap();
        sky.selection = Some(Target::Body(astro::Body::Moon));
        let moon_ra_s = |sky: &Sky| {
            let Some(moon) = sky.scene.places[8] else {
                panic!("the Moon has no place");
            };
            let [x, y, _] = astro::b1875_from_icrs(moon.direction);
            y.atan2(x).rem_euclid(TAU) / TAU * 86_400.0
        };
        let before_s = moon_ra_s(&sky);
        let shift = |sky: &mut Sky, by_ms| {
            sky.handle(Command::ShiftTime { by_ms });
            assert!(draw_at(sky, TAP_NS));
        };
        shift(&mut sky, 21_600_000);
        let after_s = moon_ra_s(&sky);
        assert!((before_s - after_s).abs() > 4.0, "{before_s} {after_s}");
        let Some(middle_s) =
            (0..86_400).find(|&ra_s| f64::from(ra_s) >= f64::midpoint(before_s, after_s))
        else {
            panic!("no middle of {before_s} and {after_s}");
        };
        let row = |ra_from_s, ra_to_s, constellation| skydata::BoundaryRow {
            ra_from_s,
            ra_to_s,
            dec_arcmin: -5_400,
            constellation,
        };
        sky.core.constellations.rows = vec![row(0, middle_s, 0), row(middle_s, 86_400, 1)];
        let constellation = |sky: &Sky| sky.selected().and_then(|selected| selected.constellation);
        let side = |ra_s: f64| Some(usize::from(ra_s >= f64::from(middle_s)));
        assert_eq!(constellation(&sky), side(after_s));
        shift(&mut sky, -21_600_000);
        assert_eq!(constellation(&sky), side(before_s));
        assert_ne!(side(before_s), side(after_s));
    }

    #[test]
    fn selection_follows_the_clock() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        let before_rad = selected_star(&sky).altitude_rad;
        assert!(draw_at(&mut sky, TAP_NS + 60_000_000_000));
        let moved_deg = (selected_star(&sky).altitude_rad - before_rad)
            .to_degrees()
            .abs();
        assert!((0.05..=0.3).contains(&moved_deg), "moved {moved_deg}°");
        assert!(draw_at(&mut sky, TAP_NS + 8 * 3_600_000_000_000));
        let set = selected_star(&sky);
        assert!(set.altitude_rad < 0.0, "{set:?}");
    }

    #[test]
    fn tap_on_empty_sky_clears_the_selection() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
        tap_beside_sirius(&mut sky, 200.0);
        assert_eq!(sky.selected(), None);
    }

    #[test]
    fn ground_and_off_screen_taps_select_nothing() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
        sky.handle(Command::Select {
            x_px: -100.0,
            y_px: -100.0,
        });
        assert_eq!(sky.selected(), None);
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
        sky.camera.azimuth_rad = PI;
        sky.camera.altitude_rad = (-51.5_f64).to_radians();
        sky.handle(Command::Select {
            x_px: 540.0,
            y_px: 1200.0,
        });
        assert_eq!(sky.selected(), None);
    }

    #[test]
    fn select_redraws() {
        let mut sky = sky_at_the_tap();
        assert!(!draw_at(&mut sky, TAP_NS + FRAME_NS));
        sky.handle(Command::Select {
            x_px: 540.0,
            y_px: 1200.0,
        });
        assert!(draw_at(&mut sky, TAP_NS + 2 * FRAME_NS));
    }

    const EQUATOR_NIGHT_NS: u64 = 957_600_000_000_000;

    fn answer_requests(sky: &mut Sky, mut now_ns: u64) -> u64 {
        for _ in 0..3 {
            let requests = sky.label_requests().to_vec();
            if requests.is_empty() {
                break;
            }
            for id in requests {
                assert!(sky.add_label(id, 60, 20).is_some(), "{id} was refused");
            }
            now_ns += FRAME_NS;
            assert!(draw_at(sky, now_ns));
        }
        now_ns
    }

    fn labelled_sky() -> (Sky, u64) {
        let mut sky = phone();
        let Some(draw) = sky.frame(TAP_NS, wall_at(TAP_NS)) else {
            panic!("the first frame did not draw");
        };
        assert!(draw.labels.is_empty(), "{:?}", draw.labels);
        let count = sky.label_requests().len();
        assert!((1..=8).contains(&count), "{count} requests");
        let now_ns = answer_requests(&mut sky, TAP_NS);
        (sky, now_ns)
    }

    fn points_at(label: &render::LabelInstance, icrs: [f64; 3]) -> bool {
        (0..3).all(|axis| (f64::from(label.direction[axis]) - icrs[axis]).abs() <= 1e-7)
    }

    fn sirius_label(sky: &Sky) -> render::LabelInstance {
        let mut labels = sky.draw.labels.iter();
        let Some(label) = labels.find(|label| points_at(label, sirius(sky))) else {
            panic!("Sirius has no label in {:?}", sky.draw.labels);
        };
        *label
    }

    #[test]
    fn labels_name_the_brightest_objects() {
        let (mut sky, _) = labelled_sky();
        assert_eq!(sky.label_text(9), Some(LabelText::Name("Sirius")));
        assert_eq!(sky.label_text(0), Some(LabelText::Body(astro::Body::Sun)));
        assert_eq!(sky.label_text(12), None);
        assert_eq!(sky.add_label(12, 60, 20), None);
        let label = sirius_label(&sky);
        let expected_px = [5.5719 / 2.0 * 2.625, -10.0];
        assert_near(label.offset_px.map(f64::from), expected_px, 1e-3);
        assert_near(label.size_px.map(f64::from), [60.0, 20.0], 1e-9);
        assert!(
            sky.label_requests().is_empty(),
            "{:?}",
            sky.label_requests()
        );
    }

    #[test]
    fn labels_move_with_their_objects() {
        let (mut sky, now_ns) = labelled_sky();
        let before = sirius_label(&sky);
        let sirius_px = |sky: &Sky| {
            let Some(px) = sky.scene.screen_px(&sky.camera, sirius(sky)) else {
                panic!("Sirius is not on screen");
            };
            px
        };
        let before_px = sirius_px(&sky);
        let dragged_px = [before_px[0] + 150.0, before_px[1]];
        drag(&mut sky, before_px, dragged_px);
        assert!(draw_at(&mut sky, now_ns + FRAME_NS));
        assert_near(sirius_px(&sky), dragged_px, 0.05);
        assert_near(
            sirius_label(&sky).offset_px.map(f64::from),
            before.offset_px.map(f64::from),
            1e-9,
        );
    }

    #[test]
    fn below_horizon_and_off_screen_objects_get_no_label() {
        let (mut sky, now_ns) = labelled_sky();
        assert!(!sky.draw.labels.is_empty());
        sky.camera.altitude_rad = -FRAC_PI_2;
        sky.dirty = true;
        assert!(draw_at(&mut sky, now_ns + FRAME_NS));
        assert!(sky.draw.labels.is_empty(), "{:?}", sky.draw.labels);
        assert!(
            sky.label_requests().is_empty(),
            "{:?}",
            sky.label_requests()
        );
        let Some(sun) = sky.scene.places[0] else {
            panic!("the Sun has no place");
        };
        assert!(sky.add_label(0, 60, 20).is_some());
        sky.camera.azimuth_rad = azimuth_rad(rotate(sky.scene.horizontal_from_icrs, sun.direction));
        sky.camera.altitude_rad = 0.0;
        sky.dirty = true;
        assert!(draw_at(&mut sky, now_ns + 2 * FRAME_NS));
        let horizontal = rotate(sky.scene.horizontal_from_icrs, sun.direction);
        let Some(sun_px) = sky.camera.project(horizontal) else {
            panic!("the Sun did not project");
        };
        assert!(
            horizontal[2] < 0.0
                && (0.0..=1080.0).contains(&sun_px[0])
                && (0.0..=2400.0).contains(&sun_px[1]),
            "the Sun is at {horizontal:?}, {sun_px:?}"
        );
        let sun_direction = sun.direction.map(to_f32);
        assert!(
            sky.draw.labels.iter().all(|label| (0..3)
                .any(|axis| (label.direction[axis] - sun_direction[axis]).abs() > 1e-6)),
            "{:?}",
            sky.draw.labels
        );
        assert!(
            !sky.label_requests().contains(&0),
            "{:?}",
            sky.label_requests()
        );
    }

    #[test]
    fn rejected_labels_are_not_requested_again() {
        let mut sky = sky_at_the_tap();
        assert!(
            sky.label_requests().contains(&9),
            "{:?}",
            sky.label_requests()
        );
        assert_eq!(sky.add_label(9, render::ATLAS_SIZE_PX + 1, 20), None);
        let Some(deadline_ns) = sky.next_frame_ns() else {
            panic!("no deadline");
        };
        assert!(draw_at(&mut sky, deadline_ns));
        assert!(
            !sky.label_requests().contains(&9) && !sky.label_requests().is_empty(),
            "{:?}",
            sky.label_requests()
        );
        sky.clear_labels();
        assert!(draw_at(&mut sky, deadline_ns + FRAME_NS));
        assert!(
            !sky.label_requests().contains(&9) && !sky.label_requests().is_empty(),
            "{:?}",
            sky.label_requests()
        );
    }

    #[test]
    fn a_full_label_list_requests_no_more() {
        let mut sky = dark_deep_sky();
        sky.core.named_stars.clear();
        sky.core.constellations.label_directions.clear();
        let Some(cluster) = sky.core.deep_sky.object(0) else {
            panic!("no cluster");
        };
        sky.core.deep_sky.directions.clear();
        sky.labels.forget_held();
        for row in 0_u8..12 {
            for column in 0_u8..7 {
                let pixel = [
                    40.0 + 140.0 * f64::from(column),
                    200.0 + 80.0 * f64::from(row),
                ];
                let Some(horizontal) = sky.camera.unproject(pixel) else {
                    panic!("{pixel:?} did not unproject");
                };
                let icrs = rotate_back(&sky.scene.horizontal_from_icrs, horizontal);
                let object = skydata::DeepSkyObject {
                    major_rad: None,
                    display_mag: 0.01 * f64::from(row * 7 + column),
                    ..cluster
                };
                sky.core.deep_sky.directions.push(icrs.map(to_f32));
                sky.core.deep_sky.edited.push((object, "Object"));
            }
        }
        let mut now_ns = TAP_NS;
        for _ in 0..20 {
            now_ns += FRAME_NS;
            sky.dirty = true;
            assert!(draw_at(&mut sky, now_ns));
            let requests = sky.label_requests().to_vec();
            if requests.is_empty() {
                break;
            }
            for id in requests {
                assert!(sky.add_label(id, 60, 20).is_some(), "{id} was refused");
            }
        }
        let count = sky.draw.labels.len();
        assert!((45..=labels::MAX_OBJECT_LABELS).contains(&count), "{count}");
        assert!(
            sky.label_requests().is_empty(),
            "{:?}",
            sky.label_requests()
        );
    }

    const ORION: u32 = 14;

    fn sky_with_grid(grid: Command) -> Sky {
        let mut sky = phone();
        sky.handle(grid);
        assert!(draw_at(&mut sky, TAP_NS));
        sky
    }

    fn arc_px(sky: &Sky, along: [f64; 3], refracted: bool) -> Option<[f64; 2]> {
        let horizontal = rotate_back(&sky.camera.view_from_horizontal(), along);
        sky.camera.project(if refracted {
            crate::scene::apparent_horizontal(horizontal)
        } else {
            horizontal
        })
    }

    fn arc_parts(arc: &render::ArcInstance) -> [[f64; 3]; 3] {
        [arc.centre, arc.cosine, arc.sine].map(|part| part.map(f64::from))
    }

    fn is_parallel(arc: &render::ArcInstance) -> bool {
        arc.centre.iter().any(|part| part.abs() > 0.0)
    }

    #[test]
    fn grids_start_off() {
        assert_eq!(sky_at_the_tap().draw.arcs, []);
    }

    #[test]
    fn the_horizon_line_meets_the_ground() {
        let sky = sky_with_grid(Command::SetLayer {
            layer: Layer::AzimuthalGrid,
            on: true,
            animated: false,
        });
        let brightest =
            |a: &&render::ArcInstance, b: &&render::ArcInstance| a.alpha.total_cmp(&b.alpha);
        let Some(horizon) = sky.draw.arcs.iter().max_by(brightest) else {
            panic!("no lines");
        };
        let [centre, cosine, sine] = arc_parts(horizon);
        for step in -4..=4 {
            let aside_rad = f64::from(step) * 0.1;
            let (sin, cos) = aside_rad.sin_cos();
            let along = [0, 1, 2].map(|axis| centre[axis] + cos * cosine[axis] + sin * sine[axis]);
            let azimuth_rad = sky.camera.azimuth_rad + aside_rad;
            let (sin, cos) = azimuth_rad.sin_cos();
            let expected = sky.camera.project([cos, -sin, 0.0]);
            let Some((actual, expected)) = arc_px(&sky, along, horizon.refracted).zip(expected)
            else {
                panic!("{azimuth_rad} is not in view");
            };
            assert_near(actual, expected, 1.0);
        }
    }

    #[test]
    fn sirius_sits_on_its_coordinates() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::EquatorialGrid,
            on: true,
            animated: false,
        });
        sky.core.edited_stars.insert(0, sirius_in_the_catalogue());
        sky.dirty = true;
        assert!(draw_at(&mut sky, TAP_NS));
        let arcs = &sky.draw.arcs;
        let Some(meridian) = arcs.iter().find(|arc| !is_parallel(arc) && arc.alpha < 0.2) else {
            panic!("no hour lines");
        };
        let Some(parallel) = arcs.iter().find(|arc| is_parallel(arc)) else {
            panic!("no declination lines");
        };
        let pole = arc_parts(meridian)[2];
        let grid = grids::shown(&sky.scene, &sky.camera).next();
        let Some([x, y, _]) = grid.map(|grid| grid.from_horizontal) else {
            panic!("no grid");
        };
        let to_view = sky.camera.view_from_horizontal();
        let [x, y] = [x, y].map(|axis| astro::rotate(to_view, axis));
        let (sin_ra, cos_ra) = 101.592_057_f64.to_radians().sin_cos();
        let (sin_dec, cos_dec) = (-16.753_010_f64).to_radians().sin_cos();
        let along = [0, 1, 2]
            .map(|axis| sin_dec * pole[axis] + cos_dec * (cos_ra * x[axis] + sin_ra * y[axis]));
        let shown = sky.scene.screen_px(&sky.camera, sirius(&sky));
        let Some((grid, star)) = arc_px(&sky, along, parallel.refracted).zip(shown) else {
            panic!("Sirius is not in view");
        };
        let px_per_deg = sky.camera.fastest_px_per_rad().unwrap_or(0.0).to_radians();
        assert_near(grid, star, 0.01 * px_per_deg);
    }

    fn sirius_in_the_catalogue() -> skydata::Star {
        skydata::Star {
            ra_rad: 101.287_155_33_f64.to_radians(),
            dec_rad: (-16.716_115_86_f64).to_radians(),
            pm_ra_cosdec_mas_per_yr: -546.01,
            pm_dec_mas_per_yr: -1_223.07,
            v_mag: -1.46,
            b_v_mag: None,
        }
    }

    #[test]
    fn grids_pass_the_zenith_and_poles() {
        for (latitude_deg, altitude_deg) in [
            (0.0, 0.0),
            (0.0, 89.0),
            (45.0, 90.0),
            (45.0, -90.0),
            (89.9, 89.9),
            (89.0, 88.7),
            (-90.0, 90.0),
        ] {
            for fov_deg in [180.0_f64, 90.0, 20.0, 1.0, 0.1, 1.0 / 60.0] {
                let mut sky = sky_with_grid(Command::SetLayer {
                    layer: Layer::EquatorialGrid,
                    on: true,
                    animated: false,
                });
                sky.handle(Command::SetLayer {
                    layer: Layer::AzimuthalGrid,
                    on: true,
                    animated: false,
                });
                sky.observer = observer_at(latitude_deg, 0.0);
                sky.camera.azimuth_rad = 0.0;
                sky.camera.altitude_rad = f64::to_radians(altitude_deg);
                sky.camera.fov_rad = fov_deg.to_radians();
                assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
                let arcs = &sky.draw.arcs;
                let at = format!("{latitude_deg}° {altitude_deg}° {fov_deg}°: {}", arcs.len());
                assert!((2..render::MAX_ARCS).contains(&arcs.len()), "{at}");
                for arc in arcs {
                    let parts = [arc.centre, arc.cosine, arc.sine];
                    let numbers = parts.iter().flatten().chain([
                        &arc.half_span_rad,
                        &arc.dashes_per_rad,
                        &arc.first_dash,
                    ]);
                    assert!(numbers.copied().all(f32::is_finite), "{at}");
                    assert!(arc.half_span_rad > 0.0, "{at}");
                }
            }
        }
    }

    #[test]
    fn zooming_adds_lines() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::AzimuthalGrid,
            on: true,
            animated: false,
        });
        sky.camera.altitude_rad = 0.6;
        for fov_deg in [90.0_f64, 45.0, 30.0, 12.0, 5.0, 3.0, 1.0, 0.45] {
            sky.camera.fov_rad = fov_deg.to_radians();
            for grid in grids::shown(&sky.scene, &sky.camera) {
                let lines = fov_deg * 60.0 / f64::from(grid.parallel_step);
                assert!((4.0..=10.0).contains(&lines), "{lines} at {fov_deg}°");
            }
        }
    }

    fn answer_marks(sky: &mut Sky, mut now_ns: u64) {
        for _ in 0..40 {
            let requests = sky.label_requests().to_vec();
            if requests.is_empty() {
                return;
            }
            for id in requests {
                assert!(sky.add_label(id, 60, 40).is_some());
            }
            now_ns += FRAME_NS;
            assert!(draw_at(sky, now_ns));
        }
        panic!("still asking for {:?}", sky.label_requests());
    }

    fn marks(sky: &Sky) -> Vec<(crate::GridMark, i32, [f64; 2])> {
        let mut found = Vec::new();
        for label in &sky.draw.labels {
            let corner_px = sky.scene.drawn_horizontal(label.direction.map(f64::from));
            let Some(px) = sky.camera.project(corner_px) else {
                panic!("{label:?} is behind the viewer");
            };
            let px = [0, 1].map(|axis| {
                px[axis] + f64::from(label.offset_px[axis]) + f64::from(label.size_px[axis]) / 2.0
            });
            let id = (0..=u32::MAX >> 14).map(|low| (1 << 31) + low).find(|&id| {
                sky.labels.rect(id).is_some_and(|rect| {
                    let [x_px, y_px] = label.atlas_px.map(f64::from);
                    (f64::from(rect.x_px) - x_px).abs() < 0.5
                        && (f64::from(rect.y_px) - y_px).abs() < 0.5
                })
            });
            if let Some((mark, arcmin)) = id.and_then(grids::mark) {
                found.push((mark, arcmin, px));
            }
        }
        found
    }

    #[test]
    fn grid_labels_stay_on_their_edges() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::AzimuthalGrid,
            on: true,
            animated: false,
        });
        sky.handle(Command::SetLayer {
            layer: Layer::EquatorialGrid,
            on: true,
            animated: false,
        });
        sky.handle(Command::SetLayer {
            layer: Layer::Names,
            on: false,
            animated: false,
        });
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        answer_marks(&mut sky, TAP_NS + FRAME_NS);
        let found = marks(&sky);
        let of = |kind| found.iter().filter(move |&&(mark, ..)| mark == kind);
        for &(_, arcmin, [x_px, y_px]) in of(crate::GridMark::Height) {
            assert_near([x_px, 0.0], [14.0 * 2.625 + 30.0, 0.0], 1.0);
            let Some(horizontal) = sky.camera.unproject([30.0 * 2.625, y_px]) else {
                panic!("{y_px} is not in view");
            };
            let height_arcmin = horizontal[2].asin().to_degrees() * 60.0;
            assert!(
                (height_arcmin - f64::from(arcmin)).abs() < 5.0,
                "{arcmin} {height_arcmin}"
            );
        }
        assert!(of(crate::GridMark::Height).count() > 3, "{found:?}");
        for &(.., [x_px, _]) in of(crate::GridMark::Declination) {
            assert_near([x_px, 0.0], [1080.0 - 14.0 * 2.625 - 30.0, 0.0], 1.0);
        }
        assert!(of(crate::GridMark::Declination).count() > 2, "{found:?}");
        for &(.., [_, y_px]) in of(crate::GridMark::Hour) {
            assert_near([0.0, y_px], [0.0, 54.0 * 2.625 + 20.0], 1.0);
        }
        assert!(of(crate::GridMark::Hour).count() > 1, "{found:?}");
        let south = of(crate::GridMark::Azimuth).find(|&&(_, arcmin, _)| arcmin == 180 * 60);
        let expected = sky.camera.project([-1.0, 0.0, 0.0]);
        let Some((&(.., at), [x_px, y_px])) = south.zip(expected) else {
            panic!("no south in {found:?}");
        };
        assert_near(at, [x_px, y_px + 20.0], 1.0);
    }

    #[test]
    fn compass_letters_win_over_numbers() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::AzimuthalGrid,
            on: true,
            animated: false,
        });
        sky.handle(Command::SetLayer {
            layer: Layer::Names,
            on: false,
            animated: false,
        });
        for start in [2.0_f64, 2.6, 3.1, 3.7, 4.4, 0.0] {
            sky.camera.azimuth_rad = start;
            sky.camera.fov_rad = f64::to_radians(58.0);
            sky.dirty = true;
            assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
            for _ in 0..40 {
                for id in sky.label_requests().to_vec() {
                    assert!(sky.add_label(id, 160, 40).is_some());
                }
                sky.dirty = true;
                assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
            }
            let found = marks(&sky);
            for turn in 0..8 {
                let (sin, cos) = (f64::from(turn) * PI / 4.0).sin_cos();
                let inside = sky.camera.project([cos, -sin, 0.0]).is_some_and(|px| {
                    (150.0..930.0).contains(&px[0]) && (200.0..2200.0).contains(&px[1])
                });
                let is_letter = |&&(mark, arcmin, _): &&(crate::GridMark, i32, [f64; 2])| {
                    mark == crate::GridMark::Azimuth && arcmin == turn * 2_700
                };
                assert!(
                    !inside || found.iter().any(|mark| is_letter(&mark)),
                    "{turn} {found:?}"
                );
            }
        }
    }

    #[test]
    fn compass_marks_stay_while_the_horizon_leaves() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::AzimuthalGrid,
            on: true,
            animated: false,
        });
        sky.handle(Command::SetLayer {
            layer: Layer::Names,
            on: false,
            animated: false,
        });
        sky.camera.fov_rad = f64::to_radians(45.0);
        for tenth in 300..500 {
            sky.camera.altitude_rad = f64::to_radians(f64::from(tenth) / 10.0);
            sky.dirty = true;
            assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
            answer_marks(&mut sky, TAP_NS + FRAME_NS);
            let shown = marks(&sky);
            assert!(
                shown
                    .iter()
                    .any(|&(mark, ..)| mark == crate::GridMark::Azimuth),
                "{tenth}"
            );
        }
    }

    #[test]
    fn the_horizon_keeps_its_zero() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::AzimuthalGrid,
            on: true,
            animated: false,
        });
        sky.handle(Command::SetLayer {
            layer: Layer::Names,
            on: false,
            animated: false,
        });
        for altitude_deg in [-20.0, -5.0, 5.0, 10.0, 20.0] {
            sky.camera.altitude_rad = f64::to_radians(altitude_deg);
            sky.dirty = true;
            assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
            answer_marks(&mut sky, TAP_NS + FRAME_NS);
            let zero = |&(mark, arcmin, _): &_| mark == crate::GridMark::Height && arcmin == 0;
            assert!(marks(&sky).iter().any(zero), "{altitude_deg}");
        }
    }

    #[test]
    fn a_grid_on_its_side_keeps_its_labels() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::EquatorialGrid,
            on: true,
            animated: false,
        });
        sky.handle(Command::SetLayer {
            layer: Layer::Names,
            on: false,
            animated: false,
        });
        sky.observer = observer_at(0.0, 0.0);
        sky.camera.azimuth_rad = FRAC_PI_2;
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        answer_marks(&mut sky, TAP_NS + FRAME_NS);
        let found = marks(&sky);
        for kind in [crate::GridMark::Hour, crate::GridMark::Declination] {
            assert!(
                found.iter().filter(|&&(mark, ..)| mark == kind).count() > 1,
                "{found:?}"
            );
        }
    }

    #[test]
    fn grid_labels_give_way_to_names() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::AzimuthalGrid,
            on: true,
            animated: false,
        });
        sky.handle(Command::SetLayer {
            layer: Layer::Names,
            on: false,
            animated: false,
        });
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        answer_marks(&mut sky, TAP_NS + FRAME_NS);
        let shown = marks(&sky);
        let above = shown.iter().find(|&&(_, arcmin, _)| arcmin == 1_800);
        let Some(&(mark, arcmin, px)) = above else {
            panic!("no labels");
        };
        sky.core.constellations.label_directions[1] = icrs_at(&sky, px);
        sky.handle(Command::SelectObject { id: ORION });
        assert!(draw_at(&mut sky, TAP_NS + 30 * FRAME_NS));
        answer_marks(&mut sky, TAP_NS + 30 * FRAME_NS);
        let left = marks(&sky);
        assert!(
            !left
                .iter()
                .any(|&(other, value, _)| other == mark && value == arcmin),
            "{left:?}"
        );
        assert_eq!(name_labels(&sky).len(), 1);
    }

    #[test]
    fn labels_move_above_an_open_sheet() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::AzimuthalGrid,
            on: true,
            animated: false,
        });
        sky.handle(Command::SetLayer {
            layer: Layer::Names,
            on: false,
            animated: false,
        });
        sky.camera.altitude_rad = 1.0;
        sky.camera.fov_rad = 0.7;
        let sheet = render::LensInstance {
            rect_px: [0.0, 1500.0, 1080.0, 900.0],
            ..panel_from(0.0)
        };
        for (glass, lowest_px) in [(vec![], 2400.0), (vec![sheet], 1500.0)] {
            sky.set_glass(glass, false);
            sky.dirty = true;
            assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
            answer_marks(&mut sky, TAP_NS + FRAME_NS);
            let found = marks(&sky);
            let azimuths = found
                .iter()
                .filter(|&&(mark, ..)| mark == crate::GridMark::Azimuth);
            assert!(azimuths.clone().count() > 1, "{found:?}");
            for &(.., [_, y_px]) in azimuths {
                assert_near([0.0, y_px], [0.0, lowest_px - 44.0 * 2.625 - 20.0], 1.0);
            }
        }
    }

    #[test]
    fn dashes_do_not_crawl() {
        let mut sky = sky_with_grid(Command::SetLayer {
            layer: Layer::EquatorialGrid,
            on: true,
            animated: false,
        });
        let height = |arc: &render::ArcInstance| {
            let [centre, cosine, _] = arc_parts(arc);
            (
                astro::dot(centre, centre).sqrt(),
                astro::dot(cosine, cosine).sqrt(),
            )
        };
        let before = sky.draw.arcs.clone();
        let to_old_view = sky.camera.view_from_horizontal();
        sky.camera.azimuth_rad += 0.02;
        sky.dirty = true;
        assert!(draw_at(&mut sky, TAP_NS));
        let to_view = sky.camera.view_from_horizontal();
        let mut kept = 0;
        for arc in sky.draw.arcs.iter().filter(|arc| is_parallel(arc)) {
            for old in before.iter().filter(|arc| is_parallel(arc)) {
                let ((a, b), (c, d)) = (height(arc), height(old));
                if (a - c).abs() < 1e-6 && (b - d).abs() < 1e-6 {
                    let per_rad = f64::from(arc.dashes_per_rad);
                    assert!((arc.dashes_per_rad - old.dashes_per_rad).abs() < 1e-6);
                    let [_, now_x, _] = arc_parts(arc).map(|part| rotate_back(&to_view, part));
                    let [_, x, y] = arc_parts(old).map(|part| rotate_back(&to_old_view, part));
                    let turned_rad = astro::dot(now_x, y).atan2(astro::dot(now_x, x));
                    let crept = f64::from(arc.first_dash - old.first_dash) - turned_rad * per_rad;
                    assert!((crept - crept.round()).abs() < 1e-3, "{crept}");
                    let turns = (per_rad * TAU).log2();
                    assert!((turns - turns.round()).abs() < 1e-5, "{turns}");
                    kept += 1;
                }
            }
        }
        assert!(kept > 5, "{kept}");
    }

    fn icrs_at(sky: &Sky, px: [f64; 2]) -> [f64; 3] {
        let Some(horizontal) = sky.camera.unproject(px) else {
            panic!("{px:?} did not unproject");
        };
        rotate_back(&sky.scene.horizontal_from_icrs, horizontal)
    }

    fn sky_with_orion_in_the_middle(mut sky: Sky, now_ns: u64) -> Sky {
        sky.core.constellations.label_directions[1] = icrs_at(&sky, [540.0, 1200.0]);
        assert!(sky.add_label(ORION, 60, 20).is_some());
        assert!(draw_at(&mut sky, now_ns));
        sky
    }

    fn name_labels(sky: &Sky) -> Vec<render::LabelInstance> {
        let names = &sky.core.constellations.label_directions;
        let labels = sky.draw.labels.iter();
        labels
            .filter(|label| (label.offset_px[0] + label.size_px[0] / 2.0).abs() <= 1e-3)
            .filter(|label| names.iter().any(|&name| points_at(label, name)))
            .copied()
            .collect()
    }

    #[test]
    fn constellation_names_are_centred() {
        let sky = sky_with_orion_in_the_middle(sky_at_the_tap(), TAP_NS);
        let [orion] = name_labels(&sky)[..] else {
            panic!("{:?}", sky.draw.labels);
        };
        assert_near(orion.offset_px.map(f64::from), [-30.0, -10.0], 1e-6);
        assert_near(orion.size_px.map(f64::from), [60.0, 20.0], 1e-6);
        let expected = sky.core.constellations.label_directions[1].map(to_f32);
        assert_eq!(orion.direction, expected);
    }

    #[test]
    fn a_blocked_name_moves_aside_within_its_boundary() {
        let (mut sky, now_ns) = labelled_sky();
        let objects = sky.draw.labels.len() - name_labels(&sky).len();
        sky.core.constellations.label_directions = vec![sirius(&sky); 2];
        assert_eq!(sky.core.constellations.at(sirius(&sky)), Some(1));
        assert!(sky.add_label(ORION - 1, 60, 20).is_some());
        assert!(sky.add_label(ORION, 60, 20).is_some());
        let mut tops_px = |boundary_dec_arcmin| {
            sky.core.constellations.rows[0].dec_arcmin = boundary_dec_arcmin;
            sky.dirty = true;
            assert!(draw_at(&mut sky, now_ns + FRAME_NS));
            assert!(sirius_label(&sky).offset_px[0] > 0.0);
            assert_eq!(sky.draw.labels.len() - name_labels(&sky).len(), objects);
            let labels = name_labels(&sky).into_iter();
            labels.map(|label| label.offset_px[1]).collect::<Vec<_>>()
        };
        let [orion_px] = tops_px(0)[..] else {
            panic!("not one name with its boundary far away");
        };
        assert!((orion_px - 12.0).abs() <= 1e-4, "{orion_px}");
        let [bootes_px] = tops_px(-5_400)[..] else {
            panic!("not one name when Boötes holds the whole sky");
        };
        assert!((bootes_px - 12.0).abs() <= 1e-4, "{bootes_px}");
    }

    #[test]
    fn names_hide_when_zoomed_in_or_switched_off() {
        let mut sky = sky_with_orion_in_the_middle(sky_at_the_tap(), TAP_NS);
        for (fov_deg, shown) in [(14.0_f64, 0), (16.0, 1), (90.0, 1)] {
            sky.camera.fov_rad = fov_deg.to_radians();
            sky.dirty = true;
            assert!(draw_at(&mut sky, TAP_NS));
            assert_eq!(name_labels(&sky).len(), shown, "{fov_deg}");
        }
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Constellations,
                on: false,
                animated: false,
            },
        );
        assert_eq!(name_labels(&sky), []);
        assert!(!sky.label_requests().contains(&13));
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Constellations,
                on: true,
                animated: false,
            },
        );
        assert_eq!(name_labels(&sky).len(), 1);
    }

    fn side_px(sky: &Sky) -> [f32; 2] {
        sirius_label(sky).offset_px
    }

    fn line_beside_sirius(sky: &Sky, from: [f64; 2], to: [f64; 2]) -> render::LineInstance {
        let Some([x, y]) = sky.scene.screen_px(&sky.camera, sirius(sky)) else {
            panic!("Sirius is not on screen");
        };
        let [from, to] = [from, to].map(|[dx, dy]| icrs_at(sky, [x + dx, y + dy]).map(to_f32));
        render::LineInstance {
            from,
            from_motion_rad_per_year: [0.0; 3],
            to,
            to_motion_rad_per_year: [0.0; 3],
            constellation: 0,
        }
    }

    fn choose_sides_again(sky: &mut Sky, now_ns: u64) {
        for on in [false, true] {
            sky.handle(Command::SetLayer {
                layer: Layer::Names,
                on,
                animated: false,
            });
            assert!(draw_at(sky, now_ns));
        }
    }

    #[test]
    fn a_name_avoids_lines() {
        let (mut sky, now_ns) = labelled_sky();
        assert!(side_px(&sky)[0] > 0.0);
        let right = line_beside_sirius(&sky, [40.0, -300.0], [40.0, 300.0]);
        let left = line_beside_sirius(&sky, [-40.0, -300.0], [-40.0, 300.0]);
        let below = line_beside_sirius(&sky, [-300.0, 16.0], [300.0, 16.0]);
        for (lines, expected) in [
            (vec![right], [-1.0, 0.0]),
            (vec![right, left], [0.0, 1.0]),
            (vec![right, left, below], [0.0, -1.0]),
        ] {
            sky.core.lines = lines;
            choose_sides_again(&mut sky, now_ns);
            let [dx, dy] = [side_px(&sky)[0] + 30.0, side_px(&sky)[1] + 10.0];
            let side = [dx, dy].map(|off_px| {
                if off_px.abs() < 1.0 {
                    0.0
                } else {
                    off_px.signum()
                }
            });
            assert_eq!(side, expected, "{:?}", side_px(&sky));
        }
    }

    #[test]
    fn a_name_keeps_its_side() {
        let (mut sky, now_ns) = labelled_sky();
        sky.core.lines = vec![line_beside_sirius(&sky, [40.0, -300.0], [40.0, 300.0])];
        sky.handle(Command::DragStart {
            x_px: 540.0,
            y_px: 1200.0,
        });
        for step in 1..=60_u32 {
            sky.handle(Command::DragTo {
                x_px: 540.0 + f64::from(step),
                y_px: 1200.0,
            });
            assert!(draw_at(&mut sky, now_ns + u64::from(step) * FRAME_NS));
            assert!(side_px(&sky)[0] > 0.0, "moved at step {step}");
        }
    }

    #[test]
    fn no_name_is_cut_off_by_the_screen() {
        for width_px in [400, 100] {
            let (mut sky, now_ns) = labelled_sky();
            let Some([x_px, _]) = sky.scene.screen_px(&sky.camera, sirius(&sky)) else {
                panic!("Sirius is not on screen");
            };
            assert!(sky.add_label(9, width_px, 20).is_some());
            sky.handle(Command::DragStart { x_px, y_px: 1200.0 });
            let mut seen = [false; 2];
            for step in 0..=50_u32 {
                let to_px = 1070.0 - 20.0 * f64::from(step);
                sky.handle(Command::DragTo {
                    x_px: to_px,
                    y_px: 1200.0,
                });
                assert!(draw_at(&mut sky, now_ns + u64::from(step + 1) * FRAME_NS));
                let at_px = sky.scene.screen_px(&sky.camera, sirius(&sky));
                let mut labels = sky.draw.labels.iter();
                let label = labels.find(|label| points_at(label, sirius(&sky)));
                let Some((label, at_px)) = label.zip(at_px) else {
                    continue;
                };
                let left_px = at_px[0] + f64::from(label.offset_px[0]);
                assert!(
                    left_px >= 0.0 && left_px + f64::from(width_px) <= 1080.0,
                    "{left_px}"
                );
                seen[usize::from(label.offset_px[0] > 0.0)] = true;
            }
            assert_eq!(seen, [true; 2], "{width_px}");
        }
    }

    fn panel_from(left_px: f32) -> render::LensInstance {
        render::LensInstance {
            rect_px: [left_px, 0.0, 900.0, 2400.0],
            radius_px: 99.0,
            edge_dp: 26.0,
            alpha: 1.0,
            kind: render::LensKind::Panel,
        }
    }

    fn beside_a_panel(gap_dp: f32) -> (render::LabelInstance, bool) {
        let (mut sky, now_ns) = labelled_sky();
        let Some([x_px, _]) = sky.scene.screen_px(&sky.camera, sirius(&sky)) else {
            panic!("Sirius is not on screen");
        };
        let right_px = to_f32(x_px) + side_px(&sky)[0] + 60.0;
        sky.set_glass(vec![panel_from(right_px + gap_dp * 2.625)], false);
        assert!(draw_at(&mut sky, now_ns + FRAME_NS));
        let label = sirius_label(&sky);
        (label, label.offset_px[0] > 0.0)
    }

    #[test]
    fn names_fade_before_glass() {
        let alphas = [20.0, 14.0, 7.0].map(|gap_dp| beside_a_panel(gap_dp).0.alpha);
        let [far, near, nearer] = alphas;
        assert!((far - near).abs() <= 1e-4, "{alphas:?}");
        assert!((nearer / far - 0.5).abs() <= 1e-3, "{alphas:?}");
    }

    #[test]
    fn no_name_is_behind_a_panel() {
        for gap_dp in [-1.0, -10.0] {
            let (label, right) = beside_a_panel(gap_dp);
            assert!(!right && label.alpha > 0.8, "{gap_dp}: {label:?}");
        }
    }

    #[test]
    fn a_new_name_takes_a_side_it_is_fully_seen_on() {
        let (mut sky, now_ns) = labelled_sky();
        let Some([x_px, _]) = sky.scene.screen_px(&sky.camera, sirius(&sky)) else {
            panic!("Sirius is not on screen");
        };
        let panel = panel_from(to_f32(x_px) + side_px(&sky)[0] + 62.0);
        sky.set_glass(vec![panel], false);
        choose_sides_again(&mut sky, now_ns);
        assert!(sirius_label(&sky).alpha > 0.8, "{:?}", sirius_label(&sky));
    }

    #[test]
    fn names_leave_lines_that_are_switched_on() {
        let (mut sky, now_ns) = labelled_sky();
        sky.core.lines = vec![line_beside_sirius(&sky, [40.0, -300.0], [40.0, 300.0])];
        for (on, right) in [(false, true), (true, false)] {
            sky.handle(Command::SetLayer {
                layer: Layer::Constellations,
                on,
                animated: false,
            });
            assert!(draw_at(&mut sky, now_ns));
            assert_eq!(side_px(&sky)[0] > 0.0, right, "{on}");
        }
    }

    #[test]
    fn a_name_avoids_a_line_between_unseen_stars() {
        let (mut sky, now_ns) = labelled_sky();
        sky.core.lines = vec![line_beside_sirius(&sky, [40.0, -9000.0], [40.0, 9000.0])];
        choose_sides_again(&mut sky, now_ns);
        assert!(side_px(&sky)[0] < 0.0);
    }

    #[test]
    fn names_too_large_for_the_atlas_are_not_asked_for_again() {
        let mut sky = sky_at_the_tap();
        for step in 1..=20 {
            let requests = sky.label_requests().to_vec();
            for id in requests {
                let _ = sky.add_label(id, 1000, 1000);
            }
            sky.dirty = true;
            assert!(draw_at(&mut sky, TAP_NS + step * FRAME_NS));
        }
        assert_eq!(sky.label_requests(), []);
    }

    #[test]
    fn brighter_names_are_stronger() {
        let (mut sky, now_ns) = labelled_sky();
        assert_eq!(sky.label_style(0), Some(LabelStyle::Planet));
        assert_eq!(sky.label_style(9), Some(LabelStyle::BrightStar));
        assert_eq!(sky.label_style(ORION), Some(LabelStyle::Constellation));
        assert_eq!(sky.label_style(u32::MAX), None);
        let quiet = sirius_label(&sky).alpha;
        assert!((0.8..0.9).contains(&quiet), "{quiet}");
        sky.handle(Command::SelectObject { id: 9 });
        assert!(draw_at(&mut sky, now_ns + FRAME_NS));
        assert!((sirius_label(&sky).alpha - 1.0).abs() <= f32::EPSILON);
    }

    #[test]
    fn constellation_names_are_light_blue() {
        let sky = sky_with_orion_in_the_middle(labelled_sky().0, TAP_NS);
        let light_blue = crate::labels::CONSTELLATION_INK_LINEAR.map(to_f32);
        assert_eq!(name_labels(&sky)[0].ink_linear, light_blue);
        assert_eq!(sirius_label(&sky).ink_linear, [1.0; 3]);
    }

    #[test]
    fn the_selected_figures_name_stands_out() {
        let mut sky = sky_with_orion_in_the_middle(sky_at_the_tap(), TAP_NS);
        let mut alpha_with = |id| {
            sky.handle(id);
            assert!(draw_at(&mut sky, TAP_NS));
            name_labels(&sky)[0].alpha
        };
        let quiet = alpha_with(Command::Deselect);
        let chosen = alpha_with(Command::SelectObject { id: ORION });
        let other = alpha_with(Command::SelectObject { id: ORION - 1 });
        assert!(other < quiet && quiet < chosen, "{other} {quiet} {chosen}");
    }

    #[test]
    fn deselecting_closes_the_selection() {
        let (mut sky, now_ns) = labelled_sky();
        sky.handle(Command::SelectObject { id: 9 });
        assert!(draw_at(&mut sky, now_ns));
        assert!(sky.selected().is_some() && ring(&sky).is_some());
        sky.handle(Command::Deselect);
        assert!(draw_at(&mut sky, now_ns));
        assert!(sky.selected().is_none() && ring(&sky).is_none());
    }

    fn set_names(sky: &mut Sky, now_ns: u64, on: bool) -> usize {
        sky.handle(Command::SetLayer {
            layer: Layer::Names,
            on,
            animated: false,
        });
        assert!(draw_at(sky, now_ns));
        sky.draw.labels.len()
    }

    #[test]
    fn names_switch_off_and_on() {
        let mut sky = sky_with_orion_in_the_middle(sky_at_the_tap(), TAP_NS);
        let shown = sky.draw.labels.len();
        assert!(shown > 0);
        assert_eq!(set_names(&mut sky, TAP_NS, false), 0);
        assert!(sky.label_requests().is_empty());
        assert_eq!(set_names(&mut sky, TAP_NS, true), shown);
    }

    #[test]
    fn the_selected_name_stays() {
        let (mut sky, now_ns) = labelled_sky();
        sky.handle(Command::SelectObject { id: 9 });
        assert_eq!(set_names(&mut sky, now_ns, false), 1);
        sirius_label(&sky);
        let mut sky = sky_with_orion_in_the_middle(sky_at_the_tap(), TAP_NS);
        sky.handle(Command::SelectObject { id: ORION });
        assert_eq!(set_names(&mut sky, TAP_NS, false), 1);
    }

    #[test]
    fn names_hide_by_day() {
        let (sky, now_ns) = sky_when(|sun_z, _| sun_z > 10.0_f64.to_radians().sin());
        let mut sky = sky_with_orion_in_the_middle(sky, now_ns);
        assert_eq!(name_labels(&sky), []);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Atmosphere,
                on: false,
                animated: false,
            },
        );
        assert_eq!(name_labels(&sky).len(), 1);
    }

    #[test]
    fn names_below_the_ground_are_hidden() {
        let mut sky = sky_at_the_tap();
        sky.camera.altitude_rad = -0.5;
        let mut sky = sky_with_orion_in_the_middle(sky, TAP_NS);
        assert_eq!(name_labels(&sky), []);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Ground,
                on: false,
                animated: false,
            },
        );
        assert_eq!(name_labels(&sky).len(), 1);
    }

    #[test]
    fn a_blocked_name_never_moves_onto_the_ground() {
        let mut sky = sky_at_the_tap();
        sky.camera.altitude_rad = 0.0;
        sky.core.named_stars.clear();
        sky.core.constellations.rows[0].dec_arcmin = -5_400;
        let above_px = [1190.0, 1191.0].map(|y_px| icrs_at(&sky, [540.0, y_px]));
        sky.core.constellations.label_directions = above_px.to_vec();
        for id in [ORION - 1, ORION] {
            assert!(sky.add_label(id, 60, 20).is_some());
        }
        assert!(draw_at(&mut sky, TAP_NS));
        let lowest_px = |sky: &Sky| {
            let labels = name_labels(sky).into_iter();
            labels
                .map(|label| label.offset_px[1])
                .fold(f32::NEG_INFINITY, f32::max)
        };
        assert_eq!(name_labels(&sky).len(), 2);
        assert!(lowest_px(&sky) < 0.0, "{}", lowest_px(&sky));
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Ground,
                on: false,
                animated: false,
            },
        );
        assert!(lowest_px(&sky) < 0.0, "{}", lowest_px(&sky));
        set_names(&mut sky, TAP_NS, false);
        set_names(&mut sky, TAP_NS, true);
        assert!(lowest_px(&sky) > 0.0, "{}", lowest_px(&sky));
    }

    #[test]
    fn label_ids_stay_apart() {
        let sky = phone();
        assert_eq!(sky.label_text(12), None);
        assert_eq!(sky.label_text(13), Some(LabelText::Constellation("Boötes")));
        assert_eq!(
            sky.label_text(ORION),
            Some(LabelText::Constellation("Orion"))
        );
        assert_eq!(sky.label_text(15), None);
        assert_eq!(sky.label_text(u32::MAX), None);
    }

    #[test]
    fn the_names_nearest_the_centre_are_drawn() {
        let mut sky = sky_at_the_tap();
        sky.core.named_stars.clear();
        let rows_px = (0_u8..40).map(|index| 2300.0 - 55.0 * f64::from(index));
        let directions: Vec<_> = rows_px.map(|y_px| icrs_at(&sky, [540.0, y_px])).collect();
        sky.handle(Command::SetLayer {
            layer: Layer::Ground,
            on: false,
            animated: false,
        });
        sky.core.constellations.names = vec!["Name".into(); 40];
        sky.core.constellations.label_directions = directions;
        for id in 13..53 {
            assert!(sky.add_label(id, 60, 20).is_some());
        }
        assert!(draw_at(&mut sky, TAP_NS));
        let furthest_px = |sky: &Sky| {
            name_labels(sky)
                .iter()
                .filter_map(|label| {
                    sky.scene
                        .screen_px(&sky.camera, label.direction.map(f64::from))
                })
                .map(|px| (px[1] - 1200.0).abs())
                .fold(0.0, f64::max)
        };
        assert_eq!(name_labels(&sky).len(), 24);
        assert!(furthest_px(&sky) < 700.0, "{}", furthest_px(&sky));
        assert!(sky.label_requests().iter().all(|&id| id < 13));
    }

    #[test]
    fn names_that_fill_the_atlas_never_push_labels_out_of_it() {
        let mut sky = sky_at_the_tap();
        sky.core.constellations.names = vec!["Name".into(); 40];
        sky.core.constellations.label_directions = (0_u8..40)
            .map(|index| icrs_at(&sky, [540.0, 100.0 + 25.0 * f64::from(index)]))
            .collect();
        let mut now_ns = TAP_NS;
        let mut answer = |sky: &mut Sky| {
            for _ in 0..40 {
                now_ns += FRAME_NS;
                sky.dirty = true;
                assert!(draw_at(sky, now_ns));
                let requests = sky.label_requests().to_vec();
                if requests.is_empty() {
                    return;
                }
                for id in requests {
                    let width_px = if id < 13 { 60 } else { 1030 };
                    let _ = sky.add_label(id, width_px, 135);
                }
            }
            panic!("still asking for {:?}", sky.label_requests());
        };
        answer(&mut sky);
        assert!(sirius_label(&sky).size_px[0] > 59.0);
        let names = name_labels(&sky).len();
        assert!(names > 0);
        sky.clear_labels();
        answer(&mut sky);
        assert_eq!(name_labels(&sky).len(), names);
    }

    #[test]
    fn requests_are_capped_per_frame() {
        let mut sky = Sky::new(
            golden_core(),
            1080,
            2400,
            2.625,
            wall_at(EQUATOR_NIGHT_NS),
            observer_at(0.0, 0.0),
        );
        sky.camera.altitude_rad = FRAC_PI_2;
        sky.camera.fov_rad = PI;
        assert!(draw_at(&mut sky, EQUATOR_NIGHT_NS));
        let up = |icrs| rotate(sky.scene.horizontal_from_icrs, icrs)[2] > 0.0;
        let bodies_up = sky
            .scene
            .places
            .iter()
            .flatten()
            .filter(|place| up(place.direction));
        assert_eq!(bodies_up.count(), 8, "{:?}", sky.scene.places);
        assert!(up(sirius(&sky)));
        assert_eq!(sky.label_requests().len(), 8, "{:?}", sky.label_requests());
    }

    #[test]
    fn labels_reuse_their_buffers() {
        let mut sky = sky_at_the_tap();
        add_deep_sky(&mut sky);
        sky.handle(Command::SetLayer {
            layer: Layer::Atmosphere,
            on: false,
            animated: false,
        });
        let pointers = |sky: &Sky| {
            [
                sky.draw.labels.as_ptr() as usize,
                sky.label_requests().as_ptr() as usize,
            ]
        };
        let before = pointers(&sky);
        let now_ns = answer_requests(&mut sky, TAP_NS);
        assert!(!sky.draw.labels.is_empty());
        for step in 1..=3 {
            drag(
                &mut sky,
                [540.0, 1200.0],
                [540.0 + 10.0 * step as f64, 1200.0],
            );
            assert!(draw_at(&mut sky, now_ns + step * FRAME_NS));
            assert_eq!(pointers(&sky), before);
        }
    }

    #[test]
    fn clear_labels_requests_them_again() {
        let (mut sky, now_ns) = labelled_sky();
        assert!(!sky.draw.labels.is_empty());
        sky.clear_labels();
        assert!(draw_at(&mut sky, now_ns + FRAME_NS));
        assert!(sky.draw.labels.is_empty(), "{:?}", sky.draw.labels);
        assert!(
            sky.label_requests().contains(&9),
            "{:?}",
            sky.label_requests()
        );
    }

    #[test]
    fn pause_freezes_the_sky_and_stops_ticks() {
        let mut sky = phone();
        sky.handle(Command::SetRate { rate: 0.0 });
        assert!(draw_at(&mut sky, 0));
        assert_eq!(sky.next_frame_ns(), None);
        let draws = (1..=60_000_000_000 / FRAME_NS)
            .filter(|index| draw_at(&mut sky, index * FRAME_NS))
            .count();
        assert_eq!(draws, 0);
    }

    #[test]
    fn fast_rate_shortens_ticks() {
        let mut sky = phone();
        sky.handle(Command::SetRate { rate: 3600.0 });
        assert!(draw_at(&mut sky, 0));
        let interval_s = deadline_after(&sky, 0);
        assert!(
            (interval_s - 5.2104 / 3600.0).abs() <= 1e-6,
            "{interval_s} s"
        );
    }

    fn sirius_after(sky: &mut Sky, now_ns: u64, wall_unix_ms: i64) -> [f64; 3] {
        assert!(sky.frame(now_ns, wall_unix_ms).is_some());
        sirius(sky)
    }

    #[test]
    fn stars_move_with_shown_time() {
        let mut sky = Sky::new(
            golden_core(),
            1080,
            2400,
            2.625,
            1_451_649_600_000,
            crate::DEFAULT_OBSERVER,
        );
        let from = sirius_after(&mut sky, 0, 1_451_649_600_000);
        sky.handle(Command::SetTime {
            unix_ms: 3_976_257_600_000,
            animated: false,
        });
        let to = sirius_after(&mut sky, FRAME_NS, 1_451_649_600_000);
        let cross = [
            from[1] * to[2] - from[2] * to[1],
            from[2] * to[0] - from[0] * to[2],
            from[0] * to[1] - from[1] * to[0],
        ];
        let sin = cross.iter().map(|c| c * c).sum::<f64>().sqrt();
        let cos = from.iter().zip(to).map(|(a, b)| a * b).sum::<f64>();
        let arcsec = sin.atan2(cos).to_degrees() * 3600.0;
        assert!((arcsec - 107.15).abs() <= 0.5, "moved {arcsec}″");
    }

    #[test]
    fn draw_list_carries_star_motion() {
        let mut sky = phone();
        let Some(draw) = sky.frame(0, 1_767_225_600_000) else {
            panic!("the first frame did not draw");
        };
        let years = f64::from(draw.star_motion.years);
        assert!((years - 10.000_002).abs() <= 1e-5, "{years} years");
    }

    #[test]
    fn selection_follows_shown_time() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
        sky.handle(Command::ShiftTime { by_ms: 21_600_000 });
        let now_ns = TAP_NS + FRAME_NS;
        assert!(draw_at(&mut sky, now_ns));
        let horizontal_from_icrs =
            astro::horizontal_from_icrs(utc(wall_at(now_ns) + 21_600_000), crate::DEFAULT_OBSERVER);
        let z = rotate(horizontal_from_icrs, sirius(&sky))[2];
        let selected = selected_star(&sky);
        let true_rad = z.asin();
        assert!(
            (selected.altitude_rad - (true_rad + astro::refraction_rad(true_rad))).abs() <= 1e-9,
            "{selected:?} against z {z}"
        );
    }

    fn altitude_rad(horizontal: [f64; 3]) -> f64 {
        horizontal[2].atan2(horizontal[0].hypot(horizontal[1]))
    }

    #[test]
    fn apparent_horizontal_lifts_by_refraction() {
        let (sin_alt, cos_alt) = 10.0_f64.to_radians().sin_cos();
        let horizontal = [cos_alt, 0.0, sin_alt];
        let apparent = apparent_horizontal(horizontal);
        let expected_rad = 10.0_f64.to_radians() + (5.409_609_f64 / 60.0).to_radians();
        assert!(
            (altitude_rad(apparent) - expected_rad).abs() <= 1e-9
                && (azimuth_rad(apparent) - azimuth_rad(horizontal)).abs() <= 1e-12
                && (apparent.iter().map(|c| c * c).sum::<f64>().sqrt() - 1.0).abs() <= 1e-12,
            "{apparent:?}"
        );
    }

    #[test]
    fn apparent_horizontal_is_finite_at_the_poles_of_the_sky() {
        for pole in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            let apparent = apparent_horizontal(pole);
            assert!(
                apparent
                    .iter()
                    .zip(pole)
                    .all(|(got, want)| (got - want).abs() <= 1e-12),
                "{pole:?} became {apparent:?}"
            );
        }
    }

    #[test]
    fn refraction_lifts_objects_near_the_horizon() {
        let sky = sky_at_the_tap();
        let (sin_h, cos_h) = (-0.3_f64).to_radians().sin_cos();
        let icrs = rotate_back(&sky.scene.horizontal_from_icrs, [-cos_h, 0.0, sin_h]);
        assert!(sky.scene.screen_px(&sky.camera, icrs).is_some());
        let lifted_rad = altitude_rad(apparent_horizontal(rotate(
            sky.scene.horizontal_from_icrs,
            icrs,
        )));
        let expected_rad = (-0.3_f64).to_radians() + astro::refraction_rad((-0.3_f64).to_radians());
        assert!(
            lifted_rad > 0.0 && (lifted_rad - expected_rad).abs() <= 1e-9,
            "{} deg",
            lifted_rad.to_degrees()
        );
    }

    fn sky_when(wanted: impl Fn(f64, f64) -> bool) -> (Sky, u64) {
        let mut sky = phone();
        for hour in 0..48 {
            let now_ns = hour * 3_600_000_000_000;
            assert!(draw_at(&mut sky, now_ns));
            let Some(sun) = sky.scene.places[0] else {
                panic!("the Sun has no place");
            };
            let sun_z = rotate(sky.scene.horizontal_from_icrs, sun.direction)[2];
            let sirius_z = rotate(sky.scene.horizontal_from_icrs, sirius(&sky))[2];
            if wanted(sun_z, sirius_z) {
                sky.camera.altitude_rad = FRAC_PI_2;
                sky.camera.fov_rad = PI;
                sky.dirty = true;
                assert!(draw_at(&mut sky, now_ns + FRAME_NS));
                return (sky, now_ns + FRAME_NS);
            }
        }
        panic!("no hour had the wanted Sun and Sirius");
    }

    fn night() -> Sky {
        sky_when(|sun_z, sirius_z| sun_z < -0.2 && sirius_z > 0.1).0
    }

    fn listed(sky: &mut Sky) -> Vec<Target> {
        sky.whats_up().iter().map(|seen| seen.target).collect()
    }

    #[test]
    fn whats_up_is_brightest_first() {
        let mut sky = night();
        let seen = sky.whats_up();
        assert!(seen.iter().any(|seen| seen.target == Target::Star(0)));
        assert!(seen.iter().all(|seen| seen.altitude_rad > 0.0));
        let mags: Vec<f64> = seen
            .iter()
            .filter_map(|seen| sky.place(seen.target)?.1)
            .collect();
        assert!(mags.len() == seen.len() && mags.is_sorted(), "{mags:?}");
    }

    #[test]
    fn whats_up_agrees_with_the_card() {
        let mut sky = night();
        for seen in sky.whats_up() {
            sky.handle(Command::SelectObject { id: seen.id });
            let Some(card) = sky.selected() else {
                panic!("{:?} has no card", seen.target);
            };
            assert_eq!(card.target, seen.target);
            assert_near(
                [seen.azimuth_rad, seen.altitude_rad],
                [card.azimuth_rad, card.altitude_rad],
                1e-12,
            );
        }
    }

    #[test]
    fn by_day_only_what_shows() {
        let seen = listed(&mut noon());
        assert_eq!(seen.first(), Some(&Target::Body(astro::Body::Sun)));
        assert!(
            seen.iter().all(|target| matches!(target, Target::Body(_))),
            "{seen:?}"
        );
    }

    #[test]
    fn whats_up_looks_past_a_fading_atmosphere() {
        let mut sky = noon();
        for on in [false, true] {
            let mut switch = |animated| {
                sky.handle(Command::SetLayer {
                    layer: Layer::Atmosphere,
                    on,
                    animated,
                });
                listed(&mut sky)
            };
            let seen = switch(true);
            assert_eq!(seen, switch(false), "{on}");
            assert_eq!(seen.contains(&Target::Star(0)), !on);
        }
    }

    #[test]
    fn whats_up_follows_the_shown_time() {
        let mut sky = noon();
        assert!(listed(&mut sky).contains(&Target::Body(astro::Body::Sun)));
        sky.handle(Command::ShiftTime { by_ms: 43_200_000 });
        assert!(!listed(&mut sky).contains(&Target::Body(astro::Body::Sun)));
    }

    #[test]
    fn faint_and_unnamed_things_are_left_out() {
        let mut sky = night();
        let sirius = Target::Star(0);
        assert!(listed(&mut sky).contains(&sirius));
        for (v_mag, wanted) in [(5.0, true), (5.1, false)] {
            let Some(uranus) = &mut sky.scene.places[6] else {
                panic!("Uranus has no place");
            };
            uranus.v_mag = v_mag;
            let uranus = Target::Body(astro::Body::Uranus);
            assert_eq!(listed(&mut sky).contains(&uranus), wanted, "{v_mag}");
        }
        let Some(mut faint) = sky.core.catalogue_star(0) else {
            panic!("no star 0");
        };
        faint.v_mag = 2.0;
        sky.core.edited_stars.insert(0, faint);
        assert!(!listed(&mut sky).contains(&sirius), "too faint");
        sky.core.edited_stars.clear();
        sky.core.named_stars.clear();
        assert!(!listed(&mut sky).contains(&sirius), "unnamed");
    }

    #[test]
    fn a_covered_planet_is_not_listed() {
        let mut sky = night();
        let uranus = Target::Body(astro::Body::Uranus);
        assert!(listed(&mut sky).contains(&uranus));
        let Some(mut cover) = sky.scene.places[6] else {
            panic!("Uranus has no place");
        };
        cover.distance_au /= 2.0;
        cover.radius_rad *= 2.0;
        sky.scene.places[8] = Some(cover);
        assert!(!listed(&mut sky).contains(&uranus));
    }

    #[test]
    fn an_eclipsed_sun_is_still_listed() {
        let mut sky = noon();
        let Some(mut moon) = sky.scene.places[0] else {
            panic!("the Sun has no place");
        };
        moon.distance_au /= 2.0;
        moon.radius_rad *= 2.0;
        moon.v_mag = 0.0;
        sky.scene.places[8] = Some(moon);
        assert!(listed(&mut sky).contains(&Target::Body(astro::Body::Sun)));
    }

    #[test]
    fn whats_up_stops_at_twenty() {
        let mut sky = night();
        sky.core.named_stars = vec![sky.core.named_stars[0]; 30];
        assert_eq!(sky.whats_up().len(), 20);
    }

    fn noon() -> Sky {
        sky_when(|sun_z, sirius_z| sun_z > 10.0_f64.to_radians().sin() && sirius_z > 0.1).0
    }

    #[test]
    fn noon_hides_the_stars() {
        let sky = noon();
        let draw = &sky.draw;
        assert!(draw.limit_mag < -8.0, "limit {}", draw.limit_mag);
        assert!(
            draw.sky_linear
                .iter()
                .zip([0.16, 0.32, 0.75])
                .all(|(actual, expected)| (f64::from(*actual) - expected).abs() <= 1e-6),
            "{:?}",
            draw.sky_linear
        );
        assert!(draw.sun.is_some());
        let requests = sky.label_requests();
        assert!(
            !requests.is_empty()
                && requests
                    .iter()
                    .all(|&id| usize::try_from(id).is_ok_and(|index| index < BODY_COUNT)),
            "{requests:?}"
        );
    }

    #[test]
    fn the_sky_glows_where_the_sun_is_drawn() {
        let (sky, _) = sky_when(|sun_z, _| (0.2..0.8).contains(&sun_z));
        let (scene, draw) = (&sky.scene, &sky.draw);
        let icrs = scene.places[0].unwrap().direction;
        let expected = rotate(
            sky.camera.view_from_horizontal(),
            scene.drawn_horizontal(icrs),
        );
        let drawn = draw.sun.unwrap().direction_view.map(f64::from);
        assert!(
            drawn
                .iter()
                .zip(expected)
                .all(|(drawn, expected)| (drawn - expected).abs() <= 1e-6),
            "{drawn:?} for {expected:?}"
        );
        let away = icrs.map(|part| -part);
        assert!(scene.sky_luminance(icrs) > 1.5 * scene.sky_luminance(away));
    }

    #[test]
    fn only_red_mode_darkens_glass_by_day() {
        let (mut sky, _) = sky_when(|sun_z, _| sun_z > 0.0);
        assert!(sky.draw.glass_shade <= 0.0);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Night,
                on: true,
                animated: false,
            },
        );
        assert!(sky.draw.glass_shade > 0.5);
    }

    #[test]
    fn day_labels_turn_black() {
        let (mut sky, now_ns) = sky_when(|sun_z, _| sun_z > 10.0_f64.to_radians().sin());
        assert!(sky.add_label(0, 60, 20).is_some());
        assert!(draw_at(&mut sky, now_ns + FRAME_NS));
        let labels = &sky.draw.labels;
        assert!(
            !labels.is_empty()
                && labels
                    .iter()
                    .all(|label| label.ink_linear.iter().all(|ink| ink.abs() <= 1e-6)
                        && label.alpha >= 1.0),
            "{labels:?}"
        );
    }

    #[test]
    fn compass_marks_stay_white_on_the_ground_by_day() {
        let (mut sky, now_ns) = sky_when(|sun_z, _| sun_z > 10.0_f64.to_radians().sin());
        sky.handle(Command::SetLayer {
            layer: Layer::AzimuthalGrid,
            on: true,
            animated: false,
        });
        sky.camera.altitude_rad = 0.0;
        sky.camera.fov_rad = 1.0;
        for frame in 2..42 {
            sky.dirty = true;
            assert!(draw_at(&mut sky, now_ns + frame * FRAME_NS));
            for id in sky.label_requests().to_vec() {
                assert!(sky.add_label(id, 60, 20).is_some());
            }
        }
        let labels = &sky.draw.labels;
        for white in [true, false] {
            assert!(
                labels
                    .iter()
                    .any(|label| (label.ink_linear[0] > 0.5) == white),
                "{white} {labels:?}"
            );
        }
        for (frame, animated) in [(42, true), (44, false)] {
            sky.handle(Command::SetLayer {
                layer: Layer::Ground,
                on: false,
                animated,
            });
            for frame in [frame, frame + 1] {
                sky.dirty = true;
                assert!(draw_at(&mut sky, now_ns + frame * FRAME_NS));
            }
            let labels = &sky.draw.labels;
            let white = labels.iter().any(|label| label.ink_linear[0] > 0.5);
            assert_eq!(white, animated, "{labels:?}");
        }
    }

    #[test]
    fn the_selection_is_a_lens() {
        let mut sky = sky_at_the_tap();
        assert_eq!(ring(&sky), None);
        tap_beside_sirius(&mut sky, 10.0);
        sky.handle(Command::DragStart {
            x_px: 540.0,
            y_px: 1200.0,
        });
        for step in 1..=10_u32 {
            sky.handle(Command::DragTo {
                x_px: 540.0 + 20.0 * f64::from(step),
                y_px: 1200.0,
            });
            assert!(draw_at(&mut sky, TAP_NS + u64::from(step) * FRAME_NS));
            let (Some(ring), Some(at_px)) =
                (ring(&sky), sky.scene.screen_px(&sky.camera, sirius(&sky)))
            else {
                panic!("no ring at step {step}");
            };
            let [left, top, width, height] = ring.rect_px.map(f64::from);
            assert_near([left + width / 2.0, top + height / 2.0], at_px, 0.01);
            assert_near([width, height], [2.0 * 23.0 * 2.625; 2], 0.01);
        }
        sky.selection = None;
        sky.dirty = true;
        assert!(draw_at(&mut sky, TAP_NS + 11 * FRAME_NS));
        assert_eq!(ring(&sky), None);
    }

    #[test]
    fn panels_cover_the_ring() {
        let mut sky = sky_with_sirius_selected();
        let panel = render::LensInstance {
            rect_px: [0.0, 1000.0, 1080.0, 1400.0],
            radius_px: 99.0,
            edge_dp: 26.0,
            alpha: 1.0,
            kind: render::LensKind::Panel,
        };
        sky.set_glass(vec![panel; MAX_LENSES - 1], false);
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        assert_eq!(sky.draw.lenses.len(), MAX_LENSES);
        assert_eq!(sky.draw.lenses[0].kind, render::LensKind::Ring);
    }

    #[test]
    fn the_selection_lifts_its_figure() {
        let mut sky = sky_with_sirius_selected();
        assert!(sky.draw.figure.is_some());
        assert_eq!(
            sky.draw.figure,
            figure_of(selected_star(&sky).constellation)
        );
        sky.core.lines = vec![line_beside_sirius(&sky, [40.0, -300.0], [40.0, 300.0])];
        sky.core.lines[0].constellation = 1;
        sky.handle(Command::SelectObject { id: ORION });
        assert!(draw_at(&mut sky, TAP_NS + 2 * FRAME_NS));
        assert_eq!(sky.draw.figure, Some(1));
        assert_eq!(ring(&sky), None);
        let lines = std::mem::take(&mut sky.core.lines);
        sky.dirty = true;
        assert!(draw_at(&mut sky, TAP_NS + 3 * FRAME_NS));
        assert!(ring(&sky).is_some(), "a figure without lines");
        sky.core.lines = lines;
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Constellations,
                on: false,
                animated: false,
            },
        );
        assert!(ring(&sky).is_some());
        sky.handle(Command::Deselect);
        assert!(draw_at(&mut sky, TAP_NS + 9 * FRAME_NS));
        assert_eq!(sky.draw.figure, None);
    }

    #[test]
    fn a_figure_under_the_ground_gets_a_ring() {
        let mut sky = sky_at_the_tap();
        sky.core.constellations.label_directions[1] = sirius(&sky).map(|part| -part);
        sky.core.lines = vec![line_beside_sirius(&sky, [40.0, -300.0], [40.0, 300.0])];
        sky.core.lines[0].constellation = 1;
        sky.handle(Command::SelectObject { id: ORION });
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        assert!(
            sky.selected()
                .is_some_and(|selected| selected.altitude_rad < 0.0)
        );
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Ground,
                on: true,
                animated: false,
            },
        );
        assert!(ring(&sky).is_some());
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Ground,
                on: false,
                animated: false,
            },
        );
        assert_eq!(ring(&sky), None);
    }

    fn figure_of(constellation: Option<usize>) -> Option<u32> {
        constellation.and_then(|index| u32::try_from(index).ok())
    }

    #[test]
    fn ring_leaves_the_label_of_its_object_clear() {
        let mut sky = sky_with_sirius_selected();
        assert!(sky.add_label(9, 60, 20).is_some());
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        assert!(sirius_label(&sky).offset_px[0] >= 17.0 * 2.625);
        sky.selection = None;
        sky.dirty = true;
        assert!(draw_at(&mut sky, TAP_NS + 2 * FRAME_NS));
        assert!(sirius_label(&sky).offset_px[0] < 12.0 * 2.625);
    }

    fn shell_names() -> Vec<String> {
        astro::Body::ALL
            .iter()
            .map(|body| format!("{body:?}"))
            .collect()
    }

    fn hits(sky: &mut Sky, text: &str) -> Vec<(u32, Target, bool)> {
        sky.search(text, &shell_names())
            .iter()
            .map(|hit| (hit.id, hit.target, hit.up.unwrap()))
            .collect()
    }

    #[test]
    fn search_says_what_is_up() {
        let mut sky = sky_at_the_tap();
        assert_eq!(hits(&mut sky, "sirius"), [(9, Target::Star(0), true)]);
        assert_eq!(
            hits(&mut sky, "jupitr"),
            [(4, Target::Body(astro::Body::Jupiter), true)]
        );
        let later_ns = TAP_NS + 8 * 3_600_000_000_000;
        assert!(draw_at(&mut sky, later_ns));
        assert_eq!(hits(&mut sky, "sirius"), [(9, Target::Star(0), false)]);
    }

    #[test]
    fn search_uses_the_shown_time() {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::ShiftTime { by_ms: 28_800_000 });
        assert_eq!(hits(&mut sky, "sirius"), [(9, Target::Star(0), false)]);
    }

    #[test]
    fn hits_and_the_selection_agree_on_what_is_up() {
        let mut sky = sky_at_the_tap();
        for _ in 0..24 {
            sky.handle(Command::ShiftTime { by_ms: 3_600_000 });
            for (id, target, up) in hits(&mut sky, "").into_iter().chain([
                (9, Target::Star(0), hits(&mut sky, "sirius")[0].2),
                (
                    ORION,
                    Target::Constellation(1),
                    hits(&mut sky, "orion")[0].2,
                ),
            ]) {
                sky.handle(Command::SelectObject { id });
                let Some(selected) = sky.selected() else {
                    panic!("{target:?} was not selected");
                };
                assert_eq!((selected.target, selected.up), (target, up));
            }
        }
    }

    #[test]
    fn hidden_objects_can_be_selected() {
        let mut sky = noon();
        sky.handle(Command::SelectObject { id: 9 });
        assert_eq!(selected_star(&sky).target, Target::Star(0));
        let mut sky = sky_at_the_tap();
        sky.handle(Command::ShiftTime { by_ms: 28_800_000 });
        sky.handle(Command::SelectObject { id: 9 });
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        assert!(!selected_star(&sky).up);
        assert!(ring(&sky).is_some());
    }

    #[test]
    fn constellations_can_be_selected() {
        let mut sky = sky_at_the_tap();
        sky.core.constellations.label_directions[1] = icrs_at(&sky, [700.0, 1000.0]);
        sky.handle(Command::SelectObject { id: ORION });
        let ended_ns = turn_until_settled(&mut sky, true);
        let Some(selected) = sky.selected() else {
            panic!("Orion was not selected");
        };
        assert_eq!(selected.target, Target::Constellation(1));
        assert_eq!((selected.v_mag, selected.constellation), (None, None));
        assert!(selected.events.rise_ms.is_some() && selected.events.set_ms.is_some());
        let icrs = sky.core.constellations.label_directions[1];
        let Some(px) = sky.scene.screen_px(&sky.camera, icrs) else {
            panic!("Orion is not on the screen plane");
        };
        assert_near(px, [540.0, 1200.0], 1.0);
        assert!(sky.add_label(ORION, 60, 20).is_some());
        assert!(draw_at(&mut sky, ended_ns + FRAME_NS));
        let names = name_labels(&sky);
        assert_eq!(names.len(), 1);
        assert!((names[0].offset_px[1] + 10.0).abs() <= 1e-3);
        assert!((names[0].offset_px[0] + 30.0).abs() <= 1e-3);
    }

    #[test]
    fn unknown_ids_change_nothing() {
        let mut sky = sky_with_sirius_selected();
        for id in [u32::MAX, 15] {
            sky.handle(Command::SelectObject { id });
            assert_eq!(selected_star(&sky).target, Target::Star(0));
        }
    }

    #[test]
    fn daylight_taps_skip_hidden_stars() {
        let mut sky = noon();
        tap_beside_sirius(&mut sky, 10.0);
        assert_eq!(sky.selected(), None);
    }

    fn switch(sky: &mut Sky, command: Command) {
        sky.handle(command);
        let now_ns = 200 * 3_600_000_000_000;
        assert!(sky.frame(now_ns, sky.clock.state().unix_ms).is_some());
    }

    #[test]
    fn noon_without_an_atmosphere_shows_the_stars() {
        let mut sky = noon();
        let with = sky.scene.screen_px(&sky.camera, sirius(&sky));
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Atmosphere,
                on: false,
                animated: false,
            },
        );
        assert!((f64::from(sky.draw.limit_mag) - 8.0).abs() <= 1e-6);
        assert!(sky.draw.sky_linear.iter().all(|c| c.abs() <= 1e-9));
        assert!(sky.draw.sun.is_none());
        assert!(sky.draw.atmosphere <= 0.0 && sky.draw.ground_level >= 0.0);
        let without = sky.scene.screen_px(&sky.camera, sirius(&sky));
        assert!(with.is_some());
        assert_near(with.unwrap(), without.unwrap(), 1e-9);
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Atmosphere,
                on: true,
                animated: false,
            },
        );
        assert!(sky.draw.limit_mag < -8.0 && sky.draw.atmosphere >= 1.0);
    }

    #[test]
    fn daylight_hides_the_lines() {
        let mut sky = noon();
        assert!(sky.draw.line_alpha.abs() <= 1e-9, "{}", sky.draw.line_alpha);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Atmosphere,
                on: false,
                animated: false,
            },
        );
        assert!((sky.draw.line_alpha - 1.0).abs() <= 1e-6);
    }

    #[test]
    fn constellations_switch_off_and_on() {
        let (mut sky, _) = sky_when(|sun_z, _| sun_z < (-18.0_f64).to_radians().sin());
        assert!((sky.draw.line_alpha - 1.0).abs() <= 1e-6);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Constellations,
                on: false,
                animated: false,
            },
        );
        assert!(sky.draw.line_alpha.abs() <= 1e-9);
        assert!(sky.draw.atmosphere >= 1.0 && sky.draw.ground_level >= 0.0);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Constellations,
                on: true,
                animated: false,
            },
        );
        assert!((sky.draw.line_alpha - 1.0).abs() <= 1e-6);
    }

    #[test]
    fn the_card_describes_the_real_sky_without_an_atmosphere() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        let with = selected_star(&sky);
        sky.handle(Command::SetLayer {
            layer: Layer::Atmosphere,
            on: false,
            animated: false,
        });
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        let without = selected_star(&sky);
        assert!((with.altitude_rad - without.altitude_rad).abs() <= 1e-12);
        assert_eq!(with.events, without.events);
    }

    #[test]
    fn without_a_ground_objects_below_the_horizon_are_shown() {
        let (mut sky, _) =
            sky_when(|sun_z, sirius_z| sun_z < (-18.0_f64).to_radians().sin() && sirius_z < -0.5);
        sky.camera.altitude_rad = -FRAC_PI_2;
        assert!(sky.scene.screen_px(&sky.camera, sirius(&sky)).is_none());
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Ground,
                on: false,
                animated: false,
            },
        );
        assert!(sky.draw.ground_level <= -1.0 && sky.draw.atmosphere >= 1.0);
        assert!(
            sky.label_requests().contains(&9),
            "{:?}",
            sky.labels.requests()
        );
        tap_beside_sirius(&mut sky, 10.0);
        assert!(selected_star(&sky).altitude_rad < 0.0);
        switch(
            &mut sky,
            Command::SetLayer {
                layer: Layer::Ground,
                on: true,
                animated: false,
            },
        );
        assert!(!sky.label_requests().contains(&9));
    }

    #[test]
    fn selection_is_up_between_its_rise_and_its_set() {
        let mut sky = phone();
        for target in [
            Target::Body(astro::Body::Sun),
            Target::Body(astro::Body::Moon),
            Target::Body(astro::Body::Jupiter),
            Target::Star(0),
        ] {
            let mut up_at = |unix_ms| {
                sky.selection = Some(target);
                sky.handle(Command::SetTime {
                    unix_ms,
                    animated: false,
                });
                assert!(draw_at(&mut sky, 0));
                let Some(selected) = sky.selected() else {
                    panic!("{target:?} is not selected");
                };
                (selected.up, selected.events)
            };
            let (_, events) = up_at(EVENING_UNIX_MS);
            let (Some(rise_ms), Some(set_ms)) = (events.rise_ms, events.set_ms) else {
                panic!("{target:?} does not rise and set: {events:?}");
            };
            let up = [rise_ms - 1000, rise_ms + 1000, set_ms - 1000, set_ms + 1000]
                .map(|unix_ms| up_at(unix_ms).0);
            assert_eq!(up, [false, true, true, false], "{target:?}");
        }
    }

    #[test]
    fn tap_sees_a_change_made_since_the_last_frame() {
        let mut sky = noon();
        tap_beside_sirius(&mut sky, 10.0);
        assert_eq!(sky.selected(), None);
        sky.handle(Command::SetLayer {
            layer: Layer::Atmosphere,
            on: false,
            animated: false,
        });
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
    }

    #[test]
    fn night_taps_still_select() {
        let (mut sky, _) =
            sky_when(|sun_z, sirius_z| sun_z < (-18.0_f64).to_radians().sin() && sirius_z > 0.1);
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
    }

    #[test]
    fn extinction_hides_stars_near_the_horizon() {
        let mut sky = phone();
        assert!(draw_at(&mut sky, 0));
        let at_apparent = |degrees: f64| {
            let mut true_deg = degrees;
            for _ in 0..50 {
                true_deg = degrees - astro::refraction_rad(true_deg.to_radians()).to_degrees();
            }
            let (sin_h, cos_h) = true_deg.to_radians().sin_cos();
            rotate_back(&sky.scene.horizontal_from_icrs, [cos_h, 0.0, sin_h])
        };
        assert!(!sky.scene.visible(at_apparent(1.0), 6.0));
        assert!(sky.scene.visible(at_apparent(45.0), 6.0));
    }

    fn sky_with_sirius() -> Sky {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        assert!(draw_at(&mut sky, TAP_NS));
        sky
    }

    fn show(sky: &mut Sky, unix_ms: i64) {
        sky.handle(Command::SetTime {
            unix_ms,
            animated: false,
        });
        assert!(draw_at(sky, TAP_NS));
    }

    fn body_altitude_deg(sky: &mut Sky, body: astro::Body, unix_ms: i64) -> f64 {
        show(sky, unix_ms);
        let Some(place) = astro::Body::ALL
            .iter()
            .position(|&each| each == body)
            .and_then(|index| sky.scene.places[index])
        else {
            panic!("{body:?} has no place");
        };
        rotate(sky.scene.horizontal_from_icrs, place.direction)[2]
            .asin()
            .to_degrees()
    }

    fn next(sky: &Sky, jump: TimeJump) -> Option<i64> {
        let from_ms = sky.heading_unix_ms();
        sky.find_time(jump, from_ms..=from_ms + almanac::WINDOW_MS)
    }

    fn found(sky: &Sky, jump: TimeJump) -> i64 {
        let Some(unix_ms) = next(sky, jump) else {
            panic!("no {jump:?}");
        };
        unix_ms
    }

    fn events_from_ms(sky: &Sky) -> Option<i64> {
        sky.events.map(|(_, from_ms, _)| from_ms)
    }

    #[test]
    fn selected_star_reports_its_events() {
        let mut sky = sky_with_sirius();
        let events = selected_star(&sky).events;
        let mut sirius_at = |unix_ms| {
            show(&mut sky, unix_ms);
            rotate(sky.scene.horizontal_from_icrs, sirius(&sky))
        };
        let Some(transit_ms) = events.transit_ms else {
            panic!("no transit in {events:?}");
        };
        let west = sirius_at(transit_ms)[1];
        assert!((0.0..=4e-5).contains(&west), "west {west} at the transit");
        let [Some(rise_ms), Some(set_ms)] = [events.rise_ms, events.set_ms] else {
            panic!("no rise or set in {events:?}");
        };
        for unix_ms in [rise_ms, set_ms] {
            let altitude_deg = sirius_at(unix_ms)[2].asin().to_degrees();
            assert!(
                (altitude_deg + 34.0 / 60.0).abs() <= 0.01,
                "{altitude_deg} deg at {unix_ms}"
            );
        }
    }

    #[test]
    fn selected_body_reports_its_events() {
        let mut sky = sky_at_the_tap();
        sky.selection = Some(Target::Body(astro::Body::Sun));
        show(&mut sky, wall_at(TAP_NS));
        let Some(set_ms) = sky.selected().and_then(|selected| selected.events.set_ms) else {
            panic!("the Sun does not set");
        };
        let altitude_deg = body_altitude_deg(&mut sky, astro::Body::Sun, set_ms);
        assert!(
            (altitude_deg + 50.0 / 60.0).abs() <= 0.01,
            "{altitude_deg} deg at sunset"
        );
    }

    #[test]
    fn events_refresh_after_they_pass() {
        let mut sky = sky_with_sirius();
        let Some(set_ms) = selected_star(&sky).events.set_ms else {
            panic!("Sirius does not set");
        };
        show(&mut sky, set_ms + 60_000);
        let next_ms = selected_star(&sky).events.set_ms;
        assert!(
            next_ms.is_some_and(|next_ms| (84_600_000..=88_200_000).contains(&(next_ms - set_ms))),
            "{next_ms:?} after {set_ms}"
        );
    }

    #[test]
    fn new_place_recomputes_events() {
        let mut sky = sky_with_sirius();
        let greenwich = selected_star(&sky).events;
        sky.handle(Command::SetObserver {
            observer: observer_at(-33.8568, 151.2153),
        });
        assert_eq!(selected_star(&sky).events, Events::default());
        assert!(draw_at(&mut sky, TAP_NS));
        let sydney = selected_star(&sky).events;
        assert!(
            sydney.set_ms.is_some() && sydney != greenwich,
            "{sydney:?} against {greenwich:?}"
        );
    }

    #[test]
    fn never_rising_star_has_no_rise_or_set() {
        let mut sky = sky_at_the_tap();
        sky.selection = Some(Target::Star(3));
        show(&mut sky, wall_at(TAP_NS));
        assert!(sky.events.is_some());
        let events = sky.selected().map(|selected| selected.events);
        assert!(
            events.is_some_and(|events| events.rise_ms.is_none() && events.set_ms.is_none()),
            "{events:?}"
        );
    }

    #[test]
    fn unselected_sky_computes_no_events() {
        let mut sky = sky_at_the_tap();
        show(&mut sky, wall_at(TAP_NS) + 86_400_000);
        assert_eq!(sky.events, None);
        tap_beside_sirius(&mut sky, 200.0);
        show(&mut sky, wall_at(TAP_NS));
        assert_eq!(sky.events, None);
    }

    #[test]
    fn fresh_events_are_kept_between_frames() {
        let mut sky = sky_with_sirius();
        assert_eq!(events_from_ms(&sky), Some(wall_at(TAP_NS)));
        for seconds in 1..=10 {
            assert!(draw_at(&mut sky, TAP_NS + seconds * 6_000_000_000));
            assert_eq!(events_from_ms(&sky), Some(wall_at(TAP_NS)));
        }
    }

    #[test]
    fn events_go_stale() {
        let from_ms = wall_at(TAP_NS);
        let sirius = Target::Star(0);
        let none = Events::default();
        let sets = Events {
            set_ms: Some(from_ms + 1_000),
            transit_ms: Some(from_ms + 2_000),
            ..none
        };
        let rises = Events {
            rise_ms: Some(from_ms + 1_000),
            ..none
        };
        let transits = Events {
            transit_ms: Some(from_ms + 1_000),
            ..none
        };
        for (of, events, after_ms, stale) in [
            (sirius, none, 0, false),
            (sirius, none, 8_639_999, false),
            (sirius, none, 8_640_000, true),
            (sirius, none, -1, true),
            (sirius, sets, 999, false),
            (sirius, sets, 1_000, true),
            (sirius, rises, 1_000, true),
            (sirius, transits, 1_000, true),
            (Target::Star(1), none, 0, true),
        ] {
            let mut sky = sky_with_sirius();
            sky.events = Some((of, from_ms, events));
            show(&mut sky, from_ms + after_ms);
            assert_eq!(
                sky.events != Some((of, from_ms, events)),
                stale,
                "{of:?} {events:?} after {after_ms} ms"
            );
        }
    }

    #[test]
    fn reverse_time_recomputes_events_four_times_a_second() {
        let mut sky = sky_with_sirius();
        sky.handle(Command::SetRate { rate: -3600.0 });
        assert!(draw_at(&mut sky, TAP_NS));
        let mut from_ms = events_from_ms(&sky);
        let mut recomputes = 0;
        for index in 1..=62 {
            assert!(draw_at(&mut sky, TAP_NS + index * 16_000_000));
            if events_from_ms(&sky) != from_ms {
                from_ms = events_from_ms(&sky);
                recomputes += 1;
            }
        }
        assert!((3..=5).contains(&recomputes), "{recomputes} in 1 s");
    }

    #[test]
    fn stopping_reversed_time_reports_exact_events() {
        let mut sky = sky_with_sirius();
        let Some(set_ms) = selected_star(&sky).events.set_ms else {
            panic!("Sirius does not set");
        };
        show(&mut sky, set_ms + 10_000);
        let later = selected_star(&sky).events;
        sky.handle(Command::SetRate { rate: -3600.0 });
        assert!(draw_at(&mut sky, TAP_NS));
        let now_ns = TAP_NS + 16_000_000;
        assert!(draw_at(&mut sky, now_ns));
        assert!(sky.time().unix_ms < set_ms);
        assert_eq!(selected_star(&sky).events, later);
        sky.handle(Command::SetRate { rate: 0.0 });
        assert!(draw_at(&mut sky, now_ns));
        let next_ms = selected_star(&sky).events.set_ms;
        assert!(
            next_ms.is_some_and(|next_ms| (next_ms - set_ms).abs() <= 500),
            "{next_ms:?} against {set_ms}"
        );
    }

    #[test]
    fn events_of_another_target_are_not_reported() {
        let mut sky = sky_with_sirius();
        assert_ne!(selected_star(&sky).events, Events::default());
        sky.selection = Some(Target::Star(1));
        assert_eq!(
            sky.selected().map(|selected| selected.events),
            Some(Events::default())
        );
    }

    #[test]
    fn time_commands_redraw() {
        for command in [
            Command::SetTime {
                unix_ms: EVENING_UNIX_MS,
                animated: false,
            },
            Command::ShiftTime { by_ms: 1 },
            Command::SetRate { rate: 60.0 },
            Command::Now { animated: false },
        ] {
            let mut sky = phone();
            assert!(draw_at(&mut sky, 0));
            assert!(!draw_at(&mut sky, FRAME_NS));
            sky.handle(command);
            assert!(draw_at(&mut sky, 2 * FRAME_NS), "{command:?}");
        }
    }

    #[test]
    fn sunset_jump_lands_on_sunset() {
        let mut sky = sky_at_the_tap();
        let unix_ms = found(&sky, TimeJump::Sunset);
        let altitude_deg = body_altitude_deg(&mut sky, astro::Body::Sun, unix_ms);
        let later_deg = body_altitude_deg(&mut sky, astro::Body::Sun, unix_ms + 600_000);
        assert!(
            (altitude_deg + 50.0 / 60.0).abs() <= 0.01 && later_deg < altitude_deg,
            "{altitude_deg} deg, then {later_deg} deg"
        );
    }

    #[test]
    fn darkness_jump_lands_at_minus_18() {
        let mut sky = sky_at_the_tap();
        let unix_ms = found(&sky, TimeJump::Darkness);
        let altitude_deg = body_altitude_deg(&mut sky, astro::Body::Sun, unix_ms);
        let later_deg = body_altitude_deg(&mut sky, astro::Body::Sun, unix_ms + 600_000);
        assert!(
            (altitude_deg + 18.0).abs() <= 0.01 && later_deg < altitude_deg,
            "{altitude_deg} deg, then {later_deg} deg"
        );
    }

    #[test]
    fn moonrise_jump_lands_on_moonrise() {
        let mut sky = sky_at_the_tap();
        let unix_ms = found(&sky, TimeJump::Moonrise);
        let altitude_deg = body_altitude_deg(&mut sky, astro::Body::Moon, unix_ms);
        let later_deg = body_altitude_deg(&mut sky, astro::Body::Moon, unix_ms + 600_000);
        assert!(
            (altitude_deg + 50.0 / 60.0).abs() <= 0.01 && later_deg > altitude_deg,
            "{altitude_deg} deg, then {later_deg} deg"
        );
    }

    #[test]
    fn highest_needs_a_selection() {
        assert_eq!(next(&sky_at_the_tap(), TimeJump::Highest), None);
        let mut sky = sky_with_sirius();
        let unix_ms = found(&sky, TimeJump::Highest);
        show(&mut sky, unix_ms);
        let [_, west, up] = rotate(sky.scene.horizontal_from_icrs, sirius(&sky));
        assert!(
            (0.0..=4e-5).contains(&west) && up > 0.0,
            "west {west}, up {up}"
        );
    }

    #[test]
    fn highest_is_none_for_a_star_that_never_rises() {
        let mut sky = sky_at_the_tap();
        sky.selection = Some(Target::Star(3));
        show(&mut sky, wall_at(TAP_NS));
        assert!(
            sky.selected()
                .is_some_and(|selected| selected.events.transit_ms.is_some())
        );
        assert_eq!(next(&sky, TimeJump::Highest), None);
    }

    #[test]
    fn jumps_stay_in_their_day() {
        let sky = sky_with_sirius();
        for jump in JUMPS {
            let unix_ms = found(&sky, jump);
            let hour_ms = 3_600_000;
            for (day, wanted) in [
                (unix_ms - hour_ms..=unix_ms + hour_ms, true),
                (unix_ms - 2 * hour_ms..=unix_ms - hour_ms, false),
                (unix_ms + hour_ms..=unix_ms + 2 * hour_ms, false),
            ] {
                let found_ms = sky.find_time(jump, day);
                let is_near = found_ms.is_some_and(|found_ms| (found_ms - unix_ms).abs() <= 1_000);
                assert_eq!(is_near, wanted, "{jump:?} {found_ms:?}");
                assert_eq!(found_ms.is_some(), wanted, "{jump:?}");
            }
        }
    }

    #[test]
    fn no_darkness_near_the_pole() {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::SetObserver {
            observer: observer_at(89.0, 0.0),
        });
        assert!(draw_at(&mut sky, TAP_NS));
        assert_eq!(next(&sky, TimeJump::Darkness), None);
        assert!(next(&sky, TimeJump::Sunset).is_some());
    }

    const JUMPS: [TimeJump; 4] = [
        TimeJump::Sunset,
        TimeJump::Darkness,
        TimeJump::Moonrise,
        TimeJump::Highest,
    ];

    #[test]
    fn jumps_never_leave_the_range() {
        let end_ms = astro::Utc::RANGE_UNIX_MS.end;
        let mut sky = sky_with_sirius();
        for before_end_ms in [86_400_000, 3_600_000, 1] {
            show(&mut sky, end_ms - before_end_ms);
            for jump in JUMPS {
                let unix_ms = next(&sky, jump);
                assert!(
                    unix_ms.is_none_or(|unix_ms| unix_ms < end_ms),
                    "{jump:?} gave {unix_ms:?}"
                );
                assert!(
                    before_end_ms < 86_400_000 || unix_ms.is_some(),
                    "no {jump:?} on the last day"
                );
            }
        }
    }

    #[test]
    fn jump_then_set_time_keeps_the_rate() {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::SetRate { rate: 3600.0 });
        let unix_ms = found(&sky, TimeJump::Sunset);
        show(&mut sky, unix_ms);
        let time = sky.time();
        assert_eq!(time.unix_ms, unix_ms);
        assert!((time.rate - 3600.0).abs() <= 1e-9 && !time.live, "{time:?}");
    }

    #[test]
    fn repeating_a_paused_jump_moves_to_the_next_event() {
        for jump in JUMPS {
            let mut sky = sky_with_sirius();
            sky.handle(Command::SetRate { rate: 0.0 });
            let first_ms = found(&sky, jump);
            show(&mut sky, first_ms);
            let after_ms = found(&sky, jump) - first_ms;
            assert!(
                (82_800_000..=90_000_000).contains(&after_ms),
                "{jump:?} came again after {after_ms} ms"
            );
        }
    }

    #[test]
    fn tonight_uses_the_shown_time_and_place() {
        const DAY_MS: i64 = 86_400_000;
        let tonight = |sky: &Sky| {
            let Some(night) = sky.tonight() else {
                panic!("no night at {:?}", sky.time());
            };
            night
        };
        let mut sky = phone();
        let first = tonight(&sky);
        sky.handle(Command::ShiftTime { by_ms: 3 * DAY_MS });
        let shifted = tonight(&sky);
        let later_ms = shifted.window.from_ms - first.window.from_ms;
        assert!(
            (later_ms - 3 * DAY_MS).abs() <= 900_000,
            "{later_ms} ms later"
        );
        sky.handle(Command::SetObserver {
            observer: observer_at(51.4769, -30.0),
        });
        let westward_ms = tonight(&sky).window.from_ms - shifted.window.from_ms;
        assert!(
            (westward_ms - 7_200_000).abs() <= 60_000,
            "{westward_ms} ms later in the west"
        );
    }

    #[test]
    fn object_ids_select_their_object() {
        let mut sky = sky_at_the_tap();
        let bodies = astro::Body::ALL.map(Target::Body);
        for target in bodies
            .into_iter()
            .chain([Target::Star(0), Target::Constellation(1)])
        {
            let Some(id) = sky.object_id(target) else {
                panic!("{target:?} has no id");
            };
            sky.handle(Command::SelectObject { id });
            assert_eq!(sky.selected().map(|selected| selected.target), Some(target));
        }
        assert_eq!(sky.object_id(Target::Star(0)), Some(9));
        assert_eq!(sky.object_id(Target::Constellation(1)), Some(ORION));
    }

    #[test]
    fn nights_stop_at_the_edges_of_the_supported_years() {
        const HOUR_MS: i64 = 3_600_000;
        let std::ops::Range {
            start: start_ms,
            end: end_ms,
        } = astro::Utc::RANGE_UNIX_MS;
        let mut sky = phone();
        let sun = Sight::Body(astro::Body::Sun);
        let ephemeris = sky.core.bodies.ephemeris();
        let Some(first_noon_ms) =
            almanac::events(ephemeris, sun, sky.observer, start_ms).transit_ms
        else {
            panic!("no solar noon on the first day");
        };
        assert!((start_ms..start_ms + 24 * HOUR_MS).contains(&first_noon_ms));
        for (unix_ms, covered) in [
            (start_ms, false),
            (first_noon_ms - 1_000, false),
            (first_noon_ms + 1_000, true),
            (start_ms + 36 * HOUR_MS, true),
            (end_ms - 26 * HOUR_MS, true),
            (end_ms - 24 * HOUR_MS, false),
            (end_ms - 12 * HOUR_MS, false),
            (end_ms - 1, false),
        ] {
            sky.handle(Command::SetTime {
                unix_ms,
                animated: false,
            });
            assert_eq!(sky.tonight().is_some(), covered, "at {unix_ms}");
        }
    }
}
