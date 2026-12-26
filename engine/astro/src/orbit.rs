use std::f64::consts::{PI, TAU};

use crate::ephemeris::{AU_KM, SECONDS_PER_DAY};

pub(crate) const SUN_GM_KM3_PER_S2: f64 = 132_712_440_041.279_42;
pub(crate) const SUN_GM_AU3_PER_DAY2: f64 =
    SUN_GM_KM3_PER_S2 * SECONDS_PER_DAY * SECONDS_PER_DAY / (AU_KM * AU_KM * AU_KM);
const MAX_ROUNDS: usize = 50;
const SETTLED_RAD: f64 = 1e-13;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub epoch_jd: f64,
    pub a_au: f64,
    pub h: f64,
    pub k: f64,
    pub p: f64,
    pub q: f64,
    pub mean_longitude_rad: f64,
}

impl Orbit {
    pub fn position_au(&self, tdb_jd: f64) -> Option<[f64; 3]> {
        let Self {
            a_au, h, k, p, q, ..
        } = *self;
        let e = h.hypot(k);
        if !(a_au > 0.0 && e < 1.0) {
            return None;
        }
        let perihelion_rad = h.atan2(k);
        let days = tdb_jd - self.epoch_jd;
        let mean_rad = self.mean_longitude_rad - perihelion_rad
            + (SUN_GM_AU3_PER_DAY2 / (a_au * a_au * a_au)).sqrt() * days;
        let anomaly_rad = eccentric_anomaly_rad(e, mean_rad);
        let (sin_e, cos_e) = anomaly_rad.sin_cos();
        let (sin_w, cos_w) = perihelion_rad.sin_cos();
        let along_au = a_au * (cos_e - e);
        let across_au = a_au * (1.0 - e * e).sqrt() * sin_e;
        let x_au = along_au * cos_w - across_au * sin_w;
        let y_au = along_au * sin_w + across_au * cos_w;
        let scale = 1.0 + p * p + q * q;
        let position = [
            (x_au * (1.0 - p * p + q * q) + y_au * 2.0 * p * q) / scale,
            (x_au * 2.0 * p * q + y_au * (1.0 + p * p - q * q)) / scale,
            2.0 * (y_au * q - x_au * p) / scale,
        ];
        position
            .iter()
            .all(|axis| axis.is_finite())
            .then_some(position)
    }
}

pub(crate) fn eccentric_anomaly_rad(e: f64, mean_rad: f64) -> f64 {
    let mean_rad = (mean_rad + PI).rem_euclid(TAU) - PI;
    let from_perihelion_rad = mean_rad.abs();
    let mut anomaly_rad = PI
        .min(from_perihelion_rad / (1.0 - e))
        .min(from_perihelion_rad + e);
    for _ in 0..MAX_ROUNDS {
        let (sin, cos) = anomaly_rad.sin_cos();
        let change_rad = (anomaly_rad - e * sin - from_perihelion_rad) / (1.0 - e * cos);
        anomaly_rad -= change_rad;
        if change_rad.abs() < SETTLED_RAD {
            break;
        }
    }
    anomaly_rad.copysign(mean_rad)
}
