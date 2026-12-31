use crate::camera::smooth;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Atmosphere,
    Ground,
    Names,
    Constellations,
    MilkyWay,
    DeepSky,
    AzimuthalGrid,
    EquatorialGrid,
    Night,
    FaintStars,
    Satellites,
    SatelliteTime,
}

#[derive(Clone, Copy, Debug)]
struct Fade {
    on: bool,
    share: f64,
    length_s: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Fades {
    fades: [Fade; 12],
    last_ns: Option<u64>,
}

impl Fades {
    pub(crate) fn new() -> Self {
        let fade = |on, length_s| Fade {
            on,
            share: f64::from(u8::from(on)),
            length_s,
        };
        Self {
            fades: [
                fade(true, 1.4),
                fade(true, 0.9),
                fade(true, 0.35),
                fade(true, 0.8),
                fade(true, 1.0),
                fade(true, 0.9),
                fade(false, 0.7),
                fade(false, 0.7),
                fade(false, 0.5),
                fade(false, 0.4),
                fade(true, 0.9),
                fade(true, 0.35),
            ],
            last_ns: None,
        }
    }

    pub(crate) fn set(&mut self, layer: Layer, on: bool, animated: bool) {
        let fade = &mut self.fades[layer as usize];
        fade.on = on;
        if !animated {
            fade.share = f64::from(u8::from(on));
        }
    }

    pub(crate) fn step(&mut self, now_ns: u64) {
        let dt_s = now_ns.saturating_sub(self.last_ns.unwrap_or(now_ns)) as f64 / 1e9;
        for fade in &mut self.fades {
            let by = dt_s / fade.length_s;
            fade.share = if fade.on {
                (fade.share + by).min(1.0)
            } else {
                (fade.share - by).max(0.0)
            };
        }
        self.last_ns = self.is_moving().then_some(now_ns);
    }

    pub(crate) fn settled(mut self) -> Self {
        for fade in &mut self.fades {
            fade.share = f64::from(u8::from(fade.on));
        }
        self
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.fades
            .iter()
            .any(|fade| (fade.on && fade.share < 1.0) || (!fade.on && fade.share > 0.0))
    }

    pub(crate) fn amount(&self, layer: Layer) -> f64 {
        smooth(self.fades[layer as usize].share)
    }

    pub(crate) fn shows(&self, layer: Layer) -> bool {
        self.fades[layer as usize].share > 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_layer_moves_smoothly_and_ends() {
        let mut fades = Fades::new();
        fades.set(Layer::AzimuthalGrid, true, true);
        let mut last = 0.0;
        for step in 0..=70 {
            assert!(fades.is_moving(), "{step}");
            fades.step(5_000 * MS + step * 10 * MS);
            let amount = fades.amount(Layer::AzimuthalGrid);
            assert!((last..last + 0.03).contains(&amount), "{step}: {amount}");
            last = amount;
        }
        fades.step(5_800 * MS);
        assert!(!fades.is_moving() && fades.amount(Layer::AzimuthalGrid) >= 1.0);
    }

    #[test]
    fn a_layer_turned_back_halfway_never_jumps() {
        let mut fades = Fades::new();
        fades.set(Layer::Ground, false, true);
        fades.step(0);
        fades.step(400 * MS);
        let halfway = fades.amount(Layer::Ground);
        assert!((0.1..0.9).contains(&halfway));
        fades.set(Layer::Ground, true, true);
        assert!((fades.amount(Layer::Ground) - halfway).abs() <= 1e-12);
        fades.step(410 * MS);
        assert!((halfway..halfway + 0.03).contains(&fades.amount(Layer::Ground)));
        fades.step(900 * MS);
        assert!(!fades.is_moving());
    }

    #[test]
    fn a_long_rest_before_a_switch_does_not_skip_it() {
        let mut fades = Fades::new();
        fades.step(0);
        fades.set(Layer::Names, false, true);
        fades.step(60_000 * MS);
        assert!(fades.amount(Layer::Names) >= 1.0);
    }

    #[test]
    fn switching_without_animation_is_instant() {
        let mut fades = Fades::new();
        fades.set(Layer::Night, true, false);
        assert!(!fades.is_moving() && fades.amount(Layer::Night) >= 1.0);
    }
}
