use std::f64::consts::TAU;

use crate::frames::{Observer, j2000_ecliptic_from_icrs, observer_icrs_km};
use crate::orbit::Orbit;
use crate::time::{Utc, tdb_jd, tt_from_utc};

pub(crate) const SPEED_OF_LIGHT_KM_PER_S: f64 = 299_792.458;
pub(crate) const SECONDS_PER_DAY: f64 = 86_400.0;
pub const AU_KM: f64 = 149_597_870.7;
const DAYS_PER_JULIAN_YEAR: f64 = 365.25;
const SUN: u32 = 10;
const EARTH_MOON_BARYCENTRE: u32 = 3;
const MOON: u32 = 301;
const NAIF_ORDER: [u32; 10] = [10, 1, 2, 3, 4, 5, 6, 7, 8, 301];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    Sun,
    Mercury,
    Venus,
    Mars,
    Jupiter,
    Saturn,
    Uranus,
    Neptune,
    Moon,
}

impl Body {
    pub const ALL: [Body; 9] = [
        Body::Sun,
        Body::Mercury,
        Body::Venus,
        Body::Mars,
        Body::Jupiter,
        Body::Saturn,
        Body::Uranus,
        Body::Neptune,
        Body::Moon,
    ];

    pub fn naif_id(self) -> u32 {
        match self {
            Body::Sun => SUN,
            Body::Mercury => 1,
            Body::Venus => 2,
            Body::Mars => 4,
            Body::Jupiter => 5,
            Body::Saturn => 6,
            Body::Uranus => 7,
            Body::Neptune => 8,
            Body::Moon => MOON,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChebyshevSeries {
    pub naif_id: u32,
    pub start_jd: f64,
    pub interval_days: f64,
    pub degree: usize,
    pub coefficients: Vec<f64>,
}

impl ChebyshevSeries {
    fn segment_width(&self) -> Option<usize> {
        self.degree.checked_add(1)?.checked_mul(3)
    }

    fn is_well_formed(&self) -> bool {
        let count = self.coefficients.len();
        self.start_jd.is_finite()
            && self.interval_days.is_finite()
            && self.interval_days > 0.0
            && self
                .segment_width()
                .is_some_and(|width| count > 0 && count.is_multiple_of(width))
    }

    pub(crate) fn position_velocity(&self, tdb_jd: f64) -> Option<([f64; 3], [f64; 3])> {
        let width = self.segment_width()?;
        let count = self.coefficients.len() / width;
        let span = (tdb_jd - self.start_jd) / self.interval_days;
        if !(0.0..=count as f64).contains(&span) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "span is checked to lie within the segment count"
        )]
        let index = (span.floor() as usize).min(count.saturating_sub(1));
        let x = 2.0 * (span - index as f64) - 1.0;
        let segment = self.coefficients.get(index * width..(index + 1) * width)?;
        let mut position_km = [0.0; 3];
        let mut velocity_km_per_day = [0.0; 3];
        for (axis, coefficients) in segment.chunks_exact(self.degree + 1).enumerate() {
            let (value, derivative) = clenshaw(coefficients, x);
            position_km[axis] = value;
            velocity_km_per_day[axis] = derivative * 2.0 / self.interval_days;
        }
        Some((position_km, velocity_km_per_day))
    }
}

fn clenshaw(coefficients: &[f64], x: f64) -> (f64, f64) {
    let (mut b1, mut b2, mut d1, mut d2) = (0.0, 0.0, 0.0, 0.0);
    for &coefficient in coefficients.iter().skip(1).rev() {
        (b1, b2, d1, d2) = (
            coefficient + 2.0 * x * b1 - b2,
            b1,
            2.0 * b1 + 2.0 * x * d1 - d2,
            d1,
        );
    }
    let first = coefficients.first().copied().unwrap_or(0.0);
    (first + x * b1 - b2, b1 + x * d1 - d2)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EphemerisError {
    MissingSeries { naif_id: u32 },
    BadSeries { naif_id: u32 },
    OutOfRange { naif_id: u32 },
    BadOrbit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Apparent {
    pub direction: [f64; 3],
    pub distance_au: f64,
    pub sun_distance_au: f64,
    pub from_sun: [f64; 3],
}

impl Apparent {
    pub fn phase_angle_rad(&self) -> f64 {
        length(cross(self.from_sun, self.direction)).atan2(dot(self.from_sun, self.direction))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatalogueStar {
    pub ra_rad: f64,
    pub dec_rad: f64,
    pub pm_ra_cosdec_rad_per_year: f64,
    pub pm_dec_rad_per_year: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarVectors {
    pub position: [f64; 3],
    pub motion_rad_per_year: [f64; 3],
}

impl CatalogueStar {
    pub fn vectors(&self) -> StarVectors {
        let (sin_ra, cos_ra) = self.ra_rad.sin_cos();
        let (sin_dec, cos_dec) = self.dec_rad.sin_cos();
        StarVectors {
            position: [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec],
            motion_rad_per_year: [
                -self.pm_ra_cosdec_rad_per_year * sin_ra
                    - self.pm_dec_rad_per_year * sin_dec * cos_ra,
                self.pm_ra_cosdec_rad_per_year * cos_ra
                    - self.pm_dec_rad_per_year * sin_dec * sin_ra,
                self.pm_dec_rad_per_year * cos_dec,
            ],
        }
    }
}

pub fn julian_years_since(epoch_jd: f64, utc: Utc) -> f64 {
    let tt = tt_from_utc(utc);
    ((tt.jd_whole - epoch_jd) + tt.jd_fraction) / DAYS_PER_JULIAN_YEAR
}

pub fn moved_direction(star: &StarVectors, years: f64, earth_beta: [f64; 3]) -> [f64; 3] {
    let moved =
        std::array::from_fn(|axis| star.position[axis] + years * star.motion_rad_per_year[axis]);
    let moved_length = length(moved);
    aberrate(moved.map(|value| value / moved_length), earth_beta)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ephemeris {
    earth_moon_mass_ratio: f64,
    series: Vec<ChebyshevSeries>,
}

impl Ephemeris {
    pub fn new(
        earth_moon_mass_ratio: f64,
        mut series: Vec<ChebyshevSeries>,
    ) -> Result<Self, EphemerisError> {
        if !(earth_moon_mass_ratio.is_finite() && earth_moon_mass_ratio > 0.0) {
            return Err(EphemerisError::BadSeries {
                naif_id: EARTH_MOON_BARYCENTRE,
            });
        }
        let ordered = NAIF_ORDER
            .iter()
            .map(|&naif_id| {
                let mut matching = series.extract_if(.., |entry| entry.naif_id == naif_id);
                match (matching.next(), matching.next()) {
                    (None, _) => Err(EphemerisError::MissingSeries { naif_id }),
                    (Some(entry), None) if entry.is_well_formed() => Ok(entry),
                    _ => Err(EphemerisError::BadSeries { naif_id }),
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Ephemeris {
            earth_moon_mass_ratio,
            series: ordered,
        })
    }

    pub fn covers(&self, first_jd: f64, end_jd: f64) -> bool {
        self.series.iter().all(|entry| {
            entry.position_velocity(first_jd).is_some() && entry.position_velocity(end_jd).is_some()
        })
    }

    pub fn earth_beta(&self, utc: Utc) -> Result<[f64; 3], EphemerisError> {
        Ok(self.earth(tdb_jd(utc))?.1)
    }

    pub fn earth_from_sun_au(&self, tdb_jd: f64) -> Result<[f64; 3], EphemerisError> {
        let (earth_km, _) = self.earth(tdb_jd)?;
        let (sun_km, _) = self.state(SUN, tdb_jd)?;
        Ok(subtract(earth_km, sun_km).map(|value| value / AU_KM))
    }

    pub fn apparent(
        &self,
        body: Body,
        utc: Utc,
        observer: Observer,
    ) -> Result<Apparent, EphemerisError> {
        self.apparent_from(
            |tdb_jd| self.barycentric_km(body, tdb_jd),
            utc,
            observer_icrs_km(utc, observer),
        )
    }

    pub fn apparent_orbit(
        &self,
        orbit: &Orbit,
        utc: Utc,
        observer: Observer,
    ) -> Result<Apparent, EphemerisError> {
        self.apparent_from(
            |tdb_jd| {
                let from_sun_au = orbit.position_au(tdb_jd).ok_or(EphemerisError::BadOrbit)?;
                Ok(combine(self.state(SUN, tdb_jd)?.0, from_sun_au, AU_KM))
            },
            utc,
            observer_icrs_km(utc, observer),
        )
    }

    pub fn geocentric_longitude_rad(&self, body: Body, utc: Utc) -> Result<f64, EphemerisError> {
        let position_km = |tdb_jd| self.barycentric_km(body, tdb_jd);
        let [x, y, _] =
            j2000_ecliptic_from_icrs(self.apparent_from(position_km, utc, [0.0; 3])?.direction);
        Ok(y.atan2(x).rem_euclid(TAU))
    }

    fn apparent_from(
        &self,
        position_km: impl Fn(f64) -> Result<[f64; 3], EphemerisError>,
        utc: Utc,
        earth_to_origin_km: [f64; 3],
    ) -> Result<Apparent, EphemerisError> {
        let tdb_jd = tdb_jd(utc);
        let (earth_km, earth_beta) = self.earth(tdb_jd)?;
        let origin_km = add(earth_km, earth_to_origin_km);
        let mut light_time_days = 0.0;
        let mut target_km = position_km(tdb_jd)?;
        for _ in 0..3 {
            light_time_days =
                length(subtract(target_km, origin_km)) / SPEED_OF_LIGHT_KM_PER_S / SECONDS_PER_DAY;
            target_km = position_km(tdb_jd - light_time_days)?;
        }
        let (sun_km, _) = self.state(SUN, tdb_jd - light_time_days)?;
        let from_sun_km = subtract(target_km, sun_km);
        let sun_distance_km = length(from_sun_km);
        let from_sun = if sun_distance_km > 0.0 {
            from_sun_km.map(|value| value / sun_distance_km)
        } else {
            [0.0; 3]
        };
        let geometric_km = subtract(target_km, origin_km);
        let distance_km = length(geometric_km);
        Ok(Apparent {
            direction: aberrate(geometric_km.map(|value| value / distance_km), earth_beta),
            distance_au: distance_km / AU_KM,
            sun_distance_au: sun_distance_km / AU_KM,
            from_sun,
        })
    }

    fn earth(&self, tdb_jd: f64) -> Result<([f64; 3], [f64; 3]), EphemerisError> {
        let (barycentre_km, barycentre_velocity_km_per_day) =
            self.state(EARTH_MOON_BARYCENTRE, tdb_jd)?;
        let (moon_km, moon_velocity_km_per_day) = self.state(MOON, tdb_jd)?;
        let earth_share = 1.0 / (1.0 + self.earth_moon_mass_ratio);
        Ok((
            combine(barycentre_km, moon_km, -earth_share),
            combine(
                barycentre_velocity_km_per_day,
                moon_velocity_km_per_day,
                -earth_share,
            )
            .map(|value| value / SECONDS_PER_DAY / SPEED_OF_LIGHT_KM_PER_S),
        ))
    }

    fn barycentric_km(&self, body: Body, tdb_jd: f64) -> Result<[f64; 3], EphemerisError> {
        if body != Body::Moon {
            return Ok(self.state(body.naif_id(), tdb_jd)?.0);
        }
        let (barycentre_km, _) = self.state(EARTH_MOON_BARYCENTRE, tdb_jd)?;
        let (moon_km, _) = self.state(MOON, tdb_jd)?;
        Ok(combine(
            barycentre_km,
            moon_km,
            self.earth_moon_mass_ratio / (1.0 + self.earth_moon_mass_ratio),
        ))
    }

    fn state(&self, naif_id: u32, tdb_jd: f64) -> Result<([f64; 3], [f64; 3]), EphemerisError> {
        self.series
            .iter()
            .find(|entry| entry.naif_id == naif_id)
            .ok_or(EphemerisError::MissingSeries { naif_id })?
            .position_velocity(tdb_jd)
            .ok_or(EphemerisError::OutOfRange { naif_id })
    }
}

fn aberrate(direction: [f64; 3], beta: [f64; 3]) -> [f64; 3] {
    let inverse_gamma = (1.0 - dot(beta, beta)).sqrt();
    let p_dot_beta = dot(direction, beta);
    let beta_scale = 1.0 + p_dot_beta / (1.0 + inverse_gamma);
    std::array::from_fn(|axis| {
        (inverse_gamma * direction[axis] + beta_scale * beta[axis]) / (1.0 + p_dot_beta)
    })
}

fn combine(a: [f64; 3], b: [f64; 3], b_scale: f64) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] + b_scale * b[axis])
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    combine(a, b, 1.0)
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    combine(a, b, -1.0)
}

pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn separation_rad(a: [f64; 3], b: [f64; 3]) -> f64 {
    length(cross(a, b)).atan2(dot(a, b))
}

pub fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
