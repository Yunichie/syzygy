#![forbid(unsafe_code)]

mod atmosphere;
mod ephemeris;
mod frames;
mod magnitude;
mod nutation;
mod orbit;
mod orientation;
mod perturbation;
mod satellite;
mod time;

pub use atmosphere::{
    DAY_SKY_MAG, NIGHT_SKY_MAG, extinction_mag, most_extinction_mag, naked_eye_limit,
    refraction_rad, sky_brightness,
};
pub use ephemeris::{
    AU_KM, Apparent, Body, CatalogueStar, ChebyshevSeries, Coefficients, Ephemeris, EphemerisError,
    StarVectors, Vantage, cross, dot, julian_years_since, moved_direction, separation_rad,
};
pub use frames::{
    Observer, b1875_from_icrs, equator_from_icrs, horizontal_from_icrs, multiply, rotate,
};
pub use magnitude::{asteroid_magnitude, magnitude};
pub use orbit::Orbit;
pub use orientation::{body_from_icrs, radii_km, radius_rad};
pub use perturbation::{ORBIT_YEAR_DAYS, OrbitWalk, PlanetPull};
pub use satellite::{SatelliteElements, SatelliteOrbit, SatellitePlace, SatelliteView};
pub use time::{Utc, tdb_jd};

#[cfg(test)]
mod tests {
    use super::atmosphere::airmass;
    use super::frames::{earth_rotation_angle_rad, gast_rad, gmst_rad, true_of_date_from_icrs};
    use super::nutation::nutation_rad;
    use super::time::{Tt, Ut1, tt_from_utc, ut1_from_utc};
    use super::*;
    use std::sync::Arc;

    const ARCSEC_RAD: f64 = std::f64::consts::PI / 648_000.0;
    const GREENWICH: Observer = Observer {
        latitude_rad: 51.4769_f64.to_radians(),
        longitude_east_rad: (-0.0005_f64).to_radians(),
    };

    fn unit_vector(longitude_rad: f64, latitude_rad: f64) -> [f64; 3] {
        [
            latitude_rad.cos() * longitude_rad.cos(),
            latitude_rad.cos() * longitude_rad.sin(),
            latitude_rad.sin(),
        ]
    }

    fn angle_between_rad(a: [f64; 3], b: [f64; 3]) -> f64 {
        let cross = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        (cross[0].hypot(cross[1]).hypot(cross[2])).atan2(dot)
    }

    fn utc(unix_ms: i64) -> Utc {
        Utc::from_unix_ms(unix_ms).unwrap()
    }

    fn tt_minus_utc_s(unix_ms: i64) -> f64 {
        let ut1 = ut1_from_utc(utc(unix_ms));
        let tt = tt_from_utc(utc(unix_ms));
        ((tt.jd_whole - ut1.jd_whole) + (tt.jd_fraction - ut1.jd_fraction)) * 86_400.0
    }

    #[test]
    fn tt_minus_utc_follows_leap_seconds() {
        for (unix_ms, expected_s) in [
            (63_072_000_000, 42.184),
            (928_195_200_000, 64.184),
            (1_483_228_799_000, 68.184),
            (1_483_228_800_000, 69.184),
            (3_786_912_000_000, 69.184),
        ] {
            assert!((tt_minus_utc_s(unix_ms) - expected_s).abs() < 1e-3);
        }
    }

    #[test]
    fn delta_t_matches_historical_values() {
        for (unix_ms, expected_s) in [
            (-2_208_988_800_000, -2.7),
            (-1_893_456_000_000, 10.4),
            (-1_577_923_200_000, 21.2),
            (-1_262_304_000_000, 24.0),
            (-946_771_200_000, 24.3),
            (-631_152_000_000, 29.1),
            (-315_619_200_000, 33.2),
            (0, 40.2),
        ] {
            assert!((tt_minus_utc_s(unix_ms) - expected_s).abs() < 0.5);
        }
    }

    #[test]
    fn tt_jumps_less_than_a_tenth_second_at_1972() {
        let jump_s = tt_minus_utc_s(63_072_000_000) - tt_minus_utc_s(63_071_999_999);
        assert!(jump_s.abs() < 0.1);
    }

    #[test]
    fn era_matches_sofa() {
        let ut1 = Ut1 {
            jd_whole: 2_400_000.5,
            jd_fraction: 54_388.0,
        };
        assert!((earth_rotation_angle_rad(ut1) - 0.402_283_724_002_815_8).abs() < 1e-12);
    }

    #[test]
    fn gmst_matches_sofa() {
        let ut1 = Ut1 {
            jd_whole: 2_400_000.5,
            jd_fraction: 53_736.0,
        };
        let tt = Tt {
            jd_whole: 2_400_000.5,
            jd_fraction: 53_736.0,
        };
        assert!((gmst_rad(ut1, tt) - 1.754_174_971_870_091).abs() < 1e-12);
    }

    #[test]
    fn unix_ms_converts_to_julian_date() {
        for (unix_ms, expected_jd) in [
            (0, 2_440_587.5),
            (946_728_000_000, 2_451_545.0),
            (-1, 2_440_587.5 - 1.0 / 86_400_000.0),
        ] {
            let ut1 = ut1_from_utc(utc(unix_ms));
            assert!((ut1.jd_whole + ut1.jd_fraction - expected_jd).abs() < 1e-12);
        }
    }

    #[test]
    fn from_unix_ms_rejects_years_outside_1900_to_2100() {
        for unix_ms in [i64::MAX, i64::MIN, 4_133_980_800_000] {
            assert_eq!(Utc::from_unix_ms(unix_ms), None);
        }
    }

    #[test]
    fn matches_astropy_reference() {
        let mut largest = (0.0, "");
        for line in include_str!("../tests/data/horizontal.csv").lines().skip(1) {
            let cells: Vec<&str> = line.split(',').collect();
            let unix_ms: i64 = cells[0].parse().unwrap();
            let [lat_deg, lon_east_deg, ra_deg, dec_deg, alt_deg, az_deg]: [f64; 6] =
                std::array::from_fn(|index| cells[index + 1].parse().unwrap());
            let observer = Observer {
                latitude_rad: lat_deg.to_radians(),
                longitude_east_rad: lon_east_deg.to_radians(),
            };
            let computed = rotate(
                horizontal_from_icrs(utc(unix_ms), observer),
                unit_vector(ra_deg.to_radians(), dec_deg.to_radians()),
            );
            let expected = unit_vector(-az_deg.to_radians(), alt_deg.to_radians());
            let difference_arcsec = angle_between_rad(computed, expected) / ARCSEC_RAD;
            if difference_arcsec > largest.0 {
                largest = (difference_arcsec, line);
            }
        }
        assert!(largest.0 < 60.0, "{}″ at {}", largest.0, largest.1);
    }

    #[test]
    fn celestial_pole_is_due_north_at_the_latitude() {
        let [north, west, zenith] = rotate(
            horizontal_from_icrs(utc(1_796_760_000_000), GREENWICH),
            [0.0, 0.0, 1.0],
        );
        assert!((zenith.asin().to_degrees() - 51.4769).abs() < 0.5);
        assert!((-west).atan2(north).to_degrees().abs() < 0.5);
    }

    #[test]
    fn unix_epoch_and_far_dates_give_proper_rotations() {
        for unix_ms in [0, -2_208_988_800_000, 4_133_894_400_000] {
            assert_rotation(horizontal_from_icrs(utc(unix_ms), GREENWICH));
        }
    }

    fn assert_rotation(m: [[f64; 3]; 3]) {
        assert!(m.iter().flatten().all(|entry| entry.is_finite()));
        for i in 0..3 {
            for j in 0..3 {
                let product: f64 = (0..3).map(|k| m[i][k] * m[j][k]).sum();
                let identity = if i == j { 1.0 } else { 0.0 };
                assert!((product - identity).abs() < 1e-12);
            }
        }
        let determinant = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        assert!((determinant - 1.0).abs() < 1e-12);
    }

    fn csv_rows<const N: usize>(text: &str) -> Vec<[f64; N]> {
        text.lines()
            .skip(1)
            .map(|line| {
                let cells: Vec<f64> = line.split(',').map(|cell| cell.parse().unwrap()).collect();
                std::array::from_fn(|index| cells[index])
            })
            .collect()
    }

    fn tt(jd: f64) -> Tt {
        Tt {
            jd_whole: jd,
            jd_fraction: 0.0,
        }
    }

    #[test]
    fn b1875_matches_erfa() {
        let rows = csv_rows::<5>(include_str!("../tests/data/b1875.csv"));
        assert_eq!(rows.len(), 8);
        for [ra_deg, dec_deg, x, y, z] in rows {
            let (sin_ra, cos_ra) = ra_deg.to_radians().sin_cos();
            let (sin_dec, cos_dec) = dec_deg.to_radians().sin_cos();
            let direction = b1875_from_icrs([cos_dec * cos_ra, cos_dec * sin_ra, sin_dec]);
            for (computed, expected) in direction.into_iter().zip([x, y, z]) {
                assert!(
                    (computed - expected).abs() < 0.05 * ARCSEC_RAD,
                    "{ra_deg} {dec_deg}"
                );
            }
        }
    }

    #[test]
    fn nutation_matches_erfa() {
        let rows = csv_rows::<3>(include_str!("../tests/data/nutation.csv"));
        assert_eq!(rows.len(), 21);
        for [tt_jd, dpsi_rad, deps_rad] in rows {
            let (computed_dpsi_rad, computed_deps_rad) = nutation_rad(tt(tt_jd));
            assert!(
                (computed_dpsi_rad - dpsi_rad).abs() < 0.005 * ARCSEC_RAD,
                "{tt_jd}"
            );
            assert!(
                (computed_deps_rad - deps_rad).abs() < 0.005 * ARCSEC_RAD,
                "{tt_jd}"
            );
        }
    }

    #[test]
    fn gast_matches_erfa() {
        let rows = csv_rows::<3>(include_str!("../tests/data/gast.csv"));
        assert_eq!(rows.len(), 21);
        for [ut1_jd, tt_jd, expected_rad] in rows {
            let ut1 = Ut1 {
                jd_whole: ut1_jd,
                jd_fraction: 0.0,
            };
            let difference_rad = (gast_rad(ut1, tt(tt_jd)) - expected_rad + std::f64::consts::PI)
                .rem_euclid(std::f64::consts::TAU)
                - std::f64::consts::PI;
            assert!(difference_rad.abs() < 0.005 * ARCSEC_RAD, "{tt_jd}");
        }
    }

    #[test]
    fn true_of_date_is_a_rotation() {
        for [tt_jd, ..] in csv_rows::<3>(include_str!("../tests/data/nutation.csv")) {
            assert_rotation(true_of_date_from_icrs(tt(tt_jd)));
        }
    }

    fn case_series(case: usize) -> (f64, Vec<ChebyshevSeries>) {
        let mut ratio = 0.0;
        let mut series = Vec::new();
        for line in include_str!("../tests/data/ephemeris-series.csv")
            .lines()
            .skip(1)
        {
            let cells: Vec<&str> = line.split(',').collect();
            if cells[0].parse::<usize>().unwrap() != case {
                continue;
            }
            ratio = cells[1].parse().unwrap();
            series.push(ChebyshevSeries {
                naif_id: cells[2].parse().unwrap(),
                start_jd: cells[3].parse().unwrap(),
                interval_days: cells[4].parse().unwrap(),
                degree: cells[5].parse().unwrap(),
                coefficients: Arc::new(
                    cells[6]
                        .split(' ')
                        .map(|value| value.parse().unwrap())
                        .collect::<Vec<f64>>(),
                ),
            });
        }
        (ratio, series)
    }

    fn case_ephemeris(case: usize) -> Ephemeris {
        let (ratio, series) = case_series(case);
        Ephemeris::new(ratio, series).unwrap()
    }

    fn body_named(name: &str) -> Body {
        let index = [
            "sun", "mercury", "venus", "mars", "jupiter", "saturn", "uranus", "neptune", "moon",
        ]
        .iter()
        .position(|candidate| *candidate == name)
        .unwrap();
        Body::ALL[index]
    }

    #[test]
    fn chebyshev_series_reproduces_a_cubic() {
        let series = ChebyshevSeries {
            naif_id: 10,
            start_jd: 100.0,
            interval_days: 4.0,
            degree: 3,
            coefficients: Arc::new([0.0, 2.0, 0.0, 1.0].repeat(3)),
        };
        for step in -3..=3 {
            let x = f64::from(step) / 3.0;
            let (position_km, velocity_km_per_day) =
                series.position_velocity(100.0 + (x + 1.0) * 2.0).unwrap();
            for axis in 0..3 {
                assert!((position_km[axis] - (4.0 * x * x * x - x)).abs() < 1e-12);
                assert!((velocity_km_per_day[axis] - (12.0 * x * x - 1.0) * 0.5).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn asteroids_match_horizons_from_jakarta() {
        const JAKARTA: Observer = Observer {
            latitude_rad: (-6.2088_f64).to_radians(),
            longitude_east_rad: 106.8456_f64.to_radians(),
        };
        let mut rows = 0;
        for line in include_str!("../tests/data/apparent-orbits.csv")
            .lines()
            .skip(1)
        {
            let cells: Vec<&str> = line.splitn(3, ',').collect();
            let unix_ms: i64 = cells[1].parse().unwrap();
            let mut values = cells[2].split(',').map(|cell| cell.parse::<f64>().unwrap());
            let mut next = || values.next().unwrap();
            let (number, h_mag, g) = (next(), next(), next());
            let orbit = Orbit {
                epoch_jd: next(),
                a_au: next(),
                h: next(),
                k: next(),
                p: next(),
                q: next(),
                mean_longitude_rad: next(),
            };
            let expected = unit_vector(next().to_radians(), next().to_radians());
            let (v_mag, distance_au) = (next(), next());
            let apparent = case_ephemeris(cells[0].parse().unwrap())
                .apparent_orbit(&orbit, utc(unix_ms), JAKARTA)
                .unwrap();
            let of_date = rotate(
                true_of_date_from_icrs(tt_from_utc(utc(unix_ms))),
                apparent.direction,
            );
            let apart_arcsec = angle_between_rad(of_date, expected) / ARCSEC_RAD;
            let fainter_mag = asteroid_magnitude(h_mag, g, &apparent) - v_mag;
            assert!(apart_arcsec < 10.0, "{number}: {apart_arcsec}");
            assert!(fainter_mag.abs() < 0.05, "{number}: {fainter_mag}");
            assert!((apparent.distance_au / distance_au - 1.0).abs() < 1e-3);
            rows += 1;
        }
        assert_eq!(rows, 14);
    }

    #[test]
    fn orbits_match_the_pipeline() {
        let orbit = |a_au, h, k, p, q, mean_longitude_rad| Orbit {
            epoch_jd: 2_451_727.125,
            a_au,
            h,
            k,
            p,
            q,
            mean_longitude_rad,
        };
        let round = orbit(2.77, 0.03, 0.07, 0.05, 0.2, 1.0);
        let long = orbit(1.08, 0.7, -0.44, 0.1, -0.17, 5.0);
        for (orbit, days, expected) in [
            (
                round,
                -182.0,
                [2.443_513_092_337, 0.760_587_025_293, 0.062_541_515_283],
            ),
            (
                round,
                1000.0,
                [-0.386_761_710_095, -2.631_294_083_552, -1.058_842_258_393],
            ),
            (
                long,
                -182.0,
                [-0.248_797_809_938, -0.030_627_971_516, 0.062_608_544_691],
            ),
            (
                long,
                1000.0,
                [0.927_618_519_671, -0.360_650_468_646, -0.065_448_490_890],
            ),
        ] {
            let position = orbit.position_au(orbit.epoch_jd + days).unwrap();
            for (value, expected) in position.iter().zip(expected) {
                assert!((value - expected).abs() < 1e-9, "{position:?} {expected}");
            }
        }
    }

    #[test]
    fn long_orbits_converge_and_bad_ones_have_no_position() {
        let orbit = Orbit {
            epoch_jd: 0.0,
            a_au: 2.5,
            h: 0.97,
            k: 0.0,
            p: 0.0,
            q: 0.0,
            mean_longitude_rad: std::f64::consts::FRAC_PI_2,
        };
        let [x, y, _] = orbit.position_au(0.0).unwrap();
        assert!(x.abs() < 1e-12 && (y - 0.075).abs() < 1e-12);
        let mut last_au = 0.0;
        for day in 0..=722 {
            let position = orbit.position_au(f64::from(day)).unwrap();
            let distance_au = dot(position, position).sqrt();
            assert!(distance_au > last_au && distance_au < 4.925_01, "{day}");
            last_au = distance_au;
        }
        for bad in [
            Orbit { a_au: 0.0, ..orbit },
            Orbit {
                a_au: f64::NAN,
                ..orbit
            },
            Orbit { h: 1.0, ..orbit },
            Orbit {
                k: f64::NAN,
                ..orbit
            },
            Orbit {
                p: f64::NAN,
                ..orbit
            },
            Orbit {
                mean_longitude_rad: f64::INFINITY,
                ..orbit
            },
        ] {
            assert_eq!(bad.position_au(0.0), None, "{bad:?}");
        }
    }

    #[test]
    fn apparent_matches_astropy() {
        let ephemerides: Vec<Ephemeris> = (0..4).map(case_ephemeris).collect();
        let mut largest: Vec<(&str, f64, f64)> = Vec::new();
        let mut rows = 0;
        for line in include_str!("../tests/data/apparent.csv").lines().skip(1) {
            let cells: Vec<&str> = line.split(',').collect();
            let case: usize = cells[0].parse().unwrap();
            let unix_ms: i64 = cells[1].parse().unwrap();
            let [lat_deg, lon_east_deg]: [f64; 2] =
                std::array::from_fn(|index| cells[index + 2].parse().unwrap());
            let [ra_deg, dec_deg, distance_au, phase_angle_deg]: [f64; 4] =
                std::array::from_fn(|index| cells[index + 5].parse().unwrap());
            let observer = Observer {
                latitude_rad: lat_deg.to_radians(),
                longitude_east_rad: lon_east_deg.to_radians(),
            };
            let apparent = ephemerides[case]
                .apparent(body_named(cells[4]), utc(unix_ms), observer)
                .unwrap();
            let computed = rotate(
                true_of_date_from_icrs(tt_from_utc(utc(unix_ms))),
                apparent.direction,
            );
            let separation_arcsec = angle_between_rad(
                computed,
                unit_vector(ra_deg.to_radians(), dec_deg.to_radians()),
            ) / ARCSEC_RAD;
            let distance_error = (apparent.distance_au - distance_au).abs() / distance_au;
            if cells[4] != "sun" {
                let phase_error = (apparent.phase_angle_rad().to_degrees() - phase_angle_deg).abs();
                assert!(phase_error <= 0.01, "{}: {phase_error}°", cells[4]);
            }
            match largest.iter_mut().find(|entry| entry.0 == cells[4]) {
                Some(entry) => {
                    entry.1 = entry.1.max(separation_arcsec);
                    entry.2 = entry.2.max(distance_error);
                }
                None => largest.push((cells[4], separation_arcsec, distance_error)),
            }
            rows += 1;
        }
        println!("{largest:?}");
        assert_eq!(rows, 72);
        for (body, separation_arcsec, distance_error) in largest {
            assert!(separation_arcsec < 1.0, "{body}: {separation_arcsec}″");
            assert!(distance_error < 1e-6, "{body}: {distance_error}");
        }
    }

    #[test]
    fn orientation_matches_horizons() {
        let mut rows = 0;
        for line in include_str!("../tests/data/orientation.csv")
            .lines()
            .skip(1)
        {
            let cells: Vec<&str> = line.split(',').collect();
            let body = body_named(cells[1]);
            let date = utc(cells[2].parse().unwrap());
            let [
                diameter_arcsec,
                observer_lon_deg,
                observer_lat_deg,
                sun_lon_deg,
                sun_lat_deg,
                pole_angle_deg,
            ]: [f64; 6] = std::array::from_fn(|index| cells[index + 3].parse().unwrap());
            let apparent = case_ephemeris(cells[0].parse().unwrap())
                .apparent(body, date, GREENWICH)
                .unwrap();
            let rotation = body_from_icrs(body, date, apparent.distance_au);
            let check = |what: &str, towards: [f64; 3], lon_deg: f64, lat_deg: f64| {
                let expected = unit_vector(lon_deg.to_radians(), lat_deg.to_radians());
                let error_deg = angle_between_rad(rotate(rotation, towards), expected).to_degrees();
                assert!(error_deg <= 0.1, "{} {what}: {error_deg}°", cells[1]);
            };
            let to_viewer = apparent.direction.map(|value| -value);
            check("viewer", to_viewer, observer_lon_deg, observer_lat_deg);
            if body != Body::Sun {
                let to_sun = apparent.from_sun.map(|value| -value);
                check("Sun", to_sun, sun_lon_deg, sun_lat_deg);
            }
            let of_date = true_of_date_from_icrs(tt_from_utc(date));
            let [x, y, z] = rotate(of_date, apparent.direction);
            let [pole_x, pole_y, pole_z] = rotate(of_date, rotation[2]);
            let east = x * pole_y - y * pole_x;
            let north = pole_z - z * (x * pole_x + y * pole_y + z * pole_z);
            let turned_deg = east.atan2(north).to_degrees() - pole_angle_deg;
            let error_deg = (turned_deg + 540.0).rem_euclid(360.0) - 180.0;
            assert!(error_deg.abs() <= 0.1, "{} pole: {error_deg}°", cells[1]);
            let diameter_error =
                2.0 * radius_rad(body, apparent.distance_au) / (diameter_arcsec * ARCSEC_RAD) - 1.0;
            assert!(
                diameter_error.abs() <= 1e-3,
                "{} size: {diameter_error}",
                cells[1]
            );
            rows += 1;
        }
        assert_eq!(rows, 36);
    }

    #[test]
    fn orientations_are_rotations() {
        for body in Body::ALL {
            for unix_ms in [-2_208_988_800_000, 4_133_980_799_999] {
                let [x, y, z] = body_from_icrs(body, utc(unix_ms), 1.0);
                let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                let x_cross_y = [
                    x[1] * y[2] - x[2] * y[1],
                    x[2] * y[0] - x[0] * y[2],
                    x[0] * y[1] - x[1] * y[0],
                ];
                for (actual, expected) in [
                    (dot(x, x), 1.0),
                    (dot(y, y), 1.0),
                    (dot(x, y), 0.0),
                    (dot(x_cross_y, z), 1.0),
                ] {
                    assert!((actual - expected).abs() <= 1e-12, "{body:?}: {actual}");
                }
            }
        }
    }

    #[test]
    fn geocentric_longitudes_match_astropy() {
        let mut largest = (0.0, "");
        let mut rows = 0;
        for line in include_str!("../tests/data/geocentric-longitude.csv")
            .lines()
            .skip(1)
        {
            let cells: Vec<&str> = line.split(',').collect();
            let unix_ms: i64 = cells[1].parse().unwrap();
            let expected_deg: f64 = cells[3].parse().unwrap();
            let computed_rad = case_ephemeris(cells[0].parse().unwrap())
                .geocentric_longitude_rad(body_named(cells[2]), utc(unix_ms))
                .unwrap();
            assert!((0.0..std::f64::consts::TAU).contains(&computed_rad));
            let difference_rad = (computed_rad - expected_deg.to_radians() + std::f64::consts::PI)
                .rem_euclid(std::f64::consts::TAU)
                - std::f64::consts::PI;
            let difference_arcsec = difference_rad.abs() / ARCSEC_RAD;
            if difference_arcsec > largest.0 {
                largest = (difference_arcsec, line);
            }
            rows += 1;
        }
        println!("{largest:?}");
        assert_eq!(rows, 8);
        assert!(largest.0 < 5.0, "{}″ at {}", largest.0, largest.1);
    }

    #[test]
    fn new_rejects_missing_and_malformed_series() {
        let (ratio, series) = case_series(0);
        let without_moon: Vec<ChebyshevSeries> = series
            .iter()
            .filter(|entry| entry.naif_id != 301)
            .cloned()
            .collect();
        assert_eq!(
            Ephemeris::new(ratio, without_moon).err(),
            Some(EphemerisError::MissingSeries { naif_id: 301 })
        );
        let mut truncated = series.clone();
        let width = 3 * (truncated[4].degree + 1);
        truncated[4].coefficients = Arc::new(vec![0.0; width * 2 - 1]);
        assert_eq!(
            Ephemeris::new(ratio, truncated).err(),
            Some(EphemerisError::BadSeries {
                naif_id: series[4].naif_id
            })
        );
        assert_eq!(
            Ephemeris::new(0.0, series).err(),
            Some(EphemerisError::BadSeries { naif_id: 3 })
        );
    }

    #[test]
    fn apparent_outside_a_series_is_out_of_range() {
        let unix_ms = 170_812_800_000 + 10 * 86_400_000;
        assert!(matches!(
            case_ephemeris(0).apparent(Body::Sun, utc(unix_ms), GREENWICH),
            Err(EphemerisError::OutOfRange { .. })
        ));
    }

    #[test]
    fn stars_match_astropy_apparent_places() {
        let ephemerides: Vec<Ephemeris> = (0..4).map(case_ephemeris).collect();
        let mut largest = (0.0, "");
        let mut rows = 0;
        for line in include_str!("../tests/data/stars.csv").lines().skip(1) {
            let cells: Vec<&str> = line.split(',').collect();
            let case: usize = cells[0].parse().unwrap();
            let [ra_deg, dec_deg, pm_ra_cosdec_mas, pm_dec_mas]: [f64; 4] =
                std::array::from_fn(|index| cells[index + 2].parse().unwrap());
            let unix_ms: i64 = cells[6].parse().unwrap();
            let [lat_deg, lon_east_deg, alt_deg, az_deg]: [f64; 4] =
                std::array::from_fn(|index| cells[index + 7].parse().unwrap());
            let star = CatalogueStar {
                ra_rad: ra_deg.to_radians(),
                dec_rad: dec_deg.to_radians(),
                pm_ra_cosdec_rad_per_year: pm_ra_cosdec_mas / 1000.0 * ARCSEC_RAD,
                pm_dec_rad_per_year: pm_dec_mas / 1000.0 * ARCSEC_RAD,
            };
            let observer = Observer {
                latitude_rad: lat_deg.to_radians(),
                longitude_east_rad: lon_east_deg.to_radians(),
            };
            let earth_beta = ephemerides[case].earth_beta(utc(unix_ms)).unwrap();
            let computed = rotate(
                horizontal_from_icrs(utc(unix_ms), observer),
                moved_direction(
                    &star.vectors(),
                    julian_years_since(2_457_389.0, utc(unix_ms)),
                    earth_beta,
                ),
            );
            let expected = unit_vector(-az_deg.to_radians(), alt_deg.to_radians());
            let difference_arcsec = angle_between_rad(computed, expected) / ARCSEC_RAD;
            if difference_arcsec > largest.0 {
                largest = (difference_arcsec, line);
            }
            rows += 1;
        }
        assert_eq!(rows, 48);
        assert!(largest.0 < 1.0, "{}″ at {}", largest.0, largest.1);
    }

    #[test]
    fn proper_motion_matches_hand_calculation() {
        let star = CatalogueStar {
            ra_rad: 0.0,
            dec_rad: 0.0,
            pm_ra_cosdec_rad_per_year: ARCSEC_RAD,
            pm_dec_rad_per_year: 0.0,
        };
        let years = julian_years_since(2_451_545.0 - 36_525.0, utc(946_727_935_816));
        let [x, y, z] = moved_direction(&star.vectors(), years, [0.0; 3]);
        assert!((y.atan2(x) / ARCSEC_RAD - 100.0).abs() < 1e-3);
        assert!((z.asin() / ARCSEC_RAD).abs() < 1e-6);
    }

    #[test]
    fn julian_years_match_hand_calculation() {
        let years = julian_years_since(2_457_389.0, utc(1_767_225_600_000));
        assert!((years - 10.000_002_19).abs() < 1e-8, "{years}");
    }

    #[test]
    fn range_bounds_from_unix_ms() {
        let range = Utc::RANGE_UNIX_MS;
        assert!(Utc::from_unix_ms(range.start).is_some());
        assert!(Utc::from_unix_ms(range.end - 1).is_some());
        assert!(Utc::from_unix_ms(range.end).is_none());
        assert!(Utc::from_unix_ms(range.start - 1).is_none());
    }

    #[test]
    fn refraction_matches_hand_values() {
        let arcmin_rad = std::f64::consts::PI / 10_800.0;
        for (altitude_deg, expected_arcmin, tolerance) in [
            (90.0, 0.0, 1e-6),
            (45.0, 1.014_636, 1e-4),
            (10.0, 5.409_609, 1e-4),
            (0.0, 28.983_855, 1e-4),
            (-0.5667, 34.361_731, 1e-4),
            (-1.0, 38.796_765, 1e-4),
            (-5.0, 38.796_765, 1e-4),
        ] {
            let got = refraction_rad(f64::to_radians(altitude_deg)) / arcmin_rad;
            assert!(
                (got - expected_arcmin).abs() < tolerance,
                "{altitude_deg}: {got} vs {expected_arcmin}, mirrored in render/src/view.wgsl"
            );
        }
    }

    #[test]
    fn refraction_falls_with_altitude() {
        for h in -1..89 {
            let low = refraction_rad(f64::from(h).to_radians());
            let high = refraction_rad(f64::from(h + 1).to_radians());
            assert!(low > high, "{h}: {low} <= {high}");
        }
    }

    #[test]
    fn airmass_matches_hand_values() {
        for (altitude_deg, expected) in [
            (90.0, 0.999_712),
            (30.0, 1.994_293),
            (10.0, 5.586_036),
            (0.0, 37.919_608),
            (-3.0, 37.919_608),
        ] {
            let got = airmass(f64::to_radians(altitude_deg));
            assert!(
                (got - expected).abs() < 1e-5,
                "{altitude_deg}: {got} vs {expected}, mirrored in render/src/points.wgsl"
            );
        }
    }
}
