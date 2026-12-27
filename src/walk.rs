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

/// Notes with no voice are one line only where nothing says otherwise: they are kept apart by staff.
fn voice_of(el: Node) -> String {
    match text(el, "voice").filter(|v| !v.is_empty()) {
        Some(v) => v.to_owned(),
        None => format!("(none, staff {})", text(el, "staff").unwrap_or("1")),
    }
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
    rest: bool,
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
    /// Something other than a rest sounds here.
    pub sounds: bool,
    /// Include chord members in the last sounding release. A rest or forward is not a release.
    pub sounding_end: f64,
    pub rest_beyond_meter: f64,
    pub protected: bool,
    pub tied_out: Vec<(f64, String, String, i32)>,
    pub tied_in: HashSet<(String, String, i32)>,
    /// From the first to the last printed note or rest; None where nothing is printed.
    pub shown: Option<(f64, f64)>,
    /// A printed rest shorter than the bar: the part shows where in the bar it is silent.
    pub counts: bool,
    /// Rests that are not printed (`print-object="no"`), and a sign that one of them is meant to last: a fermata.
    pub hidden: Vec<(f64, f64)>,
    pub held_silence: bool,
    /// Where chord symbols and figures stand: over silence they give it a length.
    pub chords: Vec<f64>,
    /// The bar gives another time signature than the one before it. Many programs state the same one again after a
    /// double bar or at a new line.
    pub timed: bool,
    /// Repeat signs: back from here, and the place to go back to.
    pub repeats: bool,
    pub repeated_from: bool,
    /// Voices whose last note is held into the next bar, the file having stepped back to this one's end.
    held: HashSet<String>,
    /// The file ends the bar by going back, to a point after its start: that point, not the longest voice, is its end.
    pub wound_back: bool,
    pub over: Vec<Over>,
    /// No voice fills the bar and nothing excuses it.
    pub short: bool,
}

impl Bar {
    pub fn common_meter(&self) -> Option<f64> {
        if self.free || self.implicit || self.protected || self.lengths.len() != 1 || !self.chords.is_empty() {
            return None;
        }
        self.length("")
    }

    /// How long the part lasts here, by its notes and rests.
    pub fn lasts(&self) -> f64 {
        self.ends.iter().copied().fold(0.0, f64::max)
    }

    pub fn length(&self, staff: &str) -> Option<f64> {
        self.lengths.get(staff).or(self.lengths.get("")).copied().flatten()
    }

    /// What the part says about the length of its printed music here: the stretch from its first to its last printed note
    /// or rest. None where it only rests all through the bar, which says nothing.
    pub fn says(&self) -> Option<(f64, f64)> {
        self.shown.filter(|_| self.sounds || self.counts)
    }

    /// Whether rests that are not printed, and nothing else, fill the bar on both sides of its printed music.
    pub fn padded(&self) -> bool {
        let Some((first, last)) = self.says() else { return false };
        let end = self.extent.max(self.reach);
        let from = |t: f64| self.hidden.iter().any(|h| (h.0 - t).abs() <= self.slack || h.0 < t && h.1 > t + self.slack);
        let to = |t: f64| self.hidden.iter().any(|h| (h.1 - t).abs() <= self.slack || h.1 > t && h.0 < t - self.slack);
        (first <= self.slack || from(0.0) && to(first))
            && (end - last <= self.slack || from(last) && to(end))
            && (first > self.slack || end - last > self.slack)
            && !self.held_silence
            && self.chords.iter().all(|t| *t > first - self.slack && *t < last - self.slack)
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

/// One end of a tie: the time where its two notes should meet.
struct Tie {
    /// Where the note begins.
    from: f64,
    at: f64,
    slack: f64,
    /// Counts the notes of the part, so that a note is never its own partner.
    note: usize,
    open: Open,
}

/// The starts and stops written on one pitch.
#[derive(Default)]
struct Ties {
    starts: Vec<Tie>,
    stops: Vec<Tie>,
}

/// The syllables one note carries in one verse.
struct Sung {
    at: f64,
    voice: String,
    verse: String,
    first: String,
    last: String,
    word: String,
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
    /// The time signature as written.
    sign: String,
    staves: usize,
    staff_told: bool,
    /// Said once in a part: its notes begin and no `<time>` has been read.
    time_told: bool,
    /// Start of the current bar from the start of the part.
    clock: f64,
    notes: usize,
    ties: BTreeMap<i32, Ties>,
    slurs: HashMap<String, Open>,
    /// Slur stops written before their start in the same bar, with their time: a slur can lead into an
    /// earlier-written voice.
    early_slurs: Vec<(String, f64, Open)>,
    tuplets: HashMap<(String, String), Open>,
    beams: HashMap<(String, bool, String), Open>,
    syllables: HashMap<(String, String), Open>,
    /// The words of the current bar, which are matched in the order they are sung.
    sung: Vec<Sung>,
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
            sign: String::new(),
            staves: 1,
            staff_told: false,
            time_told: false,
            clock: 0.0,
            notes: 0,
            ties: BTreeMap::new(),
            slurs: HashMap::new(),
            early_slurs: Vec::new(),
            tuplets: HashMap::new(),
            beams: HashMap::new(),
            syllables: HashMap::new(),
            sung: Vec::new(),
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
        let mut latest: Option<(String, f64)> = None;
        for el in m.children().filter(Node::is_element) {
            if matches!(el.tag_name().name(), "note" | "forward") {
                self.now().wound_back = false;
            }
            match el.tag_name().name() {
                "note" => {
                    let grace = child(el, "grace").is_some();
                    let length = if grace { 0.0 } else { self.duration(el) };
                    if length > 0.0 && self.meters.is_empty() && !self.time_told {
                        // free time is a <time> too (senza-misura); with none at all nothing says how long a bar is
                        self.time_told = true;
                        self.say(Rule::TimeMissing, self.lines.of(el), None, "the notes begin and no time signature has been given");
                    }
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
                        if length > 0.0 {
                            latest = Some((voice_of(el), cursor));
                        }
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
                    let from = cursor;
                    cursor -= self.duration(el);
                    chord_of = None;
                    if let Some((voice, start)) = latest.take() {
                        // a note begun in the bar runs on, and the file goes back to exactly the bar's end
                        let bar = self.now();
                        let end = bar.length("").filter(|w| (cursor - w).abs() <= bar.slack && from - w > bar.slack);
                        if end.is_some_and(|w| w - start > bar.slack) {
                            bar.held.insert(voice);
                        }
                    }
                    if cursor < 0.0 {
                        if -cursor > self.now().slack {
                            let said = format!("<backup> goes {} beats past the start of the bar", show(-cursor));
                            self.say(Rule::BackupBeforeStart, self.lines.of(el), None, said);
                        }
                        cursor = 0.0;
                    }
                    self.now().wound_back = cursor > EPS;
                }
                "harmony" | "figured-bass" => self.now().chords.push(cursor),
                "attributes" => self.attributes(el, cursor),
                "barline" => self.barline(el),
                "direction" => self.direction(el),
                _ => {}
            }
            let bar = self.now();
            bar.reach = bar.reach.max(cursor);
        }
        self.arithmetic();
        self.words();
        for (_, _, o) in std::mem::take(&mut self.early_slurs) {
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
            let sign = times.iter().flat_map(|t| t.descendants()).filter_map(|n| n.text()).flat_map(str::split_whitespace).collect::<Vec<_>>().join(" ");
            self.now().timed = sign != self.sign;
            self.sign = sign;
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
        match child(el, "repeat").and_then(|r| r.attribute("direction")) {
            Some("backward") => self.now().repeats = true,
            Some("forward") => self.now().repeated_from = true,
            _ => {}
        }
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
        let voice = voice_of(el);
        let rest = child(el, "rest").is_some();
        self.notes += 1;
        if !self.staff_told && number(Some(staff)).is_some_and(|n| n as usize > self.staves) {
            self.staff_told = true;
            let said = format!("a note is on staff {staff}, and the part declares {}", self.staves);
            self.say(Rule::StaffUndeclared, line, written, said);
        }
        let ratio = child(el, "time-modification");
        self.now().protected |= grace || child(el, "cue").is_some()
            || children(el, "notations").any(|n| child(n, "fermata").is_some());
        if !grace {
            let step = 0.5 / self.divisions.unwrap_or(1.0);
            let bar = self.now();
            if ratio.is_some() {
                bar.slack += step;
            }
            bar.extent = bar.extent.max(start + length);
            if !rest {
                bar.sounding_end = bar.sounding_end.max(start + length);
            } else if bar.length(staff).is_some_and(|m| (m - start).abs() <= bar.slack) {
                bar.rest_beyond_meter = bar.rest_beyond_meter.max(start + length);
            }
            if length > 0.0 && rest && el.attribute("print-object") == Some("no") {
                bar.hidden.push((start, start + length));
                bar.held_silence |= children(el, "notations").any(|n| child(n, "fermata").is_some());
            } else if length > 0.0 {
                let (first, last) = bar.shown.unwrap_or((start, start));
                bar.shown = Some((first.min(start), last.max(start + length)));
                bar.counts |= rest && bar.length(staff).is_some_and(|w| w - length > bar.slack);
            }
            if child(el, "cue").is_some() {
                // a cue shows another part's music: it takes up time and is nobody's to sing or play
                bar.forwards.push((start, start + length));
            } else if !member && length > 0.0 {
                bar.sounds |= !rest;
                bar.voices.entry(voice.clone()).or_default().push(Sound { start, end: start + length, staff: staff.to_owned(), line, rest });
            }
            self.written_length(el, length, ratio, written);
        }
        self.pitch(el, start, length, written);
        for notations in children(el, "notations") {
            self.spans(notations, start, &voice, member);
        }
        if !member {
            self.beaming(el, &voice, grace);
            self.lyrics(el, start, &voice);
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

    fn pitch(&mut self, el: Node, start: f64, length: f64, voice: Option<&str>) {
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
        if ties.is_empty() {
            return;
        }
        // half semitones, so that quarter tones stay apart; enharmonic spellings of a tie are the same key
        let key = 2 * (base + 12 * octave_number as i32) + (alter * 2.0).round() as i32;
        let staff = || text(el, "staff").unwrap_or("1").to_owned();
        if ties.contains("start") {
            self.now().tied_out.push((start + length, staff(), voice_of(el), key));
        }
        if ties.contains("stop") && start.abs() <= EPS {
            self.now().tied_in.insert((staff(), voice_of(el), key));
        }
        let (at, slack, note) = (self.clock + start, self.now().slack, self.notes);
        let open = self.open(el, voice, &format!("{step}{octave}"));
        let here = self.ties.entry(key).or_default();
        if ties.contains("stop") {
            here.stops.push(Tie { from: at, at, slack, note, open: open.clone() });
        }
        if ties.contains("start") {
            here.starts.push(Tie { from: at, at: at + length, slack, note, open });
        }
    }

    /// A tie joins two notes of one pitch where the first ends and the second begins, in whatever voices they
    /// are written and in whatever order. What meets nowhere may still have a partner in the same bar or the next.
    fn match_ties(&mut self) {
        for (_, Ties { starts, stops }) in std::mem::take(&mut self.ties) {
            let meet = |a: &Tie, b: &Tie| a.note != b.note && (a.at - b.at).abs() <= a.slack + b.slack + 1e-3;
            // both lists are nearly in order of time; a window around each keeps long scores quick
            let alone = |xs: &[Tie], others: &[Tie]| -> Vec<usize> {
                let mut order: Vec<&Tie> = others.iter().collect();
                order.sort_by(|a, b| a.at.total_cmp(&b.at));
                let widest = others.iter().map(|t| t.slack).fold(0.0, f64::max);
                (0..xs.len())
                    .filter(|&i| {
                        let x = &xs[i];
                        let reach = x.slack + widest + 1e-3;
                        let from = order.partition_point(|t| t.at < x.at - reach);
                        !order[from..].iter().take_while(|t| t.at <= x.at + reach).any(|t| meet(x, t))
                    })
                    .collect()
            };
            let mut open = alone(&starts, &stops);
            for i in alone(&stops, &starts) {
                let stop = &stops[i];
                let near = open
                    .iter()
                    .enumerate()
                    .filter(|(_, &j)| {
                        let start = &starts[j];
                        start.note != stop.note && start.from <= stop.at + EPS && start.open.bar.abs_diff(stop.open.bar) <= 1
                    })
                    .min_by(|a, b| (starts[*a.1].at - stop.at).abs().total_cmp(&(starts[*b.1].at - stop.at).abs()))
                    .map(|(k, _)| k);
                // at the start of a repeat or an ending the tie comes from a bar that is not the one before
                let (bars, k) = (&self.part.bars, stop.open.bar);
                let seam = bars[k].opens || k > 0 && bars[k - 1].closes;
                if let Some(k) = near {
                    open.remove(k);
                } else if !seam {
                    let said = format!("a tie stops on {}, and none started there", stop.open.note);
                    self.say_open(Rule::TieUnmatched, &stop.open, said);
                }
            }
            for j in open {
                let said = format!("a tie starts on {}, and nothing there stops it", starts[j].open.note);
                self.say_open(Rule::TieUnmatched, &starts[j].open, said);
            }
        }
    }

    fn spans(&mut self, notations: Node, at: f64, voice: &str, member: bool) {
        for s in children(notations, "slur") {
            let key = s.attribute("number").unwrap_or("1").to_owned();
            let open = self.open(s, Some(voice), "");
            match s.attribute("type") {
                Some("start") => {
                    if let Some(i) = self.early_slurs.iter().position(|(k, stop, o)| {
                        // at the same time it is a slur only between two voices
                        *k == key && (at < stop - EPS || at <= stop + EPS && o.voice.as_deref() != Some(voice))
                    }) {
                        self.early_slurs.remove(i);
                    } else if let Some(old) = self.slurs.insert(key, open) {
                        self.say_open(Rule::SlurUnmatched, &old, "a slur starts and never stops");
                    }
                }
                Some("stop") if self.slurs.remove(&key).is_none() => self.early_slurs.push((key, at, open)),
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

    fn lyrics(&mut self, el: Node, start: f64, voice: &str) {
        for ly in children(el, "lyric") {
            // Several syllables can share a note, each <text> after its own <syllabic>; the first and the last
            // count, and a blank one is only spacing.
            let (mut kind, mut syllables) = (None, Vec::new());
            for c in ly.children().filter(Node::is_element) {
                let said = c.text().unwrap_or("").trim();
                match c.tag_name().name() {
                    "syllabic" => kind = Some(said),
                    "text" => {
                        let kind = kind.take();
                        if !said.is_empty() {
                            syllables.push((kind, said));
                        }
                    }
                    _ => {}
                }
            }
            let (Some(first), Some(last)) = (syllables.first(), syllables.last()) else { continue };
            let kinds = || syllables.iter().filter_map(|s| s.0);
            let sung = Sung {
                at: start,
                voice: voice.to_owned(),
                verse: ly.attribute("number").or(ly.attribute("name")).unwrap_or("1").to_owned(),
                first: kinds().next().unwrap_or("single").to_owned(),
                last: kinds().next_back().unwrap_or("single").to_owned(),
                word: first.1.to_owned(),
                open: self.open(ly, Some(voice), last.1),
            };
            self.sung.push(sung);
        }
    }

    /// The words of the bar just read. A word may begin in one voice and go on in another: a line of music
    /// changes voice, and many programs number voices only in bars that have several.
    fn words(&mut self) {
        let mut sung = std::mem::take(&mut self.sung);
        sung.sort_by(|a, b| a.at.total_cmp(&b.at));
        for s in sung {
            let goes_on = matches!(s.first.as_str(), "middle" | "end");
            let key = (s.voice, s.verse);
            let before = self.syllables.remove(&key).or_else(|| {
                let latest = self.syllables.iter().filter(|((_, verse), _)| goes_on && *verse == key.1);
                let k = latest.max_by_key(|(k, o)| (o.bar, o.line, *k)).map(|(k, _)| k.clone())?;
                self.syllables.remove(&k)
            });
            match (before, goes_on) {
                (None, true) => {
                    self.say_open(Rule::SyllableUnmatched, &s.open, format!("“{}” continues a word that was not begun", s.word));
                }
                (Some(old), false) => {
                    let said = format!("“{}-” begins a word that is not ended", old.note);
                    self.say_open(Rule::SyllableUnmatched, &old, said);
                }
                _ => {}
            }
            if matches!(s.last.as_str(), "begin" | "middle") {
                self.syllables.insert(key, s.open);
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
            // what has sounded so far: the note, and the note or rest, that lasts longest
            let (mut note, mut last): (Option<Sound>, Sound) = (None, sounds[0].clone());
            for (i, s) in sounds.iter().enumerate() {
                let over = |x: &Sound| x.end - s.start > slack;
                let hit = note.as_ref().filter(|x| !s.rest && over(x));
                if let Some(x) = hit.or((i > 0 && over(&last)).then_some(&last)).filter(|_| named) {
                    if x.staff != s.staff {
                        said.push((Rule::VoiceSharedByStaves, s.line, voice.clone(),
                            format!("voice {voice} sounds on staves {} and {} at once", x.staff, s.staff)));
                        break;
                    }
                    let (rule, what) = if hit.is_some() { (Rule::VoiceOverlap, ("note", "one")) } else {
                        let name = |x: &Sound| if x.rest { "rest" } else { "note" };
                        (Rule::RestOverlap, (name(s), name(x)))
                    };
                    said.push((rule, s.line, voice.clone(), format!(
                        "voice {voice}: a {} starts at beat {}, and the {} before lasts to beat {}", what.0, show(s.start + 1.0), what.1, show(x.end + 1.0))));
                } else if s.start - last.end > slack && named && !bar.covered(last.end, s.start) {
                    said.push((Rule::VoiceGap, s.line, voice.clone(),
                        format!("voice {voice} has nothing from beat {} to beat {}", show(last.end + 1.0), show(s.start + 1.0))));
                }
                if !s.rest && note.as_ref().is_none_or(|x| s.end > x.end) {
                    note = Some(s.clone());
                }
                if s.end > last.end {
                    last = s.clone();
                }
            }
            let last = sounds.iter().max_by(|a, b| a.end.total_cmp(&b.end)).expect("a voice has a sound");
            let want = bar.length(&last.staff);
            if let Some(w) = want.filter(|w| last.end > *w && bar.held.contains(&voice)) {
                bar.ends.push(w);
                continue;
            }
            bar.ends.push(last.end);
            if want.is_some_and(|w| last.end - w > slack) && !bar.free {
                bar.over.push(Over { voice, reach: last.end, line: last.line });
            } else if named && !bar.free && want.unwrap_or(reach).min(reach) - last.end > slack && !bar.covered(last.end, want.unwrap_or(reach).min(reach)) {
                let end = want.unwrap_or(reach).min(reach);
                said.push((Rule::VoiceIncomplete, last.line, voice.clone(),
                    format!("voice {voice} stops after {} of {} beats", show(last.end), show(end))));
            }
        }
        if !bar.held.is_empty() && bar.over.is_empty() {
            // the next bar begins at the barline, not where the held note ends
            bar.extent = bar.lasts();
            bar.reach = bar.extent;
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
        self.match_ties();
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
