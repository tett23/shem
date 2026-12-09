//! The system fonts: the fonts of the machine that substitute the fonts
//! that are neither embedded nor bundled (docs/adr/0078).
//!
//! The directories are read once per process, when a document first needs
//! a system font, into an index of the names, the styles and the Unicode
//! ranges of the fonts. A font that is chosen is read once per process,
//! only as far as its last table, and kept.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{File, FileType};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::shape::{Face, Outlines, outlines_of};
use super::substitute::without_subset;
use super::truetype::{Tables, UnicodeMap};
use crate::error::{Error, Result};

/// The depth of the deepest file that is read: a file directly in a
/// directory of the list is at depth 1.
pub(crate) const MAX_DEPTH: usize = 8;
/// How many font files are read, of all the directories.
pub(crate) const MAX_FILES: usize = 20_000;
/// The size of the largest font file that is read.
pub(crate) const MAX_BYTES: u64 = 256 << 20;

/// The warning of a document that a system font drew.
pub(crate) const DEPENDS: &str = "output depends on the system fonts of this machine";

/// The beginning of the warning of a system font.
const SUBSTITUTED: &str = "substituted system font ";

/// Whether a warning is that of a system font.
pub(crate) fn is_system_warning(warning: &str) -> bool {
    warning.starts_with(SUBSTITUTED)
}

/// The extensions of the font files, compared without case.
const EXTENSIONS: [&[u8]; 4] = [b"ttf", b"otf", b"ttc", b"otc"];

/// The directories of the system fonts that the CLI searches: those of
/// `SHEM_SYSTEM_FONT_DIRS`, separated by `:`, if it is set, else the
/// default directories of the operating system.
pub fn system_font_dirs() -> Vec<PathBuf> {
    match std::env::var_os("SHEM_SYSTEM_FONT_DIRS") {
        Some(value) => split(&value),
        None => default_dirs(),
    }
}

/// The directories of a list separated by `:`, without the empty ones.
fn split(value: &OsString) -> Vec<PathBuf> {
    std::env::split_paths(value)
        .filter(|path| !path.as_os_str().is_empty())
        .collect()
}

/// The default directories of the system fonts: those of macOS, or those
/// of the XDG Base Directory Specification and fontconfig on Linux; none
/// elsewhere.
pub fn default_dirs() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = var("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        [
            "/System/Library/Fonts",
            "/System/Library/Fonts/Supplemental",
            "/Library/Fonts",
        ]
        .into_iter()
        .map(PathBuf::from)
        .chain(home.map(|home| home.join("Library/Fonts")))
        .collect()
    } else if cfg!(target_os = "linux") {
        let data_home = var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
        let data_dirs = var("XDG_DATA_DIRS").map_or_else(
            || {
                vec![
                    PathBuf::from("/usr/local/share"),
                    PathBuf::from("/usr/share"),
                ]
            },
            |value| split(&value),
        );
        data_home
            .map(|dir| dir.join("fonts"))
            .into_iter()
            .chain(home.map(|home| home.join(".fonts")))
            .chain(data_dirs.into_iter().map(|dir| dir.join("fonts")))
            .collect()
    } else {
        Vec::new()
    }
}

/// A font of the index.
#[derive(Debug)]
pub(crate) struct Entry {
    path: PathBuf,
    /// The number of the font in its collection; 0 if it is not one.
    index: usize,
    /// Where the table directory of the font is in the file.
    directory: usize,
    /// The bytes of the file that hold the font: up to the end of its last
    /// table.
    extent: u64,
    postscript: Vec<u8>,
    family: Vec<u8>,
    weight: u16,
    italic: bool,
    fixed: bool,
    /// The ranges of the Unicode values of its `cmap`.
    ranges: Vec<(u32, u32)>,
}

/// The style that a font asks for: bold or not, italic, fixed pitch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wish {
    pub bold: bool,
    pub italic: bool,
    pub fixed: bool,
}

impl Entry {
    /// Whether the `cmap` of the font has a glyph of a Unicode value.
    fn covers(&self, c: u32) -> bool {
        let at = self.ranges.partition_point(|&(_, end)| end < c);
        self.ranges.get(at).is_some_and(|&(start, _)| start <= c)
    }

    /// How far the font is from a style: the difference of the weights,
    /// then whether italic differs, then whether fixed pitch differs.
    fn distance(&self, wish: Wish) -> (u16, bool, bool) {
        let weight = if wish.bold { 700 } else { 400 };
        (
            self.weight.abs_diff(weight),
            self.italic != wish.italic,
            self.fixed != wish.fixed,
        )
    }
}

/// The fonts of the directories, in the order of the bytes of their paths
/// and then of their numbers in a collection.
#[derive(Debug, Default)]
pub(crate) struct Index(Vec<Entry>);

/// The index of a list of directories, made once per process.
pub(crate) fn index(dirs: &[PathBuf]) -> Arc<Index> {
    type Cell = Arc<OnceLock<Arc<Index>>>;
    static INDEXES: Mutex<BTreeMap<Vec<PathBuf>, Cell>> = Mutex::new(BTreeMap::new());
    let cell = INDEXES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(dirs.to_vec())
        .or_default()
        .clone();
    cell.get_or_init(|| Arc::new(Index::read(dirs))).clone()
}

fn path_bytes(path: &Path) -> &[u8] {
    path.as_os_str().as_encoded_bytes()
}

impl Index {
    /// Reads the font files of the directories.
    fn read(dirs: &[PathBuf]) -> Index {
        let files = dirs
            .iter()
            .fold(Vec::new(), |files, dir| font_files(dir, 1, files));
        let mut entries: Vec<Entry> = files.iter().flat_map(|path| read_file(path)).collect();
        entries.sort_by(|a, b| (path_bytes(&a.path), a.index).cmp(&(path_bytes(&b.path), b.index)));
        Index(entries)
    }

    /// The font that substitutes a font: by the PostScript name of
    /// `BaseFont`, else by the family before its `-`, else by the
    /// character; among several, the closest to the style, then the first.
    /// The names are compared without their spaces (0x20), and a name that
    /// is empty without them matches nothing (docs/adr/0080).
    /// With a character, only the fonts that have its glyph are taken.
    pub(crate) fn choose(
        &self,
        base_font: &[u8],
        wish: Wish,
        character: Option<u32>,
    ) -> Option<&Entry> {
        let name = without_subset(base_font);
        let name = &name[..name.iter().position(|&b| b == b',').unwrap_or(name.len())];
        let family = &name[..name.iter().position(|&b| b == b'-').unwrap_or(name.len())];
        let usable = |entry: &&Entry| character.is_none_or(|c| entry.covers(c));
        let named = |name: &[u8], of: fn(&Entry) -> &[u8]| {
            name.iter()
                .any(|&b| b != b' ')
                .then(|| {
                    closest(
                        self.0
                            .iter()
                            .filter(|entry| same_name(of(entry), name))
                            .filter(usable),
                        wish,
                    )
                })
                .flatten()
        };
        named(name, |entry| &entry.postscript)
            .or_else(|| named(family, |entry| &entry.family))
            .or_else(|| {
                character.and_then(|c| closest(self.0.iter().filter(|entry| entry.covers(c)), wish))
            })
    }
}

/// Whether two names are the same without their spaces (0x20), ASCII
/// case ignored (docs/adr/0080).
fn same_name(a: &[u8], b: &[u8]) -> bool {
    fn letters(name: &[u8]) -> impl Iterator<Item = u8> + '_ {
        name.iter()
            .filter(|&&b| b != b' ')
            .map(u8::to_ascii_lowercase)
    }
    letters(a).eq(letters(b))
}

/// The font closest to a style, the first of several.
fn closest<'e>(found: impl Iterator<Item = &'e Entry>, wish: Wish) -> Option<&'e Entry> {
    found.min_by_key(|entry| entry.distance(wish))
}

/// Whether a file name has the extension of a font file.
fn is_font_file(name: &OsString) -> bool {
    Path::new(name).extension().is_some_and(|extension| {
        EXTENSIONS
            .iter()
            .any(|e| extension.as_encoded_bytes().eq_ignore_ascii_case(e))
    })
}

/// Adds the font files of a directory at `depth` to `files`, in the order
/// of the bytes of their names, depth first, without following symbolic
/// links, until there are [`MAX_FILES`].
fn font_files(dir: &Path, depth: usize, files: Vec<PathBuf>) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return files;
    };
    let mut items: Vec<(OsString, PathBuf, FileType)> = read
        .filter_map(|item| {
            let item = item.ok()?;
            Some((item.file_name(), item.path(), item.file_type().ok()?))
        })
        .collect();
    items.sort_by(|a, b| a.0.as_encoded_bytes().cmp(b.0.as_encoded_bytes()));
    items
        .into_iter()
        .fold(files, |mut files, (name, path, kind)| {
            if files.len() >= MAX_FILES || kind.is_symlink() {
                files
            } else if kind.is_dir() && depth < MAX_DEPTH {
                font_files(&path, depth + 1, files)
            } else {
                if kind.is_file() && is_font_file(&name) {
                    files.push(path);
                }
                files
            }
        })
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// The bytes of a file at an offset, if the file has them.
fn read_at(file: &File, size: u64, offset: u64, length: usize) -> Option<Vec<u8>> {
    if offset.checked_add(u64::try_from(length).ok()?)? > size {
        return None;
    }
    let mut buffer = vec![0; length];
    let mut reader = file;
    reader.seek(SeekFrom::Start(offset)).ok()?;
    reader.read_exact(&mut buffer).ok()?;
    Some(buffer)
}

/// The fonts of a file; none if it cannot be read or is larger than
/// [`MAX_BYTES`].
fn read_file(path: &Path) -> Vec<Entry> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let size = match file.metadata() {
        Ok(metadata) if metadata.is_file() && metadata.len() <= MAX_BYTES => metadata.len(),
        _ => return Vec::new(),
    };
    let read = |offset: u64, length: usize| read_at(&file, size, offset, length);
    let Some(header) = read(0, 12) else {
        return Vec::new();
    };
    let directories: Vec<u64> = if header.starts_with(b"ttcf") {
        let count = u32_at(&header, 8).map_or(0, |count| count as usize);
        if count == 0 || count as u64 > size.saturating_sub(12) / 4 {
            return Vec::new();
        }
        read(12, 4 * count)
            .map(|offsets| {
                offsets
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&offset| u64::from(u32::from_be_bytes(offset)))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        vec![0]
    };
    directories
        .iter()
        .enumerate()
        .filter_map(|(index, &directory)| read_entry(&read, path, index, directory))
        .collect()
}

/// The entry of the font whose table directory is at `directory`.
fn read_entry(
    read: &dyn Fn(u64, usize) -> Option<Vec<u8>>,
    path: &Path,
    index: usize,
    directory: u64,
) -> Option<Entry> {
    let header = read(directory, 12)?;
    if !matches!(&header[..4], [0, 1, 0, 0] | b"true" | b"OTTO") {
        return None;
    }
    let count = usize::from(u16_at(&header, 4)?);
    let records = read(directory + 12, 16 * count)?;
    let tables: Vec<([u8; 4], u64, u64)> = records
        .as_chunks::<16>()
        .0
        .iter()
        .map(|record| {
            let field = |at| {
                u64::from(u32::from_be_bytes([
                    record[at],
                    record[at + 1],
                    record[at + 2],
                    record[at + 3],
                ]))
            };
            (
                [record[0], record[1], record[2], record[3]],
                field(8),
                field(12),
            )
        })
        .collect();
    let extent = tables
        .iter()
        .map(|&(_, offset, length)| offset + length)
        .chain([directory + 12 + 16 * count as u64])
        .max()?;
    // The first `limit` bytes of a table.
    let table = |tag: &[u8; 4], limit: u64| {
        tables
            .iter()
            .find(|(t, _, _)| t == tag)
            .and_then(|&(_, offset, length)| read(offset, usize::try_from(length.min(limit)).ok()?))
    };
    let name = table(b"name", u64::MAX).unwrap_or_default();
    let os2 = table(b"OS/2", 64).unwrap_or_default();
    let post = table(b"post", 16).unwrap_or_default();
    let ranges = table(b"cmap", u64::MAX)
        .and_then(|cmap| UnicodeMap::read_system(&cmap).map(|map| map.ranges()))
        .unwrap_or_default();
    Some(Entry {
        path: path.to_path_buf(),
        index,
        directory: usize::try_from(directory).ok()?,
        extent,
        postscript: name_of(&name, 6).unwrap_or_default(),
        family: name_of(&name, 16)
            .or_else(|| name_of(&name, 1))
            .unwrap_or_default(),
        weight: u16_at(&os2, 4).unwrap_or(400),
        italic: u16_at(&os2, 62).is_some_and(|selection| selection & 1 != 0),
        fixed: u32_at(&post, 12).is_some_and(|fixed| fixed != 0),
        ranges,
    })
}

/// The characters 0x80 to 0xFF of Mac OS Roman.
const MAC_ROMAN_HIGH: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

/// A name of the `name` table in UTF-8: from the first record of
/// `(3, 1, 0x409)`, `(3, 10, 0x409)` and `(1, 0, 0)` that has it, in
/// UTF-16BE or Mac OS Roman.
fn name_of(table: &[u8], id: u16) -> Option<Vec<u8>> {
    let count = usize::from(u16_at(table, 2)?);
    let strings = usize::from(u16_at(table, 4)?);
    let records: Vec<[u16; 6]> = (0..count)
        .map_while(|k| {
            let record = table.get(6 + 12 * k..6 + 12 * (k + 1))?;
            Some(std::array::from_fn(|i| {
                u16::from_be_bytes([record[2 * i], record[2 * i + 1]])
            }))
        })
        .collect();
    let [platform, _, _, _, length, offset] = [(3, 1, 0x409), (3, 10, 0x409), (1, 0, 0)]
        .iter()
        .find_map(|&(platform, encoding, language)| {
            records
                .iter()
                .find(|r| r[..4] == [platform, encoding, language, id])
        })
        .copied()?;
    let bytes = table
        .get(strings + usize::from(offset)..)?
        .get(..usize::from(length))?;
    let text: String = if platform == 3 {
        char::decode_utf16(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| u16::from_be_bytes(pair)),
        )
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
    } else {
        bytes
            .iter()
            .map(|&b| match b {
                0..0x80 => char::from(b),
                _ => MAC_ROMAN_HIGH
                    .chars()
                    .nth(usize::from(b - 0x80))
                    .unwrap_or(char::REPLACEMENT_CHARACTER),
            })
            .collect()
    };
    Some(text.into_bytes())
}

/// The bytes that are not printable ASCII, and `#`, as `#xx`.
fn escaped(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| {
            if (0x21..=0x7e).contains(&b) && b != b'#' {
                char::from(b).to_string()
            } else {
                format!("#{b:02X}")
            }
        })
        .collect()
}

/// A system font that was read: its bytes, kept for the process, its
/// outlines, and its face if it has a Unicode `cmap`.
pub(crate) struct SystemFont {
    data: &'static [u8],
    directory: usize,
    outlines: Outlines,
    face: Option<Face>,
    /// `<path>#<number>`, escaped.
    label: String,
    /// The key of its outlines in the cache of a document.
    pub key: &'static str,
}

impl SystemFont {
    /// Reads the font of an entry, once per process.
    pub(crate) fn load(entry: &Entry) -> Result<&'static SystemFont> {
        type Cell = Arc<OnceLock<Result<&'static SystemFont>>>;
        static LOADED: Mutex<BTreeMap<(PathBuf, usize), Cell>> = Mutex::new(BTreeMap::new());
        let cell = LOADED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry((entry.path.clone(), entry.index))
            .or_default()
            .clone();
        cell.get_or_init(|| Self::read(entry).map(|font| &*Box::leak(Box::new(font))))
            .clone()
    }

    fn read(entry: &Entry) -> Result<SystemFont> {
        let unreadable = || Error::new(format!("cannot read {}", entry.path.display()));
        let file = File::open(&entry.path).map_err(|_| unreadable())?;
        let size = file.metadata().map_err(|_| unreadable())?.len();
        if size > MAX_BYTES {
            return Err(unreadable());
        }
        let length = usize::try_from(entry.extent).map_err(|_| unreadable())?;
        let data: &'static [u8] = read_at(&file, size, 0, length)
            .ok_or_else(unreadable)?
            .leak();
        let outlines = outlines_of(data, entry.directory)?;
        let face = Face::system(data, entry.directory, outlines.clone()).ok();
        let label = format!("{}#{}", escaped(path_bytes(&entry.path)), entry.index);
        Ok(SystemFont {
            data,
            directory: entry.directory,
            outlines,
            face,
            key: String::leak(format!("system font {label}")),
            label,
        })
    }

    /// The tables of the font.
    pub(crate) fn tables(&self) -> Result<Tables<'static>> {
        Tables::read_any(self.data, self.directory)
    }

    pub(crate) fn outlines(&self) -> &Outlines {
        &self.outlines
    }

    /// The face, if the font has a Unicode `cmap`.
    pub(crate) fn face(&self) -> Option<&Face> {
        self.face.as_ref()
    }

    /// The warning that the font substitutes `BaseFont`.
    pub(crate) fn warning(&self, base_font: &[u8]) -> String {
        format!("{SUBSTITUTED}{} for {}", self.label, escaped(base_font))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_roman_has_128_characters() {
        assert_eq!(MAC_ROMAN_HIGH.chars().count(), 128);
    }

    #[test]
    fn adr0080_names_are_the_same_without_spaces_and_case() {
        assert!(same_name(b"Zapf Dingbats", b"ZapfDingbats"));
        assert!(same_name(b" zapf  DINGBATS ", b"ZapfDingbats"));
        assert!(same_name(b"", b"  "));
        assert!(!same_name(b"Zapf-Dingbats", b"ZapfDingbats"));
        assert!(!same_name(b"Zapf\tDingbats", b"ZapfDingbats"));
        assert!(!same_name(b"Zapf\xc2\xa0Dingbats", b"ZapfDingbats"));
        assert!(!same_name(b"ZapfDingbat", b"ZapfDingbats"));
    }

    #[test]
    fn a_name_is_escaped() {
        assert_eq!(escaped(b"a b#c\xe9"), "a#20b#23c#E9");
    }

    #[test]
    fn the_lists_of_directories_skip_the_empty_ones() {
        assert_eq!(split(&OsString::from("")), Vec::<PathBuf>::new());
        assert_eq!(
            split(&OsString::from("/a::/b")),
            vec![PathBuf::from("/a"), PathBuf::from("/b")]
        );
    }
}
