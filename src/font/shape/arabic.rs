//! The shaping of Arabic (docs/adr/0077): the joining of the characters
//! by `ArabicShaping.txt`, as HarfBuzz runs it (`hb-ot-shaper-arabic`),
//! with the joining of the glyphs around as its context, and the
//! features of `arab`.

use super::layout::{Apply, Face, Feature, Pos, Table, place};
use super::normalize::{Mode, normalize};
use super::{Context, Joining, Shaped, joining};
use crate::error::Result;

/// The forms of the joining.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    None,
    Isol,
    Fina,
    Medi,
    Init,
}

/// The column of the state table of a joining type; `T` is skipped.
fn column(j: Joining) -> Option<usize> {
    match j {
        Joining::U => Some(0),
        Joining::L => Some(1),
        Joining::R => Some(2),
        Joining::D | Joining::C => Some(3),
        Joining::T => None,
    }
}

/// HarfBuzz's state table, without the columns of Syriac: the form of the
/// glyph before, the form of this one, and the next state.
const STATES: [[(Form, Form, usize); 4]; 4] = {
    use Form::{Fina, Init, Isol, Medi, None as No};
    [
        [(No, No, 0), (No, Isol, 2), (No, Isol, 1), (No, Isol, 2)],
        [(No, No, 0), (No, Isol, 2), (No, Isol, 1), (No, Isol, 2)],
        [(No, No, 0), (No, Isol, 2), (Init, Fina, 1), (Init, Fina, 3)],
        [(No, No, 0), (No, Isol, 2), (Medi, Fina, 1), (Medi, Fina, 3)],
    ]
};

/// The form of each character, a dual-joining character before or after
/// standing for a glyph it joins.
fn forms(text: &[u32], context: Context) -> Vec<Form> {
    let mut out = vec![Form::None; text.len()];
    let mut state = if context.join_before {
        STATES[0][3].2
    } else {
        0
    };
    let mut prev: Option<usize> = None;
    for (i, &c) in text.iter().enumerate() {
        let Some(col) = column(joining(c)) else {
            continue;
        };
        let (prev_form, form, next) = STATES[state][col];
        if prev_form != Form::None
            && let Some(p) = prev
        {
            out[p] = prev_form;
        }
        out[i] = form;
        prev = Some(i);
        state = next;
    }
    if context.join_after {
        let (prev_form, _, _) = STATES[state][3];
        if prev_form != Form::None
            && let Some(p) = prev
        {
            out[p] = prev_form;
        }
    }
    out
}

const SCRIPTS: [&[u8; 4]; 2] = [b"arab", b"DFLT"];

const ISOL: u32 = 2;
const FINA: u32 = 3;
const MEDI: u32 = 4;
const INIT: u32 = 5;

/// The glyphs of a text of Arabic presentation forms: those of `cmap`
/// (docs/adr/0077), right to left.
pub(super) fn presentation(face: &Face, text: &[u32]) -> Vec<Shaped> {
    let advances: Vec<i32> = text.iter().map(|&c| face.advance(face.glyph(c))).collect();
    let total: i32 = advances.iter().sum();
    let mut pen = 0;
    text.iter()
        .zip(advances)
        .map(|(&c, advance)| {
            pen += advance;
            Shaped {
                gid: face.glyph(c),
                x: total - pen,
                y: 0,
                original: true,
            }
        })
        .collect()
}

pub(super) fn shape(
    face: &Face,
    text: &[u32],
    _added: (usize, usize),
    context: Context,
    budget: &mut usize,
) -> Result<Vec<Shaped>> {
    let original = vec![true; text.len()];
    let mut buffer = normalize(face, text, &original, Mode::Composed);
    let chars: Vec<u32> = buffer.iter().map(|info| info.c).collect();
    let global = [0, 6, 9, 11, 12].iter().fold(0u32, |m, &bit| m | 1 << bit);
    buffer
        .iter_mut()
        .zip(forms(&chars, context))
        .for_each(|(info, form)| {
            info.mask = global
                | match form {
                    Form::None => 0,
                    Form::Isol => 1 << ISOL,
                    Form::Fina => 1 << FINA,
                    Form::Medi => 1 << MEDI,
                    Form::Init => 1 << INIT,
                };
        });
    // Each feature is a stage of its own, in this order.
    let stages = [
        Feature::new(b"ccmp", 0).manual_zwj(),
        Feature::new(b"isol", ISOL),
        Feature::new(b"fina", FINA),
        Feature::new(b"medi", MEDI),
        Feature::new(b"init", INIT),
        Feature::new(b"rlig", 6).manual_zwj(),
        Feature::new(b"liga", 9),
    ];
    {
        let mut apply = Apply::new(face, Table::Gsub, &mut buffer, budget, super::MAX_BUFFER);
        for feature in stages {
            apply.apply_stage(&face.stage(Table::Gsub, &SCRIPTS, &[feature]))?;
        }
    }
    let positions: Vec<Pos> = {
        let mut gpos = Apply::new(face, Table::Gpos, &mut buffer, budget, super::MAX_BUFFER);
        let features = [Feature::new(b"mark", 11), Feature::new(b"mkmk", 12)];
        gpos.apply_stage(&face.stage(Table::Gpos, &SCRIPTS, &features))?;
        gpos.positions
    };
    Ok(place(face, buffer, positions, true, true))
}
