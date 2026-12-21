//! The plates of the pages as grayscale PNGs (docs/adr/0137), with
//! the warnings of docs/adr/0138.

use std::fs::{self, File};
use std::io::Write;
use std::num::NonZeroUsize;
use std::path::Path;

use super::stage::{Stage, absent};
use super::{PageRanges, page_name, parse_box, parse_dpi, parse_jobs, parse_pages, selected_pages};
use crate::error::Error;
use crate::parallel;
use crate::pdf::{Document, PageBox};
use crate::png::{GrayDepth, PngWorkspace, encode_gray_with};
use crate::profile::{Phase, PhaseGuard};
use crate::render::{Planar, Session};

const HELP: &str = "\
usage: shem separate [--dpi <N>] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art] [--output-icc <FILE>] [--depth 8|16] [--password <password>] [--profile [text|json]] [--profile-detail] <input.pdf> <output directory>

Write each process and spot plate of the selected pages as a grayscale PNG.
Darker pixels carry more ink.

  <input.pdf>         PDF to separate
  <output directory>  new directory to publish page-NNNN/<kind>-<name>.png into
  --dpi <N>           resolution, 1 to 1200 (default 150)
  --pages <range>     pages such as 3, 2-5 or 1,3,5-7 (default all)
  --jobs <N>          pages separated at once, 1 to 1024 (default available cores)
  --box <BOX>         media, crop, bleed, trim or art (default media)
  --output-icc <FILE> CMYK output ICC profile (default the PDF/X output intent)
  --depth 8|16        bits per sample (default 8)
  --password <password>   password of an encrypted PDF (default SHEM_PASSWORD)
  --profile [text|json]   print phase timings to stderr (default SHEM_PROFILE)
  --profile-detail        enable fine-grained timers with --profile
  -h, --help          print this help
";

/// The longest file name of the common file systems, in bytes.
const MAX_FILE_NAME: usize = 255;

/// The names of the first four planes, which are the process plates. A spot
/// may have the name `C` too, so the names of the planes do not tell them.
const PROCESS: [&str; 4] = ["cyan", "magenta", "yellow", "black"];

struct Args {
    dpi: u32,
    pages: Option<PageRanges>,
    jobs: NonZeroUsize,
    page_box: PageBox,
    output_icc: Option<String>,
    depth: GrayDepth,
    password: String,
    profile: Option<crate::profile::ProfileFormat>,
    profile_detail: bool,
    input: String,
    output: String,
}

/// The values of the environment variables that stand in for options.
struct Environment {
    password: Option<String>,
    profile: Option<String>,
    profile_detail: Option<String>,
}

/// Sets an option that may be given once.
fn once<T>(slot: &mut Option<T>, name: &str, value: T) -> Result<(), String> {
    match slot.replace(value) {
        None => Ok(()),
        Some(_) => Err(format!("{name} is given twice")),
    }
}

fn parse_depth(v: &str) -> Result<GrayDepth, String> {
    match v {
        "8" => Ok(GrayDepth::Eight),
        "16" => Ok(GrayDepth::Sixteen),
        _ => Err(format!("--depth must be 8 or 16: {v}")),
    }
}

fn parse(args: &[String], environment: Environment) -> Result<Args, String> {
    let (mut dpi, mut pages, mut jobs, mut page_box) = (None, None, None, None);
    let (mut output_icc, mut depth, mut password) = (None, None, None);
    let (mut profile, mut profile_detail) = (None, None);
    let mut positional = Vec::new();
    let mut it = args.iter().map(String::as_str).peekable();
    while let Some(arg) = it.next() {
        if let Some(parsed) = crate::profile::parse_profile_flag(arg, it.peek().copied()) {
            let (format, consumed) = parsed?;
            if consumed {
                it.next();
            }
            once(&mut profile, "--profile", format)?;
            continue;
        }
        let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg {
            "--dpi" => once(&mut dpi, arg, parse_dpi(value()?)?)?,
            "--pages" => once(&mut pages, arg, parse_pages(value()?)?)?,
            "--jobs" => once(&mut jobs, arg, parse_jobs(value()?)?)?,
            "--box" => once(&mut page_box, arg, parse_box(value()?)?)?,
            "--output-icc" => once(&mut output_icc, arg, value()?.to_owned())?,
            "--depth" => once(&mut depth, arg, parse_depth(value()?)?)?,
            "--password" => once(&mut password, arg, value()?.to_owned())?,
            "--profile-detail" => once(&mut profile_detail, arg, ())?,
            a if a.starts_with('-') && a.len() > 1 => return Err(format!("unknown option {a}")),
            _ => positional.push(arg),
        }
    }
    let [input, output] = positional[..] else {
        return Err("separate takes an input PDF and an output directory".to_owned());
    };
    let profile = crate::profile::resolve_profile_option(profile, environment.profile.as_deref())?;
    let profile_detail = crate::profile::resolve_profile_detail_option(
        profile.is_some(),
        profile_detail.is_some(),
        environment.profile_detail.as_deref(),
    )?;
    Ok(Args {
        dpi: dpi.unwrap_or(150),
        pages,
        jobs: jobs.unwrap_or_else(parallel::available_jobs),
        page_box: page_box.unwrap_or(PageBox::Media),
        output_icc,
        depth: depth.unwrap_or(GrayDepth::Eight),
        password: password.or(environment.password).unwrap_or_default(),
        profile,
        profile_detail,
        input: input.to_owned(),
        output: output.to_owned(),
    })
}

pub(super) fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if let [arg] = args
        && matches!(arg.as_str(), "--help" | "-h")
    {
        let _ = write!(out, "{HELP}");
        return 0;
    }
    let environment = Environment {
        password: std::env::var("SHEM_PASSWORD").ok(),
        profile: std::env::var("SHEM_PROFILE").ok(),
        profile_detail: std::env::var("SHEM_PROFILE_DETAIL").ok(),
    };
    let args = match parse(args, environment) {
        Ok(args) => args,
        Err(message) => {
            let _ = writeln!(err, "shem: {message}\n{HELP}");
            return 64;
        }
    };
    let guard = args.profile.map(|_| {
        crate::profile::SessionGuard::start("separate", args.jobs.get(), args.profile_detail)
    });
    let code = match separate(&args, err) {
        Ok(()) => 0,
        Err(error) => {
            let _ = writeln!(err, "shem: {}: {error}", args.input);
            1
        }
    };
    if let (Some(format), Some(guard)) = (args.profile, guard)
        && let Some(report) = guard.finish(code)
    {
        crate::profile::write_report(&report, format, err);
    }
    code
}

fn separate(args: &Args, err: &mut dyn Write) -> Result<(), Error> {
    let at = |path: &str, e: std::io::Error| Error::new(format!("{path}: {e}"));
    let output_error = |e| at(&args.output, e);
    absent(Path::new(&args.output)).map_err(output_error)?;
    let output_icc = args
        .output_icc
        .as_deref()
        .map(|path| fs::read(path).map_err(|e| at(path, e)))
        .transpose()?;
    let data = fs::read(&args.input).map_err(|e| Error::new(e.to_string()))?;
    let doc = {
        let _parse = PhaseGuard::enter(Phase::PdfParse);
        Document::parse_with_password(&data, &args.password)?
    };
    // The warnings of reading the document go first, and those of the pages
    // after the plates are published, so that what a failure writes does not
    // depend on `--jobs`; the same warning is written once (docs/adr/0138).
    let mut written = std::collections::BTreeSet::new();
    let mut warn = |warning: &str| {
        if written.insert(warning.to_owned()) {
            let _ = writeln!(err, "shem: {}: warning: {warning}", args.input);
        }
    };
    doc.warnings().iter().for_each(|warning| warn(warning));
    let pages = {
        let _parse = PhaseGuard::enter(Phase::PdfParse);
        doc.pages_with_box(args.jobs, args.page_box)?
    };
    // The session has no system fonts, so that the plates do not depend on
    // the machine.
    let session = Session::from_pages(&doc, &pages, args.dpi);
    let count = session.page_count();
    let selected = selected_pages(args.pages.as_deref(), count)?;

    // The pages are written as they are separated, and appear together.
    let stage = Stage::new(Path::new(&args.output), "separate").map_err(output_error)?;
    parallel::run_with(selected.len(), args.jobs, PngWorkspace::default, |ws, k| {
        let number = selected[k];
        let (planar, _) = session.render_separations(number - 1, output_icc.as_deref())?;
        crate::profile::add_worker_page();
        let files = file_names(&planar).map_err(|e| e.at_page(number))?;
        let dir = stage.path().join(page_name(number, count));
        fs::create_dir(&dir).map_err(output_error)?;
        let size = (planar.width, planar.height);
        planar
            .planes
            .iter()
            .zip(files)
            .try_for_each(|(plane, file)| {
                let png = {
                    let _encode = PhaseGuard::enter(Phase::EncodePng);
                    encode_gray_with(&pixels(&plane.samples, args.depth), size, args.depth, ws)
                };
                let _write = PhaseGuard::enter(Phase::WriteFile);
                File::create_new(dir.join(file))
                    .and_then(|mut f| f.write_all(png))
                    .map_err(output_error)
            })
    })
    .map_err(|(_, e)| e)?;
    stage.publish().map_err(output_error)?;
    let indices: Vec<usize> = selected.iter().map(|number| number - 1).collect();
    session
        .page_warnings(&indices, &[])
        .iter()
        .for_each(|warning| warn(warning));
    Ok(())
}

/// The names of the files of the planes, in their order.
fn file_names(planar: &Planar) -> Result<Vec<String>, Error> {
    planar
        .planes
        .iter()
        .enumerate()
        .map(|(i, plane)| {
            let file = match PROCESS.get(i) {
                Some(name) => format!("process-{name}.png"),
                None => format!("spot-{}.png", escape(&plane.name)),
            };
            if file.len() > MAX_FILE_NAME {
                return Err(Error::new(format!(
                    "the file name of a spot plate has {} bytes, more than {MAX_FILE_NAME}: {file}",
                    file.len()
                )));
            }
            Ok(file)
        })
        .collect()
}

/// The name of a spot in a file name: `a`-`z`, `0`-`9`, `_` and `-` as they
/// are, and `%XX` for every other byte. No letter that stands for itself is a
/// capital, so different names differ even where the case does not count.
fn escape(name: &[u8]) -> String {
    name.iter().fold(String::new(), |mut escaped, &byte| {
        match byte {
            b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' => escaped.push(char::from(byte)),
            _ => escaped.push_str(&format!("%{byte:02X}")),
        }
        escaped
    })
}

/// The bytes of the samples of a PNG, darker for more ink. 8 bits round as
/// the TIFFs of `rip` do (docs/adr/0087).
fn pixels(ink: &[u16], depth: GrayDepth) -> Vec<u8> {
    match depth {
        GrayDepth::Eight => ink
            .iter()
            .map(|&c| 255 - ((u32::from(c) + 128) / 257) as u8)
            .collect(),
        GrayDepth::Sixteen => ink.iter().flat_map(|&c| (!c).to_be_bytes()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The inverse of [`escape`].
    fn unescape(escaped: &str) -> Vec<u8> {
        let mut bytes = escaped.bytes();
        std::iter::from_fn(|| {
            let byte = bytes.next()?;
            if byte != b'%' {
                return Some(byte);
            }
            let digits = [bytes.next()?, bytes.next()?];
            u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()
        })
        .collect()
    }

    #[test]
    fn adr0137_i3_escape_is_reversible_and_case_insensitive() {
        for (name, escaped) in [
            (&b""[..], ""),
            (b"C", "%43"),
            (b"Gold", "%47old"),
            (b"gold", "gold"),
            (b".", "%2E"),
            (b"..", "%2E%2E"),
            (b"%", "%25"),
            (b"%2e", "%252e"),
            (b"\x80", "%80"),
            (b"DIC 156", "%44%49%43%20156"),
            (b"a/b_-", "a%2Fb_-"),
            ("金".as_bytes(), "%E9%87%91"),
        ] {
            assert_eq!(escape(name), escaped);
        }
        let single = (0..=255u8).map(|byte| vec![byte]);
        let pairs = (0..=255u8).flat_map(|a| b"%aA2f".map(|b| vec![a, b]));
        let words = ["", "Gold", "gold", "GOLD", "..", "%47old", "%67old"];
        let names: std::collections::BTreeSet<Vec<u8>> = single
            .chain(pairs)
            .chain(words.map(|word| word.as_bytes().to_vec()))
            .collect();
        let mut seen = std::collections::BTreeSet::new();
        for name in names {
            let escaped = escape(&name);
            assert_eq!(unescape(&escaped), name);
            assert!(seen.insert(escaped.to_ascii_lowercase()), "{escaped}");
        }
    }

    #[test]
    fn adr0137_i4_pixels_invert_ink() {
        let ink = [0, 65535, 128, 129, 32767];
        assert_eq!(pixels(&ink, GrayDepth::Eight), [255, 0, 255, 254, 128]);
        let wide: Vec<u8> = [65535u16, 0, 65407, 65406, 32768]
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .collect();
        assert_eq!(pixels(&ink, GrayDepth::Sixteen), wide);
        // The nearest of c / 257, which never lies halfway (docs/adr/0087).
        for c in 0..=u16::MAX {
            let near = 255 - i32::from(pixels(&[c], GrayDepth::Eight)[0]);
            assert!((near * 257 - i32::from(c)).abs() <= 128, "{c}");
        }
    }
}
