//! The Golem cover finishing preview command (docs/adr/0112).

use std::fs::{self, File};
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::pdf::{Document, PageBox};
use crate::png::encode_png;
use crate::render::Session;

mod finishing;
mod overlay;

const HELP: &str = "usage: shem cover-preview --finishing <finishing.json> [--box trim|bleed]
                          [--dpi <N>] [--guides] [--pp] [--profile [text|json]]
                          [--profile-detail] <input.pdf> <output.png>

  --finishing PATH  PDF と照合する加工指示
  --box trim|bleed  仕上がりまたは塗り足しを表示（既定 trim）
  --dpi N           描画解像度（既定 150）
  --guides          断裁とパネルの境界を表示
  --pp              finishing.json の外面の PP を概算表示
  --profile [text|json]  フェーズ別時間と確保統計を標準エラーに出力する（既定 SHEM_PROFILE、省略時は text）
  --profile-detail       --profile 有効時に Canvas::fill 等も細粒度計測する（既定 SHEM_PROFILE_DETAIL）
  -h, --help         このヘルプを表示する
";

struct Args<'a> {
    input: &'a str,
    output: &'a str,
    finishing: &'a str,
    page_box: PageBox,
    dpi: u32,
    guides: bool,
    pp: bool,
    profile: Option<crate::profile::ProfileFormat>,
    profile_detail: bool,
}

fn parse(
    args: &[String],
    profile_env: Option<String>,
    profile_detail_env: Option<String>,
) -> Result<Args<'_>, String> {
    let (mut finishing, mut box_value, mut dpi) = (None, None, None);
    let (mut guides, mut pp) = (false, false);
    let mut profile = None;
    let mut profile_detail = false;
    let mut paths = Vec::with_capacity(2);
    let mut it = args.iter().map(String::as_str).peekable();
    while let Some(arg) = it.next() {
        if let Some(parsed) = crate::profile::parse_profile_flag(arg, it.peek().copied()) {
            let (fmt, consumed) = parsed?;
            if consumed {
                it.next();
            }
            if profile.replace(fmt).is_some() {
                return Err("--profile is given twice".into());
            }
            continue;
        }
        let slot = match arg {
            "--finishing" => &mut finishing,
            "--box" => &mut box_value,
            "--dpi" => &mut dpi,
            "--guides" if !std::mem::replace(&mut guides, true) => continue,
            "--pp" if !std::mem::replace(&mut pp, true) => continue,
            "--profile-detail" if !std::mem::replace(&mut profile_detail, true) => continue,
            "--guides" | "--pp" | "--profile-detail" => {
                return Err(format!("{arg} is given twice"));
            }
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            path if !path.is_empty() && paths.len() < 2 => {
                paths.push(path);
                continue;
            }
            _ => return Err("cover-preview needs an input PDF and an output PNG".into()),
        };
        let value = it
            .next()
            .filter(|value| !value.is_empty() && !value.starts_with('-'))
            .ok_or_else(|| format!("{arg} needs a value"))?;
        if slot.replace(value).is_some() {
            return Err(format!("{arg} is given twice"));
        }
    }
    let &[input, output] = paths.as_slice() else {
        return Err("cover-preview needs an input PDF and an output PNG".into());
    };
    let page_box = match box_value.unwrap_or("trim") {
        "trim" => PageBox::Trim,
        "bleed" => PageBox::Bleed,
        _ => return Err("--box must be trim or bleed".into()),
    };
    let dpi = dpi
        .unwrap_or("150")
        .parse()
        .ok()
        .filter(|value| (1..=1200).contains(value))
        .ok_or("--dpi must be an integer from 1 to 1200")?;
    let profile = crate::profile::resolve_profile_option(profile, profile_env.as_deref())?;
    let profile_detail = crate::profile::resolve_profile_detail_option(
        profile.is_some(),
        profile_detail,
        profile_detail_env.as_deref(),
    )?;
    Ok(Args {
        input,
        output,
        finishing: finishing.ok_or("--finishing is required")?,
        page_box,
        dpi,
        guides,
        pp,
        profile,
        profile_detail,
    })
}

pub(super) fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if let [arg] = args
        && matches!(arg.as_str(), "--help" | "-h")
    {
        let _ = write!(out, "{HELP}");
        return 0;
    }
    let args = match parse(
        args,
        std::env::var("SHEM_PROFILE").ok(),
        std::env::var("SHEM_PROFILE_DETAIL").ok(),
    ) {
        Ok(args) => args,
        Err(message) => {
            let _ = writeln!(err, "shem: {message}\n{HELP}");
            return 64;
        }
    };
    let guard = args
        .profile
        .map(|_| crate::profile::SessionGuard::start("cover-preview", 1, args.profile_detail));
    let code = match preview(&args) {
        Ok(template) => {
            if template {
                let _ = writeln!(err, "shem: {}: design template", args.finishing);
            }
            0
        }
        Err(message) => {
            let _ = writeln!(err, "shem: {message}");
            1
        }
    };
    if let (Some(fmt), Some(guard)) = (args.profile, guard)
        && let Some(report) = guard.finish(code)
    {
        crate::profile::write_report(&report, fmt, err);
    }
    code
}

fn preview(args: &Args<'_>) -> Result<bool, String> {
    let read = |path| std::fs::read(path).map_err(|error| format!("{path}: {error}"));
    let (pdf, manifest) = {
        let _parse = crate::profile::PhaseGuard::enter(crate::profile::Phase::PdfParse);
        let pdf = read(args.input)?;
        let manifest = finishing::Finishing::parse(&read(args.finishing)?)
            .map_err(|error| format!("{}: {error}", args.finishing))?;
        (pdf, manifest)
    };
    if manifest.pdf_sha256 != crate::rip_input::digest(&pdf) {
        return Err(format!(
            "{}: pdfSha256: does not match the input PDF",
            args.finishing
        ));
    }
    let input_error = |error| format!("{}: {error}", args.input);
    let (doc, media_pages) = {
        let _parse = crate::profile::PhaseGuard::enter(crate::profile::Phase::PdfParse);
        let doc = Document::parse(&pdf).map_err(input_error)?;
        let media_pages = doc.pages().map_err(input_error)?;
        (doc, media_pages)
    };
    {
        let _check = crate::profile::PhaseGuard::enter(crate::profile::Phase::CheckPages);
        manifest
            .check_pdf(&doc, &media_pages)
            .map_err(|error| format!("{}: {error}", args.finishing))?;
    }
    let pages = {
        let _parse = crate::profile::PhaseGuard::enter(crate::profile::Phase::PdfParse);
        doc.pages_with_box(NonZeroUsize::MIN, args.page_box)
            .map_err(input_error)?
    };
    let session = Session::from_pages(&doc, &pages, args.dpi)
        .with_system_font_dirs(crate::font::system_font_dirs());
    {
        let _check = crate::profile::PhaseGuard::enter(crate::profile::Phase::CheckPages);
        session.check(0).map_err(input_error)?;
    }
    crate::profile::set_pages(1);
    let mut canvas = {
        let _cov = crate::profile::PhaseGuard::enter(crate::profile::Phase::CoverPreview);
        let (mut canvas, geometry) = session.render_geometry_v1(0).map_err(input_error)?;
        overlay::apply(&mut canvas, &geometry, &manifest, args.guides, args.pp)
            .map_err(input_error)?;
        canvas
    };

    let output = Path::new(args.output);
    if let Ok(target) = output.canonicalize()
        && [args.input, args.finishing]
            .iter()
            .filter_map(|source| Path::new(source).canonicalize().ok())
            .any(|source| source == target)
    {
        return Err(format!(
            "{}: output would replace an input file",
            args.output
        ));
    }
    let png = {
        let _encode = crate::profile::PhaseGuard::enter(crate::profile::Phase::EncodePng);
        encode_png(&canvas)
    };
    let _ = &mut canvas;
    {
        let _write = crate::profile::PhaseGuard::enter(crate::profile::Phase::WriteFile);
        publish_png(output, &png).map_err(|error| format!("{}: {error}", args.output))?;
    }
    Ok(manifest.template)
}

fn publish_png(output: &Path, data: &[u8]) -> io::Result<()> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = output
        .parent()
        .filter(|_| output.file_name().is_some())
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "output must name a PNG file")
        })?;
    let (tmp, mut file) = loop {
        let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".shem-cover-{}-{nonce}.tmp", std::process::id()));
        if tmp == output {
            continue;
        }
        match File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    };
    let result = file.write_all(data);
    drop(file);
    let result = result.and_then(|()| fs::rename(&tmp, output));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
