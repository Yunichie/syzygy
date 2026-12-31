use std::f64::consts::{PI, TAU};

use crate::nutation::nutation_rad;
use crate::time::{Tt, Ut1, Utc, tt_from_utc, ut1_from_utc};

const J2000_JD: f64 = 2_451_545.0;
const J2000_OBLIQUITY_ARCSEC: f64 = 84_381.406;
pub(crate) const DAYS_PER_JULIAN_CENTURY: f64 = 36_525.0;
pub(crate) const ARCSEC_RAD: f64 = PI / 648_000.0;
pub(crate) const WGS84_EQUATORIAL_RADIUS_KM: f64 = 6_378.137;
pub(crate) const WGS84_INVERSE_FLATTENING: f64 = 298.257_223_563;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Observer {
    pub latitude_rad: f64,
    pub longitude_east_rad: f64,
}

const B1875_FROM_ICRS: [[f64; 3]; 3] = [
    [
        0.999_535_872_941_861_2,
        0.027_936_937_767_100_687,
        0.012_147_683_340_830_539,
    ],
    [
        -0.027_936_938_210_164_373,
        0.999_609_673_167_286_8,
        -0.000_169_687_453_075_327_25,
    ],
    [
        -0.012_147_682_321_883_731,
        -0.000_169_760_382_352_497_54,
        0.999_926_199_774_573,
    ],
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frames {
    pub(crate) equator_from_icrs: [[f64; 3]; 3],
    pub(crate) horizontal_from_icrs: [[f64; 3]; 3],
    pub(crate) observer_icrs_km: [f64; 3],
}

impl Frames {
    pub(crate) fn new(utc: Utc, observer: Observer) -> Self {
        let tt = tt_from_utc(utc);
        let nutation = nutation_rad(tt);
        let sidereal_rad = apparent_sidereal_rad(ut1_from_utc(utc), tt, nutation);
        let equator_from_icrs = nutated_from_icrs(tt, nutation);
        let terrestrial_from_icrs = multiply(
            rotation_z(sidereal_rad + observer.longitude_east_rad),
            equator_from_icrs,
        );
        let (sin_latitude, cos_latitude) = observer.latitude_rad.sin_cos();
        let flattening = 1.0 / WGS84_INVERSE_FLATTENING;
        let eccentricity_squared = flattening * (2.0 - flattening);
        let normal_radius_km = WGS84_EQUATORIAL_RADIUS_KM
            / (1.0 - eccentricity_squared * sin_latitude * sin_latitude).sqrt();
        let from_axis_km = normal_radius_km * cos_latitude;
        let above_equator_km = normal_radius_km * (1.0 - eccentricity_squared) * sin_latitude;
        let [outward, east, north] = terrestrial_from_icrs;
        Self {
            equator_from_icrs,
            horizontal_from_icrs: [
                std::array::from_fn(|axis| {
                    cos_latitude * north[axis] - sin_latitude * outward[axis]
                }),
                east.map(|part| -part),
                std::array::from_fn(|axis| {
                    cos_latitude * outward[axis] + sin_latitude * north[axis]
                }),
            ],
            observer_icrs_km: std::array::from_fn(|axis| {
                outward[axis] * from_axis_km + north[axis] * above_equator_km
            }),
        }
    }
}

pub fn horizontal_from_icrs(utc: Utc, observer: Observer) -> [[f64; 3]; 3] {
    Frames::new(utc, observer).horizontal_from_icrs
}

pub fn equator_from_icrs(utc: Utc) -> [[f64; 3]; 3] {
    true_of_date_from_icrs(tt_from_utc(utc))
}

pub(crate) fn true_of_date_from_icrs(tt: Tt) -> [[f64; 3]; 3] {
    nutated_from_icrs(tt, nutation_rad(tt))
}

fn nutated_from_icrs(tt: Tt, (dpsi_rad, deps_rad): (f64, f64)) -> [[f64; 3]; 3] {
    let obliquity_rad = mean_obliquity_rad(tt);
    multiply(
        multiply(
            multiply(rotation_x(-obliquity_rad - deps_rad), rotation_z(-dpsi_rad)),
            rotation_x(obliquity_rad),
        ),
        precession(tt),
    )
}

fn apparent_sidereal_rad(ut1: Ut1, tt: Tt, nutation: (f64, f64)) -> f64 {
    (gmst_rad(ut1, tt) + equation_of_equinoxes_rad(tt, nutation)).rem_euclid(TAU)
}

fn equation_of_equinoxes_rad(tt: Tt, (dpsi_rad, _): (f64, f64)) -> f64 {
    dpsi_rad * mean_obliquity_rad(tt).cos()
}

pub(crate) fn mean_equinox_from_icrs(utc: Utc, equator_from_icrs: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let tt = tt_from_utc(utc);
    let turn_rad = equation_of_equinoxes_rad(tt, nutation_rad(tt));
    multiply(rotation_z(turn_rad), equator_from_icrs)
}

#[cfg(test)]
pub(crate) fn gast_rad(ut1: Ut1, tt: Tt) -> f64 {
    apparent_sidereal_rad(ut1, tt, nutation_rad(tt))
}

pub(crate) fn mean_obliquity_rad(tt: Tt) -> f64 {
    let t = julian_centuries_since_j2000(tt);
    let arcsec = J2000_OBLIQUITY_ARCSEC
        + t * (-46.836_769
            + t * (-0.000_183_1
                + t * (0.002_003_40 + t * (-0.000_000_576 + t * -0.000_000_043_4))));
    arcsec * ARCSEC_RAD
}

pub(crate) fn earth_rotation_angle_rad(ut1: Ut1) -> f64 {
    let days_since_j2000 = (ut1.jd_whole - J2000_JD) + ut1.jd_fraction;
    let fraction_of_day = ut1.jd_whole % 1.0 + ut1.jd_fraction % 1.0;
    (TAU * (fraction_of_day + 0.779_057_273_264_0 + 0.002_737_811_911_354_48 * days_since_j2000))
        .rem_euclid(TAU)
}

pub(crate) fn gmst_rad(ut1: Ut1, tt: Tt) -> f64 {
    let t = julian_centuries_since_j2000(tt);
    let polynomial_arcsec = 0.014_506
        + t * (4_612.156_534
            + t * (1.391_581_7
                + t * (-0.000_000_44 + t * (-0.000_029_956 + t * -0.000_000_036_8))));
    (earth_rotation_angle_rad(ut1) + polynomial_arcsec * ARCSEC_RAD).rem_euclid(TAU)
}

pub(crate) fn julian_centuries_since_j2000(tt: Tt) -> f64 {
    ((tt.jd_whole - J2000_JD) + tt.jd_fraction) / DAYS_PER_JULIAN_CENTURY
}

fn precession(tt: Tt) -> [[f64; 3]; 3] {
    let t = julian_centuries_since_j2000(tt);
    let zeta_arcsec = 2.650_545
        + t * (2_306.083_227
            + t * (0.298_849_9 + t * (0.018_018_28 + t * (-0.000_005_971 + t * -0.000_000_317_3))));
    let z_arcsec = -2.650_545
        + t * (2_306.077_181
            + t * (1.092_734_8 + t * (0.018_268_37 + t * (-0.000_028_596 + t * -0.000_000_290_4))));
    let theta_arcsec = t
        * (2_004.191_903
            + t * (-0.429_493_4
                + t * (-0.041_822_64 + t * (-0.000_007_089 + t * -0.000_000_127_4))));
    multiply(
        multiply(
            rotation_z(-z_arcsec * ARCSEC_RAD),
            rotation_y(theta_arcsec * ARCSEC_RAD),
        ),
        rotation_z(-zeta_arcsec * ARCSEC_RAD),
    )
}

pub(crate) fn rotation_z(angle_rad: f64) -> [[f64; 3]; 3] {
    let (s, c) = angle_rad.sin_cos();
    [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]]
}

pub(crate) fn rotation_x(angle_rad: f64) -> [[f64; 3]; 3] {
    let (s, c) = angle_rad.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]]
}

fn rotation_y(angle_rad: f64) -> [[f64; 3]; 3] {
    let (s, c) = angle_rad.sin_cos();
    [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]]
}

pub(crate) fn j2000_ecliptic_from_icrs(direction: [f64; 3]) -> [f64; 3] {
    rotate(rotation_x(J2000_OBLIQUITY_ARCSEC * ARCSEC_RAD), direction)
}

pub fn b1875_from_icrs(direction: [f64; 3]) -> [f64; 3] {
    rotate(B1875_FROM_ICRS, direction)
}

pub fn rotate(matrix: [[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

pub fn multiply(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
