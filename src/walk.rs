//! One pass over a part, keeping the time cursor MusicXML implies and never states.
//!
//! Times are in quarter notes. A file that breaks the schema is still walked as far as it can be, so both
//! kinds of problem show at once; a number that cannot be read counts as absent.

use std::collections::{BTreeMap, HashMap, HashSet};

use roxmltree::{Document, Node};

use crate::load::Lines;
use crate::rules::{Finding, Rule};

/// Far below the shortest note, far above rounding in a double.
pub const EPS: f64 = 1e-6;

pub fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

pub fn children<'a, 'i: 'a>(n: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(move |c| c.has_tag_name(name))
}

fn text<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(n, name).and_then(|c| c.text()).map(str::trim)
}

fn number(s: Option<&str>) -> Option<f64> {
    let s = s?.trim();
    let plain = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+'));
    s.parse().ok().filter(|x: &f64| plain && x.is_finite() && x.abs() < 1e9)
}

/// 3 for 3.0, 1.333 for 4/3.
pub fn show(x: f64) -> String {
    let s = format!("{x:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A `<time>` in quarters; None where it states no length (senza misura, or not readable).
fn meter(time: Node) -> Option<f64> {
    let (mut total, mut top) = (0.0, None);
    for el in time.children().filter(Node::is_element) {
        match el.tag_name().name() {
            "beats" => top = Some(el.text()?.split('+').map(|x| number(Some(x))).sum::<Option<f64>>()?),
            "beat-type" => total += top? * 4.0 / number(el.text()).filter(|x| *x > 0.0)?,
            _ => {}
        }
    }
    (total > 0.0).then_some(total)
}

fn type_length(name: &str) -> Option<f64> {
    Some(match name {
        "maxima" => 32.0,
        "long" => 16.0,
        "breve" => 8.0,
        "whole" => 4.0,
        "half" => 2.0,
        "quarter" => 1.0,
        "eighth" => 0.5,
        _ => 4.0 / name.strip_suffix("th").or(name.strip_suffix("nd")).and_then(|n| number(Some(n))).filter(|n| *n >= 16.0)?,
    })
}

fn accidental(name: &str) -> Option<f64> {
    Some(match name {
        "natural" => 0.0,
        "sharp" | "natural-sharp" => 1.0,
        "flat" | "natural-flat" => -1.0,
        "double-sharp" | "sharp-sharp" => 2.0,
        "flat-flat" | "double-flat" => -2.0,
        "triple-sharp" => 3.0,
        "triple-flat" => -3.0,
        _ => return None,
    })
}

type Bars<'a, 'i> = Vec<Node<'a, 'i>>;

/// Each part's id and bars, from a partwise or a timewise score.
pub fn parts<'a, 'i>(doc: &'a Document<'i>) -> Vec<(String, Bars<'a, 'i>)> {
    let root = doc.root_element();
    let id = |n: Node| n.attribute("id").unwrap_or("").to_owned();
    if root.has_tag_name("score-partwise") {
        return children(root, "part").map(|p| (id(p), children(p, "measure").collect())).collect();
    }
    let mut out: Vec<(String, Bars)> = Vec::new();
    let mut place = HashMap::new();
    for p in children(root, "measure").flat_map(|m| children(m, "part")) {
        let at = *place.entry(id(p)).or_insert_with(|| {
            out.push((id(p), Vec::new()));
            out.len() - 1
        });
        out[at].1.push(p);
    }
    out
}

#[derive(Clone)]
struct Sound {
    start: f64,
    end: f64,
    staff: String,
    line: u32,
}

/// A voice that ends after its bar does.
pub struct Over {
    pub voice: String,
    pub reach: f64,
    pub line: u32,
}

#[derive(Default)]
pub struct Bar {
    pub index: usize,
    pub number: Option<String>,
    pub line: u32,
    pub free: bool,
    pub implicit: bool,
    /// A section starts at its left, or ends at its right.
    pub opens: bool,
    pub closes: bool,
    /// What the meter asks for, by staff; "" for every staff.
    lengths: HashMap<String, Option<f64>>,
    /// How far any voice sounds, and how far the cursor went (`<forward>` included).
    pub extent: f64,
    pub reach: f64,
    voices: BTreeMap<String, Vec<Sound>>,
    forwards: Vec<(f64, f64)>,
    /// Rounding allowed: half a division for every tuplet note.
    pub slack: f64,
    /// How far each voice with notes or rests of its own reaches.
    pub ends: Vec<f64>,
    pub over: Vec<Over>,
    /// No voice fills the bar and nothing excuses it.
    pub short: bool,
}

impl Bar {
    pub fn length(&self, staff: &str) -> Option<f64> {
        self.lengths.get(staff).or(self.lengths.get("")).copied().flatten()
    }

    /// Whether `<forward>`s account for the hole from start to end.
    fn covered(&self, start: f64, end: f64) -> bool {
        let mut at = start;
        for &(a, b) in &self.forwards {
            if a <= at + EPS && at < b {
                at = b;
            }
        }
        at + self.slack >= end
    }
}

#[derive(Clone)]
struct Open {
    line: u32,
    bar: usize,
    voice: Option<String>,
    note: String,
}

struct Tie {
    end: f64,
    open: Open,
}

pub struct Part {
    pub id: String,
    pub bars: Vec<Bar>,
}

struct Walk<'o> {
    part: Part,
    lines: &'o Lines,
    out: &'o mut Vec<Finding>,
    divisions: Option<f64>,
    meters: HashMap<String, Option<f64>>,
    staves: usize,
    staff_told: bool,
    /// Start of the current bar from the start of the part.
    clock: f64,
    ties: HashMap<i32, Vec<Tie>>,
    slurs: HashMap<String, Open>,
    /// Slur stops written before their start in the same bar: a slur can lead into an earlier-written voice.
    early_slurs: Vec<(String, Open)>,
    tuplets: HashMap<(String, String), Open>,
    beams: HashMap<(String, bool, String), Open>,
    syllables: HashMap<(String, String), Open>,
    wedges: HashMap<String, Open>,
    early_wedges: Vec<(String, Open)>,
}

impl Part {
    pub fn walk(id: String, bars: &[Node], lines: &Lines, out: &mut Vec<Finding>) -> Part {
        let mut w = Walk {
            part: Part { id, bars: Vec::with_capacity(bars.len()) },
            lines,
            out,
            divisions: None,
            meters: HashMap::new(),
            staves: 1,
            staff_told: false,
            clock: 0.0,
            ties: HashMap::new(),
            slurs: HashMap::new(),
            early_slurs: Vec::new(),
            tuplets: HashMap::new(),
            beams: HashMap::new(),
            syllables: HashMap::new(),
            wedges: HashMap::new(),
            early_wedges: Vec::new(),
        };
        for bar in bars {
            w.bar(*bar);
        }
        w.finish();
        w.part
    }

    pub fn finding(&self, rule: Rule, line: u32, bar: usize, voice: Option<&str>, message: String) -> Finding {
        Finding {
            part: Some(self.id.clone()),
            measure: self.bars[bar].number.clone(),
            measure_index: Some(self.bars[bar].index),
            voice: voice.map(str::to_owned),
            ..Finding::new(rule, line, message)
        }
    }
}

impl Walk<'_> {
    fn here(&self) -> usize {
        self.part.bars.len() - 1
    }

    fn now(&mut self) -> &mut Bar {
        self.part.bars.last_mut().expect("inside a bar")
    }

    fn say(&mut self, rule: Rule, line: u32, voice: Option<&str>, message: impl Into<String>) {
        let f = self.part.finding(rule, line, self.here(), voice, message.into());
        self.out.push(f);
    }

    fn say_open(&mut self, rule: Rule, o: &Open, message: impl Into<String>) {
        let f = self.part.finding(rule, o.line, o.bar, o.voice.as_deref(), message.into());
        self.out.push(f);
    }

    fn open(&self, n: Node, voice: Option<&str>, note: &str) -> Open {
        Open { line: self.lines.of(n), bar: self.here(), voice: voice.map(str::to_owned), note: note.to_owned() }
    }

    fn duration(&mut self, n: Node) -> f64 {
        let Some(d) = number(text(n, "duration")).filter(|d| *d > 0.0) else { return 0.0 };
        if self.divisions.is_none() {
            self.say(Rule::DivisionsMissing, self.lines.of(n), None, "a duration appears before any <divisions>");
            self.divisions = Some(1.0);
        }
        d / self.divisions.unwrap_or(1.0)
    }

    fn bar(&mut self, m: Node) {
        // in a timewise score the bar's own attributes are on the <measure> around the <part>
        let holder = if m.has_tag_name("measure") { m } else { m.parent().unwrap_or(m) };
        self.part.bars.push(Bar {
            index: self.part.bars.len() + 1,
            number: holder.attribute("number").map(str::to_owned),
            line: self.lines.of(m),
            free: holder.attribute("non-controlling") == Some("yes"),
            implicit: holder.attribute("implicit") == Some("yes"),
            lengths: self.meters.clone(),
            slack: EPS,
            ..Bar::default()
        });
        let mut cursor = 0.0f64;
        let mut chord_of: Option<(f64, f64)> = None;
        for el in m.children().filter(Node::is_element) {
            match el.tag_name().name() {
                "note" => {
                    let grace = child(el, "grace").is_some();
                    let length = if grace { 0.0 } else { self.duration(el) };
                    if child(el, "chord").is_some() {
                        let start = match chord_of {
                            None => {
                                self.say(Rule::ChordWithoutNote, self.lines.of(el), text(el, "voice"), "a <chord> note has no note before it");
                                cursor
                            }
                            Some((start, main)) => {
                                if length > main + EPS {
                                    let said = format!("a chord member lasts {} beats, its chord {}", show(length), show(main));
                                    self.say(Rule::ChordLonger, self.lines.of(el), text(el, "voice"), said);
                                }
                                start
                            }
                        };
                        self.note(el, start, length, grace, true);
                    } else {
                        chord_of = Some((cursor, length));
                        self.note(el, cursor, length, grace, false);
                        cursor += length;
                    }
                }
                "forward" => {
                    let length = self.duration(el);
                    self.now().forwards.push((cursor, cursor + length));
                    cursor += length;
                    chord_of = None;
                }
                "backup" => {
                    cursor -= self.duration(el);
                    chord_of = None;
                    if cursor < 0.0 {
                        if -cursor > self.now().slack {
                            let said = format!("<backup> goes {} beats past the start of the bar", show(-cursor));
                            self.say(Rule::BackupBeforeStart, self.lines.of(el), None, said);
                        }
                        cursor = 0.0;
                    }
                }
                "attributes" => self.attributes(el, cursor),
                "barline" => self.barline(el),
                "direction" => self.direction(el),
                _ => {}
            }
            let bar = self.now();
            bar.reach = bar.reach.max(cursor);
        }
        self.arithmetic();
        for (_, o) in std::mem::take(&mut self.early_slurs) {
            self.say_open(Rule::SlurUnmatched, &o, "a slur stops, and none was open");
        }
        for (_, o) in std::mem::take(&mut self.early_wedges) {
            self.say_open(Rule::WedgeUnmatched, &o, "a crescendo or diminuendo stops, and none was open");
        }
        self.clock += self.now().reach;
    }

    fn attributes(&mut self, el: Node, cursor: f64) {
        if let Some(d) = child(el, "divisions") {
            self.divisions = number(d.text()).filter(|d| *d > 0.0);
            if self.divisions.is_none() {
                let said = format!("<divisions> is {:?}", d.text().unwrap_or(""));
                self.say(Rule::DivisionsMissing, self.lines.of(d), None, said);
                self.divisions = Some(1.0);
            }
        }
        if let Some(n) = number(text(el, "staves")) {
            self.staves = n as usize;
        }
        let times: Vec<Node> = children(el, "time").collect();
        if !times.is_empty() {
            if times.iter().any(|t| t.attribute("number").is_none()) {
                self.meters.clear();
            }
            for t in times {
                self.meters.insert(t.attribute("number").unwrap_or("").to_owned(), meter(t));
            }
            if cursor <= EPS {
                // a change later in the bar counts from the next one
                let meters = self.meters.clone();
                self.now().lengths = meters;
            }
        }
    }

    fn barline(&mut self, el: Node) {
        let style = matches!(text(el, "bar-style"), Some("light-light" | "light-heavy" | "heavy-light" | "heavy-heavy" | "heavy"));
        if style || child(el, "repeat").is_some() || child(el, "ending").is_some() {
            if el.attribute("location") == Some("left") {
                self.now().opens = true;
            } else {
                self.now().closes = true;
            }
        }
    }

    fn direction(&mut self, el: Node) {
        for w in children(el, "direction-type").flat_map(|d| children(d, "wedge")) {
            let key = w.attribute("number").unwrap_or("1").to_owned();
            let open = self.open(w, None, "");
            match w.attribute("type") {
                Some("crescendo" | "diminuendo") => {
                    if let Some(old) = self.wedges.remove(&key) {
                        self.say_open(Rule::WedgeUnmatched, &old, "a crescendo or diminuendo starts and never stops");
                    }
                    if let Some(i) = self.early_wedges.iter().position(|(k, _)| *k == key) {
                        self.early_wedges.remove(i);
                    } else {
                        self.wedges.insert(key, open);
                    }
                }
                Some("stop") if self.wedges.remove(&key).is_none() => self.early_wedges.push((key, open)),
                _ => {}
            }
        }
    }

    fn note(&mut self, el: Node, start: f64, length: f64, grace: bool, member: bool) {
        let line = self.lines.of(el);
        let written = text(el, "voice").filter(|v| !v.is_empty());
        let staff = text(el, "staff").unwrap_or("1");
        // Notes with no voice are one line only where nothing says otherwise: they are kept apart by staff.
        let voice = written.map_or_else(|| format!("(none, staff {staff})"), str::to_owned);
        if !self.staff_told && number(Some(staff)).is_some_and(|n| n as usize > self.staves) {
            self.staff_told = true;
            let said = format!("a note is on staff {staff}, and the part declares {}", self.staves);
            self.say(Rule::StaffUndeclared, line, written, said);
        }
        let ratio = child(el, "time-modification");
        if !grace {
            let step = 0.5 / self.divisions.unwrap_or(1.0);
            let bar = self.now();
            if ratio.is_some() {
                bar.slack += step;
            }
            bar.extent = bar.extent.max(start + length);
            if child(el, "cue").is_some() {
                // a cue shows another part's music: it takes up time and is nobody's to sing or play
                bar.forwards.push((start, start + length));
            } else if !member && length > 0.0 {
                bar.voices.entry(voice.clone()).or_default().push(Sound { start, end: start + length, staff: staff.to_owned(), line });
            }
            self.written_length(el, length, ratio, written);
        }
        self.pitch(el, start, length, grace, written);
        for notations in children(el, "notations") {
            self.spans(notations, &voice, member);
        }
        if !member {
            self.beaming(el, &voice, grace);
            self.words(el, &voice);
        }
    }

    fn written_length(&mut self, el: Node, length: f64, ratio: Option<Node>, voice: Option<&str>) {
        let (Some(kind), Some(divisions)) = (text(el, "type").and_then(type_length), self.divisions) else { return };
        if let Some(rest) = child(el, "rest") {
            if rest.attribute("measure") == Some("yes") || kind >= 4.0 {
                return; // a whole rest is the sign for a silent bar of any length
            }
        }
        let dots = children(el, "dot").count().min(8) as i32;
        let mut want = kind * (2.0 - 0.5f64.powi(dots));
        if let Some(r) = ratio {
            match (number(text(r, "actual-notes")), number(text(r, "normal-notes"))) {
                (Some(actual), Some(normal)) if actual > 0.0 && normal > 0.0 => want *= normal / actual,
                _ => return,
            }
        }
        // Where the length is not a whole number of divisions a program has to round it.
        let ticks = want * divisions;
        let exact = (ticks - ticks.round()).abs() < EPS;
        if (want - length).abs() > if exact { EPS } else { 1.0 / divisions } {
            let said = format!("written as {} beats, <duration> says {}", show(want), show(length));
            self.say(Rule::DurationMismatch, self.lines.of(el), voice, said);
        }
    }

    fn pitch(&mut self, el: Node, start: f64, length: f64, grace: bool, voice: Option<&str>) {
        let line = self.lines.of(el);
        let ties: HashSet<&str> = children(el, "tie").filter_map(|t| t.attribute("type")).collect();
        if child(el, "rest").is_some() {
            if !ties.is_empty() || children(el, "notations").any(|n| child(n, "tied").is_some()) {
                self.say(Rule::RestTied, line, voice, "a rest carries a tie");
            }
            return;
        }
        let Some(pitch) = child(el, "pitch") else { return };
        let (step, octave) = (text(pitch, "step").unwrap_or("?"), text(pitch, "octave").unwrap_or("?"));
        let alter = number(text(pitch, "alter")).unwrap_or(0.0);
        if let Some((name, want)) = text(el, "accidental").and_then(|a| Some((a, accidental(a)?))) {
            if (want - alter).abs() > EPS {
                let said = format!("printed {name}, but {step}{octave} has alter {}", show(alter));
                self.say(Rule::AccidentalMismatch, line, voice, said);
            }
        }
        let base = match step { "C" => 0, "D" => 2, "E" => 4, "F" => 5, "G" => 7, "A" => 9, "B" => 11, _ => return };
        let Some(octave_number) = number(Some(octave)) else { return };
        if grace || ties.is_empty() {
            return;
        }
        // half semitones, so that quarter tones stay apart; enharmonic spellings of a tie are the same key
        let key = 2 * (base + 12 * octave_number as i32) + (alter * 2.0).round() as i32;
        let at = self.clock + start;
        if ties.contains("stop") {
            let waiting = self.ties.entry(key).or_default();
            let near = (0..waiting.len()).min_by(|&a, &b| (waiting[a].end - at).abs().total_cmp(&(waiting[b].end - at).abs()));
            let bars = &self.part.bars;
            // at the start of a repeat or an ending the tie comes from a bar that is not the one before
            let seam = bars[bars.len() - 1].opens || bars.len() > 1 && bars[bars.len() - 2].closes;
            match near {
                Some(i) => {
                    waiting.remove(i);
                }
                None if !seam => {
                    self.say(Rule::TieUnmatched, line, voice, format!("a tie stops on {step}{octave}, and none started there"));
                }
                None => {}
            }
        }
        if ties.contains("start") {
            let open = self.open(el, voice, &format!("{step}{octave}"));
            self.ties.entry(key).or_default().push(Tie { end: at + length, open });
        }
    }

    fn spans(&mut self, notations: Node, voice: &str, member: bool) {
        for s in children(notations, "slur") {
            let key = s.attribute("number").unwrap_or("1").to_owned();
            let open = self.open(s, Some(voice), "");
            match s.attribute("type") {
                Some("start") => {
                    if let Some(i) = self.early_slurs.iter().position(|(k, _)| *k == key) {
                        self.early_slurs.remove(i);
                    } else if let Some(old) = self.slurs.insert(key, open) {
                        self.say_open(Rule::SlurUnmatched, &old, "a slur starts and never stops");
                    }
                }
                Some("stop") if self.slurs.remove(&key).is_none() => self.early_slurs.push((key, open)),
                _ => {}
            }
        }
        if member {
            return;
        }
        let mut tuplets: Vec<Node> = children(notations, "tuplet").collect();
        tuplets.sort_by_key(|t| t.attribute("type") != Some("start"));
        for t in tuplets {
            let key = (voice.to_owned(), t.attribute("number").unwrap_or("1").to_owned());
            let open = self.open(t, Some(voice), "");
            if t.attribute("type") == Some("start") {
                if let Some(old) = self.tuplets.insert(key, open) {
                    self.say_open(Rule::TupletUnmatched, &old, "a tuplet starts and never stops");
                }
            } else if self.tuplets.remove(&key).is_none() {
                self.say_open(Rule::TupletUnmatched, &open, "a tuplet stops, and none was open");
            }
        }
    }

    fn beaming(&mut self, el: Node, voice: &str, grace: bool) {
        for b in children(el, "beam") {
            let key = (voice.to_owned(), grace, b.attribute("number").unwrap_or("1").to_owned());
            let open = self.open(b, Some(voice), "");
            match b.text().map(str::trim) {
                Some("begin") => {
                    if let Some(old) = self.beams.insert(key, open) {
                        self.say_open(Rule::BeamUnmatched, &old, "a beam begins and never ends");
                    }
                }
                Some(kind @ ("continue" | "end")) => {
                    if !self.beams.contains_key(&key) {
                        self.say_open(Rule::BeamUnmatched, &open, format!("a beam has “{kind}”, and none was open"));
                    } else if kind == "end" {
                        self.beams.remove(&key);
                    }
                }
                _ => {}
            }
        }
    }

    fn words(&mut self, el: Node, voice: &str) {
        for ly in children(el, "lyric") {
            let Some(word) = text(ly, "text").filter(|t| !t.is_empty()) else { continue };
            // several syllables on one note: the first and the last count
            let mut kinds = children(ly, "syllabic").filter_map(|s| s.text().map(str::trim));
            let first = kinds.next().unwrap_or("single");
            let last = kinds.last().unwrap_or(first);
            let line = ly.attribute("number").or(ly.attribute("name")).unwrap_or("1");
            let key = (voice.to_owned(), line.to_owned());
            let open = self.open(ly, Some(voice), word);
            let before = self.syllables.remove(&key).or_else(|| {
                // Many programs number voices only in bars that have several, so a word may begin in
                // voice 2 and go on in a bar with no numbers, or the other way round.
                let bare = |v: &str| v.starts_with('(');
                let near = self.syllables.keys().filter(|(v, l)| *l == key.1 && (bare(v) || bare(voice))).min().cloned();
                near.filter(|_| matches!(first, "middle" | "end")).and_then(|k| self.syllables.remove(&k))
            });
            match (before, matches!(first, "middle" | "end")) {
                (None, true) => {
                    self.say_open(Rule::SyllableUnmatched, &open, format!("“{word}” continues a word that was not begun"));
                }
                (Some(old), false) => {
                    let said = format!("“{}-” begins a word that is not ended", old.note);
                    self.say_open(Rule::SyllableUnmatched, &old, said);
                }
                _ => {}
            }
            if matches!(last, "begin" | "middle") {
                self.syllables.insert(key, open);
            }
        }
    }

    /// Every voice of the bar just read, against itself and against the bar.
    fn arithmetic(&mut self) {
        let mut bar = std::mem::take(self.now());
        let voices = std::mem::take(&mut bar.voices);
        bar.forwards.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (reach, slack) = (bar.extent.max(bar.reach), bar.slack);
        let mut said = Vec::new();
        for (voice, mut sounds) in voices {
            let named = !voice.starts_with('(');
            sounds.sort_by(|a, b| a.start.total_cmp(&b.start));
            let mut last = sounds[0].clone();
            for s in &sounds[1..] {
                let over = last.end - s.start;
                if over > slack && named {
                    if last.staff == s.staff {
                        said.push((Rule::VoiceOverlap, s.line, voice.clone(), format!(
                            "voice {voice}: a note starts at beat {}, and the one before lasts to beat {}", show(s.start + 1.0), show(last.end + 1.0))));
                    } else {
                        said.push((Rule::VoiceSharedByStaves, s.line, voice.clone(),
                            format!("voice {voice} sounds on staves {} and {} at once", last.staff, s.staff)));
                        break;
                    }
                } else if -over > slack && named && !bar.covered(last.end, s.start) {
                    said.push((Rule::VoiceGap, s.line, voice.clone(),
                        format!("voice {voice} has nothing from beat {} to beat {}", show(last.end + 1.0), show(s.start + 1.0))));
                }
                if s.end > last.end {
                    last = s.clone();
                }
            }
            let last = sounds.iter().max_by(|a, b| a.end.total_cmp(&b.end)).expect("a voice has a sound");
            let want = bar.length(&last.staff);
            bar.ends.push(last.end);
            if want.is_some_and(|w| last.end - w > slack) && !bar.free {
                bar.over.push(Over { voice, reach: last.end, line: last.line });
            } else if named && !bar.free && want.unwrap_or(reach).min(reach) - last.end > slack && !bar.covered(last.end, want.unwrap_or(reach).min(reach)) {
                let end = want.unwrap_or(reach).min(reach);
                said.push((Rule::VoiceIncomplete, last.line, voice.clone(),
                    format!("voice {voice} stops after {} of {} beats", show(last.end), show(end))));
            }
        }
        *self.now() = bar;
        for (rule, line, voice, message) in said {
            self.say(rule, line, Some(&voice), message);
        }
    }

    fn finish(&mut self) {
        let ends = |table: Vec<Open>, rule, what: &'static str| table.into_iter().map(move |o| (rule, o, what));
        let mut left: Vec<(Rule, Open, &str)> = Vec::new();
        left.extend(ends(self.slurs.drain().map(|x| x.1).collect(), Rule::SlurUnmatched, "a slur starts and never stops"));
        left.extend(ends(self.tuplets.drain().map(|x| x.1).collect(), Rule::TupletUnmatched, "a tuplet starts and never stops"));
        left.extend(ends(self.beams.drain().map(|x| x.1).collect(), Rule::BeamUnmatched, "a beam begins and never ends"));
        left.extend(ends(self.wedges.drain().map(|x| x.1).collect(), Rule::WedgeUnmatched, "a crescendo or diminuendo starts and never stops"));
        for (rule, o, what) in left {
            self.say_open(rule, &o, what);
        }
        for (_, o) in std::mem::take(&mut self.syllables) {
            let said = format!("“{}-” begins a word that is not ended", o.note);
            self.say_open(Rule::SyllableUnmatched, &o, said);
        }
        for t in std::mem::take(&mut self.ties).into_values().flatten() {
            let said = format!("a tie starts on {}, and nothing there stops it", t.open.note);
            self.say_open(Rule::TieUnmatched, &t.open, said);
        }
        self.short_bars();
    }

    fn short_bars(&mut self) {
        let bars = &self.part.bars;
        let mut short = Vec::new();
        for k in 1..bars.len().saturating_sub(1) {
            // the first bar may be a pickup, and the last completes it
            let (before, b, after) = (&bars[k - 1], &bars[k], &bars[k + 1]);
            let Some(want) = b.length("") else { continue };
            let reach = b.extent.max(b.reach);
            if b.free || b.implicit || reach <= 0.0 || want - reach <= b.slack {
                continue;
            }
            if b.opens || b.closes || before.closes || after.opens {
                continue; // either side of a repeat or a double bar
            }
            let halves = |n: &Bar| n.length("") == Some(want) && (n.extent.max(n.reach) + reach - want).abs() <= n.slack + b.slack;
            if halves(before) || halves(after) {
                continue; // one bar written as two
            }
            short.push(k);
        }
        for k in short {
            self.part.bars[k].short = true;
        }
    }
}
