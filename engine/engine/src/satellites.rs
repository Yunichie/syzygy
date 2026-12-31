use std::sync::Arc;

use astro::{SatelliteElements, SatelliteOrbit, SatellitePlace, SatelliteView};
use memmap2::Mmap;
use render::{DrawList, PointInstance};

use crate::camera::Camera;
use crate::fades::Layer;
use crate::scene::Scene;
use crate::{Core, labels, to_f32};

pub type SatellitePack = skydata::Satellites<Mmap>;

pub(crate) const MAX_SHOWN: usize = 64;
const WHITE_LINEAR: [f32; 3] = [1.0; 3];

#[derive(Debug)]
pub(crate) struct Satellites {
    pack: Arc<SatellitePack>,
    bright: Vec<Followed>,
}

#[derive(Clone, Debug)]
struct Followed {
    orbit: SatelliteOrbit,
    standard_mag: f64,
}

#[derive(Clone, Copy, Debug)]
struct SatelliteSpot {
    place: SatellitePlace,
    v_mag: f64,
}

#[derive(Debug, Default)]
pub(crate) struct SatelliteDots {
    spots: Vec<SatelliteSpot>,
}

impl Satellites {
    pub(crate) fn new(pack: Arc<SatellitePack>) -> Self {
        let bright = (0..pack.satellite_count())
            .filter_map(|index| {
                let satellite = pack.satellite(index)?;
                let elements = satellite.is_bright.then_some(satellite.elements)?;
                Some(Followed {
                    orbit: orbit(&elements)?,
                    standard_mag: satellite.standard_mag,
                })
            })
            .collect();
        Self { pack, bright }
    }

    pub(crate) fn pack(&self) -> &SatellitePack {
        &self.pack
    }
}

impl SatelliteDots {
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
        draw: &mut DrawList,
    ) {
        self.spots.clear();
        let layers = &scene.layers;
        let light = layers.amount(Layer::Satellites) * layers.amount(Layer::SatelliteTime);
        let Some(satellites) = core.satellites.as_ref().filter(|_| light > 0.0) else {
            return;
        };
        let Ok(view) = SatelliteView::new(core.bodies.ephemeris(), &scene.vantage) else {
            return;
        };
        let fade_mag = -2.5 * light.log10();
        let limit_mag = scene.star_limit_mag(camera.fov_rad) - fade_mag;
        self.spots
            .extend(satellites.bright.iter().filter_map(|satellite| {
                let place = view.place(&satellite.orbit)?;
                let v_mag = place.magnitude(satellite.standard_mag)?;
                let is_shown = scene.drawn_horizontal(place.direction)[2] > 0.0
                    && scene.dimmed_mag(place.direction, v_mag) < limit_mag;
                is_shown.then_some(SatelliteSpot { place, v_mag })
            }));
        self.spots
            .sort_unstable_by(|a, b| a.v_mag.total_cmp(&b.v_mag));
        self.spots.truncate(MAX_SHOWN);
        draw.bodies
            .extend(self.spots.iter().map(|spot| PointInstance {
                direction: spot.place.direction.map(to_f32),
                color_linear: WHITE_LINEAR,
                motion_rad_per_year: [0.0; 3],
                moves: false,
                v_mag: to_f32(spot.v_mag + fade_mag),
            }));
    }
}

fn orbit(elements: &skydata::SatelliteElements) -> Option<SatelliteOrbit> {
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
    use crate::{Command, Layer, Sky};

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden-satellites.syzp");
    pub(crate) const EPOCH_MS: i64 = 1_796_731_200_000;
    pub(crate) const TOP_MS: i64 = EPOCH_MS + 1_464_000;

    pub(crate) fn golden() -> Arc<SatellitePack> {
        let Ok(pack) = SatellitePack::open(crate::tests::mapped(GOLDEN)) else {
            panic!("the golden satellite pack did not read");
        };
        Arc::new(pack)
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
        satellites.bright = (0..70_u16)
            .map(|index| Followed {
                standard_mag: f64::from(index * 37 % 70) / 100.0,
                ..station.clone()
            })
            .collect();
        let bodies = draw(&mut sky, TOP_MS).bodies.len();
        assert!(bodies <= render::MAX_BODIES);
        let spots = &sky.satellites.spots;
        assert_eq!(spots.len(), MAX_SHOWN);
        assert!(spots.windows(2).all(|pair| pair[0].v_mag < pair[1].v_mag));
        assert!((spots[63].v_mag - spots[0].v_mag - 0.63).abs() < 1e-9);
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

    fn run(sky: &mut Sky, from_ms: i64, until_ns: u64, mut each: impl FnMut(&Sky)) {
        let mut now_ns = 0;
        while now_ns <= until_ns {
            if sky.frame(now_ns, wall_ms(from_ms, now_ns)).is_some() {
                each(sky);
            }
            now_ns = if sky.is_animating() {
                now_ns + 16_700_000
            } else {
                sky.next_frame_ns().unwrap()
            };
        }
    }

    fn look_at_station(sky: &mut Sky, unix_ms: i64) {
        draw(sky, unix_ms);
        look_at(sky, sky.satellites.spots[0].place.direction, 90.0);
    }

    #[test]
    fn a_visible_station_moves_half_a_pixel_per_frame() {
        let from_ms = TOP_MS - 10_000;
        let mut sky = with_satellites(from_ms);
        look_at_station(&mut sky, from_ms);
        let mut last_px: Option<[f64; 2]> = None;
        let mut largest_px = 0.0_f64;
        run(&mut sky, from_ms, 20_000_000_000, |sky| {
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
        let shadow_ms = EPOCH_MS + 31_020_000;
        let slow_ns = next_ns(&mut sky_at(shadow_ms), shadow_ms);
        assert_eq!(next_ns(&mut with_satellites(shadow_ms), shadow_ms), slow_ns);
        let mut sky = with_satellites(TOP_MS);
        look_at_station(&mut sky, TOP_MS);
        let altitude_rad = std::mem::replace(&mut sky.camera.altitude_rad, -1.0);
        assert_eq!(next_ns(&mut sky, TOP_MS), slow_ns);
        sky.camera.altitude_rad = altitude_rad;
        assert!(next_ns(&mut sky, TOP_MS) < slow_ns);
        sky.handle(Command::SetRate { rate: 0.0 });
        assert_eq!(next_ns(&mut sky, TOP_MS), None);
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
}
