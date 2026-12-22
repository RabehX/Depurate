//! Finds every marker in a page with one pass over its bytes, instead of one pass per option.

use std::collections::BTreeMap;

use aho_corasick::{AhoCorasick, AhoCorasickKind};

/// A set of marker groups, one bit each.
pub(super) type Groups = u128;

#[derive(Default)]
pub(super) struct Searcher {
    /// Each automaton with the groups of its patterns.
    automata: Vec<(AhoCorasick, Vec<Groups>)>,
}

/// Hands out a bit to each group of markers, then compiles all of them together.
#[derive(Default)]
pub(super) struct SearcherBuilder {
    exact: BTreeMap<Vec<u8>, Groups>,
    ignoring_case: BTreeMap<Vec<u8>, Groups>,
    count: u32,
}

impl SearcherBuilder {
    pub fn group<W: AsRef<[u8]>>(&mut self, markers: impl IntoIterator<Item = W>) -> Groups {
        let bit = self.next_bit();
        Self::add(&mut self.exact, markers, bit);
        bit
    }

    pub fn group_ignoring_case<W: AsRef<[u8]>>(&mut self, words: impl IntoIterator<Item = W>) -> Groups {
        let bit = self.next_bit();
        Self::add(&mut self.ignoring_case, words, bit);
        bit
    }

    fn next_bit(&mut self) -> Groups {
        self.count += 1;
        1 << (self.count - 1)
    }

    fn add<W: AsRef<[u8]>>(patterns: &mut BTreeMap<Vec<u8>, Groups>, words: impl IntoIterator<Item = W>, bit: Groups) {
        for word in words {
            if !word.as_ref().is_empty() {
                *patterns.entry(word.as_ref().to_vec()).or_default() |= bit;
            }
        }
    }

    pub fn build(self) -> Searcher {
        let compile = |(patterns, ignore_case): (BTreeMap<Vec<u8>, Groups>, bool)| {
            // The other kind is a third faster but takes megabytes instead of 50-100 KB.
            let automaton = AhoCorasick::builder()
                .kind(Some(AhoCorasickKind::ContiguousNFA))
                .ascii_case_insensitive(ignore_case)
                .build(patterns.keys())
                .ok()?;
            Some((automaton, patterns.into_values().collect()))
        };
        let sets = [(self.exact, false), (self.ignoring_case, true)];
        Searcher {
            automata: sets.into_iter().filter(|(patterns, _)| !patterns.is_empty()).filter_map(compile).collect(),
        }
    }
}

impl Searcher {
    fn matches<'a>(&'a self, buf: &'a [u8]) -> impl Iterator<Item = Match> + 'a {
        self.automata.iter().flat_map(move |(automaton, groups)| {
            let to_match =
                |m: aho_corasick::Match| Match { start: m.start(), end: m.end(), groups: groups[m.pattern()] };
            automaton.find_overlapping_iter(buf).map(to_match)
        })
    }

    pub fn index<'a>(&'a self, page: &'a [u8]) -> PageIndex<'a> {
        let mut matches: Vec<Match> = self.matches(page).collect();
        matches.sort_by_key(|m| m.end);
        PageIndex { searcher: self, page, matches }
    }
}

struct Match {
    start: usize,
    end: usize,
    groups: Groups,
}

/// Where each marker is in a page. Answers questions about any part of it without searching again.
pub(super) struct PageIndex<'a> {
    searcher: &'a Searcher,
    page: &'a [u8],
    /// Sorted by end.
    matches: Vec<Match>,
}

impl PageIndex<'_> {
    /// The groups with a marker inside `part`.
    pub fn groups_in(&self, part: &[u8]) -> Groups {
        let Some(start) = self.offset_of(part) else {
            // An edited copy, not a slice of the page.
            return self.searcher.matches(part).fold(0, |found, m| found | m.groups);
        };
        let first = self.matches.partition_point(|m| m.end <= start);
        let inside = self.matches[first..].iter().take_while(|m| m.end <= start + part.len());
        inside.filter(|m| m.start >= start).fold(0, |found, m| found | m.groups)
    }

    fn offset_of(&self, part: &[u8]) -> Option<usize> {
        let offset = (part.as_ptr() as usize).checked_sub(self.page.as_ptr() as usize)?;
        (offset + part.len() <= self.page.len()).then_some(offset)
    }
}
