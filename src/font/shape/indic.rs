//! The shaping of Devanagari and Bengali with the `dev2` and `bng2`
//! features (docs/adr/0077), after the Microsoft documents of the scripts
//! as HarfBuzz reads them (`hb-ot-shaper-indic`): the syllables, the base
//! consonant, the reph and the pre-base matras, and the features in
//! their order.

use super::layout::{Apply, Face, Feature, Info, Table};
use super::normalize::{Mode, normalize};
use super::{Context, Gc, Ipc, Isc, Script, Shaped, indic};
use crate::error::Result;

// The categories of HarfBuzz.
const X: u8 = 0;
const C: u8 = 1;
const V: u8 = 2;
const N: u8 = 3;
const H: u8 = 4;
const ZWNJ: u8 = 5;
const ZWJ: u8 = 6;
const M: u8 = 7;
const SM: u8 = 8;
const A: u8 = 9;
const PLACEHOLDER: u8 = 10;
const DOTTEDCIRCLE: u8 = 11;
const RS: u8 = 12;
const MPST: u8 = 13;
const REPHA: u8 = 14;
const RA: u8 = 15;
const CM: u8 = 16;
const SYMBOL: u8 = 17;
const CS: u8 = 18;

// The positions of HarfBuzz.
const RA_TO_BECOME_REPH: u8 = 1;
const PRE_M: u8 = 2;
const PRE_C: u8 = 3;
const BASE_C: u8 = 4;
const AFTER_MAIN: u8 = 5;
const ABOVE_C: u8 = 6;
const BELOW_C: u8 = 8;
const AFTER_SUB: u8 = 9;
const POST_C: u8 = 11;
const AFTER_POST: u8 = 12;
const FINAL_C: u8 = 13;
const SMVD: u8 = 14;
const END: u8 = 15;

const fn flag(cat: u8) -> u32 {
    1 << cat
}

const CONSONANTS: u32 =
    flag(C) | flag(CS) | flag(RA) | flag(CM) | flag(V) | flag(PLACEHOLDER) | flag(DOTTEDCIRCLE);
const JOINERS: u32 = flag(ZWJ) | flag(ZWNJ);

/// The category and position of a character.
fn properties(c: u32) -> (u8, u8) {
    let (cat, side) = match c {
        0x0953 | 0x0954 => (SM, END),
        0x09FC => (PLACEHOLDER, END),
        0x00A0 | 0x00D7 | 0x2010..=0x2015 | 0x2022 | 0x25FB..=0x25FE => (PLACEHOLDER, END),
        0x25CC => (DOTTEDCIRCLE, END),
        0x200C => (ZWNJ, END),
        0x200D => (ZWJ, END),
        _ => match indic(c) {
            Some((isc, ipc)) => {
                let cat = match isc {
                    Isc::Other => X,
                    Isc::Avagraha => SYMBOL,
                    Isc::Bindu | Isc::SyllableModifier | Isc::Visarga => SM,
                    Isc::CantillationMark => A,
                    Isc::Consonant | Isc::ConsonantDead => C,
                    Isc::ConsonantPlaceholder | Isc::Number => PLACEHOLDER,
                    Isc::Nukta => N,
                    Isc::Virama => H,
                    Isc::VowelDependent => M,
                    Isc::VowelIndependent => V,
                };
                let side = match ipc {
                    Ipc::NA => END,
                    Ipc::Left => PRE_C,
                    Ipc::Top => ABOVE_C,
                    Ipc::Bottom => BELOW_C,
                    Ipc::Right | Ipc::LeftAndRight => POST_C,
                };
                (cat, side)
            }
            None => (X, END),
        },
    };
    if flag(cat) & CONSONANTS != 0 {
        let cat = if matches!(c, 0x0930 | 0x09B0 | 0x09F0) {
            RA
        } else {
            cat
        };
        (cat, BASE_C)
    } else if cat == M {
        let bengali = (0x0980..=0x09FF).contains(&c);
        let pos = match side {
            PRE_C => PRE_M,
            POST_C if bengali => AFTER_POST,
            POST_C | ABOVE_C | BELOW_C => AFTER_SUB,
            other => other,
        };
        (cat, pos)
    } else if matches!(cat, SM | A | SYMBOL) {
        (cat, SMVD)
    } else {
        (cat, side)
    }
}

/// A consonant as docs/adr/0077 counts one: `Consonant`,
/// `Consonant_Dead` or `Consonant_Placeholder`.
fn is_consonant_char(c: u32) -> bool {
    matches!(
        c,
        0x002D | 0x00A0 | 0x00D7 | 0x2010..=0x2014 | 0x25CC | 0x1CFA
    ) || matches!(
        indic(c),
        Some((
            Isc::Consonant | Isc::ConsonantDead | Isc::ConsonantPlaceholder,
            _
        ))
    )
}

/// A dependent sign as docs/adr/0077 counts one.
fn is_dependent_char(c: u32) -> bool {
    matches!(
        indic(c),
        Some((
            Isc::VowelDependent
                | Isc::Virama
                | Isc::Nukta
                | Isc::Bindu
                | Isc::Visarga
                | Isc::SyllableModifier
                | Isc::CantillationMark,
            _
        ))
    )
}

fn is_virama_char(c: u32) -> bool {
    matches!(indic(c), Some((Isc::Virama, _)))
}

/// The text of a glyph with what its neighbours add (docs/adr/0077).
pub(super) fn complete(
    text: &[u32],
    before: Option<&[u32]>,
    after: Option<&[u32]>,
) -> (Vec<u32>, usize, bool) {
    let after_consonant = after
        .and_then(|t| t.first())
        .is_some_and(|&c| is_consonant_char(c));
    let before_ends = before
        .and_then(|t| t.last())
        .is_some_and(|&c| is_consonant_char(c) || is_dependent_char(c));
    if let [ra, virama] = text
        && matches!(ra, 0x0930 | 0x09B0 | 0x09F0)
        && is_virama_char(*virama)
        && before_ends
        && !after_consonant
    {
        return (text.to_vec(), 0, true);
    }
    let mut out = Vec::with_capacity(text.len() + 2);
    let lead = text.first().is_some_and(|&c| is_dependent_char(c));
    if lead {
        out.push(0x25CC);
    }
    out.extend_from_slice(text);
    if text.last().is_some_and(|&c| is_virama_char(c)) && after_consonant {
        out.push(0x200D);
    }
    (out, usize::from(lead), false)
}

/// A pattern of the syllable machine over categories.
enum Pat {
    Sym(u32),
    Seq(Vec<Pat>),
    Alt(Vec<Pat>),
    Opt(Box<Pat>),
    Star(Box<Pat>),
}

fn sym(cats: &[u8]) -> Pat {
    Pat::Sym(cats.iter().fold(0, |m, &c| m | flag(c)))
}

fn seq(parts: Vec<Pat>) -> Pat {
    Pat::Seq(parts)
}

fn alt(parts: Vec<Pat>) -> Pat {
    Pat::Alt(parts)
}

fn opt(p: Pat) -> Pat {
    Pat::Opt(Box::new(p))
}

fn star(p: Pat) -> Pat {
    Pat::Star(Box::new(p))
}

/// The ends of the matches of a pattern from each of `from`.
fn ends(p: &Pat, cats: &[u8], from: Vec<usize>) -> Vec<usize> {
    let mut out = match p {
        Pat::Sym(mask) => from
            .into_iter()
            .filter(|&i| cats.get(i).is_some_and(|&c| mask & flag(c) != 0))
            .map(|i| i + 1)
            .collect(),
        Pat::Seq(parts) => parts.iter().fold(from, |at, part| ends(part, cats, at)),
        Pat::Alt(parts) => parts
            .iter()
            .flat_map(|part| ends(part, cats, from.clone()))
            .collect(),
        Pat::Opt(inner) => {
            let mut all = ends(inner, cats, from.clone());
            all.extend(from);
            all
        }
        Pat::Star(inner) => {
            let mut all = from.clone();
            let mut frontier = from;
            while !frontier.is_empty() {
                let next: Vec<usize> = ends(inner, cats, frontier)
                    .into_iter()
                    .filter(|e| !all.contains(e))
                    .collect();
                all.extend(next.iter().copied());
                frontier = next;
            }
            all
        }
    };
    out.sort_unstable();
    out.dedup();
    out
}

/// The patterns of the syllables, in the order of the machine.
fn patterns() -> [Pat; 5] {
    let c = || sym(&[C, RA]);
    let n = || {
        seq(vec![
            opt(seq(vec![opt(sym(&[ZWNJ])), sym(&[RS])])),
            opt(seq(vec![sym(&[N]), opt(sym(&[N]))])),
        ])
    };
    let z = || sym(&[ZWJ, ZWNJ]);
    let reph = || alt(vec![seq(vec![sym(&[RA]), sym(&[H])]), sym(&[REPHA])]);
    let cn = || seq(vec![c(), opt(sym(&[ZWJ])), n()]);
    let matra_group = || {
        seq(vec![
            star(z()),
            alt(vec![sym(&[M]), seq(vec![opt(sym(&[SM])), sym(&[MPST])])]),
            opt(sym(&[N])),
            opt(sym(&[H])),
        ])
    };
    let syllable_tail = || {
        seq(vec![
            opt(seq(vec![
                opt(z()),
                sym(&[SM]),
                opt(sym(&[SM])),
                opt(sym(&[ZWNJ])),
            ])),
            star(sym(&[A])),
        ])
    };
    let halant_group = || {
        seq(vec![
            opt(z()),
            sym(&[H]),
            opt(seq(vec![sym(&[ZWJ]), opt(sym(&[N]))])),
        ])
    };
    let final_halant_group = || alt(vec![halant_group(), seq(vec![sym(&[H]), sym(&[ZWNJ])])]);
    let halant_or_matra_group = || alt(vec![final_halant_group(), star(matra_group())]);
    let complex_tail = || {
        seq(vec![
            star(seq(vec![halant_group(), cn()])),
            opt(sym(&[CM])),
            halant_or_matra_group(),
            syllable_tail(),
        ])
    };
    [
        seq(vec![opt(sym(&[REPHA, CS])), cn(), complex_tail()]),
        seq(vec![
            opt(reph()),
            sym(&[V]),
            n(),
            alt(vec![sym(&[ZWJ]), complex_tail()]),
        ]),
        seq(vec![
            alt(vec![
                seq(vec![opt(sym(&[REPHA, CS])), sym(&[PLACEHOLDER])]),
                seq(vec![opt(reph()), sym(&[DOTTEDCIRCLE])]),
            ]),
            n(),
            complex_tail(),
        ]),
        seq(vec![sym(&[SYMBOL]), opt(sym(&[N])), syllable_tail()]),
        seq(vec![opt(reph()), n(), complex_tail()]),
    ]
}

// The kinds of syllables.
const CONSONANT_SYLLABLE: u8 = 0;
const VOWEL_SYLLABLE: u8 = 1;
const STANDALONE_CLUSTER: u8 = 2;
const BROKEN_CLUSTER: u8 = 4;

/// Numbers the syllables of the buffer: a serial from 1 to 15 above the
/// kind.
fn find_syllables(buffer: &mut [Info]) {
    let cats: Vec<u8> = buffer.iter().map(|info| info.cat).collect();
    let patterns = patterns();
    let mut serial = 1u8;
    let mut p = 0;
    while p < cats.len() {
        let best = patterns
            .iter()
            .enumerate()
            .filter_map(|(kind, pat)| {
                let end = *ends(pat, &cats, vec![p]).last()?;
                (end > p).then_some((end, kind))
            })
            .fold(
                None,
                |best: Option<(usize, usize)>, (end, kind)| match best {
                    Some((e, _)) if e >= end => best,
                    _ => Some((end, kind)),
                },
            );
        let (end, kind) = best.map_or((p + 1, 5), |(end, kind)| (end, kind as u8));
        buffer[p..end]
            .iter_mut()
            .for_each(|info| info.syllable = serial << 4 | kind);
        serial = if serial == 15 { 1 } else { serial + 1 };
        p = end;
    }
}

/// The ranges of the syllables of the buffer.
fn syllables(buffer: &[Info]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, info) in buffer.iter().enumerate() {
        match out.last_mut() {
            Some(last) if buffer[last.0].syllable == info.syllable => last.1 = i + 1,
            _ => out.push((i, i + 1)),
        }
    }
    out
}

/// Whether a glyph is of one of the categories, unless it ligated.
fn is_one_of(info: &Info, cats: u32) -> bool {
    !info.ligated() && cats & flag(info.cat) != 0
}

fn is_consonant(info: &Info) -> bool {
    is_one_of(info, CONSONANTS)
}

fn is_halant(info: &Info) -> bool {
    is_one_of(info, flag(H))
}

fn is_joiner(info: &Info) -> bool {
    is_one_of(info, JOINERS)
}

// The bits of the features.
const LOCL: u32 = 0;
const NUKT: u32 = 2;
const AKHN: u32 = 3;
const RPHF: u32 = 4;
const RKRF: u32 = 5;
const PREF: u32 = 6;
const BLWF: u32 = 7;
const ABVF: u32 = 8;
const HALF: u32 = 9;
const PSTF: u32 = 10;
const VATU: u32 = 11;
const CJCT: u32 = 12;
const INIT: u32 = 13;

/// The basic features, applied one at a time.
const BASIC: [Feature; 11] = [
    Feature::new(b"nukt", NUKT).manual_joiners(),
    Feature::new(b"akhn", AKHN).manual_joiners(),
    Feature::new(b"rphf", RPHF).manual_joiners(),
    Feature::new(b"rkrf", RKRF).manual_joiners(),
    Feature::new(b"pref", PREF).manual_joiners(),
    Feature::new(b"blwf", BLWF).manual_joiners(),
    Feature::new(b"abvf", ABVF).manual_joiners(),
    Feature::new(b"half", HALF).manual_joiners(),
    Feature::new(b"pstf", PSTF).manual_joiners(),
    Feature::new(b"vatu", VATU).manual_joiners(),
    Feature::new(b"cjct", CJCT).manual_joiners(),
];

/// The presentation features, applied together.
const PRESENTATION: [Feature; 8] = [
    Feature::new(b"init", INIT).manual_joiners(),
    Feature::new(b"pres", 14).manual_joiners(),
    Feature::new(b"abvs", 15).manual_joiners(),
    Feature::new(b"blws", 16).manual_joiners(),
    Feature::new(b"psts", 17).manual_joiners(),
    Feature::new(b"haln", 18).manual_joiners(),
    Feature::new(b"rclt", 22),
    Feature::new(b"rlig", 23),
];

const POSITIONING: [Feature; 5] = [
    Feature::new(b"dist", 24),
    Feature::new(b"abvm", 25),
    Feature::new(b"blwm", 26),
    Feature::new(b"mark", 27),
    Feature::new(b"mkmk", 28),
];

/// The features that apply to only the glyphs that the reordering marks.
const LOCAL: u32 =
    1 << RPHF | 1 << PREF | 1 << BLWF | 1 << ABVF | 1 << HALF | 1 << PSTF | 1 << INIT;

/// What the shaping of one script reads of the face.
struct Plan<'f> {
    face: &'f Face,
    scripts: [&'static [u8; 4]; 1],
    bengali: bool,
    virama: u16,
    rphf: Vec<u16>,
    pref: Vec<u16>,
    blwf: Vec<u16>,
    pstf: Vec<u16>,
    vatu: Vec<u16>,
}

impl Plan<'_> {
    fn has(&self, tag: &[u8; 4]) -> bool {
        self.face.has_feature(Table::Gsub, &self.scripts, tag)
    }

    /// The position of a consonant by the forms the font has for it.
    fn consonant_position(&self, consonant: u16) -> u8 {
        let glyphs = [self.virama, consonant, self.virama];
        let would = |lookups: &[u16]| {
            self.face.would_substitute(lookups, &glyphs[..2])
                || self.face.would_substitute(lookups, &glyphs[1..])
        };
        if would(&self.blwf) || would(&self.vatu) {
            BELOW_C
        } else if would(&self.pstf) || would(&self.pref) {
            POST_C
        } else {
            BASE_C
        }
    }
}

pub(super) fn shape(
    face: &Face,
    text: &[u32],
    added: (usize, usize),
    script: Script,
    context: Context,
    budget: &mut usize,
) -> Result<Vec<Shaped>> {
    let bengali = script == Script::Bengali;
    let scripts = [if bengali { b"bng2" } else { b"dev2" }];
    let lookups = |tag: &[u8; 4]| face.feature_lookups(Table::Gsub, &scripts, tag);
    let plan = Plan {
        face,
        scripts,
        bengali,
        virama: face.glyph(if bengali { 0x09CD } else { 0x094D }),
        rphf: lookups(b"rphf"),
        pref: lookups(b"pref"),
        blwf: lookups(b"blwf"),
        pstf: lookups(b"pstf"),
        vatu: lookups(b"vatu"),
    };
    let original: Vec<bool> = (0..text.len())
        .map(|k| k >= added.0 && k + added.1 < text.len())
        .collect();
    let mut buffer = normalize(face, text, &original, Mode::Indic);
    let all = BASIC
        .iter()
        .chain(&PRESENTATION)
        .chain(&POSITIONING)
        .fold(1 << LOCL, |m, f| m | f.mask);
    let global = all & !LOCAL;
    buffer.iter_mut().for_each(|info| {
        (info.cat, info.pos) = properties(info.c);
        info.mask = global;
    });
    find_syllables(&mut buffer);
    {
        let mut apply = Apply::new(face, Table::Gsub, &mut buffer, budget, super::MAX_BUFFER);
        let locl = [Feature::new(b"locl", LOCL).per_syllable()];
        apply.apply_stage(&face.stage(Table::Gsub, &scripts, &locl))?;
        initial_reordering(&plan, &mut *apply.buffer, context);
        for feature in BASIC {
            apply.apply_stage(&face.stage(Table::Gsub, &scripts, &[feature]))?;
        }
        final_reordering(&plan, &mut *apply.buffer, context);
        apply.apply_stage(&face.stage(Table::Gsub, &scripts, &PRESENTATION))?;
    }
    let positions = {
        let mut gpos = Apply::new(face, Table::Gpos, &mut buffer, budget, super::MAX_BUFFER);
        gpos.apply_stage(&face.stage(Table::Gpos, &scripts, &POSITIONING))?;
        gpos.positions
    };
    Ok(super::layout::place(face, buffer, positions, false, false))
}

/// Gives the consonants their positions by the font, inserts a dotted
/// circle into the broken clusters, and reorders each syllable.
fn initial_reordering(plan: &Plan, buffer: &mut Vec<Info>, context: Context) {
    if plan.virama != 0 {
        buffer
            .iter_mut()
            .filter(|info| info.pos == BASE_C)
            .for_each(|info| info.pos = plan.consonant_position(info.gid));
    }
    insert_dotted_circles(plan.face, buffer);
    for (start, end) in syllables(buffer) {
        match buffer[start].syllable & 0x0F {
            CONSONANT_SYLLABLE | VOWEL_SYLLABLE | STANDALONE_CLUSTER | BROKEN_CLUSTER => {
                reorder_syllable(plan, buffer, start, end, context.reph && start == 0);
            }
            _ => {}
        }
    }
}

fn insert_dotted_circles(face: &Face, buffer: &mut Vec<Info>) {
    let glyph = face.glyph(0x25CC);
    if glyph == 0 {
        return;
    }
    let mut last = 0u8;
    let mut i = 0;
    while i < buffer.len() {
        let syllable = buffer[i].syllable;
        if syllable != last && syllable & 0x0F == BROKEN_CLUSTER {
            last = syllable;
            let mut circle = Info::new(0x25CC, true);
            circle.gc = Gc::Other;
            circle.gid = glyph;
            circle.props = face.glyph_props(glyph);
            circle.cat = DOTTEDCIRCLE;
            circle.pos = END;
            circle.mask = buffer[i].mask;
            circle.syllable = syllable;
            while i < buffer.len() && buffer[i].syllable == last && buffer[i].cat == REPHA {
                i += 1;
            }
            buffer.insert(i, circle);
        }
        i += 1;
    }
}

fn reorder_syllable(plan: &Plan, buffer: &mut [Info], start: usize, end: usize, forced_reph: bool) {
    let has_rphf = plan.has(b"rphf");
    let mut base = end;
    let mut has_reph = false;
    let mut limit = start;
    if has_rphf
        && start + 3 <= end
        && !is_joiner(&buffer[start + 2])
        && plan
            .face
            .would_substitute(&plan.rphf, &[buffer[start].gid, buffer[start + 1].gid])
    {
        limit += 2;
        while limit < end && is_joiner(&buffer[limit]) {
            limit += 1;
        }
        base = start;
        has_reph = true;
    }
    let forced =
        forced_reph && end - start == 2 && buffer[start].cat == RA && buffer[start + 1].cat == H;
    if forced {
        has_reph = true;
        base = end;
    } else {
        // From the end, the first consonant without a below-base or
        // post-base form is the base.
        let mut i = end;
        let mut seen_below = false;
        loop {
            i -= 1;
            if is_consonant(&buffer[i]) {
                if buffer[i].pos != BELOW_C && (buffer[i].pos != POST_C || seen_below) {
                    base = i;
                    break;
                }
                if buffer[i].pos == BELOW_C {
                    seen_below = true;
                }
                base = i;
            } else if start < i && buffer[i].cat == ZWJ && buffer[i - 1].cat == H {
                break;
            }
            if i <= limit {
                break;
            }
        }
        if has_reph && base == start && limit - base <= 2 {
            has_reph = false;
        }
    }

    for info in &mut buffer[start..base] {
        info.pos = info.pos.min(PRE_C);
    }
    if base < end {
        buffer[base].pos = BASE_C;
    }
    // A consonant after a matra is final (Sinhala only, kept for the
    // sort).
    if let Some(m) = (base + 1..end).find(|&i| buffer[i].cat == M)
        && let Some(j) = (m + 1..end).find(|&j| is_consonant(&buffer[j]))
    {
        buffer[j].pos = FINAL_C;
    }
    if has_reph {
        buffer[start].pos = RA_TO_BECOME_REPH;
    }
    // Marks move with the glyph before them.
    let mut last_pos = 0u8;
    for i in start..end {
        let cat = buffer[i].cat;
        if flag(cat) & (JOINERS | flag(N) | flag(RS) | flag(CM) | flag(H)) != 0 {
            buffer[i].pos = last_pos;
            if cat == H
                && buffer[i].pos == PRE_M
                && let Some(j) = (start + 1..=i).rev().find(|&j| buffer[j - 1].pos != PRE_M)
            {
                buffer[i].pos = buffer[j - 1].pos;
            }
        } else if buffer[i].pos != SMVD {
            if cat == MPST && i > start && buffer[i - 1].cat == SM {
                buffer[i - 1].pos = buffer[i].pos;
            }
            last_pos = buffer[i].pos;
        }
    }
    // A post-base consonant owns what is before it since the last
    // consonant or matra.
    let mut last = base;
    for i in base + 1..end {
        if is_consonant(&buffer[i]) {
            for j in last + 1..i {
                if buffer[j].pos < SMVD {
                    buffer[j].pos = buffer[i].pos;
                }
            }
            last = i;
        } else if flag(buffer[i].cat) & (flag(M) | flag(MPST)) != 0 {
            last = i;
        }
    }
    buffer[start..end].sort_by_key(|info| info.pos);
    // Find the base again; reverse a run of left matras.
    let base = (start..end)
        .find(|&i| buffer[i].pos == BASE_C)
        .unwrap_or(end);
    let pre: Vec<usize> = (start..base).filter(|&i| buffer[i].pos == PRE_M).collect();
    let left = pre.first().zip(pre.last()).map(|(&f, &l)| (f, l));
    if let Some((first, last)) = left
        && first < last
    {
        buffer[first..=last].reverse();
        let mut i = first;
        for j in first..=last {
            if flag(buffer[j].cat) & (flag(M) | flag(MPST)) != 0 {
                buffer[i..=j].reverse();
                i = j + 1;
            }
        }
    }

    // The masks.
    let mut i = start;
    while i < end && buffer[i].pos == RA_TO_BECOME_REPH {
        buffer[i].mask |= 1 << RPHF;
        i += 1;
    }
    for info in &mut buffer[start..base] {
        info.mask |= 1 << HALF | 1 << BLWF;
    }
    for info in buffer.iter_mut().take(end).skip(base + 1) {
        info.mask |= 1 << BLWF | 1 << ABVF | 1 << PSTF;
    }
    // A ZWNJ keeps the half form off the consonant before it.
    for i in start + 1..end {
        if is_joiner(&buffer[i]) {
            let non_joiner = buffer[i].cat == ZWNJ;
            let mut j = i;
            loop {
                j -= 1;
                if non_joiner {
                    buffer[j].mask &= !(1 << HALF);
                }
                if j <= start || is_consonant(&buffer[j]) {
                    break;
                }
            }
        }
    }
}

fn final_reordering(plan: &Plan, buffer: &mut [Info], context: Context) {
    if plan.virama != 0 {
        buffer
            .iter_mut()
            .filter(|info| info.gid == plan.virama && info.ligated() && info.multiplied())
            .for_each(|info| {
                info.cat = H;
                info.flags &= !(super::layout::LIGATED | super::layout::MULTIPLIED);
            });
    }
    for (start, end) in syllables(buffer) {
        reorder_final(plan, buffer, start, end, context);
    }
}

fn reorder_final(plan: &Plan, buffer: &mut [Info], start: usize, end: usize, context: Context) {
    let mut base = start;
    while base < end {
        if buffer[base].pos >= BASE_C {
            if start < base && buffer[base].pos > BASE_C {
                base -= 1;
            }
            break;
        }
        base += 1;
    }
    if base == end && start < base && is_one_of(&buffer[base - 1], flag(ZWJ)) {
        base -= 1;
    }
    if base < end {
        while start < base && is_one_of(&buffer[base], flag(N) | flag(H)) {
            base -= 1;
        }
    }

    // Pre-base matras move after the last standalone halant before the
    // base.
    if start + 1 < end && start < base {
        let mut new_pos = if base == end { base - 2 } else { base - 1 };
        loop {
            while new_pos > start && !is_one_of(&buffer[new_pos], flag(M) | flag(MPST) | flag(H)) {
                new_pos -= 1;
            }
            if is_halant(&buffer[new_pos]) && buffer[new_pos].pos != PRE_M {
                if new_pos + 1 < end && buffer[new_pos + 1].cat == ZWJ && new_pos > start {
                    new_pos -= 1;
                    continue;
                }
            } else {
                new_pos = start;
            }
            break;
        }
        if start < new_pos && buffer[new_pos].pos != PRE_M {
            let mut i = new_pos;
            while i > start {
                if buffer[i - 1].pos == PRE_M {
                    let old = i - 1;
                    if old < base && base <= new_pos {
                        base -= 1;
                    }
                    buffer[old..=new_pos].rotate_left(1);
                    new_pos -= 1;
                }
                i -= 1;
            }
        }
    }

    // The reph.
    if start + 1 < end
        && buffer[start].pos == RA_TO_BECOME_REPH
        && ((buffer[start].cat == REPHA) ^ (buffer[start].ligated() && !buffer[start].multiplied()))
    {
        let after_sub = plan.bengali;
        let halant_target = || {
            let mut p = start + 1;
            while p < base && !is_halant(&buffer[p]) {
                p += 1;
            }
            (p < base && is_halant(&buffer[p])).then(|| {
                if p + 1 < base && is_joiner(&buffer[p + 1]) {
                    p + 1
                } else {
                    p
                }
            })
        };
        let target = halant_target()
            .or_else(|| {
                if after_sub {
                    let mut p = base;
                    while p + 1 < end && !matches!(buffer[p + 1].pos, POST_C | AFTER_POST | SMVD) {
                        p += 1;
                    }
                    (p < end).then_some(p)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                let mut p = end - 1;
                while p > start && buffer[p].pos == SMVD {
                    p -= 1;
                }
                if is_halant(&buffer[p]) {
                    let mut i = base + 1;
                    while i < p {
                        if is_one_of(&buffer[i], flag(M) | flag(MPST)) {
                            p -= 1;
                        }
                        i += 1;
                    }
                }
                p
            });
        buffer[start..=target].rotate_left(1);
        if start < base && base <= target {
            base -= 1;
        }
    }
    let _ = base;

    // `init` on a left matra at the start of a word.
    if buffer[start].pos == PRE_M {
        let word_start = if start == 0 {
            !context.after_same_script
        } else {
            buffer[start - 1].gc == Gc::Other
        };
        if word_start {
            buffer[start].mask |= 1 << INIT;
        }
    }
}

const _: [u8; 3] = [AFTER_MAIN, AFTER_SUB, X];
