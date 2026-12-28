use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

use gpui::{Pixels, px};

use super::monospace::{MonospaceWidths, TABLE_CHARS, is_printable_ascii};

const MAX_RETAINED_ENTRIES: usize = 64 * 1024;

const MAX_CHECKED_LINES: usize = 1 << 20;

fn next_tab_stop(x: f64, stop: f64) -> f64 {
    if stop <= 0. {
        return x;
    }
    stop * ((x / stop).floor() + 1.)
}

const ADVANCE_TOLERANCE: f64 = 0.01;

const RUN_CHARS: usize = 8;

const BATCH_CHARS: usize = 16;

const LINE_TOLERANCE: f32 = 0.01;

const LINE_TOLERANCE_RATIO: f32 = 1e-5;

#[derive(Default)]
pub(super) struct CharWidths {
    ascii: Option<f64>,
    others: HashMap<char, Option<f64>>,
    checks: LineChecks,
    ascii_tabs_check: Option<bool>,
    prefix: Vec<f64>,
    tabs: Vec<usize>,
    unmeasured: Vec<char>,
}

impl CharWidths {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn release_excess(&mut self) {
        if self.prefix.capacity() > MAX_RETAINED_ENTRIES {
            self.prefix = Vec::new();
        }
        if self.tabs.capacity() > MAX_RETAINED_ENTRIES {
            self.tabs = Vec::new();
        }
        if self.unmeasured.capacity() > MAX_RETAINED_ENTRIES {
            self.unmeasured = Vec::new();
        }
    }

    pub(super) fn line_widths(
        &mut self,
        line: &str,
        monospace: &MonospaceWidths,
        tab_stop: Pixels,
        shaped: &mut impl FnMut(&str) -> Pixels,
        glyph_starts: &mut impl FnMut(&str) -> Vec<Pixels>,
    ) -> Option<LineWidths<'_>> {
        if line.is_empty()
            || (tab_stop <= px(0.) && line.contains('\t'))
            || is_printable_ascii(line)
        {
            return None;
        }
        if self.ascii.is_none() {
            let table = monospace.width(TABLE_CHARS)?;
            self.ascii = Some(f64::from(f32::from(table)) / TABLE_CHARS as f64);
        }
        let ascii_and_tabs = self.fill_prefix(line, shaped, glyph_starts)?;
        let passed = if ascii_and_tabs {
            self.passes_ascii_tabs_check(line, tab_stop, shaped)
        } else {
            self.passes_line_check(line, tab_stop, shaped)
        };
        passed.then(|| self.view(tab_stop))
    }

    fn fill_prefix(
        &mut self,
        line: &str,
        shaped: &mut impl FnMut(&str) -> Pixels,
        glyph_starts: &mut impl FnMut(&str) -> Vec<Pixels>,
    ) -> Option<bool> {
        match self.sum_known(line) {
            Summed::Done { ascii_and_tabs } => return Some(ascii_and_tabs),
            Summed::Ineligible => return None,
            Summed::Unmeasured => {}
        }
        self.measure_new(shaped, glyph_starts);
        match self.sum_known(line) {
            Summed::Done { ascii_and_tabs } => Some(ascii_and_tabs),
            Summed::Ineligible | Summed::Unmeasured => None,
        }
    }

    fn sum_known(&mut self, line: &str) -> Summed {
        let Some(ascii) = self.ascii else {
            return Summed::Ineligible;
        };
        self.prefix.clear();
        self.tabs.clear();
        self.unmeasured.clear();
        self.prefix.push(0.0);
        let mut sum = 0.0;
        let mut ascii_and_tabs = true;
        for (offset, c) in line.char_indices() {
            if c == '\t' {
                self.tabs.push(offset);
            } else if matches!(c, ' '..='~') {
                sum += ascii;
            } else if is_fast_char(c) {
                ascii_and_tabs = false;
                match self.others.get(&c) {
                    Some(Some(advance)) => sum += advance,
                    Some(None) => return Summed::Ineligible,
                    None => self.unmeasured.push(c),
                }
            } else {
                return Summed::Ineligible;
            }
            if self.unmeasured.is_empty() {
                for _ in 0..c.len_utf8() {
                    self.prefix.push(sum);
                }
            }
        }
        if self.unmeasured.is_empty() {
            Summed::Done { ascii_and_tabs }
        } else {
            Summed::Unmeasured
        }
    }

    fn measure_new(
        &mut self,
        shaped: &mut impl FnMut(&str) -> Pixels,
        glyph_starts: &mut impl FnMut(&str) -> Vec<Pixels>,
    ) {
        let mut new = std::mem::take(&mut self.unmeasured);
        new.sort_unstable();
        new.dedup();
        for batch in new.chunks(BATCH_CHARS) {
            if !self.measure_batch(batch, glyph_starts) {
                for &c in batch {
                    self.measure_alone(c, shaped);
                }
            }
        }
        new.clear();
        self.unmeasured = new;
    }

    fn measure_batch(
        &mut self,
        batch: &[char],
        glyph_starts: &mut impl FnMut(&str) -> Vec<Pixels>,
    ) -> bool {
        let stride = RUN_CHARS + 1;
        let mut text = String::with_capacity(batch.len() * stride * 3);
        for (i, &c) in batch.iter().enumerate() {
            if i > 0 {
                text.push(' ');
            }
            text.extend(std::iter::repeat_n(c, RUN_CHARS));
        }
        let starts = glyph_starts(&text);
        let in_order = starts.windows(2).all(|pair| pair[0] <= pair[1]);
        if starts.len() != batch.len() * stride || !in_order {
            return false;
        }
        let at = |glyph: usize| f64::from(f32::from(starts[glyph]));
        for (i, &c) in batch.iter().enumerate() {
            let first = i * stride;
            let one = at(first + RUN_CHARS) - at(first + RUN_CHARS - 1);
            let run = at(first + RUN_CHARS) - at(first);
            self.record(c, one, run);
        }
        true
    }

    fn measure_alone(&mut self, c: char, shaped: &mut impl FnMut(&str) -> Pixels) {
        let mut text = c.to_string();
        let one = f64::from(f32::from(shaped(&text)));
        text.extend(std::iter::repeat_n(c, RUN_CHARS - 1));
        let run = f64::from(f32::from(shaped(&text)));
        self.record(c, one, run);
    }

    fn record(&mut self, c: char, one: f64, run: f64) {
        let count = RUN_CHARS as f64;
        let passed = one > 0.0 && (run - count * one).abs() <= ADVANCE_TOLERANCE;
        self.others.insert(c, passed.then_some(run / count));
    }

    fn passes_ascii_tabs_check(
        &mut self,
        line: &str,
        tab_stop: Pixels,
        shaped: &mut impl FnMut(&str) -> Pixels,
    ) -> bool {
        if let Some(passed) = self.ascii_tabs_check {
            return passed;
        }
        let passed = self.matches_shaper(line, tab_stop, shaped);
        self.ascii_tabs_check = Some(passed);
        passed
    }

    fn passes_line_check(
        &mut self,
        line: &str,
        tab_stop: Pixels,
        shaped: &mut impl FnMut(&str) -> Pixels,
    ) -> bool {
        let mut hasher = DefaultHasher::new();
        line.hash(&mut hasher);
        let key = hasher.finish();
        if !self.checks.needs_check(key) {
            return self.checks.results[&key];
        }
        let passed = self.matches_shaper(line, tab_stop, shaped);
        self.checks.record(key, passed);
        passed
    }

    fn matches_shaper(
        &self,
        line: &str,
        tab_stop: Pixels,
        shaped: &mut impl FnMut(&str) -> Pixels,
    ) -> bool {
        let summed = f32::from(self.view(tab_stop).width(0..line.len()));
        let actual = f32::from(shaped(line));
        (summed - actual).abs() <= LINE_TOLERANCE.max(actual * LINE_TOLERANCE_RATIO)
    }

    fn view(&self, tab_stop: Pixels) -> LineWidths<'_> {
        LineWidths {
            prefix: &self.prefix,
            tabs: &self.tabs,
            tab_stop: f64::from(f32::from(tab_stop)),
        }
    }
}

enum Summed {
    Done { ascii_and_tabs: bool },
    Ineligible,
    Unmeasured,
}

pub(super) struct LineWidths<'a> {
    prefix: &'a [f64],
    tabs: &'a [usize],
    tab_stop: f64,
}

impl LineWidths<'_> {
    pub(super) fn width(&self, range: Range<usize>) -> Pixels {
        let first = self.tabs.partition_point(|&tab| tab < range.start);
        let last = self.tabs.partition_point(|&tab| tab < range.end);
        let mut x = 0.0;
        let mut pos = range.start;
        for &tab in &self.tabs[first..last] {
            x += self.prefix[tab] - self.prefix[pos];
            x = next_tab_stop(x, self.tab_stop);
            pos = tab + 1;
        }
        x += self.prefix[range.end] - self.prefix[pos];
        px(x as f32)
    }
}

#[derive(Default)]
struct LineChecks {
    results: HashMap<u64, bool>,
}

impl LineChecks {
    fn needs_check(&self, key: u64) -> bool {
        !self.results.contains_key(&key)
    }

    fn record(&mut self, key: u64, passed: bool) {
        if self.results.len() >= MAX_CHECKED_LINES {
            self.results.clear();
        }
        self.results.insert(key, passed);
    }
}

pub(super) fn is_fast_char(c: char) -> bool {
    matches!(
        c,
        '\u{0020}'..='\u{007E}'
            | '\u{0009}'
            | '\u{00A1}'..='\u{00AC}'
            | '\u{00AE}'..='\u{00FF}'
            | '\u{0100}'..='\u{017F}'
            | '\u{0391}'..='\u{03A1}'
            | '\u{03A3}'..='\u{03C9}'
            | '\u{0401}'
            | '\u{0410}'..='\u{044F}'
            | '\u{0451}'
            | '\u{2010}'..='\u{2027}'
            | '\u{2030}'..='\u{203A}'
            | '\u{2190}'..='\u{22FF}'
            | '\u{2300}'..='\u{2319}'
            | '\u{231C}'..='\u{23E8}'
            | '\u{23F4}'..='\u{23F7}'
            | '\u{23FB}'..='\u{23FF}'
            | '\u{2500}'..='\u{25FC}'
            | '\u{25FF}'
            | '\u{3000}'..='\u{3029}'
            | '\u{3030}'..='\u{303F}'
            | '\u{3041}'..='\u{3096}'
            | '\u{30A1}'..='\u{30FA}'
            | '\u{30FC}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7A3}'
            | '\u{FF01}'..='\u{FF60}'
            | '\u{FFE0}'..='\u{FFE6}'
    )
}
