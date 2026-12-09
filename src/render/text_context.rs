//! The neighbours of the glyphs of a text object that are drawn by
//! Unicode (docs/adr/0077): the glyphs on one baseline in the order of
//! their origins, which glyphs are adjacent, and what each glyph's
//! script and shaping take from its neighbours.

use crate::fixed::{Fixed, div_round, isqrt};
use crate::font::Plan;
use crate::font::shape::{self, Context, Script};

/// The most characters of a text object whose positions are found
/// before it is drawn (docs/adr/0077).
pub(super) const MAX_CHARACTERS: usize = 65_536;

pub(super) fn too_many() -> crate::error::Error {
    crate::error::Error::new("too many characters in a text object")
}

/// A point or a vector of device space in 1/64 pixel.
type Point = (i64, i64);

/// A glyph of a text object as the renderer found it: its origin and the
/// end of its width, and the images of the x and y axes of text space
/// (by the font size), all in device space; and its Unicode string if it
/// is drawn by Unicode.
#[derive(Clone, Debug)]
pub(super) struct Glyph {
    pub origin: Point,
    pub end: Point,
    pub x_axis: Point,
    pub y_axis: Point,
    pub text: Option<Vec<u32>>,
}

/// A coordinate of device space in 1/64 pixel, rounded.
pub(super) fn sixty_fourths(v: Fixed) -> i64 {
    let raw = i128::from(v.raw());
    i64::try_from(div_round(raw, 1 << 26)).unwrap_or(i64::MAX)
}

fn dot(a: Point, b: Point) -> i128 {
    i128::from(a.0) * i128::from(b.0) + i128::from(a.1) * i128::from(b.1)
}

fn length(a: Point) -> i128 {
    isqrt(u128::try_from(dot(a, a)).unwrap_or(0)) as i128
}

/// The component of a point along a direction, rounded to 1/64 pixel.
fn along(p: Point, direction: Point) -> i128 {
    match length(direction) {
        0 => 0,
        n => div_round(dot(p, direction), n),
    }
}

/// What is measured of a glyph for its neighbours.
struct Placed {
    baseline: i128,
    x: i128,
    end: i128,
    size: i128,
}

fn placed(g: &Glyph) -> Placed {
    Placed {
        baseline: along(g.origin, g.y_axis),
        x: along(g.origin, g.x_axis),
        end: along(g.end, g.x_axis),
        size: length(g.y_axis),
    }
}

/// The joining type of the first and of the last character of a text
/// that is not `T`.
fn ends(text: &[u32]) -> (Option<shape::Joining>, Option<shape::Joining>) {
    let mut types = text
        .iter()
        .map(|&c| shape::joining(c))
        .filter(|&j| j != shape::Joining::T);
    let head = types.next();
    let tail = types.next_back().or(head);
    (head, tail)
}

fn joins_after(tail: Option<shape::Joining>) -> bool {
    use shape::Joining::{C, D, L};
    matches!(tail, Some(D | L | C))
}

fn joins_before(head: Option<shape::Joining>) -> bool {
    use shape::Joining::{C, D, R};
    matches!(head, Some(D | R | C))
}

/// Whether two texts join: `before` then `after` in logical order.
fn join(before: &[u32], after: &[u32]) -> bool {
    joins_after(ends(before).1) && joins_before(ends(after).0)
}

/// The plan of each glyph drawn by Unicode, from its neighbours on its
/// baseline; `None` for the other glyphs.
pub(super) fn plans(glyphs: &[Glyph]) -> Vec<Option<Plan>> {
    let measured: Vec<Placed> = glyphs.iter().map(placed).collect();
    let mut order: Vec<usize> = (0..glyphs.len()).collect();
    order.sort_by_key(|&k| (measured[k].baseline, measured[k].x, k));
    let mut out: Vec<Option<Plan>> = vec![None; glyphs.len()];
    for line in order.chunk_by(|&a, &b| measured[a].baseline == measured[b].baseline) {
        plan_line(glyphs, &measured, line, &mut out);
    }
    out
}

fn plan_line(glyphs: &[Glyph], m: &[Placed], line: &[usize], out: &mut [Option<Plan>]) {
    let n = line.len();
    // The gap from the end of a glyph to the origin of the next one.
    let gap = |p: usize| m[line[p + 1]].x - m[line[p]].end;
    // Adjacent left to right, by the size of the later glyph, and right
    // to left, by the size of the later glyph in that order.
    let ltr = |p: usize| 10 * gap(p) <= m[line[p + 1]].size;
    let rtl = |p: usize| 10 * gap(p) <= m[line[p]].size;
    let text = |p: usize| glyphs[line[p]].text.as_deref();
    // The script of each glyph, those of the glyphs before first.
    let intrinsic: Vec<Option<Script>> = (0..n)
        .map(|p| match text(p) {
            Some(t) if shape::needs_context(t) => None,
            Some(t) => Some(shape::text_script(t, None)),
            None => Some(Script::Other),
        })
        .collect();
    let mut scripts: Vec<Script> = Vec::with_capacity(n);
    for p in 0..n {
        let script = intrinsic[p].unwrap_or_else(|| {
            let t = text(p).unwrap_or_default();
            let left = (p > 0 && ltr(p - 1)).then(|| scripts[p - 1]);
            let right = (p + 1 < n && rtl(p)).then(|| intrinsic[p + 1]).flatten();
            let with = |s: Script| shape::text_script(t, Some(s)) == s;
            match (left, right) {
                (Some(l), _) if l != Script::Arabic && with(l) => l,
                (_, Some(Script::Arabic)) if with(Script::Arabic) => Script::Arabic,
                _ => shape::text_script(t, None),
            }
        });
        scripts.push(script);
    }
    for p in 0..n {
        let Some(t) = text(p) else {
            continue;
        };
        let script = scripts[p];
        let same = |q: usize| scripts[q] == script;
        let plan = match script {
            Script::Arabic => {
                // In logical order, the glyph before is on the right.
                let before = (p + 1 < n && rtl(p) && same(p + 1))
                    .then(|| text(p + 1))
                    .flatten();
                let after = (p > 0 && rtl(p - 1) && same(p - 1))
                    .then(|| text(p - 1))
                    .flatten();
                Plan {
                    script,
                    text: t.to_vec(),
                    added: (0, 0),
                    context: Context {
                        join_before: before.is_some_and(|b| join(b, t)),
                        join_after: after.is_some_and(|a| join(t, a)),
                        ..Context::default()
                    },
                }
            }
            Script::Devanagari | Script::Bengali => {
                let left = p > 0 && ltr(p - 1) && same(p - 1);
                let before = left.then(|| text(p - 1)).flatten();
                let after = (p + 1 < n && ltr(p) && same(p + 1))
                    .then(|| text(p + 1))
                    .flatten();
                let (completed, lead, reph) = shape::complete_indic(t, before, after);
                let trail = completed.len() - lead - t.len();
                Plan {
                    script,
                    text: completed,
                    added: (lead, trail),
                    context: Context {
                        after_same_script: left,
                        reph,
                        ..Context::default()
                    },
                }
            }
            _ => Plan {
                script,
                text: t.to_vec(),
                added: (0, 0),
                context: Context::default(),
            },
        };
        out[line[p]] = Some(plan);
    }
}

#[cfg(test)]
mod tests {
    use super::{Glyph, plans};
    use crate::font::shape::Script;

    fn glyph(x: i64, width: i64, text: &[u32]) -> Glyph {
        Glyph {
            origin: (x, 0),
            end: (x + width, 0),
            x_axis: (640, 0),
            y_axis: (0, -640),
            text: Some(text.to_vec()),
        }
    }

    #[test]
    fn arabic_neighbours_join_within_a_tenth() {
        // Right to left: the first glyph in logical order is on the right.
        let g = [
            glyph(0, 320, &[0x628]),
            glyph(320 + 64, 320, &[0x628]),
            glyph(704 + 65, 320, &[0x628]),
        ];
        let p = plans(&g);
        let joins: Vec<(bool, bool)> = p
            .iter()
            .map(|p| {
                let c = p.as_ref().unwrap().context;
                (c.join_before, c.join_after)
            })
            .collect();
        assert_eq!(joins, [(true, false), (false, true), (false, false)]);
        assert!(
            p.iter()
                .all(|p| p.as_ref().unwrap().script == Script::Arabic)
        );
    }

    #[test]
    fn danda_takes_the_script_before_it() {
        let g = [glyph(0, 320, &[0x995]), glyph(320, 320, &[0x964])];
        assert_eq!(plans(&g)[1].as_ref().unwrap().script, Script::Bengali);
        let g = [glyph(0, 320, &[0x964])];
        assert_eq!(plans(&g)[0].as_ref().unwrap().script, Script::Devanagari);
    }
}
