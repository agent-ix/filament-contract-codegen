//! Optional persistence of original bounded backend launch bytes before classification.

use std::{fmt, io, path::Path};

use crate::kani::{identity::ProofCeilings, output::report::KaniReportRefusal};

use super::{launch::LaunchOutcome, memory::MemoryObservation};

/// Which actual launch of a two-phase backend run is being observed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KaniLaunchPhase {
    /// The launch under the identity's proof option vector.
    Proof,
    /// The launch under the identity's witness option vector.
    Witness,
}

/// A borrowed view of one actual launcher process before its output is classified.
///
/// The existing stream and report readers supply the bounds. A refused stream has no
/// truncated bytes, and an observer cannot replace any of this original data.
pub struct KaniLaunchCapture<'a> {
    /// The actual started launcher process, retained by the bounded owner.
    pub launcher_pid: u32,
    /// The actual proof or witness phase.
    pub phase: KaniLaunchPhase,
    /// The launcher selected by the installation.
    pub launcher: &'a Path,
    /// The generated crate the launcher ran in.
    pub crate_directory: &'a Path,
    /// The launcher's target directory.
    pub target_directory: &'a Path,
    /// The original ordered launcher argument vector.
    pub arguments: &'a [String],
    /// The original ordered harness selections for this one process.
    pub selections: &'a [String],
    /// Original exit/cancellation/refusal outcome, with separate whole streams when completed.
    pub outcome: &'a LaunchOutcome,
    /// Original bounded report bytes, absence, or the original report-read refusal.
    pub report: Result<Option<&'a [u8]>, &'a KaniReportRefusal>,
    /// Ceilings applied by the existing bounded launcher.
    pub applied_ceilings: ProofCeilings,
    /// Memory observations supplied by the existing launch owner.
    pub memory: &'a MemoryObservation,
}

/// Synchronous persistence of original launch data, once per actual launcher process.
///
/// Implementations must finish bounded local persistence before returning. They must not launch
/// a backend or retry the observed process. Failure refuses that launch before classification;
/// success does not assert that the backend reported a verdict.
pub trait KaniLaunchObserver: fmt::Debug + Send + Sync {
    /// Persist the borrowed originals or return the persistence failure.
    fn observe(&self, launch: KaniLaunchCapture<'_>) -> io::Result<()>;
}
