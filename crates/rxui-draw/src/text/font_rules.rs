//! Which neighboring characters a font shapes in a way that a pair of them does not tell.
//!
//! A font can replace or move glyphs by rules over several of them: ligatures such as `ffi`,
//! or a colon that rises between digits. Such a rule needs all its glyphs next to each other.
//! So text that never has two certain neighbors of the rule side by side cannot trigger it.
//! [`FontRules`] holds such a pair for every rule of the font. What remains is one glyph per
//! character, and an advance that depends on the next character only.

use super::cosmic::{
    self,
    skrifa::{
        FontRef, GlyphId, GlyphId16, MetadataProvider, Tag,
        raw::{
            ReadError, TableProvider,
            tables::{
                gpos::{PairPos, PositionSubtables, SinglePos, ValueFormat},
                gsub::{SingleSubst, SubstitutionSubtables},
                layout::{
                    ChainedSequenceContext, ClassDef, CoverageTable, FeatureList,
                    FeatureVariations, LookupFlag, ScriptList, SequenceContext,
                },
            },
        },
    },
};
use rustc_hash::FxHashMap;
use std::collections::BTreeSet;

/// Characters of the table outside ASCII and Latin-1.
const PUNCTUATION: [char; 10] = [
    '\u{2013}', '\u{2014}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2026}',
    '\u{20ac}', '\u{2122}',
];
const ASCII: usize = 95;
const LATIN: usize = 95;
/// Number of characters that a table can hold.
pub(super) const CHARS: usize = ASCII + LATIN + PUNCTUATION.len();

/// Index of a character, or `None` if text with it is not simple. All of these run from left
/// to right, combine with nothing, and are no white space except the space.
#[inline]
pub(super) fn char_index(c: char) -> Option<u8> {
    let index = match c {
        ' '..='~' => c as usize - 0x20,
        // A soft hyphen is invisible.
        '\u{ad}' => return None,
        '\u{a1}'..='\u{ff}' => ASCII + c as usize - 0xa1,
        _ => ASCII + LATIN + PUNCTUATION.iter().position(|&p| p == c)?,
    };
    Some(index as u8)
}
fn chars() -> impl Iterator<Item = (u8, char)> {
    (' '..='~')
        .chain('\u{a1}'..='\u{ff}')
        .chain(PUNCTUATION)
        .filter_map(|c| Some((char_index(c)?, c)))
}

/// Limit for reading the rules of a font, in glyph lookups. A small file can describe
/// billions of rules, or replacements that follow each other through every glyph. Of 1,500
/// installed faces, the largest needed 711,495.
const WORK: u32 = 2_000_000;
/// Counts work. Past the limit, the font shares nothing.
#[derive(Debug)]
struct Budget(u32);
impl Budget {
    fn spend(&mut self, work: usize) -> Result<(), ReadError> {
        let left = u32::try_from(work).ok().and_then(|w| self.0.checked_sub(w));
        self.0 = left.ok_or(ReadError::ValidationError)?;
        Ok(())
    }
}

/// A set of character indices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Chars([u64; CHARS.div_ceil(64)]);
impl Chars {
    const ALL: Self = Self([u64::MAX; CHARS.div_ceil(64)]);
    fn insert(&mut self, index: u8) {
        self.0[index as usize / 64] |= 1 << (index % 64);
    }
    fn contains(self, index: u8) -> bool {
        self.0[index as usize / 64] >> (index % 64) & 1 != 0
    }
    fn is_empty(self) -> bool {
        self == Self::default()
    }
    fn join(&mut self, other: Self) {
        self.0.iter_mut().zip(other.0).for_each(|(a, b)| *a |= b);
    }
    fn and(mut self, other: Self) -> Self {
        self.0.iter_mut().zip(other.0).for_each(|(a, b)| *a &= b);
        self
    }
    /// How many characters are here but not in `other`.
    fn count_without(self, other: Self) -> u32 {
        let words = self.0.iter().zip(other.0);
        words.map(|(a, b)| (a & !b).count_ones()).sum()
    }
    fn iter(self) -> impl Iterator<Item = u8> {
        (0..CHARS as u8).filter(move |&index| self.contains(index))
    }
}

/// See the module documentation.
#[derive(Debug)]
pub(super) struct FontRules {
    /// For each character, the next characters that a rule could need after it.
    pairs: Vec<Chars>,
    /// The characters that can have each glyph while no rule over several glyphs applies.
    glyphs: FxHashMap<GlyphId16, Chars>,
    budget: Budget,
}
impl FontRules {
    pub(super) fn new(font: &cosmic::Font, face_index: u32, features: &[([u8; 4], u32)]) -> Self {
        let mut rules = Self {
            pairs: vec![Chars::default(); CHARS],
            glyphs: FxHashMap::default(),
            budget: Budget(WORK),
        };
        // A font that cannot be read in full, or has other kinds of rules, shares nothing.
        if rules.read(font, face_index, features).is_none() {
            rules.pairs.fill(Chars::ALL);
            rules.glyphs = FxHashMap::default();
        }
        rules
    }
    /// Whether a rule could need these two characters next to each other.
    pub(super) fn joins(&self, first: u8, second: u8) -> bool {
        self.pairs[first as usize].contains(second)
    }
    /// Whether a rule changes a character on its own in a way that is not followed.
    pub(super) fn blocks(&self, index: u8) -> bool {
        self.pairs[index as usize] == Chars::ALL
    }
    pub(super) fn has_glyph(&self, index: u8, glyph: u16) -> bool {
        self.glyphs
            .get(&GlyphId16::new(glyph))
            .is_some_and(|chars| chars.contains(index))
    }

    fn read(
        &mut self,
        font: &cosmic::Font,
        face_index: u32,
        features: &[([u8; 4], u32)],
    ) -> Option<()> {
        let face = FontRef::from_index(font.data(), face_index).ok()?;
        let has = |tag: &[u8; 4]| face.table_data(Tag::new(tag)).is_some();
        // Apple's state machines can look at any number of glyphs.
        if has(b"morx") || has(b"mort") || has(b"kerx") {
            return None;
        }
        if has(b"kern") {
            for table in face.kern().ok()?.subtables() {
                self.budget.spend(1).ok()?;
                let table = table.ok()?;
                if table.is_state_machine() || table.is_cross_stream() {
                    return None;
                }
            }
        }
        let (swash, charmap) = (font.as_swash().charmap(), face.charmap());
        for (index, c) in chars() {
            let glyph = swash.map(c);
            if charmap.map(c).unwrap_or_default() != GlyphId::from(glyph) {
                return None;
            }
            if glyph == 0 {
                self.block(index);
            } else {
                self.glyphs
                    .entry(GlyphId16::new(glyph))
                    .or_default()
                    .insert(index);
            }
        }
        if has(b"GSUB") {
            self.substitutions(&face, features).ok()?;
        }
        if has(b"GPOS") {
            self.positions(&face, features).ok()?;
        }
        // Lookups can skip marks and ligatures, which would then have other neighbors.
        if has(b"GDEF")
            && let Some(classes) = face.gdef().ok()?.glyph_class_def()
        {
            for (class, chars) in self.classes(&classes.ok()?).ok()? {
                if class == 2 || class == 3 {
                    self.block_all(chars);
                }
            }
        }
        Some(())
    }
    fn substitutions(
        &mut self,
        face: &FontRef<'_>,
        features: &[([u8; 4], u32)],
    ) -> Result<(), ReadError> {
        let table = face.gsub()?;
        let used = lookups(
            &table.script_list()?,
            &table.feature_list()?,
            table.feature_variations().transpose()?,
            features,
            &mut self.budget,
        )?;
        let list = table.lookup_list()?.lookups();
        let lookups = used
            .into_iter()
            .map(|index| list.get(index.into()))
            .collect::<Result<Vec<_>, _>>()?;
        // Replacements of one glyph by another can follow each other.
        let mut changed = true;
        while changed {
            changed = false;
            for lookup in &lookups {
                self.budget.spend(1)?;
                if let SubstitutionSubtables::Single(tables) = lookup.subtables()? {
                    for table in tables.iter() {
                        self.budget.spend(1 + self.glyphs.len())?;
                        changed |= self.replace(&table?)?;
                    }
                }
            }
        }
        for lookup in &lookups {
            self.budget.spend(1)?;
            let tables = lookup.subtables()?;
            if !matches!(
                tables,
                SubstitutionSubtables::Single(_)
                    | SubstitutionSubtables::Multiple(_)
                    | SubstitutionSubtables::Alternate(_)
            ) {
                check_flag(lookup.lookup_flag())?;
            }
            match tables {
                SubstitutionSubtables::Single(_) => {}
                SubstitutionSubtables::Multiple(tables) => {
                    for table in tables.iter() {
                        self.block_covered(&table?.coverage()?)?;
                    }
                }
                SubstitutionSubtables::Alternate(tables) => {
                    for table in tables.iter() {
                        self.block_covered(&table?.coverage()?)?;
                    }
                }
                SubstitutionSubtables::Ligature(tables) => {
                    for table in tables.iter() {
                        let table = table?;
                        let sets = table.ligature_sets();
                        for (index, first) in self.coverage(&table.coverage()?)? {
                            for ligature in sets.get(index.into())?.ligatures().iter() {
                                let ligature = ligature?;
                                let rest = ligature.component_glyph_ids().iter();
                                let rest = rest.map(|glyph| self.with_glyph(glyph.get()));
                                let sequence: Vec<_> = std::iter::once(first).chain(rest).collect();
                                self.rule(&sequence)?;
                            }
                        }
                    }
                }
                SubstitutionSubtables::Contextual(tables) => {
                    for table in tables.iter() {
                        self.budget.spend(1)?;
                        self.context(&table?)?;
                    }
                }
                SubstitutionSubtables::ChainContextual(tables) => {
                    for table in tables.iter() {
                        self.budget.spend(1)?;
                        self.chained_context(&table?)?;
                    }
                }
                SubstitutionSubtables::Reverse(tables) => {
                    for table in tables.iter() {
                        let table = table?;
                        let mut sequence = Vec::new();
                        for coverage in table.backtrack_coverages().iter() {
                            sequence.insert(0, self.covered(&coverage?)?);
                        }
                        sequence.push(self.covered(&table.coverage()?)?);
                        for coverage in table.lookahead_coverages().iter() {
                            sequence.push(self.covered(&coverage?)?);
                        }
                        self.rule(&sequence)?;
                    }
                }
            }
        }
        // cosmic-text keeps two punctuation characters in one word if the font replaces one.
        let punctuation = |chars: Chars| {
            let mut result = Chars::default();
            let only = self::chars().filter(|(_, c)| c.is_ascii_punctuation());
            only.filter(|&(index, _)| chars.contains(index))
                .for_each(|(index, _)| result.insert(index));
            result
        };
        let mut seen = Chars::default();
        let mut replaced = Chars::default();
        for &chars in self.glyphs.values() {
            replaced.join(chars.and(seen));
            seen.join(chars);
        }
        let (replaced, all) = (punctuation(replaced), punctuation(Chars::ALL));
        for first in all.iter() {
            let next = if replaced.contains(first) {
                all
            } else {
                replaced
            };
            self.pairs[first as usize].join(next);
        }
        Ok(())
    }
    /// Follows a replacement of one glyph by another. Returns whether it added a glyph.
    fn replace(&mut self, table: &SingleSubst<'_>) -> Result<bool, ReadError> {
        let mut added = Vec::new();
        match table {
            SingleSubst::Format1(table) => {
                let coverage = table.coverage()?;
                for (&glyph, &chars) in &self.glyphs {
                    if coverage.get(glyph).is_some() {
                        let glyph = glyph.to_u16().wrapping_add_signed(table.delta_glyph_id());
                        added.push((GlyphId16::new(glyph), chars));
                    }
                }
            }
            SingleSubst::Format2(table) => {
                let coverage = table.coverage()?;
                for (&glyph, &chars) in &self.glyphs {
                    if let Some(index) = coverage.get(glyph)
                        && let Some(glyph) = table.substitute_glyph_ids().get(index as usize)
                    {
                        added.push((glyph.get(), chars));
                    }
                }
            }
        }
        let mut changed = false;
        for (glyph, chars) in added {
            let known = self.glyphs.entry(glyph).or_default();
            changed |= chars.count_without(*known) > 0;
            known.join(chars);
        }
        Ok(changed)
    }
    fn positions(
        &mut self,
        face: &FontRef<'_>,
        features: &[([u8; 4], u32)],
    ) -> Result<(), ReadError> {
        let table = face.gpos()?;
        let used = lookups(
            &table.script_list()?,
            &table.feature_list()?,
            table.feature_variations().transpose()?,
            features,
            &mut self.budget,
        )?;
        let list = table.lookup_list()?.lookups();
        let advance = ValueFormat::X_ADVANCE | ValueFormat::X_ADVANCE_DEVICE;
        for index in used {
            let lookup = list.get(index.into())?;
            self.budget.spend(1)?;
            let tables = lookup.subtables()?;
            if matches!(
                tables,
                PositionSubtables::Pair(_)
                    | PositionSubtables::Contextual(_)
                    | PositionSubtables::ChainContextual(_)
            ) {
                check_flag(lookup.lookup_flag())?;
            }
            match tables {
                PositionSubtables::Single(tables) => {
                    for table in tables.iter() {
                        self.budget.spend(1)?;
                        let (format, coverage) = match table? {
                            SinglePos::Format1(t) => (t.value_format(), t.coverage()?),
                            SinglePos::Format2(t) => (t.value_format(), t.coverage()?),
                        };
                        if !advance.contains(format) {
                            self.block_covered(&coverage)?;
                        }
                    }
                }
                PositionSubtables::Pair(tables) => {
                    for table in tables.iter() {
                        self.budget.spend(1)?;
                        let table = table?;
                        // A pair that moves its second glyph also keeps that glyph from
                        // starting the next pair.
                        if advance.contains(table.value_format1())
                            && table.value_format2().is_empty()
                        {
                            continue;
                        }
                        match table {
                            PairPos::Format1(table) => {
                                let sets = table.pair_sets();
                                for (index, first) in self.coverage(&table.coverage()?)? {
                                    for pair in sets.get(index.into())?.pair_value_records().iter()
                                    {
                                        let second = self.with_glyph(pair?.second_glyph());
                                        self.rule(&[first, second])?;
                                    }
                                }
                            }
                            PairPos::Format2(table) => {
                                let first = self.covered(&table.coverage()?)?;
                                self.rule(&[first, Chars::ALL])?;
                            }
                        }
                    }
                }
                PositionSubtables::Cursive(tables) => {
                    for table in tables.iter() {
                        self.block_covered(&table?.coverage()?)?;
                    }
                }
                PositionSubtables::MarkToBase(tables) => {
                    for table in tables.iter() {
                        self.block_covered(&table?.mark_coverage()?)?;
                    }
                }
                PositionSubtables::MarkToLig(tables) => {
                    for table in tables.iter() {
                        self.block_covered(&table?.mark_coverage()?)?;
                    }
                }
                PositionSubtables::MarkToMark(tables) => {
                    for table in tables.iter() {
                        self.block_covered(&table?.mark1_coverage()?)?;
                    }
                }
                PositionSubtables::Contextual(tables) => {
                    for table in tables.iter() {
                        self.budget.spend(1)?;
                        self.context(&table?)?;
                    }
                }
                PositionSubtables::ChainContextual(tables) => {
                    for table in tables.iter() {
                        self.budget.spend(1)?;
                        self.chained_context(&table?)?;
                    }
                }
            }
        }
        Ok(())
    }
    fn context(&mut self, table: &SequenceContext<'_>) -> Result<(), ReadError> {
        match table {
            SequenceContext::Format1(table) => {
                let sets = table.seq_rule_sets();
                for (index, first) in self.coverage(&table.coverage()?)? {
                    let Some(set) = sets.get(index.into()).transpose()? else {
                        continue;
                    };
                    for rule in set.seq_rules().iter() {
                        self.budget.spend(1)?;
                        let rule = rule?;
                        if rule.seq_lookup_records().is_empty() {
                            continue;
                        }
                        let rest = rule.input_sequence().iter();
                        let rest = rest.map(|glyph| self.with_glyph(glyph.get()));
                        let sequence: Vec<_> = std::iter::once(first).chain(rest).collect();
                        self.rule(&sequence)?;
                    }
                }
            }
            SequenceContext::Format2(table) => {
                let classes = self.classes(&table.class_def()?)?;
                let class = |class: u16| classes.get(&class).copied().unwrap_or_default();
                let covered = self.covered(&table.coverage()?)?;
                for (index, set) in table.class_seq_rule_sets().iter().enumerate() {
                    let first = class(index as u16).and(covered);
                    self.budget.spend(1)?;
                    let Some(set) = set.transpose()?.filter(|_| !first.is_empty()) else {
                        continue;
                    };
                    for rule in set.class_seq_rules().iter() {
                        self.budget.spend(1)?;
                        let rule = rule?;
                        if rule.seq_lookup_records().is_empty() {
                            continue;
                        }
                        let rest = rule.input_sequence().iter().map(|c| class(c.get()));
                        let sequence: Vec<_> = std::iter::once(first).chain(rest).collect();
                        self.rule(&sequence)?;
                    }
                }
            }
            SequenceContext::Format3(table) if table.seq_lookup_records().is_empty() => {}
            SequenceContext::Format3(table) => {
                let mut sequence = Vec::new();
                for coverage in table.coverages().iter() {
                    sequence.push(self.covered(&coverage?)?);
                }
                self.rule(&sequence)?;
            }
        }
        Ok(())
    }
    fn chained_context(&mut self, table: &ChainedSequenceContext<'_>) -> Result<(), ReadError> {
        match table {
            ChainedSequenceContext::Format1(table) => {
                let sets = table.chained_seq_rule_sets();
                for (index, first) in self.coverage(&table.coverage()?)? {
                    let Some(set) = sets.get(index.into()).transpose()? else {
                        continue;
                    };
                    for rule in set.chained_seq_rules().iter() {
                        self.budget.spend(1)?;
                        let rule = rule?;
                        if rule.seq_lookup_records().is_empty() {
                            continue;
                        }
                        let glyph = |glyph: &cosmic::skrifa::raw::types::BigEndian<GlyphId16>| {
                            self.with_glyph(glyph.get())
                        };
                        // The nearest glyph before the input comes first.
                        let before = rule.backtrack_sequence().iter().rev().map(glyph);
                        let after = rule.input_sequence().iter().map(glyph);
                        let after = after.chain(rule.lookahead_sequence().iter().map(glyph));
                        let sequence: Vec<_> = before.chain([first]).chain(after).collect();
                        self.rule(&sequence)?;
                    }
                }
            }
            ChainedSequenceContext::Format2(table) => {
                let maps = [
                    self.classes(&table.backtrack_class_def()?)?,
                    self.classes(&table.input_class_def()?)?,
                    self.classes(&table.lookahead_class_def()?)?,
                ];
                let class = |map: usize, class: u16| {
                    let chars: Option<&Chars> = maps[map].get(&class);
                    chars.copied().unwrap_or_default()
                };
                let covered = self.covered(&table.coverage()?)?;
                for (index, set) in table.chained_class_seq_rule_sets().iter().enumerate() {
                    let first = class(1, index as u16).and(covered);
                    self.budget.spend(1)?;
                    let Some(set) = set.transpose()?.filter(|_| !first.is_empty()) else {
                        continue;
                    };
                    for rule in set.chained_class_seq_rules().iter() {
                        self.budget.spend(1)?;
                        let rule = rule?;
                        if rule.seq_lookup_records().is_empty() {
                            continue;
                        }
                        let before = rule.backtrack_sequence().iter().rev();
                        let input = rule.input_sequence().iter();
                        let after = rule.lookahead_sequence().iter();
                        let sequence: Vec<_> = before
                            .map(|c| class(0, c.get()))
                            .chain([first])
                            .chain(input.map(|c| class(1, c.get())))
                            .chain(after.map(|c| class(2, c.get())))
                            .collect();
                        self.rule(&sequence)?;
                    }
                }
            }
            ChainedSequenceContext::Format3(table) if table.seq_lookup_records().is_empty() => {}
            ChainedSequenceContext::Format3(table) => {
                let mut sequence = Vec::new();
                for coverage in table.backtrack_coverages().iter() {
                    sequence.insert(0, self.covered(&coverage?)?);
                }
                for coverage in table.input_coverages().iter() {
                    sequence.push(self.covered(&coverage?)?);
                }
                for coverage in table.lookahead_coverages().iter() {
                    sequence.push(self.covered(&coverage?)?);
                }
                self.rule(&sequence)?;
            }
        }
        Ok(())
    }

    /// Records a rule that applies to neighboring glyphs of these characters. Of its pairs,
    /// it takes the one that costs the fewest new entries.
    fn rule(&mut self, sequence: &[Chars]) -> Result<(), ReadError> {
        self.budget.spend(sequence.len())?;
        if sequence.iter().any(|chars| chars.is_empty()) {
            return Ok(());
        }
        if let [only] = *sequence {
            self.block_all(only);
            return Ok(());
        }
        // Comparing the pairs costs more than looking up their glyphs.
        self.budget.spend(16 * sequence.len())?;
        let cost = |pair: &&[Chars]| -> u32 {
            let first = pair[0].iter();
            first
                .map(|c| pair[1].count_without(self.pairs[c as usize]))
                .sum()
        };
        if let Some(&[first, second]) = sequence
            .windows(2)
            .min_by_key(cost)
            .map(|p| <&[Chars; 2]>::try_from(p).expect("windows of two"))
        {
            for c in first.iter() {
                self.pairs[c as usize].join(second);
            }
        }
        Ok(())
    }
    fn block(&mut self, index: u8) {
        self.pairs[index as usize] = Chars::ALL;
        self.pairs.iter_mut().for_each(|next| next.insert(index));
    }
    fn block_all(&mut self, chars: Chars) {
        chars.iter().for_each(|index| self.block(index));
    }
    fn block_covered(&mut self, table: &CoverageTable<'_>) -> Result<(), ReadError> {
        let chars = self.covered(table)?;
        self.block_all(chars);
        Ok(())
    }
    fn with_glyph(&self, glyph: GlyphId16) -> Chars {
        self.glyphs.get(&glyph).copied().unwrap_or_default()
    }
    /// Characters with a glyph in a coverage table, by coverage index.
    fn coverage(&mut self, table: &CoverageTable<'_>) -> Result<Vec<(u16, Chars)>, ReadError> {
        self.budget.spend(1 + self.glyphs.len())?;
        let glyphs = self.glyphs.iter();
        Ok(glyphs
            .filter_map(|(&glyph, &chars)| Some((table.get(glyph)?, chars)))
            .collect())
    }
    fn covered(&mut self, table: &CoverageTable<'_>) -> Result<Chars, ReadError> {
        self.budget.spend(1 + self.glyphs.len())?;
        let mut result = Chars::default();
        for (&glyph, &chars) in &self.glyphs {
            if table.get(glyph).is_some() {
                result.join(chars);
            }
        }
        Ok(result)
    }
    fn classes(&mut self, table: &ClassDef<'_>) -> Result<FxHashMap<u16, Chars>, ReadError> {
        self.budget.spend(1 + self.glyphs.len())?;
        let mut classes = FxHashMap::<u16, Chars>::default();
        for (&glyph, &chars) in &self.glyphs {
            classes.entry(table.get(glyph)).or_default().join(chars);
        }
        Ok(classes)
    }
}

/// Rules that skip ordinary glyphs match characters that are not neighbors.
fn check_flag(flag: LookupFlag) -> Result<(), ReadError> {
    if flag.to_bits() & LookupFlag::IGNORE_BASE_GLYPHS.to_bits() != 0 {
        return Err(ReadError::ValidationError);
    }
    Ok(())
}

/// The lookups that the shaper can use for Latin text without a language.
fn lookups(
    scripts: &ScriptList<'_>,
    features: &FeatureList<'_>,
    variations: Option<FeatureVariations<'_>>,
    requested: &[([u8; 4], u32)],
    budget: &mut Budget,
) -> Result<BTreeSet<u16>, ReadError> {
    // On by default in harfrust. Automatic fractions need a fraction slash. The escaped tag
    // would look like a misspelled word to the spelling check.
    const DEFAULT: [&[u8; 4]; 23] = [
        b"rvrn", b"ltra", b"ltrm", b"rand", b"tra\x6b", b"Harf", b"HARF", b"Buzz", b"BUZZ",
        b"abvm", b"blwm", b"ccmp", b"locl", b"mark", b"mkmk", b"rlig", b"calt", b"clig", b"curs",
        b"dist", b"kern", b"liga", b"rclt",
    ];
    let wanted = |tag: Tag| {
        let tag = tag.into_bytes();
        DEFAULT.contains(&&tag) || requested.iter().any(|(t, _)| *t == tag)
    };
    let mut used = BTreeSet::new();
    for script in scripts.script_records() {
        budget.spend(1)?;
        if ![b"DFLT", b"dflt", b"latn"].contains(&&script.script_tag().into_bytes()) {
            continue;
        }
        let script = script.script(scripts.offset_data())?;
        let default = script.default_lang_sys().transpose()?;
        budget.spend(script.lang_sys_records().len())?;
        let named = script.lang_sys_records().iter();
        let named = named
            .filter(|record| record.lang_sys_tag() == Tag::new(b"dflt"))
            .map(|record| record.lang_sys(script.offset_data()))
            .collect::<Result<Vec<_>, _>>()?;
        for language in default.into_iter().chain(named) {
            budget.spend(1 + language.feature_indices().len())?;
            used.insert((language.required_feature_index(), true));
            for index in language.feature_indices() {
                used.insert((index.get(), false));
            }
        }
    }
    let records = features.feature_records();
    let used: BTreeSet<_> = used
        .into_iter()
        .filter(|&(index, required)| {
            let record = records.get(index as usize);
            record.is_some_and(|record| required || wanted(record.feature_tag()))
        })
        .map(|(index, _)| index)
        .collect();
    let mut lookups = BTreeSet::new();
    for &index in &used {
        let feature = records[index as usize].feature(features.offset_data())?;
        budget.spend(feature.lookup_list_indices().len())?;
        lookups.extend(feature.lookup_list_indices().iter().map(|i| i.get()));
    }
    // A variable font can use other lookups at some weights.
    if let Some(variations) = variations {
        for record in variations.feature_variation_records() {
            budget.spend(1)?;
            let Some(table) = record
                .feature_table_substitution(variations.offset_data())
                .transpose()?
            else {
                continue;
            };
            for record in table.substitutions() {
                budget.spend(1)?;
                if used.contains(&record.feature_index()) {
                    let feature = record.alternate_feature(table.offset_data())?;
                    budget.spend(feature.lookup_list_indices().len())?;
                    lookups.extend(feature.lookup_list_indices().iter().map(|i| i.get()));
                }
            }
        }
    }
    Ok(lookups)
}
