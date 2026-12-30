//! The command line: `shem render` (docs/adr/0007).

use std::io::Write;
use std::path::{Path, PathBuf};

use std::num::NonZeroUsize;

use crate::error::Error;
use crate::parallel;
use crate::pdf::{Document, PageBox};
use crate::png::{PngWorkspace, encode_png, encode_png_with, encode_ppm, write_ppm};
use crate::render::{PageError, Session};

mod cover_preview;
mod help;
mod page_info;
mod rip;
mod separate;
mod stage;

const USAGE: &str = "usage: shem render [--dpi <N>] [--format png|ppm] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art] [--on-unsupported mark] [--password <password>] [--profile [text|json]] [--profile-detail] <input.pdf> <output directory>
       shem diff [--format png|ppm] [--jobs <N>] <before> <after> <output>
       shem text INPUT.pdf [--pages FIRST-LAST] [--format text|json] [--literal TEXT]
       shem cover-preview --finishing FILE [--box trim|bleed] [--dpi N] [--guides] [--pp] [--die on|off] [--die-background RRGGBB] [--profile [text|json]] [--profile-detail] INPUT.pdf OUTPUT.png
       shem rip INPUT.pdf --plates FILE --job FILE --output DIR [--profile [text|json]] [--profile-detail]
       shem rip-check INPUT.pdf --plates FILE --job FILE --plan FILE --output DIR
       shem separate [--dpi <N>] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art] [--output-icc <FILE>] [--depth 8|16] [--password <password>] [--profile [text|json]] [--profile-detail] <input.pdf> <output directory>
       shem page-info [--dpi <N>] [--box media|crop|bleed|trim|art] [--password <password>] <input.pdf>
       shem help [<SUBCOMMAND>...] [--human | --ai]";

const HELP: &str =
    "shem: renders the pages of a PDF to PNG or PPM images, with the same bytes on every machine.

commands:
  render         Render each page of a PDF to PNG or PPM images
  diff           Compare images written by shem and write a diff image
  text           Extract text from a PDF
  cover-preview  Render a cover finishing preview image
  rip            Prepare plates and job output for RIP
  rip-check      Verify RIP plan against plates and job
  separate       Write each plate of the pages as a grayscale PNG
  page-info      Print the pixel dimensions of every page as JSON
  help           Show human-readable or AI-structured help

usage:
  shem render [--dpi <N>] [--format png|ppm] [--pages <range>] [--jobs <N>]
              [--box media|crop|bleed|trim|art] [--on-unsupported mark]
              [--password <password>] [--profile [text|json]] [--profile-detail]
              <input.pdf> <output directory>
  shem diff [--format png|ppm] [--jobs <N>] <before> <after> <output>
  shem text INPUT.pdf [--pages FIRST-LAST] [--format text|json] [--literal TEXT]
  shem cover-preview --finishing FILE [--box trim|bleed] [--dpi N] [--guides] [--pp]
                     [--die on|off] [--die-background RRGGBB]
                     [--profile [text|json]] [--profile-detail] INPUT.pdf OUTPUT.png
  shem rip INPUT.pdf --plates FILE --job FILE --output DIR
           [--profile [text|json]] [--profile-detail]
  shem rip-check INPUT.pdf --plates FILE --job FILE --plan FILE --output DIR
  shem separate [--dpi <N>] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art]
                [--output-icc <FILE>] [--depth 8|16] [--password <password>]
                [--profile [text|json]] [--profile-detail] <input.pdf> <output directory>
  shem page-info [--dpi <N>] [--box media|crop|bleed|trim|art]
                 [--password <password>] <input.pdf>
  shem help [<SUBCOMMAND>...] [--human | --ai]
  shem --version
  shem --help

render writes each page to <output directory>/page-<number>.<png|ppm>. The
number counts from 1 and has as many digits as the page count, at least 4
(page-0001.png). The directory is made if it does not exist. A file of the
same name is replaced; other files are left alone. Each file is written
under a temporary name and then renamed.

options of render:
  --dpi <N>          the resolution, an integer from 1 to 1200 (default 150)
  --format png|ppm   the image format (default png). The bytes of a PPM
                     depend only on the pixels; those of a PNG may change
                     between versions of shem with the same pixels
  --pages <range>    the pages to render, such as 3, 2-5 or 1,3,5-7
                     (default all)
  --box media|crop|bleed|trim|art
                     the PDF page box to render (default media)
  --on-unsupported mark
                     mark unsupported image codecs or mesh shadings with a
                     gray cross and report each substitution to standard error
  --jobs <N>         the number of pages rendered at once, an integer from 1
                     to 1024 (default: the number of cores). The output does
                     not depend on it
  --password <password>
                     the user or owner password of an encrypted PDF (default:
                     the environment variable SHEM_PASSWORD, else none). Without
                     a password, the empty user password is tried
  --profile [text|json]
                     write phase timings, worker timings and allocation counts to
                     standard error in text (default) or json format (default: the
                     environment variable SHEM_PROFILE, else disabled)
  --profile-detail   also measure per-fill Canvas::fill and JPEG scan timings
                     when profiling is enabled (default: SHEM_PROFILE_DETAIL=1,
                     else disabled)

The size of an image comes from the selected page box, page rotation,
and page unit, scaled by dpi / 72 and rounded up.

Fonts that are neither embedded nor bundled are drawn with the system
fonts of the directories in SHEM_SYSTEM_FONT_DIRS, separated by ':' (an
empty value uses none), else of the default font directories of macOS or
Linux. The output then depends on the machine, and shem warns of it.

shem reads the subset of PDF that Golem writes. Before anything is
written, every page to render is read and checked. By default an
unsupported feature stops shem with an error such as

  shem: input.pdf: page 3: offset 120: unsupported operator d0

and no file is written. With --on-unsupported mark, shem can replace an
affected region or a full page. Malformed input still fails the check.

Exit status of render:
  0   every page was written
  1   the input is outside the subset or broken, or the output failed
  64  the command line is wrong

diff compares images that shem wrote (8-bit RGB PNG or PPM) and writes a
diff image where they differ: red where the after image is darker (ink
added), blue where it is lighter (ink removed), purple where only the color
changed, green where only one image has pixels, and a faded gray where
they are the same, with an orange frame around the differences.

  Two files: <output> is the diff image, written only if they differ, and
  one line goes to standard output:
    differ: <count> pixels in <x0> <y0> <x1> <y1>
  Two directories: the .png and .ppm files directly in them are paired by
  name; a diff image is written to the directory <output> under the name of
  each pair that differs, and lines go to standard output in the order of
  the names:
    differ: <name>: <count> pixels in <x0> <y0> <x1> <y1>
    added: <name>      (only in <after>)
    removed: <name>    (only in <before>)

options of diff:
  --format png|ppm   the format of diff images (default png)
  --jobs <N>         the number of pairs compared at once (default: the
                     number of cores)

Exit status of diff:
  0   no difference
  1   differences
  2   an image cannot be read or the output failed
  64  the command line is wrong

AI Help:
  shem help [<SUBCOMMAND>...] --ai    Output structured JSON help for AI agents
";

/// The options of `render`.
struct Render {
    dpi: u32,
    page_box: PageBox,
    jobs: NonZeroUsize,
    ppm: bool,
    mark_unsupported: bool,
    pages: Option<PageRanges>,
    /// The password of an encrypted PDF; empty for none (docs/adr/0063).
    password: String,
    profile: Option<crate::profile::ProfileFormat>,
    profile_detail: bool,
    input: String,
    output: String,
}

fn usage_error(message: &str) -> std::result::Result<Render, String> {
    Err(message.to_string())
}

fn parse_dpi(v: &str) -> std::result::Result<u32, String> {
    v.parse::<u32>()
        .ok()
        .filter(|n| (1..=1200).contains(n) && v.bytes().all(|c| c.is_ascii_digit()))
        .ok_or_else(|| format!("--dpi must be an integer from 1 to 1200: {v}"))
}

fn parse_box(v: &str) -> std::result::Result<PageBox, String> {
    match v {
        "media" => Ok(PageBox::Media),
        "crop" => Ok(PageBox::Crop),
        "bleed" => Ok(PageBox::Bleed),
        "trim" => Ok(PageBox::Trim),
        "art" => Ok(PageBox::Art),
        _ => Err(format!(
            "--box must be media, crop, bleed, trim or art: {v}"
        )),
    }
}

/// Ranges of page numbers from 1, with both ends.
type PageRanges = Vec<(usize, usize)>;

fn parse_pages(s: &str) -> std::result::Result<PageRanges, String> {
    s.split(',')
        .map(|item| {
            let number = |t: &str| {
                t.parse::<usize>()
                    .ok()
                    .filter(|&n| n >= 1 && t.bytes().all(|c| c.is_ascii_digit()))
            };
            match item.split_once('-') {
                Some((a, b)) => number(a).zip(number(b)).filter(|(a, b)| a <= b),
                None => number(item).map(|n| (n, n)),
            }
        })
        .collect::<Option<_>>()
        .ok_or_else(|| format!("malformed --pages: {s}"))
}

/// The numbers of the selected pages in order, each once; all of the `count`
/// pages without ranges.
fn selected_pages(
    ranges: Option<&[(usize, usize)]>,
    count: usize,
) -> std::result::Result<Vec<usize>, Error> {
    let Some(ranges) = ranges else {
        return Ok((1..=count).collect());
    };
    let mut numbers: Vec<usize> = ranges.iter().flat_map(|&(a, b)| a..=b).collect();
    numbers.sort_unstable();
    numbers.dedup();
    match numbers.iter().find(|&&n| n > count) {
        Some(n) => Err(Error::new(format!(
            "page {n} does not exist: the document has {count} pages"
        ))),
        None => Ok(numbers),
    }
}

/// `page-<number>`, with as many digits as the page count, at least 4.
fn page_name(number: usize, count: usize) -> String {
    let digits = count.to_string().len().max(4);
    format!("page-{number:0digits$}")
}

/// The options of render; `environment` is SHEM_PASSWORD, used when
/// there is no --password (docs/adr/0063).
fn parse_render(
    args: &[String],
    environment: Option<String>,
    profile_env: Option<String>,
    profile_detail_env: Option<String>,
) -> std::result::Result<Render, String> {
    let mut dpi = None;
    let mut format = None;
    let mut pages = None;
    let mut jobs = None;
    let mut page_box = None;
    let mut mark_unsupported = false;
    let mut password = None;
    let mut profile = None;
    let mut profile_detail = false;
    let mut positional = Vec::new();
    let mut it = args.iter().peekable();
    while let Some(arg) = it.next() {
        if let Some(parsed) = crate::profile::parse_profile_flag(arg, it.peek().map(|s| s.as_str()))
        {
            let (fmt, consumed) = parsed?;
            if consumed {
                it.next();
            }
            if profile.replace(fmt).is_some() {
                return usage_error("--profile is given twice");
            }
            continue;
        }
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--dpi" => {
                if dpi.replace(parse_dpi(&value("--dpi")?)?).is_some() {
                    return usage_error("--dpi is given twice");
                }
            }
            "--format" => {
                let v = value("--format")?;
                let ppm = match v.as_str() {
                    "png" => false,
                    "ppm" => true,
                    _ => return usage_error(&format!("--format must be png or ppm: {v}")),
                };
                if format.replace(ppm).is_some() {
                    return usage_error("--format is given twice");
                }
            }
            "--pages" => {
                if pages.replace(parse_pages(&value("--pages")?)?).is_some() {
                    return usage_error("--pages is given twice");
                }
            }
            "--jobs" => {
                if jobs.replace(parse_jobs(&value("--jobs")?)?).is_some() {
                    return usage_error("--jobs is given twice");
                }
            }
            "--box" => {
                if page_box.replace(parse_box(&value("--box")?)?).is_some() {
                    return usage_error("--box is given twice");
                }
            }
            "--on-unsupported" => {
                let mode = value("--on-unsupported")?;
                if mode != "mark" {
                    return usage_error(&format!("--on-unsupported must be mark: {mode}"));
                }
                if mark_unsupported {
                    return usage_error("--on-unsupported is given twice");
                }
                mark_unsupported = true;
            }
            "--password" => {
                if password.replace(value("--password")?).is_some() {
                    return usage_error("--password is given twice");
                }
            }
            "--profile-detail" => {
                if std::mem::replace(&mut profile_detail, true) {
                    return usage_error("--profile-detail is given twice");
                }
            }
            a if a.starts_with('-') && a.len() > 1 => {
                return usage_error(&format!("unknown option {a}"));
            }
            _ => positional.push(arg.clone()),
        }
    }
    match positional.as_slice() {
        [input, output] => {
            let profile = crate::profile::resolve_profile_option(profile, profile_env.as_deref())?;
            let profile_detail = crate::profile::resolve_profile_detail_option(
                profile.is_some(),
                profile_detail,
                profile_detail_env.as_deref(),
            )?;
            Ok(Render {
                dpi: dpi.unwrap_or(150),
                page_box: page_box.unwrap_or(PageBox::Media),
                jobs: jobs.unwrap_or_else(parallel::available_jobs),
                ppm: format.unwrap_or(false),
                mark_unsupported,
                pages,
                password: password.or(environment).unwrap_or_default(),
                profile,
                profile_detail,
                input: input.clone(),
                output: output.clone(),
            })
        }
        _ => usage_error("render takes an input PDF and an output directory"),
    }
}

/// Writes a file under a temporary name and renames it.
fn write_file(dir: &Path, name: &str, data: &[u8]) -> std::io::Result<()> {
    write_file_with(dir, name, |f| f.write_all(data))
}

/// Writes a file with `write` under a temporary name and renames it.
fn write_file_with(
    dir: &Path,
    name: &str,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let tmp = dir.join(format!(".{name}.tmp"));
    let result = std::fs::File::create(&tmp)
        .and_then(|mut f| write(&mut f))
        .and_then(|()| std::fs::rename(&tmp, dir.join(name)));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn render(r: &Render, err: &mut dyn Write) -> std::result::Result<(), Error> {
    let (data, doc) = {
        let _parse = crate::profile::PhaseGuard::enter(crate::profile::Phase::PdfParse);
        let data = std::fs::read(&r.input).map_err(|e| Error::new(e.to_string()))?;
        let doc = Document::parse_with_password(&data, &r.password)?;
        (data, doc)
    };
    let _ = &data;
    // The warnings of reading the document go first, and those of the pages
    // after every page is done; the same warning is written once
    // (docs/adr/0062).
    let mut written = std::collections::BTreeSet::new();
    let mut warn = |warning: &str| {
        if written.insert(warning.to_string()) {
            let _ = writeln!(err, "shem: {}: warning: {warning}", r.input);
        }
    };
    doc.warnings().iter().for_each(|warning| warn(warning));
    // The fonts are read once for the check and the rendering of every page
    // (docs/adr/0011), and the pages go to threads (docs/adr/0009, docs/adr/0012).
    // The pages are read first, so that the session can borrow them and keep
    // the operators of the check for the rendering (docs/adr/0015).
    let pages = {
        let _parse = crate::profile::PhaseGuard::enter(crate::profile::Phase::PdfParse);
        doc.pages_with_box(r.jobs, r.page_box)?
    };
    // The fonts that are neither embedded nor bundled are drawn with the
    // system fonts (docs/adr/0078).
    let session = Session::from_pages(&doc, &pages, r.dpi)
        .with_system_font_dirs(crate::font::system_font_dirs());
    let count = session.page_count();
    let selected = selected_pages(r.pages.as_deref(), count)?;
    let indices: Vec<usize> = selected.iter().map(|n| n - 1).collect();
    // Every page is checked before any file is written (docs/adr/0002).
    let notices = if r.mark_unsupported {
        session.check_pages_mark(&indices, r.jobs)?
    } else {
        session.check_pages(&indices, r.jobs)?;
        Vec::new()
    };
    let dir = PathBuf::from(&r.output);
    let io = |e: std::io::Error| Error::new(format!("{}: {e}", r.output));
    std::fs::create_dir_all(&dir).map_err(io)?;
    let extension = if r.ppm { "ppm" } else { "png" };
    session
        .render_pages_with(
            &indices,
            r.jobs,
            PngWorkspace::default,
            |png_ws, page, canvas| {
                let name = format!("{}.{extension}", page_name(page + 1, count));
                if r.ppm {
                    // The pixels go to the file as they are (docs/adr/0013).
                    let _write =
                        crate::profile::PhaseGuard::enter(crate::profile::Phase::WriteFile);
                    write_file_with(&dir, &name, |f| write_ppm(canvas, f))
                } else {
                    let bytes = {
                        let _encode =
                            crate::profile::PhaseGuard::enter(crate::profile::Phase::EncodePng);
                        encode_png_with(canvas, png_ws)
                    };
                    let _write =
                        crate::profile::PhaseGuard::enter(crate::profile::Phase::WriteFile);
                    write_file(&dir, &name, bytes)
                }
            },
        )
        .map_err(|e| match e {
            PageError::Render(e) => e,
            PageError::Consume(_, e) => io(e),
        })?;
    // The profiles that cannot be read, by the numbers of their objects:
    // the same whatever the pages that read them first (docs/adr/0066).
    doc.icc_warnings().iter().for_each(|warning| warn(warning));
    // The substitutes and the notices of the mark mode, by page
    // (docs/adr/0067).
    session
        .page_warnings(&indices, &notices)
        .iter()
        .for_each(|warning| warn(warning));
    Ok(())
}

/// The options of `diff`.
struct DiffArgs {
    ppm: bool,
    jobs: NonZeroUsize,
    before: String,
    after: String,
    output: String,
}

fn parse_jobs(v: &str) -> std::result::Result<NonZeroUsize, String> {
    v.parse::<usize>()
        .ok()
        .filter(|n| (1..=1024).contains(n) && v.bytes().all(|c| c.is_ascii_digit()))
        .and_then(NonZeroUsize::new)
        .ok_or_else(|| format!("--jobs must be an integer from 1 to 1024: {v}"))
}

fn parse_diff(args: &[String]) -> std::result::Result<DiffArgs, String> {
    let mut format = None;
    let mut jobs = None;
    let mut positional = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--format" => {
                let v = value("--format")?;
                let ppm = match v.as_str() {
                    "png" => false,
                    "ppm" => true,
                    _ => return Err(format!("--format must be png or ppm: {v}")),
                };
                if format.replace(ppm).is_some() {
                    return Err("--format is given twice".into());
                }
            }
            "--jobs" => {
                if jobs.replace(parse_jobs(&value("--jobs")?)?).is_some() {
                    return Err("--jobs is given twice".into());
                }
            }
            a if a.starts_with('-') && a.len() > 1 => return Err(format!("unknown option {a}")),
            _ => positional.push(arg.clone()),
        }
    }
    match positional.as_slice() {
        [before, after, output] => Ok(DiffArgs {
            ppm: format.unwrap_or(false),
            jobs: jobs.unwrap_or_else(parallel::available_jobs),
            before: before.clone(),
            after: after.clone(),
            output: output.clone(),
        }),
        _ => Err("diff takes the before image, the after image and the output".into()),
    }
}

/// The number of pixels that differ and the box around them.
type Difference = (usize, (usize, usize, usize, usize));

/// An error of diff: the path it is about, and what happened.
struct DiffError {
    path: String,
    message: String,
}

fn diff_error(path: &Path, message: impl std::fmt::Display) -> DiffError {
    DiffError {
        path: path.display().to_string(),
        message: message.to_string(),
    }
}

fn read_image(path: &Path) -> std::result::Result<crate::raster::Canvas, DiffError> {
    let data = std::fs::read(path).map_err(|e| diff_error(path, e))?;
    crate::image::decode(&data).map_err(|e| diff_error(path, e))
}

/// Compares two images and writes the diff image to `dir/name` if they differ.
fn diff_pair(
    before: &Path,
    after: &Path,
    dir: &Path,
    name: &str,
    ppm: bool,
) -> std::result::Result<Option<Difference>, DiffError> {
    let (a, b) = (read_image(before)?, read_image(after)?);
    match crate::diff::diff(&a, &b).map_err(|e| diff_error(after, e))? {
        None => Ok(None),
        Some(d) => {
            let bytes = if ppm {
                encode_ppm(&d.image)
            } else {
                encode_png(&d.image)
            };
            write_file(dir, name, &bytes).map_err(|e| diff_error(&dir.join(name), e))?;
            Ok(Some((d.count, d.bbox)))
        }
    }
}

fn differ_line(count: usize, (x0, y0, x1, y1): (usize, usize, usize, usize)) -> String {
    format!("{count} pixels in {x0} {y0} {x1} {y1}")
}

/// The names of the images directly in a directory: regular files that end
/// with .png or .ppm and do not begin with a dot.
fn image_names(dir: &Path) -> std::result::Result<std::collections::BTreeSet<String>, DiffError> {
    let entries = std::fs::read_dir(dir).map_err(|e| diff_error(dir, e))?;
    entries
        .map(|entry| entry.map_err(|e| diff_error(dir, e)))
        .filter_map(|entry| {
            entry
                .map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    let is_file = std::fs::metadata(e.path()).is_ok_and(|m| m.is_file());
                    let image = name.ends_with(".png") || name.ends_with(".ppm");
                    (is_file && image && !name.starts_with('.')).then_some(name)
                })
                .transpose()
        })
        .collect()
}

/// Runs diff and returns the lines for standard output and whether anything differs.
fn diff(d: &DiffArgs) -> std::result::Result<(Vec<String>, bool), DiffError> {
    let (before, after) = (Path::new(&d.before), Path::new(&d.after));
    let extension = if d.ppm { "ppm" } else { "png" };
    if before.is_file() {
        let output = Path::new(&d.output);
        let dir = match output.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let name = output
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| diff_error(output, "not a file name"))?;
        return Ok(match diff_pair(before, after, dir, name, d.ppm)? {
            None => (Vec::new(), false),
            Some((count, bbox)) => (vec![format!("differ: {}", differ_line(count, bbox))], true),
        });
    }
    let (names_before, names_after) = (image_names(before)?, image_names(after)?);
    let pairs: Vec<&String> = names_before.intersection(&names_after).collect();
    let out = Path::new(&d.output);
    std::fs::create_dir_all(out).map_err(|e| diff_error(out, e))?;
    let results = std::sync::Mutex::new(std::collections::BTreeMap::new());
    parallel::run(pairs.len(), d.jobs, |k| {
        let name = pairs[k];
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
        let result = diff_pair(
            &before.join(name),
            &after.join(name),
            out,
            &format!("{stem}.{extension}"),
            d.ppm,
        )?;
        if let Some((count, bbox)) = result {
            let line = format!("differ: {name}: {}", differ_line(count, bbox));
            results
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(name.clone(), line);
        }
        Ok(())
    })
    .map_err(|(_, e)| e)?;
    let mut lines = results.into_inner().unwrap_or_else(|p| p.into_inner());
    names_after.difference(&names_before).for_each(|n| {
        lines.insert(n.clone(), format!("added: {n}"));
    });
    names_before.difference(&names_after).for_each(|n| {
        lines.insert(n.clone(), format!("removed: {n}"));
    });
    let differs = !lines.is_empty();
    Ok((lines.into_values().collect(), differs))
}

/// Runs the command line and returns the exit status.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let usage = |err: &mut dyn Write, message: &str| {
        let _ = writeln!(err, "shem: {message}\n{USAGE}");
        64
    };
    match args.first().map(String::as_str) {
        Some("--version" | "-V") if args.len() == 1 => {
            let _ = writeln!(out, "shem {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some("--help" | "-h") if args.len() == 1 => {
            let _ = write!(out, "{HELP}");
            0
        }
        Some("help") => help::run(&args[1..], HELP, out, err),
        Some("render") => match parse_render(
            &args[1..],
            std::env::var("SHEM_PASSWORD").ok(),
            std::env::var("SHEM_PROFILE").ok(),
            std::env::var("SHEM_PROFILE_DETAIL").ok(),
        ) {
            Err(message) => usage(err, &message),
            Ok(r) => {
                let guard = r.profile.map(|_| {
                    crate::profile::SessionGuard::start("render", r.jobs.get(), r.profile_detail)
                });
                let code = match render(&r, err) {
                    Ok(()) => 0,
                    Err(e) => {
                        let _ = writeln!(err, "shem: {}: {e}", r.input);
                        1
                    }
                };
                if let (Some(fmt), Some(guard)) = (r.profile, guard)
                    && let Some(report) = guard.finish(code)
                {
                    crate::profile::write_report(&report, fmt, err);
                }
                code
            }
        },
        Some("page-info") => page_info::run(&args[1..], out, err),
        Some("text") => crate::text::run(&args[1..], out, err),
        Some("cover-preview") => cover_preview::run(&args[1..], out, err),
        Some("rip") => rip::run(&args[1..], out, err),
        Some("rip-check") => crate::rip_input::check::run(&args[1..], out, err),
        Some("separate") => separate::run(&args[1..], out, err),
        Some("diff") => match parse_diff(&args[1..]) {
            Err(message) => usage(err, &message),
            Ok(d) if Path::new(&d.before).is_dir() != Path::new(&d.after).is_dir() => usage(
                err,
                "diff compares two files or two directories, not a file and a directory",
            ),
            Ok(d) => match diff(&d) {
                Ok((lines, differs)) => {
                    lines.iter().for_each(|l| {
                        let _ = writeln!(out, "{l}");
                    });
                    i32::from(differs)
                }
                Err(e) => {
                    let _ = writeln!(err, "shem: {}: {}", e.path, e.message);
                    2
                }
            },
        },
        Some(other) => usage(err, &format!("unknown command {other}")),
        None => {
            let _ = write!(out, "{HELP}");
            0
        }
    }
}
