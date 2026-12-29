//! Each rule with a score that breaks it, and beside it the legal score it could be mistaken for.

use std::io::Write;

use musicxml_lint::{check, Finding};

const ATTR: &str = "<attributes><divisions>4</divisions><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>G</sign><line>2</line></clef></attributes>";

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
fn notes_before_any_time_signature() {
    let bare = |xml: String| xml.replacen("<time><beats>4</beats><beat-type>4</beat-type></time>", "", 1);
    // said once, at the first note, however many bars follow
    let f = found(&bare(score(&[&[&n(16, "1"), &n(16, "1"), &n(16, "1")]])));
    assert_eq!(f.iter().map(|f| f.rule.id()).collect::<Vec<_>>(), ["time-missing"], "{f:#?}");
    assert_eq!((f[0].part.as_deref(), f[0].measure.as_deref()), (Some("P1"), Some("1")));
    // a time signature that comes only later leaves the bars before it without one
    let late = time(4, 4) + &n(16, "1");
    let f = found(&bare(score(&[&[&n(16, "1"), &late, &n(16, "1")]])));
    assert_eq!(f.iter().map(|f| f.rule.id()).collect::<Vec<_>>(), ["time-missing"], "{f:#?}");
    assert_eq!(f[0].measure.as_deref(), Some("1"));
    // free time is stated, so it is not missing
    let free = bare(score(&[&[&n(16, "1"), &n(8, "1")]])).replacen("</divisions>", "</divisions><time><senza-misura/></time>", 1);
    assert!(found(&free).is_empty(), "{:#?}", found(&free));
}

const TIME: &str = "<time><beats>4</beats><beat-type>4</beat-type></time>";
const CLEF: &str = "<clef><sign>G</sign><line>2</line></clef>";

#[track_caller]
fn told(xml: &str, want: &[(&str, &str, &str)]) {
    let f = found(xml);
    let got: Vec<_> = f.iter().map(|f| (f.rule.id(), f.part.as_deref().unwrap_or(""), f.measure.as_deref().unwrap_or(""))).collect();
    assert_eq!(got, want, "{f:#?}");
}

#[test]
fn a_part_with_no_time_signature_beside_one_that_has() {
    let w = n(16, "1");
    let two = score(&[&[&w, &w], &[&w, &w]]);
    told(&two.replacen(TIME, "", 1), &[("part-without-time", "P1", "1")]);
    // no part has one: the file leaves it open, and nothing contradicts anything
    told(&two.replace(TIME, ""), &[("time-missing", "P1", "1"), ("time-missing", "P2", "1")]);
    // rests count too: the staff is printed with no time signature all the same
    let rest = "<note><rest measure=\"yes\"/><duration>16</duration></note>";
    let late = time(4, 4) + &w;
    told(&score(&[&[rest, &late], &[&w, &w]]).replacen(TIME, "", 1), &[("part-without-time", "P1", "1")]);
    // both begin free and one is given its signature a bar later than the other
    told(&score(&[&[&w, &w, &late], &[&w, &late, &w]]).replace(&[TIME, CLEF].concat(), CLEF),
         &[("part-without-time", "P1", "2"), ("time-missing", "P2", "1")]);
    // free time is a time signature
    told(&two.replacen(TIME, "<time><senza-misura/></time>", 1), &[]);
    // a part that has only begun to exist: no note, no rest, nothing to time
    told(&score(&[&["", &late], &[&w, &w]]).replacen(TIME, "", 1), &[]);
}

#[test]
fn a_part_with_no_clef_beside_one_that_has() {
    let w = n(16, "1");
    let two = score(&[&[&w, &w], &[&w, &w]]);
    told(&two.replacen(CLEF, "", 1), &[("part-without-clef", "P1", "1")]);
    told(&two.replace(CLEF, ""), &[("clef-missing", "P1", "1"), ("clef-missing", "P2", "1")]);
    // unpitched percussion and rests need none
    let drum = w.replace("pitch>", "unpitched>").replace("step>", "display-step>").replace("octave>", "display-octave>");
    told(&score(&[&[&drum, &drum], &[&w, &w]]).replacen(CLEF, "", 1), &[]);
    // the second staff of a part has a clef of its own to state
    let low = String::from("<attributes><staves>2</staves></attributes>")
        + &full("C", 16, "1", "", "<staff>1</staff>") + &back(16) + &full("C", 16, "5", "", "<staff>2</staff>");
    told(&score(&[&[&low], &[&w]]), &[("part-without-clef", "P1", "1")]);
}

#[test]
fn a_part_in_another_meter_than_the_others() {
    // twelve sixteenths against sixteen, bar after bar, in a part that states no meter
    let (short, w) = (n(12, "1"), n(16, "1"));
    let xml = score(&[&[&short, &short, &short, &short], &[&w, &w, &w, &w]]);
    let f = found(&xml.replacen(TIME, "", 1));
    assert!(f.iter().any(|f| f.rule.id() == "part-uneven" && f.part.as_deref() == Some("P1")), "{f:#?}");
    // one that stops early now and then has only left its rests out
    let f = found(&score(&[&[&w, &short, &w, &w], &[&w, &w, &w, &w]]).replacen(TIME, "", 1));
    assert!(!f.iter().any(|f| f.rule.id() == "part-uneven"), "{f:#?}");
    // two groups of thirds rounded in one part only
    let rounded = "<attributes><divisions>100</divisions></attributes>".to_owned()
        + &"<note><pitch><step>C</step><octave>4</octave></pitch><duration>33</duration><voice>1</voice><type>eighth</type><time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification></note>".repeat(12);
    let f = found(&score(&[&[&rounded, &rounded, &rounded], &[&w, &w, &w]]));
    assert!(!f.iter().any(|f| f.rule.id() == "part-uneven"), "{f:#?}");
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
    let staves = "<attributes><staves>2</staves><clef number=\"2\"><sign>F</sign><line>4</line></clef></attributes>";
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
    expect(&[&[&bar, &bar, &bar], &[&bar, &bar, &bar], &[&bar, &three, &next]], &["parts-apart", "parts-apart"]);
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

fn time(beats: u32, kind: u32) -> String {
    format!("<attributes><time><beats>{beats}</beats><beat-type>{kind}</beat-type></time></attributes>")
}

#[test]
fn parts_that_come_apart() {
    let (four, six) = (n(16, "1"), n(8, "1") + &n(8, "1") + &n(8, "1"));
    let compound = time(12, 8) + &six;
    expect(&[&[&four, &four], &[&compound, &six]], &["parts-apart", "parts-apart"]);
    // a silent part cannot come apart from the others, though its time signature differs
    let rest = |d: u32| format!("<note><rest measure=\"yes\"/><duration>{d}</duration><voice>1</voice></note>");
    expect(&[&[&rest(16), &rest(16)], &[&compound, &six]], &["meter-disagrees"]);
    // written so on purpose
    let free = |b: &str| format!("non-controlling=\"yes\"|{b}");
    expect(&[&[&free(&four)], &[&free(&compound)]], &["meter-disagrees"]);
    // the longer part steps back to where the other ends
    expect(&[&[&four, &four], &[&(compound.clone() + &back(8)), &four]], &["meter-disagrees"]);
    // the same length by another name
    expect(&[&[&four], &[&(time(2, 2) + &four)]], &[]);
}

#[test]
fn a_long_bar_is_the_meters_fault_only_if_all_parts_are_as_long() {
    let long = n(16, "1") + &n(4, "1");
    let stops_early = long.clone() + &back(20) + &n(16, "2");
    let full = n(16, "1");
    expect(&[&[&full, &stops_early, &full], &[&full, &long, &full]], &["meter-mismatch"]);
    expect(&[&[&full, &long, &full], &[&full, &full, &full]], &["bar-overfull"]);
    // each part has a voice that fits, and it is the long ones that are wrong
    expect(&[&[&full, &stops_early, &full], &[&full, &stops_early, &full]], &["bar-overfull", "bar-overfull"]);
    // in a single part a voice that fits its bar speaks against the one that does not
    middle(&stops_early, &["bar-overfull"]);
}

#[test]
fn a_note_held_over_the_barline() {
    let full = n(16, "1");
    let held = n(8, "1") + &n(16, "1");
    expect(&[&[&full, &(held.clone() + &back(8)), &full]], &[]);
    expect(&[&[&full, &held, &full]], &["bar-overfull"]);
    // going back to the start for the next voice is no step back to the barline
    middle(&(held.clone() + &back(24) + &n(16, "2")), &["bar-overfull"]);
    // nor does it excuse a note that begins after the barline
    middle(&(n(16, "1") + &n(4, "1") + &back(4)), &["bar-overfull"]);
}

#[test]
fn rests_that_overlap_are_a_lesser_matter() {
    let rest = |d: u32| format!("<note><rest/><duration>{d}</duration><voice>1</voice></note>");
    middle(&(n(16, "1") + &back(16) + &rest(16)), &["rest-overlap"]);
    middle(&(rest(16) + &back(16) + &n(16, "1")), &["rest-overlap"]);
    // a rest in between does not hide two notes that overlap
    middle(&(n(16, "1") + &back(12) + &rest(4) + &n(8, "1")), &["voice-overlap", "rest-overlap"]);
}

#[test]
fn ties_across_voices_and_from_grace_notes() {
    let tied = |step: &str, d: u32, voice: &str, kind: &str| full(step, d, voice, &format!("<tie type=\"{kind}\"/>"), "");
    // voice 1 is written first and has the stop
    middle(&(n(12, "1") + &tied("E", 4, "1", "stop") + &back(16) + &tied("E", 12, "2", "start") + &forward(4)), &[]);
    let grace = "<note><grace/><pitch><step>C</step><octave>4</octave></pitch><tie type=\"start\"/><voice>1</voice><type>eighth</type></note>";
    middle(&(String::from(grace) + &tied("C", 16, "1", "stop")), &[]);
    middle(&(String::from(grace) + &n(16, "1")), &["tie-unmatched"]);
    // a broken chord: each note is tied over the others into the chord, which is written first here
    middle(&(n(8, "1") + &tied("E", 8, "1", "stop") + &back(16) + &tied("E", 4, "2", "start") + &n(12, "2")), &[]);
    // two voices meet on one note
    middle(&(tied("E", 8, "1", "start") + &tied("E", 8, "1", "stop") + &back(16) + &tied("E", 8, "2", "start") + &forward(8)), &[]);
    // a start does not wait for a stop many bars later
    expect(&[&[&tied("C", 16, "1", "start"), &n(16, "1"), &n(16, "1"), &tied("C", 16, "1", "stop")]], &["tie-unmatched", "tie-unmatched"]);
}

#[test]
fn a_stray_slur_stop_leaves_the_next_slur_alone() {
    let slur = |k: &str| full("C", 8, "1", "", &format!("<notations><slur type=\"{k}\" number=\"1\"/></notations>"));
    let xml = score(&[&[&n(16, "1"), &(slur("stop") + &slur("start")), &(slur("stop") + &n(8, "1"))]]);
    let f = found(&xml);
    assert_eq!(f.iter().map(|f| (f.rule.id(), f.measure.as_deref())).collect::<Vec<_>>(), [("slur-unmatched", Some("2"))]);
}

#[test]
fn words_that_change_voice_and_syllables_that_share_a_note() {
    let sung = |d: u32, voice: &str, lyric: &str| full("C", d, voice, "", &format!("<lyric number=\"1\">{lyric}</lyric>"));
    let one = |kind: &str, text: &str| format!("<syllabic>{kind}</syllabic><text>{text}</text>");
    // "ing" is written first and sung second
    middle(&(n(8, "1") + &sung(8, "1", &one("end", "ing")) + &back(16) + &sung(8, "2", &one("begin", "fall")) + &forward(8)), &[]);
    let shared = one("single", " ") + "<elision> </elision>" + &one("single", "v") + "<elision> </elision>" + &one("begin", "po");
    middle(&(sung(8, "1", &shared) + &sung(8, "1", &one("end", "le"))), &[]);
}

/// A rest that is not printed.
fn unseen(d: u32) -> String {
    format!("<note print-object=\"no\"><rest/><duration>{d}</duration><voice>1</voice></note>")
}

fn seen(d: u32) -> String {
    format!("<note><rest/><duration>{d}</duration><voice>1</voice></note>")
}

const DOUBLE: &str = "<barline location=\"right\"><bar-style>light-light</bar-style></barline>";
const REPEAT: &str = "<barline location=\"right\"><repeat direction=\"backward\"/></barline>";

#[test]
fn one_bar_written_as_two_and_filled_up() {
    let full = n(16, "1");
    let split = |a: &str, b: &str, rules: &[&str]| {
        let a = format!("{a}{DOUBLE}");
        // an organ that only rests says nothing about where the bar is split
        let organ = format!("{}{}{}", seen(16), back(16), seen(16).replace(">1<", ">5<"));
        expect(&[&[&full, &a, b, &full], &[&full, &a, b, &full], &[&organ, &organ, &organ, &organ]], rules);
    };
    let (six, ten) = (format!("{}{}", n(4, "1"), n(2, "1")), format!("{}{}", n(8, "1"), n(2, "1")));
    split(&(six.clone() + &unseen(10)), &(ten.clone() + &unseen(6)), &["split-bar-padded"]);
    // the filling may stand before the second half, or in one half only
    split(&(six.clone() + &unseen(10)), &(unseen(6) + &ten), &["split-bar-padded"]);
    split(&(six.clone() + &unseen(10)), &ten, &["split-bar-padded"]);
    split(&six, &(unseen(6) + &ten), &["split-bar-padded"]);
    // the same time signature may be stated again after the split; another one starts something new
    split(&(six.clone() + &unseen(10)), &(time(4, 4) + &ten), &["split-bar-padded"]);
    split(&(six.clone() + &unseen(10)), &(time(2, 2) + &ten), &["bar-padded"]);
    // plainly written short, or with rests a reader sees, nothing is wrong
    split(&six, &ten, &[]);
    split(&(six.clone() + &seen(10)), &(ten.clone() + &seen(6)), &[]);
    // no time signature is completed: each bar is only longer than it looks
    split(&(six.clone() + &unseen(10)), &(n(8, "1") + &unseen(8)), &["bar-padded", "bar-padded"]);
    // silence written as time and not as a rest: two endings written after each other look like this
    split(&(six.clone() + &forward(10)), &(ten.clone() + &forward(6)), &[]);
}

#[test]
fn a_split_bar_is_described() {
    let (a, b) = (format!("{}{}{DOUBLE}", n(8, "1"), unseen(8)), n(8, "1") + &unseen(8));
    let f = found(&score(&[&[&n(16, "1"), &a, &b, &n(16, "1")]]));
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].message, "bars 2 and 3 are one bar of 4 beats, 2 + 2; rests that are not printed fill them up, and the music stops for 4 beats");
    assert_eq!((f[0].measure.as_deref(), f[0].measure_index, f[0].part.as_deref()), (Some("2"), Some(2), None));
}

#[test]
fn unseen_rests_that_may_be_meant() {
    let (full, a, b) = (n(16, "1"), n(8, "1") + &unseen(8), n(8, "1") + &unseen(8));
    // another part goes on
    expect(&[&[&full, &a, &b, &full], &[&full, &full, &b, &full]], &["bar-padded"]);
    let held = n(8, "1") + &unseen(8).replace("</voice>", "</voice><notations><fermata/></notations>");
    expect(&[&[&full, &held, &full]], &[]);
    let chord = n(8, "1") + "<harmony><root><root-step>C</root-step></root><kind>major</kind></harmony>" + &unseen(8);
    expect(&[&[&full, &chord, &full]], &[]);
    // a second voice that is hidden while the first sounds
    let under = format!("{}{}{}", n(16, "1"), back(16), unseen(16).replace(">1<", ">2<"));
    expect(&[&[&full, &under, &full]], &[]);
}

#[test]
fn a_filled_last_bar_matters_only_where_the_piece_goes_on() {
    let (pickup, full) = (n(4, "1"), n(16, "1"));
    let last = full_last(&unseen(4));
    expect(&[&[&pickup, &full, &last]], &[]);
    expect(&[&[&pickup, &full, &(last.clone() + REPEAT)]], &["split-bar-padded"]);
    // it goes back to somewhere else
    let forward = "<barline location=\"left\"><repeat direction=\"forward\"/></barline>".to_owned() + &full;
    expect(&[&[&pickup, &forward, &(last + REPEAT)]], &[]);
}

fn full_last(filling: &str) -> String {
    format!("{}{}{filling}", n(8, "1"), n(4, "1"))
}
