#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod descriptor;
pub mod record;
pub mod volume;

pub use volume::{FileSystem, IsoHandle, IsoMetadata};
