//! Workspace-wide function and file size ratchet acceptance gate.

use std::path::Path;

use ix_trace_rs::trace;

#[test]
#[ignore = "run by make size-ratchet"]
#[trace("QSL-4424")]
fn workspace_size_ratchets_hold() {
    let report = arch_lint::size_ratchet::run_with_baseline(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        include_str!("../../spec/architecture/size-ratchet.baseline"),
        14695981039346656037,
        14695981039346656037,
    );
    assert!(report.is_ok(), "{}", report.unwrap_err());
}
