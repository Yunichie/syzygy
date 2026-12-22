use std::collections::BTreeSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use almanac::{Crossing, Events, Sight};
use render::{AtlasRect, LabelInstance, MAX_LABELS};

use crate::atmosphere;
use crate::bodies::BodyPlace;
use crate::clock::{Clock, TimeState};
use crate::labels::{self, Atlas, LabelText};
use crate::select::{self, Selected, Target};
use crate::{BODY_COUNT, Core, STAR_EPOCH_JD, StarEpoch};

const MIN_FOV_RAD: f64 = PI / 180.0;
const MAX_FOV_RAD: f64 = PI;
const GLIDE_DECAY_S: f64 = 0.35;
const GLIDE_STOP_DP_PER_S: f64 = 20.0;
const EARTH_ROTATION_RAD_PER_S: f64 = 7.292_115_146_706_979e-5;
const TICK_PX: f64 = 0.5;
const SELECT_RADIUS_DP: f64 = 24.0;
const EVENTS_MAX_AGE_MS: i64 = almanac::WINDOW_MS - 86_400_000;
const REVERSE_EVENTS_INTERVAL_MS: f64 = 250.0;
const MAX_LABEL_REQUESTS: usize = 8;
const LABEL_GAP_DP: f64 = 4.0;
pub(crate) const BODY_LABEL_LINEAR: [f64; 3] = [0.60, 0.48, 0.30];
pub(crate) const STAR_LABEL_LINEAR: [f64; 3] = [0.30, 0.36, 0.48];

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
    },
    ShiftTime {
        by_ms: i64,
    },
    SetRate {
        rate: f64,
    },
    Now,
    SetAtmosphere {
        on: bool,
    },
    SetGround {
        on: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeJump {
    Sunset,
    Darkness,
    Moonrise,
    Highest,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    anchor: [f64; 3],
    finger_px: [f64; 2],
}

#[derive(Clone, Copy, Debug)]
struct Glide {
    velocity_px_per_s: [f64; 2],
    last_ns: Option<u64>,
}

#[derive(Debug)]
pub struct Sky {
    width_px: u32,
    height_px: u32,
    pixels_per_dp: f64,
    azimuth_rad: f64,
    altitude_rad: f64,
    fov_rad: f64,
    horizontal_from_icrs: [[f64; 3]; 3],
    clock: Clock,
    epoch: StarEpoch,
    places: [Option<BodyPlace>; BODY_COUNT],
    limit_mag: f64,
    atmosphere: bool,
    ground: bool,
    selection: Option<Target>,
    events: Option<(Target, i64, Events)>,
    observer: astro::Observer,
    core: Core,
    draw: render::DrawList,
    atlas: Atlas,
    rejected: BTreeSet<u32>,
    requests: Vec<u32>,
    placed_px: Vec<[f64; 4]>,
    drag: Option<Drag>,
    glide: Option<Glide>,
    dirty: bool,
    deadline_ns: Option<u64>,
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
        Self {
            width_px,
            height_px,
            pixels_per_dp,
            azimuth_rad: PI,
            altitude_rad: PI / 6.0,
            fov_rad: FRAC_PI_2,
            horizontal_from_icrs: astro::Utc::from_unix_ms(clock.state().unix_ms)
                .map_or([[0.0; 3]; 3], |utc| {
                    astro::horizontal_from_icrs(utc, observer)
                }),
            clock,
            epoch: StarEpoch {
                years: 0.0,
                earth_beta: [0.0; 3],
            },
            places: [None; BODY_COUNT],
            limit_mag: atmosphere::NIGHT_LIMIT_MAG,
            atmosphere: true,
            ground: true,
            selection: None,
            events: None,
            observer,
            core,
            draw: render::DrawList {
                camera: render::Camera {
                    world_to_view: [[0.0; 3]; 3],
                    fov_rad: 0.0,
                    zenith_view: [0.0; 3],
                },
                star_motion: render::StarMotion {
                    earth_beta: [0.0; 3],
                    years: 0.0,
                },
                bodies: Vec::with_capacity(BODY_COUNT),
                labels: Vec::with_capacity(MAX_LABELS),
                sky_linear: [0.0; 3],
                ground_linear: atmosphere::GROUND_NIGHT_LINEAR.map(to_f32),
                limit_mag: to_f32(atmosphere::NIGHT_LIMIT_MAG),
                atmosphere: true,
                ground: true,
            },
            atlas: Atlas::new(render::ATLAS_SIZE_PX),
            rejected: BTreeSet::new(),
            requests: Vec::with_capacity(MAX_LABEL_REQUESTS),
            placed_px: Vec::with_capacity(MAX_LABELS),
            drag: None,
            glide: None,
            dirty: true,
            deadline_ns: None,
        }
    }

    pub fn handle(&mut self, command: Command) {
        match command {
            Command::Resize {
                width_px,
                height_px,
                pixels_per_dp,
            } => {
                self.width_px = width_px;
                self.height_px = height_px;
                self.pixels_per_dp = pixels_per_dp;
                self.dirty = true;
            }
            Command::DragStart { x_px, y_px } => {
                if let Some(anchor) = self.unproject([x_px, y_px]) {
                    self.glide = None;
                    self.drag = Some(Drag {
                        anchor,
                        finger_px: [x_px, y_px],
                    });
                }
            }
            Command::DragTo { x_px, y_px } => {
                if let Some(drag) = &mut self.drag {
                    drag.finger_px = [x_px, y_px];
                    let Drag { anchor, finger_px } = *drag;
                    self.solve(anchor, finger_px);
                }
            }
            Command::DragEnd {
                velocity_x_px_per_s,
                velocity_y_px_per_s,
            } => {
                if self.drag.take().is_some()
                    && velocity_x_px_per_s.hypot(velocity_y_px_per_s) > 0.0
                {
                    self.glide = Some(Glide {
                        velocity_px_per_s: [velocity_x_px_per_s, velocity_y_px_per_s],
                        last_ns: None,
                    });
                }
            }
            Command::Zoom { scale } => {
                if self.pixels_per_unit().is_none() {
                    return;
                }
                self.fov_rad = (self.fov_rad / scale).clamp(MIN_FOV_RAD, MAX_FOV_RAD);
                self.dirty = true;
                if let Some(Drag { anchor, finger_px }) = self.drag {
                    self.solve(anchor, finger_px);
                }
            }
            Command::SetObserver { observer } => {
                self.observer = observer;
                self.events = None;
                self.dirty = true;
            }
            Command::Select { x_px, y_px } => {
                let bodies =
                    astro::Body::ALL
                        .into_iter()
                        .zip(self.places)
                        .filter_map(|(body, place)| {
                            place.map(|place| (Target::Body(body), place.direction, place.v_mag))
                        });
                let stars = (0..self.core.star_count()).filter_map(|index| {
                    let v_mag = self
                        .core
                        .star_v_mag(index)
                        .filter(|&v_mag| v_mag < self.limit_mag)?;
                    Some((
                        Target::Star(index),
                        self.core.star_direction(index, &self.epoch)?,
                        v_mag,
                    ))
                });
                let candidates = bodies
                    .chain(stars)
                    .filter(|&(_, icrs, v_mag)| self.visible(icrs, v_mag))
                    .filter_map(|(target, icrs, v_mag)| {
                        Some((target, self.screen_px(icrs)?, v_mag))
                    });
                self.selection = select::pick(
                    candidates,
                    [x_px, y_px],
                    SELECT_RADIUS_DP * self.pixels_per_dp,
                );
                self.events = None;
                self.dirty = true;
            }
            Command::SetTime { .. }
            | Command::ShiftTime { .. }
            | Command::SetRate { .. }
            | Command::Now => {
                self.clock.handle(command);
                self.dirty = true;
            }
            Command::SetAtmosphere { on } => {
                self.atmosphere = on;
                self.dirty = true;
            }
            Command::SetGround { on } => {
                self.ground = on;
                self.dirty = true;
            }
        }
    }

    pub fn frame(&mut self, now_ns: u64, wall_unix_ms: i64) -> Option<&render::DrawList> {
        self.step_glide(now_ns);
        let shown_ms = self.clock.advance(wall_unix_ms);
        let due = self
            .deadline_ns
            .is_some_and(|deadline_ns| now_ns >= deadline_ns);
        if !self.dirty && !due {
            return None;
        }
        let utc = astro::Utc::from_unix_ms(shown_ms)?;
        self.dirty = false;
        self.horizontal_from_icrs = astro::horizontal_from_icrs(utc, self.observer);
        self.epoch = StarEpoch {
            years: astro::julian_years_since(STAR_EPOCH_JD, utc),
            earth_beta: self.core.bodies.earth_beta(utc),
        };
        self.draw.star_motion = render::StarMotion {
            earth_beta: self.epoch.earth_beta.map(to_f32),
            years: to_f32(self.epoch.years),
        };
        self.draw.bodies.clear();
        self.places = self.core.bodies.places(utc, self.observer);
        self.refresh_events(shown_ms);
        self.draw
            .bodies
            .extend(self.core.bodies.points(&self.places));
        let sun_altitude_rad =
            self.places[0]
                .filter(|_| self.atmosphere)
                .map_or(-FRAC_PI_2, |sun| {
                    rotate(self.horizontal_from_icrs, sun.direction)[2]
                        .clamp(-1.0, 1.0)
                        .asin()
                });
        self.limit_mag = atmosphere::display_limit(sun_altitude_rad);
        self.draw.limit_mag = to_f32(self.limit_mag);
        self.draw.sky_linear = atmosphere::sky_linear(sun_altitude_rad).map(to_f32);
        self.draw.ground_linear = atmosphere::ground_linear(sun_altitude_rad).map(to_f32);
        self.draw.atmosphere = self.atmosphere;
        self.draw.ground = self.ground;
        self.deadline_ns = self
            .tick_interval_ns()
            .and_then(|interval_ns| now_ns.checked_add(interval_ns));
        self.draw.camera = self.camera();
        self.place_labels(sun_altitude_rad);
        Some(&self.draw)
    }

    pub fn selected(&self) -> Option<Selected> {
        let target = self.selection?;
        let (icrs, v_mag) = match target {
            Target::Body(body) => {
                let index = astro::Body::ALL.iter().position(|&each| each == body)?;
                let place = self.places[index]?;
                (place.direction, place.v_mag)
            }
            Target::Star(index) => (
                self.core.star_direction(index, &self.epoch)?,
                self.core.star_v_mag(index)?,
            ),
        };
        let horizontal = apparent_horizontal(rotate(self.horizontal_from_icrs, icrs));
        Some(Selected {
            target,
            v_mag,
            altitude_rad: horizontal[2].atan2(horizontal[0].hypot(horizontal[1])),
            azimuth_rad: azimuth_rad(horizontal).rem_euclid(TAU),
            events: self
                .events
                .filter(|&(of, ..)| of == target)
                .map_or_else(Events::default, |(.., events)| events),
        })
    }

    pub fn time(&self) -> TimeState {
        self.clock.state()
    }

    pub fn find_time(&self, jump: TimeJump) -> Option<i64> {
        let from_ms = self.time().unix_ms;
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
        match jump {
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
        }
    }

    pub fn label_requests(&self) -> &[u32] {
        &self.requests
    }

    pub fn label_text(&self, id: u32) -> Option<LabelText<'_>> {
        let index = usize::try_from(id).ok()?;
        match index.checked_sub(BODY_COUNT) {
            None => astro::Body::ALL.get(index).copied().map(LabelText::Body),
            Some(star) => self.core.star(star)?.name.map(LabelText::Name),
        }
    }

    pub fn add_label(&mut self, id: u32, width_px: u32, height_px: u32) -> Option<AtlasRect> {
        self.label_text(id)?;
        let Some(rect) = self.atlas.insert(id, width_px, height_px) else {
            self.rejected.insert(id);
            return None;
        };
        self.dirty = true;
        Some(rect)
    }

    pub fn clear_labels(&mut self) {
        self.atlas.clear();
        self.dirty = true;
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    pub fn star_points(&self) -> &[render::PointInstance] {
        &self.core.star_points
    }

    pub fn next_frame_ns(&self) -> Option<u64> {
        self.deadline_ns
    }

    pub fn redraw_at(&mut self, now_ns: u64) {
        self.deadline_ns = Some(now_ns);
    }

    pub fn is_animating(&self) -> bool {
        self.glide.is_some()
    }

    fn refresh_events(&mut self, shown_ms: i64) {
        let Some(target) = self.selection else {
            return;
        };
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
        match target {
            Target::Body(body) => Some(Sight::Body(body)),
            Target::Star(index) => self.core.star_vectors(index).map(|star| Sight::Star {
                star,
                epoch_jd: STAR_EPOCH_JD,
            }),
        }
    }

    fn step_glide(&mut self, now_ns: u64) {
        let Some(mut glide) = self.glide else {
            return;
        };
        self.dirty = true;
        if let Some(last_ns) = glide.last_ns {
            let dt_s = now_ns.saturating_sub(last_ns) as f64 / 1e9;
            let decay = (-dt_s / GLIDE_DECAY_S).exp();
            let travel_s = GLIDE_DECAY_S * (1.0 - decay);
            let [velocity_x, velocity_y] = glide.velocity_px_per_s;
            let centre_px = [
                f64::from(self.width_px) / 2.0,
                f64::from(self.height_px) / 2.0,
            ];
            if let (Some(anchor), Some(pixels_per_unit)) =
                (self.unproject(centre_px), self.pixels_per_unit())
            {
                let speed_px_per_s = velocity_x.hypot(velocity_y);
                let turn_rad = (2.0 * speed_px_per_s * travel_s / pixels_per_unit).min(FRAC_PI_2);
                let step_s = pixels_per_unit * (turn_rad / 2.0).tan() / speed_px_per_s;
                self.solve(
                    anchor,
                    [
                        centre_px[0] + velocity_x * step_s,
                        centre_px[1] + velocity_y * step_s,
                    ],
                );
            }
            glide.velocity_px_per_s = [velocity_x * decay, velocity_y * decay];
        }
        glide.last_ns = Some(now_ns);
        let [velocity_x, velocity_y] = glide.velocity_px_per_s;
        self.glide = (velocity_x.hypot(velocity_y) >= GLIDE_STOP_DP_PER_S * self.pixels_per_dp)
            .then_some(glide);
    }

    fn place_labels(&mut self, sun_altitude_rad: f64) {
        self.draw.labels.clear();
        self.requests.clear();
        self.placed_px.clear();
        let [body_label_linear, star_label_linear] =
            [BODY_LABEL_LINEAR, STAR_LABEL_LINEAR].map(|night_linear| {
                atmosphere::label_linear(night_linear, sun_altitude_rad).map(to_f32)
            });
        let body_v_mag =
            |index: usize| self.places[index].map_or(f64::INFINITY, |place| place.v_mag);
        let mut order: [usize; BODY_COUNT] = std::array::from_fn(|index| index);
        order.sort_unstable_by(|&a, &b| body_v_mag(a).total_cmp(&body_v_mag(b)));
        let mut bodies = order
            .into_iter()
            .filter_map(|index| {
                let place = self.places[index]?;
                Some((
                    u32::try_from(index).ok()?,
                    place.direction,
                    place.v_mag,
                    body_label_linear,
                ))
            })
            .peekable();
        let limit_mag = labels::label_limit_mag(self.fov_rad).min(self.limit_mag);
        let mut stars = self
            .core
            .names
            .iter()
            .map_while(|&(index, _)| {
                let v_mag = self
                    .core
                    .star_v_mag(index)
                    .filter(|&v_mag| v_mag <= limit_mag)?;
                Some((
                    u32::try_from(BODY_COUNT + index).ok()?,
                    self.core.star_direction(index, &self.epoch)?,
                    v_mag,
                    star_label_linear,
                ))
            })
            .peekable();
        let candidates = std::iter::from_fn(|| match (bodies.peek(), stars.peek()) {
            (Some(body), Some(star)) if star.2 < body.2 => stars.next(),
            (Some(_), _) => bodies.next(),
            (None, _) => stars.next(),
        });
        let screen = [f64::from(self.width_px), f64::from(self.height_px)];
        for (id, icrs, v_mag, color_linear) in candidates {
            if self.draw.labels.len() == MAX_LABELS {
                break;
            }
            if !self.visible(icrs, v_mag) {
                continue;
            }
            let Some(anchor_px) = self.screen_px(icrs) else {
                continue;
            };
            if (0..2).any(|axis| !(0.0..=screen[axis]).contains(&anchor_px[axis])) {
                continue;
            }
            let Some(rect) = self.atlas.get(id) else {
                if self.requests.len() < MAX_LABEL_REQUESTS && !self.rejected.contains(&id) {
                    self.requests.push(id);
                }
                continue;
            };
            let size_px = [f64::from(rect.width_px), f64::from(rect.height_px)];
            let offset_px = [
                (f64::from(crate::appearance(v_mag).0) / 2.0 + LABEL_GAP_DP) * self.pixels_per_dp,
                -size_px[1] / 2.0,
            ];
            let left_px = anchor_px[0] + offset_px[0];
            let top_px = anchor_px[1] + offset_px[1];
            let label_px = [left_px, top_px, left_px + size_px[0], top_px + size_px[1]];
            if self
                .placed_px
                .iter()
                .any(|&placed_px| labels::overlaps(placed_px, label_px))
            {
                continue;
            }
            self.placed_px.push(label_px);
            self.draw.labels.push(LabelInstance {
                direction: icrs.map(to_f32),
                offset_px: offset_px.map(to_f32),
                size_px: size_px.map(to_f32),
                atlas_px: [rect.x_px, rect.y_px].map(|corner_px| to_f32(f64::from(corner_px))),
                color_linear,
            });
        }
    }

    fn visible(&self, icrs: [f64; 3], v_mag: f64) -> bool {
        let extinction_mag = if self.atmosphere {
            let altitude_rad = self.drawn_horizontal(icrs)[2].clamp(-1.0, 1.0).asin();
            atmosphere::extinction_mag(altitude_rad.abs())
        } else {
            0.0
        };
        v_mag + extinction_mag < self.limit_mag
    }

    fn drawn_horizontal(&self, icrs: [f64; 3]) -> [f64; 3] {
        let horizontal = rotate(self.horizontal_from_icrs, icrs);
        if self.atmosphere {
            apparent_horizontal(horizontal)
        } else {
            horizontal
        }
    }

    fn screen_px(&self, icrs: [f64; 3]) -> Option<[f64; 2]> {
        let horizontal = self.drawn_horizontal(icrs);
        if self.ground && horizontal[2] < 0.0 {
            return None;
        }
        self.project(horizontal)
    }

    fn solve(&mut self, anchor: [f64; 3], finger_px: [f64; 2]) {
        let Some(view) = self.view_direction(finger_px) else {
            return;
        };
        let radius = view[1].hypot(view[2]);
        let phase_rad = view[2].atan2(view[1]);
        if radius > 0.0 && anchor[2].abs() <= radius {
            let half_rad = (anchor[2] / radius).acos();
            let current_rad = self.altitude_rad;
            let offset_from_current =
                |root_rad: f64| (root_rad - current_rad + PI).rem_euclid(TAU) - PI;
            let mut offset_rad = offset_from_current(half_rad - phase_rad);
            let other_rad = offset_from_current(-half_rad - phase_rad);
            if other_rad.abs() < offset_rad.abs() {
                offset_rad = other_rad;
            }
            self.altitude_rad = current_rad + offset_rad;
        }
        self.altitude_rad = self.altitude_rad.clamp(-FRAC_PI_2, FRAC_PI_2);
        let world = view_to_world(&world_to_view(0.0, self.altitude_rad), view);
        self.azimuth_rad = (azimuth_rad(anchor) - azimuth_rad(world)).rem_euclid(TAU);
        self.dirty = true;
    }

    fn camera(&self) -> render::Camera {
        render::Camera {
            world_to_view: multiply(
                world_to_view(self.azimuth_rad, self.altitude_rad),
                self.horizontal_from_icrs,
            )
            .map(|row| row.map(to_f32)),
            fov_rad: to_f32(self.fov_rad),
            zenith_view: world_to_view(self.azimuth_rad, self.altitude_rad)
                .map(|row| to_f32(row[2])),
        }
    }

    fn tick_interval_ns(&self) -> Option<u64> {
        let pixels_per_unit = self.pixels_per_unit()?;
        let corner_px = f64::from(self.width_px).hypot(f64::from(self.height_px)) / 2.0;
        let fastest_px_per_rad =
            pixels_per_unit / 2.0 * (1.0 + (corner_px / pixels_per_unit).powi(2));
        let interval_s = TICK_PX
            / (EARTH_ROTATION_RAD_PER_S * fastest_px_per_rad * self.clock.state().rate.abs());
        let interval = std::time::Duration::try_from_secs_f64(interval_s).ok()?;
        u64::try_from(interval.as_nanos()).ok()
    }

    fn pixels_per_unit(&self) -> Option<f64> {
        let shorter_px = self.width_px.min(self.height_px);
        (shorter_px > 0).then(|| f64::from(shorter_px) / 2.0 / (self.fov_rad / 4.0).tan())
    }

    fn project(&self, world: [f64; 3]) -> Option<[f64; 2]> {
        let pixels_per_unit = self.pixels_per_unit()?;
        let [x, y, z] = rotate(world_to_view(self.azimuth_rad, self.altitude_rad), world);
        if z > 0.99 {
            return None;
        }
        Some([
            f64::from(self.width_px) / 2.0 + pixels_per_unit * x / (1.0 - z),
            f64::from(self.height_px) / 2.0 - pixels_per_unit * y / (1.0 - z),
        ])
    }

    fn unproject(&self, screen_px: [f64; 2]) -> Option<[f64; 3]> {
        let view = self.view_direction(screen_px)?;
        Some(view_to_world(
            &world_to_view(self.azimuth_rad, self.altitude_rad),
            view,
        ))
    }

    fn view_direction(&self, screen_px: [f64; 2]) -> Option<[f64; 3]> {
        let pixels_per_unit = self.pixels_per_unit()?;
        let x = (screen_px[0] - f64::from(self.width_px) / 2.0) / pixels_per_unit;
        let y = (f64::from(self.height_px) / 2.0 - screen_px[1]) / pixels_per_unit;
        let radius_squared = x * x + y * y;
        let denominator = 1.0 + radius_squared;
        Some([
            2.0 * x / denominator,
            2.0 * y / denominator,
            (radius_squared - 1.0) / denominator,
        ])
    }
}

fn world_to_view(azimuth_rad: f64, altitude_rad: f64) -> [[f64; 3]; 3] {
    let (sin_az, cos_az) = azimuth_rad.sin_cos();
    let (sin_alt, cos_alt) = altitude_rad.sin_cos();
    [
        [-sin_az, -cos_az, 0.0],
        [-sin_alt * cos_az, sin_alt * sin_az, cos_alt],
        [-cos_alt * cos_az, cos_alt * sin_az, -sin_alt],
    ]
}

fn multiply(left: [[f64; 3]; 3], right: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    left.map(|row| {
        [0, 1, 2].map(|column| {
            row[0] * right[0][column] + row[1] * right[1][column] + row[2] * right[2][column]
        })
    })
}

fn view_to_world(world_to_view: &[[f64; 3]; 3], view: [f64; 3]) -> [f64; 3] {
    let [right, up, back] = world_to_view;
    [0, 1, 2].map(|axis| right[axis] * view[0] + up[axis] * view[1] + back[axis] * view[2])
}

fn rotate(matrix: [[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

pub(crate) fn apparent_horizontal(horizontal: [f64; 3]) -> [f64; 3] {
    let zenith = [0.0, 0.0, 1.0];
    let sin_alt = horizontal[2];
    if 1.0 - sin_alt.abs() < 1e-6 {
        return horizontal;
    }
    let cos_alt = (1.0 - sin_alt * sin_alt).sqrt();
    let (sin_r, cos_r) = astro::refraction_rad(sin_alt.asin()).sin_cos();
    [0, 1, 2].map(|axis| {
        horizontal[axis] * cos_r + (zenith[axis] - sin_alt * horizontal[axis]) / cos_alt * sin_r
    })
}

fn azimuth_rad(world: [f64; 3]) -> f64 {
    (-world[1]).atan2(world[0])
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the renderer takes f32 unit vectors, angles, sizes and colours"
)]
pub(crate) fn to_f32(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME_NS: u64 = 16_700_000;
    const EVENING_UNIX_MS: i64 = 1_796_760_000_000;

    fn wall_at(now_ns: u64) -> i64 {
        let Some(wall_ms) = i64::try_from(now_ns / 1_000_000)
            .ok()
            .and_then(|ms| EVENING_UNIX_MS.checked_add(ms))
        else {
            panic!("{now_ns} ns after the evening is out of range");
        };
        wall_ms
    }

    fn utc(unix_ms: i64) -> astro::Utc {
        let Some(utc) = astro::Utc::from_unix_ms(unix_ms) else {
            panic!("{unix_ms} ms is out of range");
        };
        utc
    }

    fn golden_core() -> Core {
        let Ok((core, _)) = crate::open_core(
            include_bytes!("../../skydata/tests/data/golden.syzp"),
            "Etc/UTC",
        ) else {
            panic!("the golden pack did not read");
        };
        core
    }

    fn sky(width_px: u32, height_px: u32, pixels_per_dp: f64) -> Sky {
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
        sky(1080, 2400, 2.625)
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
        let [x, y, z] = draw.bodies[0].direction.map(f64::from);
        assert!(
            (x + 1.0).abs() <= 1e-4 && y.abs() <= 1e-4 && z.abs() <= 1e-4,
            "{:?}",
            draw.bodies[0]
        );
    }

    #[test]
    fn frame_reuses_its_draw_list() {
        let mut sky = phone();
        let Some(draw) = sky.frame(0, wall_at(0)) else {
            panic!("the first frame did not draw");
        };
        let [pointer, capacity] = [draw.bodies.as_ptr() as usize, draw.bodies.capacity()];
        drag(&mut sky, [540.0, 1200.0], [440.0, 1200.0]);
        let Some(draw) = sky.frame(FRAME_NS, wall_at(FRAME_NS)) else {
            panic!("the drag did not draw");
        };
        assert_eq!(draw.bodies.as_ptr() as usize, pointer);
        assert_eq!(draw.bodies.capacity(), capacity);
        assert_eq!(draw.bodies.len(), BODY_COUNT);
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
    fn tick_interval_matches_hand_values() {
        for (fov_deg, expected_s) in [(90.0_f64, 5.2104), (1.0, 0.1108), (180.0, 3.6602)] {
            let mut sky = phone();
            sky.fov_rad = fov_deg.to_radians();
            let Some(interval_ns) = sky.tick_interval_ns() else {
                panic!("no interval at {fov_deg}°");
            };
            let interval_s = interval_ns as f64 / 1e9;
            assert!(
                (interval_s - expected_s).abs() <= 1e-3,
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
            world_to_view: multiply(
                world_to_view(sky.azimuth_rad, sky.altitude_rad),
                astro::horizontal_from_icrs(utc(wall_at(tick_ns)), crate::DEFAULT_OBSERVER),
            )
            .map(|row| row.map(to_f32)),
            fov_rad: to_f32(sky.fov_rad),
            zenith_view: world_to_view(sky.azimuth_rad, sky.altitude_rad).map(|row| to_f32(row[2])),
        };
        assert_eq!(ticked, expected);
        let hour_ns = tick_ns + 3_600_000_000_000;
        let Some(later) = sky.frame(hour_ns, wall_at(hour_ns)).map(|draw| draw.camera) else {
            panic!("an hour later did not draw");
        };
        let image_of_x = |camera: render::Camera| camera.world_to_view.map(|row| f64::from(row[0]));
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
            sky.fov_rad = fov_deg.to_radians();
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
                    let Some(world) = sky.unproject(pixel) else {
                        panic!("{pixel:?} did not unproject");
                    };
                    let icrs = view_to_world(&before, world);
                    let moved =
                        after.map(|row| row[0] * icrs[0] + row[1] * icrs[1] + row[2] * icrs[2]);
                    let Some(moved_px) = sky.project(moved) else {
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
        sky.azimuth_rad = 0.0;
        sky.altitude_rad = 0.0;
        sky.fov_rad = FRAC_PI_2;
        let angle_rad = 20.0_f64.to_radians();
        let cases = [
            ([1.0, 0.0, 0.0], [32.0, 32.0]),
            ([angle_rad.cos(), -angle_rad.sin(), 0.0], [45.622, 32.0]),
            ([angle_rad.cos(), angle_rad.sin(), 0.0], [18.378, 32.0]),
            ([angle_rad.cos(), 0.0, angle_rad.sin()], [32.0, 18.378]),
        ];
        for (world, expected_px) in cases {
            let Some(actual_px) = sky.project(world) else {
                panic!("{world:?} did not project");
            };
            assert_near(actual_px, expected_px, 1e-3);
        }
        let scale = 32.0 / (PI / 8.0).tan();
        let offset_px = (angle_rad / 2.0).tan() * scale;
        let Some(east_px) = sky.project(cases[1].0) else {
            panic!("east did not project");
        };
        assert_near(east_px, [32.0 + offset_px, 32.0], 1e-6);
    }

    #[test]
    fn landscape_projection_uses_the_shorter_side() {
        let mut sky = sky(128, 64, 1.0);
        sky.azimuth_rad = 0.0;
        sky.altitude_rad = 0.0;
        sky.fov_rad = FRAC_PI_2;
        let angle_rad = 20.0_f64.to_radians();
        let east = [angle_rad.cos(), -angle_rad.sin(), 0.0];
        let expected_px = [
            64.0 + 32.0 * (angle_rad / 2.0).tan() / (PI / 8.0).tan(),
            32.0,
        ];
        let Some(actual_px) = sky.project(east) else {
            panic!("east did not project");
        };
        assert_near(actual_px, expected_px, 1e-6);
        let Some(world) = sky.unproject(expected_px) else {
            panic!("east did not unproject");
        };
        for axis in 0..3 {
            assert!((world[axis] - east[axis]).abs() < 1e-9, "{world:?}");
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
                let Some(world) = sky.unproject(pixel) else {
                    panic!("{pixel:?} did not unproject");
                };
                let Some(back) = sky.project(world) else {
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
            let Some(anchor) = sky.unproject(start) else {
                panic!("the start did not unproject");
            };
            drag(&mut sky, start, end);
            let Some(actual) = sky.project(anchor) else {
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
        sky.altitude_rad = 80.0_f64.to_radians();
        sky.handle(Command::DragStart {
            x_px: 540.0,
            y_px: 1200.0,
        });
        for step in 1..=50 {
            sky.handle(Command::DragTo {
                x_px: 540.0,
                y_px: 1200.0 + 100.0 * f64::from(step),
            });
            assert!(sky.altitude_rad.abs() <= FRAC_PI_2, "{}", sky.altitude_rad);
            let camera = sky.camera();
            assert!(camera.fov_rad.is_finite());
            assert!(
                camera
                    .world_to_view
                    .iter()
                    .flatten()
                    .all(|value| value.is_finite())
            );
        }
        assert!(
            (sky.altitude_rad - FRAC_PI_2).abs() < 1e-9,
            "{}",
            sky.altitude_rad
        );
    }

    #[test]
    fn zoom_clamps_field_of_view() {
        let mut sky = phone();
        sky.handle(Command::Zoom { scale: 1e6 });
        assert!((sky.fov_rad - 1.0_f64.to_radians()).abs() < 1e-12);
        sky.handle(Command::Zoom { scale: 1e-6 });
        assert!((sky.fov_rad - PI).abs() < 1e-12);
    }

    #[test]
    fn pinch_keeps_focus_point_fixed() {
        let mut sky = phone();
        let focus = [300.0, 500.0];
        let Some(anchor) = sky.unproject(focus) else {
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
        let Some(actual) = sky.project(anchor) else {
            panic!("the anchor went behind the camera");
        };
        assert_near(actual, focus, 0.01);
        assert!((sky.fov_rad - 45.0_f64.to_radians()).abs() < 1e-12);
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
        let Some(world) = sky.unproject([740.0, 1200.0]) else {
            panic!("the probe did not unproject");
        };
        for index in 1..=3 {
            assert!(
                sky.frame(index * FRAME_NS, wall_at(index * FRAME_NS))
                    .is_some()
            );
        }
        let Some(moved) = sky.project(world) else {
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

    #[test]
    fn stall_finishes_the_glide_in_one_step() {
        let mut sky = phone();
        drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 1000.0,
            velocity_y_px_per_s: 0.0,
        });
        let start_ns = 1_000_000_000;
        assert!(sky.frame(start_ns, wall_at(start_ns)).is_some());
        assert!(
            sky.frame(start_ns + FRAME_NS, wall_at(start_ns + FRAME_NS))
                .is_some()
        );
        let Some(glide) = sky.glide else {
            panic!("the glide stopped early");
        };
        let velocity_px_per_s = glide.velocity_px_per_s[0];
        let centre = [540.0, 1200.0];
        let Some(anchor) = sky.unproject(centre) else {
            panic!("the centre did not unproject");
        };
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
                .world_to_view
                .iter()
                .flatten()
                .all(|value| value.is_finite())
        );
        let Some(moved) = sky.project(anchor) else {
            panic!("the anchor went behind the camera");
        };
        let Some(pixels_per_unit) = sky.pixels_per_unit() else {
            panic!("the phone has no viewport");
        };
        let travel_px = velocity_px_per_s * GLIDE_DECAY_S * (1.0 - (-10.0 / GLIDE_DECAY_S).exp());
        let expected_x = centre[0] + pixels_per_unit * (travel_px / pixels_per_unit).tan();
        assert_near(moved, [expected_x, centre[1]], 0.01);
        assert!(!sky.is_animating());
    }

    #[test]
    fn large_glide_step_turns_by_the_integrated_angle() {
        let mut sky = phone();
        drag(&mut sky, [540.0, 1200.0], [640.0, 1200.0]);
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 3000.0,
            velocity_y_px_per_s: 0.0,
        });
        assert!(draw_at(&mut sky, 0));
        let centre = [540.0, 1200.0];
        let Some(anchor) = sky.unproject(centre) else {
            panic!("the centre did not unproject");
        };
        assert!(draw_at(&mut sky, 300_000_000));
        let Some(pixels_per_unit) = sky.pixels_per_unit() else {
            panic!("the phone has no viewport");
        };
        let Some(moved) = sky.project(anchor) else {
            panic!("the anchor went behind the camera");
        };
        let turned_rad =
            2.0 * ((moved[0] - centre[0]).hypot(moved[1] - centre[1]) / pixels_per_unit).atan();
        let expected_rad =
            2.0 * 3000.0 * GLIDE_DECAY_S * (1.0 - (-0.3 / GLIDE_DECAY_S).exp()) / pixels_per_unit;
        assert!(
            (turned_rad - expected_rad).abs() <= 1e-4,
            "turned {}° instead of {}°",
            turned_rad.to_degrees(),
            expected_rad.to_degrees()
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
        let Some(before) = sky.unproject(centre) else {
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
                .world_to_view
                .iter()
                .flatten()
                .all(|value| value.is_finite())
        );
        let Some(after) = sky.unproject(centre) else {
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
        assert_eq!(sky.project([1.0, 0.0, 0.0]), None);
        assert_eq!(sky.unproject([0.0, 0.0]), None);
        drag(&mut sky, [540.0, 1200.0], [900.0, 300.0]);
        sky.handle(Command::Zoom { scale: 3.0 });
        assert_eq!(sky.camera(), before);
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
        sky.azimuth_rad = 0.0;
        sky.altitude_rad = 51.4769_f64.to_radians();
        sky.fov_rad = FRAC_PI_2;
        let Some(pixels_per_unit) = sky.pixels_per_unit() else {
            panic!("the phone has no viewport");
        };
        let [x, y, z] = sky.camera().world_to_view.map(|row| f64::from(row[2]));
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
        let zenith_view = phone().camera().zenith_view;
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
            .world_to_view
            .iter()
            .flatten()
            .zip(expected.world_to_view.iter().flatten())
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
                    .world_to_view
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

    fn sirius(sky: &Sky) -> [f64; 3] {
        let Some(direction) = sky.core().star_direction(0, &sky.epoch) else {
            panic!("core index 0 has no direction");
        };
        direction
    }

    fn tap_beside_sirius(sky: &mut Sky, offset_dp: f64) {
        tap_beside(sky, sirius(sky), offset_dp);
    }

    fn tap_beside(sky: &mut Sky, icrs: [f64; 3], offset_dp: f64) {
        let Some([x_px, y_px]) = sky.project(rotate(sky.horizontal_from_icrs, icrs)) else {
            panic!("{icrs:?} did not project");
        };
        sky.handle(Command::Select {
            x_px: x_px + offset_dp * sky.pixels_per_dp,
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
        assert!((selected.v_mag + 1.46).abs() <= 1e-3, "{selected:?}");
        let direction = sirius(&sky);
        let h = sky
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
    fn tap_selects_the_body_under_the_finger() {
        let mut sky = sky_at_the_tap();
        let Some(jupiter) = sky.places[4] else {
            panic!("Jupiter has no place");
        };
        tap_beside(&mut sky, jupiter.direction, 0.0);
        let Some(selected) = sky.selected() else {
            panic!("nothing is selected");
        };
        assert_eq!(selected.target, Target::Body(astro::Body::Jupiter));
        assert!(
            (selected.v_mag - jupiter.v_mag).abs() <= 1e-12 && selected.altitude_rad > 0.0,
            "{selected:?}"
        );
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
        sky.azimuth_rad = PI;
        sky.altitude_rad = (-51.5_f64).to_radians();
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

    fn sirius_label(sky: &Sky) -> render::LabelInstance {
        let direction = sirius(sky);
        let Some(label) = sky.draw.labels.iter().find(|label| {
            (0..3).all(|axis| (f64::from(label.direction[axis]) - direction[axis]).abs() <= 1e-7)
        }) else {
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
        let expected_px = [(5.5719 / 2.0 + 4.0) * 2.625, -10.0];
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
            let Some(px) = sky.screen_px(sirius(sky)) else {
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
        sky.altitude_rad = -FRAC_PI_2;
        sky.dirty = true;
        assert!(draw_at(&mut sky, now_ns + FRAME_NS));
        assert!(sky.draw.labels.is_empty(), "{:?}", sky.draw.labels);
        assert!(
            sky.label_requests().is_empty(),
            "{:?}",
            sky.label_requests()
        );
        let Some(sun) = sky.places[0] else {
            panic!("the Sun has no place");
        };
        assert!(sky.add_label(0, 60, 20).is_some());
        sky.azimuth_rad = azimuth_rad(rotate(sky.horizontal_from_icrs, sun.direction));
        sky.altitude_rad = 0.0;
        sky.dirty = true;
        assert!(draw_at(&mut sky, now_ns + 2 * FRAME_NS));
        let horizontal = rotate(sky.horizontal_from_icrs, sun.direction);
        let Some(sun_px) = sky.project(horizontal) else {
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
        let mut sky = sky_at_the_tap();
        sky.core.names.clear();
        for row in 0_u8..12 {
            for column in 0_u8..7 {
                let pixel = [
                    40.0 + 140.0 * f64::from(column),
                    200.0 + 80.0 * f64::from(row),
                ];
                let Some(horizontal) = sky.unproject(pixel) else {
                    panic!("{pixel:?} did not unproject");
                };
                let index = sky.core.stars.len();
                sky.core.stars.push(astro::StarVectors {
                    position: view_to_world(&sky.horizontal_from_icrs, horizontal),
                    motion_rad_per_year: [0.0; 3],
                });
                sky.core.v_mags.push(0.01 * f32::from(row * 7 + column));
                sky.core
                    .designations
                    .push(crate::Designation::GaiaDr3(index as u64));
                sky.core.names.push((index, "Star".into()));
            }
        }
        let mut now_ns = TAP_NS;
        for _ in 0..20 {
            now_ns += FRAME_NS;
            sky.dirty = true;
            assert!(draw_at(&mut sky, now_ns));
            let requests = sky.label_requests().to_vec();
            if sky.draw.labels.len() == MAX_LABELS {
                break;
            }
            for id in requests {
                assert!(sky.add_label(id, 60, 20).is_some(), "{id} was refused");
            }
        }
        assert_eq!(sky.draw.labels.len(), MAX_LABELS);
        assert!(
            sky.label_requests().is_empty(),
            "{:?}",
            sky.label_requests()
        );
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
        sky.altitude_rad = FRAC_PI_2;
        sky.fov_rad = PI;
        assert!(draw_at(&mut sky, EQUATOR_NIGHT_NS));
        let up = |icrs| rotate(sky.horizontal_from_icrs, icrs)[2] > 0.0;
        let bodies_up = sky
            .places
            .iter()
            .flatten()
            .filter(|place| up(place.direction));
        assert_eq!(bodies_up.count(), 8, "{:?}", sky.places);
        assert!(up(sirius(&sky)));
        assert_eq!(sky.label_requests().len(), 8, "{:?}", sky.label_requests());
    }

    #[test]
    fn labels_reuse_their_buffers() {
        let mut sky = sky_at_the_tap();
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
        let icrs = view_to_world(&sky.horizontal_from_icrs, [-cos_h, 0.0, sin_h]);
        assert!(sky.screen_px(icrs).is_some());
        let lifted_rad = altitude_rad(apparent_horizontal(rotate(sky.horizontal_from_icrs, icrs)));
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
            let Some(sun) = sky.places[0] else {
                panic!("the Sun has no place");
            };
            let sun_z = rotate(sky.horizontal_from_icrs, sun.direction)[2];
            let sirius_z = rotate(sky.horizontal_from_icrs, sirius(&sky))[2];
            if wanted(sun_z, sirius_z) {
                sky.altitude_rad = FRAC_PI_2;
                sky.fov_rad = PI;
                sky.dirty = true;
                assert!(draw_at(&mut sky, now_ns + FRAME_NS));
                return (sky, now_ns + FRAME_NS);
            }
        }
        panic!("no hour had the wanted Sun and Sirius");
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
    fn day_labels_turn_black() {
        let (mut sky, now_ns) = sky_when(|sun_z, _| sun_z > 10.0_f64.to_radians().sin());
        assert!(sky.add_label(0, 60, 20).is_some());
        assert!(draw_at(&mut sky, now_ns + FRAME_NS));
        let labels = &sky.draw.labels;
        assert!(
            !labels.is_empty()
                && labels.iter().all(|label| label
                    .color_linear
                    .iter()
                    .all(|channel| channel.abs() <= 1e-6)),
            "{labels:?}"
        );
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
        let with = sky.screen_px(sirius(&sky));
        switch(&mut sky, Command::SetAtmosphere { on: false });
        assert!((f64::from(sky.draw.limit_mag) - 8.0).abs() <= 1e-6);
        assert!(sky.draw.sky_linear.iter().all(|c| c.abs() <= 1e-9));
        assert!(!sky.draw.atmosphere && sky.draw.ground);
        let (Some(with), Some(without)) = (with, sky.screen_px(sirius(&sky))) else {
            panic!("Sirius is off the screen");
        };
        assert!((with[1] - without[1]).hypot(with[0] - without[0]) > 0.01);
        assert_near(
            without,
            sky.project(rotate(sky.horizontal_from_icrs, sirius(&sky)))
                .unwrap_or_default(),
            1e-9,
        );
        tap_beside_sirius(&mut sky, 10.0);
        selected_star(&sky);
        switch(&mut sky, Command::SetAtmosphere { on: true });
        assert!(sky.draw.limit_mag < -8.0 && sky.draw.atmosphere);
    }

    #[test]
    fn the_card_describes_the_real_sky_without_an_atmosphere() {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        let with = selected_star(&sky);
        sky.handle(Command::SetAtmosphere { on: false });
        assert!(draw_at(&mut sky, TAP_NS + FRAME_NS));
        let without = selected_star(&sky);
        assert!((with.altitude_rad - without.altitude_rad).abs() <= 1e-12);
        assert_eq!(with.events, without.events);
    }

    #[test]
    fn without_a_ground_objects_below_the_horizon_are_shown() {
        let (mut sky, _) =
            sky_when(|sun_z, sirius_z| sun_z < (-18.0_f64).to_radians().sin() && sirius_z < -0.5);
        sky.altitude_rad = -FRAC_PI_2;
        assert!(sky.screen_px(sirius(&sky)).is_none());
        switch(&mut sky, Command::SetGround { on: false });
        assert!(!sky.draw.ground && sky.draw.atmosphere);
        assert!(sky.label_requests().contains(&9), "{:?}", sky.requests);
        tap_beside_sirius(&mut sky, 10.0);
        assert!(selected_star(&sky).altitude_rad < 0.0);
        switch(&mut sky, Command::SetGround { on: true });
        assert!(!sky.label_requests().contains(&9));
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
            view_to_world(&sky.horizontal_from_icrs, [cos_h, 0.0, sin_h])
        };
        assert!(!sky.visible(at_apparent(1.0), 6.0));
        assert!(sky.visible(at_apparent(45.0), 6.0));
    }

    fn sky_with_sirius() -> Sky {
        let mut sky = sky_at_the_tap();
        tap_beside_sirius(&mut sky, 10.0);
        assert!(draw_at(&mut sky, TAP_NS));
        sky
    }

    fn show(sky: &mut Sky, unix_ms: i64) {
        sky.handle(Command::SetTime { unix_ms });
        assert!(draw_at(sky, TAP_NS));
    }

    fn body_altitude_deg(sky: &mut Sky, body: astro::Body, unix_ms: i64) -> f64 {
        show(sky, unix_ms);
        let Some(place) = astro::Body::ALL
            .iter()
            .position(|&each| each == body)
            .and_then(|index| sky.places[index])
        else {
            panic!("{body:?} has no place");
        };
        rotate(sky.horizontal_from_icrs, place.direction)[2]
            .asin()
            .to_degrees()
    }

    fn found(sky: &Sky, jump: TimeJump) -> i64 {
        let Some(unix_ms) = sky.find_time(jump) else {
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
            rotate(sky.horizontal_from_icrs, sirius(&sky))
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
            },
            Command::ShiftTime { by_ms: 1 },
            Command::SetRate { rate: 60.0 },
            Command::Now,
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
        assert_eq!(sky_at_the_tap().find_time(TimeJump::Highest), None);
        let mut sky = sky_with_sirius();
        let unix_ms = found(&sky, TimeJump::Highest);
        show(&mut sky, unix_ms);
        let [_, west, up] = rotate(sky.horizontal_from_icrs, sirius(&sky));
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
        assert_eq!(sky.find_time(TimeJump::Highest), None);
    }

    #[test]
    fn jumps_search_from_shown_time() {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::ShiftTime { by_ms: 172_800_000 });
        assert!(draw_at(&mut sky, TAP_NS));
        let shown_ms = wall_at(TAP_NS) + 172_800_000;
        let unix_ms = found(&sky, TimeJump::Sunset);
        assert!(
            (shown_ms + 1..=shown_ms + almanac::WINDOW_MS).contains(&unix_ms),
            "{unix_ms} from {shown_ms}"
        );
    }

    #[test]
    fn no_darkness_near_the_pole() {
        let mut sky = sky_at_the_tap();
        sky.handle(Command::SetObserver {
            observer: observer_at(89.0, 0.0),
        });
        assert!(draw_at(&mut sky, TAP_NS));
        assert_eq!(sky.find_time(TimeJump::Darkness), None);
        assert!(sky.find_time(TimeJump::Sunset).is_some());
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
                let unix_ms = sky.find_time(jump);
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
}
