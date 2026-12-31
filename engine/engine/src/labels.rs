use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, PI};

use render::{AtlasRect, LabelInstance, LensInstance, LineInstance, MAX_LABELS};
use skydata::SatelliteKind;

use crate::bodies::BodyPlace;
use crate::camera::{Camera, rotate_back};
use crate::discs::{self, Drawn};
use crate::fades::Layer;
use crate::grids::{self, GridMark, PlacedMark};
use crate::satellites::SatelliteSpot;
use crate::scene::{Scene, true_horizontal};
use crate::select::Target;
use crate::tiles::TileView;
use crate::{BODY_COUNT, Core, atmosphere, to_f32};

const MAX_LABEL_REQUESTS: usize = 8;
pub(crate) const MAX_OBJECT_LABELS: usize = 48;
const MAX_NAME_LABELS: usize = 24;
const DIRECTION_NAME: f64 = 0.95;
const GRID_NUMBER: f64 = 0.62;
const MIN_NAME_FOV_RAD: f64 = PI / 12.0;
const OBJECT_SPOTS: [Spot; 4] = [
    [[0.0, 1.0], [-0.5, 0.0]],
    [[-1.0, -1.0], [-0.5, 0.0]],
    [[-0.5, 0.0], [0.0, 1.0]],
    [[-0.5, 0.0], [-1.0, -1.0]],
];
const CONSTELLATION_SPOTS: [Spot; 5] = [
    [[-0.5, 0.0], [-0.5, 0.0]],
    [[-0.5, 0.0], [0.6, 0.0]],
    [[-0.5, 0.0], [-1.6, 0.0]],
    [[-0.5, 0.0], [1.7, 0.0]],
    [[-0.5, 0.0], [-2.7, 0.0]],
];
const BODY_NAME: f64 = 1.0;
const DEEP_SKY_NAME: f64 = 0.62;
const MAX_ASTEROID_NAMES: usize = 20;
pub(crate) const CONSTELLATION_NAME: f64 = 0.75;
pub(crate) const CHOSEN_CONSTELLATION_NAME: f64 = 0.95;
const OTHER_CONSTELLATION_NAME: f64 = 0.4;
const WHITE_LINEAR: [f64; 3] = [1.0; 3];
pub(crate) const CONSTELLATION_INK_LINEAR: [f64; 3] = [0.397, 0.597, 1.0];
const BRIGHTEST_STAR_NAME: f64 = 0.92;
pub(crate) const FAINTEST_NAME: f64 = 0.46;
const BRIGHT_STAR_MAG: f64 = 1.6;
const NAME_FADE_DP: f64 = 14.0;
const LABELLED_ABOVE_LIMIT_MAG: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelStyle {
    Planet,
    BrightStar,
    FaintStar,
    Constellation,
    Grid,
    Direction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelText<'a> {
    Body(astro::Body),
    Name(&'a str),
    Constellation(&'a str),
    Satellite {
        number: u32,
        kind: SatelliteKind,
        name: &'a str,
    },
    Grid {
        mark: GridMark,
        arcmin: i32,
    },
}

pub(crate) fn label_limit_mag(fov_rad: f64) -> f64 {
    (2.0 + 5.0 * (FRAC_PI_2 / fov_rad).log10()).min(6.5)
}

pub(crate) fn text(core: &Core, id: u32) -> Option<LabelText<'_>> {
    if let Some((mark, arcmin)) = grids::mark(id) {
        return Some(LabelText::Grid { mark, arcmin });
    }
    match core.target(id)? {
        Target::Body(body) => Some(LabelText::Body(body)),
        Target::Star(index) => core.star(index)?.name.map(LabelText::Name),
        Target::Constellation(index) => {
            core.constellation_name(index).map(LabelText::Constellation)
        }
        Target::DeepSky(index) => core.deep_sky.title(index).map(LabelText::Name),
        Target::FaintStar(_) | Target::Galaxy(_) => None,
        Target::Asteroid(index) => {
            let title = core.asteroids.as_ref()?.title(index)?;
            Some(LabelText::Name(title))
        }
        Target::Satellite(index) => {
            let (satellite, name) = core.satellite(index)?;
            Some(LabelText::Satellite {
                number: satellite.number,
                kind: satellite.kind,
                name,
            })
        }
    }
}

pub(crate) fn style(core: &Core, id: u32) -> Option<LabelStyle> {
    if grids::mark(id).is_some() {
        return Some(if is_direction(id) {
            LabelStyle::Direction
        } else {
            LabelStyle::Grid
        });
    }
    Some(match core.target(id)? {
        Target::Body(_) => LabelStyle::Planet,
        Target::Satellite(index) if is_station(core, index) => LabelStyle::Planet,
        Target::Star(index) if core.star_v_mag(index)? < BRIGHT_STAR_MAG => LabelStyle::BrightStar,
        Target::Star(_)
        | Target::DeepSky(_)
        | Target::FaintStar(_)
        | Target::Asteroid(_)
        | Target::Galaxy(_)
        | Target::Satellite(_) => LabelStyle::FaintStar,
        Target::Constellation(_) => LabelStyle::Constellation,
    })
}

fn is_station(core: &Core, index: usize) -> bool {
    let known = core.satellite(index);
    known.is_some_and(|(satellite, _)| satellite.kind == SatelliteKind::Station)
}

fn is_direction(id: u32) -> bool {
    grids::rank(id) == 0
}

pub(crate) fn star_strength(v_mag: f64) -> f64 {
    (BRIGHTEST_STAR_NAME - 0.22 * (v_mag - 0.6)).clamp(FAINTEST_NAME, BRIGHTEST_STAR_NAME)
}

pub(crate) type Spot = [[f64; 2]; 2];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Surroundings<'a> {
    pub(crate) selection: Option<Target>,
    pub(crate) figure: Option<usize>,
    pub(crate) lenses: &'a [LensInstance],
    pub(crate) asteroids: &'a [(usize, BodyPlace)],
    pub(crate) satellites: &'a [SatelliteSpot],
}

#[derive(Clone, Copy, Debug)]
struct Candidate {
    id: u32,
    icrs: [f64; 3],
    anchor_px: [f64; 2],
    gap_px: f64,
    strength: f64,
    ink_linear: [f64; 3],
    shown: f64,
}

#[derive(Debug)]
pub(crate) struct Labels {
    atlas: Atlas,
    rejected: BTreeSet<u32>,
    requests: Vec<u32>,
    placed_px: Vec<[f64; 4]>,
    lines_px: Vec<[[f64; 2]; 2]>,
    knows_lines: bool,
    had_lines: bool,
    wanted: Vec<u32>,
    spots: Vec<(u32, usize)>,
    last_spots: Vec<(u32, usize)>,
    names: Vec<(f64, usize, Candidate)>,
    marks: Vec<PlacedMark>,
    stars: Vec<usize>,
    objects: Vec<usize>,
    held_view: TileView,
}

impl Labels {
    pub(crate) fn new() -> Self {
        Self {
            atlas: Atlas::new(render::ATLAS_SIZE_PX),
            rejected: BTreeSet::new(),
            requests: Vec::with_capacity(MAX_LABEL_REQUESTS),
            placed_px: Vec::with_capacity(MAX_LABELS),
            lines_px: Vec::new(),
            knows_lines: false,
            had_lines: false,
            wanted: Vec::with_capacity(MAX_LABELS),
            spots: Vec::with_capacity(MAX_LABELS),
            last_spots: Vec::with_capacity(MAX_LABELS),
            names: Vec::with_capacity(usize::from(u8::MAX)),
            marks: Vec::with_capacity(MAX_LABELS),
            stars: Vec::new(),
            objects: Vec::new(),
            held_view: TileView::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn rect(&self, id: u32) -> Option<AtlasRect> {
        self.atlas.get(id)
    }

    #[cfg(test)]
    pub(crate) fn forget_held(&mut self) {
        self.held_view = TileView::default();
    }

    pub(crate) fn requests(&self) -> &[u32] {
        &self.requests
    }

    pub(crate) fn insert(&mut self, id: u32, width_px: u32, height_px: u32) -> Option<AtlasRect> {
        let has_stale = self.atlas.rects.keys().any(|id| !self.wanted.contains(id));
        let rect = self.atlas.insert(id, width_px, height_px, has_stale);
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
        around: &Surroundings<'_>,
        placed: &mut Vec<LabelInstance>,
    ) {
        placed.clear();
        self.requests.clear();
        self.placed_px.clear();
        std::mem::swap(&mut self.spots, &mut self.last_spots);
        self.spots.clear();
        let may_be_on_screen = scene.may_be_on_screen(camera);
        let near = |direction| may_be_on_screen.as_ref().is_some_and(|may| may(direction));
        let body_v_mag =
            |index: usize| scene.places[index].map_or(f64::INFINITY, |place| place.v_mag);
        let mut order: [usize; BODY_COUNT] = std::array::from_fn(|index| index);
        order.sort_unstable_by(|&a, &b| body_v_mag(a).total_cmp(&body_v_mag(b)));
        let mut bodies = order
            .into_iter()
            .filter_map(|index| {
                let place = scene.places[index].filter(|place| near(place.direction))?;
                if let Drawn::Hidden = discs::drawn(scene, camera, index) {
                    return None;
                }
                Some(Named {
                    id: u32::try_from(index).ok()?,
                    icrs: place.direction,
                    anchor_px: seen_px(scene, camera, place.direction, place.v_mag)?,
                    mag: place.v_mag,
                    strength: BODY_NAME,
                })
            })
            .peekable();
        let limit_mag = label_limit_mag(camera.fov_rad).min(scene.limit_mag);
        let centre_px = [camera.width_px, camera.height_px].map(|side_px| f64::from(side_px) / 2.0);
        let radius_px = centre_px[0].hypot(centre_px[1]);
        let cone = scene.catalogue_cone(camera, centre_px, radius_px);
        let mut near_stars = std::mem::take(&mut self.stars);
        let mut near_objects = std::mem::take(&mut self.objects);
        if let Some(area) = cone.and_then(|cone| self.held_view.renewed_around(cone, 0.0)) {
            near_stars.clear();
            let holds = area.holds();
            let stars = core.named_stars.iter().enumerate();
            let held = stars.filter(|(_, star)| holds(star.direction));
            near_stars.extend(held.map(|(index, _)| index));
            near_objects.clear();
            near_objects.extend(core.deep_sky.within(area));
        }
        let has_lines = scene.line_alpha() > 0.0;
        if has_lines && !self.had_lines {
            self.last_spots.clear();
        }
        self.knows_lines = false;
        self.had_lines = has_lines;
        self.wanted.clear();
        let mut stars = near_stars
            .iter()
            .map_while(|&index| core.named_stars.get(index))
            .take_while(|star| f64::from(star.v_mag) <= limit_mag)
            .filter(|star| near(star.direction))
            .filter_map(|star| {
                let mag = f64::from(star.v_mag);
                let icrs = core.star_direction(star.index, &scene.epoch)?;
                Some(Named {
                    id: u32::try_from(BODY_COUNT + star.index).ok()?,
                    icrs,
                    anchor_px: seen_px(scene, camera, icrs, mag)?,
                    mag,
                    strength: star_strength(mag),
                })
            })
            .peekable();
        let deep_sky_limit_mag =
            scene.deep_sky_limit_mag(camera.fov_rad) - LABELLED_ABOVE_LIMIT_MAG;
        let mut objects = core
            .deep_sky
            .visible(
                scene,
                deep_sky_limit_mag,
                near_objects.iter().copied(),
                &near,
            )
            .filter_map(|seen| {
                Some(Named {
                    id: core.id(Target::DeepSky(seen.index))?,
                    icrs: seen.icrs,
                    anchor_px: on_screen(scene, camera, seen.horizontal)?,
                    mag: seen.mag,
                    strength: DEEP_SKY_NAME,
                })
            })
            .peekable();
        let mut asteroids = around
            .asteroids
            .iter()
            .take(MAX_ASTEROID_NAMES)
            .filter_map(|&(index, place)| {
                let horizontal = scene.drawn_horizontal(place.direction);
                Some(Named {
                    id: core.id(Target::Asteroid(index))?,
                    icrs: place.direction,
                    anchor_px: on_screen(scene, camera, horizontal)?,
                    mag: place.v_mag,
                    strength: DEEP_SKY_NAME,
                })
            })
            .peekable();
        let selection = around.selection;
        let satellites = around.satellites.iter().filter(|spot| {
            selection == Some(Target::Satellite(spot.index)) || is_station(core, spot.index)
        });
        let satellites = satellites.filter_map(|spot| {
            let icrs = spot.place.direction;
            Some(Named {
                id: core.id(Target::Satellite(spot.index))?,
                icrs,
                anchor_px: on_screen(scene, camera, scene.drawn_horizontal(icrs))?,
                mag: spot.v_mag.unwrap_or(f64::INFINITY),
                strength: BODY_NAME,
            })
        });
        let candidates = std::iter::from_fn(move || {
            let mag = |next: Option<&Named>| next.map_or(f64::INFINITY, |named| named.mag);
            let [body, star, object] = [mag(bodies.peek()), mag(stars.peek()), mag(objects.peek())];
            let asteroid = mag(asteroids.peek());
            if asteroid < object.min(star).min(body) {
                asteroids.next()
            } else if object < star.min(body) {
                objects.next()
            } else if star < body {
                stars.next()
            } else {
                bodies.next()
            }
        });
        let ringed = selection.and_then(|target| core.id(target));
        let ring_clear_px = selection.map_or(0.0, |target| {
            discs::ring_radius_px(core, scene, camera, target)
        });
        let names_shown = scene.layers.amount(Layer::Names);
        let name_shown = |id: u32| {
            if ringed == Some(id) { 1.0 } else { names_shown }
        };
        let is_named = |id: u32| name_shown(id) > 0.0;
        let shown = satellites
            .chain(candidates)
            .filter(|candidate| is_named(candidate.id));
        let context = Context {
            camera,
            lenses: around.lenses,
            sky: Some(scene),
            lines: if has_lines { &core.lines } else { &[] },
        };
        for named in shown.take(MAX_OBJECT_LABELS) {
            let Named {
                id,
                icrs,
                anchor_px,
                mag,
                strength,
            } = named;
            let gap_px = if ringed == Some(id) {
                ring_clear_px
            } else {
                let dot_px = crate::dot_radius_px(scene, camera, mag);
                let disc_px = core
                    .target(id)
                    .map_or(0.0, |target| discs::radius_px(core, scene, camera, target));
                dot_px.max(disc_px)
            };
            let candidate = Candidate {
                id,
                icrs,
                anchor_px,
                gap_px,
                strength: if ringed == Some(id) { 1.0 } else { strength },
                ink_linear: WHITE_LINEAR,
                shown: name_shown(id),
            };
            self.add(candidate, &OBJECT_SPOTS, |_| true, &context, placed);
        }
        self.stars = near_stars;
        self.objects = near_objects;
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
                .filter(|&(_, &icrs)| near(icrs))
                .filter_map(|(index, &icrs)| {
                    let anchor_px = on_screen(scene, camera, scene.drawn_horizontal(icrs))?;
                    let from_centre_px =
                        (anchor_px[0] - centre_px[0]).hypot(anchor_px[1] - centre_px[1]);
                    let id = core
                        .id(Target::Constellation(index))
                        .filter(|&id| is_named(id))?;
                    let candidate = Candidate {
                        id,
                        icrs,
                        anchor_px,
                        gap_px: 0.0,
                        strength: match around.figure {
                            None => CONSTELLATION_NAME,
                            Some(figure) if figure == index => CHOSEN_CONSTELLATION_NAME,
                            Some(_) => OTHER_CONSTELLATION_NAME,
                        },
                        ink_linear: CONSTELLATION_INK_LINEAR,
                        shown: name_shown(id) * scene.layers.amount(Layer::Constellations),
                    };
                    Some((from_centre_px, index, candidate))
                }),
        );
        names.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let most = placed.len() + MAX_NAME_LABELS;
        for &(_, index, candidate) in &names {
            if placed.len() == most {
                break;
            }
            let inside = |px| {
                camera.unproject(px).is_some_and(|horizontal| {
                    if scene.is_under_ground(horizontal) {
                        return false;
                    }
                    let icrs = rotate_back(&scene.horizontal_from_icrs, horizontal);
                    core.constellations.at(icrs) == Some(index)
                })
            };
            self.add(candidate, &CONSTELLATION_SPOTS, inside, &context, placed);
        }
        self.names = names;
    }

    pub(crate) fn place_marks(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        lenses: &[LensInstance],
        placed: &mut Vec<LabelInstance>,
    ) {
        let mut marks = std::mem::take(&mut self.marks);
        for grid in grids::shown(scene, camera) {
            marks.clear();
            grid.place_marks(scene, camera, lenses, |mark| marks.push(mark));
            for rank in 0..=2 {
                for mark in marks.iter().filter(|mark| grids::rank(mark.id) == rank) {
                    let Some(horizontal) = camera.unproject(mark.px).map(true_horizontal) else {
                        continue;
                    };
                    let candidate = Candidate {
                        id: mark.id,
                        icrs: rotate_back(&scene.horizontal_from_icrs, horizontal),
                        anchor_px: mark.px,
                        gap_px: 0.0,
                        strength: if is_direction(mark.id) {
                            DIRECTION_NAME
                        } else {
                            GRID_NUMBER
                        },
                        ink_linear: WHITE_LINEAR,
                        shown: grid.amount,
                    };
                    let context = Context {
                        camera,
                        lenses,
                        sky: (!mark.on_ground).then_some(scene),
                        lines: &[],
                    };
                    self.add(candidate, &[mark.spot], |_| true, &context, placed);
                }
            }
        }
        self.marks = marks;
    }

    fn add(
        &mut self,
        candidate: Candidate,
        spots: &[Spot],
        may_move_to: impl Fn([f64; 2]) -> bool,
        context: &Context<'_>,
        placed: &mut Vec<LabelInstance>,
    ) {
        let Candidate {
            id,
            icrs,
            anchor_px,
            gap_px,
            strength,
            ink_linear,
            shown,
        } = candidate;
        if self.wanted.contains(&id) || placed.len() == MAX_LABELS {
            return;
        }
        self.wanted.push(id);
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
        let offset_px = |spot: usize| {
            [0, 1].map(|axis| {
                let [sizes, gaps] = spots[spot][axis];
                sizes * size_px[axis] + gaps * gap_px
            })
        };
        let label_px = |spot| {
            let [left_px, top_px] = [0, 1].map(|axis| anchor_px[axis] + offset_px(spot)[axis]);
            [left_px, top_px, left_px + size_px[0], top_px + size_px[1]]
        };
        let is_free = |&spot: &usize| {
            let label_px = label_px(spot);
            let centre_px = [0, 1].map(|axis| (label_px[axis] + label_px[axis + 2]) / 2.0);
            let mut placed_px = self.placed_px.iter();
            !placed_px.any(|&placed_px| overlaps(placed_px, label_px))
                && context.visibility(label_px) > 0.0
                && (spot == 0 || may_move_to(centre_px))
        };
        let last = self.last_spots.iter().find(|&&(of, _)| of == id);
        let last = last.map(|&(_, spot)| spot).filter(is_free);
        let Some(mut spot) = last.or_else(|| (0..spots.len()).find(is_free)) else {
            return;
        };
        if last.is_none() && spots.len() > 1 {
            if !self.knows_lines {
                self.lines_px.clear();
                self.lines_px.extend(context.lines_on_screen());
                self.knows_lines = true;
            }
            let is_clear = |&spot: &usize| {
                let label_px = label_px(spot);
                let mut lines_px = self.lines_px.iter();
                context.visibility(label_px) >= 1.0
                    && !lines_px.any(|&line_px| crosses(line_px, label_px))
            };
            let clear = (spot..spots.len()).find(|spot| is_free(spot) && is_clear(spot));
            spot = clear.unwrap_or(spot);
        }
        let (offset_px, label_px) = (offset_px(spot), label_px(spot));
        let sky_luminance = context.sky.map_or(0.0, |scene| scene.sky_luminance(icrs));
        let (ink, alpha) = atmosphere::label_ink(strength, sky_luminance);
        let alpha = alpha * shown * context.visibility(label_px);
        self.spots.push((id, spot));
        self.placed_px.push(label_px);
        placed.push(LabelInstance {
            direction: icrs.map(to_f32),
            offset_px: offset_px.map(to_f32),
            size_px: size_px.map(to_f32),
            atlas_px: [rect.x_px, rect.y_px].map(|corner_px| to_f32(f64::from(corner_px))),
            ink_linear: ink_linear.map(|channel| to_f32(channel * ink)),
            alpha: to_f32(alpha),
        });
    }
}

struct Named {
    id: u32,
    icrs: [f64; 3],
    anchor_px: [f64; 2],
    mag: f64,
    strength: f64,
}

struct Context<'a> {
    camera: &'a Camera,
    lenses: &'a [LensInstance],
    sky: Option<&'a Scene>,
    lines: &'a [LineInstance],
}

impl Context<'_> {
    fn lines_on_screen(&self) -> impl Iterator<Item = [[f64; 2]; 2]> {
        let [width_px, height_px] = [self.camera.width_px, self.camera.height_px].map(f64::from);
        let end_px = |end: [f32; 3]| {
            let horizontal = self.sky?.drawn_horizontal(end.map(f64::from));
            self.camera.project(horizontal)
        };
        self.lines
            .iter()
            .filter_map(move |line| Some([end_px(line.from)?, end_px(line.to)?]))
            .filter(move |&line_px| crosses(line_px, [0.0, 0.0, width_px, height_px]))
    }

    fn screen_margin_px(&self, [left, top, right, bottom]: [f64; 4]) -> f64 {
        let [width, height] = [self.camera.width_px, self.camera.height_px].map(f64::from);
        left.min(top).min(width - right).min(height - bottom)
    }

    fn visibility(&self, label_px: [f64; 4]) -> f64 {
        let [left, top, right, bottom] = label_px;
        let fade_px = NAME_FADE_DP * self.camera.pixels_per_dp;
        let inside = (self.screen_margin_px(label_px) / fade_px).min(1.0);
        self.lenses.iter().fold(inside, |clear, lens| {
            let [x, y, width, height] = lens.rect_px.map(f64::from);
            let aside_px = (x - right).max(left - x - width).max(0.0);
            let above_px = (y - bottom).max(top - y - height).max(0.0);
            let share = (aside_px.hypot(above_px) / fade_px).min(1.0);
            clear.min(1.0 - f64::from(lens.alpha) * (1.0 - share))
        })
    }
}

fn crosses([from, to]: [[f64; 2]; 2], rect: [f64; 4]) -> bool {
    let mut span = [0.0_f64, 1.0_f64];
    for axis in 0..2 {
        let run = to[axis] - from[axis];
        if run.abs() < 1e-9 {
            if from[axis] <= rect[axis] || from[axis] >= rect[axis + 2] {
                return false;
            }
            continue;
        }
        let [a, b] = [rect[axis], rect[axis + 2]].map(|edge| (edge - from[axis]) / run);
        span = [span[0].max(a.min(b)), span[1].min(a.max(b))];
    }
    span[0] < span[1]
}

fn seen_px(scene: &Scene, camera: &Camera, icrs: [f64; 3], v_mag: f64) -> Option<[f64; 2]> {
    let horizontal = scene.drawn_horizontal(icrs);
    let px = on_screen(scene, camera, horizontal)?;
    scene
        .is_brighter_at(horizontal, v_mag, scene.limit_mag)
        .then_some(px)
}

pub(crate) fn on_screen(scene: &Scene, camera: &Camera, horizontal: [f64; 3]) -> Option<[f64; 2]> {
    let screen = [f64::from(camera.width_px), f64::from(camera.height_px)];
    scene
        .screen_px_at(camera, horizontal)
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
        for id in (0..).take(MAX_OBJECT_LABELS + MAX_NAME_LABELS) {
            assert!(
                atlas.insert(id, 400, 120, true).is_some(),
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
    fn lines_cross_a_box_only_when_they_enter_it() {
        let rect = [10.0, 10.0, 30.0, 20.0];
        for (line, expected) in [
            ([[0.0, 15.0], [40.0, 15.0]], true),
            ([[20.0, 0.0], [20.0, 40.0]], true),
            ([[15.0, 12.0], [18.0, 14.0]], true),
            ([[0.0, 5.0], [40.0, 5.0]], false),
            ([[0.0, 15.0], [9.0, 15.0]], false),
            ([[0.0, 0.0], [40.0, 90.0]], false),
            ([[5.0, 5.0], [35.0, 25.0]], true),
        ] {
            assert_eq!(crosses(line, rect), expected, "{line:?}");
        }
    }

    #[test]
    fn overlap_is_exclusive_at_edges() {
        assert!(!overlaps([0.0, 0.0, 10.0, 10.0], [10.0, 0.0, 20.0, 10.0]));
        assert!(overlaps([0.0, 0.0, 10.0, 10.0], [9.0, 9.0, 20.0, 20.0]));
    }
}
