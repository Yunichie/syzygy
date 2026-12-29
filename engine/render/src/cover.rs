use std::ops::Range;

use crate::{LensInstance, LensKind, MAX_LENSES, ground::row};

const SMOOTHED_EDGE_PX: f32 = 1.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Area {
    pub(crate) columns: Range<u32>,
    pub(crate) rows: Range<u32>,
}

impl Area {
    pub(crate) fn inside(
        lens: &LensInstance,
        depth_px: f32,
        [width_px, height_px]: [u32; 2],
    ) -> Self {
        let [left, top, width, height] = lens.rect_px;
        let within = |start: f32, length: f32, inset: f32, limit_px: u32| {
            let first = row(f64::from(start + inset).ceil(), limit_px);
            let end = row(f64::from(start + length - inset).floor(), limit_px);
            first..end.max(first)
        };
        let inset = |across: f32, along: f32| Self {
            columns: within(left, width, across, width_px),
            rows: within(top, height, along, height_px),
        };
        let past_corner_px = lens.radius_px.min(width.min(height) / 2.0).max(depth_px);
        let wide = inset(depth_px, past_corner_px);
        let tall = inset(past_corner_px, depth_px);
        if wide.size_px() >= tall.size_px() {
            wide
        } else {
            tall
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.columns.is_empty() || self.rows.is_empty()
    }

    fn size_px(&self) -> usize {
        self.columns.len() * self.rows.len()
    }

    pub(crate) fn keep(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Self { columns, rows } = self;
        pass.set_scissor_rect(
            columns.start,
            rows.start,
            columns.end - columns.start,
            rows.end - rows.start,
        );
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Cover {
    pub(crate) screen_px: [u32; 2],
    areas: [Area; MAX_LENSES],
}

impl Cover {
    pub(crate) fn none(screen_px: [u32; 2]) -> Self {
        Self {
            screen_px,
            areas: Default::default(),
        }
    }

    pub(crate) fn behind(lenses: &[LensInstance], screen_px: [u32; 2]) -> Self {
        let mut cover = Self::none(screen_px);
        for (area, lens) in cover.areas.iter_mut().zip(lenses) {
            if lens.alpha >= 1.0 && lens.kind != LensKind::Ring {
                *area = Area::inside(lens, SMOOTHED_EDGE_PX, screen_px);
            }
        }
        cover
    }

    pub(crate) fn beside(&self, rows: &Range<u32>, mut draw: impl FnMut(Area)) {
        let [width_px, _] = self.screen_px;
        let areas = || self.areas.iter().filter(|area| !area.is_empty());
        let mut top = rows.start;
        while top < rows.end {
            let edges = areas().flat_map(|area| [area.rows.start, area.rows.end]);
            let next = edges.filter(|&edge| edge > top).min();
            let bottom = next.map_or(rows.end, |edge| edge.min(rows.end));
            let mut left = 0;
            while left < width_px {
                let covered = areas()
                    .filter(|area| area.rows.contains(&top) && area.columns.end > left)
                    .map(|area| &area.columns)
                    .min_by_key(|columns| columns.start);
                let right = covered.map_or(width_px, |columns| columns.start);
                if right > left {
                    draw(Area {
                        columns: left..right,
                        rows: top..bottom,
                    });
                }
                left = covered.map_or(width_px, |columns| columns.end);
            }
            top = bottom;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN_PX: [u32; 2] = [120, 200];

    fn lens(kind: LensKind, alpha: f32, rect_px: [f32; 4], radius_px: f32) -> LensInstance {
        LensInstance {
            rect_px,
            radius_px,
            edge_dp: 4.0,
            alpha,
            kind,
        }
    }

    fn depth_px(lens: &LensInstance, x: u32, y: u32) -> f32 {
        let [left, top, width, height] = lens.rect_px;
        let radius = lens.radius_px.min(width.min(height) / 2.0);
        let corner_x = (x as f32 + 0.5 - left - width / 2.0).abs() - width / 2.0 + radius;
        let corner_y = (y as f32 + 0.5 - top - height / 2.0).abs() - height / 2.0 + radius;
        radius - corner_x.max(0.0).hypot(corner_y.max(0.0)) - corner_x.max(corner_y).min(0.0)
    }

    #[test]
    fn everything_inside_is_deep_enough() {
        for (rect_px, radius_px) in [
            ([10.0, 20.5, 100.0, 30.0], 15.0),
            ([10.3, 20.0, 60.7, 160.0], 24.0),
            ([-40.0, 150.0, 200.0, 90.0], 24.0),
            ([10.0, 10.0, 80.0, 40.0], 0.0),
            ([10.0, 10.0, 80.0, 40.0], 900.0),
        ] {
            let lens = lens(LensKind::Panel, 1.0, rect_px, radius_px);
            for least_px in [1.0, 12.0] {
                let area = Area::inside(&lens, least_px, SCREEN_PX);
                assert!(!area.is_empty(), "{lens:?}");
                for (x, y) in area
                    .columns
                    .flat_map(|x| area.rows.clone().map(move |y| (x, y)))
                {
                    let depth_px = depth_px(&lens, x, y);
                    assert!(depth_px >= least_px, "{lens:?} at {x}, {y}: {depth_px}");
                }
            }
        }
    }

    #[test]
    fn a_small_or_unseen_lens_has_no_inside() {
        for rect_px in [
            [10.0, 10.0, 20.0, 20.0],
            [300.0, 10.0, 90.0, 90.0],
            [10.0, -95.0, 90.0, 90.0],
        ] {
            let lens = lens(LensKind::Panel, 1.0, rect_px, 10.0);
            assert!(Area::inside(&lens, 12.0, SCREEN_PX).is_empty(), "{lens:?}");
        }
    }

    #[test]
    fn everything_but_the_covered_part_is_drawn_once() {
        let panel = |rect_px| lens(LensKind::Panel, 1.0, rect_px, 8.0);
        let lenses = [
            panel([10.0, 20.0, 60.0, 50.0]),
            panel([50.0, 40.0, 60.0, 50.0]),
            panel([-20.0, 120.0, 200.0, 40.0]),
            panel([10.0, 180.0, 40.0, 60.0]),
            panel([70.0, 180.0, 40.0, 60.0]),
            lens(LensKind::Ring, 1.0, [20.0, 95.0, 24.0, 24.0], 12.0),
            lens(LensKind::Bar, 0.5, [60.0, 95.0, 50.0, 24.0], 12.0),
        ];
        let cover = Cover::behind(&lenses, SCREEN_PX);
        for rows in [0..200, 0..45, 45..137, 190..200, 60..60] {
            let mut drawn = vec![[0; SCREEN_PX[0] as usize]; SCREEN_PX[1] as usize];
            cover.beside(&rows, |area| {
                for row in &mut drawn[area.rows.start as usize..area.rows.end as usize] {
                    for count in &mut row[area.columns.start as usize..area.columns.end as usize] {
                        *count += 1;
                    }
                }
            });
            for (y, x) in (0..SCREEN_PX[1]).flat_map(|y| (0..SCREEN_PX[0]).map(move |x| (y, x))) {
                let covers = |area: &Area| area.rows.contains(&y) && area.columns.contains(&x);
                let is_covered = cover.areas.iter().any(covers);
                let expected = u32::from(rows.contains(&y) && !is_covered);
                assert_eq!(
                    drawn[y as usize][x as usize], expected,
                    "{rows:?} at {x}, {y}"
                );
            }
        }
        assert_eq!(cover.areas[5..], vec![Area::default(); 3]);
    }
}
