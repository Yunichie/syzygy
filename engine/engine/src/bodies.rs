use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use astro::{Body, ChebyshevSeries, Coefficients, Ephemeris};
use render::PointInstance;
use skydata::{Pack, PackError};

pub const BODY_COUNT: usize = 9;
const EPHEMERIS_KIND: u32 = 4;
const FIT_FIRST_JD: f64 = 2_415_018.5;
const FIT_END_JD: f64 = 2_488_436.5;

#[derive(Clone, Copy, Debug)]
pub(crate) struct BodyPlace {
    pub direction: [f64; 3],
    pub v_mag: f64,
    pub distance_au: f64,
    pub from_sun: [f64; 3],
    pub radius_rad: f64,
}

#[derive(Debug)]
pub struct Bodies {
    ephemeris: Ephemeris,
    colours_linear: [[f64; 3]; BODY_COUNT],
}

pub(crate) trait PackBytes: AsRef<[u8]> + Debug + Send + Sync + 'static {}

impl<B: AsRef<[u8]> + Debug + Send + Sync + 'static> PackBytes for B {}

#[derive(Debug)]
struct PackedSeries<B> {
    pack: Arc<Pack<B>>,
    at: usize,
    count: usize,
    last: Mutex<(usize, Vec<f64>)>,
}

impl<B: PackBytes> Coefficients for PackedSeries<B> {
    fn count(&self) -> usize {
        self.count
    }

    fn read_segment(&self, segment: usize, out: &mut [f64]) -> Option<()> {
        let Ok(mut last) = self.last.try_lock() else {
            return self.pack.series_segment(self.at, segment, out);
        };
        let (held, values) = &mut *last;
        if *held == segment && values.len() == out.len() {
            out.copy_from_slice(values);
            return Some(());
        }
        self.pack.series_segment(self.at, segment, out)?;
        *held = segment;
        values.clear();
        values.extend_from_slice(out);
        Some(())
    }
}

pub(crate) fn from_pack<B: PackBytes>(pack: &Arc<Pack<B>>) -> Result<Bodies, PackError> {
    Ok(Bodies {
        ephemeris: ephemeris_from(pack.earth_moon_mass_ratio(), series(pack))?,
        colours_linear: Body::ALL.map(|body| pack.star_colours().linear(Some(b_v_mag(body)))),
    })
}

fn series<B: PackBytes>(pack: &Arc<Pack<B>>) -> Vec<ChebyshevSeries> {
    let read = |(at, series): (usize, &skydata::Series)| ChebyshevSeries {
        naif_id: series.naif_id,
        start_jd: series.start_jd,
        interval_days: series.interval_days,
        degree: series.degree,
        coefficients: Arc::new(PackedSeries {
            pack: Arc::clone(pack),
            at,
            count: series.segment_count * 3 * (series.degree + 1),
            last: Mutex::default(),
        }),
    };
    pack.series().iter().enumerate().map(read).collect()
}

fn ephemeris_from(
    earth_moon_mass_ratio: f64,
    series: Vec<ChebyshevSeries>,
) -> Result<Ephemeris, PackError> {
    let bad_section = |reason| PackError::BadSection {
        kind: EPHEMERIS_KIND,
        reason,
    };
    let ephemeris = Ephemeris::new(earth_moon_mass_ratio, series)
        .map_err(|error| bad_section(format!("{error:?}")))?;
    if ephemeris.covers(FIT_FIRST_JD, FIT_END_JD) {
        Ok(ephemeris)
    } else {
        Err(bad_section(format!(
            "the series do not cover JD {FIT_FIRST_JD} to {FIT_END_JD}"
        )))
    }
}

impl Bodies {
    pub(crate) fn ephemeris(&self) -> &Ephemeris {
        &self.ephemeris
    }

    pub(crate) fn places(&self, vantage: &astro::Vantage) -> [Option<BodyPlace>; BODY_COUNT] {
        Body::ALL.map(|body| {
            let apparent = self.ephemeris.apparent_at(body, vantage).ok()?;
            Some(BodyPlace {
                direction: apparent.direction,
                v_mag: astro::magnitude(body, &apparent),
                distance_au: apparent.distance_au,
                from_sun: apparent.from_sun,
                radius_rad: astro::radius_rad(body, apparent.distance_au),
            })
        })
    }

    pub(crate) fn point(&self, body: usize, place: &BodyPlace) -> PointInstance {
        PointInstance {
            direction: place.direction.map(crate::to_f32),
            color_linear: self.colours_linear[body].map(crate::to_f32),
            motion_rad_per_year: [0.0; 3],
            moves: false,
            v_mag: crate::to_f32(place.v_mag),
        }
    }

    pub(crate) fn colour_linear(&self, body: usize) -> [f64; 3] {
        self.colours_linear[body]
    }
}

fn b_v_mag(body: Body) -> f64 {
    match body {
        Body::Sun => 0.65,
        Body::Moon => 0.92,
        Body::Mercury => 0.93,
        Body::Venus => 0.82,
        Body::Mars => 1.36,
        Body::Jupiter => 0.83,
        Body::Saturn => 1.04,
        Body::Uranus => 0.56,
        Body::Neptune => 0.41,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &[u8] = include_bytes!("../../skydata/tests/data/golden.syzp");

    fn golden() -> Bodies {
        let Ok(bodies) = Pack::open(GOLDEN).and_then(|pack| from_pack(&Arc::new(pack))) else {
            panic!("the golden pack did not read");
        };
        bodies
    }

    fn places(bodies: &Bodies, unix_ms: i64) -> [Option<BodyPlace>; BODY_COUNT] {
        let ephemeris = bodies.ephemeris();
        bodies.places(&ephemeris.vantage(utc(unix_ms), crate::DEFAULT_OBSERVER))
    }

    fn points(bodies: &Bodies, unix_ms: i64) -> Vec<PointInstance> {
        places(bodies, unix_ms)
            .iter()
            .flatten()
            .enumerate()
            .map(|(body, place)| bodies.point(body, place))
            .collect()
    }

    fn utc(unix_ms: i64) -> astro::Utc {
        let Some(utc) = astro::Utc::from_unix_ms(unix_ms) else {
            panic!("{unix_ms} ms is out of range");
        };
        utc
    }

    #[test]
    fn bodies_read_the_golden_pack() {
        let bodies = golden();
        let points = points(&bodies, 1_797_105_600_000);
        assert_eq!(points.len(), BODY_COUNT);
        let [x, y, z] = points[0].direction.map(f64::from);
        assert!(
            (x + 1.0).abs() <= 1e-4 && y.abs() <= 1e-4 && z.abs() <= 1e-4,
            "{:?}",
            points[0]
        );
        assert!(points[0].v_mag < -26.0, "{:?}", points[0]);
        for point in &points {
            let [x, y, z] = point.direction.map(f64::from);
            assert!(
                ((x * x + y * y + z * z).sqrt() - 1.0).abs() <= 1e-6,
                "{point:?}"
            );
        }
    }

    #[test]
    fn bodies_place_at_the_edges_of_the_supported_years() {
        let bodies = golden();
        for unix_ms in [-2_208_988_800_000, 4_133_980_799_999] {
            let points = points(&bodies, unix_ms);
            assert_eq!(points.len(), BODY_COUNT);
            for point in points {
                assert!(point.v_mag.is_finite(), "{point:?} at {unix_ms} ms");
            }
        }
    }

    #[test]
    fn flipped_ephemeris_bytes_never_panic() {
        let read = |at: usize| {
            let mut field = [0; 8];
            field.copy_from_slice(&GOLDEN[at..at + 8]);
            usize::try_from(u64::from_le_bytes(field)).unwrap_or(usize::MAX)
        };
        let entry = 32 + 24 * 4;
        let (offset, length) = (read(entry + 8), read(entry + 16));
        for index in offset..offset + length {
            let mut pack = GOLDEN.to_vec();
            pack[index] ^= 0xFF;
            let crc = skydata::crc32(&pack[offset..offset + length]);
            pack[entry + 4..entry + 8].copy_from_slice(&crc.to_le_bytes());
            let Ok(bodies) = Pack::open(pack).and_then(|pack| from_pack(&Arc::new(pack))) else {
                continue;
            };
            for unix_ms in [-2_208_988_800_000, 4_133_980_799_999] {
                places(&bodies, unix_ms);
            }
        }
    }

    #[test]
    fn short_or_missing_series_are_rejected() {
        let Ok(pack) = Pack::open(GOLDEN) else {
            panic!("the golden pack did not open");
        };
        let pack = Arc::new(pack);
        let golden_series = || series(&pack);
        let ratio = pack.earth_moon_mass_ratio();
        let without_moon = golden_series()
            .into_iter()
            .filter(|series| series.naif_id != Body::Moon.naif_id())
            .collect();
        let late = golden_series()
            .into_iter()
            .map(|series| ChebyshevSeries {
                start_jd: series.start_jd + 1.0,
                ..series
            })
            .collect();
        for series in [without_moon, late] {
            assert!(matches!(
                ephemeris_from(ratio, series),
                Err(PackError::BadSection { kind: 4, .. })
            ));
        }
    }
}
