use astro::StarVectors;
use memmap2::Mmap;
use render::DrawList;
use skydata::GalaxyPlace;

use crate::camera::Camera;
use crate::constellations::direction;
use crate::scene::Scene;
use crate::tiles::{Area, TileView};
use crate::{Core, Target, deep_sky};

pub type GalaxyPack = skydata::Galaxies<Mmap>;

const BRIGHTEST_GALAXY_MAG: f64 = 10.0;
const LARGEST_RADIUS_RAD: f64 = std::f64::consts::PI / 1_800.0;

pub(crate) fn refresh(
    view: &mut TileView,
    core: &Core,
    scene: &Scene,
    camera: &Camera,
    draw: &mut DrawList,
) {
    let Some(pack) = &core.galaxies else {
        return;
    };
    let Some(area) = view.renewed(scene, camera, limit_mag(scene, camera)) else {
        return;
    };
    draw.galaxies.clear();
    if area.limit_mag > BRIGHTEST_GALAXY_MAG {
        let reach_rad = area.reach_rad + LARGEST_RADIUS_RAD;
        let galaxies = pack.galaxies_around(area.centre, reach_rad, area.limit_mag);
        draw.galaxies
            .extend(galaxies.map(|galaxy| deep_sky::instance(&galaxy).packed()));
    }
    draw.galaxy_version = draw.galaxy_version.wrapping_add(1);
}

pub(crate) fn near(
    core: &Core,
    scene: &Scene,
    camera: &Camera,
    at_px: [f64; 2],
    radius_px: f64,
) -> impl Iterator<Item = (Target, [f64; 3], f64, f64)> {
    let limit_mag = limit_mag(scene, camera);
    core.galaxies
        .as_ref()
        .filter(|_| limit_mag > BRIGHTEST_GALAXY_MAG)
        .zip(Area::around(scene, camera, at_px, radius_px, limit_mag))
        .into_iter()
        .flat_map(move |(pack, area)| {
            let holds = area.holds();
            pack.places_around(area.centre, area.reach_rad, area.limit_mag)
                .filter_map(move |place| {
                    let vectors = vectors(&place);
                    if !holds(vectors.position) {
                        return None;
                    }
                    let icrs = scene.moved(&vectors);
                    (scene.dimmed_mag(icrs, place.v_mag) <= limit_mag).then_some((
                        Target::Galaxy(place.index),
                        icrs,
                        place.v_mag,
                        0.0,
                    ))
                })
        })
}

pub(crate) fn place(core: &Core, scene: &Scene, index: usize) -> Option<([f64; 3], f64)> {
    let place = core.galaxies.as_ref()?.place(index)?;
    Some((scene.moved(&vectors(&place)), place.v_mag))
}

fn vectors(place: &GalaxyPlace) -> StarVectors {
    StarVectors {
        position: direction(place.ra_rad, place.dec_rad),
        motion_rad_per_year: [0.0; 3],
    }
}

fn limit_mag(scene: &Scene, camera: &Camera) -> f64 {
    if scene.deep_sky_alpha() > 0.0 {
        scene.deep_sky_limit_mag(camera.fov_rad)
    } else {
        0.0
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::faint::tests::look_at;
    use crate::sky::tests::{sky, wall_at};
    use crate::{Command, Layer, Sky};

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden-galaxies.syzp");
    const EXEMPLAR: usize = 0;
    const PGC_101: usize = 2;
    const WISEA: usize = 3;

    pub(crate) fn golden() -> Arc<GalaxyPack> {
        let Ok(pack) = GalaxyPack::open(crate::tests::mapped(GOLDEN)) else {
            panic!("the golden galaxy pack did not read");
        };
        Arc::new(pack)
    }

    fn with_galaxies() -> Sky {
        let mut sky = sky(1080, 2400, 2.625);
        for layer in [Layer::Atmosphere, Layer::Ground] {
            set_layer(&mut sky, layer, false);
        }
        sky.add_galaxies(golden());
        sky
    }

    fn set_layer(sky: &mut Sky, layer: Layer, on: bool) {
        let animated = false;
        sky.handle(Command::SetLayer {
            layer,
            on,
            animated,
        });
    }

    fn draw(sky: &mut Sky) -> DrawList {
        sky.redraw_at(0);
        let Some(draw) = sky.frame(1, wall_at(0)) else {
            panic!("nothing was drawn");
        };
        draw.clone()
    }

    fn show(sky: &mut Sky, index: usize, fov_deg: f64) -> DrawList {
        draw(sky);
        let Some((icrs, _)) = sky.place(Target::Galaxy(index)) else {
            panic!("galaxy {index} has no place");
        };
        look_at(sky, icrs, fov_deg);
        draw(sky)
    }

    fn mags(draw: &DrawList) -> Vec<f32> {
        let mag = |each: &render::PackedObject| i16::from_ne_bytes([each[22], each[23]]);
        draw.galaxies
            .iter()
            .map(|each| f32::from(mag(each)) / 1000.0)
            .collect()
    }

    #[test]
    fn galaxies_come_out_with_the_zoom() {
        let mut sky = with_galaxies();
        for (index, fov_deg, expected) in [
            (PGC_101, 60.0, vec![]),
            (PGC_101, 5.0, vec![]),
            (PGC_101, 2.0, vec![14.0]),
            (PGC_101, 0.4, vec![14.0, 17.5]),
            (EXEMPLAR, 5.0, vec![11.0]),
            (EXEMPLAR, 0.5, vec![11.0, 16.0]),
        ] {
            let draw = show(&mut sky, index, fov_deg);
            assert_eq!(mags(&draw), expected, "{index} {fov_deg}");
        }
    }

    #[test]
    fn the_switch_and_daylight_hide_them() {
        let mut sky = with_galaxies();
        assert_eq!(mags(&show(&mut sky, PGC_101, 1.0)), [14.0]);
        set_layer(&mut sky, Layer::DeepSky, false);
        assert_eq!(mags(&draw(&mut sky)), []);
        set_layer(&mut sky, Layer::DeepSky, true);
        assert_eq!(mags(&draw(&mut sky)), [14.0]);
        set_layer(&mut sky, Layer::Atmosphere, true);
        let is_day = (0..24).any(|hour| {
            let animated = false;
            let unix_ms = wall_at(0) + hour * 3_600_000;
            sky.handle(Command::SetTime { unix_ms, animated });
            draw(&mut sky);
            sky.scene.sun_altitude_rad > 0.2
        });
        assert!(is_day);
        assert_eq!(mags(&show(&mut sky, PGC_101, 1.0)), []);
    }

    #[test]
    fn a_still_view_sends_nothing_again() {
        let mut sky = with_galaxies();
        let first = show(&mut sky, PGC_101, 1.0).galaxy_version;
        sky.camera.azimuth_rad += 0.0005;
        assert_eq!(draw(&mut sky).galaxy_version, first);
        sky.camera.azimuth_rad += 0.1;
        assert_eq!(draw(&mut sky).galaxy_version, first + 1);
    }

    #[test]
    fn a_tap_picks_a_galaxy_only_when_it_is_drawn() {
        let mut sky = with_galaxies();
        for (fov_deg, expected) in [(5.0, None), (1.0, Some(Target::Galaxy(PGC_101)))] {
            show(&mut sky, PGC_101, fov_deg);
            sky.handle(Command::Select {
                x_px: 545.0,
                y_px: 1200.0,
            });
            assert_eq!(sky.selection(), expected, "{fov_deg}");
        }
        draw(&mut sky);
        let selected = sky.selected().unwrap();
        assert_eq!(selected.v_mag, Some(14.0));
        assert!(selected.events.transit_ms.is_some());
        let size_arcmin = sky.details().unwrap().size_rad.unwrap().to_degrees() * 60.0;
        assert!((size_arcmin - 1.5).abs() < 1e-9);
        let id = sky.object_id(Target::Galaxy(WISEA)).unwrap();
        sky.handle(Command::SelectObject { id });
        draw(&mut sky);
        assert_eq!(sky.details().unwrap().size_rad, None);
    }

    #[test]
    fn finds_a_galaxy_by_its_catalogue_name() {
        let mut sky = with_galaxies();
        for (text, expected) in [
            ("PGC 101", Some(PGC_101)),
            ("pgc101", Some(PGC_101)),
            ("WISEA J100004.80+100100.0", Some(WISEA)),
            ("PGC 103", None),
        ] {
            let hits: Vec<_> = sky.search(text, &[]).iter().map(|hit| hit.target).collect();
            assert_eq!(hits, Vec::from_iter(expected.map(Target::Galaxy)), "{text}");
        }
        let missing = (1 << 26) + 6;
        sky.handle(Command::SelectObject { id: missing });
        assert_eq!(sky.selection(), None);
    }

    #[test]
    fn longer_names_stay_below_an_exact_galaxy() {
        for (name, expected) in [
            (
                "PGC 1017",
                [Target::Galaxy(PGC_101), Target::Star(0)].as_slice(),
            ),
            ("PGC 101", &[Target::Star(0)]),
        ] {
            let mut sky = with_galaxies();
            let mut index = crate::search::Index::new(&sky.core);
            index.add(sky.object_id(Target::Star(0)).unwrap(), name);
            sky.index = Some(index);
            let hits = sky.search("PGC 101", &[]);
            let targets: Vec<_> = hits.iter().map(|hit| hit.target).collect();
            assert_eq!(targets, expected, "{name}");
        }
    }

    #[test]
    fn centre_and_look_closer_zoom_until_a_galaxy_shows() {
        for index in [PGC_101, WISEA] {
            for command in [
                Command::Centre { animated: false },
                Command::LookCloser { animated: false },
            ] {
                let mut sky = with_galaxies();
                let id = sky.object_id(Target::Galaxy(index)).unwrap();
                sky.handle(Command::SelectObject { id });
                draw(&mut sky);
                sky.handle(command);
                draw(&mut sky);
                draw(&mut sky);
                let (_, Some(v_mag)) = sky.place(Target::Galaxy(index)).unwrap() else {
                    panic!("no brightness");
                };
                let limit_mag = sky.scene.deep_sky_limit_mag(sky.camera.fov_rad);
                assert!(limit_mag >= v_mag + 0.99, "{index} {limit_mag}");
            }
        }
    }
}
