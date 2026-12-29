# musicxml-lint

![Five quarter notes in a 4/4 bar, the fifth in red, above the linter's error: voice 1 reaches 5 beats in a bar of 4](assets/card.png)

A linter for MusicXML. It checks a file against the official MusicXML 4.0 schema, and then against the
musical rules a schema cannot express: whether each voice fits its bar, whether notes in a voice overlap,
whether ties, slurs, beams and sung words that begin also end.

```
$ musicxml-lint score.mxl
score.mxl:1744: error: part P2, bar 8: voice 1 reaches 5 beats in a bar of 4 [bar-overfull]
score.mxl: 1 errors, 0 warnings
```

It is one program with nothing to install beside it. It reads `.musicxml`, `.xml` and `.mxl`, partwise and
timewise, never changes a file and never uses the network.

## Why a schema is not enough

A MusicXML bar is a list of notes with lengths. After one voice, `<backup>` moves back in time and the next
voice is written. Where a note falls in the bar is never stated; it follows from adding up everything before
it. The schema language cannot do that sum, so a file can be valid and still have five beats in a bar of four.

## Use

```
cargo build --release
target/release/musicxml-lint FILE_OR_FOLDER...
```

| Option | |
|---|---|
| `--json` | One JSON object per file, one per line. |
| `--all` | Print every finding. Otherwise the first 10 of each rule in a file; `--json` always has all. |
| `--errors-only` | Leave warnings out. |
| `--strict` | Warnings also give exit code 1. |
| `--ignore RULE` | Leave a rule out. May be repeated. |
| `--rules` | List the rules. |

Exit code 0: no errors. 1: errors. 2: a file could not be read.

As a Rust library: `musicxml_lint::check(&bytes)` returns the findings.

## Errors and warnings

An **error** is a file that breaks the format or contradicts itself. A **warning** is legal and probably a
mistake. `--rules` prints the full list with a line on each.

Bar lengths are where a naive check goes wrong, so these are not reported:

- a pickup, the last bar, a bar marked `implicit`, and a short bar beside a repeat or double bar
- one bar written as two
- free time (`senza-misura`) and bars marked `non-controlling`
- silence written as `<forward>`, and cue notes, which take time and belong to no voice
- overlap between notes that have no voice number
- a tuplet that `<divisions>` is too coarse to hold exactly
- a note held over the barline, where the file then steps back to the bar's end

Where all parts last equally long and longer than the time signature, and at least one of them does so in all
its voices, the time signature is reported (`meter-mismatch`, a warning) and not the voices. A single voice on
its own has nothing to agree with and is reported as too long.

Parts that each fill their own time signature and still end the same bar at different times no longer sound
together from there on. That is an error (`parts-apart`), unless the bar is marked `non-controlling`, which is
how MusicXML says that parts are barred differently on purpose.

A part whose notes or rests begin before any time signature while another part has one is an error
(`part-without-time`), and so is a part whose notes begin before any clef while another part has one
(`part-without-clef`): the file says two things about the same bar, and the page shows one staff without its
signature. Where no part has one, the file only leaves it open, and that is a warning (`time-missing`,
`clef-missing`). Each is said once in a part. Free time written as `senza-misura` is a time signature. On 40,290
public scores `part-without-time` was said of 131 and `part-without-clef` of 1, and each of those staves was without one.

Where such a part also lasts another time than the others in most of its bars, it is in another meter than they are, and
that is said as well (`part-uneven`): with no time signature of its own, its bars cannot be found too long or too short.

One bar written as two, each filled up to the time signature with rests that are not printed
(`print-object="no"`), is an error (`split-bar-padded`): every `<duration>` adds up, the page shows one bar with a
double bar or a repeat inside it, and a player stops in the middle of it. It is said only where every part with
something to say prints the same stretch of both bars and the two stretches add up to exactly one bar. On 40,289 public
scores it was said of 22, and every one of them was such a bar. A bar that all parts pad in that way and that no
neighbour completes is a warning (`bar-padded`). Not reported: padding before the first note or after the last,
padding written as `<forward>`, a hidden rest under a fermata, a chord symbol or a figure, and a part that is silent
where others play.

Ties are matched by pitch and time, whatever voices they are written in, and words by the order they are sung.

## What it does not do

It does not know what was printed. A file can pass with wrong notes. It does not repair files.

## Licence

MIT; see [LICENSE](LICENSE). The files in `schema/` are the W3C's MusicXML 4.0 XSD files, unchanged, and are not
under that licence: their own copyright and licence notice is at the top of `musicxml.xsd`.

## Related work

- The W3C Music Notation Community Group collects semantic rules as
  [Schematron tests](https://github.com/w3c-cg/musicxml/tree/gh-pages/tests). The cases that made a
  measure-length rule hard there ([#668](https://github.com/w3c-cg/musicxml/pull/668)) are tests here.
- L. Géré, N. Audebert, F. Jacquemard,
  [Detecting Notational Errors in Digital Music Scores](https://arxiv.org/abs/2510.02746), TENOR 2025.
- [musicxml-io](https://github.com/tan-z-tan/musicxml-io), a TypeScript library with a validator.
