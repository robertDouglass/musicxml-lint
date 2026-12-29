use serde::{Serialize, Serializer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// The file breaks the format or contradicts itself.
    Error,
    /// The format allows it, and it is probably a mistake.
    Warning,
}

macro_rules! rules {
    ($($name:ident $id:literal $severity:ident $summary:literal)*) => {
        /// The rules. Their ids are stable: people put them in scripts and ignore lists.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Rule { $($name),* }

        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$name),*];
            pub fn id(self) -> &'static str { match self { $(Rule::$name => $id),* } }
            pub fn severity(self) -> Severity { match self { $(Rule::$name => Severity::$severity),* } }
            pub fn summary(self) -> &'static str { match self { $(Rule::$name => $summary),* } }
        }
    };
}

rules! {
    Schema "schema" Error "The document breaks the MusicXML 4.0 schema."
    // time
    TimeMissing "time-missing" Warning "Notes begin before any time signature in any part, so no bar can be checked for length."
    DivisionsMissing "divisions-missing" Error "A duration appears before any <divisions>, or <divisions> is not positive."
    BackupBeforeStart "backup-before-start" Error "A <backup> goes back past the start of its bar."
    VoiceOverlap "voice-overlap" Error "A note starts before the previous note of its voice has ended."
    RestOverlap "rest-overlap" Warning "A rest lies over a note or another rest of its own voice."
    VoiceSharedByStaves "voice-shared-by-staves" Warning "One voice number sounds on two staves at once."
    BarOverfull "bar-overfull" Error "A voice runs past the end of its bar."
    BarIncomplete "bar-incomplete" Warning "No voice fills the bar, and it is not a pickup, a split bar or a section end."
    SplitBarPadded "split-bar-padded" Error "One bar is written as two, each filled up with rests that are not printed: played, the music stops there."
    BarPadded "bar-padded" Warning "Every part begins or ends the bar with rests that are not printed: the bar plays longer than it looks."
    MeterMismatch "meter-mismatch" Warning "All parts, or all voices of a single part, agree on a bar longer than the time signature."
    VoiceGap "voice-gap" Warning "A voice has a hole with no rest and no <forward> to account for it."
    VoiceIncomplete "voice-incomplete" Warning "A voice stops before the others in its bar, with no rest and no <forward>."
    DurationMismatch "duration-mismatch" Warning "A note's <duration> differs from its written type, dots and tuplet."
    ChordWithoutNote "chord-without-note" Error "A <chord> note has no note before it to belong to."
    ChordLonger "chord-longer" Warning "A chord member lasts longer than the note it belongs to."
    // parts against each other
    PartMissing "part-missing" Error "A part is declared in <part-list> but has no music."
    MeasureCount "measure-count" Error "Parts have different numbers of bars."
    PartsApart "parts-apart" Error "Parts that each fill their own time signature last differently long in the same bar."
    PartWithoutTime "part-without-time" Error "A part's notes begin with no time signature, and another part has one."
    PartWithoutClef "part-without-clef" Error "A part's notes begin with no clef, and another part has one."
    PartUneven "part-uneven" Error "A part with no time signature is in another meter: most of its bars last another time than those of the other parts."
    MeterDisagrees "meter-disagrees" Warning "Parts have time signatures of different length at the same place."
    // things that open and close
    TieUnmatched "tie-unmatched" Warning "A tie starts or stops with no partner of the same pitch."
    SlurUnmatched "slur-unmatched" Warning "A slur starts or stops with no partner."
    TupletUnmatched "tuplet-unmatched" Warning "A tuplet starts or stops with no partner."
    BeamUnmatched "beam-unmatched" Warning "A beam begins, continues or ends with no partner."
    WedgeUnmatched "wedge-unmatched" Warning "A crescendo or diminuendo starts or stops with no partner."
    SyllableUnmatched "syllable-unmatched" Warning "A word is begun and not ended, or continued without a beginning."
    JumpUnmatched "jump-unmatched" Warning "A dal segno or to-coda jump has no place to land."
    // notes
    AccidentalMismatch "accidental-mismatch" Warning "The printed accidental contradicts the sounding <alter>."
    RestTied "rest-tied" Warning "A rest carries a tie."
    ClefMissing "clef-missing" Warning "Notes begin before any clef in any part."
    StaffUndeclared "staff-undeclared" Warning "A note is on a staff the part does not declare."
}

impl Rule {
    pub fn from_id(id: &str) -> Option<Rule> {
        Rule::ALL.iter().copied().find(|r| r.id() == id)
    }
}

impl Serialize for Rule {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.id())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    pub rule: Rule,
    pub severity: Severity,
    pub message: String,
    /// Line in the score document (for an .mxl, the document inside it), from 1.
    pub line: u32,
    pub part: Option<String>,
    /// The bar's `number` attribute, as written.
    pub measure: Option<String>,
    /// The bar's place in its part, from 1.
    pub measure_index: Option<usize>,
    pub voice: Option<String>,
}

impl Finding {
    pub(crate) fn new(rule: Rule, line: u32, message: String) -> Finding {
        Finding { rule, severity: rule.severity(), message, line, part: None, measure: None, measure_index: None, voice: None }
    }
}
