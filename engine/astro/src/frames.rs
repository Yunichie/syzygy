use std::f64::consts::{PI, TAU};

use crate::time::{Tt, Ut1, Utc, tt_from_utc, ut1_from_utc};

const J2000_JD: f64 = 2_451_545.0;
const DAYS_PER_JULIAN_CENTURY: f64 = 36_525.0;
const ARCSEC_RAD: f64 = PI / 648_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Observer {
    pub latitude_rad: f64,
    pub longitude_east_rad: f64,
}

pub fn horizontal_from_icrs(utc: Utc, observer: Observer) -> [[f64; 3]; 3] {
    let tt = tt_from_utc(utc);
    let earth = rotation_z(gmst_rad(ut1_from_utc(utc), tt) + observer.longitude_east_rad);
    multiply(
        multiply(horizon(observer.latitude_rad), earth),
        precession(tt),
    )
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

fn julian_centuries_since_j2000(tt: Tt) -> f64 {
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

fn horizon(latitude_rad: f64) -> [[f64; 3]; 3] {
    let (s, c) = latitude_rad.sin_cos();
    [[-s, 0.0, c], [0.0, -1.0, 0.0], [c, 0.0, s]]
}

fn rotation_z(angle_rad: f64) -> [[f64; 3]; 3] {
    let (s, c) = angle_rad.sin_cos();
    [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]]
}

fn rotation_y(angle_rad: f64) -> [[f64; 3]; 3] {
    let (s, c) = angle_rad.sin_cos();
    [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]]
}

fn multiply(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
