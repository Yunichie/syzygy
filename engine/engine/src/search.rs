use skydata::{Designation, StarFacts};

use crate::{BODY_COUNT, Core, Target};

const MAX_HITS: usize = 20;
const MAX_CHARS: usize = 64;
const GREEK: [(char, &str); 24] = [
    ('α', "alpha"),
    ('β', "beta"),
    ('γ', "gamma"),
    ('δ', "delta"),
    ('ε', "epsilon"),
    ('ζ', "zeta"),
    ('η', "eta"),
    ('θ', "theta"),
    ('ι', "iota"),
    ('κ', "kappa"),
    ('λ', "lambda"),
    ('μ', "mu"),
    ('ν', "nu"),
    ('ξ', "xi"),
    ('ο', "omicron"),
    ('π', "pi"),
    ('ρ', "rho"),
    ('σ', "sigma"),
    ('τ', "tau"),
    ('υ', "upsilon"),
    ('φ', "phi"),
    ('χ', "chi"),
    ('ψ', "psi"),
    ('ω', "omega"),
];

const ACCENTED: [(&str, &str); 20] = [
    ("àáâãäåāăąạảấầẩẫậắằẵẳặ", "a"),
    ("æ", "ae"),
    ("çćċč", "c"),
    ("ðďđḍḏḑ", "d"),
    ("èéêëēĕėęěǝəɛẹẻẽếềểễệ", "e"),
    ("ğģġ", "g"),
    ("ħḥḩẖ", "h"),
    ("ìíîïĩīĭįıḯỉị", "i"),
    ("ķ", "k"),
    ("ĺļľł", "l"),
    ("ñńņňṅ", "n"),
    ("òóôõöøōŏőơọỏốồổỗộớờởỡợ", "o"),
    ("œ", "oe"),
    ("ŕřṟ", "r"),
    ("śŝşšșṣ", "s"),
    ("ß", "ss"),
    ("ţťțṭ", "t"),
    ("ùúûüũūŭůűųưṳụủứừửữự", "u"),
    ("ýÿỳỵỷỹ", "y"),
    ("źżžẕƶ", "z"),
];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Name<'a> {
    pub(crate) id: u32,
    letters: &'a str,
    word_starts: &'a [u16],
    greek: bool,
    numbered: bool,
    comes_last: bool,
}

impl Name<'_> {
    pub(crate) fn word_count(&self) -> usize {
        self.word_starts.len()
    }

    fn order(&self, rank: usize) -> (bool, usize) {
        (self.comes_last && rank > 0, rank)
    }

    fn rank(&self, query: &str) -> Option<usize> {
        let (&first, rest) = query.as_bytes().split_first()?;
        let letters = self.letters.as_bytes();
        let is_inside = letters.iter().enumerate().any(|(at, &letter)| {
            letter == first
                && letters
                    .get(at + 1..)
                    .is_some_and(|after| after.starts_with(rest))
        });
        is_inside.then(|| self.start_rank(query).unwrap_or(3))
    }

    pub(crate) fn start_rank(&self, query: &str) -> Option<usize> {
        if self.letters == query {
            Some(0)
        } else if self.letters.starts_with(query) {
            Some(1)
        } else if self
            .word_starts
            .iter()
            .filter_map(|&start| self.letters.get(usize::from(start)..))
            .any(|word| word.starts_with(query))
        {
            Some(2)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    id: u32,
    letters_end: u32,
    words_end: u32,
    greek: bool,
    numbered: bool,
    comes_last: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Names {
    letters: String,
    word_starts: Vec<u16>,
    entries: Vec<Entry>,
}

impl Names {
    pub(crate) fn of<'a>(names: impl IntoIterator<Item = (u32, &'a str)>) -> Self {
        let mut all = Self::default();
        all.extend(names, false);
        all
    }

    fn extend<'a>(&mut self, names: impl IntoIterator<Item = (u32, &'a str)>, comes_last: bool) {
        for (id, text) in names {
            self.add(id, text, comes_last);
        }
        self.letters.shrink_to_fit();
        self.word_starts.shrink_to_fit();
        self.entries.shrink_to_fit();
    }

    fn add(&mut self, id: u32, text: &str, comes_last: bool) {
        let folded = fold(text);
        let first = self.letters.len();
        for word in folded.split(' ') {
            self.word_starts
                .extend(u16::try_from(self.letters.len() - first));
            self.letters.push_str(word);
        }
        let end = |length: usize| u32::try_from(length).unwrap_or(u32::MAX);
        self.entries.push(Entry {
            id,
            letters_end: end(self.letters.len()),
            words_end: end(self.word_starts.len()),
            greek: is_greek(&folded),
            numbered: folded.contains(char::is_numeric),
            comes_last,
        });
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = Name<'_>> {
        let starts = std::iter::once(Entry::default()).chain(self.entries.iter().copied());
        starts.zip(&self.entries).map(|(before, entry)| {
            let span = |from: u32, to: u32| from as usize..to as usize;
            let letters = span(before.letters_end, entry.letters_end);
            let words = span(before.words_end, entry.words_end);
            Name {
                id: entry.id,
                letters: self.letters.get(letters).unwrap_or_default(),
                word_starts: self.word_starts.get(words).unwrap_or_default(),
                greek: entry.greek,
                numbered: entry.numbered,
                comes_last: entry.comes_last,
            }
        })
    }
}

#[derive(Debug)]
pub(crate) struct Index {
    names: Names,
}

impl Index {
    pub(crate) fn new(core: &Core) -> Self {
        let id = |index: usize| u32::try_from(BODY_COUNT + index).ok();
        let constellations = core
            .constellations
            .names
            .iter()
            .enumerate()
            .filter_map(|(index, name)| Some((id(core.star_count() + index)?, &**name)));
        let others = core.pack.names().iter().chain(core.pack.nicknames().iter());
        let others = others.filter_map(|(index, name)| Some((id(index)?, name)));
        let first = core.star_count() + core.constellations.names.len();
        let deep_sky = core.deep_sky.names();
        let deep_sky = deep_sky.filter_map(|(index, name)| Some((id(first + index)?, name)));
        let mut names = Names::of(constellations.chain(others).chain(deep_sky));
        let stars = core.pack.star_designations().iter();
        let stars = stars.filter_map(|(at, name)| Some((id(at)?, name)));
        let asteroids = core.asteroids.iter();
        let asteroids = asteroids
            .flat_map(|asteroids| asteroids.pack().names().iter())
            .filter_map(|(at, name)| Some((core.id(Target::Asteroid(at))?, name)));
        names.extend(stars.chain(asteroids), true);
        Self { names }
    }

    #[cfg(test)]
    fn of<'a>(names: impl Iterator<Item = (u32, &'a str)>) -> Self {
        Self {
            names: Names::of(names),
        }
    }

    #[cfg(test)]
    pub(crate) fn add(&mut self, id: u32, text: &str) {
        self.names.add(id, text, false);
    }

    pub(crate) fn find(&self, core: &Core, text: &str, body_names: &[String]) -> Vec<u32> {
        let bodies = Names::of((0..).zip(body_names.iter().map(String::as_str)));
        if text.trim().is_empty() {
            return bodies.iter().map(|body| body.id).collect();
        }
        let cut: String = text.chars().take(MAX_CHARS).collect();
        let folded = fold(&cut);
        let folded = folded.strip_prefix("the ").unwrap_or(&folded);
        if let Some(star) = designation(folded).and_then(|wanted| core.find_star(wanted)) {
            return core.id(star).into_iter().collect();
        }
        let numbered = numbered_asteroid(core, folded);
        if let Some((id, true)) = numbered {
            return vec![id];
        }
        if let Some(star) = catalogue_star(core, folded) {
            return u32::try_from(BODY_COUNT + star).into_iter().collect();
        }
        let greek = is_greek(folded);
        let query = catalogue_spelling(folded.split(' ').collect());
        if query.is_empty() {
            return Vec::new();
        }
        let best = |rank: &dyn Fn(&Name) -> Option<usize>| {
            let mut hits: Vec<((bool, usize), u32)> = bodies
                .iter()
                .chain(self.names.iter())
                .filter_map(|name| Some((name.order(rank(&name)?), name.id)))
                .collect();
            hits.sort_by_key(|&(rank, _)| rank);
            let mut found = Vec::new();
            for (_, id) in hits {
                if found.len() < MAX_HITS && !found.contains(&id) {
                    found.push(id);
                }
            }
            found
        };
        let is_asteroid = |id: u32| matches!(core.target(id), Some(Target::Asteroid(_)));
        let mut hits = best(&|name| {
            name.rank(&query)
                .filter(|&rank| rank < 3 || !(greek || is_asteroid(name.id)))
        });
        let galaxy = core.galaxies.as_ref().and_then(|pack| pack.find(&cut));
        if let Some(id) = galaxy.and_then(|index| core.id(Target::Galaxy(index)))
            && !bodies
                .iter()
                .chain(self.names.iter())
                .any(|name| name.letters == query)
        {
            hits.insert(0, id);
            hits.truncate(MAX_HITS);
            return hits;
        }
        if let Some((id, _)) = numbered {
            hits.insert(hits.len().min(1), id);
            hits.truncate(MAX_HITS);
        }
        let typos = match query.chars().count() {
            0..4 => 0,
            4..8 => 1,
            _ => 2,
        };
        let is_exact = self
            .names
            .iter()
            .any(|name| name.letters == query && hits.contains(&name.id));
        if is_exact
            || !hits.iter().all(|&id| is_asteroid(id))
            || typos == 0
            || greek
            || query.chars().any(char::is_numeric)
        {
            return hits;
        }
        let mut corrected = best(&|name| {
            if name.greek || name.numbered {
                return None;
            }
            distance(&query, name.letters, typos)
                .filter(|_| hits.is_empty() || !is_asteroid(name.id))
        });
        corrected.extend(hits);
        corrected.truncate(MAX_HITS);
        corrected
    }
}

fn designation(folded: &str) -> Option<Designation> {
    if let Some(number) = folded.strip_prefix("hip") {
        return Some(Designation::Hipparcos(number.trim().parse().ok()?));
    }
    if let Some(numbers) = folded.strip_prefix("tyc") {
        let mut numbers = numbers.trim().split(' ');
        let tycho = Designation::Tycho2 {
            region: numbers.next()?.parse().ok()?,
            number: numbers.next()?.parse().ok()?,
            component: numbers.next()?.parse().ok()?,
        };
        return numbers.next().is_none().then_some(tycho);
    }
    let number = folded.strip_prefix("gaia")?.trim();
    let number = number.strip_prefix("dr3").unwrap_or(number).trim();
    Some(Designation::GaiaDr3(number.parse().ok()?))
}

fn numbered_asteroid(core: &Core, folded: &str) -> Option<(u32, bool)> {
    let (number, name) = folded.split_once(' ').unwrap_or((folded, ""));
    let number: u32 = number.parse().ok()?;
    let pack = core.asteroids.as_ref()?.pack();
    let is_wanted = |&index: &usize| {
        let asteroid = pack.asteroid(index);
        asteroid.is_some_and(|asteroid| asteroid.number == number)
    };
    let index = (0..pack.asteroid_count()).find(is_wanted)?;
    let known = pack.name(index).map(fold).unwrap_or_default();
    let id = core.id(Target::Asteroid(index))?;
    known
        .starts_with(name)
        .then_some((id, !name.is_empty() && known == name))
}

fn catalogue_star(core: &Core, folded: &str) -> Option<usize> {
    let of = |name| folded.strip_prefix(name)?.trim().parse::<u32>().ok();
    let position = |is_wanted: &dyn Fn(&StarFacts) -> bool| {
        (0..core.star_count()).find(|&index| core.star_facts(index).as_ref().is_some_and(is_wanted))
    };
    if let Some(number) = of("hd").filter(|&number| number > 0) {
        return position(&|facts| facts.hd == number);
    }
    if let Some(number) = of("hr").filter(|&number| number > 0) {
        return position(&|facts| u32::from(facts.hr) == number);
    }
    let number = of("sao").filter(|&number| number > 0)?;
    position(&|facts| facts.sao == number)
}

fn catalogue_spelling(mut query: String) -> String {
    if let Some(number) = query.strip_prefix("messier")
        && number.starts_with(char::is_numeric)
    {
        query = format!("m{number}");
    }
    let mut spelled = String::with_capacity(query.len());
    let mut letters = query.chars().peekable();
    while let Some(letter) = letters.next() {
        let leading_zero = letter == '0'
            && !spelled.is_empty()
            && !spelled.contains(char::is_numeric)
            && letters.peek().is_some_and(|next| next.is_numeric());
        if !leading_zero {
            spelled.push(letter);
        }
    }
    spelled
}

fn is_greek(folded: &str) -> bool {
    let first = folded.split(' ').next().unwrap_or_default();
    let letter = first.trim_end_matches(char::is_numeric);
    GREEK.iter().any(|&(_, name)| name == letter)
}

pub(crate) fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for letter in text.chars().flat_map(char::to_lowercase) {
        match letter {
            _ if !letter.is_ascii()
                && let Some(&(_, plain)) = ACCENTED
                    .iter()
                    .find(|(letters, _)| letters.contains(letter)) =>
            {
                folded.push_str(plain);
            }
            '¹' => folded.push('1'),
            '²' => folded.push('2'),
            '³' => folded.push('3'),
            '\''
            | '`'
            | '\u{2018}'
            | '\u{2019}'
            | '\u{2bb}'
            | '\u{2bc}'
            | '\u{300}'..='\u{36f}' => {}
            _ if letter.is_alphanumeric() => {
                match GREEK.iter().find(|&&(symbol, _)| symbol == letter) {
                    Some((_, name)) => folded.push_str(name),
                    None => folded.push(letter),
                }
            }
            _ if folded.ends_with(' ') || folded.is_empty() => {}
            _ => folded.push(' '),
        }
    }
    folded.truncate(folded.trim_end().len());
    folded
}

pub(crate) fn distance(a: &str, b: &str, limit: usize) -> Option<usize> {
    let [a_length, b_length] = [a, b].map(|text| text.chars().count());
    if a_length.abs_diff(b_length) > limit || b_length > MAX_CHARS {
        return None;
    }
    let mut rows = [std::array::from_fn(|column| column); 3];
    let [mut before_last, mut last, mut current]: [&mut [usize; MAX_CHARS + 1]; 3] =
        rows.each_mut();
    let mut a_before = None;
    let mut was_near = true;
    for (row, a_letter) in a.chars().enumerate() {
        current[0] = row + 1;
        let mut b_before = None;
        let mut is_near = row < limit;
        for (column, b_letter) in b.chars().enumerate() {
            let changed = last[column] + usize::from(a_letter != b_letter);
            let mut cost = changed.min(last[column + 1] + 1).min(current[column] + 1);
            if a_before == Some(b_letter) && b_before == Some(a_letter) {
                cost = cost.min(before_last[column - 1] + 1);
            }
            current[column + 1] = cost;
            is_near |= cost <= limit;
            b_before = Some(b_letter);
        }
        if !is_near && !was_near {
            return None;
        }
        was_near = is_near;
        std::mem::swap(&mut before_last, &mut last);
        std::mem::swap(&mut last, &mut current);
        a_before = Some(a_letter);
    }
    Some(last[b_length]).filter(|&cost| cost <= limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn golden() -> Core {
        let mut core = crate::sky::tests::golden_core();
        assert_eq!(
            core.add_deep_sky(crate::tests::mapped(crate::tests::GOLDEN_DEEP_SKY)),
            Ok(())
        );
        core
    }

    fn body_names() -> Vec<String> {
        astro::Body::ALL
            .iter()
            .map(|body| format!("{body:?}"))
            .collect()
    }

    fn find(text: &str) -> Vec<u32> {
        let core = golden();
        Index::new(&core).find(&core, text, &body_names())
    }

    #[test]
    fn folding_ignores_case_accents_and_spacing() {
        for (text, folded) in [
            ("Boötes", "bootes"),
            ("Boo\u{308}tes", "bootes"),
            ("BOÖTES", "bootes"),
            ("Barnard\u{2019}s Star", "barnards star"),
            ("Barnard's  Star ", "barnards star"),
            ("Pi¹  Ursae-Majoris", "pi1 ursae majoris"),
            ("γ² Volantis", "gamma2 volantis"),
            ("Áldu Dhanuśarāgra Yunü", "aldu dhanusaragra yunu"),
            ("المشتري", "المشتري"),
        ] {
            assert_eq!(fold(text), folded);
        }
    }

    #[test]
    fn distance_counts_swaps_once() {
        for (a, b, expected) in [
            ("betelguese", "betelgeuse", Some(1)),
            ("cassiopea", "cassiopeia", Some(1)),
            ("mars", "mats", Some(1)),
            ("sirius", "syrus", Some(2)),
            ("kitten", "sitting", None),
            ("mars", "mars", Some(0)),
            ("", "ab", Some(2)),
            ("زحل", "زحلة", Some(1)),
        ] {
            assert_eq!(distance(a, b, 2), expected, "{a} {b}");
            assert_eq!(distance(b, a, 2), expected, "{b} {a}");
        }
        let long = "a".repeat(200);
        assert_eq!(distance(&long, &long, 2), None);
    }

    #[test]
    fn better_matches_come_first() {
        let names = [
            (40, "Amarsa"),
            (30, "Tau Marsis"),
            (20, "Marsic"),
            (10, "Mars"),
        ];
        let index = Index::of(names.into_iter());
        assert_eq!(index.find(&golden(), "mars", &[]), [10, 20, 30, 40]);
    }

    #[test]
    fn ties_go_to_bodies_constellations_then_bright_stars() {
        let core = golden();
        let ties = Index::of([(100, "Marsa"), (9, "Marsb"), (12, "Marsc")].into_iter());
        assert_eq!(ties.find(&core, "mars", &body_names()), [3, 100, 9, 12]);
        let ids: Vec<u32> = Index::new(&core).names.iter().map(|name| name.id).collect();
        assert_eq!(
            ids,
            [
                13, 14, 9, 10, 9, 14, 15, 16, 18, 15, 15, 16, 16, 16, 17, 18, 19, 9, 9
            ]
        );
    }

    #[test]
    fn finds_catalogue_numbers() {
        for text in ["hip32349", "HIP 32349", "hip  32349", "HIP-32349"] {
            assert_eq!(find(text), [9], "{text}");
        }
        for text in ["TYC 4628-237-1", "tyc4628 237 1"] {
            assert_eq!(find(text), [11], "{text}");
        }
        for text in [
            "HD 48915",
            "hr2491",
            "SAO 151881",
            "α CMa",
            "alpha cma",
            "9 CMa",
        ] {
            assert_eq!(find(text), [9], "{text}");
        }
        assert_eq!(find("HD 7"), [11]);
        for text in ["HD 0", "HR 0", "SAO 0", "HD", "HD 8"] {
            assert_eq!(find(text), Vec::<u32>::new(), "{text}");
        }
        for text in ["gaia dr3 3", "Gaia 3", "GaiaDR3 3"] {
            assert_eq!(find(text), [12], "{text}");
        }
    }

    #[test]
    fn every_way_to_write_a_messier_number() {
        for text in [
            "m202",
            "M 202",
            "messier 202",
            "Messier202",
            "ngc9002",
            "NGC 09002",
            "Test Galaxy",
            "m203",
        ] {
            assert_eq!(find(text).first(), Some(&16), "{text}");
        }
    }

    #[test]
    fn a_zero_inside_a_name_is_kept() {
        let index = Index::of([(10, "NGC 4656 NED01")].into_iter());
        for text in ["NGC 4656 NED01", "ngc 04656 ned01"] {
            assert_eq!(index.find(&golden(), text, &[]), [10], "{text}");
        }
    }

    #[test]
    fn an_exact_number_comes_first() {
        assert_eq!(find("m 20"), [15, 16]);
        assert_eq!(find("NGC 9001"), [15]);
        let index = Index::of([(20, "NGC 2240"), (10, "NGC 224")].into_iter());
        assert_eq!(index.find(&golden(), "ngc 224", &[]), [10, 20]);
    }

    #[test]
    fn typos_ignore_catalogue_numbers() {
        assert_eq!(find("tset galaxy"), [16]);
        assert_eq!(find("ngz 9002"), [0_u32; 0]);
        let index = Index::of([(20, "NGC 1"), (10, "Nora")].into_iter());
        assert_eq!(index.find(&golden(), "ngca", &[]), [0_u32; 0]);
        assert_eq!(index.find(&golden(), "nora", &[]), [10]);
    }

    #[test]
    fn constellations_come_before_their_nebulae() {
        assert_eq!(find("b"), [13, 10, 18]);
    }

    #[test]
    fn numbers_are_never_guessed() {
        for text in [
            "HIP 3234",
            "HIP 32348",
            "HIP 323490",
            "HIP 0",
            "HIP 99999999999999999999",
            "TYC 1-2",
            "TYC 4628-237-1-1",
            "TYC 4628-237-2",
            "gaia dr3",
            "32349",
        ] {
            assert_eq!(find(text), [0_u32; 0], "{text}");
        }
    }

    #[test]
    fn typos_only_when_nothing_matches() {
        assert_eq!(find("siriu"), [9]);
        assert_eq!(find("sirus"), [9]);
        assert_eq!(find("Barnrads Star"), [10]);
        assert_eq!(find("mats"), [3]);
        for text in ["sir1us", "srs", "xyzzy"] {
            assert_eq!(find(text), [0_u32; 0], "{text}");
        }
    }

    #[test]
    fn a_bare_number_finds_catalogue_objects_before_flamsteed_stars() {
        let mut names = Names::default();
        let stars = [(10, "42 Orionis"), (20, "χ Per"), (10, "42 Ori")];
        names.extend(stars, true);
        let clusters = [(30, "M 42"), (40, "NGC 42"), (50, "Chi Persei Cluster")];
        names.extend(clusters, false);
        let index = Index { names };
        let core = golden();
        assert_eq!(index.find(&core, "42", &[]), [30, 40, 10]);
        assert_eq!(index.find(&core, "42 ori", &[]), [10]);
        assert_eq!(index.find(&core, "chi per", &[]), [20, 50]);
    }

    #[test]
    fn a_greek_letter_never_finds_another_star() {
        let index = Index::of(
            [
                (10, "Eta Orionis"),
                (20, "Theta Carinae"),
                (30, "Alpha Arae"),
                (40, "T Lyrae"),
                (50, "Pi¹ Ursae Majoris"),
            ]
            .into_iter(),
        );
        for text in [
            "beta orionis",
            "β Orionis",
            "betta orionis",
            "eta carinae",
            "alpha lyrae",
            "xi lyrae",
            "phi1 ursae majoris",
        ] {
            assert_eq!(index.find(&golden(), text, &[]), [0_u32; 0], "{text}");
        }
        for (text, id) in [
            ("eta orionis", 10),
            ("η Ori", 10),
            ("Θ carinae", 20),
            ("pi1 ursae", 50),
            ("orionis", 10),
        ] {
            assert_eq!(index.find(&golden(), text, &[]), [id], "{text}");
        }
    }

    #[test]
    fn nicknames_from_the_pack_are_found() {
        for (text, id) in [
            ("dog star", 9),
            ("dog st", 9),
            ("Dog Satr", 9),
            ("the Hunter", 14),
            ("the Moon", 8),
        ] {
            assert_eq!(find(text), [id], "{text}");
        }
    }

    #[test]
    fn an_object_with_two_matching_names_is_listed_once() {
        let index = Index::of(
            [
                (10, "Scorpius"),
                (20, "Beta Scorpii"),
                (50, "Rigil Kentaurus"),
                (10, "Scorpio"),
                (50, "Alpha Centauri"),
            ]
            .into_iter(),
        );
        assert_eq!(index.find(&golden(), "scorp", &[]), [10, 20]);
        assert_eq!(index.find(&golden(), "α Cen", &[]), [50]);
        assert_eq!(index.find(&golden(), "beta centauri", &[]), [0_u32; 0]);
    }

    #[test]
    fn closer_typos_come_first() {
        let index = Index::of([(20, "Betelgxxse"), (10, "Betelgeuse")].into_iter());
        assert_eq!(index.find(&golden(), "betelguese", &[]), [10, 20]);
    }

    #[test]
    fn bodies_match_in_the_shells_language() {
        let core = golden();
        let index = Index::new(&core);
        let mut names = body_names();
        names[4] = "Júpiter".to_owned();
        assert_eq!(index.find(&core, "jupiter", &names), [4]);
        names[4] = "المشتري".to_owned();
        assert_eq!(index.find(&core, "المشت", &names), [4]);
    }

    #[test]
    fn empty_text_lists_the_bodies() {
        for text in ["", "   "] {
            assert_eq!(find(text), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
        }
    }

    #[test]
    fn odd_input_is_harmless() {
        let long = "a".repeat(10_000);
        let wide = "γ".repeat(64);
        for text in ["🔭", "---", "'", "\u{301}", &long, &wide, "\0", "İ"] {
            assert!(find(text).len() <= MAX_HITS, "{text}");
        }
        for text in ["🔭", "---", "'", "\u{301}"] {
            assert_eq!(find(text), [0_u32; 0], "{text}");
        }
        let many: Vec<String> = (0..100).map(|index| format!("Star {index}")).collect();
        let index = Index::of((100..).zip(many.iter().map(String::as_str)));
        assert_eq!(index.find(&golden(), "star", &[]).len(), MAX_HITS);
    }
}
