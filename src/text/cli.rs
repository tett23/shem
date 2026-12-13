//! The command-line interface to the same extractor as the Rust API.

use std::io::{self, Write};
use std::ops::RangeInclusive;

use super::{Page, Run, extract};
use crate::fixed::Fixed;
use crate::pdf::Document;

const HELP: &str =
    "使い方: shem text INPUT.pdf [--pages FIRST-LAST] [--format text|json] [--literal TEXT]

  INPUT.pdf           読み取る PDF
  --pages FIRST-LAST  1 始まりの閉区間（既定は全ページ）
  --format text|json  標準出力の形式（既定は text）
  --literal TEXT      指定した文字列を含む行だけを抽出する
  -h, --help  このヘルプを表示する
";

#[derive(Default)]
struct Options<'a> {
    input: &'a str,
    range: Option<RangeInclusive<usize>>,
    json: bool,
    literal: Option<&'a str>,
}

fn parse(args: &[String]) -> Result<Options<'_>, String> {
    let mut options = Options::default();
    let mut format = None;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--pages" if options.range.is_none() => {
                let value = args.next().ok_or("--pages needs FIRST-LAST")?;
                let (first, last) = value.split_once('-').ok_or("--pages needs FIRST-LAST")?;
                let number = |s: &str| {
                    s.bytes()
                        .all(|b| b.is_ascii_digit())
                        .then(|| s.parse::<usize>().ok())
                        .flatten()
                };
                options.range = Some(
                    number(first)
                        .zip(number(last))
                        .filter(|(first, last)| *first > 0 && first <= last)
                        .map(|(first, last)| first..=last)
                        .ok_or("--pages needs a 1-based inclusive range")?,
                );
            }
            "--format" if format.is_none() => {
                format = Some(match args.next() {
                    Some("text") => false,
                    Some("json") => true,
                    _ => return Err("--format must be text or json".into()),
                });
            }
            "--literal" if options.literal.is_none() => {
                options.literal = Some(args.next().ok_or("--literal needs a value")?);
            }
            "--pages" | "--format" | "--literal" => return Err(format!("{arg} is given twice")),
            arg if arg.starts_with('-') => return Err(format!("unknown option {arg}")),
            _ if options.input.is_empty() => options.input = arg,
            _ => return Err("expected one input PDF".into()),
        }
    }
    if options.input.is_empty() {
        return Err("missing input PDF".into());
    }
    options.json = format.unwrap_or_default();
    Ok(options)
}

pub(crate) fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if matches!(args, [arg] if arg == "--help" || arg == "-h") {
        return i32::from(out.write_all(HELP.as_bytes()).is_err());
    }
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            let _ = writeln!(err, "shem: {message}\n{HELP}");
            return 64;
        }
    };
    let result = (|| {
        let pdf = std::fs::read(options.input)?;
        let doc = Document::parse(&pdf)?;
        let pages = extract(&doc, options.range)?;
        if options.json {
            write_json(&pages, options.literal, out)?;
        } else {
            for (index, page) in pages.iter().enumerate() {
                let lines = page.lines();
                if let Some(literal) = options.literal {
                    for line in lines.iter().filter(|line| line.contains(literal)) {
                        writeln!(out, "{}:{line}", page.page)?;
                    }
                } else {
                    if index != 0 {
                        out.write_all(b"\x0c")?;
                    }
                    out.write_all(lines.join("\n").as_bytes())?;
                }
            }
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })();
    if let Err(error) = result {
        let _ = writeln!(err, "shem: {}: {error}", options.input);
        return 1;
    }
    0
}

fn json_string(s: &str, out: &mut dyn Write) -> io::Result<()> {
    out.write_all(b"\"")?;
    for c in s.chars() {
        match c {
            '"' => out.write_all(b"\\\"")?,
            '\\' => out.write_all(b"\\\\")?,
            c if c <= '\u{1f}' => write!(out, "\\u{:04x}", u32::from(c))?,
            c => write!(out, "{c}")?,
        }
    }
    out.write_all(b"\"")
}

fn json_fixed(value: Fixed, out: &mut dyn Write) -> io::Result<()> {
    let raw = value.raw().unsigned_abs();
    if value.raw() < 0 {
        out.write_all(b"-")?;
    }
    write!(out, "{}", raw >> 32)?;
    let frac = raw & u64::from(u32::MAX);
    if frac != 0 {
        let decimal = format!("{:032}", u128::from(frac) * 5u128.pow(32));
        write!(out, ".{}", decimal.trim_end_matches('0'))?;
    }
    Ok(())
}

fn write_run(run: &Run, text: &str, out: &mut dyn Write) -> io::Result<()> {
    write!(out, "{{\"order\":{},\"text\":", run.order)?;
    json_string(text, out)?;
    out.write_all(b",\"rect\":[")?;
    for (i, x) in run.rect.into_iter().enumerate() {
        if i > 0 {
            out.write_all(b",")?;
        }
        json_fixed(x, out)?;
    }
    out.write_all(b"],\"source\":")?;
    json_string(run.source, out)?;
    out.write_all(b"}")
}

fn write_json(pages: &[Page], literal: Option<&str>, out: &mut dyn Write) -> io::Result<()> {
    out.write_all(b"[")?;
    for (index, page) in pages.iter().enumerate() {
        if index > 0 {
            out.write_all(b",")?;
        }
        write!(out, "{{\"page\":{},\"runs\":[", page.page)?;
        if let Some(literal) = literal {
            for (index, (run, text)) in matching_runs(page, literal).into_iter().enumerate() {
                if index > 0 {
                    out.write_all(b",")?;
                }
                write_run(run, &text, out)?;
            }
        } else {
            for (index, run) in page.runs.iter().enumerate() {
                if index > 0 {
                    out.write_all(b",")?;
                }
                write_run(run, &run.text, out)?;
            }
        }
        out.write_all(b"],\"diagnostics\":[")?;
        for (index, issue) in page.diagnostics.iter().enumerate() {
            if index > 0 {
                out.write_all(b",")?;
            }
            write!(out, "{{\"page\":{}", issue.page)?;
            if let Some(object) = issue.object {
                write!(out, ",\"object\":{object}")?;
            }
            if let Some(offset) = issue.offset {
                write!(out, ",\"offset\":{offset}")?;
            }
            out.write_all(b",\"reason\":")?;
            json_string(issue.reason, out)?;
            out.write_all(b"}")?;
        }
        out.write_all(b"]}")?;
    }
    out.write_all(b"]\n")
}

fn matching_runs<'p>(page: &'p Page, literal: &str) -> Vec<(&'p Run, String)> {
    let mut selected: Vec<(&Run, String)> = Vec::new();
    for line in page.line_runs() {
        let text: String = line.iter().map(|(_, part)| *part).collect();
        if !text.contains(literal) {
            continue;
        }
        for (run, part) in line {
            if let Some((previous, text)) = selected.last_mut()
                && previous.order == run.order
            {
                text.push('\n');
                text.push_str(part);
            } else {
                selected.push((run, part.to_owned()));
            }
        }
    }
    selected
}
