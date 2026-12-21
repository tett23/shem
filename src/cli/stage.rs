//! An output directory that appears complete or not at all (docs/adr/0090).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) fn absent(output: &Path) -> io::Result<()> {
    match fs::symlink_metadata(output) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "output already exists",
        )),
    }
}

/// A temporary directory beside the output, removed unless it is published.
pub(super) struct Stage {
    path: PathBuf,
    output: PathBuf,
    published: bool,
}

impl Stage {
    /// Makes the directory `.shem-<command>-<process>-<serial>` in the parent
    /// of `output`, which must not exist yet.
    pub(super) fn new(output: &Path, command: &str) -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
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
        loop {
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".shem-{command}-{}-{serial}", std::process::id()));
            if path == output {
                continue;
            }
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        path,
                        output,
                        published: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Renames the directory to the output.
    pub(super) fn publish(mut self) -> io::Result<()> {
        absent(&self.output)?;
        fs::rename(&self.path, &self.output)?;
        self.published = true;
        Ok(())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
