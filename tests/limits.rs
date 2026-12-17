//! Allocation-count and peak-bytes integration tests sharing one global allocator.

mod common;

#[path = "limits/allocations.rs"]
mod allocations;
#[path = "limits/peak_bytes.rs"]
mod peak_bytes;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

struct TrackingAllocator;

thread_local! {
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn bump() {
    // After the thread's locals are gone, nothing is counted.
    let _ = COUNT.try_with(|c| c.set(c.get() + 1));
}

fn add(bytes: usize) {
    let now = CURRENT.fetch_add(bytes, Ordering::SeqCst) + bytes;
    PEAK.fetch_max(now, Ordering::SeqCst);
}

fn remove(bytes: usize) {
    CURRENT.fetch_sub(bytes, Ordering::SeqCst);
}

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        add(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        add(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        // The old block lives until the new one is made.
        add(new_size);
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        remove(layout.size());
        out
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        remove(layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: TrackingAllocator = TrackingAllocator;

pub(crate) fn count() -> u64 {
    COUNT.with(Cell::get)
}

/// Held for the whole of a test, from before it makes its input: the
/// allocator counts the process, so the input of one test (tens of
/// megabytes) would otherwise add to the peak of the other.
pub(crate) fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner())
}

/// The largest number of bytes allocated beyond those at the start, while
/// `f` runs. The caller holds [`one_at_a_time`].
pub(crate) fn peak_of<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = CURRENT.load(Ordering::SeqCst);
    PEAK.store(base, Ordering::SeqCst);
    let out = f();
    (out, PEAK.load(Ordering::SeqCst) - base)
}

/// The number of bytes still allocated, beyond those at the start, while
/// the value that `f` gives is held. The caller holds [`one_at_a_time`].
pub(crate) fn held_by<T>(f: impl FnOnce() -> T) -> usize {
    let base = CURRENT.load(Ordering::SeqCst);
    let out = f();
    let held = CURRENT.load(Ordering::SeqCst).saturating_sub(base);
    drop(out);
    held
}
