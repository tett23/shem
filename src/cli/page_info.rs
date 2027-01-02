//! Geometry-only PDF page information (docs/adr/0144).

use std::fmt::Write as _;
use std::io::Write;

use crate::pdf::{Document, PageBox};
use crate::render::PageLayout;

use super::{USAGE, parse_box, parse_dpi};

struct Options {
    input: String,
    dpi: u32,
    page_box: PageBox,
    password: String,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut dpi = None;
    let mut page_box = None;
    let mut password = None;
    let mut positional = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dpi" => {
                let value = it.next().ok_or("--dpi needs a value")?;
                if dpi.replace(parse_dpi(value)?).is_some() {
                    return Err("--dpi is given twice".into());
                }
            }
            "--box" => {
                let value = it.next().ok_or("--box needs a value")?;
                if page_box.replace(parse_box(value)?).is_some() {
                    return Err("--box is given twice".into());
                }
            }
            "--password" => {
                let value = it.next().ok_or("--password needs a value")?;
                if password.replace(value.clone()).is_some() {
                    return Err("--password is given twice".into());
                }
            }
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(format!("unknown option {other}"));
            }
            _ => positional.push(arg.clone()),
        }
    }
    let [input] = positional.as_slice() else {
        return Err("page-info takes one input PDF".into());
    };
    Ok(Options {
        input: input.clone(),
        dpi: dpi.unwrap_or(150),
        page_box: page_box.unwrap_or(PageBox::Media),
        password: password
            .or_else(|| std::env::var("SHEM_PASSWORD").ok())
            .unwrap_or_default(),
    })
}

fn box_name(page_box: PageBox) -> &'static str {
    match page_box {
        PageBox::Media => "media",
        PageBox::Crop => "crop",
        PageBox::Bleed => "bleed",
        PageBox::Trim => "trim",
        PageBox::Art => "art",
    }
}

fn page_info(options: &Options, err: &mut dyn Write) -> Result<String, String> {
    let bytes = std::fs::read(&options.input).map_err(|error| error.to_string())?;
    let doc = Document::parse_with_password(&bytes, &options.password)
        .map_err(|error| error.to_string())?;
    for warning in doc.warnings() {
        let _ = writeln!(err, "shem: {}: warning: {warning}", options.input);
    }
    let geometries = doc
        .page_geometries_with_box(options.page_box)
        .map_err(|error| error.to_string())?;
    let dimensions: Vec<_> = geometries
        .iter()
        .enumerate()
        .map(|(index, geometry)| {
            PageLayout::dimensions(
                &geometry.rendering_box,
                geometry.rotate,
                geometry.user_unit,
                options.dpi,
            )
            .map_err(|error| error.at_page(index + 1).to_string())
        })
        .collect::<Result<_, _>>()?;
    let sha: String = doc
        .sha256()
        .map_err(|error| error.to_string())?
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut output = format!(
        "{{\"schemaVersion\":1,\"pdfSha256\":\"{sha}\",\"dpi\":{},\"box\":\"{}\",\"pageCount\":{},\"pages\":[",
        options.dpi,
        box_name(options.page_box),
        dimensions.len()
    );
    for (index, (width, height)) in dimensions.into_iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        write!(
            output,
            "{{\"page\":{},\"width\":{width},\"height\":{height}}}",
            index + 1
        )
        .expect("writing to String cannot fail");
    }
    output.push_str("]}\n");
    Ok(output)
}

pub(super) fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            let _ = writeln!(err, "shem: {message}\n{USAGE}");
            return 64;
        }
    };
    match page_info(&options, err) {
        Ok(json) => match out.write_all(json.as_bytes()) {
            Ok(()) => 0,
            Err(error) => {
                let _ = writeln!(err, "shem: {}: {error}", options.input);
                1
            }
        },
        Err(message) => {
            let _ = writeln!(err, "shem: {}: {message}", options.input);
            1
        }
    }
}
