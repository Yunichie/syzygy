#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Body(astro::Body),
    Star(usize),
    Constellation(usize),
    DeepSky(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub id: u32,
    pub target: Target,
    pub up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Visible {
    pub id: u32,
    pub target: Target,
    pub altitude_rad: f64,
    pub azimuth_rad: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selected {
    pub target: Target,
    pub v_mag: Option<f64>,
    pub altitude_rad: f64,
    pub azimuth_rad: f64,
    pub events: almanac::Events,
    pub up: bool,
    pub constellation: Option<usize>,
    pub close: bool,
}

pub(crate) fn pick(
    candidates: impl Iterator<Item = (Target, [f64; 2], f64, f64)>,
    at_px: [f64; 2],
    radius_px: f64,
) -> Option<Target> {
    candidates
        .map(|(target, px, v_mag, reach_px)| {
            let from_centre_px = (px[0] - at_px[0]).hypot(px[1] - at_px[1]);
            (target, (from_centre_px - reach_px).max(0.0), v_mag)
        })
        .filter(|&(_, distance_px, v_mag)| distance_px <= radius_px && !v_mag.is_nan())
        .min_by(|a, b| a.2.total_cmp(&b.2).then(a.1.total_cmp(&b.1)))
        .map(|(target, ..)| target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_prefers_bright_then_near() {
        let [a, b] = [Target::Star(0), Target::Star(1)];
        let cases = [
            (
                vec![(a, [3.0, 0.0], 2.0, 0.0), (b, [8.0, 0.0], 1.0, 0.0)],
                Some(b),
            ),
            (
                vec![(a, [3.0, 0.0], 1.0, 0.0), (b, [8.0, 0.0], 1.0, 0.0)],
                Some(a),
            ),
            (vec![(a, [12.0, 0.0], -5.0, 0.0)], None),
            (vec![(a, [12.0, 0.0], -5.0, 3.0)], Some(a)),
            (
                vec![(a, [1.0, 0.0], f64::NAN, 0.0), (b, [9.0, 0.0], 6.0, 0.0)],
                Some(b),
            ),
        ];
        for (candidates, expected) in cases {
            assert_eq!(
                pick(candidates.iter().copied(), [0.0, 0.0], 10.0),
                expected,
                "{candidates:?}"
            );
        }
    }
}
