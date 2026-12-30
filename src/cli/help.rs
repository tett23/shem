//! Structured human and AI JSON help (`shem help`, docs/adr/0136).

use std::io::Write;

use crate::json::{self, Object, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
enum HelpFormat {
    Human,
    Ai,
}

struct HelpAiArg {
    name: &'static str,
    value_name: Option<&'static str>,
    required: bool,
    multiple: bool,
    help: Option<&'static str>,
    possible_values: &'static [&'static str],
}

struct HelpAiOption {
    long: Option<&'static str>,
    short: Option<&'static str>,
    value_name: Option<&'static str>,
    required: bool,
    takes_value: bool,
    help: Option<&'static str>,
    possible_values: &'static [&'static str],
    env: Option<&'static str>,
}

struct HelpAiSubcommand {
    name: &'static str,
    about: Option<&'static str>,
}

struct HelpAiDocument {
    schema_version: &'static str,
    command: &'static str,
    path: Vec<&'static str>,
    about: Option<&'static str>,
    usage: &'static str,
    args: Vec<HelpAiArg>,
    options: Vec<HelpAiOption>,
    subcommands: Vec<HelpAiSubcommand>,
    examples: Vec<&'static str>,
}

const SUBCOMMANDS: &[HelpAiSubcommand] = &[
    HelpAiSubcommand {
        name: "render",
        about: Some("Render each page of a PDF to PNG or PPM images"),
    },
    HelpAiSubcommand {
        name: "page-info",
        about: Some("Print the pixel dimensions of every PDF page as JSON"),
    },
    HelpAiSubcommand {
        name: "diff",
        about: Some("Compare images written by shem and write a diff image"),
    },
    HelpAiSubcommand {
        name: "text",
        about: Some("Extract text from a PDF"),
    },
    HelpAiSubcommand {
        name: "cover-preview",
        about: Some("Render a cover finishing preview image"),
    },
    HelpAiSubcommand {
        name: "rip",
        about: Some("Prepare plates and job output for RIP"),
    },
    HelpAiSubcommand {
        name: "rip-check",
        about: Some("Verify RIP plan against plates and job"),
    },
    HelpAiSubcommand {
        name: "separate",
        about: Some("Write each plate of the pages as a grayscale PNG"),
    },
    HelpAiSubcommand {
        name: "help",
        about: Some("Show human-readable or AI-structured help"),
    },
];

fn opt_str(value: Option<&str>) -> Value {
    match value {
        Some(text) => Value::Text(text.to_owned()),
        None => Value::Null,
    }
}

fn str_array(items: &[&str]) -> Value {
    Value::Array(items.iter().map(|s| Value::Text((*s).to_owned())).collect())
}

impl HelpAiArg {
    fn to_json(&self) -> Value {
        let mut obj = Object::new();
        obj.insert("name".into(), Value::Text(self.name.to_owned()));
        obj.insert("value_name".into(), opt_str(self.value_name));
        obj.insert("required".into(), Value::Bool(self.required));
        obj.insert("multiple".into(), Value::Bool(self.multiple));
        obj.insert("help".into(), opt_str(self.help));
        obj.insert("possible_values".into(), str_array(self.possible_values));
        Value::Object(obj)
    }
}

impl HelpAiOption {
    fn to_json(&self) -> Value {
        let mut obj = Object::new();
        obj.insert("long".into(), opt_str(self.long));
        obj.insert("short".into(), opt_str(self.short));
        obj.insert("value_name".into(), opt_str(self.value_name));
        obj.insert("required".into(), Value::Bool(self.required));
        obj.insert("takes_value".into(), Value::Bool(self.takes_value));
        obj.insert("help".into(), opt_str(self.help));
        obj.insert("possible_values".into(), str_array(self.possible_values));
        obj.insert("env".into(), opt_str(self.env));
        Value::Object(obj)
    }
}

impl HelpAiSubcommand {
    fn to_json(&self) -> Value {
        let mut obj = Object::new();
        obj.insert("name".into(), Value::Text(self.name.to_owned()));
        obj.insert("about".into(), opt_str(self.about));
        Value::Object(obj)
    }
}

impl HelpAiDocument {
    fn to_json(&self) -> Value {
        let mut obj = Object::new();
        obj.insert(
            "schema_version".into(),
            Value::Text(self.schema_version.to_owned()),
        );
        obj.insert("command".into(), Value::Text(self.command.to_owned()));
        obj.insert("path".into(), str_array(&self.path));
        obj.insert("about".into(), opt_str(self.about));
        obj.insert("usage".into(), Value::Text(self.usage.to_owned()));
        obj.insert(
            "args".into(),
            Value::Array(self.args.iter().map(HelpAiArg::to_json).collect()),
        );
        obj.insert(
            "options".into(),
            Value::Array(self.options.iter().map(HelpAiOption::to_json).collect()),
        );
        obj.insert(
            "subcommands".into(),
            Value::Array(
                self.subcommands
                    .iter()
                    .map(HelpAiSubcommand::to_json)
                    .collect(),
            ),
        );
        obj.insert("examples".into(), str_array(&self.examples));
        Value::Object(obj)
    }
}

fn parse(args: &[String]) -> Result<(HelpFormat, Option<&str>), String> {
    let mut format = None;
    let mut subcommand = None;
    for arg in args {
        match arg.as_str() {
            "--human" => {
                if format == Some(HelpFormat::Ai) {
                    return Err("cannot specify both --human and --ai".into());
                }
                format = Some(HelpFormat::Human);
            }
            "--ai" => {
                if format == Some(HelpFormat::Human) {
                    return Err("cannot specify both --human and --ai".into());
                }
                format = Some(HelpFormat::Ai);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option {other}"));
            }
            name => {
                if subcommand.replace(name).is_some() {
                    return Err(format!("unexpected argument {name}"));
                }
            }
        }
    }
    Ok((format.unwrap_or(HelpFormat::Human), subcommand))
}

pub(super) fn run(
    args: &[String],
    root_help: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let (format, subcommand) = match parse(args) {
        Ok(parsed) => parsed,
        Err(message) => {
            let _ = writeln!(err, "shem help: {message}");
            return 64;
        }
    };
    let doc = match subcommand {
        None => root_document(),
        Some("render") => render_document(),
        Some("page-info") => page_info_document(),
        Some("diff") => diff_document(),
        Some("text") => text_document(),
        Some("cover-preview") => cover_preview_document(),
        Some("rip") => rip_document(),
        Some("rip-check") => rip_check_document(),
        Some("separate") => separate_document(),
        Some("help") => help_document(),
        Some(other) => {
            let _ = writeln!(err, "shem help: unknown command {other}");
            return 64;
        }
    };
    match format {
        HelpFormat::Human => {
            if subcommand.is_none() {
                let _ = write!(out, "{root_help}");
            } else {
                let _ = write!(out, "{}", format_human_subcommand(&doc));
            }
        }
        HelpFormat::Ai => {
            let mut buf = String::new();
            json::write(&mut buf, &doc.to_json());
            let _ = writeln!(out, "{buf}");
        }
    }
    0
}

fn format_human_subcommand(doc: &HelpAiDocument) -> String {
    let mut out = String::new();
    if let Some(about) = doc.about {
        out.push_str(&format!("{}: {about}\n\n", doc.path.join(" ")));
    }
    out.push_str(&format!("usage:\n  {}\n", doc.usage));
    if !doc.args.is_empty() {
        out.push_str("\nargs:\n");
        for arg in &doc.args {
            let label = arg.value_name.unwrap_or(arg.name);
            let desc = arg.help.unwrap_or("");
            out.push_str(&format!("  {label:<18} {desc}\n"));
        }
    }
    if !doc.options.is_empty() {
        out.push_str("\noptions:\n");
        for opt in &doc.options {
            let mut flags = Vec::new();
            if let Some(s) = opt.short {
                flags.push(format!("-{s}"));
            }
            if let Some(l) = opt.long {
                flags.push(format!("--{l}"));
            }
            let mut label = flags.join(", ");
            if let Some(val) = opt.value_name {
                label.push(' ');
                label.push_str(val);
            }
            let desc = opt.help.unwrap_or("");
            out.push_str(&format!("  {label:<24} {desc}\n"));
        }
    }
    if !doc.examples.is_empty() {
        out.push_str("\nexamples:\n");
        for ex in &doc.examples {
            out.push_str(&format!("  {ex}\n"));
        }
    }
    out
}

fn root_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "shem",
        path: vec!["shem"],
        about: Some(
            "Render PDF pages deterministically to PNG or PPM images and verify print output",
        ),
        usage: "shem <COMMAND> [OPTIONS]",
        args: vec![],
        options: vec![
            HelpAiOption {
                long: Some("help"),
                short: Some("h"),
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Print help information"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("version"),
                short: Some("V"),
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Print version information"),
                possible_values: &[],
                env: None,
            },
        ],
        subcommands: SUBCOMMANDS
            .iter()
            .map(|s| HelpAiSubcommand {
                name: s.name,
                about: s.about,
            })
            .collect(),
        examples: vec![
            "shem render --dpi 150 input.pdf out/",
            "shem diff before/ after/ diffs/",
            "shem help render --ai",
        ],
    }
}

fn render_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "render",
        path: vec!["shem", "render"],
        about: Some("Render each page of a PDF to PNG or PPM images"),
        usage: "shem render [OPTIONS] <input.pdf> <output directory>",
        args: vec![
            HelpAiArg {
                name: "input.pdf",
                value_name: Some("INPUT.pdf"),
                required: true,
                multiple: false,
                help: Some("Input PDF file"),
                possible_values: &[],
            },
            HelpAiArg {
                name: "output",
                value_name: Some("OUTPUT_DIR"),
                required: true,
                multiple: false,
                help: Some("Output directory for rendered pages"),
                possible_values: &[],
            },
        ],
        options: vec![
            HelpAiOption {
                long: Some("dpi"),
                short: None,
                value_name: Some("N"),
                required: false,
                takes_value: true,
                help: Some("Resolution from 1 to 1200 (default 150)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("format"),
                short: None,
                value_name: Some("FORMAT"),
                required: false,
                takes_value: true,
                help: Some("Image format (default png)"),
                possible_values: &["png", "ppm"],
                env: None,
            },
            HelpAiOption {
                long: Some("pages"),
                short: None,
                value_name: Some("RANGE"),
                required: false,
                takes_value: true,
                help: Some("Pages to render, such as 3, 2-5 or 1,3,5-7 (default all)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("jobs"),
                short: None,
                value_name: Some("N"),
                required: false,
                takes_value: true,
                help: Some("Number of pages rendered at once, from 1 to 1024 (default core count)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("box"),
                short: None,
                value_name: Some("BOX"),
                required: false,
                takes_value: true,
                help: Some("PDF page box to render (default media)"),
                possible_values: &["media", "crop", "bleed", "trim", "art"],
                env: None,
            },
            HelpAiOption {
                long: Some("on-unsupported"),
                short: None,
                value_name: Some("MODE"),
                required: false,
                takes_value: true,
                help: Some("Mark unsupported image codecs or mesh shadings with a gray cross"),
                possible_values: &["mark"],
                env: None,
            },
            HelpAiOption {
                long: Some("password"),
                short: None,
                value_name: Some("PASSWORD"),
                required: false,
                takes_value: true,
                help: Some("User or owner password for an encrypted PDF"),
                possible_values: &[],
                env: Some("SHEM_PASSWORD"),
            },
            HelpAiOption {
                long: Some("profile"),
                short: None,
                value_name: Some("FORMAT"),
                required: false,
                takes_value: true,
                help: Some(
                    "Print phase timings and heap allocation statistics to stderr (value optional, default text)",
                ),
                possible_values: &["text", "json"],
                env: Some("SHEM_PROFILE"),
            },
            HelpAiOption {
                long: Some("profile-detail"),
                short: None,
                value_name: None,
                required: false,
                takes_value: false,
                help: Some(
                    "Enable fine-grained profiling timers; requires --profile or SHEM_PROFILE",
                ),
                possible_values: &[],
                env: Some("SHEM_PROFILE_DETAIL"),
            },
        ],
        subcommands: vec![],
        examples: vec!["shem render --dpi 150 input.pdf out/"],
    }
}

fn page_info_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "page-info",
        path: vec!["shem", "page-info"],
        about: Some(
            "Print schema-versioned JSON containing the PDF SHA-256, page count, and the pixel width and height of every page. No page image is rendered or written. Page numbers start at 1.",
        ),
        usage: "shem page-info [--dpi <N>] [--box media|crop|bleed|trim|art] [--password <password>] <input.pdf>",
        args: vec![HelpAiArg {
            name: "input.pdf",
            value_name: Some("INPUT.pdf"),
            required: true,
            multiple: false,
            help: Some("Input PDF file"),
            possible_values: &[],
        }],
        options: vec![
            HelpAiOption {
                long: Some("dpi"),
                short: None,
                value_name: Some("N"),
                required: false,
                takes_value: true,
                help: Some("Resolution from 1 to 1200 (default 150)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("box"),
                short: None,
                value_name: Some("BOX"),
                required: false,
                takes_value: true,
                help: Some("PDF page box (default media)"),
                possible_values: &["media", "crop", "bleed", "trim", "art"],
                env: None,
            },
            HelpAiOption {
                long: Some("password"),
                short: None,
                value_name: Some("PASSWORD"),
                required: false,
                takes_value: true,
                help: Some("PDF user or owner password"),
                possible_values: &[],
                env: Some("SHEM_PASSWORD"),
            },
        ],
        subcommands: vec![],
        examples: vec!["shem page-info --dpi 150 --box trim input.pdf"],
    }
}

fn diff_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "diff",
        path: vec!["shem", "diff"],
        about: Some("Compare images written by shem and write a diff image"),
        usage: "shem diff [OPTIONS] <before> <after> <output>",
        args: vec![
            HelpAiArg {
                name: "before",
                value_name: Some("BEFORE"),
                required: true,
                multiple: false,
                help: Some("Before image file or directory"),
                possible_values: &[],
            },
            HelpAiArg {
                name: "after",
                value_name: Some("AFTER"),
                required: true,
                multiple: false,
                help: Some("After image file or directory"),
                possible_values: &[],
            },
            HelpAiArg {
                name: "output",
                value_name: Some("OUTPUT"),
                required: true,
                multiple: false,
                help: Some("Output diff image file or directory"),
                possible_values: &[],
            },
        ],
        options: vec![
            HelpAiOption {
                long: Some("format"),
                short: None,
                value_name: Some("FORMAT"),
                required: false,
                takes_value: true,
                help: Some("Format of diff images (default png)"),
                possible_values: &["png", "ppm"],
                env: None,
            },
            HelpAiOption {
                long: Some("jobs"),
                short: None,
                value_name: Some("N"),
                required: false,
                takes_value: true,
                help: Some("Number of pairs compared at once (default core count)"),
                possible_values: &[],
                env: None,
            },
        ],
        subcommands: vec![],
        examples: vec![
            "shem diff before/page-0001.png after/page-0001.png diff.png",
            "shem diff before/ after/ diffs/",
        ],
    }
}

fn text_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "text",
        path: vec!["shem", "text"],
        about: Some("Extract text from a PDF"),
        usage: "shem text INPUT.pdf [--pages FIRST-LAST] [--format text|json] [--literal TEXT]",
        args: vec![HelpAiArg {
            name: "input.pdf",
            value_name: Some("INPUT.pdf"),
            required: true,
            multiple: false,
            help: Some("Input PDF file"),
            possible_values: &[],
        }],
        options: vec![
            HelpAiOption {
                long: Some("pages"),
                short: None,
                value_name: Some("FIRST-LAST"),
                required: false,
                takes_value: true,
                help: Some("1-based inclusive page range (default all)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("format"),
                short: None,
                value_name: Some("FORMAT"),
                required: false,
                takes_value: true,
                help: Some("Standard output format (default text)"),
                possible_values: &["text", "json"],
                env: None,
            },
            HelpAiOption {
                long: Some("literal"),
                short: None,
                value_name: Some("TEXT"),
                required: false,
                takes_value: true,
                help: Some("Extract only lines containing the specified text"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("help"),
                short: Some("h"),
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Print help information"),
                possible_values: &[],
                env: None,
            },
        ],
        subcommands: vec![],
        examples: vec!["shem text input.pdf --pages 1-3 --format json"],
    }
}

fn cover_preview_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "cover-preview",
        path: vec!["shem", "cover-preview"],
        about: Some("Render a cover finishing preview image"),
        usage: "shem cover-preview --finishing FILE [--box trim|bleed] [--dpi N] [--guides] [--pp] [--die on|off] [--die-background RRGGBB] [--profile [text|json]] [--profile-detail] INPUT.pdf OUTPUT.png",
        args: vec![
            HelpAiArg {
                name: "input.pdf",
                value_name: Some("INPUT.pdf"),
                required: true,
                multiple: false,
                help: Some("Input single-page cover PDF"),
                possible_values: &[],
            },
            HelpAiArg {
                name: "output.png",
                value_name: Some("OUTPUT.png"),
                required: true,
                multiple: false,
                help: Some("Output PNG file"),
                possible_values: &[],
            },
        ],
        options: vec![
            HelpAiOption {
                long: Some("finishing"),
                short: None,
                value_name: Some("FILE"),
                required: true,
                takes_value: true,
                help: Some("Finishing instruction JSON file"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("box"),
                short: None,
                value_name: Some("BOX"),
                required: false,
                takes_value: true,
                help: Some("Display trim or bleed box (default trim)"),
                possible_values: &["trim", "bleed"],
                env: None,
            },
            HelpAiOption {
                long: Some("dpi"),
                short: None,
                value_name: Some("N"),
                required: false,
                takes_value: true,
                help: Some("Rendering resolution from 1 to 1200 (default 150)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("guides"),
                short: None,
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Overlay trim and panel boundary guides"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("pp"),
                short: None,
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Approximate outer-face PP appearance"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("die"),
                short: None,
                value_name: Some("STATE"),
                required: false,
                takes_value: true,
                help: Some(
                    "Paint the outside of the die outline and the windows with the background color, only with --box trim (default on)",
                ),
                possible_values: &["on", "off"],
                env: None,
            },
            HelpAiOption {
                long: Some("die-background"),
                short: None,
                value_name: Some("RRGGBB"),
                required: false,
                takes_value: true,
                help: Some("Color of what the die removes, in hexadecimal (default FFFFFF)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("profile"),
                short: None,
                value_name: Some("FORMAT"),
                required: false,
                takes_value: true,
                help: Some(
                    "Print phase timings and heap allocation statistics to stderr (value optional, default text)",
                ),
                possible_values: &["text", "json"],
                env: Some("SHEM_PROFILE"),
            },
            HelpAiOption {
                long: Some("profile-detail"),
                short: None,
                value_name: None,
                required: false,
                takes_value: false,
                help: Some(
                    "Enable fine-grained profiling timers; requires --profile or SHEM_PROFILE",
                ),
                possible_values: &[],
                env: Some("SHEM_PROFILE_DETAIL"),
            },
            HelpAiOption {
                long: Some("help"),
                short: Some("h"),
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Print help information"),
                possible_values: &[],
                env: None,
            },
        ],
        subcommands: vec![],
        examples: vec![
            "shem cover-preview --finishing finishing.json --guides cover.pdf preview.png",
            "shem cover-preview --finishing finishing.json --pp --die-background D0D0D0 cover.pdf cover.png",
        ],
    }
}

fn rip_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "rip",
        path: vec!["shem", "rip"],
        about: Some("Prepare plates and job output for RIP"),
        usage: "shem rip INPUT.pdf --plates FILE --job FILE --output DIR [--profile [text|json]] [--profile-detail]",
        args: vec![HelpAiArg {
            name: "input.pdf",
            value_name: Some("INPUT.pdf"),
            required: true,
            multiple: false,
            help: Some("PDF/X-4 input file to separate"),
            possible_values: &[],
        }],
        options: vec![
            HelpAiOption {
                long: Some("plates"),
                short: None,
                value_name: Some("FILE"),
                required: true,
                takes_value: true,
                help: Some("Plate definition JSON file"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("job"),
                short: None,
                value_name: Some("FILE"),
                required: true,
                takes_value: true,
                help: Some("Job JSON file specifying output box, resolution and plate conditions"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("output"),
                short: None,
                value_name: Some("DIR"),
                required: true,
                takes_value: true,
                help: Some("Directory to write per-page TIFFs"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("profile"),
                short: None,
                value_name: Some("FORMAT"),
                required: false,
                takes_value: true,
                help: Some(
                    "Print phase timings and heap allocation statistics to stderr (value optional, default text)",
                ),
                possible_values: &["text", "json"],
                env: Some("SHEM_PROFILE"),
            },
            HelpAiOption {
                long: Some("profile-detail"),
                short: None,
                value_name: None,
                required: false,
                takes_value: false,
                help: Some(
                    "Enable fine-grained profiling timers; requires --profile or SHEM_PROFILE",
                ),
                possible_values: &[],
                env: Some("SHEM_PROFILE_DETAIL"),
            },
            HelpAiOption {
                long: Some("help"),
                short: Some("h"),
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Print help information"),
                possible_values: &[],
                env: None,
            },
        ],
        subcommands: vec![],
        examples: vec!["shem rip input.pdf --plates plates.json --job job.json --output out/"],
    }
}

fn rip_check_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "rip-check",
        path: vec!["shem", "rip-check"],
        about: Some("Verify RIP plan against plates and job"),
        usage: "shem rip-check <input.pdf> --plates <plates.json> --job <job.json> --plan <plan.json> --output <existing-directory>",
        args: vec![HelpAiArg {
            name: "input.pdf",
            value_name: Some("INPUT.pdf"),
            required: true,
            multiple: false,
            help: Some("Input PDF file"),
            possible_values: &[],
        }],
        options: vec![
            HelpAiOption {
                long: Some("plates"),
                short: None,
                value_name: Some("FILE"),
                required: true,
                takes_value: true,
                help: Some("Plate names, roles and PDF digest"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("job"),
                short: None,
                value_name: Some("FILE"),
                required: true,
                takes_value: true,
                help: Some("RIP settings used to produce the plates"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("plan"),
                short: None,
                value_name: Some("FILE"),
                required: true,
                takes_value: true,
                help: Some("Required checks and expected values"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("output"),
                short: None,
                value_name: Some("DIR"),
                required: true,
                takes_value: true,
                help: Some("Existing TIFF directory to inspect (read only)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("help"),
                short: Some("h"),
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Print help information"),
                possible_values: &[],
                env: None,
            },
        ],
        subcommands: vec![],
        examples: vec![
            "shem rip-check input.pdf --plates plates.json --job job.json --plan plan.json --output out/",
        ],
    }
}

fn separate_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "separate",
        path: vec!["shem", "separate"],
        about: Some("Write each plate of the pages as a grayscale PNG"),
        usage: "shem separate [--dpi <N>] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art] [--output-icc <FILE>] [--depth 8|16] [--password <password>] [--profile [text|json]] [--profile-detail] <input.pdf> <output directory>",
        args: vec![
            HelpAiArg {
                name: "input.pdf",
                value_name: Some("INPUT.pdf"),
                required: true,
                multiple: false,
                help: Some("PDF to separate"),
                possible_values: &[],
            },
            HelpAiArg {
                name: "output",
                value_name: Some("OUTPUT_DIR"),
                required: true,
                multiple: false,
                help: Some("New directory to publish page-NNNN/<kind>-<name>.png into"),
                possible_values: &[],
            },
        ],
        options: vec![
            HelpAiOption {
                long: Some("dpi"),
                short: None,
                value_name: Some("N"),
                required: false,
                takes_value: true,
                help: Some("Resolution from 1 to 1200 (default 150)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("pages"),
                short: None,
                value_name: Some("RANGE"),
                required: false,
                takes_value: true,
                help: Some("Pages to separate, such as 3, 2-5 or 1,3,5-7 (default all)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("jobs"),
                short: None,
                value_name: Some("N"),
                required: false,
                takes_value: true,
                help: Some(
                    "Number of pages separated at once, from 1 to 1024 (default available cores)",
                ),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("box"),
                short: None,
                value_name: Some("BOX"),
                required: false,
                takes_value: true,
                help: Some("PDF page box to separate (default media)"),
                possible_values: &["media", "crop", "bleed", "trim", "art"],
                env: None,
            },
            HelpAiOption {
                long: Some("output-icc"),
                short: None,
                value_name: Some("FILE"),
                required: false,
                takes_value: true,
                help: Some("CMYK output ICC profile (default the PDF/X output intent)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("depth"),
                short: None,
                value_name: Some("BITS"),
                required: false,
                takes_value: true,
                help: Some("Bits per sample (default 8)"),
                possible_values: &["8", "16"],
                env: None,
            },
            HelpAiOption {
                long: Some("password"),
                short: None,
                value_name: Some("PASSWORD"),
                required: false,
                takes_value: true,
                help: Some("User or owner password for an encrypted PDF"),
                possible_values: &[],
                env: Some("SHEM_PASSWORD"),
            },
            HelpAiOption {
                long: Some("profile"),
                short: None,
                value_name: Some("FORMAT"),
                required: false,
                takes_value: true,
                help: Some(
                    "Print phase timings and heap allocation statistics to stderr (value optional, default text)",
                ),
                possible_values: &["text", "json"],
                env: Some("SHEM_PROFILE"),
            },
            HelpAiOption {
                long: Some("profile-detail"),
                short: None,
                value_name: None,
                required: false,
                takes_value: false,
                help: Some(
                    "Enable fine-grained profiling timers; requires --profile or SHEM_PROFILE",
                ),
                possible_values: &[],
                env: Some("SHEM_PROFILE_DETAIL"),
            },
            HelpAiOption {
                long: Some("help"),
                short: Some("h"),
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Print help information"),
                possible_values: &[],
                env: None,
            },
        ],
        subcommands: vec![],
        examples: vec![
            "shem separate --dpi 300 --output-icc JapanColor2011Coated.icc book.pdf plates",
        ],
    }
}

fn help_document() -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: "help",
        path: vec!["shem", "help"],
        about: Some("Show human-readable or AI-structured help"),
        usage: "shem help [<SUBCOMMAND>...] [--human | --ai]",
        args: vec![HelpAiArg {
            name: "subcommand",
            value_name: Some("SUBCOMMAND"),
            required: false,
            multiple: false,
            help: Some("Subcommand name to inspect"),
            possible_values: &[
                "render",
                "diff",
                "text",
                "cover-preview",
                "rip",
                "rip-check",
                "separate",
                "help",
            ],
        }],
        options: vec![
            HelpAiOption {
                long: Some("human"),
                short: None,
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Output human-readable help (default)"),
                possible_values: &[],
                env: None,
            },
            HelpAiOption {
                long: Some("ai"),
                short: None,
                value_name: None,
                required: false,
                takes_value: false,
                help: Some("Output structured JSON help for AI agents"),
                possible_values: &[],
                env: None,
            },
        ],
        subcommands: vec![],
        examples: vec!["shem help", "shem help --ai", "shem help render --ai"],
    }
}
