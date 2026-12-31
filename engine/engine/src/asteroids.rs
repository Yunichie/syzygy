use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::f64::consts::PI;
use std::sync::Arc;

use astro::{Ephemeris, ORBIT_YEAR_DAYS, Orbit, PlanetPull, Vantage};
use memmap2::Mmap;
use render::DrawList;
use skydata::{ASTEROID_BASE_YEAR, ASTEROID_FIRST_MIDDLE_JD, ASTEROID_YEARS, asteroid_year};

use crate::atmosphere::NIGHT_LIMIT_MAG;
use crate::bodies::{BODY_COUNT, BodyPlace};
use crate::camera::Camera;
use crate::scene::Scene;
use crate::tiles::TileView;
use crate::{Core, Target, discs, satellites, to_f32};

pub type AsteroidPack = skydata::Asteroids<Mmap>;

const HELD_DAYS: f64 = 1.0;
const SPEED_MARGIN: f64 = 1.1;
const ROUGH_RAD: f64 = 1.0_f64.to_radians();
const DRIFT_YEARS: f64 = 25.0;
const B_V_MAG: f64 = 0.72;
const VISIBLE_MARGIN_MAG: f64 = 0.5;
const MAX_SHOWN: usize = render::MAX_BODIES - BODY_COUNT - satellites::MAX_SHOWN;

#[derive(Debug)]
pub(crate) struct Asteroids {
    pack: Arc<AsteroidPack>,
    unnamed: Vec<(usize, Box<str>)>,
    planets: PlanetPull,
}

#[derive(Clone, Copy, Debug)]
struct Rough {
    index: u32,
    from_earth_au: [f32; 3],
    au_per_day: [f32; 3],
    brightest_mag: f32,
    margin_sin_cos: (f32, f32),
}

#[derive(Clone, Copy, Debug)]
struct Around {
    tdb_jd: f64,
    earth_au: [f64; 3],
    next_earth_au: [f64; 3],
}

#[derive(Debug, Default)]
pub(crate) struct AsteroidView {
    year: Option<u16>,
    orbits: BTreeMap<usize, Orbit>,
    around: Option<Around>,
    rough: Vec<Rough>,
    fainter: Vec<(f32, u32)>,
    near: Vec<usize>,
    near_view: TileView,
    shown: Vec<(usize, BodyPlace)>,
}

impl Asteroids {
    pub(crate) fn new(pack: Arc<AsteroidPack>) -> Self {
        let number = |index| Some(format!("({})", pack.asteroid(index)?.number).into());
        let unnamed = (0..pack.asteroid_count())
            .filter(|&index| pack.name(index).is_none())
            .filter_map(|index| Some((index, number(index)?)))
            .collect();
        Self {
            pack,
            unnamed,
            planets: PlanetPull::new(ASTEROID_FIRST_MIDDLE_JD, ASTEROID_YEARS),
        }
    }

    pub(crate) fn pack(&self) -> &AsteroidPack {
        &self.pack
    }

    pub(crate) fn title(&self, index: usize) -> Option<&str> {
        self.pack.name(index).or_else(|| {
            let found = self.unnamed.binary_search_by_key(&index, |&(at, _)| at);
            Some(&*self.unnamed.get(found.ok()?)?.1)
        })
    }

    pub(crate) fn orbit(&self, ephemeris: &Ephemeris, index: usize, tdb_jd: f64) -> Option<Orbit> {
        let year = asteroid_year(tdb_jd)?;
        if self.pack.is_hidden(index, year) {
            return None;
        }
        let is_forward = year > ASTEROID_BASE_YEAR;
        let skipped = if is_forward {
            0
        } else {
            ASTEROID_YEARS - 1 - ASTEROID_BASE_YEAR
        };
        let steps = usize::from(year.abs_diff(ASTEROID_BASE_YEAR));
        let elements = self.pack.orbit(index)?.elements;
        let mut walk = self
            .planets
            .walk(ephemeris, ASTEROID_BASE_YEAR, elements, is_forward)?;
        let corrections_rad = self.pack.corrections_rad(index)?;
        for correction_rad in corrections_rad.skip(usize::from(skipped)).take(steps) {
            walk.step(correction_rad)?;
        }
        Some(walk.orbit())
    }

    fn place(
        &self,
        core: &Core,
        orbit: &Orbit,
        vantage: &Vantage,
        index: usize,
    ) -> Option<BodyPlace> {
        let ephemeris = core.bodies.ephemeris();
        let apparent = ephemeris.apparent_orbit_at(orbit, vantage).ok()?;
        let asteroid = self.pack.asteroid(index)?;
        Some(BodyPlace {
            direction: apparent.direction,
            v_mag: astro::asteroid_magnitude(asteroid.h_mag, asteroid.g, &apparent),
            distance_au: apparent.distance_au,
            from_sun: apparent.from_sun,
            radius_rad: 0.0,
        })
    }

    fn guide(&self, index: usize, tdb_jd: f64) -> Option<(Orbit, f64, f64)> {
        let base = self.pack.orbit(index)?;
        let [a_au, h, k, p, q, mean_longitude_rad] = base.elements;
        let epoch_jd = ASTEROID_FIRST_MIDDLE_JD + f64::from(ASTEROID_BASE_YEAR) * ORBIT_YEAR_DAYS;
        let since = (tdb_jd - epoch_jd) / ORBIT_YEAR_DAYS / DRIFT_YEARS;
        let [first, second] = base.drift_rad;
        let orbit = Orbit {
            epoch_jd,
            a_au,
            h,
            k,
            p,
            q,
            mean_longitude_rad: mean_longitude_rad + since * (first + since * second),
        };
        Some((orbit, base.margin_rad, base.margin_mag))
    }
}

impl AsteroidView {
    pub(crate) fn shown(&self) -> &[(usize, BodyPlace)] {
        &self.shown
    }

    pub(crate) fn place(&self, core: &Core, vantage: &Vantage, index: usize) -> Option<BodyPlace> {
        let asteroids = core.asteroids.as_ref()?;
        let tdb_jd = astro::tdb_jd(vantage.utc);
        let held = self.orbits.get(&index);
        let orbit = match held.filter(|_| self.year == asteroid_year(tdb_jd)) {
            Some(orbit) => *orbit,
            None => asteroids.orbit(core.bodies.ephemeris(), index, tdb_jd)?,
        };
        asteroids.place(core, &orbit, vantage, index)
    }

    pub(crate) fn rough_direction(
        &self,
        core: &Core,
        vantage: &Vantage,
        index: usize,
    ) -> Option<([f64; 3], f64)> {
        let tdb_jd = astro::tdb_jd(vantage.utc);
        let days = tdb_jd - self.around.as_ref()?.tdb_jd;
        if days.abs() > HELD_DAYS || self.year != asteroid_year(tdb_jd) {
            return None;
        }
        let rough = self.guess(core.asteroids.as_ref()?, index)?;
        let margin_rad = f64::from(rough.margin_sin_cos.0).atan2(rough.margin_sin_cos.1.into());
        Some((rough.direction(days), margin_rad + ROUGH_RAD))
    }

    pub(crate) fn refresh(
        &mut self,
        core: &Core,
        scene: &Scene,
        camera: &Camera,
        selection: Option<Target>,
        draw: &mut DrawList,
    ) {
        self.shown.clear();
        let Some(asteroids) = &core.asteroids else {
            return;
        };
        let tdb_jd = astro::tdb_jd(scene.vantage.utc);
        let year = asteroid_year(tdb_jd);
        if self.year != year {
            self.year = year;
            self.orbits.clear();
            self.around = None;
        }
        let limit_mag = scene.asteroid_limit_mag(camera.fov_rad);
        let is_bright = |brightest_mag: f32| f64::from(brightest_mag) < limit_mag;
        let is_held = |around: &Around| (around.tdb_jd - tdb_jd).abs() <= HELD_DAYS;
        if !self.around.as_ref().is_some_and(is_held) {
            self.around = Around::new(core.bodies.ephemeris(), tdb_jd);
            self.rough.clear();
            self.fainter.clear();
            for index in 0..asteroids.pack.asteroid_count() {
                match self.guess(asteroids, index) {
                    Some(rough) if is_bright(rough.brightest_mag) => self.rough.push(rough),
                    Some(rough) => self.fainter.push((rough.brightest_mag, rough.index)),
                    None => {}
                }
            }
            self.rough
                .sort_unstable_by(|a, b| a.brightest_mag.total_cmp(&b.brightest_mag));
            self.fainter.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
            self.near_view = TileView::default();
        }
        let Some(around) = self.around else {
            return;
        };
        while let Some((brightest_mag, index)) = self.fainter.pop_if(|faint| is_bright(faint.0)) {
            let rough = usize::try_from(index).ok();
            let rough = rough.and_then(|index| self.guess(asteroids, index));
            self.rough.extend(rough.map(|rough| Rough {
                brightest_mag,
                ..rough
            }));
            self.near_view = TileView::default();
        }
        if let Some(Target::Asteroid(index)) = selection
            && !self.orbits.contains_key(&index)
            && let Some(orbit) = asteroids.orbit(core.bodies.ephemeris(), index, tdb_jd)
        {
            self.orbits.insert(index, orbit);
        }
        let wanted = match selection {
            Some(Target::Asteroid(index)) if limit_mag > NIGHT_LIMIT_MAG => Some(index),
            _ => None,
        };
        let centre_px = [camera.width_px, camera.height_px].map(|side_px| f64::from(side_px) / 2.0);
        let Some((centre, reach_rad)) =
            scene.cone(camera, centre_px, centre_px[0].hypot(centre_px[1]))
        else {
            return;
        };
        if let Some(area) = self.near_view.renewed_around((centre, reach_rad), 0.0) {
            let reach_sin_cos = area.reach_rad.min(PI).sin_cos();
            let rough = self.rough.iter().enumerate();
            let near = rough.filter(|(_, rough)| rough.may_come_near(area.centre, reach_sin_cos));
            self.near.clear();
            self.near.extend(near.map(|(at, _)| at));
        }
        let reach_sin_cos = reach_rad.sin_cos();
        let is_near = |rough: &Rough| rough.is_near(tdb_jd - around.tdb_jd, centre, reach_sin_cos);
        let bright = self
            .rough
            .partition_point(|rough| is_bright(rough.brightest_mag));
        let mut wanted_rough = wanted
            .and_then(|index| self.guess(asteroids, index))
            .filter(|wanted| {
                let mut listed = self.rough.iter().take(bright);
                !listed.any(|rough| rough.index == wanted.index)
            });
        let near = self.near.iter().take_while(|&&at| at < bright);
        for at in near.map(Some).chain([None]) {
            let rough = match at {
                Some(&at) => self.rough.get_mut(at),
                None => wanted_rough.as_mut(),
            };
            let Some(rough) = rough.filter(|rough| is_near(rough)) else {
                continue;
            };
            let Ok(index) = usize::try_from(rough.index) else {
                continue;
            };
            let orbit = match self.orbits.entry(index) {
                Entry::Occupied(held) => *held.get(),
                Entry::Vacant(empty) => {
                    let Some(orbit) = asteroids.orbit(core.bodies.ephemeris(), index, tdb_jd)
                    else {
                        continue;
                    };
                    *empty.insert(orbit)
                }
            };
            if rough.margin_sin_cos.0 > 0.0 {
                let Some(exact) = around.rough(asteroids, index, &orbit, 0.0, 0.0) else {
                    continue;
                };
                *rough = Rough {
                    brightest_mag: rough.brightest_mag,
                    ..exact
                };
                if !is_near(rough) {
                    continue;
                }
            }
            let Some(place) = asteroids.place(core, &orbit, &scene.vantage, index) else {
                continue;
            };
            let is_bright = scene.dimmed_mag(place.direction, place.v_mag) < limit_mag;
            if (is_bright || wanted == Some(index)) && !discs::is_covered(scene, &place) {
                self.shown.push((index, place));
            }
        }
        self.shown
            .sort_unstable_by(|(_, a), (_, b)| a.v_mag.total_cmp(&b.v_mag));
        self.shown.truncate(MAX_SHOWN);
        let faintest_mag = scene.star_limit_mag(camera.fov_rad) - VISIBLE_MARGIN_MAG;
        let color_linear = core.star_colours().linear(Some(B_V_MAG)).map(to_f32);
        draw.bodies.extend(self.shown.iter().map(|(_, place)| {
            let dimmed_mag = scene.dimmed_mag(place.direction, place.v_mag);
            render::PointInstance {
                direction: place.direction.map(to_f32),
                color_linear,
                motion_rad_per_year: [0.0; 3],
                moves: false,
                v_mag: to_f32(place.v_mag - (dimmed_mag - faintest_mag).max(0.0)),
            }
        }));
    }
}

impl AsteroidView {
    fn guess(&self, asteroids: &Asteroids, index: usize) -> Option<Rough> {
        let around = self.around.as_ref()?;
        if let Some(orbit) = self.orbits.get(&index) {
            return around.rough(asteroids, index, orbit, 0.0, 0.0);
        }
        if asteroids.pack.is_hidden(index, self.year?) {
            return None;
        }
        let (orbit, margin_rad, margin_mag) = asteroids.guide(index, around.tdb_jd)?;
        around.rough(asteroids, index, &orbit, margin_rad, margin_mag)
    }
}

impl Rough {
    fn may_come_near(&self, centre: [f64; 3], (sin_reach, cos_reach): (f64, f64)) -> bool {
        let [from_earth_au, au_per_day] =
            [self.from_earth_au, self.au_per_day].map(|vector| vector.map(f64::from));
        let (sin_margin, cos_margin) = self.margin_sin_cos;
        let (sin_margin, cos_margin) = (f64::from(sin_margin), f64::from(cos_margin));
        let cos_farthest = cos_reach * cos_margin - sin_reach * sin_margin;
        sin_reach * cos_margin + cos_reach * sin_margin < 0.0
            || astro::dot(centre, from_earth_au) + 2.0 * HELD_DAYS * length(au_per_day)
                >= cos_farthest * length(from_earth_au)
    }

    fn direction(&self, days: f64) -> [f64; 3] {
        let from_earth_au = [0, 1, 2].map(|axis| {
            f64::from(self.from_earth_au[axis]) + f64::from(self.au_per_day[axis]) * days
        });
        let distance_au = length(from_earth_au);
        from_earth_au.map(|value| value / distance_au)
    }

    fn is_near(&self, days: f64, centre: [f64; 3], reach_sin_cos: (f64, f64)) -> bool {
        let (sin_reach, cos_reach) = reach_sin_cos;
        let (sin_margin, cos_margin) = self.margin_sin_cos;
        let (sin_margin, cos_margin) = (f64::from(sin_margin), f64::from(cos_margin));
        sin_reach * cos_margin + cos_reach * sin_margin < 0.0
            || astro::dot(centre, self.direction(days))
                >= cos_reach * cos_margin - sin_reach * sin_margin
    }
}

impl Around {
    fn new(ephemeris: &Ephemeris, tdb_jd: f64) -> Option<Self> {
        Some(Self {
            tdb_jd,
            earth_au: ephemeris.earth_from_sun_au(tdb_jd).ok()?,
            next_earth_au: ephemeris.earth_from_sun_au(tdb_jd + 1.0).ok()?,
        })
    }

    fn rough(
        &self,
        asteroids: &Asteroids,
        index: usize,
        orbit: &Orbit,
        margin_rad: f64,
        margin_mag: f64,
    ) -> Option<Rough> {
        let from_sun_au = orbit.position_au(self.tdb_jd)?;
        let next_from_sun_au = orbit.position_au(self.tdb_jd + 1.0)?;
        let from_earth_au = subtract(from_sun_au, self.earth_au);
        let au_per_day = subtract(
            subtract(next_from_sun_au, self.next_earth_au),
            from_earth_au,
        );
        let nearest_au = |now: [f64; 3], per_day: [f64; 3]| {
            (length(now) - length(per_day) * SPEED_MARGIN * HELD_DAYS).max(f64::MIN_POSITIVE)
        };
        let from_sun_per_day = subtract(next_from_sun_au, from_sun_au);
        let nearest_au2 =
            nearest_au(from_earth_au, au_per_day) * nearest_au(from_sun_au, from_sun_per_day);
        let h_mag = asteroids.pack.asteroid(index)?.h_mag;
        let (sin_margin, cos_margin) = margin_rad.sin_cos();
        Some(Rough {
            index: u32::try_from(index).ok()?,
            from_earth_au: from_earth_au.map(to_f32),
            au_per_day: au_per_day.map(to_f32),
            brightest_mag: to_f32(h_mag + 5.0 * nearest_au2.log10() - margin_mag),
            margin_sin_cos: (to_f32(sin_margin), to_f32(cos_margin)),
        })
    }
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|axis| a[axis] - b[axis])
}

fn length(vector: [f64; 3]) -> f64 {
    astro::dot(vector, vector).sqrt()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::faint::tests::look_at;
    use crate::sky::tests::{sky, wall_at};
    use crate::{Command, Distance, LabelText, Sky};

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden-asteroids.syzp");
    const DAY_MS: i64 = 86_400_000;
    const YEAR_2000_MS: i64 = 946_684_735_816;
    const YEAR_MS: i64 = 31_557_600_000;

    pub(crate) fn golden() -> Arc<AsteroidPack> {
        let Ok(pack) = AsteroidPack::open(crate::tests::mapped(GOLDEN)) else {
            panic!("the golden asteroid pack did not read");
        };
        Arc::new(pack)
    }

    fn with_asteroids() -> Sky {
        let mut sky = sky(1080, 2400, 2.625);
        for layer in [crate::Layer::Atmosphere, crate::Layer::Ground] {
            sky.handle(Command::SetLayer {
                layer,
                on: false,
                animated: false,
            });
        }
        sky.add_asteroids(golden());
        sky
    }

    fn set_time(sky: &mut Sky, unix_ms: i64) {
        let animated = false;
        sky.handle(Command::SetTime { unix_ms, animated });
        draw(sky);
    }

    fn draw(sky: &mut Sky) -> DrawList {
        sky.handle(Command::StopPointing { animated: false });
        sky.redraw_at(0);
        let Some(draw) = sky.frame(1, wall_at(0)) else {
            panic!("nothing was drawn");
        };
        draw.clone()
    }

    fn place_of(sky: &Sky, index: usize) -> BodyPlace {
        let Some(place) = sky.asteroid_place(index) else {
            panic!("asteroid {index} has no place");
        };
        place
    }

    fn show(sky: &mut Sky, index: usize, fov_deg: f64) -> DrawList {
        draw(sky);
        look_at(sky, place_of(sky, index).direction, fov_deg);
        draw(sky)
    }

    #[test]
    fn the_list_misses_no_asteroid() {
        let mut sky = with_asteroids();
        let mut seen = [0; 3];
        for step in 0..3_000_i64 {
            let index = usize::try_from(step % 3).unwrap();
            let held_ms = YEAR_2000_MS + DAY_MS + step * DAY_MS * 6;
            for later_ms in [-DAY_MS + 1_000, DAY_MS / 3, DAY_MS - 1_000] {
                sky.asteroids = AsteroidView::default();
                set_time(&mut sky, held_ms);
                let held = std::mem::take(&mut sky.asteroids);
                set_time(&mut sky, held_ms + later_ms);
                let Some(place) = sky.asteroid_place(index) else {
                    continue;
                };
                let fov_deg = [40.0, 10.0, 1.5][usize::try_from(step / 3 % 3).unwrap()];
                look_at(&mut sky, place.direction, fov_deg);
                sky.asteroids = held;
                draw(&mut sky);
                let shown = sky.asteroids.shown.iter().any(|&(shown, _)| shown == index);
                let limit_mag = sky.scene.asteroid_limit_mag(sky.camera.fov_rad);
                let is_bright = sky.scene.dimmed_mag(place.direction, place.v_mag) < limit_mag;
                let is_covered = discs::is_covered(&sky.scene, &place);
                assert_eq!(
                    shown,
                    is_bright && !is_covered,
                    "{step} {later_ms} {place:?}"
                );
                seen[index] += usize::from(shown);
            }
        }
        assert!(seen.into_iter().all(|count| count > 500), "{seen:?}");
    }

    #[test]
    fn a_kept_list_shows_what_a_new_one_shows() {
        let mut sky = with_asteroids();
        set_time(&mut sky, YEAR_2000_MS + DAY_MS);
        let mut seen = 0;
        for step in 0..2_000_i64 {
            set_time(&mut sky, YEAR_2000_MS + DAY_MS + step * 600_000);
            let index = usize::try_from(step / 200 % 3).unwrap();
            let aside_rad = (step as f64 * 0.05).sin() * 0.9;
            let [x, y, z] = place_of(&sky, index).direction;
            let (sin, cos) = aside_rad.sin_cos();
            let fov_deg = [40.0, 10.0][usize::try_from(step / 100 % 2).unwrap()];
            look_at(&mut sky, [x * cos - y * sin, x * sin + y * cos, z], fov_deg);
            draw(&mut sky);
            let shown = |sky: &Sky| -> Vec<usize> {
                let shown = sky.asteroids.shown.iter();
                shown.map(|&(index, _)| index).collect()
            };
            let kept = shown(&sky);
            let view = std::mem::take(&mut sky.asteroids);
            draw(&mut sky);
            assert_eq!(kept, shown(&sky), "{step}");
            seen += kept.len();
            sky.asteroids = view;
        }
        assert!((200..6_000).contains(&seen), "{seen}");
    }

    #[test]
    fn the_list_is_right_for_a_day() {
        let sky = with_asteroids();
        let asteroids = sky.core().asteroids.as_ref().unwrap();
        for step in 0..3_000 {
            let held_ms = YEAR_2000_MS + DAY_MS + step * DAY_MS * 6;
            let held_jd = astro::tdb_jd(crate::sky::tests::utc(held_ms));
            let around = Around::new(sky.core().bodies.ephemeris(), held_jd).unwrap();
            for later_ms in [-DAY_MS, DAY_MS] {
                let utc = crate::sky::tests::utc(held_ms + later_ms);
                let ephemeris = sky.core().bodies.ephemeris();
                let vantage = ephemeris.vantage(utc, sky.observer());
                for index in 0..3 {
                    let view = AsteroidView::default();
                    let Some(place) = view.place(sky.core(), &vantage, index) else {
                        continue;
                    };
                    let (guide, margin_rad, margin_mag) = asteroids.guide(index, held_jd).unwrap();
                    let orbit = asteroids
                        .orbit(sky.core().bodies.ephemeris(), index, held_jd)
                        .unwrap_or(guide);
                    for rough in [
                        around.rough(asteroids, index, &guide, margin_rad, margin_mag),
                        around.rough(asteroids, index, &orbit, 0.0, 0.0),
                    ] {
                        let rough = rough.unwrap();
                        let direction = rough.direction(astro::tdb_jd(utc) - held_jd);
                        let apart_rad = astro::separation_rad(direction, place.direction);
                        let margin_deg = f64::from(rough.margin_sin_cos.0).asin().to_degrees();
                        assert!(margin_deg < 0.2, "{margin_deg}");
                        assert!(
                            apart_rad.to_degrees() < 0.1 + margin_deg,
                            "{step} {index} {apart_rad}"
                        );
                        assert!(
                            f64::from(rough.brightest_mag) <= place.v_mag,
                            "{step} {index}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_search_knows_which_asteroids_are_up() {
        let mut sky = with_asteroids();
        let numbers = [0, 1, 2].map(|index| golden().asteroid(index).unwrap().number);
        let (mut up, mut quick) = (0, 0);
        for step in 0..2_000 {
            let held_ms = YEAR_2000_MS + DAY_MS + step * DAY_MS * 9;
            set_time(&mut sky, held_ms);
            for later_ms in [0, DAY_MS / 3, DAY_MS * 4 / 5] {
                let (unix_ms, animated) = (held_ms + later_ms, false);
                sky.handle(Command::SetTime { unix_ms, animated });
                for (index, number) in numbers.into_iter().enumerate() {
                    let hit = sky.search(&number.to_string(), &[])[0];
                    assert_eq!(hit.target, Target::Asteroid(index));
                    let vantage = &sky.scene.vantage;
                    let rough = sky.asteroids.rough_direction(sky.core(), vantage, index);
                    quick += usize::from(rough.is_some());
                    up += usize::from(hit.up == Some(true));
                    sky.handle(Command::SelectObject { id: hit.id });
                    let selected = sky.selected().map(|selected| selected.up);
                    assert_eq!(hit.up, selected, "{step} {later_ms} {index}");
                }
            }
        }
        assert!((6_000..12_000).contains(&up), "{up}");
        assert!(quick > 12_000, "{quick}");
    }

    #[test]
    fn zooming_in_finds_what_a_fresh_view_finds() {
        let mut sky = with_asteroids();
        let mut most_waiting = 0;
        for index in 0..3 {
            sky.asteroids = AsteroidView::default();
            set_time(&mut sky, YEAR_2000_MS + DAY_MS);
            for fov_deg in [90.0, 20.0, 5.0, 1.0, 0.3, 40.0, 0.5] {
                let shown = show(&mut sky, index, fov_deg).bodies;
                most_waiting = most_waiting.max(sky.asteroids.fainter.len());
                let held = std::mem::take(&mut sky.asteroids);
                assert_eq!(draw(&mut sky).bodies, shown, "{index} {fov_deg}");
                sky.asteroids = held;
            }
        }
        assert!(most_waiting > 0);
    }

    #[test]
    fn events_come_back_when_the_years_begin() {
        let mut sky = with_asteroids();
        set_time(&mut sky, YEAR_2000_MS + DAY_MS);
        let id = sky.search("ceres", &[])[0].id;
        set_time(&mut sky, YEAR_2000_MS - 1_800_000);
        sky.handle(Command::SelectObject { id });
        draw(&mut sky);
        set_time(&mut sky, YEAR_2000_MS + 1_800_000);
        assert_ne!(sky.selected().unwrap().events, crate::Events::default());
    }

    #[test]
    fn asteroids_hide_outside_their_years() {
        let mut sky = with_asteroids();
        for (unix_ms, places) in [
            (YEAR_2000_MS - 60_000, [false, false, false]),
            (YEAR_2000_MS + 60_000, [true, true, true]),
            (YEAR_2000_MS + 26 * YEAR_MS - 60_000, [true, true, true]),
            (YEAR_2000_MS + 26 * YEAR_MS + 60_000, [true, false, true]),
            (YEAR_2000_MS + 51 * YEAR_MS - 60_000, [true, true, true]),
            (YEAR_2000_MS + 51 * YEAR_MS + 60_000, [false, false, false]),
        ] {
            set_time(&mut sky, unix_ms);
            let found = [0, 1, 2].map(|index| sky.asteroid_place(index).is_some());
            assert_eq!(found, places, "{unix_ms}");
            let view = &sky.asteroids;
            let bright = view.rough.iter().map(|rough| rough.index);
            let listed = bright.chain(view.fainter.iter().map(|faint| faint.1));
            let counts = [0, 1, 2].map(|wanted| listed.clone().filter(|&at| at == wanted).count());
            assert_eq!(counts, places.map(usize::from), "{unix_ms}");
        }
        assert!(sky.asteroids.shown.is_empty());
        let hits = sky.search("ceres", &[]);
        assert_eq!((hits.len(), hits[0].up), (1, None));
        sky.handle(Command::SelectObject { id: hits[0].id });
        draw(&mut sky);
        assert_eq!(sky.selected(), None);
        assert_eq!(sky.details(), None);
        set_time(&mut sky, YEAR_2000_MS + YEAR_MS);
        assert!(sky.selected().is_some());
    }

    #[test]
    fn orbits_join_at_new_year() {
        let mut sky = with_asteroids();
        for year in 1..51 {
            let [before, after] = [-1, 1].map(|side| {
                set_time(&mut sky, YEAR_2000_MS + year * YEAR_MS + side * 500);
                [0, 1, 2].map(|index| sky.asteroid_place(index).map(|place| place.direction))
            });
            for (before, after) in before.into_iter().zip(after) {
                let Some((before, after)) = before.zip(after) else {
                    assert!([26, 27].contains(&year));
                    continue;
                };
                let apart_arcmin = astro::separation_rad(before, after).to_degrees() * 60.0;
                assert!(apart_arcmin < 0.1, "{year}: {apart_arcmin}");
            }
        }
    }

    #[test]
    fn a_dot_is_never_fainter_than_the_faintest_star() {
        let mut sky = with_asteroids();
        for (fov_deg, is_drawn) in [(60.0, false), (20.0, false), (1.2, true)] {
            let draw = show(&mut sky, 2, fov_deg);
            let place = place_of(&sky, 2);
            assert!(place.v_mag > 12.4, "{place:?}");
            let bits = |direction: [f32; 3]| direction.map(f32::to_bits);
            let direction = bits(place.direction.map(to_f32));
            let dot = draw
                .bodies
                .iter()
                .find(|dot| bits(dot.direction) == direction);
            assert_eq!(dot.is_some(), is_drawn, "{fov_deg} {place:?}");
            if let Some(dot) = dot {
                assert!(dot.v_mag <= draw.limit_mag - 0.49, "{dot:?}");
            }
        }
    }

    #[test]
    fn an_asteroid_can_be_named_and_tapped() {
        let mut sky = with_asteroids();
        show(&mut sky, 0, 5.0);
        let Some(id) = sky.object_id(Target::Asteroid(0)) else {
            panic!("the asteroid has no id");
        };
        assert!(sky.label_requests().contains(&id));
        assert_eq!(sky.label_text(id), Some(LabelText::Name("Ceres")));
        let unnamed = sky.object_id(Target::Asteroid(2)).unwrap();
        assert_eq!(sky.label_text(unnamed), Some(LabelText::Name("(5000)")));
        let place = place_of(&sky, 0);
        let px = sky.scene.screen_px(&sky.camera, place.direction).unwrap();
        sky.handle(Command::Select {
            x_px: px[0] + 5.0,
            y_px: px[1],
        });
        assert_eq!(sky.selection(), Some(Target::Asteroid(0)));
    }

    #[test]
    fn a_selected_asteroid_keeps_moving() {
        let mut sky = with_asteroids();
        let id = sky.object_id(Target::Asteroid(0)).unwrap();
        sky.handle(Command::SelectObject { id });
        let mut last = None;
        for month in 0..12 {
            set_time(&mut sky, wall_at(0) + month * 30 * DAY_MS);
            let place = place_of(&sky, 0);
            let selected = sky.selected().unwrap();
            assert_eq!(selected.v_mag, Some(place.v_mag));
            assert!(selected.events.transit_ms.is_some());
            let details = sky.details().unwrap();
            assert_eq!(
                details.distance,
                Some(Distance::Kilometres(place.distance_au * astro::AU_KM))
            );
            assert!(details.curve.is_some());
            if let Some(last) = last.replace(place.direction) {
                assert!(astro::separation_rad(last, place.direction) > 0.02);
            }
        }
    }

    #[test]
    fn centre_zooms_until_the_asteroid_shows() {
        let mut sky = with_asteroids();
        let id = sky.object_id(Target::Asteroid(2)).unwrap();
        sky.handle(Command::SelectObject { id });
        sky.handle(Command::Centre { animated: false });
        draw(&mut sky);
        draw(&mut sky);
        assert!(sky.asteroids.shown.iter().any(|&(index, _)| index == 2));
        assert!(sky.camera.fov_rad.to_degrees() > 1.0);
    }

    #[test]
    fn a_selected_asteroid_shows_however_faint_it_is() {
        let mut sky = with_asteroids();
        let id = sky.object_id(Target::Asteroid(2)).unwrap();
        let is_shown = |sky: &Sky| sky.asteroids.shown.iter().any(|&(index, _)| index == 2);
        for (fov_deg, expected) in [(60.0, false), (20.0, true)] {
            show(&mut sky, 2, fov_deg);
            assert!(!is_shown(&sky), "{fov_deg}");
            sky.handle(Command::SelectObject { id });
            draw(&mut sky);
            assert_eq!(is_shown(&sky), expected, "{fov_deg}");
            sky.handle(Command::Deselect);
        }
        sky.handle(Command::SetLayer {
            layer: crate::Layer::Atmosphere,
            on: true,
            animated: false,
        });
        sky.handle(Command::SelectObject { id });
        let is_day = (0..24).any(|hour| {
            set_time(&mut sky, wall_at(0) + hour * DAY_MS / 24);
            sky.scene.sun_altitude_rad > 0.2
        });
        show(&mut sky, 2, 20.0);
        assert!(is_day && !is_shown(&sky));
    }

    #[test]
    fn asteroid_names_leave_typos_to_stars() {
        let mut sky = with_asteroids();
        let ceres = Some(Target::Asteroid(0));
        let mut found = |text: &str| -> Vec<Target> {
            sky.search(text, &["Tesu".into()])
                .iter()
                .map(|hit| hit.target)
                .collect()
        };
        assert_eq!(found("ere"), []);
        assert_eq!(found("cere").first().copied(), ceres);
        assert_eq!(found("cerse").first().copied(), ceres);
        assert_eq!(found("1 cer"), [Target::Asteroid(0)]);
        assert_eq!(
            found("test"),
            [Target::Body(astro::Body::ALL[0]), Target::Asteroid(1)]
        );
    }

    #[test]
    fn finds_ceres_by_name_and_by_1() {
        let mut sky = with_asteroids();
        let mut first = |text: &str| sky.search(text, &[]).first().map(|hit| hit.target);
        for (text, expected) in [
            ("ceres", 0),
            ("1", 0),
            ("1 Ceres", 0),
            ("433", 1),
            ("test eros", 1),
            ("(5000)", 2),
        ] {
            assert_eq!(first(text), Some(Target::Asteroid(expected)), "{text}");
        }
        assert_eq!(first("1 Test Eros"), None);
        assert_eq!(first("5001"), None);
    }
}
