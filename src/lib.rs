//! A linter for MusicXML. [`check`] takes the bytes of a `.musicxml`, `.xml` or `.mxl` file and returns
//! what is wrong with it: breaches of the official MusicXML 4.0 schema, and breaches of the musical rules
//! that schema cannot express, such as a voice that does not fit its bar.
//!
//! Nothing is fetched from the network, and the input is never changed.

mod across;
mod load;
mod rules;
mod schema;
mod walk;

pub use load::Unreadable;
pub use rules::{Finding, Rule, Severity};

/// Every finding for one file, in document order.
pub fn check(data: &[u8]) -> Result<Vec<Finding>, Unreadable> {
    let text = load::score_text(data)?;
    let doc = load::parse(&text)?;
    let lines = load::Lines::new(&text);
    let mut out = schema::errors(&text, &doc, &lines);
    let parts = walk::parts(&doc);
    let walks: Vec<walk::Part> =
        parts.into_iter().map(|(id, bars)| walk::Part::walk(id, &bars, &lines, &mut out)).collect();
    across::check(&doc, &walks, &lines, &mut out);
    out.sort_by(|a, b| (a.line, a.rule as usize, &a.message).cmp(&(b.line, b.rule as usize, &b.message)));
    Ok(out)
}
