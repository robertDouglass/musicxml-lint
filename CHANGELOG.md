# Changelog

## 0.5.0

- New error `part-without-time`: a part begins with no time signature and another part has one. This was the warning
  `time-missing`, which now means that no part has one.
- New error `part-without-clef`, and the warning `clef-missing` where no part has a clef.
- New error `part-uneven`: a part with no time signature lasts another time than the others in most of its bars.

A program that passes files without errors will turn away files it passed with 0.4.0.

## 0.4.0

- `split-bar-padded` and `bar-padded`: bars filled up with rests that are not printed.
