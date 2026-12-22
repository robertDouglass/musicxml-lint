//! The official XSD, bundled unchanged in `schema/`.

use roxmltree::{Document, Node};
use xsd_schema::validation::{drive_quick_xml, CollectingValidationSink, SchemaValidator, ValidationFlags};
use xsd_schema::{SchemaSet, SchemaSetBuilder};

use crate::load::Lines;
use crate::rules::{Finding, Rule};

thread_local! {
    // The compiled schema interns names as it reads, so it belongs to one thread.
    static SET: SchemaSet = compile();
}

fn compile() -> SchemaSet {
    // The two imported schemas are given first, so the web addresses musicxml.xsd names are never read.
    SchemaSetBuilder::new()
        .add_source(include_str!("../schema/xml.xsd"), "xml.xsd")
        .and_then(|b| b.add_source(include_str!("../schema/xlink.xsd"), "xlink.xsd"))
        .and_then(|b| b.add_source(include_str!("../schema/musicxml.xsd"), "musicxml.xsd"))
        .and_then(|b| b.compile())
        .expect("the bundled schema compiles")
        .into_schema_set()
}

pub fn errors(text: &str, doc: &Document, lines: &Lines) -> Vec<Finding> {
    SET.with(|set| errors_in(set, text, doc, lines))
}

fn errors_in(set: &SchemaSet, text: &str, doc: &Document, lines: &Lines) -> Vec<Finding> {
    let flags = ValidationFlags::default() & !ValidationFlags::BUILD_PSVI_TYPED_VALUES;
    let (mut errors, mut warnings) = (Vec::new(), Vec::new());
    let validator = SchemaValidator::new(set, flags);
    let mut run = validator.start_run(CollectingValidationSink { errors: &mut errors, warnings: &mut warnings });
    let driven = drive_quick_xml(text.as_bytes(), &mut run, set);
    drop(run);
    let mut out: Vec<Finding> = errors
        .iter()
        .map(|e| {
            let node = e.instance_path().and_then(|p| find(doc, &p.to_string()));
            locate(Finding::new(Rule::Schema, node.map_or(1, |n| lines.of(n)), e.message.clone()), node)
        })
        .collect();
    if let (Err(e), true) = (driven, out.is_empty()) {
        out.push(Finding::new(Rule::Schema, 1, e.to_string()));
    }
    out
}

/// The part and bar a node is in.
fn locate(mut f: Finding, node: Option<Node>) -> Finding {
    for n in node.iter().flat_map(|n| n.ancestors()) {
        match n.tag_name().name() {
            "part" => f.part = n.attribute("id").map(str::to_owned),
            "measure" => f.measure = n.attribute("number").map(str::to_owned),
            _ => {}
        }
    }
    f
}

/// The element at a path of the form `/Q{uri}name[n]/...`, or its last ancestor that can be found.
fn find<'a, 'i>(doc: &'a Document<'i>, path: &str) -> Option<Node<'a, 'i>> {
    let mut at = doc.root();
    // a namespace address inside Q{...} holds slashes of its own
    let mut rest = path;
    while let Some(start) = rest.find("Q{") {
        if rest[..start].contains('@') {
            break;
        }
        let Some(close) = rest[start..].find('}') else { break };
        let step = &rest[start + close + 1..];
        let end = step.find('/').unwrap_or(step.len());
        let (name, n) = match step[..end].split_once('[') {
            Some((name, n)) => (name, n.trim_end_matches(']').parse().unwrap_or(1)),
            None => (&step[..end], 1usize),
        };
        match at.children().filter(|c| c.is_element() && c.tag_name().name() == name).nth(n.max(1) - 1) {
            Some(child) => at = child,
            None => break,
        }
        rest = &step[end..];
    }
    at.is_element().then_some(at)
}
