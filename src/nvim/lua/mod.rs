#![deny(unsafe_code)]

pub mod base64;
pub mod converter;
pub mod executor;
#[allow(unsafe_code)]
pub mod ffi;
#[allow(unsafe_code)]
pub mod ffi_compat;
#[allow(unsafe_code)]
pub mod ffi_globals;
pub mod nero;
pub mod secure;
pub mod spell;
pub mod stdlib;
pub mod treesitter;
#[allow(unsafe_code)]
mod treesitter_alloc;
pub mod xdiff;
