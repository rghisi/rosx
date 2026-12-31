#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod client;
mod event;
pub mod event_client;
pub mod wire;
