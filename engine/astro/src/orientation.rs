use crate::ephemeris::{AU_KM, Body, SECONDS_PER_DAY, SPEED_OF_LIGHT_KM_PER_S};
use crate::frames::{
    DAYS_PER_JULIAN_CENTURY, julian_centuries_since_j2000, multiply, rotation_x, rotation_z,
};
use crate::time::{Utc, tt_from_utc};

const MOON_TERMS: [([f64; 2], [f64; 3]); 13] = [
    ([125.045, -1_935.536_452_5], [-3.8787, 1.5419, 3.5610]),
    ([250.089, -3_871.072_905], [-0.1204, 0.0239, 0.1208]),
    ([260.008, 475_263.332_872_5], [0.0700, -0.0278, -0.0642]),
    ([176.625, 487_269.629_985], [-0.0172, 0.0068, 0.0158]),
    ([357.529, 35_999.050_957_5], [0.0, 0.0, 0.0252]),
    ([311.589, 964_468.499_31], [0.0072, -0.0029, -0.0066]),
    ([134.963, 477_198.869_325], [0.0, 0.0009, -0.0047]),
    ([276.617, 12_006.300_765], [0.0, 0.0, -0.0046]),
    ([34.226, 63_863.513_242_5], [0.0, 0.0, 0.0028]),
    ([15.134, -5_806.609_357_5], [-0.0052, 0.0008, 0.0052]),
    ([119.743, 131.840_64], [0.0, 0.0, 0.0040]),
    ([239.961, 6_003.150_382_5], [0.0, 0.0, 0.0019]),
    ([25.053, 473_327.796_42], [0.0043, -0.0009, -0.0044]),
];

pub fn radii_km(body: Body) -> [f64; 2] {
    match body {
        Body::Sun => [695_700.0, 695_700.0],
        Body::Mercury => [2_440.53, 2_438.26],
        Body::Venus => [6_051.8, 6_051.8],
        Body::Mars => [3_396.19, 3_376.20],
        Body::Jupiter => [71_492.0, 66_854.0],
        Body::Saturn => [60_268.0, 54_364.0],
        Body::Uranus => [25_559.0, 24_973.0],
        Body::Neptune => [24_764.0, 24_341.0],
        Body::Moon => [1_737.4, 1_737.4],
    }
}

pub fn radius_rad(body: Body, distance_au: f64) -> f64 {
    (radii_km(body)[0] / (distance_au * AU_KM)).asin()
}

pub fn body_from_icrs(body: Body, utc: Utc, distance_au: f64) -> [[f64; 3]; 3] {
    let light_time_days = distance_au * AU_KM / SPEED_OF_LIGHT_KM_PER_S / SECONDS_PER_DAY;
    let d =
        julian_centuries_since_j2000(tt_from_utc(utc)) * DAYS_PER_JULIAN_CENTURY - light_time_days;
    let t = d / DAYS_PER_JULIAN_CENTURY;
    let [ra_deg, dec_deg, meridian_deg] = match body {
        Body::Sun => [286.13, 63.87, 84.176 + 14.1844 * d],
        Body::Mercury => [
            281.0103 - 0.0328 * t,
            61.4155 - 0.0049 * t,
            329.5988 + 6.138_510_8 * d,
        ],
        Body::Venus => [272.76, 67.16, 160.20 - 1.481_368_8 * d],
        Body::Mars => [
            317.681_43 - 0.1061 * t,
            52.8865 - 0.0609 * t,
            176.630 + 350.891_982_26 * d,
        ],
        Body::Jupiter => [
            268.056_595 - 0.006_499 * t,
            64.495_303 + 0.002_413 * t,
            284.95 + 870.536 * d,
        ],
        Body::Saturn => [
            40.589 - 0.036 * t,
            83.537 - 0.004 * t,
            38.90 + 810.793_902_4 * d,
        ],
        Body::Uranus => [257.311, -15.175, 203.81 - 501.160_092_8 * d],
        Body::Neptune => {
            let (sin_n, cos_n) = (357.85 + 52.316 * t).to_radians().sin_cos();
            [
                299.36 + 0.70 * sin_n,
                43.46 - 0.51 * cos_n,
                249.978 + 541.139_775_7 * d - 0.48 * sin_n,
            ]
        }
        Body::Moon => MOON_TERMS.iter().fold(
            [
                269.9949 + 0.0031 * t,
                66.5392 + 0.0130 * t,
                38.3213 + 13.176_358_15 * d - 1.4e-12 * d * d,
            ],
            |[ra, dec, meridian], &([start, rate], [in_ra, in_dec, in_meridian])| {
                let (sin, cos) = (start + rate * t).to_radians().sin_cos();
                [
                    ra + in_ra * sin,
                    dec + in_dec * cos,
                    meridian + in_meridian * sin,
                ]
            },
        ),
    };
    multiply(
        rotation_z(meridian_deg.to_radians()),
        multiply(
            rotation_x((90.0 - dec_deg).to_radians()),
            rotation_z((90.0 + ra_deg).to_radians()),
        ),
    )
}
