//! The normalization of the text before it is shaped, as HarfBuzz does
//! it (`hb-ot-shape-normalize`): canonical decomposition and composition
//! of U+0600 to U+09FF, and the reordering of marks by their combining
//! classes (docs/adr/0077).

use super::layout::{Face, Info};
use super::{Gc, combining_class, ucd};

/// How a script normalizes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// Arabic: a character that the font has is kept as it is.
    Composed,
    /// Indic: every character is decomposed, then composed again; a split
    /// matra stays decomposed.
    Indic,
}

/// The two parts of a canonical decomposition.
fn decomposition(c: u32) -> Option<(u32, u32)> {
    ucd::DECOMPOSITIONS
        .binary_search_by_key(&c, |&(ab, _, _, _)| ab)
        .ok()
        .map(|k| (ucd::DECOMPOSITIONS[k].1, ucd::DECOMPOSITIONS[k].2))
}

/// The canonical composition of two characters.
fn composition(a: u32, b: u32) -> Option<u32> {
    ucd::DECOMPOSITIONS
        .iter()
        .find(|&&(_, x, y, excluded)| x == a && y == b && !excluded)
        .map(|&(ab, _, _, _)| ab)
}

fn decompose_indic(c: u32) -> Option<(u32, u32)> {
    match c {
        0x0931 | 0x09DC | 0x09DD => None,
        _ => decomposition(c),
    }
}

fn compose_indic(a: u32, b: u32) -> Option<u32> {
    if super::general(a) == Gc::Mark {
        return None;
    }
    if (a, b) == (0x09AF, 0x09BC) {
        return Some(0x09DF);
    }
    composition(a, b)
}

/// The combining class as HarfBuzz modifies it: shadda before the other
/// harakat.
pub(super) fn modified_class(c: u32) -> u8 {
    match combining_class(c) {
        27..=32 => combining_class(c) + 1,
        33 => 27,
        other => other,
    }
}

/// Decomposes `c` into the characters that the font has, if it can.
fn decompose(face: &Face, mode: Mode, c: u32, out: &mut Vec<u32>) -> bool {
    let parts = match mode {
        Mode::Indic => decompose_indic(c),
        Mode::Composed => decomposition(c),
    };
    let Some((a, b)) = parts else {
        return false;
    };
    if !face.has_glyph(b) {
        return false;
    }
    let mark = out.len();
    if decompose(face, mode, a, out) {
        out.push(b);
        return true;
    }
    out.truncate(mark);
    if face.has_glyph(a) {
        out.push(a);
        out.push(b);
        return true;
    }
    false
}

/// The modifier combining marks of Arabic, which HarfBuzz moves to the
/// start of the marks of their class.
const MODIFIER_MARKS: [u32; 14] = [
    0x0654, 0x0655, 0x0658, 0x06DC, 0x06E3, 0x06E7, 0x06E8, 0x08CA, 0x08CB, 0x08CD, 0x08CE, 0x08CF,
    0x08D3, 0x08F3,
];

/// Moves the modifier combining marks of classes 220 and 230 to the start
/// of a run of marks.
fn reorder_arabic(run: &mut [Info]) {
    let mut start = 0;
    let mut i = 0;
    for class in [220u8, 230] {
        while i < run.len() && run[i].ccc < class {
            i += 1;
        }
        if i == run.len() {
            break;
        }
        if run[i].ccc > class {
            continue;
        }
        let mut j = i;
        while j < run.len() && run[j].ccc == class && MODIFIER_MARKS.contains(&run[j].c) {
            j += 1;
        }
        if i == j {
            continue;
        }
        run[start..j].rotate_left(i - start);
        let new_start = start + j - i;
        let new_class = if class == 220 { 22 } else { 26 };
        run[start..new_start]
            .iter_mut()
            .for_each(|info| info.ccc = new_class);
        start = new_start;
        i = j;
    }
}

/// The glyphs of a text after its normalization, with their characters,
/// the glyph of each, and their combining classes. `original` tells
/// whether each character of the text comes from the PDF.
pub(super) fn normalize(face: &Face, text: &[u32], original: &[bool], mode: Mode) -> Vec<Info> {
    let decomposed: Vec<Info> = text
        .iter()
        .zip(original)
        .flat_map(|(&c, &o)| {
            let mut parts = Vec::new();
            let keep = mode == Mode::Composed && face.has_glyph(c);
            if keep || !decompose(face, mode, c, &mut parts) {
                parts = vec![c];
            }
            parts.into_iter().map(move |part| Info::new(part, o))
        })
        .map(|mut info| {
            info.ccc = modified_class(info.c);
            info
        })
        .collect();
    let all_simple = decomposed.iter().all(|info| info.gc != Gc::Mark);
    let mut buffer = decomposed;
    // Reorder the runs of marks by their combining classes.
    let mut i = 0;
    while i < buffer.len() {
        if buffer[i].ccc == 0 {
            i += 1;
            continue;
        }
        let end = (i + 1..buffer.len())
            .find(|&e| buffer[e].ccc == 0)
            .unwrap_or(buffer.len());
        if end - i <= 32 {
            buffer[i..end].sort_by_key(|info| info.ccc);
            if mode == Mode::Composed {
                reorder_arabic(&mut buffer[i..end]);
            }
        }
        i = end;
    }
    // Compose a mark with the starter before it.
    if !all_simple {
        let mut out: Vec<Info> = Vec::with_capacity(buffer.len());
        let mut starter: Option<usize> = None;
        for info in buffer {
            if info.gc == Gc::Mark
                && let Some(s) = starter
            {
                let last = out.len() - 1;
                let unblocked = s == last || out[last].ccc < info.ccc;
                let composed = match mode {
                    Mode::Indic => compose_indic(out[s].c, info.c),
                    Mode::Composed => composition(out[s].c, info.c),
                }
                .filter(|&ab| face.has_glyph(ab));
                if unblocked && let Some(ab) = composed {
                    let original = out[s].original || info.original;
                    out[s] = Info {
                        ccc: modified_class(ab),
                        original,
                        ..Info::new(ab, original)
                    };
                    continue;
                }
                if s < last && out[last].ccc > info.ccc {
                    starter = None;
                }
            }
            let class = info.ccc;
            out.push(info);
            if class == 0 {
                starter = Some(out.len() - 1);
            }
        }
        buffer = out;
    }
    buffer
        .into_iter()
        .map(|mut info| {
            info.gid = face.glyph(info.c);
            info.props = face.glyph_props(info.gid);
            info
        })
        .collect()
}
