const MS_PER_DAY: i64 = 86_400_000;
const UNIX_EPOCH_JD: f64 = 2_440_587.5;
const FIRST_UNIX_MS: i64 = -2_208_988_800_000;
const END_UNIX_MS: i64 = 4_133_980_800_000;
const TT_MINUS_UTC_DAYS: f64 = 69.184 / 86_400.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Utc {
    jd_whole: f64,
    jd_fraction: f64,
}

impl Utc {
    pub fn from_unix_ms(unix_ms: i64) -> Option<Utc> {
        if !(FIRST_UNIX_MS..END_UNIX_MS).contains(&unix_ms) {
            return None;
        }
        Some(Utc {
            jd_whole: UNIX_EPOCH_JD + unix_ms.div_euclid(MS_PER_DAY) as f64,
            jd_fraction: unix_ms.rem_euclid(MS_PER_DAY) as f64 / MS_PER_DAY as f64,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ut1 {
    pub(crate) jd_whole: f64,
    pub(crate) jd_fraction: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tt {
    pub(crate) jd_whole: f64,
    pub(crate) jd_fraction: f64,
}

pub(crate) fn ut1_from_utc(utc: Utc) -> Ut1 {
    Ut1 {
        jd_whole: utc.jd_whole,
        jd_fraction: utc.jd_fraction,
    }
}

pub(crate) fn tt_from_utc(utc: Utc) -> Tt {
    Tt {
        jd_whole: utc.jd_whole,
        jd_fraction: utc.jd_fraction + TT_MINUS_UTC_DAYS,
    }
}
