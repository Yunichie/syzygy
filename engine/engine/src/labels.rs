use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, PI};

use render::{AtlasRect, LabelInstance, MAX_LABELS};

use crate::camera::{Camera, rotate_back};
use crate::discs::{self, Drawn};
use crate::scene::Scene;
use crate::select::Target;
use crate::{BODY_COUNT, Core, atmosphere, deep_sky, to_f32};

const MAX_LABEL_REQUESTS: usize = 8;
pub(crate) const MAX_OBJECT_LABELS: usize = 48;
const MIN_NAME_FOV_RAD: f64 = PI / 12.0;
const NAME_SHIFTS: [f64; 4] = [1.1, -1.1, 2.2, -2.2];
const LABEL_GAP_DP: f64 = 4.0;
pub(crate) const BODY_LABEL_LINEAR: [f64; 3] = [0.60, 0.48, 0.30];
pub(crate) const STAR_LABEL_LINEAR: [f64; 3] = [0.30, 0.36, 0.48];
const CONSTELLATION_LABEL_LINEAR: [f64; 3] = [0.20, 0.34, 0.24];
const DEEP_SKY_LABEL_LINEAR: [f64; 3] = [0.24, 0.36, 0.36];
const LABELLED_ABOVE_LIMIT_MAG: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelText<'a> {
    Body(astro::Body),
    Name(&'a str),
    Constellation(&'a str),
}

pub(crate) fn label_limit_mag(fov_rad: f64) -> f64 {
    (2.0 + 5.0 * (FRAC_PI_2 / fov_rad).log10()).min(6.5)
}

pub(crate) fn text(core: &Core, id: u32) -> Option<LabelText<'_>> {
    match core.target(id)? {
        Target::Body(body) => Some(LabelText::Body(body)),
        Target::Star(index) => core.star(index)?.name.map(LabelText::Name),
        Target::Constellation(index) => {
            core.constellation_name(index).map(LabelText::Constellation)
        }
        Target::DeepSky(index) => core.deep_sky.title(index).map(LabelText::Name),
    }
}

#[derive(Clone, Copy, Debug)]
struct Candidate {
    id: u32,
    icrs: [f64; 3],
    anchor_px: [f64; 2],
    below_px: Option<f64>,
    color_linear: [f32; 3],
}

#[derive(Debug)]
pub(crate) struct Labels {
    atlas: Atlas,
    rejected: BTreeSet<u32>,
    requests: Vec<u32>,
    placed_px: Vec<[f64; 4]>,
    names: Vec<(f64, usize, Candidate)>,
}

impl Labels {
    pub(crate) fn new() -> Self {
        Self {
            atlas: Atlas::new(render::ATLAS_SIZE_PX),
            rejected: BTreeSet::new(),
            requests: Vec::with_capacity(MAX_LABEL_REQUESTS),
            placed_px: Vec::with_capacity(MAX_LABELS),
            names: Vec::with_capacity(usize::from(u8::MAX)),
        }
    }

    pub(crate) fn requests(&self) -> &[u32] {
        &self.requests
    }

    pub(crate) fn insert(
        &mut self,
        id: u32,
        width_px: u32,
        height_px: u32,
        may_clear: bool,
    ) -> Option<AtlasRect> {
        let rect = self.atlas.insert(id, width_px, height_px, may_clear);
        if rect.is_none() && !self.atlas.crowded_out.contains(&id) {
            self.rejected.insert(id);
        }
        rect
    }

    pub(crate) fn clear(&mut self) {
        self.atlas.clear();
    }

    pub(crate) fn place(
        &mut self,
        core: &Core,
        scene: &Scene,
        camera: &Camera,
        selection: Option<Target>,
        placed: &mut Vec<LabelInstance>,
    ) {
        placed.clear();
        self.requests.clear();
        self.placed_px.clear();
        let [
            body_label_linear,
            star_label_linear,
            name_linear,
            deep_sky_linear,
        ] = [
            BODY_LABEL_LINEAR,
            STAR_LABEL_LINEAR,
            CONSTELLATION_LABEL_LINEAR,
            DEEP_SKY_LABEL_LINEAR,
        ]
        .map(|night_linear| {
            atmosphere::label_linear(night_linear, scene.sun_altitude_rad).map(to_f32)
        });
        let body_v_mag =
            |index: usize| scene.places[index].map_or(f64::INFINITY, |place| place.v_mag);
        let mut order: [usize; BODY_COUNT] = std::array::from_fn(|index| index);
        order.sort_unstable_by(|&a, &b| body_v_mag(a).total_cmp(&body_v_mag(b)));
        let mut bodies = order
            .into_iter()
            .filter(|&index| !matches!(discs::drawn(scene, camera, index), Drawn::Hidden))
            .filter_map(|index| {
                let place = scene.places[index]?;
                Some((
                    u32::try_from(index).ok()?,
                    place.direction,
                    place.v_mag,
                    body_label_linear,
                ))
            })
            .filter(|&(_, icrs, v_mag, _)| scene.visible(icrs, v_mag))
            .peekable();
        let limit_mag = label_limit_mag(camera.fov_rad).min(scene.limit_mag);
        let centre_px = [camera.width_px, camera.height_px].map(|side_px| f64::from(side_px) / 2.0);
        let near = scene.near(camera, centre_px, centre_px[0].hypot(centre_px[1]));
        let mut stars = core
            .names
            .iter()
            .map_while(|&(index, _)| {
                let v_mag = core.star_v_mag(index).filter(|&v_mag| v_mag <= limit_mag)?;
                Some((index, v_mag))
            })
            .filter(|&(index, _)| {
                core.stars
                    .get(index)
                    .is_some_and(|star| near(star.position))
            })
            .filter_map(|(index, v_mag)| {
                Some((
                    u32::try_from(BODY_COUNT + index).ok()?,
                    core.star_direction(index, &scene.epoch)?,
                    v_mag,
                    star_label_linear,
                ))
            })
            .filter(|&(_, icrs, v_mag, _)| scene.visible(icrs, v_mag))
            .peekable();
        let deep_sky_limit_mag = deep_sky::limit_mag(camera.fov_rad) - LABELLED_ABOVE_LIMIT_MAG;
        let mut objects = core
            .deep_sky
            .visible(scene, deep_sky_limit_mag, &near)
            .filter_map(|(index, icrs, mag)| {
                Some((core.id(Target::DeepSky(index))?, icrs, mag, deep_sky_linear))
            })
            .peekable();
        let candidates = std::iter::from_fn(|| {
            let mag = |next: Option<&(u32, [f64; 3], f64, [f32; 3])>| {
                next.map_or(f64::INFINITY, |candidate| candidate.2)
            };
            let [body, star, object] = [mag(bodies.peek()), mag(stars.peek()), mag(objects.peek())];
            if object < star.min(body) {
                objects.next()
            } else if star < body {
                stars.next()
            } else {
                bodies.next()
            }
        });
        let ringed = selection.and_then(|target| core.id(target));
        let ring_clear_px = selection.map_or(0.0, |target| {
            discs::ring_radius_px(core, scene, camera, target) + LABEL_GAP_DP * camera.pixels_per_dp
        });
        let is_named = |id: u32| scene.switches.names || ringed == Some(id);
        let named = candidates.filter(|candidate| is_named(candidate.0));
        let shown = named.filter_map(|(id, icrs, v_mag, color_linear)| {
            Some((
                id,
                icrs,
                on_screen(scene, camera, icrs)?,
                v_mag,
                color_linear,
            ))
        });
        for (id, icrs, anchor_px, v_mag, color_linear) in shown.take(MAX_OBJECT_LABELS) {
            let gap_px = if ringed == Some(id) {
                ring_clear_px
            } else {
                let dot_px = f64::from(crate::appearance(v_mag).0) / 2.0 * camera.pixels_per_dp;
                let disc_px = core
                    .target(id)
                    .map_or(0.0, |target| discs::radius_px(core, scene, camera, target));
                dot_px.max(disc_px) + LABEL_GAP_DP * camera.pixels_per_dp
            };
            let candidate = Candidate {
                id,
                icrs,
                anchor_px,
                below_px: None,
                color_linear,
            };
            self.add(candidate, |_| gap_px, &[], |_| false, placed);
        }
        if camera.fov_rad < MIN_NAME_FOV_RAD || scene.line_alpha() <= 0.0 {
            return;
        }
        let mut names = std::mem::take(&mut self.names);
        names.clear();
        names.extend(
            core.constellations
                .label_directions
                .iter()
                .enumerate()
                .filter_map(|(index, &icrs)| {
                    let anchor_px = on_screen(scene, camera, icrs)?;
                    let from_centre_px =
                        (anchor_px[0] - centre_px[0]).hypot(anchor_px[1] - centre_px[1]);
                    let id = core
                        .id(Target::Constellation(index))
                        .filter(|&id| is_named(id))?;
                    let candidate = Candidate {
                        id,
                        icrs,
                        anchor_px,
                        below_px: (ringed == Some(id)).then_some(ring_clear_px),
                        color_linear: name_linear,
                    };
                    Some((from_centre_px, index, candidate))
                }),
        );
        names.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let most = placed.len() + MAX_LABELS - MAX_OBJECT_LABELS;
        for &(_, index, candidate) in &names {
            if placed.len() == most {
                break;
            }
            let inside = |px| {
                camera.unproject(px).is_some_and(|horizontal| {
                    if scene.switches.ground && horizontal[2] < 0.0 {
                        return false;
                    }
                    let icrs = rotate_back(&scene.horizontal_from_icrs, horizontal);
                    core.constellations.at(icrs) == Some(index)
                })
            };
            self.add(
                candidate,
                |width_px| -width_px / 2.0,
                &NAME_SHIFTS,
                inside,
                placed,
            );
        }
        self.names = names;
    }

    fn add(
        &mut self,
        candidate: Candidate,
        left_of: impl Fn(f64) -> f64,
        shifts: &[f64],
        may_shift_to: impl Fn([f64; 2]) -> bool,
        placed: &mut Vec<LabelInstance>,
    ) {
        let Candidate {
            id,
            icrs,
            anchor_px,
            below_px,
            color_linear,
        } = candidate;
        let Some(rect) = self.atlas.get(id) else {
            if self.requests.len() < MAX_LABEL_REQUESTS
                && !self.rejected.contains(&id)
                && !self.atlas.crowded_out.contains(&id)
            {
                self.requests.push(id);
            }
            return;
        };
        let size_px = [f64::from(rect.width_px), f64::from(rect.height_px)];
        let shifts = shifts
            .iter()
            .copied()
            .filter(|shift| may_shift_to([anchor_px[0], anchor_px[1] + shift * size_px[1]]));
        let free = std::iter::once(0.0).chain(shifts).find_map(|shift| {
            let offset_px = [
                left_of(size_px[0]),
                below_px.unwrap_or((shift - 0.5) * size_px[1]),
            ];
            let left_px = anchor_px[0] + offset_px[0];
            let top_px = anchor_px[1] + offset_px[1];
            let label_px = [left_px, top_px, left_px + size_px[0], top_px + size_px[1]];
            let blocked = self
                .placed_px
                .iter()
                .any(|&placed_px| overlaps(placed_px, label_px));
            (!blocked).then_some((offset_px, label_px))
        });
        let Some((offset_px, label_px)) = free else {
            return;
        };
        self.placed_px.push(label_px);
        placed.push(LabelInstance {
            direction: icrs.map(to_f32),
            offset_px: offset_px.map(to_f32),
            size_px: size_px.map(to_f32),
            atlas_px: [rect.x_px, rect.y_px].map(|corner_px| to_f32(f64::from(corner_px))),
            color_linear,
        });
    }
}

fn on_screen(scene: &Scene, camera: &Camera, icrs: [f64; 3]) -> Option<[f64; 2]> {
    let screen = [f64::from(camera.width_px), f64::from(camera.height_px)];
    scene
        .screen_px(camera, icrs)
        .filter(|px| (0..2).all(|axis| (0.0..=screen[axis]).contains(&px[axis])))
}

#[derive(Debug)]
struct Shelf {
    y_px: u32,
    height_px: u32,
    next_x_px: u32,
}

#[derive(Debug)]
struct Atlas {
    size_px: u32,
    shelves: Vec<Shelf>,
    rects: BTreeMap<u32, AtlasRect>,
    crowded_out: BTreeSet<u32>,
}

impl Atlas {
    pub(crate) fn new(size_px: u32) -> Self {
        Self {
            size_px,
            shelves: Vec::new(),
            rects: BTreeMap::new(),
            crowded_out: BTreeSet::new(),
        }
    }

    pub(crate) fn insert(
        &mut self,
        id: u32,
        width_px: u32,
        height_px: u32,
        may_clear: bool,
    ) -> Option<AtlasRect> {
        if width_px == 0 || height_px == 0 || width_px > self.size_px || height_px > self.size_px {
            return None;
        }
        let [x_px, y_px] = match self.place(width_px, height_px) {
            Some(corner) => corner,
            None if !may_clear => {
                self.crowded_out.insert(id);
                return None;
            }
            None => {
                self.clear();
                self.place(width_px, height_px)?
            }
        };
        let rect = AtlasRect {
            x_px,
            y_px,
            width_px,
            height_px,
        };
        self.rects.insert(id, rect);
        Some(rect)
    }

    pub(crate) fn get(&self, id: u32) -> Option<AtlasRect> {
        self.rects.get(&id).copied()
    }

    pub(crate) fn clear(&mut self) {
        self.shelves.clear();
        self.rects.clear();
        self.crowded_out.clear();
    }

    fn place(&mut self, width_px: u32, height_px: u32) -> Option<[u32; 2]> {
        let size_px = self.size_px;
        if let Some(shelf) = self
            .shelves
            .iter_mut()
            .find(|shelf| shelf.height_px >= height_px && shelf.next_x_px + width_px <= size_px)
        {
            let x_px = shelf.next_x_px;
            shelf.next_x_px += width_px + 1;
            return Some([x_px, shelf.y_px]);
        }
        let y_px = self
            .shelves
            .last()
            .map_or(0, |shelf| shelf.y_px + shelf.height_px + 1);
        if y_px + height_px > size_px {
            return None;
        }
        self.shelves.push(Shelf {
            y_px,
            height_px,
            next_x_px: width_px + 1,
        });
        Some([0, y_px])
    }
}

pub(crate) fn overlaps(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_limit_follows_the_zoom() {
        for (fov_rad, expected, tolerance) in [
            (std::f64::consts::PI, 0.49, 0.01),
            (std::f64::consts::FRAC_PI_2, 2.0, 1e-9),
            (10.0_f64.to_radians(), 6.5, 1e-9),
        ] {
            let actual = label_limit_mag(fov_rad);
            assert!(
                (actual - expected).abs() <= tolerance,
                "{actual} at {fov_rad} rad"
            );
        }
    }

    #[test]
    fn atlas_packs_rows_and_resets_when_full() {
        let mut atlas = Atlas::new(1024);
        for id in 0..100 {
            let expected = AtlasRect {
                x_px: id % 5 * 201,
                y_px: id / 5 * 51,
                width_px: 200,
                height_px: 50,
            };
            assert_eq!(atlas.insert(id, 200, 50, true), Some(expected));
            assert_eq!(atlas.get(id), Some(expected));
        }
        assert_eq!(
            atlas.insert(100, 200, 50, true),
            Some(AtlasRect {
                x_px: 0,
                y_px: 0,
                width_px: 200,
                height_px: 50,
            })
        );
        assert_eq!(atlas.get(0), None);
    }

    #[test]
    fn atlas_holds_every_label_at_double_font_scale() {
        let mut atlas = Atlas::new(render::ATLAS_SIZE_PX);
        for id in (0..).take(render::MAX_LABELS) {
            assert!(
                atlas.insert(id, 290, 90, true).is_some(),
                "{id} was refused"
            );
        }
        assert!(atlas.get(0).is_some());
    }

    #[test]
    fn atlas_rejects_oversized() {
        let mut atlas = Atlas::new(1024);
        assert_eq!(atlas.insert(1, 1025, 10, true), None);
        assert_eq!(atlas.insert(1, 10, 0, true), None);
    }

    #[test]
    fn overlap_is_exclusive_at_edges() {
        assert!(!overlaps([0.0, 0.0, 10.0, 10.0], [10.0, 0.0, 20.0, 10.0]));
        assert!(overlaps([0.0, 0.0, 10.0, 10.0], [9.0, 9.0, 20.0, 20.0]));
    }
}
