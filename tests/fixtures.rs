//! Fixture, golden, system font, and Type 1 SEAC integration tests.

mod common;

#[path = "fixtures/golden.rs"]
mod golden;
#[path = "fixtures/golem_fixtures.rs"]
mod golem_fixtures;
#[path = "fixtures/system_fonts.rs"]
mod system_fonts;
#[path = "fixtures/type1_seac.rs"]
mod type1_seac;
