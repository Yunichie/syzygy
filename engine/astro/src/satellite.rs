use std::f64::consts::{PI, TAU};

use sgp4::{Constants, MinutesSinceEpoch, WGS72, iau_epoch_to_sidereal_time};

use crate::ephemeris::{length, subtract};
use crate::frames::{WGS84_EQUATORIAL_RADIUS_KM, WGS84_INVERSE_FLATTENING, mean_equinox_from_icrs};
use crate::time::MINUTES_PER_DAY;
use crate::{Body, Ephemeris, EphemerisError, Utc, Vantage, cross, dot, rotate};

const MINUTES_PER_YEAR: f64 = 365.25 * MINUTES_PER_DAY;
const J2000_UNIX_MS: i64 = 946_728_000_000;
const SUN_RADIUS_DEG: f64 = 0.2666;
const OBSERVER_KM_PER_S: f64 = 0.47;
const STANDARD_DISTANCE_KM: f64 = 1_000.0;
const LEAST_PHASE_LIGHT: f64 = 1e-4;
const LOWEST_ORBIT_KM: f64 = 100.0;
const MAX_AGE_MINUTES: f64 = 10.0 * MINUTES_PER_DAY;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SatelliteElements {
    pub epoch_unix_us: i64,
    pub mean_motion_turns_per_day: f64,
    pub eccentricity: f64,
    pub inclination_deg: f64,
    pub node_deg: f64,
    pub perigee_deg: f64,
    pub mean_anomaly_deg: f64,
    pub drag_per_earth_radius: f64,
}

#[derive(Clone, Debug)]
pub struct SatelliteOrbit {
    epoch_unix_us: i64,
    model: Constants,
}

impl SatelliteOrbit {
    pub fn new(elements: &SatelliteElements) -> Option<Self> {
        let turns_per_day = elements.mean_motion_turns_per_day;
        if !(turns_per_day > 0.0 && (0.0..1.0).contains(&elements.eccentricity)) {
            return None;
        }
        let orbit = sgp4::Orbit::from_kozai_elements(
            &WGS72,
            elements.inclination_deg.to_radians(),
            elements.node_deg.to_radians(),
            elements.eccentricity,
            elements.perigee_deg.to_radians(),
            elements.mean_anomaly_deg.to_radians(),
            turns_per_day * TAU / MINUTES_PER_DAY,
        )
        .ok()?;
        let epoch_unix_us = elements.epoch_unix_us;
        let years = -Utc::clamped(J2000_UNIX_MS).minutes_since(epoch_unix_us) / MINUTES_PER_YEAR;
        let drag = elements.drag_per_earth_radius;
        let model = Constants::new(WGS72, iau_epoch_to_sidereal_time, years, drag, orbit).ok()?;
        Some(Self {
            epoch_unix_us,
            model,
        })
    }

    pub fn epoch_unix_ms(&self) -> i64 {
        self.epoch_unix_us / 1_000
    }

    fn state(&self, utc: Utc) -> Option<([f64; 3], [f64; 3])> {
        let age_minutes = utc.minutes_since(self.epoch_unix_us);
        if age_minutes.abs() > MAX_AGE_MINUTES {
            return None;
        }
        let state = self.model.propagate(MinutesSinceEpoch(age_minutes)).ok()?;
        (length(state.position) > WGS84_EQUATORIAL_RADIUS_KM + LOWEST_ORBIT_KM)
            .then_some((state.position, state.velocity))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SatelliteView {
    utc: Utc,
    icrs_from_model: [[f64; 3]; 3],
    up: [f64; 3],
    observer_km: [f64; 3],
    sun: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SatellitePlace {
    pub direction: [f64; 3],
    pub altitude_rad: f64,
    pub distance_km: f64,
    pub height_km: f64,
    pub lit: f64,
    pub phase_angle_rad: f64,
    pub most_rad_per_s: f64,
}

impl SatelliteView {
    pub fn new(ephemeris: &Ephemeris, vantage: &Vantage) -> Result<Self, EphemerisError> {
        let model_from_icrs = mean_equinox_from_icrs(vantage.utc, vantage.equator_from_icrs);
        let [_, _, up] = vantage.horizontal_from_icrs;
        Ok(Self {
            utc: vantage.utc,
            icrs_from_model: std::array::from_fn(|row| model_from_icrs.map(|axis| axis[row])),
            up,
            observer_km: vantage.observer_icrs_km,
            sun: ephemeris.apparent_at(Body::Sun, vantage)?.direction,
        })
    }

    pub fn place(&self, orbit: &SatelliteOrbit) -> Option<SatellitePlace> {
        let (model_km, km_per_s) = orbit.state(self.utc)?;
        let position_km = rotate(self.icrs_from_model, model_km);
        let from_observer_km = subtract(position_km, self.observer_km);
        let distance_km = length(from_observer_km);
        let direction = from_observer_km.map(|axis| axis / distance_km);
        let from_centre_km = length(model_km);
        let sin_latitude = model_km[2] / from_centre_km;
        let flattened = 1.0 - sin_latitude * sin_latitude / WGS84_INVERSE_FLATTENING;
        let towards_observer = direction.map(|axis| -axis);
        Some(SatellitePlace {
            direction,
            altitude_rad: dot(self.up, direction).clamp(-1.0, 1.0).asin(),
            distance_km,
            height_km: from_centre_km - WGS84_EQUATORIAL_RADIUS_KM * flattened,
            lit: lit(position_km, self.sun),
            phase_angle_rad: length(cross(self.sun, towards_observer))
                .atan2(dot(self.sun, towards_observer)),
            most_rad_per_s: (length(km_per_s) + OBSERVER_KM_PER_S) / distance_km,
        })
    }
}

impl SatellitePlace {
    pub fn magnitude(&self, standard_mag: f64) -> Option<f64> {
        let (sin, cos) = self.phase_angle_rad.sin_cos();
        let phase_light = ((PI - self.phase_angle_rad) * cos + sin).max(LEAST_PHASE_LIGHT);
        (self.lit > 0.0).then(|| {
            standard_mag + 5.0 * (self.distance_km / STANDARD_DISTANCE_KM).log10()
                - 2.5 * (phase_light * self.lit).log10()
        })
    }
}

fn lit(position_km: [f64; 3], sun: [f64; 3]) -> f64 {
    let towards_sun_km = dot(position_km, sun);
    if towards_sun_km >= 0.0 {
        return 1.0;
    }
    let from_axis_km = length(cross(position_km, sun));
    let half_km = -towards_sun_km * SUN_RADIUS_DEG.to_radians().tan();
    let above_shadow_km = from_axis_km - (WGS84_EQUATORIAL_RADIUS_KM - half_km);
    (above_shadow_km / (2.0 * half_km)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AU_KM, ChebyshevSeries, Observer, horizontal_from_icrs};
    use std::f64::consts::FRAC_PI_2;
    use std::sync::Arc;

    const ROUND: SatelliteElements = SatelliteElements {
        epoch_unix_us: 1_796_731_200_000_000,
        mean_motion_turns_per_day: 15.5,
        eccentricity: 0.0005,
        inclination_deg: 51.64,
        node_deg: 267.0,
        perigee_deg: 90.0,
        mean_anomaly_deg: 207.0,
        drag_per_earth_radius: 1e-4,
    };

    struct Row {
        elements: SatelliteElements,
        unix_ms: i64,
        observer: Observer,
        position_km: [f64; 3],
        sun: [f64; 3],
        altitude_deg: f64,
        azimuth_deg: f64,
        distance_km: f64,
        height_km: f64,
        is_sunlit: bool,
        phase_deg: f64,
    }

    fn rows() -> Vec<Row> {
        let read = |line: &str| {
            let cells: Vec<&str> = line.split(',').collect();
            let value = |at: usize| cells[at].parse::<f64>().unwrap();
            let vector = |at: usize| [value(at), value(at + 1), value(at + 2)];
            Row {
                elements: SatelliteElements {
                    epoch_unix_us: cells[1].parse().unwrap(),
                    mean_motion_turns_per_day: value(2),
                    eccentricity: value(3),
                    inclination_deg: value(4),
                    node_deg: value(5),
                    perigee_deg: value(6),
                    mean_anomaly_deg: value(7),
                    drag_per_earth_radius: value(8),
                },
                unix_ms: cells[9].parse().unwrap(),
                observer: Observer {
                    latitude_rad: value(10).to_radians(),
                    longitude_east_rad: value(11).to_radians(),
                },
                position_km: vector(12),
                sun: vector(15),
                altitude_deg: value(18),
                azimuth_deg: value(19),
                distance_km: value(20),
                height_km: value(21),
                is_sunlit: cells[22] == "1",
                phase_deg: value(23),
            }
        };
        let rows = include_str!("../tests/data/satellites.csv").lines();
        let rows: Vec<Row> = rows.skip(1).map(read).collect();
        assert_eq!(rows.len(), 140);
        rows
    }

    fn sky_with_sun(sun: [f64; 3]) -> Ephemeris {
        let series = [10, 1, 2, 4, 5, 6, 7, 8, 3, 301].map(|naif_id| ChebyshevSeries {
            naif_id,
            start_jd: 2_415_020.0,
            interval_days: 100_000.0,
            degree: 0,
            coefficients: Arc::new(if naif_id == 10 {
                sun.map(|axis| axis * AU_KM).to_vec()
            } else {
                vec![0.0; 3]
            }),
        });
        Ephemeris::new(81.3, series.into()).unwrap()
    }

    fn view(row: &Row, unix_ms: i64) -> SatelliteView {
        let ephemeris = sky_with_sun(row.sun);
        let utc = Utc::from_unix_ms(unix_ms).unwrap();
        SatelliteView::new(&ephemeris, &ephemeris.vantage(utc, row.observer)).unwrap()
    }

    #[test]
    fn orbits_match_the_reference_propagator() {
        for row in rows() {
            let orbit = SatelliteOrbit::new(&row.elements).unwrap();
            let (position_km, _) = orbit.state(Utc::clamped(row.unix_ms)).unwrap();
            let apart_km = subtract(position_km, row.position_km).map(f64::abs);
            assert!(apart_km.iter().all(|&axis| axis < 0.001), "{apart_km:?}");
        }
    }

    #[test]
    fn a_fallen_satellite_has_no_position() {
        let falling = SatelliteOrbit::new(&SatelliteElements {
            mean_motion_turns_per_day: 16.4,
            drag_per_earth_radius: 0.005,
            ..ROUND
        });
        let falling = falling.unwrap();
        let after = |minutes: i64| {
            let state = falling.state(Utc::clamped(falling.epoch_unix_ms() + minutes * 60_000));
            state.map(|(position_km, _)| length(position_km))
        };
        assert!(after(0).is_some());
        assert!(after(14_000).is_none());
        assert!((0..14_400).filter_map(after).all(|km| km > 6_478.0));
    }

    #[test]
    fn old_orbits_have_no_position() {
        let orbit = SatelliteOrbit::new(&ROUND).unwrap();
        let after = |seconds: i64| {
            let utc = Utc::clamped(orbit.epoch_unix_ms() + seconds * 1_000);
            orbit.state(utc).is_some()
        };
        for limit in [864_000, -864_000_i64] {
            assert!(after(limit - limit.signum()));
            assert!(!after(limit + limit.signum()));
        }
    }

    #[test]
    fn impossible_elements_have_no_orbit() {
        assert!(SatelliteOrbit::new(&ROUND).is_some());
        for eccentricity in [1.0, -0.1, f64::NAN] {
            let elements = SatelliteElements {
                eccentricity,
                ..ROUND
            };
            assert!(SatelliteOrbit::new(&elements).is_none(), "{eccentricity}");
        }
        for mean_motion_turns_per_day in [0.0, -1.0, f64::NAN] {
            let elements = SatelliteElements {
                mean_motion_turns_per_day,
                ..ROUND
            };
            assert!(SatelliteOrbit::new(&elements).is_none());
        }
    }

    #[test]
    fn satellites_match_skyfield() {
        for row in rows() {
            let orbit = SatelliteOrbit::new(&row.elements).unwrap();
            let utc = Utc::from_unix_ms(row.unix_ms).unwrap();
            let place = view(&row, row.unix_ms).place(&orbit).unwrap();
            let horizontal = horizontal_from_icrs(utc, row.observer);
            let [north, west, up] = rotate(horizontal, place.direction);
            let azimuth_deg = (-west).atan2(north).to_degrees().rem_euclid(360.0);
            let turned_deg = (azimuth_deg - row.azimuth_deg + 180.0).rem_euclid(360.0) - 180.0;
            let altitude_deg = place.altitude_rad.to_degrees();
            assert!((up.asin().to_degrees() - altitude_deg).abs() < 1e-9);
            assert!((altitude_deg - row.altitude_deg).abs() < 0.001);
            assert!((turned_deg * place.altitude_rad.cos()).abs() < 0.001);
            assert!((place.distance_km - row.distance_km).abs() < 0.1);
            assert!((place.height_km - row.height_km).abs() < 1.0);
            assert_eq!(place.lit >= 0.5, row.is_sunlit);
            assert!((place.phase_angle_rad.to_degrees() - row.phase_deg).abs() < 0.02);
        }
    }

    #[test]
    fn the_speed_bound_holds() {
        for row in rows() {
            let orbit = SatelliteOrbit::new(&row.elements).unwrap();
            let place = view(&row, row.unix_ms).place(&orbit).unwrap();
            let later = view(&row, row.unix_ms + 1_000).place(&orbit).unwrap();
            let observed = [(&place, row.unix_ms), (&later, row.unix_ms + 1_000)];
            let [now, then] = observed.map(|(place, unix_ms)| {
                let utc = Utc::from_unix_ms(unix_ms).unwrap();
                rotate(horizontal_from_icrs(utc, row.observer), place.direction)
            });
            let moved_rad = length(subtract(now, then));
            assert!(moved_rad <= place.most_rad_per_s * 1.01, "{moved_rad}");
        }
    }

    const PLACE: SatellitePlace = SatellitePlace {
        direction: [0.0, 0.0, 1.0],
        altitude_rad: FRAC_PI_2,
        distance_km: 1_000.0,
        height_km: 1_000.0,
        lit: 1.0,
        phase_angle_rad: FRAC_PI_2,
        most_rad_per_s: 0.0,
    };

    #[test]
    fn brightness_at_the_standard_distance_is_the_standard() {
        for (place, expected) in [
            (PLACE, 4.0),
            (
                SatellitePlace {
                    distance_km: 500.0,
                    ..PLACE
                },
                2.495,
            ),
            (
                SatellitePlace {
                    phase_angle_rad: 0.0,
                    ..PLACE
                },
                2.757,
            ),
            (SatellitePlace { lit: 0.1, ..PLACE }, 6.5),
        ] {
            let magnitude = place.magnitude(4.0).unwrap();
            assert!((magnitude - expected).abs() < 0.001, "{magnitude}");
        }
    }

    #[test]
    fn brightness_is_always_finite() {
        let against_the_sun = SatellitePlace {
            phase_angle_rad: PI,
            ..PLACE
        };
        assert!(against_the_sun.magnitude(4.0).unwrap().is_finite());
        assert_eq!(SatellitePlace { lit: 0.0, ..PLACE }.magnitude(4.0), None);
    }

    #[test]
    fn sunlight_fades_across_the_shadow_edge() {
        let sun = [1.0, 0.0, 0.0];
        for (behind_km, from_axis_km, expected) in [
            (1_000.0, 6_383.0, 1.0),
            (1_000.0, 6_378.137, 0.5),
            (1_000.0, 6_373.0, 0.0),
            (-1_000.0, 0.0, 1.0),
            (0.0, 6_500.0, 1.0),
        ] {
            let lit = lit([-behind_km, 0.0, from_axis_km], sun);
            assert!((lit - expected).abs() < 1e-6, "{lit} {expected}");
        }
    }
}
