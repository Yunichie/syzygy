use std::ops::Range;

use astro::{dot, separation_rad};
use skydata::Tile;

use crate::camera::{Camera, rotate_back};
use crate::scene::Scene;

const LIMIT_STEP_MAG: f64 = 0.5;
const REACH_MARGIN: f64 = 1.25;
const REFRACTION_MARGIN_RAD: f64 = std::f64::consts::PI / 270.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Area {
    pub centre: [f64; 3],
    pub reach_rad: f64,
    pub limit_mag: f64,
}

impl Area {
    pub(crate) fn around(
        scene: &Scene,
        camera: &Camera,
        at_px: [f64; 2],
        radius_px: f64,
        limit_mag: f64,
    ) -> Option<Self> {
        let (centre, reach_rad) = scene.cone(camera, at_px, radius_px)?;
        Some(Self {
            centre,
            reach_rad,
            limit_mag,
        })
    }

    pub(crate) fn spans(self) -> impl Fn(f64) -> bool {
        let centre_dec_rad = self.centre[2].clamp(-1.0, 1.0).asin();
        move |dec_rad| (dec_rad - centre_dec_rad).abs() <= self.reach_rad
    }

    pub(crate) fn holds(&self, direction: [f64; 3]) -> bool {
        dot(direction, self.centre) >= self.reach_rad.cos()
    }

    pub(crate) fn indices(
        self,
        tiles: &[Tile],
        tile_to: impl Fn(usize, f64) -> Range<usize>,
    ) -> impl Iterator<Item = usize> {
        tiles
            .iter()
            .enumerate()
            .filter(move |(_, tile)| {
                separation_rad(tile.centre, self.centre) <= tile.radius_rad + self.reach_rad
            })
            .flat_map(move |(index, _)| tile_to(index, self.limit_mag))
    }
}

#[derive(Debug, Default)]
pub(crate) struct TileView {
    held: Option<Area>,
}

impl TileView {
    pub(crate) fn renewed(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        limit_mag: f64,
    ) -> Option<Area> {
        let (centre, reach_rad) = view(scene, camera)?;
        let reach_rad = reach_rad + REFRACTION_MARGIN_RAD;
        let limit_mag = (limit_mag / LIMIT_STEP_MAG).ceil() * LIMIT_STEP_MAG;
        if self.held.is_some_and(|held| {
            (held.limit_mag - limit_mag).abs() < 0.5 * LIMIT_STEP_MAG
                && separation_rad(held.centre, centre) + reach_rad <= held.reach_rad
        }) {
            return None;
        }
        self.held = Some(Area {
            centre,
            reach_rad: reach_rad * REACH_MARGIN,
            limit_mag,
        });
        self.held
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
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use super::*;

    #[test]
    fn an_area_at_a_pole_spans_the_declinations_around_it() {
        let spans = Area {
            centre: [0.0, 0.0, 1.0 + f64::EPSILON],
            reach_rad: 0.1,
            limit_mag: 9.0,
        }
        .spans();
        assert!(spans(FRAC_PI_2) && spans(FRAC_PI_2 - 0.09));
        assert!(!spans(FRAC_PI_2 - 0.11));
    }
}
