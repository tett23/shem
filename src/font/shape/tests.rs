//! Tests of the shaping (docs/adr/0077).

use super::{Context, Script, shape, text_script};
use crate::font::substitute::FaceChoice;

/// The rows of a table of `hb-shape`: the string, and the glyph IDs in
/// the order that `hb-shape` writes them, left to right.
fn rows(table: &'static str) -> Vec<(&'static str, Vec<u16>)> {
    table
        .lines()
        .map(|line| {
            let (text, glyphs) = line.split_once('\t').unwrap();
            let glyphs = glyphs
                .split(' ')
                .map(|g| g.parse::<u16>().unwrap())
                .collect();
            (text, glyphs)
        })
        .collect()
}

/// The strings of a table whose glyphs differ from `hb-shape`.
fn differences(table: &'static str, file: usize, script: Script, rtl: bool) -> Vec<String> {
    let face = FaceChoice::Shaped(file).face().unwrap();
    rows(table)
        .into_iter()
        .filter_map(|(text, expected)| {
            let chars: Vec<u32> = text.chars().map(u32::from).collect();
            assert_eq!(text_script(&chars, None), script, "{text}");
            let mut got: Vec<u16> = shape(face, &chars, (0, 0), script, Context::default())
                .unwrap()
                .iter()
                .map(|g| g.gid)
                .collect();
            if rtl {
                got.reverse();
            }
            (got != expected).then(|| format!("{text}: {got:?} != {expected:?}"))
        })
        .collect()
}

#[test]
fn adr0077_i10_the_tables_have_fifty_strings_each() {
    for table in [
        include_str!("expected/devanagari.tsv"),
        include_str!("expected/bengali.tsv"),
        include_str!("expected/arabic.tsv"),
    ] {
        assert!(rows(table).len() >= 50);
    }
}

#[test]
fn adr0077_i10_devanagari_is_shaped_as_hb_shape_does() {
    let d = differences(
        include_str!("expected/devanagari.tsv"),
        0,
        Script::Devanagari,
        false,
    );
    assert!(d.is_empty(), "{}", d.join("\n"));
}

#[test]
fn adr0077_i10_bengali_is_shaped_as_hb_shape_does() {
    let d = differences(
        include_str!("expected/bengali.tsv"),
        2,
        Script::Bengali,
        false,
    );
    assert!(d.is_empty(), "{}", d.join("\n"));
}

#[test]
fn adr0077_i10_arabic_is_shaped_as_hb_shape_does() {
    let d = differences(include_str!("expected/arabic.tsv"), 4, Script::Arabic, true);
    assert!(d.is_empty(), "{}", d.join("\n"));
}
