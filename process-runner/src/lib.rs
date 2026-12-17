#![deny(unsafe_code)]
//! Bounded child execution shared by codegen and the driver plugin host.

pub mod managed;
pub mod version;

#[cfg(feature = "unix-launch")]
pub mod launch;
#[cfg(feature = "unix-launch")]
pub mod memory;
#[cfg(feature = "unix-launch")]
pub mod owners;
#[cfg(feature = "unix-launch")]
pub mod process;
#[cfg(feature = "unix-launch")]
mod scope_gate;
#[cfg(feature = "unix-launch")]
mod scope_gate_wire;
