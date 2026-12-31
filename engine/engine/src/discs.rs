use astro::{Body, cross, dot, separation_rad};
use render::{DiscInstance, PointInstance, RingInstance, Shading};

use crate::bodies::{BODY_COUNT, Bodies, BodyPlace};
use crate::camera::Camera;
use crate::maps::Maps;
use crate::scene::Scene;
use crate::select::Target;
use crate::{Core, SMALLEST_DOT_DP, deep_sky, dot_radius_px, to_f32};

const MIN_RADIUS_DP: f64 = 6.0;
const RING_RADIUS_DP: f64 = 23.0;
const RING_GAP_DP: f64 = 12.0;
const EARTHSHINE: f64 = 0.01;
const GAP_DP: f64 = 1.0;
const FAINTEST_DISC_MAG: f64 = 6.0;
const MAP_DISC_DP: f64 = 4.0;
const RINGS_KM: [f64; 2] = [74_500.0, 136_775.0];
const RING_MAP: usize = 9;
const SUN: usize = 0;
const SATURN: usize = 5;
const MOON: usize = 8;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Drawn {
    Dot,
    Disc { radius_px: f64 },
    Hidden,
}

pub(crate) fn drawn(scene: &Scene, camera: &Camera, body: usize) -> Drawn {
    let Some((place, px_per_rad)) = scene.places[body].and_then(|place| {
        let centre_px = camera.project(scene.drawn_horizontal(place.direction))?;
        Some((place, camera.px_per_rad_at(centre_px)?))
    }) else {
        return Drawn::Hidden;
    };
    let radius_px = place.radius_rad * px_per_rad;
    if body == SUN || body == MOON {
        return Drawn::Disc {
            radius_px: radius_px.max(MIN_RADIUS_DP * camera.pixels_per_dp),
        };
    }
    if is_covered(scene, &place) {
        Drawn::Hidden
    } else if radius_px > SMALLEST_DOT_DP / 2.0 * camera.pixels_per_dp
        && radius_px > dot_radius_px(scene, camera, place.v_mag)
    {
        Drawn::Disc { radius_px }
    } else {
        Drawn::Dot
    }
}

pub(crate) fn is_covered(scene: &Scene, place: &BodyPlace) -> bool {
    [SUN, MOON]
        .into_iter()
        .filter_map(|cover| scene.places[cover])
        .any(|cover| {
            cover.distance_au < place.distance_au
                && dot(cover.direction, place.direction) > 1.0 - cover.radius_rad.powi(2)
                && separation_rad(cover.direction, place.direction) + place.radius_rad
                    < cover.radius_rad
        })
}

pub(crate) fn reach_px(body: usize, radius_px: f64) -> f64 {
    if body == SATURN {
        radius_px * RINGS_KM[1] / astro::radii_km(Body::Saturn)[0]
    } else {
        radius_px
    }
}

pub(crate) fn radius_px(core: &Core, scene: &Scene, camera: &Camera, target: Target) -> f64 {
    let body = match target {
        Target::Body(body) => body,
        Target::DeepSky(index) => {
            let object = core.deep_sky.object(index);
            return object.map_or(0.0, |object| deep_sky::radius_px(scene, camera, &object));
        }
        Target::Galaxy(index) => {
            let galaxy = core.galaxy(index);
            return galaxy.map_or(0.0, |galaxy| deep_sky::radius_px(scene, camera, &galaxy));
        }
        Target::Star(_)
        | Target::Constellation(_)
        | Target::FaintStar(_)
        | Target::Asteroid(_)
        | Target::Satellite(_) => {
            return 0.0;
        }
    };
    let Some(index) = Body::ALL.iter().position(|&each| each == body) else {
        return 0.0;
    };
    match drawn(scene, camera, index) {
        Drawn::Disc { radius_px } => reach_px(index, radius_px),
        _ => 0.0,
    }
}

pub(crate) fn ring_radius_px(core: &Core, scene: &Scene, camera: &Camera, target: Target) -> f64 {
    (radius_px(core, scene, camera, target) + RING_GAP_DP * camera.pixels_per_dp)
        .max(RING_RADIUS_DP * camera.pixels_per_dp)
}

pub(crate) fn fill(
    scene: &Scene,
    camera: &Camera,
    bodies: &Bodies,
    maps: &mut Maps,
    dots: &mut Vec<PointInstance>,
    discs: &mut Vec<DiscInstance>,
) {
    dots.clear();
    discs.clear();
    maps.begin_frame();
    let how: [Drawn; BODY_COUNT] = std::array::from_fn(|body| drawn(scene, camera, body));
    let distance_au = |body: usize| scene.places[body].map_or(0.0, |place| place.distance_au);
    let mut order: [usize; BODY_COUNT] = std::array::from_fn(|body| body);
    order.sort_unstable_by(|&a, &b| distance_au(b).total_cmp(&distance_au(a)));
    for body in order {
        let Some(place) = scene.places[body] else {
            continue;
        };
        match how[body] {
            Drawn::Dot => dots.push(bodies.point(body, &place)),
            Drawn::Disc { radius_px } => {
                let Some(disc) = disc(scene, camera, bodies, maps, body, &place, radius_px) else {
                    continue;
                };
                if 2.0 * radius_px >= MAP_DISC_DP * camera.pixels_per_dp
                    && disc.alpha > 0.0
                    && in_view(camera, disc.centre_px, reach_px(body, radius_px))
                {
                    maps.want(body);
                    if body == SATURN {
                        maps.want(RING_MAP);
                    }
                }
                discs.push(disc);
            }
            Drawn::Hidden => {}
        }
    }
    for body in 0..BODY_COUNT {
        if let Some(place) = scene.places[body]
            && let (Drawn::Dot, Drawn::Disc { radius_px }) = (how[body], how[MOON])
            && let Some(gap_px) = gap_radius_px(scene, camera, &place, radius_px)
        {
            discs.extend(
                disc(scene, camera, bodies, maps, body, &place, gap_px).map(|gap| DiscInstance {
                    axis_ratio: 1.0,
                    lit_linear: [0.0; 3],
                    map: None,
                    ring: None,
                    ..gap
                }),
            );
        }
    }
}

fn in_view(camera: &Camera, centre_px: [f32; 2], reach_px: f64) -> bool {
    centre_px
        .into_iter()
        .zip([camera.width_px, camera.height_px])
        .all(|(at_px, side_px)| {
            (-reach_px..=f64::from(side_px) + reach_px).contains(&f64::from(at_px))
        })
}

fn gap_radius_px(scene: &Scene, camera: &Camera, place: &BodyPlace, radius_px: f64) -> Option<f64> {
    let screen_px = |place: &BodyPlace| camera.project(scene.drawn_horizontal(place.direction));
    let [moon_x_px, moon_y_px] = screen_px(&scene.places[MOON]?)?;
    let [x_px, y_px] = screen_px(place)?;
    let dot_px = dot_radius_px(scene, camera, place.v_mag);
    let overlaps = (x_px - moon_x_px).hypot(y_px - moon_y_px) < radius_px + dot_px;
    (overlaps && place.v_mag < FAINTEST_DISC_MAG).then_some(dot_px + GAP_DP * camera.pixels_per_dp)
}

fn disc(
    scene: &Scene,
    camera: &Camera,
    bodies: &Bodies,
    maps: &Maps,
    body: usize,
    place: &BodyPlace,
    radius_px: f64,
) -> Option<DiscInstance> {
    let towards_viewer = place.direction.map(|value| -value);
    let north = if place.direction[2].abs() < 1.0 - 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let right = unit(cross(north, towards_viewer));
    let up = cross(towards_viewer, right);
    let edge_px = |axis: [f64; 3], reach: f64| {
        let edge = [0, 1, 2].map(|index| place.direction[index] + reach * axis[index]);
        camera.project(scene.drawn_horizontal(unit(edge)))
    };
    let reach = place.radius_rad.tan();
    let [east_px, west_px] = [edge_px(right, -reach)?, edge_px(right, reach)?];
    let [south_px, north_px] = [edge_px(up, -reach)?, edge_px(up, reach)?];
    let centre_px = [0, 1].map(|axis| f64::midpoint(south_px[axis], north_px[axis]));
    let enlarged = radius_px / (place.radius_rad * camera.px_per_rad_at(centre_px)?);
    let half = |from: [f64; 2], to: [f64; 2]| {
        [0, 1].map(|axis| to_f32((to[axis] - from[axis]) / 2.0 * enlarged))
    };
    let place = &BodyPlace {
        v_mag: place.v_mag.min(FAINTEST_DISC_MAG),
        ..*place
    };
    let name = Body::ALL[body];
    let body_from_icrs = astro::body_from_icrs(name, scene.vantage.utc, place.distance_au);
    let dimmed_mag = scene.dimmed_mag(place.direction, place.v_mag);
    let full_brightness_mag = scene.full_brightness_mag(camera.fov_rad);
    let dimming = 10.0_f64.powf(-0.4 * (dimmed_mag - full_brightness_mag).max(0.0));
    let map = maps.loaded(body);
    let colour_linear = map.map_or_else(|| bodies.colour_linear(body), |_| [1.0; 3]);
    let lit_linear = colour_linear.map(|channel| channel * dimming);
    let night = if body == MOON { EARTHSHINE } else { 0.0 };
    let crosses_the_sun = scene.places[SUN].is_some_and(|sun| {
        place.distance_au < sun.distance_au
            && separation_rad(sun.direction, place.direction) < sun.radius_rad + place.radius_rad
    });
    let alpha = if crosses_the_sun {
        1.0
    } else {
        (scene.star_limit_mag(camera.fov_rad) - dimmed_mag).clamp(0.0, 1.0)
    };
    let [equator_km, pole_km] = astro::radii_km(name);
    let [inner, outer] = RINGS_KM.map(|km| to_f32(km / equator_km));
    Some(DiscInstance {
        centre_px: centre_px.map(to_f32),
        right_px: half(east_px, west_px),
        up_px: half(south_px, north_px),
        body_from_disc: body_from_icrs
            .map(|axis| [right, up, towards_viewer].map(|side| to_f32(dot(axis, side)))),
        axis_ratio: to_f32(pole_km / equator_km),
        sun_body: astro::rotate(body_from_icrs, place.from_sun.map(|value| -value)).map(to_f32),
        lit_linear: lit_linear.map(to_f32),
        night_linear: lit_linear.map(|channel| to_f32(channel * night)),
        alpha: to_f32(alpha),
        shading: match name {
            Body::Sun => Shading::Glowing,
            Body::Moon | Body::Mercury => Shading::Airless,
            _ => Shading::Cloudy,
        },
        map,
        ring: maps
            .loaded(RING_MAP)
            .filter(|_| body == SATURN)
            .map(|map| RingInstance { map, inner, outer }),
    })
}

fn unit(vector: [f64; 3]) -> [f64; 3] {
    let length = dot(vector, vector).sqrt();
    vector.map(|value| value / length)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;
    use crate::camera::rotate_back;
    use crate::fades::{Fades, Layer};
    use crate::sky::tests::{golden_core, utc};

    const VENUS: usize = 2;
    const JUPITER: usize = 4;
    const MOON_RADIUS_RAD: f64 = 0.259 * PI / 180.0;
    const FULL_MOON_MAG: f64 = -12.7;

    struct Drawing {
        bodies: Vec<render::PointInstance>,
        discs: Vec<DiscInstance>,
        camera: Camera,
    }

    fn scene(atmosphere: bool) -> Scene {
        let mut layers = Fades::new();
        layers.set(Layer::Atmosphere, atmosphere, false);
        let mut scene = Scene::new(
            &golden_core().bodies,
            utc(1_796_760_000_000),
            crate::DEFAULT_OBSERVER,
            layers,
        );
        scene.places = [None; BODY_COUNT];
        scene.limit_mag = crate::atmosphere::NIGHT_LIMIT_MAG;
        scene
    }

    fn icrs_at(scene: &Scene, altitude_rad: f64, west_of_south_rad: f64) -> [f64; 3] {
        let (sin_alt, cos_alt) = altitude_rad.sin_cos();
        let (sin_az, cos_az) = (PI + west_of_south_rad).sin_cos();
        rotate_back(
            &scene.horizontal_from_icrs,
            [cos_az * cos_alt, -sin_az * cos_alt, sin_alt],
        )
    }

    fn place(direction: [f64; 3], radius_rad: f64, v_mag: f64, distance_au: f64) -> BodyPlace {
        BodyPlace {
            direction,
            v_mag,
            distance_au,
            from_sun: direction,
            radius_rad,
        }
    }

    fn moon(direction: [f64; 3]) -> BodyPlace {
        place(direction, MOON_RADIUS_RAD, FULL_MOON_MAG, 0.0026)
    }

    fn jupiter(direction: [f64; 3]) -> BodyPlace {
        place(direction, 22.5 * PI / 648_000.0, -2.5, 4.4)
    }

    fn drawing(scene: &Scene, altitude_deg: f64, fov_deg: f64) -> Drawing {
        drawing_with(&mut maps(), scene, altitude_deg, fov_deg)
    }

    fn maps() -> Maps {
        Maps::new(|id| id > 0)
    }

    fn drawing_with(maps: &mut Maps, scene: &Scene, altitude_deg: f64, fov_deg: f64) -> Drawing {
        let mut camera = Camera::new(1080, 2400, 2.625);
        camera.altitude_rad = altitude_deg.to_radians();
        camera.fov_rad = fov_deg.to_radians();
        let (mut bodies, mut discs) = (Vec::new(), Vec::new());
        fill(
            scene,
            &camera,
            &golden_core().bodies,
            maps,
            &mut bodies,
            &mut discs,
        );
        Drawing {
            bodies,
            discs,
            camera,
        }
    }

    fn length([x, y]: [f32; 2]) -> f64 {
        f64::from(x).hypot(f64::from(y))
    }

    #[test]
    fn moon_is_never_smaller_than_twelve_dp() {
        for fov_deg in [90.0, 180.0] {
            for [altitude_deg, west_deg] in [[45.0_f64, 0.0_f64], [25.0, 15.0], [70.0, -20.0]] {
                let mut scene = scene(false);
                scene.places[MOON] = Some(moon(icrs_at(
                    &scene,
                    altitude_deg.to_radians(),
                    west_deg.to_radians(),
                )));
                let drawing = drawing(&scene, 45.0, fov_deg);
                for axis_px in [drawing.discs[0].right_px, drawing.discs[0].up_px] {
                    let across_dp = 2.0 * length(axis_px) / 2.625;
                    assert!((across_dp - 12.0).abs() <= 0.03, "{across_dp} dp");
                }
            }
        }
    }

    #[test]
    fn zoomed_moon_has_its_true_size() {
        for fov_deg in [10.0, 1.0] {
            let mut scene = scene(false);
            scene.places[MOON] = Some(moon(icrs_at(&scene, 0.781, 0.002)));
            let drawing = drawing(&scene, 45.0, fov_deg);
            let disc = drawing.discs[0];
            let Some(px_per_rad) = drawing.camera.px_per_rad_at(disc.centre_px.map(f64::from))
            else {
                panic!("no scale at {fov_deg}°");
            };
            let ratio = length(disc.right_px) / (MOON_RADIUS_RAD * px_per_rad);
            assert!((ratio - 1.0).abs() <= 1e-3, "{ratio} at {fov_deg}°");
        }
    }

    #[test]
    fn jupiter_turns_from_dot_to_disc() {
        let mut scene = scene(false);
        scene.places[JUPITER] = Some(jupiter(icrs_at(&scene, 45.0_f64.to_radians(), 0.0)));
        for hundredths in 5..=150 {
            let fov_deg = f64::from(hundredths) / 100.0;
            let drawing = drawing(&scene, 45.0, fov_deg);
            assert_eq!(
                drawing.bodies.len() + drawing.discs.len(),
                1,
                "at {fov_deg}°"
            );
            if hundredths == 80 {
                assert_eq!(drawing.discs.len(), 1);
            }
            if hundredths == 90 {
                assert_eq!(drawing.bodies.len(), 1);
            }
        }
    }

    #[test]
    fn golden_moon_is_full() {
        let core = golden_core();
        let golden = Scene::new(
            &core.bodies,
            utc(1_796_760_000_000),
            crate::DEFAULT_OBSERVER,
            scene(false).layers,
        );
        let Some(place) = golden.places[MOON] else {
            panic!("the Moon has no place");
        };
        let mut scene = scene(false);
        scene.places[MOON] = Some(place);
        let mut camera = Camera::new(1080, 2400, 2.625);
        let [azimuth_rad, altitude_rad] =
            crate::sky::azimuth_altitude_rad(scene.drawn_horizontal(place.direction));
        (camera.azimuth_rad, camera.altitude_rad) = (azimuth_rad, altitude_rad);
        let mut discs = Vec::new();
        fill(
            &scene,
            &camera,
            &core.bodies,
            &mut maps(),
            &mut Vec::new(),
            &mut discs,
        );
        let sun = [0, 1, 2].map(|axis| {
            (0..3)
                .map(|row| discs[0].body_from_disc[row][axis] * discs[0].sun_body[row])
                .sum::<f32>()
        });
        assert!(sun[0].hypot(sun[1]) <= 0.02 && sun[2] > 0.0, "{sun:?}");
    }

    #[test]
    fn setting_sun_is_flattened() {
        let radius_rad = 0.2666_f64.to_radians();
        let mut scene = scene(true);
        let direction = icrs_at(&scene, radius_rad, 0.0);
        scene.places[SUN] = Some(place(direction, radius_rad, -26.7, 1.0));
        let disc = drawing(&scene, 1.0, 2.0).discs[0];
        assert!(
            disc.up_px[0].abs() <= 0.5 && disc.up_px[1] < 0.0 && disc.right_px[0] > 0.0,
            "{disc:?}"
        );
        let ratio = length(disc.up_px) / length(disc.right_px);
        assert!((ratio - 0.87).abs() <= 0.01, "{ratio}");
    }

    #[test]
    fn planet_beside_an_enlarged_moon_is_seen() {
        for (apart_deg, dots, gaps) in [(3.0_f64, 1, 0), (1.0, 1, 1), (0.1, 0, 0)] {
            let mut scene = scene(false);
            let altitude_rad = 45.0_f64.to_radians();
            scene.places[MOON] = Some(moon(icrs_at(&scene, altitude_rad, 0.0)));
            scene.places[JUPITER] = Some(jupiter(icrs_at(
                &scene,
                altitude_rad + apart_deg.to_radians(),
                0.0,
            )));
            let drawing = drawing(&scene, 45.0, 90.0);
            assert_eq!(drawing.bodies.len(), dots, "{apart_deg}° apart");
            assert_eq!(drawing.discs.len(), 1 + gaps, "{apart_deg}° apart");
            if gaps == 1 {
                let gap = drawing.discs[1];
                assert!(
                    (length(gap.right_px) / 2.625 - 4.0).abs() <= 0.01,
                    "{gap:?}"
                );
                assert_eq!((gap.map, gap.ring), (None, None));
                assert_eq!([gap.lit_linear, gap.night_linear], [[0.0; 3]; 2]);
                assert!((gap.alpha - 1.0).abs() <= f32::EPSILON);
            }
        }
    }

    fn facing(body: usize, radius_arcsec: f64, atmosphere: bool) -> Scene {
        let mut scene = scene(atmosphere);
        let direction = icrs_at(&scene, 45.0_f64.to_radians(), 0.0);
        scene.places[body] = Some(place(direction, radius_arcsec * PI / 648_000.0, -2.0, 9.0));
        scene
    }

    #[test]
    fn maps_are_asked_for_from_four_dp() {
        let mut scene = facing(JUPITER, 22.5, false);
        if let Some(place) = &mut scene.places[JUPITER] {
            place.v_mag = 5.0;
        }
        let scale = |fov_deg: f64| {
            let drawing = drawing(&scene, 45.0, fov_deg);
            2.0 * length(drawing.discs[0].right_px) / 2.625
        };
        let fov_deg = 0.5 * scale(0.5) / 4.0;
        for (fov_deg, expected) in [(fov_deg * 1.02, &[][..]), (fov_deg * 0.98, &[4])] {
            let mut maps = maps();
            drawing_with(&mut maps, &scene, 45.0, fov_deg);
            assert_eq!(maps.requests(), expected, "{fov_deg}° {}", scale(fov_deg));
        }
    }

    #[test]
    fn only_bodies_in_view_ask_for_maps() {
        for (body, altitude_deg, atmosphere, expected) in [
            (SATURN, 45.0, false, &[5, 9][..]),
            (SUN, 45.0, false, &[]),
            (JUPITER, 47.0, false, &[]),
            (JUPITER, 45.0, false, &[4]),
        ] {
            let mut maps = maps();
            let scene = facing(body, 22.5, atmosphere);
            drawing_with(&mut maps, &scene, altitude_deg, 0.1);
            assert_eq!(maps.requests(), expected, "{body}");
        }
        let mut faded = facing(JUPITER, 22.5, false);
        faded.limit_mag = -5.0;
        let mut maps = maps();
        drawing_with(&mut maps, &faded, 45.0, 0.1);
        assert!(maps.requests().is_empty(), "{:?}", maps.requests());
    }

    #[test]
    fn a_planet_the_zoom_shows_stays_as_a_disc() {
        let mut scene = facing(JUPITER, 22.5, false);
        scene.limit_mag = -5.0;
        scene.layers.set(Layer::FaintStars, true, false);
        let discs = drawing(&scene, 45.0, 0.1).discs;
        assert!(discs.iter().any(|disc| disc.alpha >= 1.0), "{discs:?}");
    }

    #[test]
    fn a_low_planet_is_as_bright_as_its_dot_was() {
        let mut scene = scene(true);
        scene.layers.set(Layer::FaintStars, true, false);
        let direction = icrs_at(&scene, 5.0_f64.to_radians(), 0.0);
        scene.places[JUPITER] = Some(place(direction, 22.5 * PI / 648_000.0, 5.5, 4.4));
        let disc = drawing(&scene, 5.0, 0.1).discs[0];
        let colour = golden_core().bodies.colour_linear(JUPITER).map(to_f32);
        assert_eq!(disc.lit_linear, colour);
    }

    #[test]
    fn a_loaded_map_replaces_the_plain_colour() {
        let scene = facing(SATURN, 9.0, false);
        let mut maps = maps();
        let plain = drawing_with(&mut maps, &scene, 45.0, 0.1).discs[0];
        assert_eq!((plain.map, plain.ring), (None, None));
        assert!(plain.lit_linear[2] < 0.9, "{plain:?}");
        maps.load(5);
        maps.load(9);
        let mapped = drawing_with(&mut maps, &scene, 45.0, 0.1).discs[0];
        assert!(maps.requests().is_empty());
        assert_eq!(mapped.map, Some(5));
        assert_eq!(mapped.lit_linear, [1.0; 3]);
        let Some(ring) = mapped.ring else {
            panic!("no ring");
        };
        assert_eq!(ring.map, 9);
        assert!((ring.inner * 60_268.0 - 74_500.0).abs() < 1.0, "{ring:?}");
        assert!((ring.outer * 60_268.0 - 136_775.0).abs() < 1.0, "{ring:?}");
    }

    #[test]
    fn the_selection_circle_clears_the_rings() {
        let scene = facing(SATURN, 9.0, false);
        let drawing = drawing(&scene, 45.0, 0.1);
        let saturn = Target::Body(Body::Saturn);
        let circle_px = ring_radius_px(&golden_core(), &scene, &drawing.camera, saturn);
        let rings_px = length(drawing.discs[0].right_px) * 2.269;
        assert!(circle_px > rings_px, "{circle_px} {rings_px}");
    }

    #[test]
    fn neptune_can_be_seen_up_close() {
        let mut scene = scene(true);
        let direction = icrs_at(&scene, 30.0_f64.to_radians(), 0.0);
        scene.places[7] = Some(place(direction, 1.1 * PI / 648_000.0, 7.8, 30.0));
        let disc = drawing(&scene, 30.0, 0.05).discs[0];
        assert!((disc.alpha - 1.0).abs() <= f32::EPSILON, "{disc:?}");
        assert!(
            disc.lit_linear.iter().any(|&channel| channel > 0.5),
            "{disc:?}"
        );
    }

    #[test]
    fn a_transit_shows_the_nearer_disc_last() {
        let mut scene = scene(false);
        let direction = icrs_at(&scene, 45.0_f64.to_radians(), 0.0);
        scene.places[SUN] = Some(place(direction, 0.004_65, -26.7, 1.0));
        scene.places[VENUS] = Some(place(direction, 0.000_14, -4.0, 0.28));
        let discs = drawing(&scene, 45.0, 1.0).discs;
        assert_eq!(discs.len(), 2);
        assert!(length(discs[0].right_px) > length(discs[1].right_px));
    }

    #[test]
    fn a_new_moon_shows_only_against_the_sun() {
        for (apart_deg, alpha) in [(0.2_f64, 1.0), (2.0, 0.0)] {
            let mut scene = scene(true);
            scene.limit_mag = -8.0;
            let altitude_rad = 45.0_f64.to_radians();
            scene.places[SUN] = Some(place(
                icrs_at(&scene, altitude_rad, 0.0),
                0.004_65,
                -26.7,
                1.0,
            ));
            scene.places[MOON] = Some(BodyPlace {
                v_mag: -2.5,
                ..moon(icrs_at(&scene, altitude_rad + apart_deg.to_radians(), 0.0))
            });
            let discs = drawing(&scene, 45.0, 90.0).discs;
            assert!(
                (discs[1].alpha - alpha).abs() <= f32::EPSILON,
                "{} at {apart_deg}°",
                discs[1].alpha
            );
        }
    }

    #[test]
    fn disc_fields_are_finite_at_the_pole() {
        let mut scene = scene(false);
        scene.places[MOON] = Some(moon([0.0, 0.0, 1.0]));
        let mut camera = Camera::new(1080, 2400, 2.625);
        camera.azimuth_rad = 0.0;
        let mut discs = Vec::new();
        fill(
            &scene,
            &camera,
            &golden_core().bodies,
            &mut maps(),
            &mut Vec::new(),
            &mut discs,
        );
        let disc = discs[0];
        assert!(
            [disc.centre_px, disc.right_px, disc.up_px]
                .iter()
                .flatten()
                .chain(disc.body_from_disc.iter().flatten())
                .chain(&disc.sun_body)
                .all(|value| value.is_finite()),
            "{disc:?}"
        );
        assert!(length(disc.up_px) > 1.0, "{disc:?}");
    }

    #[test]
    fn daylight_hides_planets_but_not_the_moon() {
        let mut scene = scene(true);
        scene.limit_mag = -8.0;
        let direction = icrs_at(&scene, 30.0_f64.to_radians(), 0.0);
        scene.places[JUPITER] = Some(jupiter(direction));
        let alpha = |scene: &Scene| drawing(scene, 30.0, 0.5).discs[0].alpha;
        assert!(alpha(&scene).abs() <= f32::EPSILON);
        scene.places[JUPITER] = None;
        scene.places[MOON] = Some(moon(direction));
        assert!((alpha(&scene) - 1.0).abs() <= f32::EPSILON);
    }
}
