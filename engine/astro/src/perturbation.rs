use std::array::from_fn;
use std::sync::OnceLock;

use crate::ephemeris::{Ephemeris, dot};
use crate::orbit::{Orbit, SUN_GM_AU3_PER_DAY2, SUN_GM_KM3_PER_S2, eccentric_anomaly_rad};

pub const ORBIT_YEAR_DAYS: f64 = 365.25;
const MOMENTS: usize = 8;
const MOMENT_YEARS: [f64; MOMENTS] = [
    -0.480_144_928_248_768_1,
    -0.398_333_238_706_813_36,
    -0.262_766_204_958_164_5,
    -0.091_717_321_247_824_89,
    0.091_717_321_247_824_89,
    0.262_766_204_958_164_5,
    0.398_333_238_706_813_36,
    0.480_144_928_248_768_1,
];
const MOMENT_SHARES: [f64; MOMENTS] = [
    0.050_614_268_145_188_09,
    0.111_190_517_226_687_3,
    0.156_853_322_938_943_7,
    0.181_341_891_689_181_05,
    0.181_341_891_689_181_05,
    0.156_853_322_938_943_7,
    0.111_190_517_226_687_3,
    0.050_614_268_145_188_09,
];
const PLANETS: [(u32, f64); 5] = [
    (2, 324_858.592),
    (3, 403_503.235_625_480_2),
    (4, 42_828.375_815_756_1),
    (5, 126_712_764.1),
    (6, 37_940_584.841_8),
];

type Elements = [f64; 6];
type Vector = [f64; 3];

#[derive(Clone, Copy, Debug, Default)]
struct Moment {
    planets_au: [Vector; PLANETS.len()],
    sun_pull: Vector,
    earth_au: Vector,
}

#[derive(Clone, Debug)]
pub struct PlanetPull {
    first_middle_jd: f64,
    since_middle_days: [[f64; MOMENTS]; MOMENTS],
    first_half_days: [f64; MOMENTS],
    second_half_days: [f64; MOMENTS],
    years: Vec<OnceLock<[Moment; MOMENTS]>>,
}

#[derive(Clone, Copy, Debug)]
struct YearPull {
    fit: Elements,
    first_half: Elements,
    second_half: Elements,
    factor: [Elements; 6],
}

#[derive(Clone, Debug)]
pub struct OrbitWalk<'a> {
    planets: &'a PlanetPull,
    ephemeris: &'a Ephemeris,
    is_forward: bool,
    year: u16,
    elements: Elements,
    pull: YearPull,
}

impl PlanetPull {
    pub fn new(first_middle_jd: f64, year_count: u16) -> Self {
        Self {
            first_middle_jd,
            since_middle_days: MOMENT_YEARS.map(days_since_middle),
            first_half_days: days_since_middle(-0.5).map(|days| -days),
            second_half_days: days_since_middle(0.5),
            years: vec![OnceLock::new(); usize::from(year_count)],
        }
    }

    pub fn walk<'a>(
        &'a self,
        ephemeris: &'a Ephemeris,
        year: u16,
        elements: Elements,
        is_forward: bool,
    ) -> Option<OrbitWalk<'a>> {
        Some(OrbitWalk {
            planets: self,
            ephemeris,
            is_forward,
            year,
            elements,
            pull: self.year_pull(ephemeris, year, &elements)?,
        })
    }

    fn moments(&self, ephemeris: &Ephemeris, year: u16) -> Option<&[Moment; MOMENTS]> {
        let held = self.years.get(usize::from(year))?;
        if held.get().is_none() {
            let mut moments = [Moment::default(); MOMENTS];
            for (moment, share) in moments.iter_mut().zip(MOMENT_YEARS) {
                let tdb_jd = self.first_middle_jd + (f64::from(year) + share) * ORBIT_YEAR_DAYS;
                for (place, (naif_id, gm)) in moment.planets_au.iter_mut().zip(PLANETS) {
                    *place = ephemeris.heliocentric_au(naif_id, tdb_jd).ok()?;
                    add(&mut moment.sun_pull, pull(gm, *place));
                }
                moment.earth_au = ephemeris.earth_from_sun_au(tdb_jd).ok()?;
            }
            held.get_or_init(|| moments);
        }
        held.get()
    }

    fn year_pull(&self, ephemeris: &Ephemeris, year: u16, elements: &Elements) -> Option<YearPull> {
        let moments = self.moments(ephemeris, year)?;
        let path = Path::new(elements)?;
        let brackets = path.brackets();
        let mut slopes = [[[0.0; 6]; 3]; MOMENTS];
        let mut shares = [0.0; MOMENTS];
        let mut changes = [[0.0; 6]; MOMENTS];
        for (at, moment) in moments.iter().enumerate() {
            let place;
            (place, slopes[at]) = path.at(MOMENT_YEARS[at] * ORBIT_YEAR_DAYS);
            let mut pulled = moment.sun_pull.map(|value| -value);
            for (planet_au, (_, gm)) in moment.planets_au.iter().zip(PLANETS) {
                add(&mut pulled, pull(gm, subtract(*planet_au, place)));
            }
            let from_earth = subtract(place, moment.earth_au);
            shares[at] = MOMENT_SHARES[at] / dot(from_earth, from_earth);
            let pulled = path.axes.map(|axis| dot(axis, pulled));
            let work: Elements = from_fn(|element| {
                (0..3)
                    .map(|axis| slopes[at][axis][element] * pulled[axis])
                    .sum()
            });
            changes[at] = brackets.map(|row| product(&row, &work));
        }
        let gained = |days: &[f64; MOMENTS]| -> Elements {
            from_fn(|element| (0..MOMENTS).map(|at| days[at] * changes[at][element]).sum())
        };
        let mut normal = [[0.0; 6]; 6];
        let mut across = [0.0; 6];
        for ((slopes, share), days) in slopes.iter().zip(shares).zip(&self.since_middle_days) {
            let since_middle = gained(days);
            for slope in slopes {
                let moved = product(slope, &since_middle) * share;
                for row in 0..6 {
                    across[row] += slope[row] * moved;
                    for column in 0..=row {
                        normal[row][column] += slope[row] * slope[column] * share;
                    }
                }
            }
        }
        let factor = lower_factor(&normal);
        let fit = solve_upper(&factor, solve_lower(&factor, across));
        Some(YearPull {
            fit,
            first_half: gained(&self.first_half_days),
            second_half: gained(&self.second_half_days),
            factor,
        })
    }
}

impl OrbitWalk<'_> {
    pub fn step(&mut self, correction_rad: Elements) -> Option<()> {
        let side = if self.is_forward { 1.0 } else { -1.0 };
        let half = |pull: &YearPull, is_first: bool| {
            let half = if is_first {
                pull.first_half
            } else {
                pull.second_half
            };
            half.map(|value| side * value)
        };
        let leaving = half(&self.pull, !self.is_forward);
        let mut edge: Elements =
            from_fn(|element| self.elements[element] - self.pull.fit[element] + leaving[element]);
        edge[5] += side * ORBIT_YEAR_DAYS * motion_rad_per_day(edge[0]);
        let year = if self.is_forward {
            self.year.checked_add(1)?
        } else {
            self.year.checked_sub(1)?
        };
        let pull = self.planets.year_pull(self.ephemeris, year, &edge)?;
        let entering = half(&pull, self.is_forward);
        let correction = solve_upper(&pull.factor, correction_rad);
        self.elements = from_fn(|element| {
            edge[element] + entering[element] + pull.fit[element] + correction[element]
        });
        self.pull = pull;
        self.year = year;
        Some(())
    }

    pub fn orbit(&self) -> Orbit {
        let [a_au, h, k, p, q, mean_longitude_rad] = self.elements;
        Orbit {
            epoch_jd: self.planets.first_middle_jd + f64::from(self.year) * ORBIT_YEAR_DAYS,
            a_au,
            h,
            k,
            p,
            q,
            mean_longitude_rad,
        }
    }
}

struct Path {
    elements: Elements,
    axes: [Vector; 3],
    e: f64,
    minor: f64,
    motion_rad_per_day: f64,
    perihelion_rad: f64,
    toward_perihelion: (f64, f64),
}

impl Path {
    fn new(elements: &Elements) -> Option<Self> {
        let [a, h, k, p, q, _] = *elements;
        let e = h.hypot(k);
        if !(a > 0.0 && e < 1.0) {
            return None;
        }
        let scale = 1.0 + p * p + q * q;
        let perihelion_rad = h.atan2(k);
        Some(Self {
            elements: *elements,
            axes: [
                [1.0 - p * p + q * q, 2.0 * p * q, -2.0 * p],
                [2.0 * p * q, 1.0 + p * p - q * q, 2.0 * q],
                [2.0 * p, -2.0 * q, 1.0 - p * p - q * q],
            ]
            .map(|axis| axis.map(|value| value / scale)),
            e,
            minor: (1.0 - e * e).sqrt(),
            motion_rad_per_day: motion_rad_per_day(a),
            perihelion_rad,
            toward_perihelion: perihelion_rad.sin_cos(),
        })
    }

    fn at(&self, days: f64) -> (Vector, [Elements; 3]) {
        let [a, h, k, p, q, longitude] = self.elements;
        let (minor, motion) = (self.minor, self.motion_rad_per_day);
        let mean_rad = longitude - self.perihelion_rad + motion * days;
        let (sin_e, cos_e) = eccentric_anomaly_rad(self.e, mean_rad).sin_cos();
        let (sin_w, cos_w) = self.toward_perihelion;
        let turned = |along: f64, across: f64| {
            (
                along * cos_w - across * sin_w,
                along * sin_w + across * cos_w,
            )
        };
        let (x, y) = turned(a * (cos_e - self.e), a * minor * sin_e);
        let speed = a * motion / (1.0 - self.e * cos_e);
        let (u, v) = turned(-speed * sin_e, speed * minor * cos_e);
        let turn = 1.0 / (motion * (1.0 + minor));
        let along = 1.0 / (motion * a * minor);
        let tilt = 2.0 / (1.0 + p * p + q * q);
        let late = 1.5 * days / a;
        let [f, g, _] = self.axes;
        (
            from_fn(|axis| x * f[axis] + y * g[axis]),
            [
                [
                    x / a - late * u,
                    y * v * along - k * u * turn,
                    y * u * along + h * u * turn - a,
                    q * y * tilt,
                    -p * y * tilt,
                    u / motion,
                ],
                [
                    y / a - late * v,
                    -x * v * along - k * v * turn - a,
                    -x * u * along + h * v * turn,
                    -q * x * tilt,
                    p * x * tilt,
                    v / motion,
                ],
                [0.0, 0.0, 0.0, -x * tilt, y * tilt, 0.0],
            ],
        )
    }

    fn brackets(&self) -> [Elements; 6] {
        let [a, h, k, p, q, _] = self.elements;
        let area = self.motion_rad_per_day * a * a;
        let scale = 1.0 + p * p + q * q;
        let turn = self.minor / (area * (1.0 + self.minor));
        let tilt = scale / (2.0 * area * self.minor);
        let mut brackets = [[0.0; 6]; 6];
        for (row, column, value) in [
            (0, 5, 2.0 * a / area),
            (1, 2, self.minor / area),
            (1, 3, k * p * tilt),
            (1, 4, k * q * tilt),
            (1, 5, -h * turn),
            (2, 3, -h * p * tilt),
            (2, 4, -h * q * tilt),
            (2, 5, -k * turn),
            (3, 4, scale * tilt / 2.0),
            (3, 5, -p * tilt),
            (4, 5, -q * tilt),
        ] {
            brackets[row][column] = value;
            brackets[column][row] = -value;
        }
        brackets
    }
}

fn days_since_middle(years: f64) -> [f64; MOMENTS] {
    from_fn(|at| {
        let total: f64 = MOMENT_YEARS
            .iter()
            .zip(MOMENT_SHARES)
            .map(|(moment, share)| {
                let inside = years * (moment + 0.5);
                let others = (0..MOMENTS).filter(|&other| other != at).map(|other| {
                    (inside - MOMENT_YEARS[other]) / (MOMENT_YEARS[at] - MOMENT_YEARS[other])
                });
                share * others.product::<f64>()
            })
            .sum();
        total * years * ORBIT_YEAR_DAYS
    })
}

fn motion_rad_per_day(a_au: f64) -> f64 {
    (SUN_GM_AU3_PER_DAY2 / (a_au * a_au * a_au)).sqrt()
}

fn pull(gm_km3_per_s2: f64, towards_au: Vector) -> Vector {
    let gm = gm_km3_per_s2 / SUN_GM_KM3_PER_S2 * SUN_GM_AU3_PER_DAY2;
    let distance2 = dot(towards_au, towards_au);
    let strength = gm / (distance2 * distance2.sqrt());
    towards_au.map(|value| value * strength)
}

fn lower_factor(normal: &[Elements; 6]) -> [Elements; 6] {
    let mut factor = [[0.0; 6]; 6];
    for row in 0..6 {
        for column in 0..=row {
            let known: f64 = (0..column)
                .map(|at| factor[row][at] * factor[column][at])
                .sum();
            let left = normal[row][column] - known;
            factor[row][column] = if row == column {
                left.sqrt()
            } else {
                left / factor[column][column]
            };
        }
    }
    factor
}

fn solve_lower(factor: &[Elements; 6], mut values: Elements) -> Elements {
    for row in 0..6 {
        let known: f64 = (0..row).map(|at| factor[row][at] * values[at]).sum();
        values[row] = (values[row] - known) / factor[row][row];
    }
    values
}

fn solve_upper(factor: &[Elements; 6], mut values: Elements) -> Elements {
    for row in (0..6).rev() {
        let known: f64 = (row + 1..6).map(|at| factor[at][row] * values[at]).sum();
        values[row] = (values[row] - known) / factor[row][row];
    }
    values
}

fn product(a: &Elements, b: &Elements) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn add(total: &mut Vector, value: Vector) {
    for (total, value) in total.iter_mut().zip(value) {
        *total += value;
    }
}

fn subtract(a: Vector, b: Vector) -> Vector {
    from_fn(|axis| a[axis] - b[axis])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_since_middle_adds_up_a_polynomial() {
        let slope = |years: f64| 3.0 * years * years - 4.0 * years.powi(7) + 1.0;
        let whole = |years: f64| years.powi(3) - years.powi(8) / 2.0 + years;
        for years in [-0.5, -0.3, 0.0, 0.2, 0.5] {
            let found: f64 = days_since_middle(years)
                .iter()
                .zip(MOMENT_YEARS)
                .map(|(days, moment)| days * slope(moment))
                .sum();
            assert!((found / ORBIT_YEAR_DAYS - whole(years)).abs() < 1e-12);
        }
    }

    #[test]
    fn the_factor_solves_the_normal_equations() {
        let normal: [Elements; 6] = from_fn(|row| {
            from_fn(|column| {
                let near = f64::from(u32::from(row == column)) * 5.0;
                near + ((row + 1) * (column + 1)) as f64 / 10.0
            })
        });
        let expected = [1.0, -2.0, 3.0, 0.5, 0.0, -1.0];
        let factor = lower_factor(&normal);
        let found = solve_upper(
            &factor,
            solve_lower(&factor, normal.map(|row| product(&row, &expected))),
        );
        for (found, expected) in found.iter().zip(expected) {
            assert!((found - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn an_open_orbit_has_no_path() {
        assert!(Path::new(&[2.0, 1.0, 0.1, 0.0, 0.0, 0.0]).is_none());
        assert!(Path::new(&[f64::NAN, 0.0, 0.1, 0.0, 0.0, 0.0]).is_none());
    }
}
