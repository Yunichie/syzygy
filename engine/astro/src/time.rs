const MS_PER_DAY: i64 = 86_400_000;
const US_PER_DAY: i64 = 1_000 * MS_PER_DAY;
pub(crate) const MINUTES_PER_DAY: f64 = 1_440.0;
const UNIX_EPOCH_JD: f64 = 2_440_587.5;
const TT_MINUS_TAI_S: f64 = 32.184;
const LEAP_SECOND_UNIX_DAYS: [f64; 28] = [
    730.0, 912.0, 1096.0, 1461.0, 1826.0, 2191.0, 2557.0, 2922.0, 3287.0, 3652.0, 4199.0, 4564.0,
    4929.0, 5660.0, 6574.0, 7305.0, 7670.0, 8217.0, 8582.0, 8947.0, 9496.0, 10043.0, 10592.0,
    13149.0, 14245.0, 15522.0, 16617.0, 17167.0,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Utc {
    jd_whole: f64,
    jd_fraction: f64,
}

impl Utc {
    pub const RANGE_UNIX_MS: std::ops::Range<i64> = -2_208_988_800_000..4_133_980_800_000;

    pub fn from_unix_ms(unix_ms: i64) -> Option<Utc> {
        Self::RANGE_UNIX_MS
            .contains(&unix_ms)
            .then(|| Self::clamped(unix_ms))
    }

    pub fn clamped(unix_ms: i64) -> Utc {
        let unix_ms = unix_ms.clamp(Self::RANGE_UNIX_MS.start, Self::RANGE_UNIX_MS.end - 1);
        Utc {
            jd_whole: UNIX_EPOCH_JD + unix_ms.div_euclid(MS_PER_DAY) as f64,
            jd_fraction: unix_ms.rem_euclid(MS_PER_DAY) as f64 / MS_PER_DAY as f64,
        }
    }

    pub(crate) fn minutes_since(self, unix_us: i64) -> f64 {
        let days = self.jd_whole - UNIX_EPOCH_JD - unix_us.div_euclid(US_PER_DAY) as f64;
        let part = self.jd_fraction - unix_us.rem_euclid(US_PER_DAY) as f64 / US_PER_DAY as f64;
        (days + part) * MINUTES_PER_DAY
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

fn delta_t_s(jd: f64) -> f64 {
    let y = 2000.0 + (jd - 2_451_545.0) / 365.25;
    if y < 1920.0 {
        let t = y - 1900.0;
        -2.79 + t * (1.494_119 + t * (-0.059_893_9 + t * (0.006_196_6 - 0.000_197 * t)))
    } else if y < 1941.0 {
        let t = y - 1920.0;
        21.20 + t * (0.844_93 + t * (-0.076_100 + 0.002_093_6 * t))
    } else if y < 1961.0 {
        let t = y - 1950.0;
        29.07 + 0.407 * t - t * t / 233.0 + t * t * t / 2547.0
    } else {
        let t = y - 1975.0;
        45.45 + 1.067 * t - t * t / 260.0 - t * t * t / 718.0
    }
}

fn tt_minus_utc_s(utc: Utc) -> f64 {
    let unix_day = utc.jd_whole - UNIX_EPOCH_JD;
    if unix_day < LEAP_SECOND_UNIX_DAYS[0] {
        return delta_t_s(utc.jd_whole + utc.jd_fraction);
    }
    let tai_minus_utc_s =
        10.0 + LEAP_SECOND_UNIX_DAYS.partition_point(|&day| day <= unix_day) as f64 - 1.0;
    TT_MINUS_TAI_S + tai_minus_utc_s
}

pub fn tdb_jd(utc: Utc) -> f64 {
    let tt = tt_from_utc(utc);
    tt.jd_whole + tt.jd_fraction
}

pub(crate) fn tt_from_utc(utc: Utc) -> Tt {
    Tt {
        jd_whole: utc.jd_whole,
        jd_fraction: utc.jd_fraction + tt_minus_utc_s(utc) / 86_400.0,
    }
}
