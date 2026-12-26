use std::f64::consts::PI;
use std::ops::Range;

use astro::{dot, separation_rad};
use skydata::Tile;

use crate::camera::{Camera, rotate_back};
use crate::scene::Scene;

const LIMIT_STEP_MAG: f64 = 0.5;
const REACH_MARGIN: f64 = 1.25;
const REFRACTION_MARGIN_RAD: f64 = PI / 270.0;
const LENGTH_MARGIN: f64 = 2e-3;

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

    pub(crate) fn holds(&self) -> impl Fn([f64; 3]) -> bool + use<> {
        let (centre, cos_reach) = (self.centre, self.reach_rad.min(PI).cos());
        move |direction| dot(direction, centre) >= cos_reach
    }

    pub(crate) fn tiles(self, tiles: &[Tile]) -> impl Iterator<Item = usize> {
        let widest_rad = tiles
            .iter()
            .fold(0.0, |widest_rad, tile| tile.radius_rad.max(widest_rad));
        let cos_farthest = (self.reach_rad + widest_rad).min(PI).cos() - LENGTH_MARGIN;
        let near = tiles.iter().enumerate().filter(move |(_, tile)| {
            dot(tile.centre, self.centre) >= cos_farthest
                && separation_rad(tile.centre, self.centre) <= tile.radius_rad + self.reach_rad
        });
        near.map(|(index, _)| index)
    }

    pub(crate) fn indices(
        self,
        tiles: &[Tile],
        tile_to: impl Fn(usize, f64) -> Range<usize>,
    ) -> impl Iterator<Item = usize> {
        self.tiles(tiles)
            .flat_map(move |tile| tile_to(tile, self.limit_mag))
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

    #[test]
    fn an_area_finds_every_tile_it_touches() {
        let tiles: Vec<Tile> = (0..200)
            .map(|step| {
                let angle_rad = f64::from(step) * PI / 199.0;
                Tile {
                    centre: [angle_rad.sin(), 0.0, angle_rad.cos()].map(|axis| axis * 0.9995),
                    radius_rad: 0.01 + f64::from(step % 7) * 0.01,
                    first: 0,
                }
            })
            .collect();
        for reach_rad in [0.0, 1e-4, 0.3, 2.0, 3.12, 3.2, 7.0] {
            let area = Area {
                centre: [0.0, 0.0, 1.0],
                reach_rad,
                limit_mag: 12.0,
            };
            let holds = area.holds();
            let touched: Vec<usize> = area.tiles(&tiles).collect();
            for (index, tile) in tiles.iter().enumerate() {
                let apart_rad = separation_rad(tile.centre, area.centre);
                assert_eq!(
                    touched.contains(&index),
                    apart_rad <= tile.radius_rad + reach_rad,
                    "{index} {reach_rad}"
                );
                let direction = tile.centre.map(|axis| axis / 0.9995);
                assert_eq!(
                    holds(direction),
                    apart_rad <= reach_rad,
                    "{index} {reach_rad}"
                );
            }
        }
    }
}
