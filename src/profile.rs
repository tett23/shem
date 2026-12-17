//! Built-in phase, worker, hierarchical JPEG, and allocation profiler (docs/adr/0131).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

use crate::json::{self, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileFormat {
    Text,
    Json,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileReport {
    pub schema_version: u32,
    pub detail: bool,
    pub command: String,
    pub jobs: usize,
    pub pages: usize,
    pub exit_code: i32,
    pub total_us: u64,
    pub phases: PhaseTotals,
    pub workers: Vec<WorkerProfile>,
    pub alloc: AllocProfile,
    pub jpeg_hierarchy: HierarchicalJpegProfile,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhaseTotals {
    pub pdf_parse_us: u64,
    pub check_pages_us: u64,
    pub render_to_workspace_us: u64,
    pub canvas_fill_us: u64,
    pub encode_png_us: u64,
    pub write_file_us: u64,
    pub rip_us: u64,
    pub cover_preview_us: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerProfile {
    pub worker_id: usize,
    pub pages: usize,
    pub elapsed_us: u64,
    pub check_pages_us: u64,
    pub render_to_workspace_us: u64,
    pub canvas_fill_us: u64,
    pub encode_png_us: u64,
    pub write_file_us: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllocProfile {
    pub alloc_count: u64,
    pub realloc_count: u64,
    pub dealloc_count: u64,
    pub alloc_bytes: u64,
    pub live_bytes: u64,
    pub peak_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HierarchicalJpegProfile {
    pub images: u64,
    pub frames: u64,
    pub scans: u64,
    pub dhp_us: u64,
    pub exp_us: u64,
    pub frame_us: u64,
    pub scan_us: u64,
    pub reconstruct_us: u64,
    pub marker_breakdown: Vec<JpegMarkerProfile>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JpegMarkerProfile {
    pub marker: String,
    pub frames: u64,
    pub scans: u64,
    pub frame_us: u64,
    pub scan_us: u64,
}

/// Global toggle checked by `ProfilingAllocator` with a single relaxed load.
pub static ENABLED: AtomicBool = AtomicBool::new(false);
/// Fine-grained timing toggle (`--profile-detail` / `SHEM_PROFILE_DETAIL=1`).
pub static DETAIL_ENABLED: AtomicBool = AtomicBool::new(false);

static ALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static REALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static DEALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE_BYTES: AtomicI64 = AtomicI64::new(0);
static PEAK_BYTES: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Default)]
struct AllocAccum {
    alloc_count: u64,
    realloc_count: u64,
    dealloc_count: u64,
    alloc_bytes: u64,
    live_delta_bytes: i128,
    peak_bytes: u64,
}

thread_local! {
    static ALLOC_LOCAL: Cell<AllocAccum> = const {
        Cell::new(AllocAccum {
            alloc_count: 0,
            realloc_count: 0,
            dealloc_count: 0,
            alloc_bytes: 0,
            live_delta_bytes: 0,
            peak_bytes: 0,
        })
    };
    static IN_ALLOC_HOOK: Cell<bool> = const { Cell::new(false) };
}

#[inline]
pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

#[inline]
pub fn is_detail_enabled() -> bool {
    DETAIL_ENABLED.load(Ordering::Relaxed)
}

#[inline]
fn with_alloc_accum(f: impl FnOnce(&mut AllocAccum)) {
    let _ = IN_ALLOC_HOOK.try_with(|in_hook| {
        if in_hook.get() {
            return;
        }
        in_hook.set(true);
        let _ = ALLOC_LOCAL.try_with(|cell| {
            let mut acc = cell.get();
            f(&mut acc);
            cell.set(acc);
        });
        in_hook.set(false);
    });
}

#[inline]
pub fn record_alloc(size: usize) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    record_alloc_inner(size as u64);
}

#[inline]
pub fn record_realloc_enter(new_size: usize) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    with_alloc_accum(|acc| {
        let bytes = new_size as u64;
        acc.realloc_count += 1;
        acc.alloc_bytes += bytes;
        acc.live_delta_bytes += i128::from(bytes);
        if acc.live_delta_bytes > 0 {
            acc.peak_bytes = acc.peak_bytes.max(acc.live_delta_bytes as u64);
        }
    });
}

#[inline]
pub fn record_realloc_exit(old_size: usize) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    with_alloc_accum(|acc| {
        acc.live_delta_bytes -= i128::from(old_size as u64);
    });
}

#[inline]
pub fn record_dealloc(size: usize) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    with_alloc_accum(|acc| {
        acc.dealloc_count += 1;
        acc.live_delta_bytes -= i128::from(size as u64);
    });
}

#[cold]
fn record_alloc_inner(size: u64) {
    with_alloc_accum(|acc| {
        acc.alloc_count += 1;
        acc.alloc_bytes += size;
        acc.live_delta_bytes += i128::from(size);
        if acc.live_delta_bytes > 0 {
            acc.peak_bytes = acc.peak_bytes.max(acc.live_delta_bytes as u64);
        }
    });
}

fn flush_alloc_local() {
    let Ok(acc) = ALLOC_LOCAL.try_with(|cell| cell.replace(AllocAccum::default())) else {
        return;
    };
    if acc.alloc_count == 0
        && acc.realloc_count == 0
        && acc.dealloc_count == 0
        && acc.alloc_bytes == 0
        && acc.live_delta_bytes == 0
        && acc.peak_bytes == 0
    {
        return;
    }
    ALLOC_COUNT.fetch_add(acc.alloc_count, Ordering::Relaxed);
    REALLOC_COUNT.fetch_add(acc.realloc_count, Ordering::Relaxed);
    DEALLOC_COUNT.fetch_add(acc.dealloc_count, Ordering::Relaxed);
    ALLOC_BYTES.fetch_add(acc.alloc_bytes, Ordering::Relaxed);
    LIVE_BYTES.fetch_add(acc.live_delta_bytes as i64, Ordering::Relaxed);
    PEAK_BYTES.fetch_add(acc.peak_bytes, Ordering::Relaxed);
}

fn reset_alloc_counters() {
    let _ = ALLOC_LOCAL.try_with(|cell| cell.set(AllocAccum::default()));
    ALLOC_COUNT.store(0, Ordering::Relaxed);
    REALLOC_COUNT.store(0, Ordering::Relaxed);
    DEALLOC_COUNT.store(0, Ordering::Relaxed);
    ALLOC_BYTES.store(0, Ordering::Relaxed);
    LIVE_BYTES.store(0, Ordering::Relaxed);
    PEAK_BYTES.store(0, Ordering::Relaxed);
}

fn read_alloc_profile() -> AllocProfile {
    let alloc_bytes = ALLOC_BYTES.load(Ordering::Relaxed);
    let live_bytes = LIVE_BYTES.load(Ordering::Relaxed).max(0) as u64;
    let peak_bytes = PEAK_BYTES
        .load(Ordering::Relaxed)
        .max(live_bytes)
        .min(alloc_bytes);
    AllocProfile {
        alloc_count: ALLOC_COUNT.load(Ordering::Relaxed),
        realloc_count: REALLOC_COUNT.load(Ordering::Relaxed),
        dealloc_count: DEALLOC_COUNT.load(Ordering::Relaxed),
        alloc_bytes,
        live_bytes,
        peak_bytes,
    }
}

pub fn parse_format_value(value: &str) -> Result<ProfileFormat, String> {
    match value {
        "text" => Ok(ProfileFormat::Text),
        "json" => Ok(ProfileFormat::Json),
        _ => Err(format!("--profile must be text or json: {value}")),
    }
}

/// Parses `--profile` or `--profile=<value>`, returning `(format, consumed_next)`.
pub fn parse_profile_flag(
    arg: &str,
    next: Option<&str>,
) -> Option<Result<(ProfileFormat, bool), String>> {
    if let Some(val) = arg.strip_prefix("--profile=") {
        return Some(parse_format_value(val).map(|fmt| (fmt, false)));
    }
    if arg == "--profile" {
        return Some(match next {
            Some("text") => Ok((ProfileFormat::Text, true)),
            Some("json") => Ok((ProfileFormat::Json, true)),
            _ => Ok((ProfileFormat::Text, false)),
        });
    }
    None
}

pub fn resolve_profile_option(
    cli_opt: Option<ProfileFormat>,
    env_val: Option<&str>,
) -> Result<Option<ProfileFormat>, String> {
    if let Some(fmt) = cli_opt {
        return Ok(Some(fmt));
    }
    match env_val {
        None | Some("") => Ok(None),
        Some("text") => Ok(Some(ProfileFormat::Text)),
        Some("json") => Ok(Some(ProfileFormat::Json)),
        Some(other) => Err(format!("SHEM_PROFILE must be text or json: {other}")),
    }
}

pub fn resolve_profile_detail_option(
    profile_enabled: bool,
    cli_detail: bool,
    env_val: Option<&str>,
) -> Result<bool, String> {
    let env_detail = match env_val {
        None | Some("") | Some("0") | Some("false") => false,
        Some("1") | Some("true") => true,
        Some(other) => {
            return Err(format!(
                "SHEM_PROFILE_DETAIL must be 1, true, 0, or false: {other}"
            ));
        }
    };
    if !profile_enabled && cli_detail {
        return Err("--profile-detail requires --profile or SHEM_PROFILE".to_owned());
    }
    Ok(profile_enabled && (cli_detail || env_detail))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    PdfParse,
    CheckPages,
    RenderToWorkspace,
    CanvasFill,
    EncodePng,
    WriteFile,
    Rip,
    CoverPreview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpegSubPhase {
    Dhp,
    Exp,
    Reconstruct,
}

#[derive(Default)]
struct PhaseNs {
    pdf_parse_ns: u128,
    check_pages_ns: u128,
    render_to_workspace_ns: u128,
    canvas_fill_ns: u128,
    encode_png_ns: u128,
    write_file_ns: u128,
    rip_ns: u128,
    cover_preview_ns: u128,
}

impl PhaseNs {
    fn add(&mut self, phase: Phase, ns: u128) {
        match phase {
            Phase::PdfParse => self.pdf_parse_ns += ns,
            Phase::CheckPages => self.check_pages_ns += ns,
            Phase::RenderToWorkspace => self.render_to_workspace_ns += ns,
            Phase::CanvasFill => self.canvas_fill_ns += ns,
            Phase::EncodePng => self.encode_png_ns += ns,
            Phase::WriteFile => self.write_file_ns += ns,
            Phase::Rip => self.rip_ns += ns,
            Phase::CoverPreview => self.cover_preview_ns += ns,
        }
    }

    fn merge_from(&mut self, other: &Self) {
        self.pdf_parse_ns += other.pdf_parse_ns;
        self.check_pages_ns += other.check_pages_ns;
        self.render_to_workspace_ns += other.render_to_workspace_ns;
        self.canvas_fill_ns += other.canvas_fill_ns;
        self.encode_png_ns += other.encode_png_ns;
        self.write_file_ns += other.write_file_ns;
        self.rip_ns += other.rip_ns;
        self.cover_preview_ns += other.cover_preview_ns;
    }
}

#[derive(Default)]
struct WorkerNs {
    pages: usize,
    elapsed_ns: u128,
    check_pages_ns: u128,
    render_to_workspace_ns: u128,
    canvas_fill_ns: u128,
    encode_png_ns: u128,
    write_file_ns: u128,
}

#[derive(Default)]
struct MarkerNs {
    frames: u64,
    scans: u64,
    frame_ns: u128,
    scan_ns: u128,
}

#[derive(Default)]
struct JpegNs {
    images: u64,
    frames: u64,
    scans: u64,
    dhp_ns: u128,
    exp_ns: u128,
    frame_ns: u128,
    scan_ns: u128,
    reconstruct_ns: u128,
    markers: BTreeMap<String, MarkerNs>,
}

impl JpegNs {
    fn merge_from(&mut self, other: Self) {
        self.images += other.images;
        self.frames += other.frames;
        self.scans += other.scans;
        self.dhp_ns += other.dhp_ns;
        self.exp_ns += other.exp_ns;
        self.frame_ns += other.frame_ns;
        self.scan_ns += other.scan_ns;
        self.reconstruct_ns += other.reconstruct_ns;
        for (marker, stats) in other.markers {
            let entry = self.markers.entry(marker).or_default();
            entry.frames += stats.frames;
            entry.scans += stats.scans;
            entry.frame_ns += stats.frame_ns;
            entry.scan_ns += stats.scan_ns;
        }
    }
}

#[derive(Default)]
struct LocalAccum {
    worker_id: Option<usize>,
    pages: usize,
    phases: PhaseNs,
    jpeg: JpegNs,
}

#[cfg(not(target_arch = "wasm32"))]
mod platform {
    use super::*;
    use std::cell::RefCell;
    use std::time::Instant;

    struct SessionState {
        detail: bool,
        command: String,
        jobs: usize,
        explicit_pages: Option<usize>,
        start: Instant,
        phases: PhaseNs,
        workers: BTreeMap<usize, WorkerNs>,
        jpeg: JpegNs,
    }

    static SESSION: Mutex<Option<SessionState>> = Mutex::new(None);

    thread_local! {
        static LOCAL: RefCell<LocalAccum> = RefCell::new(LocalAccum::default());
    }

    fn flush_local(elapsed_ns: Option<u128>) {
        flush_alloc_local();
        let taken = LOCAL.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        let mut guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        let Some(state) = guard.as_mut() else {
            return;
        };
        state.phases.merge_from(&taken.phases);
        state.jpeg.merge_from(taken.jpeg);
        if let Some(worker_id) = taken.worker_id {
            let w = state.workers.entry(worker_id).or_default();
            w.pages += taken.pages;
            if let Some(ns) = elapsed_ns {
                w.elapsed_ns += ns;
            }
            w.check_pages_ns += taken.phases.check_pages_ns;
            w.render_to_workspace_ns += taken.phases.render_to_workspace_ns;
            w.canvas_fill_ns += taken.phases.canvas_fill_ns;
            w.encode_png_ns += taken.phases.encode_png_ns;
            w.write_file_ns += taken.phases.write_file_ns;
        }
    }

    pub struct SessionGuard {
        active: bool,
    }

    impl SessionGuard {
        pub fn start(command: &str, jobs: usize, detail: bool) -> Self {
            LOCAL.with(|cell| *cell.borrow_mut() = LocalAccum::default());
            reset_alloc_counters();
            {
                let mut guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
                *guard = Some(SessionState {
                    detail,
                    command: command.to_owned(),
                    jobs,
                    explicit_pages: None,
                    start: Instant::now(),
                    phases: PhaseNs::default(),
                    workers: BTreeMap::new(),
                    jpeg: JpegNs::default(),
                });
            }
            DETAIL_ENABLED.store(detail, Ordering::SeqCst);
            ENABLED.store(true, Ordering::SeqCst);
            Self { active: true }
        }

        pub fn finish(mut self, exit_code: i32) -> Option<ProfileReport> {
            self.active = false;
            ENABLED.store(false, Ordering::SeqCst);
            DETAIL_ENABLED.store(false, Ordering::SeqCst);
            flush_local(None);
            let alloc = read_alloc_profile();
            let state = SESSION.lock().unwrap_or_else(|e| e.into_inner()).take()?;
            let total_us = (state.start.elapsed().as_nanos() / 1000) as u64;
            let worker_pages: usize = state.workers.values().map(|w| w.pages).sum();
            let pages = state.explicit_pages.unwrap_or(worker_pages);
            let workers = state
                .workers
                .into_iter()
                .map(|(worker_id, w)| WorkerProfile {
                    worker_id,
                    pages: w.pages,
                    elapsed_us: (w.elapsed_ns / 1000) as u64,
                    check_pages_us: (w.check_pages_ns / 1000) as u64,
                    render_to_workspace_us: (w.render_to_workspace_ns / 1000) as u64,
                    canvas_fill_us: (w.canvas_fill_ns / 1000) as u64,
                    encode_png_us: (w.encode_png_ns / 1000) as u64,
                    write_file_us: (w.write_file_ns / 1000) as u64,
                })
                .collect();
            let marker_breakdown = state
                .jpeg
                .markers
                .into_iter()
                .map(|(marker, m)| JpegMarkerProfile {
                    marker,
                    frames: m.frames,
                    scans: m.scans,
                    frame_us: (m.frame_ns / 1000) as u64,
                    scan_us: (m.scan_ns / 1000) as u64,
                })
                .collect();
            Some(ProfileReport {
                schema_version: 1,
                detail: state.detail,
                command: state.command,
                jobs: state.jobs,
                pages,
                exit_code,
                total_us,
                phases: PhaseTotals {
                    pdf_parse_us: (state.phases.pdf_parse_ns / 1000) as u64,
                    check_pages_us: (state.phases.check_pages_ns / 1000) as u64,
                    render_to_workspace_us: (state.phases.render_to_workspace_ns / 1000) as u64,
                    canvas_fill_us: (state.phases.canvas_fill_ns / 1000) as u64,
                    encode_png_us: (state.phases.encode_png_ns / 1000) as u64,
                    write_file_us: (state.phases.write_file_ns / 1000) as u64,
                    rip_us: (state.phases.rip_ns / 1000) as u64,
                    cover_preview_us: (state.phases.cover_preview_ns / 1000) as u64,
                },
                workers,
                alloc,
                jpeg_hierarchy: HierarchicalJpegProfile {
                    images: state.jpeg.images,
                    frames: state.jpeg.frames,
                    scans: state.jpeg.scans,
                    dhp_us: (state.jpeg.dhp_ns / 1000) as u64,
                    exp_us: (state.jpeg.exp_ns / 1000) as u64,
                    frame_us: (state.jpeg.frame_ns / 1000) as u64,
                    scan_us: (state.jpeg.scan_ns / 1000) as u64,
                    reconstruct_us: (state.jpeg.reconstruct_ns / 1000) as u64,
                    marker_breakdown,
                },
            })
        }
    }

    impl Drop for SessionGuard {
        fn drop(&mut self) {
            if self.active {
                ENABLED.store(false, Ordering::SeqCst);
                DETAIL_ENABLED.store(false, Ordering::SeqCst);
                let _ = SESSION.lock().map(|mut g| *g = None);
            }
        }
    }

    pub fn set_jobs(jobs: usize) {
        if !is_enabled() {
            return;
        }
        if let Ok(mut guard) = SESSION.lock()
            && let Some(state) = guard.as_mut()
        {
            state.jobs = jobs;
        }
    }

    pub fn set_pages(pages: usize) {
        if !is_enabled() {
            return;
        }
        if let Ok(mut guard) = SESSION.lock()
            && let Some(state) = guard.as_mut()
        {
            state.explicit_pages = Some(pages);
        }
    }

    pub fn add_worker_page() {
        if !is_enabled() {
            return;
        }
        LOCAL.with(|cell| cell.borrow_mut().pages += 1);
    }

    pub struct PhaseGuard(Option<(Phase, Instant)>);

    impl PhaseGuard {
        #[inline]
        pub fn enter(phase: Phase) -> Self {
            if !is_enabled() || (phase == Phase::CanvasFill && !is_detail_enabled()) {
                return Self(None);
            }
            Self(Some((phase, Instant::now())))
        }
    }

    pub struct DetailTimer(Option<Instant>);

    impl DetailTimer {
        #[inline]
        pub fn start() -> Self {
            if !is_enabled() || !is_detail_enabled() {
                return Self(None);
            }
            Self(Some(Instant::now()))
        }

        #[inline]
        pub fn finish_into(self, target_ns: &mut u64) {
            if let Some(start) = self.0 {
                let ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
                *target_ns = target_ns.saturating_add(ns);
            }
        }
    }

    #[inline]
    pub fn add_canvas_fill_ns(ns: u64) {
        if ns == 0 || !is_enabled() || !is_detail_enabled() {
            return;
        }
        LOCAL.with(|cell| {
            cell.borrow_mut()
                .phases
                .add(Phase::CanvasFill, u128::from(ns));
        });
    }

    impl Drop for PhaseGuard {
        #[inline]
        fn drop(&mut self) {
            if let Some((phase, start)) = self.0 {
                let ns = start.elapsed().as_nanos();
                LOCAL.with(|cell| cell.borrow_mut().phases.add(phase, ns));
            }
        }
    }

    pub struct WorkerGuard(Option<Instant>);

    impl WorkerGuard {
        #[inline]
        pub fn enter(worker_id: usize) -> Self {
            if !is_enabled() {
                return Self(None);
            }
            // Flush any prior main-thread accumulation before binding worker_id = 0 in single-thread mode.
            flush_local(None);
            LOCAL.with(|cell| {
                let mut local = cell.borrow_mut();
                local.worker_id = Some(worker_id);
            });
            Self(Some(Instant::now()))
        }
    }

    impl Drop for WorkerGuard {
        fn drop(&mut self) {
            if let Some(start) = self.0 {
                flush_local(Some(start.elapsed().as_nanos()));
            }
        }
    }

    pub struct JpegSubGuard(Option<(JpegSubPhase, Instant)>);

    impl JpegSubGuard {
        #[inline]
        pub fn enter(sub: JpegSubPhase) -> Self {
            if !is_enabled() || !is_detail_enabled() {
                return Self(None);
            }
            Self(Some((sub, Instant::now())))
        }
    }

    impl Drop for JpegSubGuard {
        fn drop(&mut self) {
            if let Some((sub, start)) = self.0 {
                let ns = start.elapsed().as_nanos();
                LOCAL.with(|cell| {
                    let mut local = cell.borrow_mut();
                    match sub {
                        JpegSubPhase::Dhp => local.jpeg.dhp_ns += ns,
                        JpegSubPhase::Exp => local.jpeg.exp_ns += ns,
                        JpegSubPhase::Reconstruct => local.jpeg.reconstruct_ns += ns,
                    }
                });
            }
        }
    }

    pub struct JpegFrameGuard(Option<(u8, Instant)>);

    impl JpegFrameGuard {
        #[inline]
        pub fn enter(marker: u8) -> Self {
            if !is_enabled() {
                return Self(None);
            }
            if !is_detail_enabled() {
                let name = marker_name(marker);
                LOCAL.with(|cell| {
                    let mut local = cell.borrow_mut();
                    local.jpeg.frames += 1;
                    local.jpeg.markers.entry(name).or_default().frames += 1;
                });
                return Self(None);
            }
            Self(Some((marker, Instant::now())))
        }
    }

    impl Drop for JpegFrameGuard {
        fn drop(&mut self) {
            if let Some((marker, start)) = self.0 {
                let ns = start.elapsed().as_nanos();
                let name = marker_name(marker);
                LOCAL.with(|cell| {
                    let mut local = cell.borrow_mut();
                    local.jpeg.frames += 1;
                    local.jpeg.frame_ns += ns;
                    let entry = local.jpeg.markers.entry(name).or_default();
                    entry.frames += 1;
                    entry.frame_ns += ns;
                });
            }
        }
    }

    pub struct JpegScanGuard(Option<(u8, Instant)>);

    impl JpegScanGuard {
        #[inline]
        pub fn enter(marker: u8) -> Self {
            if !is_enabled() {
                return Self(None);
            }
            if !is_detail_enabled() {
                let name = marker_name(marker);
                LOCAL.with(|cell| {
                    let mut local = cell.borrow_mut();
                    local.jpeg.scans += 1;
                    local.jpeg.markers.entry(name).or_default().scans += 1;
                });
                return Self(None);
            }
            Self(Some((marker, Instant::now())))
        }
    }

    impl Drop for JpegScanGuard {
        fn drop(&mut self) {
            if let Some((marker, start)) = self.0 {
                let ns = start.elapsed().as_nanos();
                let name = marker_name(marker);
                LOCAL.with(|cell| {
                    let mut local = cell.borrow_mut();
                    local.jpeg.scans += 1;
                    local.jpeg.scan_ns += ns;
                    let entry = local.jpeg.markers.entry(name).or_default();
                    entry.scans += 1;
                    entry.scan_ns += ns;
                });
            }
        }
    }

    pub fn record_jpeg_hierarchy_image() {
        if !is_enabled() {
            return;
        }
        LOCAL.with(|cell| cell.borrow_mut().jpeg.images += 1);
    }

    pub fn record_jpeg_unsupported_marker(marker: u8) {
        if !is_enabled() {
            return;
        }
        let name = marker_name(marker);
        LOCAL.with(|cell| {
            let mut local = cell.borrow_mut();
            local.jpeg.frames += 1;
            let entry = local.jpeg.markers.entry(name).or_default();
            entry.frames += 1;
        });
    }
}

#[cfg(target_arch = "wasm32")]
mod platform {
    use super::*;

    pub struct SessionGuard;
    impl SessionGuard {
        pub fn start(_command: &str, _jobs: usize, _detail: bool) -> Self {
            Self
        }
        pub fn finish(self, _exit_code: i32) -> Option<ProfileReport> {
            None
        }
    }
    pub fn set_jobs(_jobs: usize) {}
    pub fn set_pages(_pages: usize) {}
    pub fn add_worker_page() {}
    pub struct PhaseGuard;
    impl PhaseGuard {
        #[inline]
        pub fn enter(_phase: Phase) -> Self {
            Self
        }
    }
    pub struct DetailTimer;
    impl DetailTimer {
        #[inline]
        pub fn start() -> Self {
            Self
        }
        #[inline]
        pub fn finish_into(self, _target_ns: &mut u64) {}
    }
    #[inline]
    pub fn add_canvas_fill_ns(_ns: u64) {}
    pub struct WorkerGuard;
    impl WorkerGuard {
        #[inline]
        pub fn enter(_worker_id: usize) -> Self {
            Self
        }
    }
    pub struct JpegSubGuard;
    impl JpegSubGuard {
        #[inline]
        pub fn enter(_sub: JpegSubPhase) -> Self {
            Self
        }
    }
    pub struct JpegFrameGuard;
    impl JpegFrameGuard {
        #[inline]
        pub fn enter(_marker: u8) -> Self {
            Self
        }
    }
    pub struct JpegScanGuard;
    impl JpegScanGuard {
        #[inline]
        pub fn enter(_marker: u8) -> Self {
            Self
        }
    }
    pub fn record_jpeg_hierarchy_image() {}
    pub fn record_jpeg_unsupported_marker(_marker: u8) {}
}

pub use platform::{
    DetailTimer, JpegFrameGuard, JpegScanGuard, JpegSubGuard, PhaseGuard, SessionGuard,
    WorkerGuard, add_canvas_fill_ns, add_worker_page, record_jpeg_hierarchy_image,
    record_jpeg_unsupported_marker, set_jobs, set_pages,
};

fn marker_name(marker: u8) -> String {
    match marker {
        0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => format!("SOF{}", marker - 0xC0),
        other => format!("0x{other:02X}"),
    }
}

pub fn format_text(report: &ProfileReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "shem profile: command={} detail={} jobs={} pages={} exit={} total_us={}",
        report.command, report.detail, report.jobs, report.pages, report.exit_code, report.total_us
    );
    let p = &report.phases;
    let _ = writeln!(
        out,
        "phases (us): pdf_parse={} check_pages={} render_to_workspace={} canvas_fill={} encode_png={} write_file={} rip={} cover_preview={}",
        p.pdf_parse_us,
        p.check_pages_us,
        p.render_to_workspace_us,
        p.canvas_fill_us,
        p.encode_png_us,
        p.write_file_us,
        p.rip_us,
        p.cover_preview_us,
    );
    if !report.workers.is_empty() {
        let _ = writeln!(out, "workers:");
        for w in &report.workers {
            let _ = writeln!(
                out,
                "  worker[{}]: pages={} elapsed_us={} check_pages={} render_to_workspace={} canvas_fill={} encode_png={} write_file={}",
                w.worker_id,
                w.pages,
                w.elapsed_us,
                w.check_pages_us,
                w.render_to_workspace_us,
                w.canvas_fill_us,
                w.encode_png_us,
                w.write_file_us,
            );
        }
    }
    let a = &report.alloc;
    let _ = writeln!(
        out,
        "alloc: allocs={} reallocs={} deallocs={} alloc_bytes={} live_bytes={} peak_bytes={}",
        a.alloc_count, a.realloc_count, a.dealloc_count, a.alloc_bytes, a.live_bytes, a.peak_bytes,
    );
    let j = &report.jpeg_hierarchy;
    let _ = writeln!(
        out,
        "jpeg_hierarchy: images={} frames={} scans={} dhp_us={} exp_us={} frame_us={} scan_us={} reconstruct_us={}",
        j.images, j.frames, j.scans, j.dhp_us, j.exp_us, j.frame_us, j.scan_us, j.reconstruct_us,
    );
    for m in &j.marker_breakdown {
        let _ = writeln!(
            out,
            "  marker[{}]: frames={} scans={} frame_us={} scan_us={}",
            m.marker, m.frames, m.scans, m.frame_us, m.scan_us
        );
    }
    out
}

fn num_u64(v: u64) -> Value {
    Value::Number(v.to_string())
}

fn num_usize(v: usize) -> Value {
    Value::Number(v.to_string())
}

fn num_i32(v: i32) -> Value {
    Value::Number(v.to_string())
}

pub fn format_json(report: &ProfileReport) -> String {
    let mut phases = json::Object::new();
    phases.insert("pdfParseUs".into(), num_u64(report.phases.pdf_parse_us));
    phases.insert("checkPagesUs".into(), num_u64(report.phases.check_pages_us));
    phases.insert(
        "renderToWorkspaceUs".into(),
        num_u64(report.phases.render_to_workspace_us),
    );
    phases.insert("canvasFillUs".into(), num_u64(report.phases.canvas_fill_us));
    phases.insert("encodePngUs".into(), num_u64(report.phases.encode_png_us));
    phases.insert("writeFileUs".into(), num_u64(report.phases.write_file_us));
    phases.insert("ripUs".into(), num_u64(report.phases.rip_us));
    phases.insert(
        "coverPreviewUs".into(),
        num_u64(report.phases.cover_preview_us),
    );

    let workers = report
        .workers
        .iter()
        .map(|w| {
            let mut obj = json::Object::new();
            obj.insert("workerId".into(), num_usize(w.worker_id));
            obj.insert("pages".into(), num_usize(w.pages));
            obj.insert("elapsedUs".into(), num_u64(w.elapsed_us));
            obj.insert("checkPagesUs".into(), num_u64(w.check_pages_us));
            obj.insert(
                "renderToWorkspaceUs".into(),
                num_u64(w.render_to_workspace_us),
            );
            obj.insert("canvasFillUs".into(), num_u64(w.canvas_fill_us));
            obj.insert("encodePngUs".into(), num_u64(w.encode_png_us));
            obj.insert("writeFileUs".into(), num_u64(w.write_file_us));
            Value::Object(obj)
        })
        .collect();

    let mut alloc = json::Object::new();
    alloc.insert("allocCount".into(), num_u64(report.alloc.alloc_count));
    alloc.insert("reallocCount".into(), num_u64(report.alloc.realloc_count));
    alloc.insert("deallocCount".into(), num_u64(report.alloc.dealloc_count));
    alloc.insert("allocBytes".into(), num_u64(report.alloc.alloc_bytes));
    alloc.insert("liveBytes".into(), num_u64(report.alloc.live_bytes));
    alloc.insert("peakBytes".into(), num_u64(report.alloc.peak_bytes));

    let markers = report
        .jpeg_hierarchy
        .marker_breakdown
        .iter()
        .map(|m| {
            let mut obj = json::Object::new();
            obj.insert("marker".into(), Value::Text(m.marker.clone()));
            obj.insert("frames".into(), num_u64(m.frames));
            obj.insert("scans".into(), num_u64(m.scans));
            obj.insert("frameUs".into(), num_u64(m.frame_us));
            obj.insert("scanUs".into(), num_u64(m.scan_us));
            Value::Object(obj)
        })
        .collect();

    let mut jh = json::Object::new();
    jh.insert("images".into(), num_u64(report.jpeg_hierarchy.images));
    jh.insert("frames".into(), num_u64(report.jpeg_hierarchy.frames));
    jh.insert("scans".into(), num_u64(report.jpeg_hierarchy.scans));
    jh.insert("dhpUs".into(), num_u64(report.jpeg_hierarchy.dhp_us));
    jh.insert("expUs".into(), num_u64(report.jpeg_hierarchy.exp_us));
    jh.insert("frameUs".into(), num_u64(report.jpeg_hierarchy.frame_us));
    jh.insert("scanUs".into(), num_u64(report.jpeg_hierarchy.scan_us));
    jh.insert(
        "reconstructUs".into(),
        num_u64(report.jpeg_hierarchy.reconstruct_us),
    );
    jh.insert("markerBreakdown".into(), Value::Array(markers));

    let mut root = json::Object::new();
    root.insert(
        "schemaVersion".into(),
        num_u64(u64::from(report.schema_version)),
    );
    root.insert("detail".into(), Value::Bool(report.detail));
    root.insert("command".into(), Value::Text(report.command.clone()));
    root.insert("jobs".into(), num_usize(report.jobs));
    root.insert("pages".into(), num_usize(report.pages));
    root.insert("exitCode".into(), num_i32(report.exit_code));
    root.insert("totalUs".into(), num_u64(report.total_us));
    root.insert("phases".into(), Value::Object(phases));
    root.insert("workers".into(), Value::Array(workers));
    root.insert("alloc".into(), Value::Object(alloc));
    root.insert("jpegHierarchy".into(), Value::Object(jh));

    let mut out = String::new();
    json::write(&mut out, &Value::Object(root));
    out.push('\n');
    out
}

pub fn write_report(report: &ProfileReport, format: ProfileFormat, err: &mut dyn Write) {
    let text = match format {
        ProfileFormat::Text => format_text(report),
        ProfileFormat::Json => format_json(report),
    };
    let _ = err.write_all(text.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn adr0131_i3_disabled_profiler_skips_tracking_and_overhead() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!is_enabled());
        assert!(!is_detail_enabled());
        reset_alloc_counters();
        record_alloc(1024);
        record_realloc_enter(2048);
        record_realloc_exit(1024);
        record_dealloc(2048);
        let alloc = read_alloc_profile();
        assert_eq!(alloc, AllocProfile::default());
        let _p = PhaseGuard::enter(Phase::PdfParse);
        let _w = WorkerGuard::enter(0);
        let _f = JpegFrameGuard::enter(0xC5);
        assert!(!is_enabled());
    }

    #[test]
    fn adr0133_i2_thread_local_alloc_accum_flushes_at_worker_and_session_exit() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let guard = SessionGuard::start("test", 2, false);
        assert!(is_enabled());
        assert!(!is_detail_enabled());

        // Main thread allocation before workers
        record_alloc(100);
        record_realloc_enter(200);
        record_realloc_exit(100);
        record_dealloc(50);

        let handles: Vec<_> = (0..2)
            .map(|id| {
                std::thread::spawn(move || {
                    let _worker = WorkerGuard::enter(id);
                    record_alloc(1000);
                    record_alloc(500);
                    // Cross-thread-like dealloc exceeding local alloc in worker 1
                    record_dealloc(if id == 1 { 2000 } else { 500 });
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }

        let report = guard.finish(0).expect("profile report");
        assert!(!report.detail);
        assert_eq!(report.alloc.alloc_count, 5);
        assert_eq!(report.alloc.realloc_count, 1);
        assert_eq!(report.alloc.dealloc_count, 3);
        assert_eq!(report.alloc.alloc_bytes, 3300);
        // Net live: (100+200-100-50) + (1500-500) + (1500-2000) = 150 + 1000 - 500 = 650
        assert_eq!(report.alloc.live_bytes, 650);
        assert!(report.alloc.alloc_bytes >= report.alloc.peak_bytes);
        assert!(report.alloc.peak_bytes >= report.alloc.live_bytes);

        // Disabled profiler must not accumulate into thread-local or global
        record_alloc(4096);
        assert_eq!(
            ALLOC_LOCAL.try_with(|c| c.get().alloc_bytes).unwrap_or(0),
            0
        );
    }
}
