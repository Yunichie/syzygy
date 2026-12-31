use std::sync::Arc;

use astro::{SatelliteElements, SatelliteOrbit, SatellitePlace, SatelliteView};
use memmap2::Mmap;
use render::{DrawList, PointInstance};

use crate::camera::Camera;
use crate::fades::Layer;
use crate::scene::Scene;
use crate::select::Target;
use crate::{Core, labels, to_f32};

pub type SatellitePack = skydata::Satellites<Mmap>;

pub(crate) const MAX_SHOWN: usize = 128;
pub(crate) const CHECK_NS: u64 = 250_000_000;
const CHECKED_AT_ONCE: usize = 500;
const LOWEST_CANDIDATE_RAD: f64 = -0.05;
const MARGIN_MAG: f64 = 0.5;
const BRIGHTEST_MAG: f64 = -4.0;
const MAX_AGE_MS: i64 = 10 * 86_400_000;
const WHITE_LINEAR: [f32; 3] = [1.0; 3];

#[derive(Debug)]
pub(crate) struct Satellites {
    pack: Arc<SatellitePack>,
    bright: Vec<Followed>,
}

#[derive(Clone, Debug)]
struct Followed {
    index: usize,
    orbit: SatelliteOrbit,
    standard_mag: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SatelliteSpot {
    pub(crate) index: usize,
    pub(crate) place: SatellitePlace,
    pub(crate) v_mag: Option<f64>,
    is_on_screen: bool,
}

#[derive(Debug, Default)]
pub(crate) struct SatelliteDots {
    spots: Vec<SatelliteSpot>,
    found: Vec<SatelliteSpot>,
    candidates: Vec<Followed>,
    next: usize,
}

impl Satellites {
    pub(crate) fn new(pack: Arc<SatellitePack>) -> Self {
        let bright = (0..pack.satellite_count())
            .filter_map(|index| {
                let satellite = pack.satellite(index)?;
                satellite
                    .is_bright
                    .then(|| Followed::new(index, &satellite))?
            })
            .collect();
        Self { pack, bright }
    }

    pub(crate) fn pack(&self) -> &Arc<SatellitePack> {
        &self.pack
    }

    pub(crate) fn may_be_seen(&self, scene: &Scene, camera: &Camera, unix_ms: i64) -> bool {
        scene.layers.shows(Layer::Satellites)
            && scene.star_limit_mag(camera.fov_rad) > BRIGHTEST_MAG
            && (unix_ms - self.pack.newest_epoch_unix_ms()).abs() <= MAX_AGE_MS
    }
}

impl Followed {
    fn new(index: usize, satellite: &skydata::Satellite) -> Option<Self> {
        Some(Self {
            index,
            orbit: orbit(&satellite.elements)?,
            standard_mag: satellite.standard_mag,
        })
    }

    fn spot(&self, view: &SatelliteView) -> Option<SatelliteSpot> {
        let place = view.place(&self.orbit)?;
        Some(SatelliteSpot {
            index: self.index,
            place,
            v_mag: place.magnitude(self.standard_mag),
            is_on_screen: false,
        })
    }
}

pub(crate) fn place(core: &Core, scene: &Scene, index: usize) -> Option<SatelliteSpot> {
    let (satellite, _) = core.satellite(index)?;
    let view = SatelliteView::new(core.bodies.ephemeris(), &scene.vantage).ok()?;
    Followed::new(index, &satellite)?.spot(&view)
}

impl SatelliteDots {
    pub(crate) fn shown(&self) -> &[SatelliteSpot] {
        &self.spots
    }

    pub(crate) fn fastest_px_per_s(&self, scene: &Scene, camera: &Camera) -> f64 {
        let speeds = self.spots.iter().filter_map(|spot| {
            let horizontal = scene.drawn_horizontal(spot.place.direction);
            let at_px = labels::on_screen(scene, camera, horizontal)?;
            Some(camera.px_per_rad_at(at_px)? * spot.place.most_rad_per_s)
        });
        speeds.fold(0.0, f64::max)
    }

    pub(crate) fn refresh(
        &mut self,
        core: &Core,
        scene: &Scene,
        camera: &Camera,
        selection: Option<Target>,
        draw: &mut DrawList,
    ) {
        find_visible(
            (core, scene, camera),
            &self.candidates,
            selection,
            &mut self.spots,
        );
        let chosen = match selection {
            Some(Target::Satellite(index)) => place(core, scene, index),
            _ => None,
        };
        let limit_mag = scene.star_limit_mag(camera.fov_rad);
        let dots = self.spots.iter().filter_map(|spot| {
            let v_mag = visible_mag(scene, limit_mag, light(scene), spot)?;
            Some(dot(spot, v_mag))
        });
        draw.bodies.extend(dots);
        draw.bodies.extend(chosen.and_then(|spot| {
            let light = scene.layers.amount(Layer::Satellites);
            Some(dot(&spot, visible_mag(scene, limit_mag, light, &spot)?))
        }));
        self.spots.extend(chosen);
    }

    pub(crate) fn check_next(
        &mut self,
        core: &Core,
        scene: &Scene,
        camera: &Camera,
        selection: Option<Target>,
    ) -> bool {
        let Some(satellites) = &core.satellites else {
            return false;
        };
        let Ok(view) = SatelliteView::new(core.bodies.ephemeris(), &scene.vantage) else {
            return false;
        };
        let count = satellites.pack.satellite_count();
        let checked = self.next..count.min(self.next + CHECKED_AT_ONCE);
        self.next = if checked.end < count { checked.end } else { 0 };
        self.candidates
            .retain(|known| !checked.contains(&known.index));
        let limit_mag = scene.star_limit_mag(camera.fov_rad) + MARGIN_MAG;
        let may_appear = |spot: SatelliteSpot| {
            let direction = spot.place.direction;
            spot.place.altitude_rad > LOWEST_CANDIDATE_RAD
                && spot
                    .v_mag
                    .is_some_and(|v_mag| scene.dimmed_mag(direction, v_mag) < limit_mag)
        };
        let faint = checked
            .filter_map(|index| Some((index, satellites.pack.satellite(index)?)))
            .filter(|(_, satellite)| !satellite.is_bright)
            .filter_map(|(index, satellite)| Followed::new(index, &satellite))
            .filter(|known| known.spot(&view).is_some_and(may_appear));
        self.candidates.extend(faint);
        find_visible(
            (core, scene, camera),
            &self.candidates,
            selection,
            &mut self.found,
        );
        let is_known = |new: &SatelliteSpot| {
            !new.is_on_screen
                || self
                    .spots
                    .iter()
                    .any(|old| old.is_on_screen && old.index == new.index)
        };
        !self.found.iter().all(is_known)
    }
}

fn light(scene: &Scene) -> f64 {
    scene.layers.amount(Layer::Satellites) * scene.layers.amount(Layer::SatelliteTime)
}

fn visible_mag(scene: &Scene, limit_mag: f64, light: f64, spot: &SatelliteSpot) -> Option<f64> {
    let direction = spot.place.direction;
    let v_mag = spot.v_mag? - 2.5 * light.log10();
    let is_visible = scene.drawn_horizontal(direction)[2] > 0.0
        && scene.dimmed_mag(direction, v_mag) < limit_mag;
    is_visible.then_some(v_mag)
}

fn dot(spot: &SatelliteSpot, v_mag: f64) -> PointInstance {
    PointInstance {
        direction: spot.place.direction.map(to_f32),
        color_linear: WHITE_LINEAR,
        motion_rad_per_year: [0.0; 3],
        moves: false,
        v_mag: to_f32(v_mag),
    }
}

fn find_visible(
    (core, scene, camera): (&Core, &Scene, &Camera),
    candidates: &[Followed],
    selection: Option<Target>,
    spots: &mut Vec<SatelliteSpot>,
) {
    spots.clear();
    let light = light(scene);
    let Some(satellites) = core.satellites.as_ref().filter(|_| light > 0.0) else {
        return;
    };
    let Ok(view) = SatelliteView::new(core.bodies.ephemeris(), &scene.vantage) else {
        return;
    };
    let limit_mag = scene.star_limit_mag(camera.fov_rad);
    let known = satellites.bright.iter().chain(candidates);
    let others = known.filter(|known| selection != Some(Target::Satellite(known.index)));
    spots.extend(others.filter_map(|known| {
        let spot = known.spot(&view)?;
        visible_mag(scene, limit_mag, light, &spot)?;
        let horizontal = scene.drawn_horizontal(spot.place.direction);
        Some(SatelliteSpot {
            is_on_screen: labels::on_screen(scene, camera, horizontal).is_some(),
            ..spot
        })
    }));
    let mag = |spot: &SatelliteSpot| spot.v_mag.unwrap_or(f64::INFINITY);
    spots.sort_unstable_by(|a, b| {
        let by_place = b.is_on_screen.cmp(&a.is_on_screen);
        by_place.then(mag(a).total_cmp(&mag(b)))
    });
    let is_chosen = matches!(selection, Some(Target::Satellite(_)));
    spots.truncate(MAX_SHOWN - usize::from(is_chosen));
}

pub(crate) fn orbit(elements: &skydata::SatelliteElements) -> Option<SatelliteOrbit> {
    SatelliteOrbit::new(&SatelliteElements {
        epoch_unix_us: elements.epoch_unix_us,
        mean_motion_turns_per_day: elements.mean_motion_turns_per_day,
        eccentricity: elements.eccentricity,
        inclination_deg: elements.inclination_deg,
        node_deg: elements.node_deg,
        perigee_deg: elements.perigee_deg,
        mean_anomaly_deg: elements.mean_anomaly_deg,
        drag_per_earth_radius: elements.drag_per_earth_radius,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::faint::tests::look_at;
    use crate::sky::tests::golden_core;
    use crate::{Command, LabelStyle, LabelText, Layer, SatelliteKind, Sky, Target};

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden-satellites.syzp");
    const NEXT: &[u8] = include_bytes!("../../skydata/tests/data/golden-satellites-next.syzp");
    const MANY: &[u8] = include_bytes!("../../skydata/tests/data/golden-satellites-many.syzp");
    const FRAME_NS: u64 = 16_700_000;
    const SHADOW_MS: i64 = EPOCH_MS + 31_020_000;
    const STATION: Target = Target::Satellite(0);
    pub(crate) const EPOCH_MS: i64 = 1_796_731_200_000;
    pub(crate) const TOP_MS: i64 = EPOCH_MS + 1_464_000;

    fn pack(bytes: &[u8]) -> Arc<SatellitePack> {
        let Ok(pack) = SatellitePack::open(crate::tests::mapped(bytes)) else {
            panic!("the golden satellite pack did not read");
        };
        Arc::new(pack)
    }

    pub(crate) fn golden() -> Arc<SatellitePack> {
        pack(GOLDEN)
    }

    pub(crate) fn sky_at(unix_ms: i64) -> Sky {
        let observer = astro::Observer {
            latitude_rad: 23.0_f64.to_radians(),
            longitude_east_rad: 26.0_f64.to_radians(),
        };
        Sky::new(golden_core(), 1080, 2400, 2.625, unix_ms, observer)
    }

    pub(crate) fn with_satellites(unix_ms: i64) -> Sky {
        let mut sky = sky_at(unix_ms);
        sky.add_satellites(golden());
        sky
    }

    fn draw(sky: &mut Sky, unix_ms: i64) -> DrawList {
        sky.redraw_at(0);
        let Some(draw) = sky.frame(1, unix_ms) else {
            panic!("nothing was drawn");
        };
        draw.clone()
    }

    fn shown(sky: &Sky) -> usize {
        sky.satellites.spots.len()
    }

    fn shown_at(unix_ms: i64) -> usize {
        let mut sky = with_satellites(unix_ms);
        draw(&mut sky, unix_ms);
        shown(&sky)
    }

    #[test]
    fn a_station_is_drawn_where_it_is() {
        let without = draw(&mut sky_at(TOP_MS), TOP_MS).bodies.len();
        let mut sky = with_satellites(TOP_MS);
        let bodies = draw(&mut sky, TOP_MS).bodies;
        assert_eq!(shown(&sky), 1);
        assert_eq!(bodies.len(), without + 1);
        let direction = bodies[without].direction.map(f64::from);
        let [azimuth_rad, altitude_rad] =
            crate::sky::azimuth_altitude_rad(sky.scene.drawn_horizontal(direction));
        assert!((altitude_rad.to_degrees() - 60.24).abs() < 0.05);
        assert!((azimuth_rad.to_degrees() - 311.05).abs() < 0.05);
        assert!(!bodies[without].moves && bodies[without].v_mag < -2.0);
    }

    #[test]
    fn satellites_need_sunlight_and_darkness() {
        let morning_ms = EPOCH_MS - 11_060_000;
        let shadow_ms = EPOCH_MS + 31_020_000;
        for unix_ms in [morning_ms, shadow_ms] {
            assert_eq!(shown_at(unix_ms), 0, "{unix_ms}");
        }
    }

    #[test]
    fn satellites_below_the_horizon_are_not_drawn() {
        let later_ms = TOP_MS + 2_400_000;
        let mut sky = with_satellites(later_ms);
        for layer in [Layer::Ground, Layer::Atmosphere] {
            sky.handle(Command::SetLayer {
                layer,
                on: false,
                animated: false,
            });
        }
        draw(&mut sky, later_ms);
        assert_eq!(shown(&sky), 0);
    }

    #[test]
    fn only_the_brightest_are_drawn() {
        let mut sky = with_satellites(TOP_MS);
        let satellites = sky.core.satellites.as_mut().unwrap();
        let station = satellites.bright[0].clone();
        satellites.bright = (0..140_u16)
            .map(|index| Followed {
                index: usize::from(index),
                standard_mag: f64::from(index * 37 % 140) / 100.0,
                orbit: station.orbit.clone(),
            })
            .collect();
        let bodies = draw(&mut sky, TOP_MS).bodies.len();
        assert!(bodies <= render::MAX_BODIES);
        let spots = &sky.satellites.spots;
        assert_eq!(spots.len(), MAX_SHOWN);
        assert!(spots.windows(2).all(|pair| pair[0].v_mag < pair[1].v_mag));
        let [first, last] = [&spots[0], &spots[MAX_SHOWN - 1]].map(|spot| spot.v_mag.unwrap());
        assert!((last - first - 1.27).abs() < 1e-9);
    }

    #[test]
    fn a_new_file_replaces_the_old_one() {
        let mut sky = with_satellites(TOP_MS);
        let credits: Vec<(String, String)> = sky
            .sources()
            .map(|(title, credit)| (title.to_owned(), credit.to_owned()))
            .collect();
        assert_eq!(
            credits.len(),
            sky_at(TOP_MS).sources().count() + golden().credits().len()
        );
        sky.core.satellites.as_mut().unwrap().bright.clear();
        sky.add_satellites(golden());
        assert!(
            sky.sources()
                .eq(credits.iter().map(|(title, credit)| (&**title, &**credit)))
        );
        draw(&mut sky, TOP_MS);
        assert_eq!(shown(&sky), 1);
    }

    #[test]
    fn drawing_satellites_does_not_allocate() {
        let mut sky = with_satellites(TOP_MS);
        let buffers = |sky: &mut Sky| {
            sky.redraw_at(0);
            let Some(draw) = sky.frame(1, TOP_MS) else {
                panic!("nothing was drawn");
            };
            let bodies = [draw.bodies.as_ptr() as usize, draw.bodies.capacity()];
            let spots = &sky.satellites.spots;
            [bodies, [spots.as_ptr() as usize, spots.capacity()]]
        };
        assert_eq!(buffers(&mut sky), buffers(&mut sky));
    }

    #[test]
    fn switched_off_satellites_fade_out() {
        let mut sky = with_satellites(TOP_MS);
        let switch = |on, animated| Command::SetLayer {
            layer: Layer::Satellites,
            on,
            animated,
        };
        let last_mag = |sky: &mut Sky, now_ns| {
            sky.redraw_at(0);
            let bodies = sky.frame(now_ns, TOP_MS).map(|draw| draw.bodies.clone());
            bodies.unwrap().last().unwrap().v_mag
        };
        let full_mag = last_mag(&mut sky, 1);
        sky.handle(switch(false, true));
        last_mag(&mut sky, 2);
        assert!(last_mag(&mut sky, 450_000_000) > full_mag + 0.3);
        sky.handle(switch(false, false));
        draw(&mut sky, TOP_MS);
        assert_eq!(shown(&sky), 0);
    }

    fn wall_ms(from_ms: i64, now_ns: u64) -> i64 {
        from_ms + i64::try_from(now_ns / 1_000_000).unwrap()
    }

    fn run_on(sky: &mut Sky, now_ns: &mut u64, seconds: u64, mut each: impl FnMut(&Sky)) {
        let until_ns = *now_ns + seconds * 1_000_000_000;
        while *now_ns <= until_ns {
            if sky.frame(*now_ns, wall_ms(TOP_MS, *now_ns)).is_some() {
                each(sky);
            }
            *now_ns = if sky.is_animating() {
                *now_ns + FRAME_NS
            } else {
                sky.next_frame_ns().unwrap()
            };
        }
    }

    fn look_at_station(sky: &mut Sky, unix_ms: i64) {
        draw(sky, unix_ms);
        look_at(sky, sky.satellites.spots[0].place.direction, 90.0);
    }

    fn with_many(unix_ms: i64) -> Sky {
        let mut sky = sky_at(unix_ms);
        sky.add_faint_stars(crate::faint::tests::golden_faint());
        sky.add_satellites(pack(MANY));
        sky
    }

    fn all_visible(sky: &Sky) -> Vec<usize> {
        let limit_mag = sky.scene.star_limit_mag(sky.camera.fov_rad);
        let count = sky.core.satellites.as_ref().unwrap().pack.satellite_count();
        let is_visible = |index: &usize| {
            let spot = place(&sky.core, &sky.scene, *index).unwrap();
            let direction = spot.place.direction;
            sky.scene.drawn_horizontal(direction)[2] > 0.0
                && spot
                    .v_mag
                    .is_some_and(|v_mag| sky.scene.dimmed_mag(direction, v_mag) < limit_mag)
        };
        (0..count).filter(is_visible).collect()
    }

    fn on_screen(sky: &Sky, indices: impl IntoIterator<Item = usize>) -> Vec<usize> {
        let mut seen: Vec<usize> = indices
            .into_iter()
            .filter(|&index| {
                let spot = place(&sky.core, &sky.scene, index).unwrap();
                let horizontal = sky.scene.drawn_horizontal(spot.place.direction);
                labels::on_screen(&sky.scene, &sky.camera, horizontal).is_some()
            })
            .collect();
        seen.sort_unstable();
        seen
    }

    fn drawn(sky: &Sky) -> Vec<usize> {
        let mut drawn: Vec<usize> = sky.satellites.spots.iter().map(|spot| spot.index).collect();
        drawn.sort_unstable();
        drawn
    }

    fn check_for(sky: &mut Sky, now_ns: &mut u64, checks: u64) {
        for _ in 0..checks {
            *now_ns += CHECK_NS;
            sky.frame(*now_ns, TOP_MS);
        }
    }

    #[test]
    fn a_round_finds_what_checking_all_finds() {
        let mut sky = with_many(TOP_MS);
        sky.handle(Command::SetRate { rate: 0.0 });
        let mut now_ns = 0;
        let mut found = 0;
        for unix_ms in [TOP_MS, TOP_MS + 3_600_000, SHADOW_MS, TOP_MS + 120_000] {
            let animated = false;
            sky.handle(Command::SetTime { unix_ms, animated });
            check_for(&mut sky, &mut now_ns, 8);
            let expected = all_visible(&sky);
            assert_eq!(drawn(&sky), expected, "{unix_ms}");
            found = found.max(expected.len());
        }
        assert!((10..MAX_SHOWN).contains(&found), "{found}");
    }

    #[test]
    fn zooming_in_finds_fainter_satellites() {
        let mut sky = with_many(TOP_MS);
        sky.handle(Command::SetRate { rate: 0.0 });
        let mut now_ns = 0;
        check_for(&mut sky, &mut now_ns, 5);
        let wide = all_visible(&sky);
        sky.camera.fov_rad = 1.0_f64.to_radians();
        sky.redraw_at(0);
        check_for(&mut sky, &mut now_ns, 4);
        sky.redraw_at(0);
        check_for(&mut sky, &mut now_ns, 1);
        let faint = all_visible(&sky);
        assert!(faint.len() > 70.max(wide.len()), "{}", faint.len());
        assert_eq!(drawn(&sky), faint);
    }

    #[test]
    fn dots_on_the_screen_come_first() {
        let mut sky = with_many(TOP_MS);
        sky.handle(Command::SetRate { rate: 0.0 });
        let mut now_ns = 0;
        check_for(&mut sky, &mut now_ns, 5);
        let mut spots = sky.satellites.spots.clone();
        spots.sort_by(|a, b| a.v_mag.unwrap().total_cmp(&b.v_mag.unwrap()));
        let [brightest, .., faintest] = &spots[..] else {
            panic!("{spots:?}");
        };
        let satellites = sky.core.satellites.as_mut().unwrap();
        let elsewhere = satellites.pack.satellite(brightest.index).unwrap();
        let elsewhere = Followed::new(brightest.index, &elsewhere).unwrap();
        satellites.bright = vec![elsewhere; MAX_SHOWN];
        look_at(&mut sky, faintest.place.direction, 5.0);
        sky.redraw_at(0);
        check_for(&mut sky, &mut now_ns, 4);
        assert_eq!(on_screen(&sky, [brightest.index]), []);
        assert_eq!(sky.satellites.spots.len(), MAX_SHOWN);
        assert!(drawn(&sky).contains(&faintest.index));
    }

    #[test]
    fn no_satellite_is_late_by_more_than_a_round() {
        let mut sky = with_many(TOP_MS);
        let mut now_ns = 0;
        check_for(&mut sky, &mut now_ns, 5);
        let start_ns = now_ns;
        let mut missing: Vec<usize> = Vec::new();
        while now_ns < start_ns + 60_000_000_000 {
            for _ in 0..4 {
                now_ns += CHECK_NS;
                sky.redraw_at(0);
                sky.frame(now_ns, wall_ms(TOP_MS, now_ns));
            }
            let drawn = drawn(&sky);
            let late = all_visible(&sky);
            let late: Vec<usize> = late
                .into_iter()
                .filter(|index| !drawn.contains(index))
                .collect();
            assert!(late.iter().all(|index| !missing.contains(index)));
            missing = late;
        }
    }

    #[test]
    fn a_new_file_starts_a_new_round() {
        let mut sky = with_many(TOP_MS);
        let mut now_ns = 0;
        check_for(&mut sky, &mut now_ns, 3);
        assert!(!sky.satellites.candidates.is_empty());
        sky.add_satellites(golden());
        check_for(&mut sky, &mut now_ns, 2);
        assert_eq!(drawn(&sky), all_visible(&sky));
        assert!(
            sky.satellites
                .candidates
                .iter()
                .all(|known| known.index < 5)
        );
    }

    #[test]
    fn an_empty_night_draws_nothing_new() {
        let empty_ms = SHADOW_MS + 300_000;
        let night = |mut sky: Sky| {
            let (mut now_ns, mut frames, mut checks) = (1, 0, 0);
            while now_ns < 1_800_000_000_000 {
                match sky.frame(now_ns, wall_ms(empty_ms, now_ns)) {
                    Some(_) => frames += 1,
                    None => checks += 1,
                }
                now_ns = sky.next_frame_ns().unwrap();
            }
            (frames, checks)
        };
        let (frames, checks) = night(with_satellites(empty_ms));
        assert_eq!((frames, 0), night(sky_at(empty_ms)));
        assert!((6_500..7_250).contains(&checks), "{checks}");
    }

    #[test]
    fn a_check_needs_darkness_a_fresh_file_and_the_switch() {
        let next_ns = |mut sky: Sky, unix_ms, on| {
            sky.handle(Command::SetLayer {
                layer: Layer::Satellites,
                on,
                animated: false,
            });
            sky.frame(1, unix_ms);
            sky.next_frame_ns()
        };
        let noon_ms = EPOCH_MS - 14_400_000;
        let late_ms = SHADOW_MS + 11 * 86_400_000;
        for (unix_ms, on, is_checked) in [
            (SHADOW_MS, true, true),
            (SHADOW_MS, false, false),
            (noon_ms, true, false),
            (late_ms, true, false),
        ] {
            let slow_ns = next_ns(sky_at(unix_ms), unix_ms, on);
            let expected_ns = if is_checked {
                Some(1 + CHECK_NS)
            } else {
                slow_ns
            };
            let checked_ns = next_ns(with_satellites(unix_ms), unix_ms, on);
            assert_eq!(checked_ns, expected_ns, "{unix_ms} {on}");
            assert!(slow_ns > Some(1 + CHECK_NS));
        }
    }

    #[test]
    fn a_new_dot_is_drawn_at_once() {
        for start_ms in (0..5).map(|second| TOP_MS - 180_000 + second * 1_000) {
            let mut sky = with_satellites(start_ms);
            let mut later = with_satellites(TOP_MS);
            look_at_station(&mut later, TOP_MS);
            std::mem::swap(&mut sky.camera, &mut later.camera);
            let mut now_ns = 1;
            while !sky.satellites.spots.iter().any(|spot| spot.is_on_screen) {
                sky.frame(now_ns, wall_ms(start_ms, now_ns));
                now_ns = sky.next_frame_ns().unwrap();
            }
            let direction = sky.satellites.spots[0].place.direction;
            let [x, y] = sky.scene.screen_px(&sky.camera, direction).unwrap();
            let from_edge_px = x.min(1080.0 - x).min(y).min(2400.0 - y);
            let px_per_s = sky.satellites.fastest_px_per_s(&sky.scene, &sky.camera);
            assert!(from_edge_px <= 0.3 * px_per_s, "{from_edge_px} {px_per_s}");
        }
    }

    #[test]
    fn a_check_allocates_nothing() {
        let mut sky = with_many(TOP_MS);
        sky.handle(Command::SetRate { rate: 0.0 });
        let mut now_ns = 0;
        check_for(&mut sky, &mut now_ns, 8);
        let buffers = |sky: &Sky| {
            let dots = &sky.satellites;
            [
                (
                    dots.candidates.as_ptr() as usize,
                    dots.candidates.capacity(),
                ),
                (dots.found.as_ptr() as usize, dots.found.capacity()),
                (dots.spots.as_ptr() as usize, dots.spots.capacity()),
            ]
        };
        let before = buffers(&sky);
        check_for(&mut sky, &mut now_ns, 8);
        assert_eq!(buffers(&sky), before);
    }

    #[test]
    fn a_visible_station_moves_half_a_pixel_per_frame() {
        let mut sky = with_satellites(TOP_MS);
        look_at_station(&mut sky, TOP_MS);
        let mut last_px: Option<[f64; 2]> = None;
        let mut largest_px = 0.0_f64;
        run_on(&mut sky, &mut 0, 20, |sky| {
            let direction = sky.satellites.spots[0].place.direction;
            let px = sky.scene.screen_px(&sky.camera, direction).unwrap();
            if let Some([x, y]) = last_px.replace(px) {
                largest_px = largest_px.max((px[0] - x).hypot(px[1] - y));
            }
        });
        assert!((0.25..0.55).contains(&largest_px), "{largest_px}");
    }

    #[test]
    fn satellites_out_of_sight_add_no_frames() {
        let next_ns = |sky: &mut Sky, unix_ms| {
            sky.redraw_at(0);
            sky.frame(1, unix_ms);
            sky.next_frame_ns()
        };
        let check_ns = Some(1 + CHECK_NS);
        assert_eq!(
            next_ns(&mut with_satellites(SHADOW_MS), SHADOW_MS),
            check_ns
        );
        let mut sky = with_satellites(TOP_MS);
        look_at_station(&mut sky, TOP_MS);
        let altitude_rad = std::mem::replace(&mut sky.camera.altitude_rad, -1.0);
        assert_eq!(next_ns(&mut sky, TOP_MS), check_ns);
        sky.camera.altitude_rad = altitude_rad;
        assert!(next_ns(&mut sky, TOP_MS) < check_ns);
        sky.handle(Command::SetRate { rate: 0.0 });
        assert_eq!(next_ns(&mut sky, TOP_MS), check_ns);
    }

    #[test]
    fn fast_time_hides_satellites_at_once() {
        let mut sky = with_satellites(TOP_MS);
        look_at_station(&mut sky, TOP_MS);
        let mut now_ns = 0;
        let mut frame = |sky: &mut Sky| {
            now_ns += 16_700_000;
            sky.frame(now_ns, wall_ms(TOP_MS, now_ns));
            shown(sky)
        };
        let unix_ms = TOP_MS + 43_200_000;
        let animated = true;
        for command in [
            Command::SetRate { rate: 3_600.0 },
            Command::SetRate { rate: -60.0 },
            Command::ShiftTime { by_ms: 1_000 },
            Command::SetTime { unix_ms, animated },
        ] {
            sky.handle(command);
            assert_eq!(frame(&mut sky), 0, "{command:?}");
            sky.handle(Command::SetRate { rate: 1.0 });
            sky.handle(Command::SetTime {
                unix_ms: TOP_MS,
                animated: false,
            });
            for _ in 0..60 {
                frame(&mut sky);
            }
            assert_eq!(frame(&mut sky), 1, "{command:?}");
        }
    }

    #[test]
    fn switched_off_satellites_add_no_frames() {
        let mut sky = with_satellites(TOP_MS);
        sky.handle(Command::SetLayer {
            layer: Layer::Satellites,
            on: false,
            animated: false,
        });
        draw(&mut sky, TOP_MS);
        sky.handle(Command::ShiftTime { by_ms: 60_000 });
        sky.frame(2, TOP_MS);
        assert!(!sky.is_animating());
    }

    #[test]
    fn dragging_time_hides_satellites_until_it_rests() {
        let mut sky = with_satellites(TOP_MS);
        look_at_station(&mut sky, TOP_MS);
        let mut now_ns = 0;
        for step in 0..10 {
            let unix_ms = TOP_MS + step * 1_000;
            let animated = false;
            sky.handle(Command::SetTime { unix_ms, animated });
            for _ in 0..6 {
                now_ns += 16_700_000;
                sky.frame(now_ns, wall_ms(TOP_MS, now_ns));
            }
        }
        assert_eq!(shown(&sky), 0);
        let last_ns = now_ns;
        while now_ns < last_ns + 750_000_000 {
            now_ns = if sky.is_animating() {
                now_ns + 16_700_000
            } else {
                sky.next_frame_ns().unwrap()
            };
            sky.frame(now_ns, wall_ms(TOP_MS, now_ns));
        }
        assert_eq!(shown(&sky), 1);
    }

    fn select(sky: &mut Sky, target: Target) {
        let id = sky.object_id(target).unwrap();
        sky.handle(Command::SelectObject { id });
    }

    fn selected_number(sky: &Sky) -> Option<u32> {
        let Target::Satellite(index) = sky.selection()? else {
            return None;
        };
        Some(sky.core().satellite(index)?.0.number)
    }

    #[test]
    fn a_tap_finds_a_moving_satellite() {
        let mut sky = with_satellites(TOP_MS);
        look_at_station(&mut sky, TOP_MS);
        draw(&mut sky, TOP_MS);
        let direction = sky.satellites.spots[0].place.direction;
        let px = sky.scene.screen_px(&sky.camera, direction).unwrap();
        sky.handle(Command::Select {
            x_px: px[0] + 5.0,
            y_px: px[1],
        });
        assert_eq!(selected_number(&sky), Some(25_544));
        let selected = sky.selected().unwrap();
        assert!((selected.altitude_rad.to_degrees() - 60.24).abs() < 0.05);
        assert!(selected.up && selected.v_mag.unwrap() < -2.0);
        assert_eq!(selected.constellation, None);
        assert_eq!(selected.events, crate::Events::default());
    }

    #[test]
    fn a_satellite_has_facts_instead_of_a_curve() {
        let mut sky = with_satellites(TOP_MS);
        select(&mut sky, STATION);
        draw(&mut sky, TOP_MS);
        let details = sky.details().unwrap();
        assert!(details.curve.is_none() && details.pass == crate::Events::default());
        let facts = details.satellite.unwrap();
        assert!((400.0..430.0).contains(&facts.height_km), "{facts:?}");
        assert_eq!(facts.launch_year, 1998);
        assert_eq!(facts.orbit_unix_ms, EPOCH_MS);
        let Some(crate::Distance::Kilometres(distance_km)) = details.distance else {
            panic!("a satellite has a distance");
        };
        assert!((460.0..500.0).contains(&distance_km), "{distance_km}");
        let shadow_ms = EPOCH_MS + 31_020_000;
        let mut sky = with_satellites(shadow_ms);
        select(&mut sky, STATION);
        draw(&mut sky, shadow_ms);
        assert_eq!(sky.selected().unwrap().v_mag, None);
        assert!(sky.details().unwrap().satellite.is_some());
    }

    #[test]
    fn the_selection_survives_a_new_file() {
        let mut sky = with_satellites(TOP_MS);
        select(&mut sky, Target::Satellite(1));
        assert_eq!(selected_number(&sky), Some(48_274));
        sky.add_satellites(pack(NEXT));
        assert_eq!(sky.selection(), Some(Target::Satellite(2)));
        assert_eq!(selected_number(&sky), Some(48_274));
        sky.add_satellites(golden());
        select(&mut sky, STATION);
        sky.add_satellites(pack(NEXT));
        assert_eq!(sky.selection(), None);
    }

    #[test]
    fn an_old_id_never_means_another_satellite() {
        let mut sky = with_satellites(TOP_MS);
        look_at_station(&mut sky, TOP_MS);
        draw(&mut sky, TOP_MS);
        let direction = sky.satellites.spots[0].place.direction;
        let [x_px, y_px] = sky.scene.screen_px(&sky.camera, direction).unwrap();
        let [station, tiangong] =
            [STATION, Target::Satellite(1)].map(|target| sky.object_id(target).unwrap());
        sky.add_satellites(pack(NEXT));
        assert_eq!(sky.core().target(station), None);
        assert_eq!(sky.core().target(tiangong), Some(Target::Satellite(2)));
        sky.handle(Command::Select { x_px, y_px });
        assert!(!matches!(sky.selection(), Some(Target::Satellite(_))));
    }

    #[test]
    fn a_faint_satellite_can_be_selected() {
        let mut sky = with_satellites(TOP_MS);
        select(&mut sky, Target::Satellite(3));
        draw(&mut sky, TOP_MS);
        assert_eq!(selected_number(&sky), Some(90_002));
        let selected = sky.selected().unwrap();
        let place = place(&sky.core, &sky.scene, 3).unwrap().place;
        assert!((selected.altitude_rad - place.altitude_rad).abs() < 0.02);
        assert_eq!(sky.satellites.spots.len(), 2);
    }

    #[test]
    fn ids_do_not_overlap() {
        let mut sky = with_satellites(TOP_MS);
        sky.add_galaxies(crate::galaxies::tests::golden());
        let count = golden().satellite_count();
        for index in 0..count {
            let id = sky.object_id(Target::Satellite(index)).unwrap();
            assert_eq!(sky.core().target(id), Some(Target::Satellite(index)));
        }
        let station = sky.object_id(STATION).unwrap();
        assert_eq!(station, (1 << 27) + 25_544);
        for unknown in [1 << 27, station - 1, station + 1, u32::MAX] {
            assert_eq!(sky.core().target(unknown), None);
        }
    }

    #[test]
    fn a_selected_satellite_stays_in_fast_time() {
        let mut sky = with_satellites(TOP_MS);
        look_at_station(&mut sky, TOP_MS);
        let others = draw(&mut sky, TOP_MS).bodies.len() - 1;
        select(&mut sky, STATION);
        sky.handle(Command::SetRate { rate: 60.0 });
        let mut now_ns = 0;
        for _ in 0..30 {
            now_ns += FRAME_NS;
            sky.frame(now_ns, wall_ms(TOP_MS, now_ns));
        }
        sky.redraw_at(0);
        let dots = sky.frame(now_ns + 1, wall_ms(TOP_MS, now_ns));
        assert_eq!(dots.unwrap().bodies.len(), others + 1);
    }

    fn centre_on(sky: &mut Sky, target: Target) {
        select(sky, target);
        sky.handle(Command::Centre { animated: true });
    }

    fn from_centre_px(sky: &Sky) -> f64 {
        let (icrs, _) = sky.place(sky.selection().unwrap()).unwrap();
        let px = sky.camera.project(sky.scene.drawn_horizontal(icrs));
        let centre_px = [sky.camera.width_px, sky.camera.height_px].map(|px| f64::from(px) / 2.0);
        px.map_or(f64::INFINITY, |px| {
            (px[0] - centre_px[0]).hypot(px[1] - centre_px[1])
        })
    }

    #[test]
    fn centre_follows_a_satellite() {
        let mut sky = with_satellites(TOP_MS);
        centre_on(&mut sky, STATION);
        let mut now_ns = 0;
        run_on(&mut sky, &mut now_ns, 2, |_| {});
        let mut frames = 0;
        run_on(&mut sky, &mut now_ns, 60, |sky| {
            frames += 1;
            assert!(from_centre_px(sky) < 1.0);
        });
        assert!((600..3_700).contains(&frames), "{frames}");
        assert!(!sky.is_animating());
    }

    #[test]
    fn centre_zooms_only_where_it_helps() {
        let twilight_ms = EPOCH_MS - 25 * 60_000;
        let day_ms = EPOCH_MS - 185 * 60_000;
        for (index, unix_ms, latitude_deg, zooms) in [
            (0, TOP_MS, 23.0_f64, false),
            (3, twilight_ms, 10.0, true),
            (2, day_ms, 23.0, false),
        ] {
            let mut sky = with_satellites(unix_ms);
            let observer = astro::Observer {
                latitude_rad: latitude_deg.to_radians(),
                ..sky.observer()
            };
            sky.handle(Command::SetObserver { observer });
            sky.add_faint_stars(crate::faint::tests::golden_faint());
            let mut now_ns = 0;
            let mut run = |sky: &mut Sky| {
                for _ in 0..120 {
                    now_ns += FRAME_NS;
                    sky.frame(now_ns, wall_ms(unix_ms, now_ns));
                }
            };
            run(&mut sky);
            let wide_rad = sky.camera.fov_rad;
            centre_on(&mut sky, Target::Satellite(index));
            run(&mut sky);
            assert_eq!(sky.camera.fov_rad < wide_rad, zooms, "{index} {unix_ms}");
        }
    }

    #[test]
    fn other_objects_still_drift() {
        let mut sky = with_satellites(TOP_MS);
        centre_on(&mut sky, Target::Body(astro::Body::Jupiter));
        let mut now_ns = 0;
        run_on(&mut sky, &mut now_ns, 120, |_| {});
        assert!(from_centre_px(&sky) > 4.0);
    }

    #[test]
    fn a_drag_ends_following() {
        let mut sky = with_satellites(TOP_MS);
        centre_on(&mut sky, STATION);
        let mut now_ns = 0;
        run_on(&mut sky, &mut now_ns, 2, |_| {});
        let [x_px, y_px] = [540.0, 1_200.0];
        sky.handle(Command::DragStart { x_px, y_px });
        sky.handle(Command::DragTo {
            x_px: x_px + 30.0,
            y_px,
        });
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 0.0,
            velocity_y_px_per_s: 0.0,
        });
        run_on(&mut sky, &mut now_ns, 10, |_| {});
        assert!(from_centre_px(&sky) > 50.0);
    }

    #[test]
    fn a_pinch_keeps_following() {
        let mut sky = with_satellites(TOP_MS);
        centre_on(&mut sky, STATION);
        let mut now_ns = 0;
        run_on(&mut sky, &mut now_ns, 2, |_| {});
        let fov_rad = sky.camera.fov_rad;
        let touch = |x_px| Command::DragStart {
            x_px,
            y_px: 1_200.0,
        };
        sky.handle(touch(400.0));
        sky.handle(touch(500.0));
        for step in 0..10 {
            sky.handle(Command::Zoom { scale: 1.05 });
            sky.handle(Command::DragTo {
                x_px: 500.0 + f64::from(step),
                y_px: 1_200.0,
            });
            now_ns += FRAME_NS;
            sky.frame(now_ns, wall_ms(TOP_MS, now_ns));
        }
        sky.handle(touch(400.0));
        sky.handle(Command::DragEnd {
            velocity_x_px_per_s: 300.0,
            velocity_y_px_per_s: 0.0,
        });
        run_on(&mut sky, &mut now_ns, 2, |_| {});
        run_on(&mut sky, &mut now_ns, 10, |sky| {
            assert!(from_centre_px(sky) < 1.0);
        });
        assert!(sky.camera.fov_rad < 0.7 * fov_rad);
    }

    #[test]
    fn other_choices_end_following() {
        let id = |target| with_satellites(TOP_MS).object_id(target).unwrap();
        let observer = sky_at(TOP_MS).observer();
        for command in [
            Command::Deselect,
            Command::SelectObject {
                id: id(Target::Body(astro::Body::Jupiter)),
            },
            Command::SetObserver { observer },
            Command::Point {
                quaternion: [0.0, 0.0, 0.0, 1.0],
                quarter_turns: 0,
                declination_rad: 0.0,
            },
        ] {
            let mut sky = with_satellites(TOP_MS);
            centre_on(&mut sky, STATION);
            let mut now_ns = 0;
            run_on(&mut sky, &mut now_ns, 2, |_| {});
            sky.handle(command);
            sky.handle(Command::StopPointing { animated: false });
            select(&mut sky, STATION);
            run_on(&mut sky, &mut now_ns, 10, |_| {});
            assert!(from_centre_px(&sky) > 50.0, "{command:?}");
        }
    }

    #[test]
    fn following_ends_at_the_horizon() {
        let mut sky = with_satellites(TOP_MS);
        centre_on(&mut sky, STATION);
        let mut now_ns = 0;
        let mut lowest_rad = f64::INFINITY;
        run_on(&mut sky, &mut now_ns, 420, |sky| {
            lowest_rad = lowest_rad.min(sky.camera.altitude_rad);
        });
        assert!((0.0..0.01).contains(&lowest_rad), "{lowest_rad}");
        let azimuth_rad = sky.camera.azimuth_rad;
        run_on(&mut sky, &mut now_ns, 60, |_| {});
        assert!((sky.camera.azimuth_rad - azimuth_rad).abs() < 1e-12);
    }

    #[test]
    fn the_station_keeps_its_name() {
        let mut sky = with_satellites(TOP_MS);
        look_at_station(&mut sky, TOP_MS);
        let [station, rocket] =
            [STATION, Target::Satellite(2)].map(|target| sky.object_id(target).unwrap());
        let is_asked = |sky: &mut Sky, id| {
            draw(sky, TOP_MS);
            sky.label_requests().contains(&id)
        };
        assert!(is_asked(&mut sky, station));
        assert!(!is_asked(&mut sky, rocket));
        assert_eq!(
            sky.label_text(station),
            Some(LabelText::Satellite {
                number: 25_544,
                kind: SatelliteKind::Station,
                name: "ISS (ZARYA)",
            })
        );
        assert_eq!(sky.label_style(station), Some(LabelStyle::Planet));
        assert_eq!(sky.label_style(rocket), Some(LabelStyle::FaintStar));
        sky.handle(Command::SetLayer {
            layer: Layer::Names,
            on: false,
            animated: false,
        });
        assert!(!is_asked(&mut sky, station));
        select(&mut sky, Target::Satellite(2));
        let direction = place(&sky.core, &sky.scene, 2).unwrap().place.direction;
        sky.handle(Command::SetLayer {
            layer: Layer::Ground,
            on: false,
            animated: false,
        });
        look_at(&mut sky, direction, 90.0);
        assert!(is_asked(&mut sky, rocket));
    }

    fn found(sky: &mut Sky, text: &str) -> Vec<Target> {
        let hits = sky.search(text, &["Sun".to_owned()]);
        hits.iter().map(|hit| hit.target).collect()
    }

    #[test]
    fn stations_are_found_by_their_names() {
        let mut sky = with_satellites(TOP_MS);
        for (index, texts) in [
            &["iss", "space station", "International", "25544"][..],
            &["tiangong", "Chinese Space Station", "css", "48274"],
        ]
        .into_iter()
        .enumerate()
        {
            for text in texts {
                let hits = found(&mut sky, text);
                let wanted = Target::Satellite(index);
                assert_eq!(hits.first(), Some(&wanted), "{text}");
                let is_wanted = |&&hit: &&Target| hit == wanted;
                assert_eq!(hits.iter().filter(is_wanted).count(), 1, "{text}");
            }
        }
    }

    #[test]
    fn satellites_rank_last() {
        let mut sky = sky_at(TOP_MS);
        sky.add_asteroids(crate::asteroids::tests::golden());
        let texts = ["star", "433"];
        let without = texts.map(|text| found(&mut sky, text));
        assert_eq!(without[1], [Target::Asteroid(1)]);
        sky.add_satellites(pack(NEXT));
        for (text, mut expected) in texts.into_iter().zip(without) {
            assert!(!expected.is_empty());
            expected.push(Target::Satellite(1));
            assert_eq!(found(&mut sky, text), expected, "{text}");
        }
    }

    #[test]
    fn any_satellite_can_be_found() {
        let mut sky = with_satellites(TOP_MS);
        for text in ["test far", "far", "100003"] {
            assert_eq!(found(&mut sky, text), [Target::Satellite(4)], "{text}");
        }
        assert_eq!(found(&mut sky, "100004"), []);
        let crowd: Vec<String> = (0..25).map(|at| format!("100003 {at}")).collect();
        let last = sky.search("100003", &crowd).pop().unwrap();
        assert_eq!(last.target, Target::Satellite(4));
        assert_eq!(found(&mut sky, "  "), [Target::Body(astro::Body::ALL[0])]);
        let later_ms = TOP_MS + 11 * 86_400_000;
        let mut sky = with_satellites(later_ms);
        assert_eq!(sky.search("test far", &[])[0].up, None);
    }

    #[test]
    fn whats_up_lists_a_bright_station() {
        for (unix_ms, expected) in [(TOP_MS, true), (EPOCH_MS + 39_600_000, false)] {
            let mut sky = with_satellites(unix_ms);
            draw(&mut sky, unix_ms);
            let is_listed = sky.whats_up().iter().any(|seen| seen.target == STATION);
            assert_eq!(is_listed, expected, "{unix_ms}");
        }
    }
}
