use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use render::AtlasRect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelText<'a> {
    Body(astro::Body),
    Name(&'a str),
}

pub(crate) fn label_limit_mag(fov_rad: f64) -> f64 {
    (2.0 + 5.0 * (FRAC_PI_2 / fov_rad).log10()).min(6.5)
}

#[derive(Debug)]
struct Shelf {
    y_px: u32,
    height_px: u32,
    next_x_px: u32,
}

#[derive(Debug)]
pub(crate) struct Atlas {
    size_px: u32,
    shelves: Vec<Shelf>,
    rects: BTreeMap<u32, AtlasRect>,
}

impl Atlas {
    pub(crate) fn new(size_px: u32) -> Self {
        Self {
            size_px,
            shelves: Vec::new(),
            rects: BTreeMap::new(),
        }
    }

    pub(crate) fn insert(&mut self, id: u32, width_px: u32, height_px: u32) -> Option<AtlasRect> {
        if width_px == 0 || height_px == 0 || width_px > self.size_px || height_px > self.size_px {
            return None;
        }
        let [x_px, y_px] = match self.place(width_px, height_px) {
            Some(corner) => corner,
            None => {
                self.clear();
                self.place(width_px, height_px)?
            }
        };
        let rect = AtlasRect {
            x_px,
            y_px,
            width_px,
            height_px,
        };
        self.rects.insert(id, rect);
        Some(rect)
    }

    pub(crate) fn get(&self, id: u32) -> Option<AtlasRect> {
        self.rects.get(&id).copied()
    }

    pub(crate) fn clear(&mut self) {
        self.shelves.clear();
        self.rects.clear();
    }

    fn place(&mut self, width_px: u32, height_px: u32) -> Option<[u32; 2]> {
        let size_px = self.size_px;
        if let Some(shelf) = self
            .shelves
            .iter_mut()
            .find(|shelf| shelf.height_px >= height_px && shelf.next_x_px + width_px <= size_px)
        {
            let x_px = shelf.next_x_px;
            shelf.next_x_px += width_px + 1;
            return Some([x_px, shelf.y_px]);
        }
        let y_px = self
            .shelves
            .last()
            .map_or(0, |shelf| shelf.y_px + shelf.height_px + 1);
        if y_px + height_px > size_px {
            return None;
        }
        self.shelves.push(Shelf {
            y_px,
            height_px,
            next_x_px: width_px + 1,
        });
        Some([0, y_px])
    }
}

pub(crate) fn overlaps(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_limit_follows_the_zoom() {
        for (fov_rad, expected, tolerance) in [
            (std::f64::consts::PI, 0.49, 0.01),
            (std::f64::consts::FRAC_PI_2, 2.0, 1e-9),
            (10.0_f64.to_radians(), 6.5, 1e-9),
        ] {
            let actual = label_limit_mag(fov_rad);
            assert!(
                (actual - expected).abs() <= tolerance,
                "{actual} at {fov_rad} rad"
            );
        }
    }

    #[test]
    fn atlas_packs_rows_and_resets_when_full() {
        let mut atlas = Atlas::new(1024);
        for id in 0..100 {
            let expected = AtlasRect {
                x_px: id % 5 * 201,
                y_px: id / 5 * 51,
                width_px: 200,
                height_px: 50,
            };
            assert_eq!(atlas.insert(id, 200, 50), Some(expected));
            assert_eq!(atlas.get(id), Some(expected));
        }
        assert_eq!(
            atlas.insert(100, 200, 50),
            Some(AtlasRect {
                x_px: 0,
                y_px: 0,
                width_px: 200,
                height_px: 50,
            })
        );
        assert_eq!(atlas.get(0), None);
    }

    #[test]
    fn atlas_holds_every_label_at_double_font_scale() {
        let mut atlas = Atlas::new(render::ATLAS_SIZE_PX);
        for id in (0..).take(render::MAX_LABELS) {
            assert!(atlas.insert(id, 290, 90).is_some(), "{id} was refused");
        }
        assert!(atlas.get(0).is_some());
    }

    #[test]
    fn atlas_rejects_oversized() {
        let mut atlas = Atlas::new(1024);
        assert_eq!(atlas.insert(1, 1025, 10), None);
        assert_eq!(atlas.insert(1, 10, 0), None);
    }

    #[test]
    fn overlap_is_exclusive_at_edges() {
        assert!(!overlaps([0.0, 0.0, 10.0, 10.0], [10.0, 0.0, 20.0, 10.0]));
        assert!(overlaps([0.0, 0.0, 10.0, 10.0], [9.0, 9.0, 20.0, 20.0]));
    }
}
