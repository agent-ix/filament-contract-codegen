//! Shared bounded coverage output types and serialization primitives.

use serde::Serialize;

use super::vacuity::{CoverageDiagnostic, CoverageErrorCode};

/// Domain observation status, independent of execution authentication or verdict.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BoundAnalysisState {
    /// Every expected clause has complete measured observations, possibly adverse.
    Complete,
    /// Population is valid but some observations are unavailable.
    Incomplete,
    /// A global binding, format, or semantic input check failed.
    InvalidInput,
    /// Profile or resource requirement is outside the supported boundary.
    Unsupported,
    /// Valid empty or informational-only population has no executable work.
    NoExecutable,
}

/// Maximum serialized analysis bytes, including explicit refusal outcomes.
pub(crate) const MAX_ANALYSIS_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_SOURCE_ROOT_BYTES: usize = 4096;

struct CountWriter {
    bytes: usize,
    limit: usize,
}

impl std::io::Write for CountWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.bytes = self.bytes.saturating_add(bytes.len());
        if self.bytes > self.limit {
            return Err(std::io::Error::other("bounded output exceeded"));
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) fn check_output_size<T: Serialize>(
    body: &T,
    limit: usize,
) -> Result<(), CoverageDiagnostic> {
    serde_json::to_writer(CountWriter { bytes: 0, limit }, body).map_err(|_| CoverageDiagnostic {
        code: CoverageErrorCode::ResourceLimitExceeded,
        message: "bounded analysis serialization refused".to_owned(),
    })
}
