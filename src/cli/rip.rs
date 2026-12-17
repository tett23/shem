//! The production RIP command (docs/adr/0090).

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::rip::{Job, PageTiffs, PdfRipOptions, RipMode};

const HELP: &str = "使い方: shem rip INPUT.pdf --plates FILE --job FILE --output DIR [--profile [text|json]] [--profile-detail]

  INPUT.pdf      分版する PDF
  --plates FILE  PDF と対応する版の定義
  --job FILE     出力領域、解像度と版ごとの出力条件を持つ JSON
  --output DIR   ページ別の TIFF を書き出すディレクトリ
  --profile [text|json]  フェーズ別時間と確保統計を標準エラーに出力する（既定 SHEM_PROFILE、省略時は text）
  --profile-detail       --profile 有効時に Canvas::fill 等も細粒度計測する（既定 SHEM_PROFILE_DETAIL）
  -h, --help  このヘルプを表示する

shem rip verifies the supported PDF/X-4 input rules before publishing TIFFs.
";

struct Args<'a> {
    input: &'a str,
    plates: &'a str,
    job: &'a str,
    output: &'a str,
    profile: Option<crate::profile::ProfileFormat>,
    profile_detail: bool,
}

fn parse(
    args: &[String],
    profile_env: Option<String>,
    profile_detail_env: Option<String>,
) -> Result<Args<'_>, String> {
    let (mut input, mut plates, mut job, mut output) = (None, None, None, None);
    let mut profile = None;
    let mut profile_detail = false;
    let mut it = args.iter().map(String::as_str).peekable();
    while let Some(arg) = it.next() {
        if let Some(parsed) = crate::profile::parse_profile_flag(arg, it.peek().copied()) {
            let (fmt, consumed) = parsed?;
            if consumed {
                it.next();
            }
            if profile.replace(fmt).is_some() {
                return Err("--profile is given twice".to_owned());
            }
            continue;
        }
        let slot = match arg {
            "--plates" => &mut plates,
            "--job" => &mut job,
            "--output" => &mut output,
            "--profile-detail" if !std::mem::replace(&mut profile_detail, true) => continue,
            "--profile-detail" => return Err("--profile-detail is given twice".to_owned()),
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            path => {
                if input.replace(path).is_some() {
                    return Err("rip needs one INPUT.pdf".to_owned());
                }
                continue;
            }
        };
        let value = it
            .next()
            .filter(|v| !v.starts_with('-') && !v.is_empty())
            .ok_or_else(|| format!("{arg} needs a value"))?;
        if slot.replace(value).is_some() {
            return Err(format!("{arg} is given twice"));
        }
    }
    let profile = crate::profile::resolve_profile_option(profile, profile_env.as_deref())?;
    let profile_detail = crate::profile::resolve_profile_detail_option(
        profile.is_some(),
        profile_detail,
        profile_detail_env.as_deref(),
    )?;
    Ok(Args {
        input: input.ok_or("rip needs one INPUT.pdf")?,
        plates: plates.ok_or("--plates is required")?,
        job: job.ok_or("--job is required")?,
        output: output.ok_or("--output is required")?,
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
        .map(|_| crate::profile::SessionGuard::start("rip", 1, args.profile_detail));
    let code = match produce(&args) {
        Ok(ignored_halftone) => {
            if ignored_halftone {
                let _ = writeln!(
                    err,
                    "shem: {}: warning: embedded halftone ignored",
                    args.input
                );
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

fn produce(args: &Args<'_>) -> Result<bool, String> {
    let output = Path::new(args.output);
    absent(output).map_err(|e| format!("{}: {e}", args.output))?;
    let read = |path| fs::read(path).map_err(|e| format!("{path}: {e}"));
    let pdf = read(args.input)?;
    let plates = read(args.plates)?;
    let job = Job::parse(&read(args.job)?).map_err(|e| format!("{}: {e}", args.job))?;
    let pages = job
        .tiff
        .render_pdf(
            &pdf,
            Some(&plates),
            PdfRipOptions {
                mode: RipMode::PdfX4,
                page_box: job.page_box,
                profile: None,
            },
        )
        .map_err(|e| format!("{}: {e}", args.input))?;
    {
        let _write = crate::profile::PhaseGuard::enter(crate::profile::Phase::WriteFile);
        publish(output, &pages).map_err(|e| format!("{}: {e}", args.output))?;
    }
    Ok(pages.iter().any(|page| page.ignored_embedded_halftone))
}

fn absent(output: &Path) -> io::Result<()> {
    match fs::symlink_metadata(output) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "output already exists",
        )),
    }
}

/// The complete output directory is renamed into place on the same filesystem.
fn publish(output: &Path, pages: &[PageTiffs]) -> io::Result<()> {
    let name = output.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the output must name a directory",
        )
    })?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let parent = parent.canonicalize()?;
    let output = parent.join(name);
    absent(&output)?;

    let mut stage = Stage::new(&output, &parent)?;
    for plate in pages.iter().flat_map(|page| &page.plates) {
        let file = stage.path.join(&plate.path);
        // A PlateTiff path consists of the decimal page and the hex-encoded name.
        fs::create_dir_all(file.parent().expect("a staged file has a parent"))?;
        File::create_new(file)?.write_all(&plate.tiff)?;
    }
    absent(&output)?;
    fs::rename(&stage.path, output)?;
    stage.published = true;
    Ok(())
}

struct Stage {
    path: PathBuf,
    published: bool,
}

impl Stage {
    fn new(output: &Path, parent: &Path) -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".shem-rip-{}-{serial}", std::process::id()));
            if path == output {
                continue;
            }
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        path,
                        published: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rip::PlateTiff;

    #[test]
    fn adr0090_a1_staging_failure_removes_files_already_written() {
        let parent =
            std::env::temp_dir().join(format!("shem-rip-staging-test-{}", std::process::id()));
        fs::create_dir(&parent).unwrap();
        let output = parent.join("plates");
        let repeated = || PlateTiff {
            path: "1/43.tiff".to_owned(),
            tiff: vec![1],
        };
        let pages = [PageTiffs {
            plates: vec![repeated(), repeated()],
            ignored_embedded_halftone: false,
        }];
        let error = publish(&output, &pages).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(fs::read_dir(&parent).unwrap().next().is_none());
        fs::remove_dir(parent).unwrap();
    }
}
