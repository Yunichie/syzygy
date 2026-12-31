use skydata::{Designation, StarCatalogue};

use crate::satellites::Satellites;
use crate::{BODY_COUNT, Core, Target};

const MAX_HITS: usize = 20;
const STATION_NAMES: [(u32, &str); 6] = [
    (25_544, "ISS"),
    (25_544, "Space Station"),
    (25_544, "International Space Station"),
    (48_274, "Tiangong"),
    (48_274, "Chinese Space Station"),
    (48_274, "CSS"),
];
const MAX_CHARS: usize = 64;
const INSIDE_RANK: usize = 3;
const LAST_ORDER: usize = 4;
const BLOCK_LEN: usize = 64;
const GATHER_BITS: u64 = 0x0102_0408_1020_4080;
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
    start: usize,
    letters: &'a str,
    comes_last: bool,
}

impl Name<'_> {
    fn order(&self, rank: usize) -> usize {
        if self.comes_last && rank > 0 {
            LAST_ORDER + rank
        } else {
            rank
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Best {
    ids: [Vec<u32>; 2 * LAST_ORDER],
}

impl Best {
    fn is_open(&self, order: usize) -> bool {
        let mut before = self.ids.iter().take(order + 1);
        before.all(|ids| ids.len() < MAX_HITS)
    }

    pub(crate) fn add(&mut self, order: usize, id: u32) {
        if self.is_open(order)
            && let Some(ids) = self.ids.get_mut(order)
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }

    pub(crate) fn into_ids(self) -> Vec<u32> {
        let mut found = Vec::new();
        for id in self.ids.into_iter().flatten() {
            if found.len() < MAX_HITS && !found.contains(&id) {
                found.push(id);
            }
        }
        found
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    id: u32,
    letters_end: u32,
    comes_last: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Names {
    letters: String,
    word_starts: Vec<u64>,
    entries: Vec<Entry>,
    folded: String,
}

impl Names {
    #[cfg(test)]
    pub(crate) fn of<'a>(names: impl IntoIterator<Item = (u32, &'a str)>) -> Self {
        let mut all = Self::default();
        all.extend(names, false);
        all
    }

    fn extend<'a>(&mut self, names: impl IntoIterator<Item = (u32, &'a str)>, comes_last: bool) {
        for (id, text) in names {
            self.add(id, text, comes_last);
        }
    }

    pub(crate) fn add(&mut self, id: u32, text: &str, comes_last: bool) {
        self.folded.clear();
        fold_into(text, &mut self.folded);
        for word in self.folded.split(' ') {
            let at = self.letters.len();
            self.letters.push_str(word);
            let blocks = self.letters.len().div_ceil(BLOCK_LEN);
            self.word_starts.resize(blocks, 0);
            if let Some(starts) = self.word_starts.get_mut(at / BLOCK_LEN) {
                *starts |= 1 << (at % BLOCK_LEN);
            }
        }
        self.entries.push(Entry {
            id,
            letters_end: u32::try_from(self.letters.len()).unwrap_or(u32::MAX),
            comes_last,
        });
    }

    pub(crate) fn shrink(&mut self) {
        self.letters.shrink_to_fit();
        self.word_starts.shrink_to_fit();
        self.entries.shrink_to_fit();
        self.folded = String::new();
    }

    fn iter(&self) -> impl Iterator<Item = Name<'_>> {
        (0..self.entries.len()).filter_map(|index| self.name(index))
    }

    fn name(&self, index: usize) -> Option<Name<'_>> {
        let entry = self.entries.get(index)?;
        let before = index.checked_sub(1).and_then(|at| self.entries.get(at));
        let start = before.map_or(0, |before| before.letters_end as usize);
        Some(Name {
            id: entry.id,
            start,
            letters: self.letters.get(start..entry.letters_end as usize)?,
            comes_last: entry.comes_last,
        })
    }

    pub(crate) fn find(
        &self,
        query: &str,
        best: &mut Best,
        inside: bool,
        order: impl Fn(&Name, usize) -> Option<usize>,
    ) {
        let (letters, query) = (self.letters.as_bytes(), query.as_bytes());
        let mut index = 0;
        for (block, &starts) in self.word_starts.iter().enumerate() {
            let first = block * BLOCK_LEN;
            let is_wanted_inside = inside && best.is_open(INSIDE_RANK);
            let mut found = if is_wanted_inside { u64::MAX } else { starts };
            for (at, &letter) in query.iter().enumerate().take(2) {
                let letters = letters.get(first + at..).unwrap_or_default();
                let block = letters.first_chunk().copied().unwrap_or_else(|| {
                    std::array::from_fn(|at| letters.get(at).copied().unwrap_or(0))
                });
                found &= places(&block, letter);
            }
            while found != 0 {
                let bit = found.trailing_zeros();
                let at = first + bit as usize;
                found &= found - 1;
                let rest = letters.get(at..).unwrap_or_default();
                if !rest.starts_with(query) {
                    continue;
                }
                let entries = self.entries.get(index..).unwrap_or_default();
                index += entries
                    .iter()
                    .take_while(|entry| entry.letters_end as usize <= at)
                    .count();
                let Some(name) = self.name(index) else {
                    return;
                };
                if name.letters.len() < at - name.start + query.len() {
                    continue;
                }
                let rank = if at == name.start {
                    usize::from(name.letters.len() != query.len())
                } else if starts >> bit & 1 == 1 {
                    2
                } else {
                    INSIDE_RANK
                };
                if let Some(order) = order(&name, rank) {
                    best.add(order, name.id);
                }
            }
        }
    }

    pub(crate) fn words<'a>(&self, name: &Name<'a>) -> impl Iterator<Item = &'a str> {
        let is_start = |&at: &usize| {
            let at = name.start + at;
            let starts = self.word_starts.get(at / BLOCK_LEN);
            starts.is_some_and(|starts| starts >> (at % BLOCK_LEN) & 1 == 1)
        };
        let ends = (1..name.letters.len()).filter(is_start);
        let ends = ends.chain([name.letters.len()]);
        ends.scan(0, |start, end| {
            name.letters.get(std::mem::replace(start, end)..end)
        })
    }
}

fn places(letters: &[u8; BLOCK_LEN], wanted: u8) -> u64 {
    let same: [u8; BLOCK_LEN] = std::array::from_fn(|at| u8::from(letters[at] == wanted));
    let groups = same.as_chunks().0.iter().enumerate();
    groups.fold(0, |found, (group, same)| {
        let bits = u64::from_le_bytes(*same).wrapping_mul(GATHER_BITS) >> 56;
        found | bits << (8 * group)
    })
}

#[derive(Debug)]
pub(crate) struct Index {
    names: Names,
    satellites: Names,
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
        let mut names = Names::default();
        let known = core.satellites.iter().map(Satellites::pack);
        let stations = known.clone().flat_map(|pack| {
            let known = STATION_NAMES.into_iter();
            known.filter_map(|(number, name)| Some((pack.find(number)?, name)))
        });
        let satellite_id =
            |(at, name)| -> Option<(u32, &str)> { Some((core.id(Target::Satellite(at))?, name)) };
        let first_names = constellations.chain(others).chain(deep_sky);
        names.extend(first_names.chain(stations.filter_map(satellite_id)), false);
        let stars = core.pack.star_designations().iter();
        let stars = stars.filter_map(|(at, name)| Some((id(at)?, name)));
        let asteroids = core.asteroids.iter();
        let asteroids = asteroids
            .flat_map(|asteroids| asteroids.pack().names().iter())
            .filter_map(|(at, name)| Some((core.id(Target::Asteroid(at))?, name)));
        names.extend(stars.chain(asteroids), true);
        names.shrink();
        let mut satellites = Names::default();
        let listed = known.flat_map(|pack| pack.names().iter());
        satellites.extend(listed.filter_map(satellite_id), false);
        satellites.shrink();
        Self { names, satellites }
    }

    #[cfg(test)]
    fn of<'a>(names: impl Iterator<Item = (u32, &'a str)>) -> Self {
        Self {
            names: Names::of(names),
            satellites: Names::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn add(&mut self, id: u32, text: &str) {
        self.names.add(id, text, false);
    }

    pub(crate) fn find(&self, core: &Core, text: &str, body_names: &[String]) -> Vec<u32> {
        let bodies = (0..).zip(body_names.iter().map(String::as_str));
        if text.trim().is_empty() {
            return bodies.map(|(id, _)| id).collect();
        }
        let cut: String = text.chars().take(MAX_CHARS).collect();
        let folded = fold(&cut);
        let folded = folded.strip_prefix("the ").unwrap_or(&folded);
        let mut hits = self.find_fixed(core, &cut, folded, bodies);
        let mut best = Best::default();
        let query: String = folded.split(' ').collect();
        if !query.is_empty() {
            self.satellites
                .find(&query, &mut best, true, |_, rank| Some(rank));
        }
        let satellites = core.satellites.as_ref();
        let numbered = satellites.and_then(|known| known.pack().find(folded.parse().ok()?));
        let numbered = numbered.and_then(|index| core.id(Target::Satellite(index)));
        for id in best.into_ids() {
            if hits.len() < MAX_HITS && !hits.contains(&id) {
                hits.push(id);
            }
        }
        if let Some(id) = numbered.filter(|id| !hits.contains(id)) {
            hits.truncate(MAX_HITS - 1);
            hits.push(id);
        }
        hits
    }

    fn find_fixed<'a>(
        &self,
        core: &Core,
        cut: &str,
        folded: &str,
        bodies: impl Iterator<Item = (u32, &'a str)>,
    ) -> Vec<u32> {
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
        let mut body_index = Names::default();
        body_index.extend(bodies, false);
        let indexes = [&body_index, &self.names];
        let is_asteroid = |id: u32| matches!(core.target(id), Some(Target::Asteroid(_)));
        let mut best = Best::default();
        for names in indexes {
            names.find(&query, &mut best, !greek, |name, rank| {
                (rank < INSIDE_RANK || !is_asteroid(name.id)).then(|| name.order(rank))
            });
        }
        let is_exact = !best.ids[0].is_empty();
        let mut hits = best.into_ids();
        let galaxies = core.galaxies.as_ref().filter(|_| !is_exact);
        let galaxy = galaxies.and_then(|pack| pack.find(cut));
        if let Some(id) = galaxy.and_then(|index| core.id(Target::Galaxy(index))) {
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
        if is_exact
            || !hits.iter().all(|&id| is_asteroid(id))
            || typos == 0
            || greek
            || query.chars().any(char::is_numeric)
        {
            return hits;
        }
        let mut best = Best::default();
        for names in indexes {
            for name in names.iter() {
                if !name.letters.bytes().any(|letter| letter.is_ascii_digit())
                    && let Some(changes) = distance(&query, name.letters, typos)
                    && !names.words(&name).next().is_some_and(is_greek)
                    && !name.letters.contains(char::is_numeric)
                    && (hits.is_empty() || !is_asteroid(name.id))
                {
                    best.add(name.order(changes), name.id);
                }
            }
        }
        let mut corrected = best.into_ids();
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
    let index = pack.find(number)?;
    let known = pack.name(index).map(fold).unwrap_or_default();
    let id = core.id(Target::Asteroid(index))?;
    known
        .starts_with(name)
        .then_some((id, !name.is_empty() && known == name))
}

fn catalogue_star(core: &Core, folded: &str) -> Option<usize> {
    let catalogues = [
        ("hd", StarCatalogue::HenryDraper),
        ("hr", StarCatalogue::BrightStar),
        ("sao", StarCatalogue::Sao),
    ];
    catalogues.into_iter().find_map(|(name, catalogue)| {
        let number = folded.strip_prefix(name)?.trim().parse::<u32>().ok()?;
        core.pack
            .find_catalogue_star(catalogue, number)
            .filter(|_| number > 0)
    })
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
    fold_into(text, &mut folded);
    folded
}

fn fold_into(text: &str, folded: &mut String) {
    let mut rest = text;
    loop {
        let plain = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
        folded.push_str(rest.get(..plain).unwrap_or_default());
        let mut letters = rest.get(plain..).unwrap_or_default().chars();
        let Some(letter) = letters.next() else {
            break;
        };
        letter
            .to_lowercase()
            .for_each(|letter| fold_letter(letter, folded));
        rest = letters.as_str();
    }
    folded.make_ascii_lowercase();
    folded.truncate(folded.trim_end().len());
}

fn fold_letter(letter: char, folded: &mut String) {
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
        '\'' | '`' | '\u{2018}' | '\u{2019}' | '\u{2bb}' | '\u{2bc}' | '\u{300}'..='\u{36f}' => {}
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
        let index = Index {
            names,
            satellites: Names::default(),
        };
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
    fn a_name_is_ranked_by_where_the_query_starts() {
        let words = ["a", "ab", "ba", "aab", "é日", "b日a", "abba", "babab"];
        let titles: Vec<String> = (0..600_usize)
            .map(|at| {
                let count = at % 4 + 1;
                let picks = (1..=count).map(|step| words[at * step / count % words.len()]);
                picks.collect::<Vec<_>>().join(" ")
            })
            .collect();
        for shown in [600, 25, 3] {
            let titles = titles.iter().take(shown);
            let names = Names::of((0..).step_by(2).zip(titles.clone().map(String::as_str)));
            for query in [
                "a", "b", "ab", "ba", "abab", "aba", "日", "日a", "babab", "c",
            ] {
                let rank = |title: &String| {
                    let (folded, joined) = (fold(title), fold(title).replace(' ', ""));
                    let starts = folded.match_indices(' ').enumerate();
                    let mut starts = starts.map(|(spaces, (at, _))| at - spaces);
                    match joined.find(query)? {
                        0 => Some(usize::from(joined != query)),
                        _ if starts.any(|at| joined[at..].starts_with(query)) => Some(2),
                        _ => Some(INSIDE_RANK),
                    }
                };
                let ids = (0..).step_by(2).zip(titles.clone());
                let mut plain: Vec<(usize, u32)> = ids
                    .filter_map(|(id, title)| Some((rank(title)?, id)))
                    .collect();
                plain.sort_unstable();
                plain.truncate(MAX_HITS);
                let mut best = Best::default();
                names.find(query, &mut best, true, |_, rank| Some(rank));
                let plain: Vec<u32> = plain.into_iter().map(|(_, id)| id).collect();
                assert_eq!(best.into_ids(), plain, "{shown} {query}");
            }
        }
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
