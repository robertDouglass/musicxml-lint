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
    let mut was = Vec::new();
    for k in 0..counts.iter().copied().max().unwrap_or(0) {
        let here: Vec<&Part> = parts.iter().filter(|p| k < p.bars.len()).collect();
        lengths(&here, k, out);
        let meters: Vec<Option<i64>> = here.iter().map(|p| p.bars[k].length("").map(ticks)).collect();
        let known: Vec<i64> = meters.iter().flatten().copied().collect();
        if known.iter().any(|m| *m != known[0]) {
            if meters != was {
                // said once, where it starts
                let common = self::usual(&known).unwrap_or(0);
                if let Some((p, m)) = here.iter().zip(&meters).find_map(|(p, m)| m.filter(|m| *m != common).map(|m| (p, m))) {
                    let said = format!("part {} has {} beats to the bar here, other parts {}", p.id, untick(m), untick(common));
                    out.push(p.finding(Rule::MeterDisagrees, p.bars[k].line, k, None, said));
                }
            }
            was = meters;
        } else {
            was.clear();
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

/// Bars longer or shorter than their meter. Where several voices all agree on another length it is the time
/// signature that does not hold (free barring, a cadenza, an unmarked change), and that is said once.
fn lengths(parts: &[&Part], k: usize, out: &mut Vec<Finding>) {
    let bars = || parts.iter().map(|p| &p.bars[k]);
    let slack = bars().map(|b| b.slack).fold(EPS, f64::max);
    let ends: Vec<f64> = bars().flat_map(|b| b.ends.iter().copied()).collect();
    let agree = ends.len() > 1 && ends.iter().all(|e| (e - ends[0]).abs() <= slack);
    if let Some(p) = parts.iter().find(|p| !p.bars[k].over.is_empty()) {
        if agree {
            let b = &p.bars[k];
            let want = b.length("").map_or("fewer".into(), show);
            let said = format!("every voice has {} beats, and the time signature gives {want}", show(ends[0]));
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
