// One execution: the request, refusal and evidence types and `execute_kani_obligation`.
/// Borrowed original launch observations for optional durable evidence capture.
pub mod capture;
pub mod execute;
// The harness of any kind this crate can run.
pub mod harness;
// Kani-specific interfaces over the shared bounded process runner.
pub use filament_process_runner::process;
pub use filament_process_runner::{launch, memory, owners};
// The unique report path, stale removal and bounded read.
pub mod report_file;
// Private staging and paired Kani/native execution for routed scalar obligations.
pub mod scalar;
// The backend and its location.
pub mod tool;

/// Private proof packages that depend on a snapshot of a user's Rust library.
pub mod user_source;

// The tool versions the launcher reports.
pub mod versions;

// Method-qualified state search shares the existing subsystem boundary.
pub mod constrained;
