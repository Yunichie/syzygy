use std::f64::consts::TAU;
use std::fmt::Debug;
use std::sync::Arc;

use crate::frames::{Frames, Observer, j2000_ecliptic_from_icrs};
use crate::orbit::Orbit;
use crate::time::{Utc, tdb_jd, tt_from_utc};

pub(crate) const SPEED_OF_LIGHT_KM_PER_S: f64 = 299_792.458;
pub(crate) const SECONDS_PER_DAY: f64 = 86_400.0;
pub const AU_KM: f64 = 149_597_870.7;
const DAYS_PER_JULIAN_YEAR: f64 = 365.25;
const MAX_SEGMENT_WIDTH: usize = 3 * 64;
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

pub trait Coefficients: Debug + Send + Sync {
    fn count(&self) -> usize;

    fn read_segment(&self, segment: usize, out: &mut [f64]) -> Option<()>;
}

impl Coefficients for Vec<f64> {
    fn count(&self) -> usize {
        self.len()
    }

    fn read_segment(&self, segment: usize, out: &mut [f64]) -> Option<()> {
        out.copy_from_slice(self.chunks_exact(out.len()).nth(segment)?);
        Some(())
    }
}

#[derive(Clone, Debug)]
pub struct ChebyshevSeries {
    pub naif_id: u32,
    pub start_jd: f64,
    pub interval_days: f64,
    pub degree: usize,
    pub coefficients: Arc<dyn Coefficients>,
}

impl ChebyshevSeries {
    fn segment_width(&self) -> Option<usize> {
        let width = self.degree.checked_add(1)?.checked_mul(3)?;
        (width <= MAX_SEGMENT_WIDTH).then_some(width)
    }

    fn is_well_formed(&self) -> bool {
        let count = self.coefficients.count();
        self.start_jd.is_finite()
            && self.interval_days.is_finite()
            && self.interval_days > 0.0
            && self
                .segment_width()
                .is_some_and(|width| count > 0 && count.is_multiple_of(width))
    }

    fn segment<'a>(
        &self,
        tdb_jd: f64,
        values: &'a mut [f64; MAX_SEGMENT_WIDTH],
    ) -> Option<([&'a [f64]; 3], f64)> {
        let width = self.segment_width()?;
        let count = self.coefficients.count() / width;
        let span = (tdb_jd - self.start_jd) / self.interval_days;
        if !(0.0..=count as f64).contains(&span) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "span is checked to lie within the segment count"
        )]
        let index = (span as usize).min(count.saturating_sub(1));
        let segment = values.get_mut(..width)?;
        self.coefficients.read_segment(index, segment)?;
        let (x, rest) = segment.split_at_checked(self.degree + 1)?;
        let (y, z) = rest.split_at_checked(self.degree + 1)?;
        Some(([x, y, z], 2.0 * (span - index as f64) - 1.0))
    }

    fn position(&self, tdb_jd: f64) -> Option<[f64; 3]> {
        let mut values = [0.0; MAX_SEGMENT_WIDTH];
        let (axes, x) = self.segment(tdb_jd, &mut values)?;
        let mut b1 = [0.0; 3];
        let mut b2 = [0.0; 3];
        for coefficient in falling(axes) {
            (b1, b2) = (
                [0, 1, 2].map(|axis| coefficient[axis] - b2[axis] + 2.0 * x * b1[axis]),
                b1,
            );
        }
        let first = axes.map(|axis| axis.first().copied().unwrap_or(0.0));
        Some([0, 1, 2].map(|axis| first[axis] + x * b1[axis] - b2[axis]))
    }

    pub(crate) fn position_velocity(&self, tdb_jd: f64) -> Option<([f64; 3], [f64; 3])> {
        let mut values = [0.0; MAX_SEGMENT_WIDTH];
        let (axes, x) = self.segment(tdb_jd, &mut values)?;
        let [mut b1, mut b2, mut d1, mut d2] = [[0.0; 3]; 4];
        for coefficient in falling(axes) {
            (b1, b2, d1, d2) = (
                [0, 1, 2].map(|axis| coefficient[axis] - b2[axis] + 2.0 * x * b1[axis]),
                b1,
                [0, 1, 2].map(|axis| 2.0 * b1[axis] - d2[axis] + 2.0 * x * d1[axis]),
                d1,
            );
        }
        let first = axes.map(|axis| axis.first().copied().unwrap_or(0.0));
        Some((
            [0, 1, 2].map(|axis| first[axis] + x * b1[axis] - b2[axis]),
            [0, 1, 2].map(|axis| (b1[axis] + x * d1[axis] - d2[axis]) * 2.0 / self.interval_days),
        ))
    }
}

fn falling([x, y, z]: [&[f64]; 3]) -> impl Iterator<Item = [f64; 3]> {
    let axes = x.iter().zip(y).zip(z).skip(1).rev();
    axes.map(|((&x, &y), &z)| [x, y, z])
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vantage {
    pub utc: Utc,
    pub equator_from_icrs: [[f64; 3]; 3],
    pub horizontal_from_icrs: [[f64; 3]; 3],
    pub(crate) observer_icrs_km: [f64; 3],
    earth: Result<Earth, EphemerisError>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Earth {
    position_km: [f64; 3],
    beta: [f64; 3],
}

impl Vantage {
    pub fn earth_beta(&self) -> Result<[f64; 3], EphemerisError> {
        Ok(self.earth?.beta)
    }
}

#[derive(Clone, Debug)]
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
        Ok(self.earth(tdb_jd(utc))?.beta)
    }

    pub fn earth_from_sun_au(&self, tdb_jd: f64) -> Result<[f64; 3], EphemerisError> {
        let earth_km = self.earth(tdb_jd)?.position_km;
        Ok(subtract(earth_km, self.position_km(SUN, tdb_jd)?).map(|value| value / AU_KM))
    }

    pub fn vantage(&self, utc: Utc, observer: Observer) -> Vantage {
        let Frames {
            equator_from_icrs,
            horizontal_from_icrs,
            observer_icrs_km,
        } = Frames::new(utc, observer);
        Vantage {
            utc,
            equator_from_icrs,
            horizontal_from_icrs,
            observer_icrs_km,
            earth: self.earth(tdb_jd(utc)),
        }
    }

    pub(crate) fn heliocentric_au(
        &self,
        naif_id: u32,
        tdb_jd: f64,
    ) -> Result<[f64; 3], EphemerisError> {
        let position_km = self.position_km(naif_id, tdb_jd)?;
        Ok(subtract(position_km, self.position_km(SUN, tdb_jd)?).map(|value| value / AU_KM))
    }

    pub fn apparent(
        &self,
        body: Body,
        utc: Utc,
        observer: Observer,
    ) -> Result<Apparent, EphemerisError> {
        self.apparent_at(body, &self.vantage(utc, observer))
    }

    pub fn apparent_orbit(
        &self,
        orbit: &Orbit,
        utc: Utc,
        observer: Observer,
    ) -> Result<Apparent, EphemerisError> {
        self.apparent_orbit_at(orbit, &self.vantage(utc, observer))
    }

    pub fn apparent_at(&self, body: Body, vantage: &Vantage) -> Result<Apparent, EphemerisError> {
        self.apparent_from(
            |tdb_jd| self.barycentric_km(body, tdb_jd),
            tdb_jd(vantage.utc),
            vantage.earth?,
            vantage.observer_icrs_km,
        )
    }

    pub fn apparent_orbit_at(
        &self,
        orbit: &Orbit,
        vantage: &Vantage,
    ) -> Result<Apparent, EphemerisError> {
        self.apparent_from(
            |tdb_jd| {
                let from_sun_au = orbit.position_au(tdb_jd).ok_or(EphemerisError::BadOrbit)?;
                Ok(combine(self.position_km(SUN, tdb_jd)?, from_sun_au, AU_KM))
            },
            tdb_jd(vantage.utc),
            vantage.earth?,
            vantage.observer_icrs_km,
        )
    }

    pub fn geocentric_longitude_rad(&self, body: Body, utc: Utc) -> Result<f64, EphemerisError> {
        let position_km = |tdb_jd| self.barycentric_km(body, tdb_jd);
        let tdb_jd = tdb_jd(utc);
        let apparent = self.apparent_from(position_km, tdb_jd, self.earth(tdb_jd)?, [0.0; 3])?;
        let [x, y, _] = j2000_ecliptic_from_icrs(apparent.direction);
        Ok(y.atan2(x).rem_euclid(TAU))
    }

    fn apparent_from(
        &self,
        position_km: impl Fn(f64) -> Result<[f64; 3], EphemerisError>,
        tdb_jd: f64,
        earth: Earth,
        earth_to_origin_km: [f64; 3],
    ) -> Result<Apparent, EphemerisError> {
        let origin_km = add(earth.position_km, earth_to_origin_km);
        let mut light_time_days = 0.0;
        let mut target_km = position_km(tdb_jd)?;
        for _ in 0..2 {
            light_time_days =
                length(subtract(target_km, origin_km)) / SPEED_OF_LIGHT_KM_PER_S / SECONDS_PER_DAY;
            target_km = position_km(tdb_jd - light_time_days)?;
        }
        let sun_km = self.position_km(SUN, tdb_jd - light_time_days)?;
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
            direction: aberrate(geometric_km.map(|value| value / distance_km), earth.beta),
            distance_au: distance_km / AU_KM,
            sun_distance_au: sun_distance_km / AU_KM,
            from_sun,
        })
    }

    fn earth(&self, tdb_jd: f64) -> Result<Earth, EphemerisError> {
        let state = |naif_id| {
            self.series(naif_id)?
                .position_velocity(tdb_jd)
                .ok_or(EphemerisError::OutOfRange { naif_id })
        };
        let (barycentre_km, barycentre_velocity_km_per_day) = state(EARTH_MOON_BARYCENTRE)?;
        let (moon_km, moon_velocity_km_per_day) = state(MOON)?;
        let earth_share = 1.0 / (1.0 + self.earth_moon_mass_ratio);
        Ok(Earth {
            position_km: combine(barycentre_km, moon_km, -earth_share),
            beta: combine(
                barycentre_velocity_km_per_day,
                moon_velocity_km_per_day,
                -earth_share,
            )
            .map(|value| value / SECONDS_PER_DAY / SPEED_OF_LIGHT_KM_PER_S),
        })
    }

    fn barycentric_km(&self, body: Body, tdb_jd: f64) -> Result<[f64; 3], EphemerisError> {
        if body != Body::Moon {
            return self.position_km(body.naif_id(), tdb_jd);
        }
        Ok(combine(
            self.position_km(EARTH_MOON_BARYCENTRE, tdb_jd)?,
            self.position_km(MOON, tdb_jd)?,
            self.earth_moon_mass_ratio / (1.0 + self.earth_moon_mass_ratio),
        ))
    }

    fn position_km(&self, naif_id: u32, tdb_jd: f64) -> Result<[f64; 3], EphemerisError> {
        self.series(naif_id)?
            .position(tdb_jd)
            .ok_or(EphemerisError::OutOfRange { naif_id })
    }

    fn series(&self, naif_id: u32) -> Result<&ChebyshevSeries, EphemerisError> {
        self.series
            .iter()
            .find(|entry| entry.naif_id == naif_id)
            .ok_or(EphemerisError::MissingSeries { naif_id })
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

pub(crate) fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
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

pub(crate) fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
