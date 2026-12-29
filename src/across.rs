//! What only shows when the parts are held against each other.

use std::collections::{HashMap, HashSet};

use roxmltree::Document;

use crate::load::Lines;
use crate::rules::{Finding, Rule};
use crate::walk::{child, children, show, Part, EPS};

pub fn check(doc: &Document, parts: &[Part], lines: &Lines, out: &mut Vec<Finding>) {
    let root = doc.root_element();
    let have: HashSet<&str> = parts.iter().map(|p| p.id.as_str()).collect();
    for sp in child(root, "part-list").iter().flat_map(|l| children(*l, "score-part")) {
        let id = sp.attribute("id").unwrap_or("");
        if !have.contains(id) {
            let said = format!("part {id} is declared and has no music");
            out.push(Finding { part: Some(id.to_owned()), ..Finding::new(Rule::PartMissing, lines.of(sp), said) });
        }
    }
    jumps(doc, lines, out);
    let counts: Vec<usize> = parts.iter().map(|p| p.bars.len()).collect();
    let usual = usual(&counts).unwrap_or(0);
    for p in parts.iter().filter(|p| p.bars.len() != usual) {
        let line = p.bars.first().map_or(1, |b| b.line);
        let said = format!("part {} has {} bars, the others {usual}", p.id, p.bars.len());
        out.push(Finding { part: Some(p.id.clone()), ..Finding::new(Rule::MeasureCount, line, said) });
    }
    if counts.iter().all(|n| *n == usual) {
        padding(parts, usual, out);
    }
    unsigned(parts, out);
    uneven(parts, usual, out);
    let mut was = Vec::new();
    for k in 0..counts.iter().copied().max().unwrap_or(0) {
        let here: Vec<&Part> = parts.iter().filter(|p| k < p.bars.len()).collect();
        lengths(&here, k, out);
        let meters: Vec<Option<i64>> = here.iter().map(|p| p.bars[k].length("").map(ticks)).collect();
        let known: Vec<i64> = meters.iter().flatten().copied().collect();
        let apart = apart(&here, k, out);
        if known.iter().any(|m| *m != known[0]) && !apart {
            if meters != was {
                // said once, where it starts
                let common = self::usual(&known).unwrap_or(0);
                if let Some((p, m)) = here.iter().zip(&meters).find_map(|(p, m)| m.filter(|m| *m != common).map(|m| (p, m))) {
                    let said = format!("part {} has {} beats to the bar here, other parts {}", p.id, untick(m), untick(common));
                    out.push(p.finding(Rule::MeterDisagrees, p.bars[k].line, k, None, said));
                }
            }
            was = meters;
        } else if !apart {
            was.clear();
        }
    }
}

/// Notes before any time signature, or before any clef. Where another part has one by then, the part has lost its own;
/// where no part has, the file leaves it open. Said once in a part.
fn unsigned(parts: &[Part], out: &mut Vec<Finding>) {
    type Lacks = fn(&crate::walk::Bar) -> Option<u32>;
    let kinds: [(Lacks, Rule, Rule, &str); 2] = [
        (|b| b.untimed, Rule::PartWithoutTime, Rule::TimeMissing, "time signature"),
        (|b| b.unclefed, Rule::PartWithoutClef, Rule::ClefMissing, "clef"),
    ];
    for (lacks, one, all, what) in kinds {
        // the first bar in which each part is known to have been given its own
        let given = |p: &Part, k: usize| p.bars.get(k).is_some_and(|b| lacks(b).is_none() && b.sounds);
        for p in parts {
            let missing = || p.bars.iter().enumerate().filter_map(|(k, b)| Some((k, lacks(b)?)));
            let lost = missing().find_map(|(k, line)| {
                let other = parts.iter().find(|o| !std::ptr::eq(*o, p) && given(o, k))?;
                Some((k, line, other))
            });
            if let Some((k, line, other)) = lost {
                let said = format!("the notes begin and no {what} has been given; part {} has one", other.id);
                out.push(p.finding(one, line, k, None, said));
            } else if let Some((k, line)) = missing().next() {
                out.push(p.finding(all, line, k, None, format!("the notes begin and no {what} has been given")));
            }
        }
    }
}

/// A part that has been given no time signature and most of whose bars last another time than the same bars of the
/// others, which fill theirs: it is in another meter. Now and then a voice stops early and its rests are left out.
/// A part with a time signature is measured bar by bar (`lengths`, `apart`).
fn uneven(parts: &[Part], bars: usize, out: &mut Vec<Finding>) {
    for p in parts {
        let (mut compared, mut off, mut first) = (0, 0, None);
        for k in 0..bars.min(p.bars.len()) {
            let b = &p.bars[k];
            if !b.sounds || b.untimed.is_none() || b.implicit || b.wound_back { continue }
            let others: Vec<&crate::walk::Bar> = parts.iter().filter_map(|o| o.bars.get(k))
                .filter(|o| o.sounds && !o.free && o.length("").is_some_and(|w| (o.lasts() - w).abs() <= o.slack)).collect();
            let Some(want) = others.first().map(|o| o.lasts()) else { continue };
            // rounded durations add up in either part
            let slack = others.iter().map(|o| o.slack).fold(b.slack, f64::max);
            if others.iter().any(|o| (o.lasts() - want).abs() > slack) { continue }
            compared += 1;
            let lasts = b.extent.max(b.reach);
            if (want - lasts).abs() > slack {
                off += 1;
                first.get_or_insert((k, lasts, want));
            }
        }
        if let Some((k, lasts, want)) = first.filter(|_| off >= 2 && 2 * off > compared) {
            let said = format!("{off} of {compared} bars last another time than in the other parts; here {} beats, there {}", show(lasts), show(want));
            out.push(p.finding(Rule::PartUneven, p.bars[k].line, k, None, said));
        }
    }
}

fn ticks(x: f64) -> i64 {
    (x * 1e4).round() as i64
}

fn untick(x: i64) -> String {
    show(x as f64 / 1e4)
}

/// The commonest value; of equals, the one that comes first.
fn usual<T: Copy + Eq + std::hash::Hash>(xs: &[T]) -> Option<T> {
    let mut count: HashMap<T, usize> = HashMap::new();
    xs.iter().for_each(|x| *count.entry(*x).or_default() += 1);
    let most = count.values().max()?;
    xs.iter().copied().find(|x| count[x] == *most)
}

/// Parts that have notes here, each filling its own time signature, and end at different times: from here on they
/// no longer sound together. A part that does not fit its own time signature is told so in `lengths`.
fn apart(parts: &[&Part], k: usize, out: &mut Vec<Finding>) -> bool {
    let whole = |b: &crate::walk::Bar| b.length("").is_some_and(|w| (b.lasts() - w).abs() <= b.slack);
    let full: Vec<&&Part> = parts.iter().filter(|p| p.bars[k].sounds && !p.bars[k].free && !p.bars[k].wound_back && whole(&p.bars[k])).collect();
    let Some(common) = usual(&full.iter().map(|p| ticks(p.bars[k].length("").unwrap_or(0.0))).collect::<Vec<_>>()) else { return false };
    let other = full.iter().find(|p| {
        let b = &p.bars[k];
        (b.lasts() - common as f64 / 1e4).abs() > b.slack + 1e-3
    });
    if let Some(p) = other {
        let said = format!("part {} lasts {} beats here, other parts {}", p.id, show(p.bars[k].lasts()), untick(common));
        out.push(p.finding(Rule::PartsApart, p.bars[k].line, k, None, said));
    }
    other.is_some()
}

/// The printed music of a bar, as every part that says anything about it shows it.
struct Shown {
    first: f64,
    last: f64,
    want: f64,
    /// Rests that are not printed fill the bar up in every one of those parts.
    padded: bool,
    slack: f64,
}

impl Shown {
    fn lasts(&self) -> f64 {
        self.last - self.first
    }
}

fn shown(parts: &[Part], k: usize) -> Option<Shown> {
    let bars = || parts.iter().map(|p| &p.bars[k]);
    let want = bars().next()?.length("")?;
    let slack = bars().map(|b| b.slack).fold(EPS, f64::max);
    if bars().any(|b| b.free || b.length("") != Some(want)) || !bars().any(|b| b.sounds) {
        return None;
    }
    let says: Vec<(&crate::walk::Bar, (f64, f64))> = bars().filter_map(|b| Some((b, b.says()?))).collect();
    let (first, last) = says.first()?.1;
    let agree = says.iter().all(|(_, s)| (s.0 - first).abs() <= slack && (s.1 - last).abs() <= slack);
    let full = |b: &crate::walk::Bar| (b.extent.max(b.reach) - want).abs() <= slack;
    let padded = says.iter().all(|(b, _)| b.padded() && full(b));
    // a bar plainly written short can be the other half of a padded one
    let short = || first <= slack && bars().all(|b| b.extent.max(b.reach) - last <= slack || b.says().is_none());
    (agree && want - (last - first) > slack && (padded || short())).then_some(Shown { first, last, want, padded, slack })
}

/// Bars filled up to the time signature with rests that are not printed. Every `<duration>` adds up, so only what is
/// printed shows the fault: all parts with anything to say stop, or begin, at the same place inside the bar. Two such
/// bars that make up exactly one are one bar written as two (at a double bar, a repeat, the next verse).
fn padding(parts: &[Part], bars: usize, out: &mut Vec<Finding>) {
    let Some(lead) = parts.first() else { return };
    let all: Vec<Option<Shown>> = (0..bars).map(|k| shown(parts, k)).collect();
    let whole = |a: usize, b: usize| {
        let (Some(x), Some(y)) = (&all[a], &all[b]) else { return false };
        let slack = x.slack + y.slack;
        (x.padded || y.padded) && x.first <= x.slack && (x.want - y.want).abs() <= EPS && (x.lasts() + y.lasts() - x.want).abs() <= slack
    };
    let name = |k: usize| lead.bars[k].number.clone().unwrap_or_else(|| (k + 1).to_string());
    let mut told = vec![false; bars];
    let mut say = |a: usize, b: usize, how: &str| {
        let (Some(x), Some(y)) = (&all[a], &all[b]) else { return };
        let said = format!(
            "bars {} and {} are one bar of {} beats, {} + {}{how}; rests that are not printed fill them up, and the music stops for {} beats",
            name(a), name(b), show(x.want), show(x.lasts()), show(y.lasts()),
            show([x, y].iter().filter(|s| s.padded).map(|s| s.want - s.lasts()).sum()));
        out.push(Finding { part: None, ..lead.finding(Rule::SplitBarPadded, lead.bars[a].line, a, None, said) });
        told[a] = true;
        told[b] = true;
    };
    let mut k = 0;
    while k + 1 < bars {
        if whole(k, k + 1) && !parts.iter().any(|p| p.bars[k + 1].timed) {
            say(k, k + 1, "");
            k += 1;
        }
        k += 1;
    }
    // the last bar completes the pickup, and repeats straight into it
    let round = |p: &Part| p.bars[bars - 1].repeats && !p.bars[..bars - 1].iter().any(|b| b.repeats) && !p.bars.iter().any(|b| b.repeated_from);
    if bars > 2 && whole(bars - 1, 0) && parts.iter().all(round) {
        say(bars - 1, 0, ", with the repeat going straight from one to the other");
    }
    // silence before the first note or after the last is heard by nobody
    for k in (1..bars.saturating_sub(1)).filter(|k| !told[*k]) {
        let Some(s) = all[k].as_ref().filter(|s| s.padded) else { continue };
        let said = format!("{} of {} beats are printed; rests that are not printed fill the bar up in every part", show(s.lasts()), show(s.want));
        out.push(Finding { part: None, ..lead.finding(Rule::BarPadded, lead.bars[k].line, k, None, said) });
    }
}

/// Bars longer or shorter than their meter. Where all parts, or several voices of the only part, agree on another
/// length (a voice here and there may stop early) it is the time signature that does not hold (free barring, a cadenza, an unmarked change), and that is
/// said once. One voice on its own has nothing to agree with.
fn lengths(parts: &[&Part], k: usize, out: &mut Vec<Finding>) {
    let bars = || parts.iter().map(|p| &p.bars[k]);
    let slack = bars().map(|b| b.slack).fold(EPS, f64::max);
    let ends: Vec<f64> = bars().flat_map(|b| b.ends.iter().copied()).collect();
    let agree = ends.len() > 1 && ends.iter().all(|e| (e - ends[0]).abs() <= slack);
    let lasts: Vec<f64> = bars().filter(|b| !b.ends.is_empty()).map(|b| b.lasts()).collect();
    // Every part is as long, and at least one of them in all its voices: where each part still has a voice
    // that fits, the others are what is wrong.
    let together = ends.len() > 1
        && lasts.iter().all(|x| (x - lasts[0]).abs() <= slack)
        && bars().any(|b| !b.ends.is_empty() && b.ends.iter().all(|e| (e - lasts[0]).abs() <= slack));
    if let Some(p) = parts.iter().find(|p| !p.bars[k].over.is_empty()) {
        if together {
            let b = &p.bars[k];
            let want = b.length("").map_or("fewer".into(), show);
            let said = format!("every {} has {} beats, and the time signature gives {want}", if agree { "voice" } else { "part" }, show(b.lasts()));
            out.push(p.finding(Rule::MeterMismatch, b.line, k, None, said));
        } else {
            for p in parts {
                for o in &p.bars[k].over {
                    let want = p.bars[k].length("").map_or("fewer".into(), show);
                    let who = if o.voice.starts_with('(') { "the line with no voice number".into() } else { format!("voice {}", o.voice) };
                    let said = format!("{who} reaches {} beats in a bar of {want}", show(o.reach));
                    out.push(p.finding(Rule::BarOverfull, o.line, k, Some(o.voice.as_str()).filter(|v| !v.starts_with('(')), said));
                }
            }
        }
    }
    let short: Vec<&&Part> = parts.iter().filter(|p| p.bars[k].short).collect();
    let all = short.len() == parts.len() && parts.len() > 1 && agree;
    for p in short.iter().take(if all { 1 } else { short.len() }) {
        let b = &p.bars[k];
        let said = format!("{} {} of {} beats", if all { "every part has" } else { "the bar holds" },
            show(b.extent.max(b.reach)), show(b.length("").unwrap_or(0.0)));
        out.push(p.finding(Rule::BarIncomplete, b.line, k, None, said));
    }
}

fn jumps(doc: &Document, lines: &Lines, out: &mut Vec<Finding>) {
    let sounds: Vec<_> = doc.descendants().filter(|n| n.has_tag_name("sound")).collect();
    for (from, to, what) in [("dalsegno", "segno", "dal segno"), ("tocoda", "coda", "to coda")] {
        let marks: HashSet<&str> = sounds.iter().filter_map(|s| s.attribute(to)).collect();
        let mut told = HashSet::new();
        for (s, label) in sounds.iter().filter_map(|s| Some((s, s.attribute(from)?))) {
            if !marks.contains(label) && told.insert(label) {
                out.push(Finding::new(Rule::JumpUnmatched, lines.of(*s), format!("“{what}” jumps to {label:?}, and no <sound {to}> has that name")));
            }
        }
    }
}
