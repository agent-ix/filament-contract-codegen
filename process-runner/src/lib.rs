#![forbid(unsafe_code)]
//! Bounded child execution shared by codegen and the driver plugin host.

pub mod launch;
pub mod managed;
pub mod memory;
pub mod owners;
pub mod process;
