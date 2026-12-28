//! Only the local Windows transport is shared. The adapter never links the vault.
#![cfg(windows)]

mod sys;

pub use sys::{connect, listen, name};
