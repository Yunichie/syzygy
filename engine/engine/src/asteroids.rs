use std::sync::Arc;

use astro::{Orbit, Vantage};
use memmap2::Mmap;
use render::DrawList;

use crate::atmosphere::NIGHT_LIMIT_MAG;
use crate::bodies::{BODY_COUNT, BodyPlace};
use crate::camera::Camera;
use crate::scene::Scene;
use crate::{Core, Target, discs, to_f32};

pub type AsteroidPack = skydata::Asteroids<Mmap>;

const HELD_DAYS: f64 = 1.0;
const SPEED_MARGIN: f64 = 1.1;
const B_V_MAG: f64 = 0.72;
const VISIBLE_MARGIN_MAG: f64 = 0.5;
const MAX_SHOWN: usize = render::MAX_BODIES - BODY_COUNT;

#[derive(Debug)]
pub(crate) struct Asteroids {
    pack: Arc<AsteroidPack>,
    titles: Vec<Box<str>>,
}

#[derive(Clone, Copy, Debug)]
struct Rough {
    index: usize,
    from_earth_au: [f64; 3],
    au_per_day: [f64; 3],
    brightest_mag: f64,
}

#[derive(Debug, Default)]
pub(crate) struct AsteroidView {
    held: Option<(f64, Vec<Rough>)>,
    shown: Vec<(usize, BodyPlace)>,
}

impl Asteroids {
    pub(crate) fn new(pack: Arc<AsteroidPack>) -> Self {
        let titles = pack
            .asteroids()
            .iter()
            .enumerate()
            .map(|(index, asteroid)| match pack.name(index) {
                Some(name) => name.into(),
                None => format!("({})", asteroid.number).into(),
            })
            .collect();
        Self { pack, titles }
    }

    pub(crate) fn pack(&self) -> &AsteroidPack {
        &self.pack
    }

    pub(crate) fn title(&self, index: usize) -> Option<&str> {
        self.titles.get(index).map(|title| &**title)
    }

    pub(crate) fn orbit(&self, index: usize, tdb_jd: f64) -> Option<Orbit> {
        let orbit = self.pack.orbit(index, tdb_jd)?;
        let [a_au, h, k, p, q, mean_longitude_rad] = orbit.elements;
        Some(Orbit {
            epoch_jd: orbit.epoch_jd,
            a_au,
            h,
            k,
            p,
            q,
            mean_longitude_rad,
        })
    }
}

impl AsteroidView {
    pub(crate) fn shown(&self) -> &[(usize, BodyPlace)] {
        &self.shown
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
        let year = |jd: f64| Some(asteroids.pack.orbit(0, jd)?.epoch_jd.to_bits());
        if self.held.as_ref().is_none_or(|&(held_jd, _)| {
            (held_jd - tdb_jd).abs() > HELD_DAYS || year(held_jd) != year(tdb_jd)
        }) {
            let rough = rough(core, asteroids, tdb_jd).unwrap_or_default();
            self.held = Some((tdb_jd, rough));
        }
        let Some((held_jd, rough)) = &self.held else {
            return;
        };
        let limit_mag = scene.asteroid_limit_mag(camera.fov_rad);
        let is_wanted = |index: usize| {
            selection == Some(Target::Asteroid(index)) && limit_mag > NIGHT_LIMIT_MAG
        };
        let centre_px = [camera.width_px, camera.height_px].map(|side_px| f64::from(side_px) / 2.0);
        let near = scene.near(camera, centre_px, centre_px[0].hypot(centre_px[1]));
        let bright = rough.partition_point(|asteroid| asteroid.brightest_mag < limit_mag);
        let (bright, faint) = rough.split_at(bright);
        let wanted = match selection {
            Some(Target::Asteroid(index)) => faint.iter().find(|asteroid| asteroid.index == index),
            _ => None,
        };
        self.shown.extend(
            bright
                .iter()
                .chain(wanted.filter(|asteroid| is_wanted(asteroid.index)))
                .filter(|asteroid| near(asteroid.direction(tdb_jd - held_jd)))
                .filter_map(|asteroid| {
                    let place = place(core, &scene.vantage, asteroid.index)?;
                    Some((asteroid.index, place))
                })
                .filter(|&(index, ref place)| {
                    (scene.dimmed_mag(place.direction, place.v_mag) < limit_mag || is_wanted(index))
                        && !discs::is_covered(scene, place)
                }),
        );
        self.shown
            .sort_unstable_by(|(_, a), (_, b)| a.v_mag.total_cmp(&b.v_mag));
        self.shown.truncate(MAX_SHOWN);
        let faintest_mag = scene.star_limit_mag(camera.fov_rad) - VISIBLE_MARGIN_MAG;
        let color_linear = core.star_colours.linear(Some(B_V_MAG)).map(to_f32);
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

impl Rough {
    fn direction(&self, days: f64) -> [f64; 3] {
        let from_earth_au =
            [0, 1, 2].map(|axis| self.from_earth_au[axis] + self.au_per_day[axis] * days);
        let distance_au = length(from_earth_au);
        from_earth_au.map(|value| value / distance_au)
    }
}

pub(crate) fn place(core: &Core, vantage: &Vantage, index: usize) -> Option<BodyPlace> {
    let asteroids = core.asteroids.as_ref()?;
    let orbit = asteroids.orbit(index, astro::tdb_jd(vantage.utc))?;
    let ephemeris = core.bodies.ephemeris();
    let apparent = ephemeris.apparent_orbit_at(&orbit, vantage).ok()?;
    let asteroid = asteroids.pack.asteroids().get(index)?;
    Some(BodyPlace {
        direction: apparent.direction,
        v_mag: astro::asteroid_magnitude(asteroid.h_mag, asteroid.g, &apparent),
        distance_au: apparent.distance_au,
        from_sun: apparent.from_sun,
        radius_rad: 0.0,
    })
}

fn rough(core: &Core, asteroids: &Asteroids, tdb_jd: f64) -> Option<Vec<Rough>> {
    let ephemeris = core.bodies.ephemeris();
    let earth_au = ephemeris.earth_from_sun_au(tdb_jd).ok()?;
    let next_earth_au = ephemeris.earth_from_sun_au(tdb_jd + 1.0).ok()?;
    let rough = |(index, asteroid): (usize, &skydata::Asteroid)| {
        let orbit = asteroids.orbit(index, tdb_jd)?;
        let from_sun_au = orbit.position_au(tdb_jd)?;
        let next_from_sun_au = orbit.position_au(tdb_jd + 1.0)?;
        let from_earth_au = subtract(from_sun_au, earth_au);
        let au_per_day = subtract(subtract(next_from_sun_au, next_earth_au), from_earth_au);
        let nearest_au = |now: [f64; 3], per_day: [f64; 3]| {
            (length(now) - length(per_day) * SPEED_MARGIN * HELD_DAYS).max(f64::MIN_POSITIVE)
        };
        let from_sun_per_day = subtract(next_from_sun_au, from_sun_au);
        let nearest_au2 =
            nearest_au(from_earth_au, au_per_day) * nearest_au(from_sun_au, from_sun_per_day);
        Some(Rough {
            index,
            from_earth_au,
            au_per_day,
            brightest_mag: asteroid.h_mag + 5.0 * nearest_au2.log10(),
        })
    };
    let all = asteroids.pack.asteroids().iter().enumerate();
    let mut found: Vec<Rough> = all.filter_map(rough).collect();
    found.sort_unstable_by(|a, b| a.brightest_mag.total_cmp(&b.brightest_mag));
    Some(found)
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|axis| a[axis] - b[axis])
}

fn length(vector: [f64; 3]) -> f64 {
    astro::dot(vector, vector).sqrt()
}

#[cfg(test)]
pub(crate) mod tests {
    use memmap2::MmapMut;

    use super::*;
    use crate::faint::tests::look_at;
    use crate::sky::tests::{sky, wall_at};
    use crate::{Command, Distance, LabelText, Sky};

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden-asteroids.syzp");
    const DAY_MS: i64 = 86_400_000;
    const YEAR_2000_MS: i64 = 946_684_735_816;
    const YEAR_MS: i64 = 31_557_600_000;

    fn golden() -> Arc<AsteroidPack> {
        let Ok(mut map) = MmapMut::map_anon(GOLDEN.len()) else {
            panic!("no memory to map");
        };
        map.copy_from_slice(GOLDEN);
        let Ok(map) = map.make_read_only() else {
            panic!("the map stayed writable");
        };
        let Ok(pack) = AsteroidPack::open(map) else {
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
            set_time(&mut sky, held_ms);
            for later_ms in [-DAY_MS + 1_000, DAY_MS / 3, DAY_MS - 1_000] {
                let held = rough_at(&sky, held_ms);
                set_time(&mut sky, held_ms + later_ms);
                let Some(place) = sky.asteroid_place(index) else {
                    continue;
                };
                let fov_deg = [40.0, 10.0, 1.5][usize::try_from(step / 3 % 3).unwrap()];
                look_at(&mut sky, place.direction, fov_deg);
                sky.asteroids.held = Some(held);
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
    fn the_list_is_right_for_a_day() {
        let sky = with_asteroids();
        for step in 0..3_000 {
            let held_ms = YEAR_2000_MS + DAY_MS + step * DAY_MS * 6;
            let (held_jd, rough) = rough_at(&sky, held_ms);
            for later_ms in [-DAY_MS, DAY_MS] {
                let utc = crate::sky::tests::utc(held_ms + later_ms);
                let ephemeris = sky.core().bodies.ephemeris();
                let vantage = ephemeris.vantage(utc, sky.observer());
                for asteroid in &rough {
                    let index = asteroid.index;
                    let Some(place) = place(sky.core(), &vantage, index) else {
                        continue;
                    };
                    let direction = asteroid.direction(astro::tdb_jd(utc) - held_jd);
                    let apart_rad = astro::separation_rad(direction, place.direction);
                    assert!(apart_rad.to_degrees() < 0.1, "{step} {index} {apart_rad}");
                    assert!(asteroid.brightest_mag <= place.v_mag, "{step} {index}");
                }
            }
        }
    }

    fn rough_at(sky: &Sky, unix_ms: i64) -> (f64, Vec<Rough>) {
        let tdb_jd = astro::tdb_jd(crate::sky::tests::utc(unix_ms));
        let core = sky.core();
        let Some(rough) = rough(core, core.asteroids.as_ref().unwrap(), tdb_jd) else {
            panic!("no list at {unix_ms}");
        };
        (tdb_jd, rough)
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
            let (_, rough) = sky.asteroids.held.as_ref().unwrap();
            let listed = [0, 1, 2].map(|index| rough.iter().any(|each| each.index == index));
            assert_eq!(listed, places, "{unix_ms}");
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
