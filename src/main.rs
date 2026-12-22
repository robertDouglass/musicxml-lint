use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use musicxml_lint::{check, Finding, Rule, Severity};

const HELP: &str = "\
Checks MusicXML files against the official schema and against musical rules the schema cannot express.

usage: musicxml-lint [options] FILE_OR_FOLDER...      (- reads standard input)

  --json          one JSON object per file, one per line
  --strict        warnings also give exit code 1
  --all           print every finding, not only the first 10 of each rule in a file
  --errors-only   leave warnings out
  --ignore RULE   leave a rule out; may be repeated
  --rules         list the rules
  --version
  --help

exit code: 0 no errors, 1 errors found, 2 a file could not be read";

/// Findings of one rule printed for one file, unless --all.
const MOST: usize = 10;

#[derive(Default)]
struct Options {
    json: bool,
    strict: bool,
    all: bool,
    errors_only: bool,
    ignore: Vec<Rule>,
    inputs: Vec<PathBuf>,
}

fn main() -> ExitCode {
    let mut o = Options::default();
    let mut args = std::env::args_os().skip(1);
    let mut plain = false;
    while let Some(arg) = args.next() {
        match arg.to_str().filter(|_| !plain) {
            Some("--help" | "-h") => return print(HELP),
            Some("--version" | "-V") => return print(concat!("musicxml-lint ", env!("CARGO_PKG_VERSION"))),
            Some("--rules") => {
                let row = |r: &Rule| format!("{:24}{:9}{}", r.id(), name(r.severity()), r.summary());
                return print(&Rule::ALL.iter().map(row).collect::<Vec<_>>().join("\n"));
            }
            Some("--json") => o.json = true,
            Some("--strict") => o.strict = true,
            Some("--all") => o.all = true,
            Some("--errors-only") => o.errors_only = true,
            Some("--ignore") => match args.next().as_deref().and_then(|r| r.to_str()).and_then(Rule::from_id) {
                Some(rule) => o.ignore.push(rule),
                None => return wrong("--ignore needs the id of a rule; --rules lists them"),
            },
            Some("--") => plain = true,
            Some(s) if s.starts_with('-') && s != "-" => return wrong(&format!("unknown option {s}")),
            _ => o.inputs.push(arg.into()),
        }
    }
    if o.inputs.is_empty() {
        return wrong("name a file or a folder; --help says more");
    }
    match run(&o) {
        Ok(code) => code,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => wrong(&e.to_string()),
    }
}

fn print(s: &str) -> ExitCode {
    let _ = writeln!(io::stdout(), "{s}");
    ExitCode::SUCCESS
}

fn wrong(s: &str) -> ExitCode {
    eprintln!("musicxml-lint: {s}");
    ExitCode::from(2)
}

fn name(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
    }
}

/// A folder's .musicxml, .mxl and .xml files, in order of name. Links to folders are not followed.
fn collect(path: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(path)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if e.file_type()?.is_dir() {
            collect(&p, out)?;
        } else if p.extension().is_some_and(|x| ["musicxml", "mxl", "xml"].iter().any(|k| x.eq_ignore_ascii_case(k))) {
            out.push(p);
        }
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<Finding>, String> {
    let mut data = Vec::new();
    let done = if path == Path::new("-") {
        io::stdin().lock().read_to_end(&mut data).map(|_| ())
    } else {
        std::fs::read(path).map(|d| data = d)
    };
    done.map_err(|e| e.to_string())?;
    check(&data).map_err(|e| e.to_string())
}

fn run(o: &Options) -> io::Result<ExitCode> {
    let mut files = Vec::new();
    for p in &o.inputs {
        if p.is_dir() {
            collect(p, &mut files)?;
        } else {
            files.push(p.clone());
        }
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    let (mut unread, mut failed) = (false, false);
    for path in &files {
        let file = path.display().to_string();
        let mut found = match read(path) {
            Ok(found) => found,
            Err(e) => {
                unread = true;
                if o.json {
                    writeln!(out, "{}", serde_json::json!({ "file": file, "unreadable": e }))?;
                } else {
                    writeln!(out, "{file}: cannot be read: {e}")?;
                }
                continue;
            }
        };
        found.retain(|f| !(o.ignore.contains(&f.rule) || o.errors_only && f.severity == Severity::Warning));
        let errors = found.iter().filter(|f| f.severity == Severity::Error).count();
        let warnings = found.len() - errors;
        failed |= errors > 0 || o.strict && warnings > 0;
        if o.json {
            writeln!(out, "{}", serde_json::json!({ "file": file, "errors": errors, "warnings": warnings, "findings": found }))?;
            continue;
        }
        let mut told: Vec<(Rule, usize)> = Vec::new();
        for f in &found {
            let i = told.iter().position(|(r, _)| *r == f.rule).unwrap_or_else(|| {
                told.push((f.rule, 0));
                told.len() - 1
            });
            told[i].1 += 1;
            if told[i].1 > MOST && !o.all {
                continue;
            }
            write!(out, "{file}:{}: {}: ", f.line, name(f.severity))?;
            match (&f.part, &f.measure) {
                (Some(p), Some(m)) => write!(out, "part {p}, bar {m}: ")?,
                (Some(p), None) => write!(out, "part {p}: ")?,
                _ => {}
            }
            writeln!(out, "{} [{}]", f.message, f.rule.id())?;
        }
        for (rule, n) in told.iter().filter(|(_, n)| *n > MOST && !o.all) {
            writeln!(out, "{file}: {} more [{}]; --all prints them", n - MOST, rule.id())?;
        }
        writeln!(out, "{file}: {errors} errors, {warnings} warnings")?;
    }
    out.flush()?;
    Ok(ExitCode::from(if unread { 2 } else { failed as u8 }))
}
