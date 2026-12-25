use astro::separation_rad;
use memmap2::Mmap;
use render::DrawList;

use crate::atmosphere::NIGHT_LIMIT_MAG;
use crate::camera::{Camera, rotate_back};
use crate::scene::Scene;
use crate::{Core, star_point, vectors};

pub type FaintPack = skydata::FaintStars<Mmap>;

const LIMIT_STEP_MAG: f64 = 0.5;
const REACH_MARGIN: f64 = 1.25;
const REFRACTION_MARGIN_RAD: f64 = std::f64::consts::PI / 270.0;

#[derive(Clone, Copy, Debug)]
struct Held {
    centre: [f64; 3],
    reach_rad: f64,
    limit_step: f64,
}

#[derive(Debug, Default)]
pub(crate) struct FaintView {
    held: Option<Held>,
}

impl FaintView {
    pub(crate) fn refresh(
        &mut self,
        core: &Core,
        scene: &Scene,
        camera: &Camera,
        draw: &mut DrawList,
    ) {
        let Some((pack, (centre, reach_rad))) = core.faint.as_ref().zip(view(scene, camera)) else {
            return;
        };
        let reach_rad = reach_rad + REFRACTION_MARGIN_RAD;
        let limit_step = (scene.star_limit_mag(camera.fov_rad) / LIMIT_STEP_MAG).ceil();
        if self.held.is_some_and(|held| {
            (held.limit_step - limit_step).abs() < 0.5
                && separation_rad(held.centre, centre) + reach_rad <= held.reach_rad
        }) {
            return;
        }
        let held = Held {
            centre,
            reach_rad: reach_rad * REACH_MARGIN,
            limit_step,
        };
        let limit_mag = limit_step * LIMIT_STEP_MAG;
        let stars = pack
            .tiles()
            .iter()
            .enumerate()
            .filter(|(_, tile)| {
                limit_mag > NIGHT_LIMIT_MAG
                    && separation_rad(tile.centre, centre) <= tile.radius_rad + held.reach_rad
            })
            .flat_map(|(index, _)| pack.tile_to(index, limit_mag))
            .filter_map(|index| pack.star(index))
            .map(|star| star_point(&star, &vectors(&star), &core.star_colours));
        draw.faint_stars.clear();
        draw.faint_stars.extend(stars);
        draw.faint_version = draw.faint_version.wrapping_add(1);
        self.held = Some(held);
    }
}

fn view(scene: &Scene, camera: &Camera) -> Option<([f64; 3], f64)> {
    let middle_px = [camera.width_px, camera.height_px].map(|side_px| f64::from(side_px) / 2.0);
    let centre = camera.unproject(middle_px)?;
    let corner = camera.unproject([0.0, 0.0])?;
    Some((
        rotate_back(&scene.horizontal_from_icrs, centre),
        separation_rad(centre, corner),
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use memmap2::MmapMut;

    use super::*;
    use crate::camera::azimuth_rad;
    use crate::sky::tests::{sky, wall_at};
    use crate::{Command, Sky};

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden-faint-stars.syzp");
    const BARNARD_ICRS_DEG: [f64; 2] = [269.45, 4.74];

    pub(crate) fn golden_faint() -> Arc<FaintPack> {
        let Ok(mut map) = MmapMut::map_anon(GOLDEN.len()) else {
            panic!("no memory to map");
        };
        map.copy_from_slice(GOLDEN);
        let Ok(map) = map.make_read_only() else {
            panic!("the map stayed writable");
        };
        let Ok(pack) = FaintPack::open(map) else {
            panic!("the golden faint pack did not read");
        };
        Arc::new(pack)
    }

    fn direction([ra_deg, dec_deg]: [f64; 2]) -> [f64; 3] {
        let ((sin_ra, cos_ra), (sin_dec, cos_dec)) = (
            ra_deg.to_radians().sin_cos(),
            dec_deg.to_radians().sin_cos(),
        );
        [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec]
    }

    fn frame(sky: &mut Sky, now_ns: u64) -> DrawList {
        sky.handle(Command::Deselect);
        let Some(draw) = sky.frame(now_ns, wall_at(0)) else {
            panic!("nothing was drawn at {now_ns} ns");
        };
        draw.clone()
    }

    fn settled() -> Sky {
        let mut sky = sky(1080, 2400, 2.625);
        sky.add_faint_stars(golden_faint());
        frame(&mut sky, 0);
        frame(&mut sky, 1_000_000_000);
        sky
    }

    fn look_at(sky: &mut Sky, icrs: [f64; 3], fov_deg: f64) {
        let [x, y, z] = sky.scene.drawn_horizontal(icrs);
        sky.camera.azimuth_rad = azimuth_rad([x, y, z]);
        sky.camera.altitude_rad = z.asin();
        sky.camera.fov_rad = fov_deg.to_radians();
    }

    #[test]
    fn a_star_on_the_screen_is_always_sent() {
        let mut sky = settled();
        let barnard = direction(BARNARD_ICRS_DEG);
        let mut seen = [0, 0];
        for step in 0..1_600_u32 {
            let (row, column) = (f64::from(step / 40), f64::from(step % 40));
            look_at(&mut sky, barnard, 20.0);
            sky.camera.azimuth_rad += (column - 20.0) * 0.03;
            sky.camera.altitude_rad = (sky.camera.altitude_rad + (row - 20.0) * 0.03)
                .clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2);
            let draw = frame(&mut sky, 2_000_000_000 + u64::from(step));
            let sent = draw
                .faint_stars
                .iter()
                .any(|star| (star.v_mag - 9.54).abs() < 1e-3);
            let px = sky.camera.project(sky.scene.drawn_horizontal(barnard));
            let on_screen = px.is_some_and(|[x_px, y_px]| {
                (0.0..=1080.0).contains(&x_px) && (0.0..=2400.0).contains(&y_px)
            });
            assert!(sent || !on_screen, "{row} {column}");
            seen[usize::from(sent)] += 1;
        }
        assert!(seen.into_iter().all(|count| count > 200), "{seen:?}");
    }

    #[test]
    fn a_star_far_from_the_centre_of_its_tile_is_sent() {
        let mut sky = settled();
        look_at(&mut sky, direction([67.0, 20.0]), 1.0);
        let draw = frame(&mut sky, 2_000_000_000);
        let mags: Vec<f32> = draw.faint_stars.iter().map(|star| star.v_mag).collect();
        assert_eq!(mags, [8.5, 10.25, 12.0]);
    }

    #[test]
    fn stars_come_out_with_the_zoom() {
        let mut sky = settled();
        for (index, (fov_deg, count)) in [(90.0, 0), (45.0, 0), (20.0, 1), (12.0, 2), (0.5, 2)]
            .into_iter()
            .enumerate()
        {
            look_at(&mut sky, direction(BARNARD_ICRS_DEG), fov_deg);
            let draw = frame(&mut sky, 2_000_000_000 + index as u64);
            assert_eq!(draw.faint_stars.len(), count, "{fov_deg}");
        }
    }

    #[test]
    fn a_star_only_the_zoom_shows_can_be_tapped() {
        let mut sky = settled();
        let sirius = |sky: &Sky| sky.core().star_direction(0, &sky.scene.epoch);
        let dusk = (86_400..87_840).find(|minute| {
            let animated = false;
            let unix_ms = wall_at(0) + minute * 60_000;
            sky.handle(Command::SetTime { unix_ms, animated });
            frame(&mut sky, 2_000_000_000);
            sirius(&sky).is_some_and(|icrs| sky.scene.drawn_horizontal(icrs)[2] > 0.3)
                && (-3.5..-2.0).contains(&sky.scene.limit_mag)
        });
        let Some(icrs) = dusk.and_then(|_| sirius(&sky)) else {
            panic!("Sirius is never up at dusk or dawn");
        };
        for (fov_deg, tapped) in [(90.0, false), (6.0, true)] {
            look_at(&mut sky, icrs, fov_deg);
            sky.handle(Command::Select {
                x_px: 540.0,
                y_px: 1200.0,
            });
            assert_eq!(sky.selected().is_some(), tapped, "{fov_deg}");
        }
    }

    #[test]
    fn a_small_move_sends_nothing_again() {
        let mut sky = settled();
        let barnard = direction(BARNARD_ICRS_DEG);
        look_at(&mut sky, barnard, 10.0);
        let first = frame(&mut sky, 2_000_000_000).faint_version;
        sky.camera.azimuth_rad += 0.005;
        assert_eq!(frame(&mut sky, 2_000_000_001).faint_version, first);
        sky.camera.azimuth_rad += 0.5;
        assert_eq!(frame(&mut sky, 2_000_000_002).faint_version, first + 1);
    }

    #[test]
    fn nothing_changes_until_the_pack_is_there() {
        let mut sky = sky(1080, 2400, 2.625);
        sky.camera.fov_rad = 0.1;
        let before = frame(&mut sky, 0);
        assert!(
            (before.limit_mag - 8.0).abs() < 1e-6,
            "{}",
            before.limit_mag
        );
        assert!((before.full_brightness_mag - 6.0).abs() < 1e-6);
        sky.add_faint_stars(golden_faint());
        let mut last = before.limit_mag;
        for step in 0..=45 {
            let draw = frame(&mut sky, 1_000_000_000 + step * 10_000_000);
            assert!((last..last + 0.5).contains(&draw.limit_mag), "{step}");
            last = draw.limit_mag;
        }
        assert!((last - 12.3).abs() < 1e-5, "{last}");
        let full = frame(&mut sky, 2_000_000_000).full_brightness_mag;
        assert!((full - 10.3).abs() < 1e-5, "{full}");
    }
}
