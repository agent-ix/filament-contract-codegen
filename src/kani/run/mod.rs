// One execution: the request, refusal and evidence types and `execute_kani_obligation`.
pub(crate) mod execute;
// The harness of any kind this crate can run.
pub(crate) mod harness;
// Kani-specific interfaces over the shared bounded process runner.
pub use filament_process_runner::process;
pub(crate) use filament_process_runner::{launch, memory, owners};
// The unique report path, stale removal and bounded read.
pub(crate) mod report_file;
// Private staging and paired Kani/native execution for routed scalar obligations.
pub(crate) mod scalar;
// The backend and its location.
pub(crate) mod tool;

// The tool versions the launcher reports.
pub(crate) mod versions;

// Method-qualified state search shares the existing subsystem boundary.
pub(crate) mod constrained;
