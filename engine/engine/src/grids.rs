use std::f64::consts::{FRAC_PI_2, PI, TAU};

use astro::{multiply, rotate};
use render::{ArcInstance, LensInstance};

use crate::atmosphere;
use crate::camera::Camera;
use crate::fades::Layer;
use crate::labels::Spot;
use crate::scene::{Scene, true_horizontal};
use crate::{to_f32, to_i32};

const PARALLEL_STEPS_ARCMIN: [i32; 7] = [600, 300, 120, 60, 30, 12, 6];
const AZIMUTH_STEPS_ARCMIN: [i32; 8] = [900, 300, 120, 60, 30, 12, 6, 3];
const HOUR_STEPS_ARCMIN: [i32; 6] = [900, 300, 150, 75, 30, 15];
const FEWEST_LINES: f64 = 4.0;
const EIGHTH_TURN_ARCMIN: i32 = 2_700;
const QUARTER_TURN_ARCMIN: i32 = 5_400;
const TURN_ARCMIN: i32 = 21_600;
const REACH_MARGIN: f64 = 1.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GridKind {
    Azimuthal,
    Equatorial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridMark {
    Azimuth,
    Height,
    Hour,
    Declination,
}

const MARKS: [GridMark; 4] = [
    GridMark::Azimuth,
    GridMark::Height,
    GridMark::Hour,
    GridMark::Declination,
];
const FIRST_MARK_ID: u32 = 1 << 31;
const MARK_IDS: u32 = 1 << 16;
const EDGE_SAMPLES: u32 = 48;
const FEWEST_MARKS: u32 = 2;
const EDGE_GAP_DP: f64 = 14.0;
const NUMBER_MIDDLE_DP: f64 = 30.0;
const HIGHEST_MARK_DP: f64 = 40.0;
const LEAST_ROOM_DP: f64 = 120.0;
const HORIZON_ERROR: f64 = 1e-3;

fn mark_id(mark: GridMark, arcmin: i32) -> Option<u32> {
    let kind = u32::try_from(MARKS.iter().position(|&each| each == mark)?).ok()?;
    let value = u32::try_from(arcmin + QUARTER_TURN_ARCMIN).ok()?;
    Some(FIRST_MARK_ID + kind * MARK_IDS + value)
}

pub(crate) fn mark(id: u32) -> Option<(GridMark, i32)> {
    let id = id.checked_sub(FIRST_MARK_ID)?;
    let mark = *MARKS.get(usize::try_from(id / MARK_IDS).ok()?)?;
    let arcmin = i32::try_from(id % MARK_IDS).ok()? - QUARTER_TURN_ARCMIN;
    Some((mark, arcmin))
}

pub(crate) fn rank(id: u32) -> u8 {
    match mark(id) {
        Some((GridMark::Azimuth, arcmin)) if arcmin % EIGHTH_TURN_ARCMIN == 0 => 0,
        Some((_, arcmin)) if arcmin % AZIMUTH_STEPS_ARCMIN[0] == 0 => 1,
        _ => 2,
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PlacedMark {
    pub(crate) id: u32,
    pub(crate) px: [f64; 2],
    pub(crate) spot: Spot,
    pub(crate) on_ground: bool,
}

#[derive(Clone, Copy, Debug)]
struct Ink {
    strength: f64,
    half_width_dp: f32,
    period_dp: f64,
    dash_share: f32,
}

const HORIZON: Ink = Ink {
    strength: 0.5,
    half_width_dp: 0.6,
    period_dp: 0.0,
    dash_share: 1.0,
};
const CELESTIAL_EQUATOR: Ink = Ink {
    period_dp: 12.0,
    dash_share: 0.58,
    ..HORIZON
};
const AZIMUTHAL: Ink = Ink {
    strength: 0.17,
    half_width_dp: 0.5,
    ..HORIZON
};
const EQUATORIAL: Ink = Ink {
    strength: 0.34,
    half_width_dp: 0.5,
    period_dp: 7.0,
    dash_share: 0.29,
};

#[derive(Clone, Copy)]
pub(crate) struct Grid {
    pub(crate) kind: GridKind,
    pub(crate) amount: f64,
    pub(crate) from_horizontal: [[f64; 3]; 3],
    pub(crate) parallel_step: i32,
    pub(crate) meridian_step: i32,
    up_rad: [f64; 2],
    across_rad: [f64; 2],
}

fn step(steps: &[i32], extent_rad: f64) -> i32 {
    let extent_arcmin = extent_rad.to_degrees() * 60.0;
    let fits = |&step: &i32| extent_arcmin / f64::from(step) >= FEWEST_LINES;
    let finest = steps.last().copied().unwrap_or(TURN_ARCMIN);
    steps.iter().copied().find(fits).unwrap_or(finest)
}

fn rad(arcmin: i32) -> f64 {
    (f64::from(arcmin) / 60.0).to_radians()
}

impl Grid {
    pub(crate) fn new(kind: GridKind, amount: f64, scene: &Scene, camera: &Camera) -> Option<Self> {
        let from_horizontal = match kind {
            GridKind::Azimuthal => [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]],
            GridKind::Equatorial => {
                let icrs_from_horizontal: [[f64; 3]; 3] = std::array::from_fn(|row| {
                    std::array::from_fn(|column| scene.horizontal_from_icrs[column][row])
                });
                multiply(scene.vantage.equator_from_icrs, icrs_from_horizontal)
            }
        };
        let centre_px = [camera.width_px, camera.height_px].map(|side_px| f64::from(side_px) / 2.0);
        let [longitude_rad, latitude_rad] =
            coordinates_rad(kind, &from_horizontal, camera, centre_px)?;
        let half_diagonal = centre_px[0].hypot(centre_px[1]) / camera.pixels_per_unit()?;
        let reach_rad = 2.0 * half_diagonal.atan() * REACH_MARGIN;
        let aside_rad = if reach_rad + latitude_rad.abs() < FRAC_PI_2 {
            (reach_rad.sin() / latitude_rad.cos()).min(1.0).asin()
        } else {
            PI
        };
        let meridian_steps: &[i32] = match kind {
            GridKind::Azimuthal => &AZIMUTH_STEPS_ARCMIN,
            GridKind::Equatorial => &HOUR_STEPS_ARCMIN,
        };
        Some(Self {
            kind,
            amount,
            from_horizontal,
            parallel_step: step(&PARALLEL_STEPS_ARCMIN, camera.fov_rad),
            meridian_step: step(
                meridian_steps,
                camera.fov_rad / latitude_rad.cos().max(1e-6),
            ),
            up_rad: [latitude_rad - reach_rad, latitude_rad + reach_rad],
            across_rad: [longitude_rad - aside_rad, longitude_rad + aside_rad],
        })
    }

    pub(crate) fn add_arcs(&self, scene: &Scene, camera: &Camera, arcs: &mut Vec<ArcInstance>) {
        let Some(px_per_rad) = camera.fastest_px_per_rad() else {
            return;
        };
        let view_from_horizontal = camera.view_from_horizontal();
        let axis = |index: usize| rotate(view_from_horizontal, self.from_horizontal[index]);
        let [x, y, pole] = [axis(0), axis(1), axis(2)];
        let arc =
            |centre: [f64; 3], cosine: [f64; 3], sine: [f64; 3], span_rad: [f64; 2], ink: Ink| {
                let radius = astro::dot(cosine, cosine).sqrt();
                let px_per_turn = TAU * radius * px_per_rad;
                let dashes_per_turn = if ink.period_dp > 0.0 {
                    (px_per_turn / (ink.period_dp * camera.pixels_per_dp))
                        .max(1.0)
                        .log2()
                        .round()
                        .exp2()
                } else {
                    0.0
                };
                let dashes_per_rad = dashes_per_turn / TAU;
                let middle_rad = f64::midpoint(span_rad[0], span_rad[1]);
                let (sin, cos) = middle_rad.sin_cos();
                ArcInstance {
                    centre: centre.map(to_f32),
                    cosine: [0, 1, 2].map(|axis| to_f32(cosine[axis] * cos + sine[axis] * sin)),
                    sine: [0, 1, 2].map(|axis| to_f32(sine[axis] * cos - cosine[axis] * sin)),
                    half_span_rad: to_f32(self.amount * (span_rad[1] - span_rad[0]) / 2.0),
                    dashes_per_rad: to_f32(dashes_per_rad),
                    first_dash: to_f32((middle_rad * dashes_per_rad).rem_euclid(1.0)),
                    dash_share: ink.dash_share,
                    alpha: to_f32(atmosphere::grid_alpha(ink.strength, scene.sun_altitude_rad)),
                    half_width_dp: ink.half_width_dp,
                    refracted: self.kind == GridKind::Equatorial,
                }
            };
        let (main, other) = match self.kind {
            GridKind::Azimuthal => (HORIZON, AZIMUTHAL),
            GridKind::Equatorial => (CELESTIAL_EQUATOR, EQUATORIAL),
        };
        for arcmin in multiples(self.parallel_step, self.up_rad) {
            if arcmin.abs() >= QUARTER_TURN_ARCMIN {
                continue;
            }
            let (sin, cos) = rad(arcmin).sin_cos();
            let ink = if arcmin == 0 { main } else { other };
            arcs.push(arc(
                pole.map(|part| part * sin),
                x.map(|part| part * cos),
                y.map(|part| part * cos),
                self.across_rad,
                ink,
            ));
        }
        let quarter = rad(QUARTER_TURN_ARCMIN);
        for arcmin in self.meridians() {
            let end_rad = if arcmin % QUARTER_TURN_ARCMIN == 0 {
                quarter
            } else {
                quarter - rad(self.parallel_step)
            };
            let span_rad = self
                .up_rad
                .map(|latitude_rad| latitude_rad.clamp(-end_rad, end_rad));
            if span_rad[0] >= span_rad[1] {
                continue;
            }
            let (sin, cos) = rad(arcmin).sin_cos();
            arcs.push(arc(
                [0.0; 3],
                std::array::from_fn(|axis| x[axis] * cos + y[axis] * sin),
                pole,
                span_rad,
                other,
            ));
        }
    }

    fn meridians(&self) -> impl Iterator<Item = i32> + use<> {
        let most = usize::try_from(TURN_ARCMIN / self.meridian_step).unwrap_or(0);
        multiples(self.meridian_step, self.across_rad).take(most)
    }

    pub(crate) fn place_marks(
        &self,
        scene: &Scene,
        camera: &Camera,
        lenses: &[LensInstance],
        mut place: impl FnMut(PlacedMark),
    ) {
        let [width_px, height_px] = [camera.width_px, camera.height_px].map(f64::from);
        let dp = camera.pixels_per_dp;
        let [mut top_px, mut bottom_px] = [HIGHEST_MARK_DP * dp, height_px];
        for lens in lenses.iter().filter(|lens| lens.alpha > 0.0) {
            let [_, y_px, _, tall_px] = lens.rect_px.map(f64::from);
            if y_px + tall_px / 2.0 < height_px / 2.0 {
                top_px = top_px.max(y_px + tall_px);
            } else {
                bottom_px = bottom_px.min(y_px);
            }
        }
        let gap_px = EDGE_GAP_DP * dp;
        let [top_px, bottom_px] = [top_px + gap_px, bottom_px - gap_px];
        if bottom_px - top_px < LEAST_ROOM_DP * dp {
            return;
        }
        let middle_px = NUMBER_MIDDLE_DP * dp;
        let right_px = width_px - middle_px;
        let mut along = |mark, [from, to]: [[f64; 2]; 2], spot, shift_px| {
            let mut count = 0;
            self.crossings(scene, camera, mark, [from, to], |id, px| {
                count += 1;
                place(PlacedMark {
                    id,
                    px: [px[0] + shift_px, px[1]],
                    spot,
                    on_ground: false,
                });
            });
            count
        };
        let upright = |x_px: f64| [[x_px, top_px + middle_px], [x_px, bottom_px - middle_px]];
        let level = |y_px: f64| [[gap_px, y_px], [width_px - gap_px, y_px]];
        let to_edge_px = middle_px - gap_px;
        if self.kind == GridKind::Equatorial {
            let top = (level(top_px), [[-0.5, 0.0], [0.0, 0.0]], 0.0);
            let right = (upright(right_px), [[-1.0, 0.0], [-0.5, 0.0]], to_edge_px);
            for (mark, usual, other) in [
                (GridMark::Hour, top, right),
                (GridMark::Declination, right, top),
            ] {
                if along(mark, usual.0, usual.1, usual.2) < FEWEST_MARKS {
                    along(mark, other.0, other.1, other.2);
                }
            }
            return;
        }
        along(
            GridMark::Height,
            upright(middle_px),
            [[0.0, 0.0], [-0.5, 0.0]],
            -to_edge_px,
        );
        let horizon = |arcmin: i32| {
            let (sin, cos) = rad(arcmin).sin_cos();
            camera.project([cos, -sin, 0.0]).filter(|px| {
                (0.0..=width_px).contains(&px[0])
                    && (top_px..=bottom_px - middle_px).contains(&px[1])
            })
        };
        if self.meridians().all(|arcmin| horizon(arcmin).is_none()) {
            along(
                GridMark::Azimuth,
                level(bottom_px - middle_px),
                [[-0.5, 0.0], [-1.0, 0.0]],
                0.0,
            );
            return;
        }
        for arcmin in self.meridians() {
            let id = mark_id(GridMark::Azimuth, arcmin.rem_euclid(TURN_ARCMIN));
            if let Some((px, id)) = horizon(arcmin).zip(id) {
                let behind = camera.unproject([px[0], px[1] + middle_px]);
                place(PlacedMark {
                    id,
                    px,
                    spot: [[-0.5, 0.0], [0.0, 0.0]],
                    on_ground: behind.is_some_and(|behind| scene.is_under_ground(behind)),
                });
            }
        }
    }

    fn crossings(
        &self,
        scene: &Scene,
        camera: &Camera,
        mark: GridMark,
        [from, to]: [[f64; 2]; 2],
        mut found: impl FnMut(u32, [f64; 2]),
    ) {
        let is_longitude = matches!(mark, GridMark::Azimuth | GridMark::Hour);
        let step = f64::from(if is_longitude {
            self.meridian_step
        } else {
            self.parallel_step
        });
        let px_at = |share: f64| [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * share);
        let steps_at = |sample: u32| {
            let px = px_at(f64::from(sample) / f64::from(EDGE_SAMPLES));
            let [longitude, latitude] =
                coordinates_rad(self.kind, &self.from_horizontal, camera, px)?;
            let angle_rad = if is_longitude { longitude } else { latitude };
            Some(angle_rad.to_degrees() * 60.0 / step)
        };
        let turn = f64::from(TURN_ARCMIN) / step;
        let mut next = steps_at(0);
        for sample in 0..EDGE_SAMPLES {
            let last = std::mem::replace(&mut next, steps_at(sample + 1));
            let Some((start, end)) = last.zip(next) else {
                continue;
            };
            let run = (end - start + turn / 2.0).rem_euclid(turn) - turn / 2.0;
            let [low, high] = [start.min(start + run), start.max(start + run)];
            if run.abs() > 2.0 {
                continue;
            }
            for index in to_i32(low.floor()) + 1..=to_i32(high.floor()) {
                let share = (f64::from(index) - start) / run;
                let px = px_at((f64::from(sample) + share) / f64::from(EDGE_SAMPLES));
                let covered = scene.layers.shows(Layer::Ground)
                    && camera.unproject(px).is_none_or(|horizontal| {
                        horizontal[2] < scene.ground_level - HORIZON_ERROR
                    });
                let arcmin = to_i32(f64::from(index) * step);
                let arcmin = if is_longitude {
                    arcmin.rem_euclid(TURN_ARCMIN)
                } else {
                    arcmin
                };
                if let Some(id) = mark_id(mark, arcmin).filter(|_| !covered) {
                    found(id, px);
                }
            }
        }
    }
}

fn coordinates_rad(
    kind: GridKind,
    from_horizontal: &[[f64; 3]; 3],
    camera: &Camera,
    px: [f64; 2],
) -> Option<[f64; 2]> {
    let horizontal = match kind {
        GridKind::Azimuthal => camera.unproject(px)?,
        GridKind::Equatorial => true_horizontal(camera.unproject(px)?),
    };
    let [x, y, z] = rotate(*from_horizontal, horizontal);
    Some([y.atan2(x), z.clamp(-1.0, 1.0).asin()])
}

fn multiples(step: i32, range_rad: [f64; 2]) -> impl Iterator<Item = i32> {
    let [from, to] = range_rad.map(|angle_rad| angle_rad.to_degrees() * 60.0 / f64::from(step));
    (to_i32(from.ceil())..=to_i32(to.floor())).map(move |index| index * step)
}

pub(crate) fn shown(scene: &Scene, camera: &Camera) -> impl Iterator<Item = Grid> {
    [
        (Layer::AzimuthalGrid, GridKind::Azimuthal),
        (Layer::EquatorialGrid, GridKind::Equatorial),
    ]
    .into_iter()
    .filter_map(|(layer, kind)| {
        if scene.layers.shows(layer) {
            Grid::new(kind, scene.layers.amount(layer), scene, camera)
        } else {
            None
        }
    })
}
