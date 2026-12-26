use crate::atmosphere::NIGHT_LIMIT_MAG;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Body(astro::Body),
    Star(usize),
    Constellation(usize),
    DeepSky(usize),
    FaintStar(usize),
    Asteroid(usize),
    Galaxy(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub id: u32,
    pub target: Target,
    pub up: Option<bool>,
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
    let rank = |v_mag: f64| v_mag.min(NIGHT_LIMIT_MAG);
    candidates
        .map(|(target, px, v_mag, reach_px)| (target, distance_px(px, at_px, reach_px), v_mag))
        .filter(|&(_, distance_px, v_mag)| distance_px <= radius_px && !v_mag.is_nan())
        .min_by(|a, b| rank(a.2).total_cmp(&rank(b.2)).then(a.1.total_cmp(&b.1)))
        .map(|(target, ..)| target)
}

pub(crate) fn distance_px(px: [f64; 2], at_px: [f64; 2], reach_px: f64) -> f64 {
    ((px[0] - at_px[0]).hypot(px[1] - at_px[1]) - reach_px).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn among_faint_objects_the_nearest_wins() {
        let [star, other] = [Target::FaintStar(0), Target::FaintStar(1)];
        let (bright, galaxy) = (Target::Star(0), Target::DeepSky(0));
        let (asteroid, planet) = (Target::Asteroid(0), Target::Body(astro::Body::ALL[4]));
        let cases = [
            (vec![(star, 1.0, 12.0), (other, 9.0, 8.5)], star),
            (vec![(star, 9.0, 8.5), (galaxy, 0.0, 10.0)], galaxy),
            (vec![(star, 1.0, 8.5), (bright, 9.0, 7.9)], bright),
            (vec![(asteroid, 0.0, 12.0), (planet, 9.0, 1.0)], planet),
        ];
        for (candidates, expected) in cases {
            let found = pick(
                candidates
                    .iter()
                    .map(|&(target, x_px, v_mag)| (target, [x_px, 0.0], v_mag, 0.0)),
                [0.0, 0.0],
                10.0,
            );
            assert_eq!(found, Some(expected), "{candidates:?}");
        }
    }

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
