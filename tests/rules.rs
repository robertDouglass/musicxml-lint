//! Each rule with a score that breaks it, and beside it the legal score it could be mistaken for.

use std::io::Write;

use musicxml_lint::{check, Finding};

const ATTR: &str = "<attributes><divisions>4</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>";

fn score(parts: &[&[&str]]) -> String {
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<score-partwise version=\"4.0\"><part-list>");
    for i in 1..=parts.len() {
        s += &format!("<score-part id=\"P{i}\"><part-name>P{i}</part-name></score-part>");
    }
    s += "</part-list>";
    for (i, bars) in parts.iter().enumerate() {
        s += &format!("<part id=\"P{}\">", i + 1);
        for (k, bar) in bars.iter().enumerate() {
            // a bar may bring its own attributes for the <measure>, before a "|"
            let (own, body) = bar.split_once('|').unwrap_or(("", bar));
            s += &format!("\n<measure number=\"{}\" {own}>{}{body}</measure>", k + 1, if k == 0 { ATTR } else { "" });
        }
        s += "</part>";
    }
    s + "</score-partwise>"
}

/// A note of `d` sixteenths. `extra` goes between duration and voice, `tail` after the type.
fn full(step: &str, d: u32, voice: &str, extra: &str, tail: &str) -> String {
    let kind = match d { 1 => "16th", 2 => "eighth", 4 => "quarter", 8 => "half", 16 => "whole", _ => "" };
    let kind = if kind.is_empty() { String::new() } else { format!("<type>{kind}</type>") };
    let voice = if voice.is_empty() { String::new() } else { format!("<voice>{voice}</voice>") };
    format!("<note><pitch><step>{step}</step><octave>4</octave></pitch><duration>{d}</duration>{extra}{voice}{kind}{tail}</note>")
}

fn n(d: u32, voice: &str) -> String {
    full("C", d, voice, "", "")
}

fn back(d: u32) -> String {
    format!("<backup><duration>{d}</duration></backup>")
}

fn forward(d: u32) -> String {
    format!("<forward><duration>{d}</duration></forward>")
}

fn found(xml: &str) -> Vec<Finding> {
    check(xml.as_bytes()).expect("readable")
}

#[track_caller]
fn expect(parts: &[&[&str]], rules: &[&str]) {
    let all = found(&score(parts));
    let got: Vec<&str> = all.iter().map(|f| f.rule.id()).collect();
    assert_eq!(got, rules, "{all:#?}");
}

/// One part, the bar under test between two full ones, so that it is neither a pickup nor a last bar.
#[track_caller]
fn middle(bar: &str, rules: &[&str]) {
    expect(&[&[&n(16, "1"), bar, &n(16, "1")]], rules);
}

#[test]
fn a_correct_score_has_no_findings() {
    middle(&(n(16, "1") + &back(16) + &n(8, "2") + &n(8, "2")), &[]);
}

#[test]
fn schema_errors_say_where() {
    let xml = score(&[&[&n(16, "1"), &n(16, "1").replace("whole", "huge")]]);
    let f = found(&xml);
    assert_eq!((f.len(), f[0].rule.id(), f[0].line), (1, "schema", 4));
    assert_eq!((f[0].part.as_deref(), f[0].measure.as_deref()), (Some("P1"), Some("2")));
    // a reference to nothing
    let f = found(&score(&[&[&n(16, "1")]]).replace("<part id=\"P1\">", "<part id=\"P9\">"));
    assert!(f.iter().any(|f| f.rule.id() == "schema") && f.iter().any(|f| f.rule.id() == "part-missing"), "{f:#?}");
}

#[test]
fn a_voice_that_runs_past_its_bar() {
    middle(&(n(16, "1") + &back(16) + &n(16, "2") + &n(4, "2")), &["bar-overfull"]);
    // alone in the score there is nothing to say the time signature is what is wrong
    middle(&(n(16, "1") + &n(4, "1")), &["bar-overfull"]);
}

#[test]
fn a_bar_every_voice_makes_longer_is_the_meters_fault() {
    let long = n(16, "1") + &n(8, "1");
    expect(&[&[&n(16, "1"), &long], &[&n(16, "1"), &long]], &["meter-mismatch"]);
}

#[test]
fn free_time_has_no_length_to_break() {
    let free = String::from("<attributes><time><senza-misura/></time></attributes>") + &n(16, "1") + &n(8, "1");
    middle(&free, &[]);
    middle(&(String::from("non-controlling=\"yes\"|") + &n(16, "1") + &n(8, "1")), &[]);
}

#[test]
fn added_and_mixed_meters_are_summed() {
    for time in ["<beats>3+2</beats><beat-type>8</beat-type>", "<beats>1</beats><beat-type>4</beat-type><beats>3</beats><beat-type>8</beat-type>"] {
        let bar = format!("<attributes><time>{time}</time></attributes>{}{}", n(8, "1"), n(2, "1"));
        expect(&[&[&n(16, "1"), &bar, &(n(8, "1") + &n(2, "1")), &(n(8, "1") + &n(2, "1"))]], &[]);
    }
}

#[test]
fn a_short_bar_and_the_short_bars_that_are_right() {
    let (short, full) = (n(8, "1"), n(16, "1"));
    middle(&short, &["bar-incomplete"]);
    expect(&[&[&short, &full, &full, &short]], &[]); // a pickup, and the last bar that completes it
    middle(&format!("implicit=\"yes\"|{short}"), &[]);
    expect(&[&[&full, &short, &short, &full]], &[]); // one bar written as two
    let double = "<barline location=\"right\"><bar-style>light-light</bar-style></barline>";
    middle(&(short.clone() + double), &[]);
    middle(&(short.clone() + &forward(8)), &[]); // the silence is written down
    expect(&[&[&full, &short, &full], &[&full, &short, &full]], &["bar-incomplete"]); // said once
}

#[test]
fn voices_that_overlap() {
    middle(&(n(8, "1") + &back(4) + &n(8, "1") + &n(4, "1")), &["voice-overlap"]);
    // the same times in two voices, the late one led in by a <forward>
    middle(&(n(8, "1") + &n(8, "1") + &back(16) + &forward(4) + &n(8, "2") + &n(4, "2")), &[]);
}

#[test]
fn notes_without_a_voice_are_not_accused_of_overlapping() {
    middle(&(n(16, "") + &back(16) + &n(8, "") + &n(8, "")), &[]);
}

#[test]
fn one_voice_number_on_two_staves() {
    let staves = "<attributes><staves>2</staves></attributes>";
    let on = |s: u32| full("C", 16, "1", "", &format!("<staff>{s}</staff>"));
    middle(&(String::from(staves) + &on(1) + &back(16) + &on(2)), &["voice-shared-by-staves"]);
    middle(&on(2), &["staff-undeclared"]);
}

#[test]
fn holes_and_voices_that_stop_early() {
    let one = n(16, "1") + &back(16);
    middle(&(one.clone() + &n(4, "2") + &forward(4) + &n(8, "2")), &[]);
    middle(&(one.clone() + &n(4, "2") + &back(4) + &n(8, "3") + &n(8, "2") + &back(8) + &n(8, "3")), &["voice-gap"]);
    middle(&(one.clone() + &n(8, "2")), &["voice-incomplete"]);
    middle(&(one + &n(8, "2") + &forward(8)), &[]);
}

#[test]
fn cue_notes_take_time_and_belong_to_no_voice() {
    let cue = "<note><cue/><pitch><step>C</step><octave>4</octave></pitch><duration>8</duration><voice>1</voice><type>half</type></note>";
    middle(&(n(8, "1") + cue), &[]);
    middle(&(n(16, "1") + &back(16) + cue + &forward(8)), &[]);
}

#[test]
fn grace_notes_take_no_time() {
    let grace = "<note><grace/><pitch><step>C</step><octave>4</octave></pitch><voice>1</voice><type>eighth</type></note>";
    middle(&(String::from(grace) + &n(16, "1")), &[]);
}

#[test]
fn backup_past_the_start() {
    middle(&(n(16, "1") + &back(20) + &n(16, "2")), &["backup-before-start"]);
}

#[test]
fn durations_against_what_is_written() {
    middle(&(full("C", 6, "1", "", "<type>quarter</type>") + &n(8, "1") + &n(2, "1")), &["duration-mismatch"]);
    middle(&(full("C", 6, "1", "", "<type>quarter</type><dot/>") + &n(8, "1") + &n(2, "1")), &[]);
    let rest = "<note><rest/><duration>12</duration><voice>1</voice><type>whole</type></note>";
    middle(&(String::from("<attributes><time><beats>3</beats><beat-type>4</beat-type></time></attributes>") + rest), &["bar-overfull"]);
}

#[test]
fn triplets_that_the_divisions_cannot_hold_are_rounding() {
    // three eighths in a quarter of 4 divisions: 1.33 each, written 1, 1, 2
    let t = |d: u32| full("C", d, "1", "", "").replace("<type>16th</type>", "<type>eighth</type>").replace("</type>",
        "</type><time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>");
    middle(&(t(1) + &t(1) + &t(2) + &n(4, "1") + &n(8, "1")), &[]);
}

#[test]
fn chords() {
    let member = |d: u32| n(d, "1").replace("<pitch>", "<chord/><pitch>");
    middle(&(n(16, "1") + &member(16)), &[]);
    middle(&(member(16) + &n(16, "1")), &["chord-without-note"]);
    middle(&(n(8, "1") + &member(16) + &n(8, "1")), &["chord-longer"]);
}

#[test]
fn divisions_have_to_come_first() {
    let xml = score(&[&[&n(1, "1").replace("16th", "quarter")]]).replace("<divisions>4</divisions>", "");
    assert_eq!(found(&xml)[0].rule.id(), "divisions-missing");
}

#[test]
fn parts_against_each_other() {
    let bar = n(16, "1");
    expect(&[&[&bar, &bar], &[&bar, &bar], &[&bar]], &["measure-count"]);
    let three = String::from("<attributes><time><beats>3</beats><beat-type>4</beat-type></time></attributes>") + &n(8, "1") + &n(4, "1");
    let next = n(8, "1") + &n(4, "1");
    expect(&[&[&bar, &bar, &bar], &[&bar, &bar, &bar], &[&bar, &three, &next]], &["meter-disagrees"]);
}

#[test]
fn ties() {
    let tie = |step: &str, kinds: &[&str]| full(step, 16, "1", &kinds.iter().map(|k| format!("<tie type=\"{k}\"/>")).collect::<String>(), "");
    expect(&[&[&tie("C", &["start"]), &tie("C", &["stop", "start"]), &tie("C", &["stop"])]], &[]);
    expect(&[&[&tie("C", &["start"]), &tie("D", &["stop"])]], &["tie-unmatched", "tie-unmatched"]);
    let rest = "<note><rest/><duration>16</duration><tie type=\"start\"/><voice>1</voice></note>";
    middle(rest, &["rest-tied"]);
    // into a second ending, from a bar that is not the one before
    let ending = |n: u32, side: &str, kind: &str| format!("<barline location=\"{side}\"><ending number=\"{n}\" type=\"{kind}\"/></barline>");
    let second = ending(2, "left", "start") + &tie("C", &["stop"]) + &ending(2, "right", "stop");
    let first = ending(1, "left", "start") + &tie("C", &["stop"]) + &ending(1, "right", "stop");
    expect(&[&[&tie("C", &["start"]), &first, &second]], &[]);
}

#[test]
fn slurs_tuplets_beams_wedges() {
    let mark = |m: &str| full("C", 16, "1", "", &format!("<notations>{m}</notations>"));
    let slur = |k: &str| mark(&format!("<slur type=\"{k}\" number=\"1\"/>"));
    expect(&[&[&slur("start"), &slur("stop")]], &[]);
    middle(&slur("start"), &["slur-unmatched"]);
    middle(&slur("stop"), &["slur-unmatched"]);
    // the stop is written first, in an earlier voice of the same bar
    middle(&(slur("stop") + &back(16) + &slur("start").replace("<voice>1", "<voice>2")), &[]);
    middle(&mark("<tuplet type=\"start\"/><tuplet type=\"stop\"/>"), &[]);
    middle(&mark("<tuplet type=\"stop\"/>"), &["tuplet-unmatched"]);
    let beam = |k: &str| full("C", 2, "1", "", &format!("<beam number=\"1\">{k}</beam>"));
    middle(&(beam("begin") + &beam("end") + &n(4, "1") + &n(8, "1")), &[]);
    middle(&(beam("begin") + &beam("continue") + &n(4, "1") + &n(8, "1")), &["beam-unmatched"]);
    let wedge = |k: &str| format!("<direction><direction-type><wedge type=\"{k}\"/></direction-type></direction>");
    middle(&(wedge("crescendo") + &n(16, "1") + &wedge("stop")), &[]);
    middle(&(wedge("diminuendo") + &n(16, "1")), &["wedge-unmatched"]);
}

#[test]
fn syllables() {
    let sung = |kind: &str, text: &str, verse: u32| {
        full("C", 16, "1", "", &format!("<lyric number=\"{verse}\"><syllabic>{kind}</syllabic><text>{text}</text></lyric>"))
    };
    expect(&[&[&sung("begin", "Al", 1), &n(16, "1"), &sung("middle", "le", 1), &sung("end", "lu", 1)]], &[]);
    expect(&[&[&sung("begin", "Al", 1), &sung("single", "day", 1)]], &["syllable-unmatched"]);
    expect(&[&[&sung("end", "lu", 1)]], &["syllable-unmatched"]);
    expect(&[&[&sung("begin", "Al", 1), &sung("end", "lu", 2)]], &["syllable-unmatched", "syllable-unmatched"]);
    // the bar in between has one voice, and so no voice numbers
    let bare = sung("middle", "le", 1).replace("<voice>1</voice>", "");
    expect(&[&[&sung("begin", "Al", 1), &bare, &sung("end", "lu", 1)]], &[]);
}

#[test]
fn accidentals_and_jumps() {
    let sharp = full("F", 16, "1", "", "<accidental>sharp</accidental>");
    middle(&sharp, &["accidental-mismatch"]);
    middle(&sharp.replace("<octave>", "<alter>1</alter><octave>"), &[]);
    middle(&(n(16, "1") + "<sound dalsegno=\"a\"/>"), &["jump-unmatched"]);
    middle(&(String::from("<sound segno=\"a\"/>") + &n(16, "1") + "<sound dalsegno=\"a\"/>"), &[]);
}

#[test]
fn timewise_scores_are_read_too() {
    let xml = format!("<score-timewise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name/></score-part></part-list>\
        <measure number=\"1\"><part id=\"P1\">{ATTR}{}</part></measure>\
        <measure number=\"2\"><part id=\"P1\">{}{}</part></measure></score-timewise>", n(16, "1"), n(16, "1"), n(4, "1"));
    let f = found(&xml);
    assert_eq!((f.len(), f[0].rule.id(), f[0].measure.as_deref()), (1, "bar-overfull", Some("2")), "{f:#?}");
}

fn mxl(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in members {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn mxl_and_encodings() {
    let xml = score(&[&[&n(16, "1")]]);
    let index = b"<container><rootfiles><rootfile full-path=\"a/score.xml\"/></rootfiles></container>";
    let good = mxl(&[("META-INF/container.xml", index), ("a/score.xml", xml.as_bytes())]);
    assert_eq!(check(&good), Ok(vec![]));
    let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain(xml.replace("UTF-8", "UTF-16").encode_utf16().flat_map(u16::to_le_bytes)).collect();
    assert_eq!(check(&wide), Ok(vec![]));
    let latin = xml.replace("UTF-8", "ISO-8859-1").replace(">P1</part-name>", ">\u{1}</part-name>");
    let latin: Vec<u8> = latin.bytes().map(|b| if b == 1 { 0xe9 } else { b }).collect();
    assert_eq!(check(&latin), Ok(vec![]));
    assert!(check(&mxl(&[("a/score.xml", xml.as_bytes())])).is_err());
}

#[test]
fn what_is_not_a_score_is_refused_and_does_not_panic() {
    let bomb = "<!DOCTYPE score-partwise [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;\">]><score-partwise>&b;</score-partwise>";
    for bad in ["", "PK", "PK\u{3}\u{4}zzz", "hello", "<a/>", "<score-partwise>", bomb] {
        assert!(check(bad.as_bytes()).is_err(), "{bad}");
    }
    assert!(check(&[0xff, 0xfe, 0x00]).is_err());
    let deep = format!("<score-partwise>{}{}</score-partwise>", "<a>".repeat(100_000), "</a>".repeat(100_000));
    assert!(check(deep.as_bytes()).is_err());
    for odd in ["-5", "0", "NaN", "1e400", "99999999999999999999", ""] {
        let _ = found(&score(&[&[&n(16, "1")]]).replace("<divisions>4", &format!("<divisions>{odd}")));
        let _ = found(&score(&[&[&n(16, "1")]]).replace("<duration>16", &format!("<duration>{odd}")));
    }
}
