#![deny(unsafe_code)]
// The experimental engine shares the cell/callback vocabulary and DA1 symbol;
// the original engine remains available for its unit tests and default builds.
#![cfg_attr(feature = "ghostty-vt", allow(dead_code))]

pub mod encoding;
pub mod keyboard;
pub mod mouse;
pub mod parser;
pub mod pen;
pub mod screen;
pub mod state;
pub mod vterm;
#[cfg(test)]
pub mod vterm_test;
