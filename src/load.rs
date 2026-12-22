//! Reading the input safely: bounded sizes, no entities, no network.

use std::fmt;
use std::io::{Cursor, Read};

use roxmltree::{Document, Node, ParsingOptions};

const MAX_SCORE: u64 = 200 << 20;
const MAX_INDEX: u64 = 64 << 10;
/// Far deeper than any score nests. The XML parser recurses, and would run out of stack.
const MAX_DEPTH: usize = 200;
const MAX_NODES: u32 = 50_000_000;

/// There is no MusicXML score here to check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable(pub String);

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreadable {}

fn no<T>(why: impl Into<String>) -> Result<T, Unreadable> {
    Err(Unreadable(why.into()))
}

/// The score document of the input, as UTF-8 without a byte order mark or an XML declaration.
pub fn score_text(data: &[u8]) -> Result<String, Unreadable> {
    let raw = if data.starts_with(b"PK") { unpack(data)? } else { data.to_vec() };
    if raw.len() as u64 > MAX_SCORE {
        return no(format!("larger than {MAX_SCORE} bytes"));
    }
    let mut text = decode(&raw)?;
    if text.starts_with("<?xml") {
        // blanked, not cut, so that places in the text stay places in the file
        if let Some(end) = text.find("?>") {
            let blank: String = text[..end + 2].bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
            text.replace_range(..end + 2, &blank);
        }
    }
    if text.contains("<!ENTITY") {
        return no("entity declarations are refused");
    }
    Ok(text)
}

fn decode(raw: &[u8]) -> Result<String, Unreadable> {
    let (encoding, skip) = match encoding_rs::Encoding::for_bom(raw) {
        Some(found) => found,
        None if raw.starts_with(b"<\0") => (encoding_rs::UTF_16LE, 0),
        None if raw.starts_with(b"\0<") => (encoding_rs::UTF_16BE, 0),
        None => {
            let head = String::from_utf8_lossy(&raw[..raw.len().min(200)]).into_owned();
            let declared = head.split("?>").next().and_then(|d| d.split("encoding=").nth(1)).and_then(|v| {
                let quote = v.chars().next()?;
                v[quote.len_utf8()..].split(quote).next().map(str::to_owned)
            });
            let label = declared.filter(|_| head.starts_with("<?xml")).unwrap_or("utf-8".into());
            match encoding_rs::Encoding::for_label(label.as_bytes()) {
                Some(e) => (e, 0),
                None => return no(format!("unknown encoding {label:?}")),
            }
        }
    };
    let (text, bad) = encoding.decode_without_bom_handling(&raw[skip..]);
    if bad {
        return no(format!("not valid {}", encoding.name()));
    }
    Ok(text.into_owned())
}

fn unpack(data: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(data)).map_err(|e| Unreadable(format!("the .mxl archive cannot be opened: {e}")))?;
    let mut member = |name: &str, limit: u64| -> Result<Vec<u8>, Unreadable> {
        let file = archive.by_name(name).map_err(|e| Unreadable(format!("{name} in the .mxl archive: {e}")))?;
        let mut out = Vec::new();
        // the size the archive claims is not trusted
        file.take(limit + 1).read_to_end(&mut out).map_err(|e| Unreadable(format!("{name} in the .mxl archive: {e}")))?;
        if out.len() as u64 > limit {
            return no(format!("{name} unpacks to more than {limit} bytes"));
        }
        Ok(out)
    };
    let index = score_text_plain(&member("META-INF/container.xml", MAX_INDEX)?)?;
    let index = document(&index)?;
    let name = index.descendants().find(|n| n.tag_name().name() == "rootfile").and_then(|n| n.attribute("full-path"));
    match name {
        Some(name) => member(name, MAX_SCORE),
        None => no("the archive's container.xml names no score"),
    }
}

fn score_text_plain(raw: &[u8]) -> Result<String, Unreadable> {
    if raw.starts_with(b"PK") {
        return no("the archive's container.xml is not XML");
    }
    score_text(raw)
}

/// Whether elements nest deeper than MAX_DEPTH. Only tags are looked at; the parser judges the rest.
fn too_deep(text: &str) -> bool {
    let (b, mut at, mut depth) = (text.as_bytes(), 0, 0usize);
    let after = |from: usize, end: &str| text[from..].find(end).map_or(b.len(), |i| from + i + end.len());
    while let Some(i) = text[at..].find('<') {
        at += i;
        let rest = &text[at..];
        if rest.starts_with("<!--") {
            at = after(at, "-->");
        } else if rest.starts_with("<![CDATA[") {
            at = after(at, "]]>");
        } else if rest.starts_with("<?") {
            at = after(at, "?>");
        } else if rest.starts_with("</") {
            depth = depth.saturating_sub(1);
            at += 2;
        } else if rest.starts_with("<!") {
            at += 2;
        } else {
            let mut quote = None;
            let end = b[at..].iter().position(|&c| match quote {
                Some(q) => {
                    if c == q {
                        quote = None;
                    }
                    false
                }
                None => {
                    if c == b'"' || c == b'\'' {
                        quote = Some(c);
                    }
                    c == b'>'
                }
            });
            let Some(end) = end else { return false };
            if b[at + end - 1] != b'/' {
                depth += 1;
                if depth > MAX_DEPTH {
                    return true;
                }
            }
            at += end + 1;
        }
    }
    false
}

fn document(text: &str) -> Result<Document<'_>, Unreadable> {
    if too_deep(text) {
        return no(format!("elements nest more than {MAX_DEPTH} deep"));
    }
    let options = ParsingOptions { allow_dtd: true, nodes_limit: MAX_NODES };
    Document::parse_with_options(text, options).map_err(|e| Unreadable(format!("not well-formed XML: {e}")))
}

pub fn parse(text: &str) -> Result<Document<'_>, Unreadable> {
    let doc = document(text)?;
    match doc.root_element().tag_name().name() {
        "score-partwise" | "score-timewise" => Ok(doc),
        other => no(format!("not a MusicXML score: the root element is <{other}>")),
    }
}

/// Line numbers from byte offsets.
pub struct Lines(Vec<usize>);

impl Lines {
    pub fn new(text: &str) -> Lines {
        Lines(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i).collect())
    }

    pub fn of(&self, node: Node) -> u32 {
        self.0.partition_point(|&at| at < node.range().start) as u32 + 1
    }
}
