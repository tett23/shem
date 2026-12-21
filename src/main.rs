//! shem: a deterministic PDF rasterizer (docs/adr/0007).

use std::alloc::{GlobalAlloc, Layout, System};

struct ProfilingAllocator;

unsafe impl GlobalAlloc for ProfilingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        shem::profile::record_alloc(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        shem::profile::record_alloc(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        shem::profile::record_realloc_enter(new_size);
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        shem::profile::record_realloc_exit(layout.size());
        out
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        shem::profile::record_dealloc(layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: ProfilingAllocator = ProfilingAllocator;

fn main() {
    let args: Option<Vec<String>> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().ok())
        .collect();
    let code = match args {
        Some(args) => shem::cli::run(&args, &mut std::io::stdout(), &mut std::io::stderr()),
        None => {
            eprintln!("shem: an argument is not valid Unicode");
            64
        }
    };
    std::process::exit(code);
}
