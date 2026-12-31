use std::f64::consts::TAU;

use almanac::{Curve, Events, MoonPhase};
use astro::{Body, Observer};
use skydata::Designation;

use crate::select::Target;
use crate::sky::Sky;
use crate::{Core, StarIdentity, satellites};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Distance {
    LightYears { value: f64, exact: bool },
    Kilometres(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SatelliteFacts {
    pub height_km: f64,
    pub launch_year: u16,
    pub orbit_unix_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Details<'a> {
    pub ra_rad: f64,
    pub dec_rad: f64,
    pub distance: Option<Distance>,
    pub spectral_type: Option<&'a str>,
    pub size_rad: Option<f64>,
    pub lit: Option<f64>,
    pub phase: Option<MoonPhase>,
    pub other_names: Vec<String>,
    pub pass: Events,
    pub curve: Option<Curve>,
    pub satellite: Option<SatelliteFacts>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Outlook {
    of: (Target, i64, Observer),
    pass: Events,
    curve: Option<Curve>,
    phase: Option<MoonPhase>,
}

impl Sky {
    fn refresh_outlook(&mut self, target: Target, shown_ms: i64) {
        let from_ms = self.events_from_ms().unwrap_or(shown_ms);
        let of = (target, from_ms, self.observer());
        let is_fresh = |outlook: &Outlook| {
            let fits = |curve: Curve| (curve.fits.from_ms..curve.fits.until_ms).contains(&shown_ms);
            outlook.of == of && (self.is_time_gliding() || outlook.curve.is_none_or(fits))
        };
        if self.outlook.as_ref().is_some_and(is_fresh) {
            return;
        }
        let sight = self.sight(target);
        let ephemeris = self.core().bodies.ephemeris();
        self.outlook = Some(Outlook {
            of,
            pass: sight.map_or_else(Events::default, |sight| {
                almanac::pass(ephemeris, sight, self.observer(), shown_ms)
            }),
            curve: sight
                .and_then(|sight| almanac::curve(ephemeris, sight, self.observer(), shown_ms)),
            phase: (target == Target::Body(Body::Moon))
                .then(|| almanac::tonights_moon_phase(ephemeris, self.observer(), shown_ms))
                .flatten(),
        });
    }

    pub fn details(&mut self) -> Option<Details<'_>> {
        let target = self.selection()?;
        let (icrs, _) = self.place(target)?;
        let shown_ms = self.time().unix_ms;
        self.refresh_outlook(target, shown_ms);
        let Outlook {
            pass, curve, phase, ..
        } = self.outlook?;
        let equator = astro::equator_from_icrs(astro::Utc::clamped(shown_ms));
        let [x, y, z] = astro::rotate(equator, icrs);
        let mut details = Details {
            ra_rad: y.atan2(x).rem_euclid(TAU),
            dec_rad: z.clamp(-1.0, 1.0).asin(),
            distance: None,
            spectral_type: None,
            size_rad: None,
            lit: None,
            phase,
            other_names: Vec::new(),
            pass,
            curve,
            satellite: None,
        };
        match target {
            Target::Body(body) => {
                let place = self.body_place(body)?;
                let from_sun = astro::dot(place.from_sun, place.from_sun).sqrt();
                let towards = astro::dot(place.from_sun, place.direction) / from_sun;
                details.distance = Some(Distance::Kilometres(place.distance_au * astro::AU_KM));
                details.size_rad = Some(2.0 * place.radius_rad);
                details.lit = (body != Body::Sun).then_some(f64::midpoint(1.0, towards));
            }
            Target::Asteroid(index) => {
                let place = self.asteroid_place(index)?;
                details.distance = Some(Distance::Kilometres(place.distance_au * astro::AU_KM));
            }
            Target::Star(index) => {
                let core = self.core();
                let facts = core.star_facts(index)?;
                details.distance = facts.distance_ly.map(|value| Distance::LightYears {
                    value: value.into(),
                    exact: facts.exact,
                });
                details.spectral_type = facts
                    .spectral_type
                    .and_then(|at| core.pack.spectral_types().get(usize::from(at)))
                    .map(|(_, name)| name);
                details.other_names = other_star_names(core, index)?;
            }
            Target::DeepSky(index) => {
                let known = self.core().deep_sky(index)?;
                details.size_rad = known.object.major_rad;
                let titles = usize::from(known.name.is_none());
                let others = known.designations.iter().skip(titles);
                details.other_names = others.map(|&name| name.to_owned()).collect();
            }
            Target::Galaxy(index) => details.size_rad = self.core().galaxy(index)?.major_rad,
            Target::Satellite(index) => {
                let place = satellites::place(self.core(), &self.scene, index)?.place;
                let (satellite, _) = self.core().satellite(index)?;
                details.distance = Some(Distance::Kilometres(place.distance_km));
                details.satellite = Some(SatelliteFacts {
                    height_km: place.height_km,
                    launch_year: satellite.launch_year,
                    orbit_unix_ms: satellite.elements.epoch_unix_us.div_euclid(1_000),
                });
            }
            Target::Constellation(_) | Target::FaintStar(_) => {}
        }
        Some(details)
    }
}

fn other_star_names(core: &Core, index: usize) -> Option<Vec<String>> {
    let StarIdentity { designation, name } = core.star(index)?;
    let facts = core.star_facts(index)?;
    let known = core.pack.star_designations().of(index);
    let mut names: Vec<String> = known.map(str::to_owned).collect();
    let mut add = |catalogue: &str, number: u32| {
        if number > 0 {
            names.push(format!("{catalogue} {number}"));
        }
    };
    add("HD", facts.hd);
    add("HR", facts.hr.into());
    if name.is_some()
        && let Designation::Hipparcos(number) = designation
    {
        add("HIP", number);
    }
    add("SAO", facts.sao);
    Some(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky::tests::{golden_core, wall_at};
    use crate::{Command, DEFAULT_OBSERVER};

    fn selected(target: Target) -> Sky {
        let mut core = golden_core();
        assert!(
            core.add_deep_sky(crate::tests::mapped(crate::tests::GOLDEN_DEEP_SKY))
                .is_ok()
        );
        let Some(id) = core.id(target) else {
            panic!("{target:?} has no id");
        };
        let mut sky = Sky::new(core, 1080, 2400, 2.625, wall_at(0), DEFAULT_OBSERVER);
        sky.handle(Command::SelectObject { id });
        assert!(sky.frame(0, wall_at(0)).is_some());
        sky
    }

    fn details(sky: &mut Sky) -> Details<'_> {
        let Some(details) = sky.details() else {
            panic!("nothing is selected");
        };
        details
    }

    #[test]
    fn a_star_lists_its_facts_and_other_names() {
        let mut sky = selected(Target::Star(0));
        let sirius = details(&mut sky);
        assert_eq!(
            sirius.distance,
            Some(Distance::LightYears {
                value: 8.5,
                exact: true
            })
        );
        assert_eq!(sirius.spectral_type, Some("A0m"));
        assert_eq!(
            sirius.other_names,
            [
                "α CMa",
                "9 CMa",
                "HD 48915",
                "HR 2491",
                "HIP 32349",
                "SAO 151881"
            ]
        );
        assert_eq!((sirius.size_rad, sirius.lit), (None, None));
    }

    #[test]
    fn an_unnamed_star_does_not_repeat_its_title() {
        let mut sky = selected(Target::Star(3));
        let star = details(&mut sky);
        assert_eq!((star.distance, star.spectral_type), (None, None));
        assert!(star.other_names.is_empty(), "{:?}", star.other_names);
        let mut sky = selected(Target::Star(2));
        assert_eq!(details(&mut sky).other_names, ["HD 7"]);
    }

    #[test]
    fn a_body_has_a_size_a_distance_and_a_lit_share() {
        for (body, has_lit) in [
            (Body::Sun, false),
            (Body::Moon, true),
            (Body::Jupiter, true),
        ] {
            let mut sky = selected(Target::Body(body));
            let found = details(&mut sky);
            assert!(found.size_rad.is_some_and(|size| size > 0.0), "{found:?}");
            assert!(matches!(found.distance, Some(Distance::Kilometres(km)) if km > 1e5));
            assert_eq!(found.lit.is_some(), has_lit);
            assert_eq!(found.phase.is_some(), body == Body::Moon);
            assert!(found.lit.is_none_or(|lit| (0.0..=1.0).contains(&lit)));
            assert!(found.other_names.is_empty());
        }
    }

    #[test]
    fn other_objects_keep_only_their_own_facts() {
        let mut sky = selected(Target::DeepSky(1));
        let galaxy = details(&mut sky);
        assert_eq!(galaxy.other_names, ["M 202", "NGC 9002", "M 203"]);
        assert!(galaxy.size_rad.is_some() && galaxy.distance.is_none());
        let mut sky = selected(Target::DeepSky(2));
        assert!(details(&mut sky).other_names.is_empty());
        let mut sky = selected(Target::Constellation(1));
        let orion = details(&mut sky);
        assert!(orion.other_names.is_empty() && orion.size_rad.is_none());
        assert!(orion.curve.is_some());
    }

    #[test]
    fn nothing_selected_has_no_details() {
        let mut sky = Sky::new(golden_core(), 100, 100, 1.0, wall_at(0), DEFAULT_OBSERVER);
        assert_eq!(sky.details(), None);
    }

    #[test]
    fn the_outlook_is_kept_until_it_ages() {
        let mut sky = selected(Target::Star(0));
        let first = details(&mut sky).pass;
        let Some(Outlook { of, .. }) = sky.outlook else {
            panic!("no outlook was kept");
        };
        for minute in 1..10 {
            sky.frame(minute, wall_at(0) + minute.cast_signed() * 60_000);
            assert_eq!(details(&mut sky).pass, first);
            assert!(sky.outlook.is_some_and(|outlook| outlook.of == of));
        }
        sky.handle(Command::SetObserver {
            observer: Observer {
                latitude_rad: 0.2,
                longitude_east_rad: 0.0,
            },
        });
        sky.frame(10, wall_at(0));
        assert_ne!(details(&mut sky).pass, first);
    }
}
