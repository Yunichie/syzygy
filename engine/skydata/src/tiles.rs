use std::f64::consts::PI;
use std::ops::Range;

use crate::{PackError, bad_section};

const TILE_LEN: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub centre: [f64; 3],
    pub radius_rad: f64,
    pub first: usize,
}

pub(crate) fn tile_to<T>(
    tiles: &[Tile],
    tile: usize,
    records: &[T],
    v_mmag: impl Fn(&T) -> i16,
    limit_mag: f64,
) -> Range<usize> {
    let range = tile_range(tiles, tile, records.len());
    let objects = records.get(range.clone()).unwrap_or_default();
    let count = objects.partition_point(|each| f64::from(v_mmag(each)) / 1000.0 <= limit_mag);
    range.start..range.start + count
}

fn tile_range(tiles: &[Tile], tile: usize, count: usize) -> Range<usize> {
    let first = |index: usize| tiles.get(index).map(|tile| tile.first);
    first(tile).map_or(0..0, |start| start..first(tile + 1).unwrap_or(count))
}

pub(crate) fn read_tiles<T>(
    kind: u32,
    section: &[u8],
    records: &[T],
    v_mmag: impl Fn(&T) -> i16,
) -> Result<Vec<Tile>, PackError> {
    let bad = |reason| bad_section(kind, reason);
    let (tiles, remainder) = section.as_chunks::<TILE_LEN>();
    if !remainder.is_empty() {
        return Err(bad("length is not a whole number of records"));
    }
    let tiles = tiles
        .iter()
        .map(|record| {
            let [x, y, z, radius, first] = *record.as_chunks::<4>().0 else {
                return None;
            };
            let [x, y, z, radius_rad] =
                [x, y, z, radius].map(|value| f64::from(f32::from_le_bytes(value)));
            let length = x.hypot(y).hypot(z);
            ((length - 1.0).abs() < 1e-3 && (0.0..=PI).contains(&radius_rad)).then_some(Tile {
                centre: [x, y, z],
                radius_rad,
                first: usize::try_from(u32::from_le_bytes(first)).ok()?,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| bad("a value is out of range"))?;
    if tiles.first().is_none_or(|tile| tile.first != 0)
        || !tiles.is_sorted_by(|a, b| a.first < b.first)
        || tiles.last().is_some_and(|tile| tile.first >= records.len())
    {
        return Err(bad("tiles do not divide the objects"));
    }
    let is_sorted = (0..tiles.len()).all(|tile| {
        records
            .get(tile_range(&tiles, tile, records.len()))
            .is_some_and(|objects| objects.is_sorted_by_key(&v_mmag))
    });
    if !is_sorted {
        return Err(bad("a tile is not sorted by brightness"));
    }
    Ok(tiles)
}
