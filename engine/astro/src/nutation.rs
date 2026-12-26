use crate::frames::{ARCSEC_RAD, julian_centuries_since_j2000};
use crate::time::Tt;

const ARCSEC_PER_TURN: f64 = 1_296_000.0;
const MOST_MULTIPLE: usize = 4;

type Turn = [f64; 2];

pub(crate) fn nutation_rad(tt: Tt) -> (f64, f64) {
    let t = julian_centuries_since_j2000(tt);
    let l = delaunay_rad(
        t,
        134.963_402_51,
        [1_717_915_923.217_8, 31.879_2, 0.051_635, -0.000_244_70],
    );
    let l_sun = delaunay_rad(
        t,
        357.529_109_18,
        [129_596_581.048_1, -0.553_2, 0.000_136, -0.000_011_49],
    );
    let f = delaunay_rad(
        t,
        93.272_090_62,
        [1_739_527_262.847_8, -12.751_2, -0.001_037, 0.000_004_17],
    );
    let d = delaunay_rad(
        t,
        297.850_195_47,
        [1_602_961_601.209_0, -6.370_6, 0.006_593, -0.000_031_69],
    );
    let om = delaunay_rad(
        t,
        125.044_555_01,
        [-6_962_890.543_1, 7.472_2, 0.007_702, -0.000_059_39],
    );
    let [l, l_sun, f, d, om] = [l, l_sun, f, d, om].map(multiples);
    let sum_uas = |terms: &[Term]| -> f64 {
        terms
            .iter()
            .map(|term| {
                let moon = turned(l.by(term.l), f.by(term.f));
                let sun = turned(l_sun.by(term.l_sun), d.by(term.d));
                let [c, s] = turned(turned(moon, sun), om.by(term.om));
                (term.sin_uas * s + term.cos_uas * c) * if term.power == 0 { 1.0 } else { t }
            })
            .sum()
    };
    (
        sum_uas(&PSI) * 1e-6 * ARCSEC_RAD,
        sum_uas(&EPS) * 1e-6 * ARCSEC_RAD,
    )
}

struct Multiples([Turn; 2 * MOST_MULTIPLE + 1]);

impl Multiples {
    fn by(&self, count: i8) -> Turn {
        self.0[MOST_MULTIPLE.wrapping_add_signed(count.into())]
    }
}

fn multiples(angle_rad: f64) -> Multiples {
    let (sin, cos) = angle_rad.sin_cos();
    let mut turns = [[1.0, 0.0]; 2 * MOST_MULTIPLE + 1];
    for count in 1..=MOST_MULTIPLE {
        let [c, s] = turned(turns[MOST_MULTIPLE + count - 1], [cos, sin]);
        turns[MOST_MULTIPLE + count] = [c, s];
        turns[MOST_MULTIPLE - count] = [c, -s];
    }
    Multiples(turns)
}

fn turned([a_cos, a_sin]: Turn, [b_cos, b_sin]: Turn) -> Turn {
    [a_cos * b_cos - a_sin * b_sin, a_sin * b_cos + a_cos * b_sin]
}

fn delaunay_rad(t: f64, constant_deg: f64, rates_arcsec: [f64; 4]) -> f64 {
    let polynomial_arcsec = rates_arcsec
        .iter()
        .rev()
        .fold(0.0, |sum, rate| (sum + rate) * t);
    ((constant_deg * 3_600.0 + polynomial_arcsec) % ARCSEC_PER_TURN) * ARCSEC_RAD
}

pub(crate) struct Term {
    power: u8,
    l: i8,
    l_sun: i8,
    f: i8,
    d: i8,
    om: i8,
    sin_uas: f64,
    cos_uas: f64,
}

#[rustfmt::skip]
pub(crate) const PSI: [Term; 122] = [
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 0, om: 1, sin_uas: -17206424.18, cos_uas: 3338.6 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: -2, om: 2, sin_uas: -1317091.22, cos_uas: -1369.6 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 0, om: 2, sin_uas: -227641.81, cos_uas: 279.6 },
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 0, om: 2, sin_uas: 207455.4, cos_uas: -69.8 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 0, om: 0, sin_uas: 147587.7, cos_uas: 1181.7 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: 0, sin_uas: 71115.9, cos_uas: -87.2 },
    Term { power: 0, l: 0, l_sun: 1, f: 2, d: -2, om: 2, sin_uas: -51682.1, cos_uas: -52.4 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 0, om: 1, sin_uas: -38730.2, cos_uas: 38.0 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: 0, om: 2, sin_uas: -30146.4, cos_uas: 81.6 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: 2, om: -2, sin_uas: -21582.9, cos_uas: 11.1 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -2, om: 0, sin_uas: -15699.8, cos_uas: -16.8 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: -2, om: 1, sin_uas: 12822.7, cos_uas: 18.1 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: 0, om: -2, sin_uas: -12345.7, cos_uas: 1.9 },
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 2, om: 0, sin_uas: 6337.9, cos_uas: -15.0 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: 1, sin_uas: 6311.0, cos_uas: 2.7 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: -2, om: -2, sin_uas: 5964.5, cos_uas: 14.9 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: -1, sin_uas: 5797.6, cos_uas: -18.9 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: 0, om: 1, sin_uas: -5161.3, cos_uas: 12.9 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: -2, om: 0, sin_uas: 4772.2, cos_uas: -1.8 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: 0, om: -1, sin_uas: -4589.3, cos_uas: 3.1 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 2, om: 2, sin_uas: -3856.6, cos_uas: 15.8 },
    Term { power: 0, l: 0, l_sun: 2, f: -2, d: 2, om: -2, sin_uas: -3248.1, cos_uas: 0.0 },
    Term { power: 0, l: 2, l_sun: 0, f: 2, d: 0, om: 2, sin_uas: -3104.6, cos_uas: 13.1 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: 0, om: 0, sin_uas: 2924.3, cos_uas: -7.4 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: -2, om: 2, sin_uas: 2859.3, cos_uas: -0.1 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 0, om: 0, sin_uas: 2588.7, cos_uas: -6.6 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: -2, om: 0, sin_uas: -2178.3, cos_uas: 1.3 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: 0, om: -1, sin_uas: -2044.1, cos_uas: 1.0 },
    Term { power: 0, l: 0, l_sun: 2, f: 0, d: 0, om: 0, sin_uas: 1670.7, cos_uas: -1.0 },
    Term { power: 0, l: 0, l_sun: 2, f: 2, d: -2, om: 2, sin_uas: -1579.4, cos_uas: -1.6 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -2, om: -1, sin_uas: -1516.4, cos_uas: 1.1 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 0, om: 1, sin_uas: -1405.3, cos_uas: 7.9 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -2, om: 1, sin_uas: -1287.3, cos_uas: -3.7 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 0, om: -1, sin_uas: 1265.4, cos_uas: 6.3 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: 0, om: 0, sin_uas: 1102.4, cos_uas: -1.4 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: -2, om: -1, sin_uas: 1020.4, cos_uas: 2.5 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: 2, om: 2, sin_uas: -768.7, cos_uas: 4.4 },
    Term { power: 0, l: 0, l_sun: 1, f: 2, d: 0, om: 2, sin_uas: 756.6, cos_uas: -1.1 },
    Term { power: 0, l: 1, l_sun: 1, f: 0, d: -2, om: 0, sin_uas: -735.0, cos_uas: -0.8 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: 0, om: -2, sin_uas: 714.1, cos_uas: 0.8 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 2, om: 1, sin_uas: -663.7, cos_uas: 2.5 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 2, om: 0, sin_uas: 657.5, cos_uas: -2.4 },
    Term { power: 0, l: 2, l_sun: 0, f: 2, d: -2, om: 2, sin_uas: 644.3, cos_uas: -0.7 },
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 2, om: 1, sin_uas: -630.2, cos_uas: 0.2 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: -2, om: 1, sin_uas: 580.0, cos_uas: 0.2 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: -2, om: -1, sin_uas: 577.4, cos_uas: -1.5 },
    Term { power: 0, l: 2, l_sun: 0, f: 2, d: 0, om: 1, sin_uas: -535.0, cos_uas: 2.1 },
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 2, om: -1, sin_uas: 494.0, cos_uas: -2.1 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: 2, om: -1, sin_uas: 475.2, cos_uas: -0.3 },
    Term { power: 0, l: 1, l_sun: -1, f: 0, d: 0, om: 0, sin_uas: 472.5, cos_uas: -0.6 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -1, om: 0, sin_uas: -402.6, cos_uas: -35.3 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: -2, om: 0, sin_uas: -434.8, cos_uas: -1.0 },
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 1, om: 0, sin_uas: -423.0, cos_uas: 0.5 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: -2, om: 1, sin_uas: 406.5, cos_uas: 0.6 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: 0, om: 0, sin_uas: 405.6, cos_uas: 0.5 },
    Term { power: 0, l: 0, l_sun: 1, f: 2, d: -2, om: 1, sin_uas: 357.9, cos_uas: 0.5 },
    Term { power: 0, l: 1, l_sun: 1, f: 0, d: 0, om: 0, sin_uas: -338.9, cos_uas: 0.5 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: 0, om: 0, sin_uas: 333.9, cos_uas: -1.3 },
    Term { power: 0, l: 1, l_sun: -1, f: 0, d: -1, om: 0, sin_uas: -327.6, cos_uas: 0.1 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: 0, om: -2, sin_uas: 307.1, cos_uas: -0.2 },
    Term { power: 0, l: 3, l_sun: 0, f: 2, d: 0, om: 2, sin_uas: -290.1, cos_uas: 1.5 },
    Term { power: 0, l: 1, l_sun: -1, f: 2, d: 0, om: 2, sin_uas: -287.8, cos_uas: 0.8 },
    Term { power: 0, l: 1, l_sun: 1, f: -2, d: -2, om: -2, sin_uas: 281.9, cos_uas: 0.7 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: -2, om: -2, sin_uas: 264.7, cos_uas: 1.1 },
    Term { power: 0, l: 1, l_sun: 1, f: 2, d: 0, om: 2, sin_uas: 248.1, cos_uas: -0.7 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: 0, om: -1, sin_uas: 229.4, cos_uas: -1.0 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: 0, om: 1, sin_uas: 217.9, cos_uas: -0.2 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: 2, om: -1, sin_uas: 198.7, cos_uas: -0.6 },
    Term { power: 0, l: 0, l_sun: 1, f: -1, d: 1, om: -1, sin_uas: 0.0, cos_uas: -198.8 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: 2, sin_uas: -198.1, cos_uas: 0.0 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 1, om: 2, sin_uas: 166.0, cos_uas: -0.5 },
    Term { power: 0, l: 3, l_sun: 0, f: 0, d: 0, om: 0, sin_uas: 157.5, cos_uas: -0.6 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: -4, om: -2, sin_uas: 152.1, cos_uas: 0.9 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: -2, sin_uas: -140.5, cos_uas: 0.4 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: -2, om: -2, sin_uas: -137.8, cos_uas: -0.2 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -4, om: 0, sin_uas: -133.8, cos_uas: -0.5 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: 2, om: 1, sin_uas: -133.1, cos_uas: 0.8 },
    Term { power: 0, l: 1, l_sun: -1, f: 0, d: -1, om: -1, sin_uas: -131.4, cos_uas: 0.0 },
    Term { power: 0, l: 1, l_sun: 1, f: 2, d: -2, om: 2, sin_uas: 129.0, cos_uas: 0.0 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: -4, om: 0, sin_uas: -128.2, cos_uas: -0.3 },
    Term { power: 0, l: 0, l_sun: 2, f: -2, d: 2, om: -1, sin_uas: 128.3, cos_uas: 0.0 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: -2, om: 3, sin_uas: 124.8, cos_uas: 0.0 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: -4, om: -2, sin_uas: 121.4, cos_uas: 0.5 },
    Term { power: 0, l: 1, l_sun: 0, f: -4, d: 0, om: -2, sin_uas: -114.6, cos_uas: -0.3 },
    Term { power: 0, l: 2, l_sun: 0, f: 2, d: 2, om: 2, sin_uas: -110.0, cos_uas: 0.9 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -1, om: -1, sin_uas: -102.0, cos_uas: -2.5 },
    Term { power: 0, l: 1, l_sun: 0, f: -1, d: 0, om: -1, sin_uas: 0.0, cos_uas: -104.4 },
    Term { power: 0, l: 2, l_sun: 0, f: 2, d: -2, om: 1, sin_uas: 101.9, cos_uas: -0.1 },
    Term { power: 0, l: 2, l_sun: 1, f: 0, d: -2, om: 0, sin_uas: 101.4, cos_uas: -0.1 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 2, om: 1, sin_uas: -97.0, cos_uas: 0.2 },
    Term { power: 0, l: 1, l_sun: -1, f: 0, d: -2, om: 0, sin_uas: 94.9, cos_uas: 0.1 },
    Term { power: 0, l: 3, l_sun: 0, f: 2, d: -2, om: 2, sin_uas: 93.4, cos_uas: -0.3 },
    Term { power: 0, l: 0, l_sun: 0, f: 4, d: -2, om: 2, sin_uas: 92.2, cos_uas: -0.1 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: 2, om: 0, sin_uas: -87.5, cos_uas: 0.1 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: -2, om: -1, sin_uas: -83.4, cos_uas: 0.2 },
    Term { power: 0, l: 0, l_sun: 1, f: 2, d: 0, om: 1, sin_uas: 81.5, cos_uas: -0.1 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: -2, om: 0, sin_uas: -76.6, cos_uas: 0.1 },
    Term { power: 0, l: 1, l_sun: 1, f: 0, d: -2, om: -1, sin_uas: -74.2, cos_uas: 0.1 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 0, om: 2, sin_uas: 71.5, cos_uas: -0.4 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: 0, om: 1, sin_uas: 71.6, cos_uas: -0.2 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: -1, om: 2, sin_uas: -70.4, cos_uas: 0.0 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 4, om: 2, sin_uas: -69.4, cos_uas: 0.5 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 2, om: 0, sin_uas: -67.3, cos_uas: 0.2 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 0, om: -1, sin_uas: 66.6, cos_uas: -0.3 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: 0, om: -1, sin_uas: 66.7, cos_uas: 0.1 },
    Term { power: 0, l: 0, l_sun: 1, f: 2, d: -2, om: 0, sin_uas: -65.8, cos_uas: 0.0 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: -2, om: 0, sin_uas: -63.9, cos_uas: -0.2 },
    Term { power: 0, l: 1, l_sun: -1, f: 0, d: -1, om: -2, sin_uas: 59.5, cos_uas: 0.0 },
    Term { power: 0, l: 1, l_sun: -1, f: 2, d: 2, om: 2, sin_uas: -59.0, cos_uas: 0.4 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 0, om: -2, sin_uas: -59.1, cos_uas: 0.0 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: 2, om: 0, sin_uas: 58.8, cos_uas: -0.3 },
    Term { power: 0, l: 1, l_sun: 1, f: 0, d: -2, om: 1, sin_uas: -58.5, cos_uas: -0.2 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: 2, om: 0, sin_uas: -57.8, cos_uas: 0.1 },
    Term { power: 0, l: 1, l_sun: -1, f: -2, d: -2, om: -2, sin_uas: -57.0, cos_uas: -0.2 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 1, om: 0, sin_uas: 56.5, cos_uas: -0.1 },
    Term { power: 0, l: 0, l_sun: 1, f: 2, d: 2, om: 2, sin_uas: 53.5, cos_uas: -0.2 },
    Term { power: 0, l: 1, l_sun: -1, f: 0, d: 0, om: 1, sin_uas: 52.8, cos_uas: 0.0 },
    Term { power: 0, l: 3, l_sun: 0, f: 2, d: 0, om: 1, sin_uas: -50.2, cos_uas: 0.3 },
    Term { power: 1, l: 0, l_sun: 0, f: 0, d: 0, om: 1, sin_uas: -17418.82, cos_uas: 2.89 },
    Term { power: 1, l: 0, l_sun: 1, f: 0, d: 0, om: 0, sin_uas: -363.71, cos_uas: -1.5 },
    Term { power: 1, l: 0, l_sun: 0, f: 2, d: -2, om: 2, sin_uas: -163.84, cos_uas: 1.2 },
    Term { power: 1, l: 0, l_sun: 1, f: 2, d: -2, om: 2, sin_uas: 122.74, cos_uas: 0.2 },
];

#[rustfmt::skip]
pub(crate) const EPS: [Term; 71] = [
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 0, om: 1, sin_uas: 1537.7, cos_uas: 9205233.1 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: -2, om: 2, sin_uas: -458.7, cos_uas: 573033.6 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 0, om: 2, sin_uas: 137.4, cos_uas: 97846.1 },
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 0, om: 2, sin_uas: -29.1, cos_uas: -89749.2 },
    Term { power: 0, l: 0, l_sun: 1, f: 2, d: -2, om: 2, sin_uas: -17.4, cos_uas: 22438.6 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 0, om: 1, sin_uas: 31.8, cos_uas: 20073.0 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: 0, om: 2, sin_uas: 36.7, cos_uas: 12902.6 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: 2, om: -2, sin_uas: -13.2, cos_uas: -9592.9 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 0, om: 0, sin_uas: -192.4, cos_uas: 7387.1 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: -2, om: 1, sin_uas: 3.9, cos_uas: -6898.2 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: 0, om: -2, sin_uas: 0.4, cos_uas: -5331.1 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: 1, sin_uas: -0.9, cos_uas: -3322.8 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: -1, sin_uas: 7.5, cos_uas: 3142.9 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: 0, om: 1, sin_uas: 7.8, cos_uas: 2636.6 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: -2, om: -2, sin_uas: -6.6, cos_uas: 2554.5 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: 0, om: -1, sin_uas: -2.0, cos_uas: -2423.6 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 2, om: 2, sin_uas: 6.8, cos_uas: 1645.0 },
    Term { power: 0, l: 0, l_sun: 2, f: -2, d: 2, om: -2, sin_uas: 0.0, cos_uas: -1387.0 },
    Term { power: 0, l: 2, l_sun: 0, f: 2, d: 0, om: 2, sin_uas: 5.9, cos_uas: 1323.8 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: -2, om: 2, sin_uas: -0.3, cos_uas: -1233.8 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: 0, om: -1, sin_uas: 0.3, cos_uas: -1075.8 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 0, om: 1, sin_uas: -4.5, cos_uas: 855.1 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -2, om: -1, sin_uas: 0.1, cos_uas: -800.1 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: 0, sin_uas: 35.8, cos_uas: -675.0 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -2, om: 1, sin_uas: -1.4, cos_uas: 695.3 },
    Term { power: 0, l: 0, l_sun: 2, f: 2, d: -2, om: 2, sin_uas: -0.5, cos_uas: 685.0 },
    Term { power: 0, l: 0, l_sun: 1, f: 0, d: 0, om: -1, sin_uas: -2.6, cos_uas: 641.5 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: -2, om: -1, sin_uas: -1.5, cos_uas: 522.2 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 2, om: 1, sin_uas: 1.4, cos_uas: 335.3 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: 2, om: 2, sin_uas: 1.9, cos_uas: 326.6 },
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 2, om: 1, sin_uas: 0.4, cos_uas: 327.2 },
    Term { power: 0, l: 0, l_sun: 1, f: 2, d: 0, om: 2, sin_uas: -0.5, cos_uas: -325.0 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: 0, om: -2, sin_uas: -0.4, cos_uas: 307.0 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: -2, om: -1, sin_uas: 0.5, cos_uas: 304.1 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: -2, om: 1, sin_uas: -0.1, cos_uas: -304.5 },
    Term { power: 0, l: 2, l_sun: 0, f: 2, d: -2, om: 2, sin_uas: -0.4, cos_uas: -276.8 },
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 2, om: -1, sin_uas: 0.9, cos_uas: 272.0 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: 2, om: -1, sin_uas: 0.3, cos_uas: 271.9 },
    Term { power: 0, l: 2, l_sun: 0, f: 2, d: 0, om: 1, sin_uas: 1.2, cos_uas: 269.5 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: -2, om: 1, sin_uas: 0.1, cos_uas: -220.6 },
    Term { power: 0, l: 0, l_sun: 1, f: 2, d: -2, om: 1, sin_uas: 0.1, cos_uas: -190.0 },
    Term { power: 0, l: 0, l_sun: 1, f: -1, d: 1, om: -1, sin_uas: 167.9, cos_uas: 0.0 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -2, om: 0, sin_uas: -8.2, cos_uas: -123.5 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: 0, om: -2, sin_uas: 0.1, cos_uas: 131.1 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: 0, om: -1, sin_uas: 0.4, cos_uas: 126.6 },
    Term { power: 0, l: 0, l_sun: 0, f: 0, d: 2, om: 0, sin_uas: 2.9, cos_uas: -122.0 },
    Term { power: 0, l: 3, l_sun: 0, f: 2, d: 0, om: 2, sin_uas: 0.7, cos_uas: 123.2 },
    Term { power: 0, l: 1, l_sun: -1, f: 2, d: 0, om: 2, sin_uas: 0.4, cos_uas: 123.2 },
    Term { power: 0, l: 1, l_sun: 1, f: -2, d: -2, om: -2, sin_uas: -0.3, cos_uas: 120.7 },
    Term { power: 0, l: 0, l_sun: 1, f: -2, d: -2, om: -2, sin_uas: -0.5, cos_uas: 112.9 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: 0, om: 1, sin_uas: -0.2, cos_uas: -112.9 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: 2, om: -1, sin_uas: 0.2, cos_uas: 107.3 },
    Term { power: 0, l: 1, l_sun: 1, f: 2, d: 0, om: 2, sin_uas: -0.3, cos_uas: -106.2 },
    Term { power: 0, l: 1, l_sun: 0, f: -1, d: 0, om: -1, sin_uas: 89.1, cos_uas: 0.0 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: 2, sin_uas: 0.0, cos_uas: 85.4 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 1, om: 2, sin_uas: -0.2, cos_uas: -71.0 },
    Term { power: 0, l: 1, l_sun: -1, f: 0, d: -1, om: -1, sin_uas: 0.0, cos_uas: -70.0 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: -1, om: 0, sin_uas: 13.9, cos_uas: -55.3 },
    Term { power: 0, l: 0, l_sun: 2, f: -2, d: 2, om: -1, sin_uas: 0.0, cos_uas: 67.2 },
    Term { power: 0, l: 1, l_sun: 0, f: 2, d: 2, om: 1, sin_uas: 0.4, cos_uas: 66.3 },
    Term { power: 0, l: 1, l_sun: 0, f: -2, d: -4, om: -2, sin_uas: -0.4, cos_uas: 64.7 },
    Term { power: 0, l: 2, l_sun: 0, f: 0, d: 0, om: 0, sin_uas: 1.3, cos_uas: -60.9 },
    Term { power: 0, l: 1, l_sun: 0, f: 0, d: 0, om: -2, sin_uas: -0.2, cos_uas: -61.0 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: -2, om: -2, sin_uas: 0.2, cos_uas: -59.2 },
    Term { power: 0, l: 0, l_sun: 0, f: 2, d: 0, om: 0, sin_uas: 1.1, cos_uas: -55.0 },
    Term { power: 0, l: 1, l_sun: 1, f: 2, d: -2, om: 2, sin_uas: 0.0, cos_uas: -55.6 },
    Term { power: 0, l: 2, l_sun: 0, f: 2, d: -2, om: 1, sin_uas: -0.1, cos_uas: -52.7 },
    Term { power: 0, l: 2, l_sun: 0, f: -2, d: -4, om: -2, sin_uas: -0.2, cos_uas: 51.8 },
    Term { power: 1, l: 0, l_sun: 0, f: 0, d: 0, om: 1, sin_uas: 0.2, cos_uas: 883.03 },
    Term { power: 1, l: 0, l_sun: 0, f: 2, d: -2, om: 2, sin_uas: -0.3, cos_uas: -303.09 },
    Term { power: 1, l: 0, l_sun: 1, f: 2, d: -2, om: 2, sin_uas: 0.0, cos_uas: -67.7 },
];
