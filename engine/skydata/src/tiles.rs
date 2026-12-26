use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub centre: [f64; 3],
    pub radius_rad: f64,
    pub first: usize,
}

impl Tile {
    pub(crate) fn new(centre: [f64; 3], radius_rad: f64, first: usize) -> Option<Self> {
        let [x, y, z] = centre;
        let length = x.hypot(y).hypot(z);
        ((length - 1.0).abs() < 1e-3 && (0.0..=PI).contains(&radius_rad)).then_some(Self {
            centre,
            radius_rad,
            first,
        })
    }
}
