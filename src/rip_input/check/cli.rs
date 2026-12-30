//! Read-only RIP verification of a fixed production job.

mod press;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::Path;

use crate::error::{Error, Result};
use crate::json::{self, Value as Json};
use crate::offset::{
    self, CompleteInk, CustomerLimit, Ink, InkTile, Press, PressConditions, Stock, Totals,
};
use crate::pdf::Document;
use crate::render::{PageGeometry, PageLayout, Planar};
use crate::rip::{
    GrayDepth, Job, Output, PdfRipOptions, PlateFile, PlateTiff, ProductionFailure, RipMode,
};
use crate::rip_input::{Digest, Status, digest, pdfx4, tiff};

use super::{
    Check, Finding, Kind, Observation, PageSize, Plan, Point, Report, Stage, Value, assemble, hex,
    sort_findings,
};

const HELP: &str = "usage: shem rip-check <input.pdf> --plates <plates.json> --job <job.json>
                     --plan <plan.json> --output <existing-directory>
  --plates  Plate names, roles and PDF digest
  --job     RIP settings used to produce the plates
  --plan    Required checks and expected values
  --output  Existing TIFF directory to inspect (read only)
  Write a JSON report to stdout.
  shem rip-check reports PDF/X-4 input results separately from RIP and delivery checks.
";

struct Args<'a> {
    pdf: &'a str,
    plates: &'a str,
    job: &'a str,
    plan: &'a str,
    output: &'a str,
}

impl<'a> Args<'a> {
    fn parse(args: &'a [String]) -> Result<Self> {
        let (pdf, opts) = args
            .split_first()
            .ok_or_else(|| Error::new("missing input PDF"))?;
        if pdf.starts_with('-') {
            return Err(Error::new("expected the input PDF before options"));
        }
        let mut values = BTreeMap::new();
        let (pairs, extra) = opts.as_chunks::<2>();
        if !extra.is_empty() {
            return Err(Error::new("RIP check options require values"));
        }
        for [key, path] in pairs {
            if !matches!(key.as_str(), "--plates" | "--job" | "--plan" | "--output")
                || path.is_empty()
                || path.starts_with("--")
                || values.insert(key.as_str(), path.as_str()).is_some()
            {
                return Err(Error::new(format!("invalid or duplicate option {key}")));
            }
        }
        let get = |key| {
            values
                .remove(key)
                .ok_or_else(|| Error::new(format!("missing option {key}")))
        };
        let mut get = get;
        Ok(Self {
            pdf,
            plates: get("--plates")?,
            job: get("--job")?,
            plan: get("--plan")?,
            output: get("--output")?,
        })
    }
}

pub(crate) fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if matches!(args, [arg] if arg == "--help" || arg == "-h") {
        return if out.write_all(HELP.as_bytes()).is_ok() {
            0
        } else {
            2
        };
    }
    let result = Args::parse(args).and_then(|args| execute(&args, out));
    match result {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "shem rip-check: {error}");
            2
        }
    }
}

fn read_bytes(path: impl AsRef<Path>) -> Result<Vec<u8>> {
    std::fs::read(path.as_ref())
        .map_err(|e| Error::new(format!("{}: {e}", path.as_ref().display())))
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FileKey {
    page: NonZeroU32,
    plate: Vec<u8>,
}

impl FileKey {
    fn new(page: usize, plate: &[u8]) -> Result<Self> {
        let page = u32::try_from(page)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or_else(|| Error::new("page number is outside the report range"))?;
        Ok(Self {
            page,
            plate: plate.to_vec(),
        })
    }

    fn from_path(path: &str) -> Option<Self> {
        let (page, file) = path.split_once('/')?;
        let n: NonZeroU32 = page.parse().ok()?;
        if n.to_string() != page {
            return None;
        }
        let plate = json::hex_bytes(file.strip_suffix(".tiff")?)?;
        if plate.is_empty() {
            return None;
        }
        Some(Self { page: n, plate })
    }

    fn path(&self) -> String {
        format!("{}/{}.tiff", self.page, hex(&self.plate))
    }

    fn point(&self, coordinates: Option<(u32, u32)>) -> Point {
        Point {
            page: self.page,
            plate: self.plate.clone(),
            coordinates,
        }
    }
}

impl From<&Point> for FileKey {
    fn from(p: &Point) -> Self {
        Self {
            page: p.page,
            plate: p.plate.clone(),
        }
    }
}

struct Files {
    plates: BTreeMap<FileKey, Vec<u8>>,
    unknown: Vec<String>,
}

fn directory(path: &Path) -> Result<Vec<std::fs::DirEntry>> {
    let entries = std::fs::read_dir(path)
        .and_then(|r| r.collect::<io::Result<Vec<_>>>())
        .map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
    let mut entries = entries;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    Ok(entries)
}

fn output_files(root: &Path) -> Result<Files> {
    let mut files = Files {
        plates: BTreeMap::new(),
        unknown: Vec::new(),
    };
    for entry in directory(root)? {
        let dir = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type().map_err(io_error)?.is_dir() {
            files.unknown.push(dir);
            continue;
        }
        for child in directory(&entry.path())? {
            let name = format!("{dir}/{}", child.file_name().to_string_lossy());
            let key = FileKey::from_path(&name);
            if let Some(key) = key
                && child.file_type().map_err(io_error)?.is_file()
            {
                files.plates.insert(key, read_bytes(child.path())?);
            } else {
                files.unknown.push(name);
            }
        }
    }
    Ok(files)
}

fn io_error(error: io::Error) -> Error {
    Error::new(error.to_string())
}

#[derive(Default)]
struct Measured {
    profiles: BTreeMap<usize, Digest>,
    check_values: BTreeMap<String, Value>,
    ink: Option<CompleteInk>,
}

impl Measured {
    fn page(
        &mut self,
        plan: &Plan,
        contone: &Planar,
        geometry: &PageGeometry,
        profile: Digest,
    ) -> Result<()> {
        self.profiles.insert(geometry.page, profile);
        for check in &plan.checks {
            if check.stage != Stage::Contone || check.kind != Kind::Tint16 {
                continue;
            }
            if let Some(point) = &check.point
                && point.page.get() as usize == geometry.page
                && let Some((x, y)) = point.coordinates
                && let Some(plane) = contone
                    .planes
                    .iter()
                    .find(|plane| plane.name == point.plate)
                && let Some(value) = plane.samples.get(y as usize * geometry.width + x as usize)
            {
                self.check_values
                    .insert(check.id.clone(), Value::UInt(u64::from(*value)));
            }
        }
        let planes: Vec<_> = contone
            .planes
            .iter()
            .map(|plane| (plane.name.as_slice(), plane.samples.as_slice()))
            .collect();
        let tile = InkTile {
            page: geometry.page,
            x: 0,
            y: 0,
            width: u32::try_from(geometry.width).map_err(|_| Error::overflow())?,
            height: u32::try_from(geometry.height).map_err(|_| Error::overflow())?,
            process: InkTile::process_planes(&planes)?,
        };
        let ink = offset::check_ink(
            Some(&[tile]),
            conditions(plan)?,
            CustomerLimit::Percent(plan.tac_percent),
        )?;
        if let Ink::Complete(ink) = ink {
            if let Some(previous) = &mut self.ink {
                previous.max_sum = previous.max_sum.max(ink.max_sum);
                previous.customer = combine(previous.customer, ink.customer)?;
                previous.advisory = previous
                    .advisory
                    .zip(ink.advisory)
                    .map(|(a, b)| combine(a, b))
                    .transpose()?;
                previous.process = previous
                    .process
                    .zip(ink.process)
                    .map(|(a, b)| combine(a, b))
                    .transpose()?;
            } else {
                self.ink = Some(ink);
            }
        }
        Ok(())
    }
}

fn combine(a: Totals, b: Totals) -> Result<Totals> {
    Ok(Totals {
        limit_percent: a.limit_percent,
        count: a.count.checked_add(b.count).ok_or_else(Error::overflow)?,
        first: a.first.into_iter().chain(b.first).min(),
    })
}

fn conditions(plan: &Plan) -> Result<Option<PressConditions>> {
    let Some(offset) = plan
        .json
        .object()
        .and_then(|p| p.get("offset"))
        .and_then(Json::object)
    else {
        return Ok(None);
    };
    let stock = match offset.get("stock").and_then(Json::text) {
        Some("coated") => Stock::Coated,
        Some("other") => Stock::Other,
        _ => return Err(super::bad("offset stock must be coated or other")),
    };
    let press = match offset.get("press").and_then(Json::text) {
        Some("sheet") => Press::Sheet,
        Some("heatsetWeb") => Press::HeatsetWeb,
        _ => return Err(super::bad("offset press must be sheet or heatsetWeb")),
    };
    Ok(Some(PressConditions { stock, press }))
}

fn predicted(files: &[crate::rip::PageTiffs]) -> Result<BTreeMap<FileKey, &PlateTiff>> {
    files
        .iter()
        .flat_map(|page| &page.plates)
        .map(|plate| {
            let key = FileKey::from_path(&plate.path)
                .ok_or_else(|| Error::new("invalid generated TIFF path"))?;
            Ok((key, plate))
        })
        .collect()
}

fn layout(page: PageSize, job: &Job, name: &[u8]) -> Option<tiff::Layout> {
    let format = match job.tiff.plates.get(name)? {
        Output::Screen(_) => tiff::Format::Screen1,
        Output::Gray(GrayDepth::Eight) => tiff::Format::Gray8,
        Output::Gray(GrayDepth::Sixteen) => tiff::Format::Gray16,
    };
    Some(tiff::Layout {
        width: page.width,
        height: page.height,
        dpi: job.tiff.dpi,
        format,
    })
}

fn samples(
    expected: &tiff::Image<'_>,
    actual: &tiff::Image<'_>,
) -> (usize, Option<(tiff::Point, u16, u16)>) {
    let dims = expected.layout();
    let mut first = None;
    let mut count = 0;
    for y in 0..dims.height {
        for x in 0..dims.width {
            let point = tiff::Point { x, y };
            let a = expected.sample(point).expect("image bounds");
            let b = actual.sample(point).expect("image bounds");
            if a != b {
                count += 1;
                first.get_or_insert((point, a, b));
            }
        }
    }
    (count, first)
}

fn builtin(id: String, stage: Stage, status: Status, reason: Option<String>) -> Finding {
    Finding {
        id,
        stage,
        point: None,
        status,
        expected: Value::Text("accepted".into()),
        actual: (status == Status::Pass).then(|| Value::Text("accepted".into())),
        reason,
        count: u64::from(status == Status::Mismatch),
    }
}

enum OpenedTiff<'a> {
    MatchesJob(tiff::Image<'a>),
    DifferentLayout(tiff::Layout),
}

impl<'a> OpenedTiff<'a> {
    fn layout(&self) -> tiff::Layout {
        match self {
            Self::MatchesJob(image) => image.layout(),
            Self::DifferentLayout(layout) => *layout,
        }
    }

    fn matching_image(&self) -> Option<&tiff::Image<'a>> {
        match self {
            Self::MatchesJob(image) => Some(image),
            Self::DifferentLayout(_) => None,
        }
    }
}

struct TiffChecks<'a> {
    findings: Vec<Finding>,
    opened: BTreeMap<FileKey, OpenedTiff<'a>>,
}

fn inspect_outputs<'a>(
    files: &'a Files,
    planned: &BTreeSet<FileKey>,
    generated: Option<&BTreeMap<FileKey, &PlateTiff>>,
    pages: &[PageSize],
    job: &Job,
) -> TiffChecks<'a> {
    let mut findings = Vec::new();
    let mut opened = BTreeMap::new();
    for (index, path) in files.unknown.iter().enumerate() {
        findings.push(builtin(
            format!("tiff-path-{index}"),
            Stage::Tiff,
            Status::Mismatch,
            Some(format!("unexpected TIFF entry {path}")),
        ));
    }
    for key in planned {
        let id = format!("tiff-{}-{}", key.page, hex(&key.plate));
        let mut item = builtin(id, Stage::Tiff, Status::Pass, None);
        item.point = Some(key.point(None));
        let inspect = (|| -> std::result::Result<_, String> {
            let bytes = files
                .plates
                .get(key)
                .ok_or_else(|| "missing TIFF file".to_owned())?;
            let actual = tiff::read(bytes).map_err(|e| e.to_string())?;
            let actual_layout = actual.layout();
            let wanted = layout(pages[key.page.get() as usize - 1], job, &key.plate);
            if wanted != Some(actual_layout) {
                opened.insert(key.clone(), OpenedTiff::DifferentLayout(actual_layout));
                return Err(
                    "TIFF dimensions, resolution or sample format differs from the job".into(),
                );
            }
            Ok(actual)
        })();
        match inspect {
            Err(reason) => {
                item.status = Status::Mismatch;
                item.actual = None;
                item.count = 1;
                item.reason = Some(reason);
            }
            Ok(actual) => {
                if let Some(expected) = generated
                    .and_then(|files| files.get(key))
                    .and_then(|file| tiff::read(&file.tiff).ok())
                {
                    if expected.layout() == actual.layout() {
                        let (count, first) = samples(&expected, &actual);
                        if let Some((p, want, got)) = first {
                            item.point = Some(key.point(Some((p.x, p.y))));
                            item.status = Status::Mismatch;
                            item.count = count as u64;
                            item.expected = Value::UInt(u64::from(want));
                            item.actual = Some(Value::UInt(u64::from(got)));
                            item.reason = Some("decoded TIFF samples differ".into());
                        }
                    } else {
                        item.status = Status::Mismatch;
                        item.actual = None;
                        item.count = 1;
                        item.reason = Some("generated and inspected TIFF layouts differ".into());
                    }
                } else {
                    item.status = Status::Unverified;
                    item.actual = None;
                    item.reason = Some("TIFF structure read; reference samples unavailable".into());
                }
                opened.insert(key.clone(), OpenedTiff::MatchesJob(actual));
            }
        }
        findings.push(item);
    }
    for key in files.plates.keys().filter(|key| !planned.contains(*key)) {
        let id = format!("tiff-extra-{}-{}", key.page, hex(&key.plate));
        let mut finding = builtin(
            id,
            Stage::Tiff,
            Status::Mismatch,
            Some("extra TIFF file".into()),
        );
        finding.point = Some(key.point(None));
        findings.push(finding);
    }
    TiffChecks { findings, opened }
}

fn rejection(error: &Error) -> Value {
    let location: Vec<_> = [
        error.page().map(|n| format!("page {n}")),
        error.object().map(|n| format!("object {n}")),
        error.offset().map(|n| format!("offset {n}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    Value::Reject {
        code: error.message().to_owned(),
        location: location.join(": "),
    }
}

fn observe_check(
    check: &Check,
    measured: &Measured,
    reference: Option<&BTreeMap<FileKey, &PlateTiff>>,
    actual: &TiffChecks<'_>,
    files: &Files,
    stopped: Option<&Error>,
    plates: usize,
) -> Option<Observation> {
    if let Value::Tag(expected) = &check.expected {
        let key = FileKey::from(check.point.as_ref()?);
        return Some(match actual.opened.get(&key) {
            Some(tiff) => {
                Observation::actual(&check.id, Value::Tag(expected.observe(tiff.layout())))
            }
            None => {
                Observation::unverified(&check.id, "plate TIFF is missing or could not be read")
            }
        });
    }
    if let Some(error) = stopped {
        if check.stage == Stage::Input && matches!(check.expected, Value::Reject { .. }) {
            return Some(Observation::actual(&check.id, rejection(error)));
        }
        return Some(Observation::unverified(
            &check.id,
            "production input or a preceding stage stopped",
        ));
    }
    let value = match (check.stage, check.kind) {
        (Stage::Input, Kind::PlateSet) if matches!(check.expected, Value::UInt(_)) => {
            Value::UInt(plates as u64)
        }
        (Stage::Input, Kind::PlateSet) => Value::Text("accepted".into()),
        (Stage::Contone, Kind::Tint16) => measured.check_values.get(&check.id)?.clone(),
        (Stage::Contone, Kind::Tac) if check.point.is_none() => {
            Value::UInt(measured.ink?.customer.count)
        }
        (Stage::Tiff, Kind::Sample) => {
            let point = check.point.as_ref()?;
            let (x, y) = point.coordinates?;
            Value::UInt(u64::from(
                actual
                    .opened
                    .get(&FileKey::from(point))?
                    .matching_image()?
                    .sample(tiff::Point { x, y })?,
            ))
        }
        (Stage::Screen, Kind::Dot) => {
            let point = check.point.as_ref()?;
            let (x, y) = point.coordinates?;
            let image = tiff::read(&reference?.get(&FileKey::from(point))?.tiff).ok()?;
            if image.layout().format != tiff::Format::Screen1 {
                return None;
            }
            Value::UInt(u64::from(image.sample(tiff::Point { x, y })?))
        }
        (Stage::Tiff, Kind::Digest) => {
            let key = FileKey::from(check.point.as_ref()?);
            actual.opened.get(&key)?.matching_image()?;
            Value::Digest(digest(files.plates.get(&key)?))
        }
        (Stage::Press | Stage::External, _) => return None,
        _ => {
            return Some(Observation::unsupported(
                &check.id,
                "no evaluator for this check kind and stage",
            ));
        }
    };
    Some(Observation::actual(&check.id, value))
}

fn execute(args: &Args<'_>, out: &mut dyn Write) -> Result<i32> {
    let pdf = read_bytes(args.pdf)?;
    let plate_bytes = read_bytes(args.plates)?;
    let job_bytes = read_bytes(args.job)?;
    let plan_bytes = read_bytes(args.plan)?;
    let plan = Plan::read(&plan_bytes)?;
    let job = Job::parse(&job_bytes)?;
    let instructions = PlateFile::parse(&plate_bytes)?;
    let measurement_targets = press::Measurements::from_plan(&plan)?;
    let press = conditions(&plan)?;
    let screen_targets = if press.is_some() {
        Some(offset_screens(&plan)?)
    } else {
        None
    };
    let doc = Document::parse(&pdf)?;
    let parsed_pages = doc.pages_with_box(NonZeroUsize::MIN, job.page_box)?;
    if parsed_pages.is_empty() {
        return Err(super::bad("the PDF has no pages"));
    }
    let pages: Vec<_> = parsed_pages
        .iter()
        .map(|page| {
            let layout = PageLayout::new(page, job.tiff.dpi)?;
            Ok(PageSize {
                width: u32::try_from(layout.width).map_err(|_| Error::overflow())?,
                height: u32::try_from(layout.height).map_err(|_| Error::overflow())?,
            })
        })
        .collect::<Result<_>>()?;
    plan.validate_points(&pages)?;

    let mut planned = BTreeSet::new();
    for page in 1..=pages.len() {
        for plate in plan.plates.keys() {
            planned.insert(FileKey::new(page, plate)?);
        }
    }
    if let Some(delivery) = &plan.delivery {
        delivery.validate_pages(pages.len(), &plan.checks)?;
        if delivery.policy == super::delivery_scope::Policy::Dnp {
            let plate_keys = planned
                .iter()
                .map(|key| super::PlateKey {
                    page: key.page,
                    name: key.plate.clone(),
                })
                .collect();
            delivery.validate_coverage(&plate_keys)?;
        }
    }
    let actual = output_files(Path::new(args.output))?;
    let mut inputs = BTreeMap::from([
        ("pdf".into(), digest(&pdf)),
        ("plates".into(), digest(&plate_bytes)),
        ("job".into(), digest(&job_bytes)),
        ("plan".into(), digest(&plan_bytes)),
    ]);
    for (key, bytes) in &actual.plates {
        inputs.insert(format!("output/{}", key.path()), digest(bytes));
    }

    let bound =
        instructions.pdf_sha256 == digest(&pdf) && job.tiff.plates.keys().eq(plan.plates.keys());
    let mut measured = Measured::default();
    let options = PdfRipOptions {
        mode: plan.mode,
        page_box: job.page_box,
        profile: None,
    };
    let conformance =
        (plan.mode == RipMode::PdfX4).then(|| pdfx4::inspect_pages(&doc, &parsed_pages));
    let input_rejection = conformance.as_ref().and_then(pdfx4::InputReport::rejection);
    let invalid_binding =
        (!bound).then(|| Error::new("the PDF, plate instructions, job and plan disagree"));
    let render = (bound && input_rejection.is_none()).then(|| {
        job.tiff.render_pdf_checked(
            &pdf,
            Some(&plate_bytes),
            options,
            &doc,
            &parsed_pages,
            |contone, geometry, profile| measured.page(&plan, contone, geometry, profile),
        )
    });
    let failure = render.as_ref().and_then(|result| result.as_ref().err());
    let stopped = input_rejection
        .as_ref()
        .or(invalid_binding.as_ref())
        .or_else(|| failure.map(ProductionFailure::error));
    let generated = render
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .map(|pages| predicted(pages))
        .transpose()?;
    if stopped.is_some() {
        measured = Measured::default();
    }
    if let Some(profile) = measured.profiles.values().next() {
        if measured.profiles.values().all(|p| p == profile) {
            inputs.insert("profile".into(), *profile);
        } else {
            for (page, profile) in &measured.profiles {
                inputs.insert(format!("profile/{page}"), *profile);
            }
        }
    }
    let tiff = inspect_outputs(&actual, &planned, generated.as_ref(), &pages, &job);
    let records = Path::new(args.plan)
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("evidence");
    let records = press::read(&records, &plan, &mut inputs);
    let mut observations = Vec::new();
    for check in &plan.checks {
        if !matches!(check.stage, Stage::External | Stage::Press)
            && let Some(reading) = observe_check(
                check,
                &measured,
                generated.as_ref(),
                &tiff,
                &actual,
                stopped,
                plan.plates.len(),
            )
        {
            observations.push(reading);
        }
    }

    let inputs_confirmed = plan.checks.iter().filter(|check| check.stage == Stage::Input).all(|check| {
        observations.iter().any(|observation| observation.id == check.id
            && matches!(&observation.result, super::ResultValue::Actual(value) if *value == check.expected))
    });
    let ready = stopped.is_none()
        && inputs_confirmed
        && tiff.findings.iter().all(|item| item.status == Status::Pass);
    let press::PressResult {
        observations: press_observations,
        delivery,
        delivery_result,
        measurements,
    } = press::assess(
        &plan,
        &plan_bytes,
        &actual.plates,
        &records,
        &inputs,
        &measurement_targets,
        ready,
    )?;
    observations.extend(press_observations);

    let mut report = assemble(&plan, inputs, &observations)?;
    report.findings.extend(tiff.findings);
    report.conformance = conformance;
    report.rip_capability = Some(match &failure {
        Some(ProductionFailure::Rip(_)) => Status::Unsupported,
        Some(ProductionFailure::Delivery(_)) | None if stopped.is_some() => Status::Unverified,
        _ => Status::Pass,
    });
    report.unprinted = instructions.unprinted();
    report.findings.push(builtin(
        "input-binding".into(),
        Stage::Input,
        if bound {
            Status::Pass
        } else {
            Status::Mismatch
        },
        invalid_binding.as_ref().map(ToString::to_string),
    ));
    if let Some(failure) = failure {
        let (id, stage, status) = match failure {
            ProductionFailure::Rip(_) => ("rip-capability", Stage::Contone, Status::Unsupported),
            ProductionFailure::Delivery(_) => ("delivery-input", Stage::Press, Status::Mismatch),
        };
        report.findings.push(builtin(
            id.into(),
            stage,
            status,
            Some(failure.error().to_string()),
        ));
    }
    add_ink(&mut report, measured.ink, press);
    if let Some(targets) = screen_targets {
        add_screens(&mut report, &job, &targets, stopped.is_none())?;
    }
    if let Some(delivery) = delivery {
        report.findings.push(delivery);
    }
    report.delivery = delivery_result;
    if let Some(Json::Object(offset)) = &mut report.offset {
        offset.insert("measurements".into(), Json::Object(measurements));
    }
    uniquify_builtins(&plan, &mut report.findings);
    sort_findings(&plan, &mut report.findings);
    out.write_all(report.to_json().as_bytes())
        .map_err(io_error)?;
    Ok(report.exit_code())
}

fn uniquify_builtins(plan: &Plan, findings: &mut [Finding]) {
    let mut taken: BTreeSet<String> = plan.checks.iter().map(|check| check.id.clone()).collect();
    for item in findings.iter_mut().skip(plan.checks.len()) {
        let base = item.id.clone();
        let mut suffix = 1usize;
        while !taken.insert(item.id.clone()) {
            item.id = format!("{base}-{suffix}");
            suffix += 1;
        }
    }
}

fn totals(value: Totals) -> Json {
    let mut object = BTreeMap::from([
        (
            "limitPercent".into(),
            Json::Number(value.limit_percent.to_string()),
        ),
        ("count".into(), Json::Number(value.count.to_string())),
    ]);
    if let Some(first) = value.first {
        object.insert(
            "first".into(),
            Json::Object(BTreeMap::from([
                ("page".into(), Json::Number(first.page.to_string())),
                ("x".into(), Json::Number(first.x.to_string())),
                ("y".into(), Json::Number(first.y.to_string())),
            ])),
        );
    }
    Json::Object(object)
}

fn add_ink(report: &mut Report<'_>, ink: Option<CompleteInk>, press: Option<PressConditions>) {
    let mut finding = builtin(
        "contone-tac".into(),
        Stage::Contone,
        Status::Unverified,
        Some("contone coverage unavailable".into()),
    );
    finding.expected = Value::UInt(0);
    if let Some(ink) = ink {
        finding.status = if ink.customer.count == 0 {
            Status::Pass
        } else {
            Status::Mismatch
        };
        finding.actual = Some(Value::UInt(ink.customer.count));
        finding.count = ink.customer.count;
        finding.reason = (ink.customer.count != 0)
            .then(|| format!("customer TAC exceeds {}%", ink.customer.limit_percent));
        finding.point = ink.customer.first.and_then(|first| {
            Some(Point {
                page: NonZeroU32::new(u32::try_from(first.page).ok()?)?,
                plate: Vec::new(),
                coordinates: Some((first.x, first.y)),
            })
        });
        if let Some(process) = ink.process
            && process.count != 0
        {
            let mut process_check = builtin(
                "contone-process-tac".into(),
                Stage::Contone,
                Status::Mismatch,
                Some(format!(
                    "printing process TAC exceeds {}%",
                    process.limit_percent
                )),
            );
            process_check.expected = Value::UInt(0);
            process_check.actual = Some(Value::UInt(process.count));
            process_check.count = process.count;
            report.findings.push(process_check);
        }
        if press.is_some() {
            let mut metrics = BTreeMap::from([
                ("maxSum".into(), Json::Number(ink.max_sum.to_string())),
                ("customer".into(), totals(ink.customer)),
            ]);
            if let Some(advisory) = ink.advisory {
                metrics.insert("advisory".into(), totals(advisory));
            }
            if let Some(process) = ink.process {
                metrics.insert("process".into(), totals(process));
            }
            report.offset = Some(Json::Object(BTreeMap::from([
                ("ink".into(), Json::Object(metrics)),
                (
                    "screens".into(),
                    Json::Object(offset_pending(report.plan, "screens")),
                ),
                (
                    "measurements".into(),
                    Json::Object(offset_pending(report.plan, "measurements")),
                ),
            ])));
        }
    }
    report.findings.push(finding);
}

fn offset_screens(plan: &Plan) -> Result<BTreeMap<Vec<u8>, offset::ScreenTarget>> {
    use offset::{LineRange, Rational, ScreenTarget};
    fn rational(value: &Json) -> Result<Rational> {
        let Some([a, b]) = value.array() else {
            return Err(super::bad("a screen ruling must be a rational pair"));
        };
        Rational::new(
            a.integer()
                .ok_or_else(|| super::bad("invalid ruling numerator"))?,
            b.integer::<i64>()
                .filter(|&n| n > 0)
                .ok_or_else(|| super::bad("invalid ruling denominator"))?,
        )
    }
    let plan = plan.json.object().expect("validated plan");
    let offset = plan["offset"]
        .object()
        .expect("validated offset conditions");
    let screens = offset["screens"]
        .object()
        .expect("validated screen targets");
    screens
        .iter()
        .map(|(name, target)| {
            let target = if let Some(fields) = json::fields(target, &["dotUm"]) {
                let dot_um = rational(&fields["dotUm"])?;
                if dot_um <= Rational::ZERO {
                    return Err(super::bad("offset dotUm must be positive"));
                }
                ScreenTarget::NonPeriodic { dot_um }
            } else {
                let fields =
                    json::fields(target, &["cell", "minLpi", "maxLpi"]).ok_or_else(|| {
                        super::bad("screen target requires a cell and minLpi/maxLpi, or dotUm")
                    })?;
                ScreenTarget::Periodic {
                    cell: crate::rip::screen_cell(&fields["cell"])?,
                    range: LineRange::lpi(
                        rational(&fields["minLpi"])?,
                        rational(&fields["maxLpi"])?,
                    )?,
                }
            };
            Ok((name.as_bytes().to_vec(), target))
        })
        .collect()
}

fn add_screens(
    report: &mut Report<'_>,
    job: &Job,
    targets: &BTreeMap<Vec<u8>, offset::ScreenTarget>,
    rendered: bool,
) -> Result<()> {
    use offset::ScreenCheck;
    if !rendered {
        return Ok(());
    }
    let outputs = job
        .tiff
        .plates
        .iter()
        .filter_map(|(name, value)| match value {
            Output::Screen(screen) => Some((name.clone(), *screen)),
            Output::Gray(_) => None,
        })
        .collect();
    let checks = offset::check_screens(job.tiff.dpi, &outputs, targets)?;
    let mut results = BTreeMap::new();
    for (plane, outcome) in checks {
        let (status, reason) = match outcome {
            ScreenCheck::WithinRange => (Status::Pass, None),
            ScreenCheck::RulingOutsideRange => (
                Status::Mismatch,
                Some("screen ruling outside the approved range"),
            ),
            ScreenCheck::DifferentCell => (Status::Mismatch, Some("screen cell or phase differs")),
            ScreenCheck::NonPeriodic => (Status::Unsupported, Some("non-periodic screen")),
        };
        let label = String::from_utf8(plane.clone())
            .map_err(|_| super::bad("invalid screen plate name"))?;
        results.insert(label, Json::Text(super::status_name(status).to_owned()));
        report.findings.push(builtin(
            format!("offset-screen-{}", hex(&plane)),
            Stage::Screen,
            status,
            reason.map(str::to_owned),
        ));
    }
    if let Some(Json::Object(offset)) = &mut report.offset {
        offset.insert("screens".into(), Json::Object(results));
    }
    Ok(())
}

fn offset_pending(plan: &Plan, check: &str) -> BTreeMap<String, Json> {
    plan.json
        .object()
        .and_then(|plan| plan.get("offset"))
        .and_then(Json::object)
        .and_then(|offset| offset.get(check))
        .and_then(Json::object)
        .into_iter()
        .flat_map(|object| object.keys())
        .map(|key| (key.clone(), Json::Text("unverified".into())))
        .collect()
}

#[cfg(test)]
mod tests;
