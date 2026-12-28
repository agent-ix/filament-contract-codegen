//! The validated harness path and the persisted per-harness record that every family's render
//! step builds last.

use std::{io, num::NonZeroU64};

use filament_exact::{
    length_amount, Bounds, Needed, PhysicalStop, Stop, StorageBudget, StorageLease,
};
use serde::Serialize;

use crate::{
    core::artifact::Artifact,
    core::canonical::{funded_projection_len, FundedProjectionError},
    core::identity::{HarnessPath, HarnessSymbol, ModuleSymbol, SymbolError},
    kani::generate::outcome::UnsupportedObligation,
};

const PREFIX: &str = "kani-obligations/";
const SUFFIX: &str = ".json";
const SEALED_COPIES: NonZeroU64 = NonZeroU64::new(2).unwrap();

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HarnessRecord<'a, T> {
    identity: &'a T,
    rust_path: &'a str,
}

impl<T: Serialize> HarnessRecord<'_, T> {
    fn write(&self, mut out: impl io::Write) -> Result<(), serde_json::Error> {
        serde_json::to_writer(&mut out, self)?;
        out.write_all(b"\n").map_err(serde_json::Error::io)
    }
}

fn record_path(module: &str, mut path: String) -> String {
    path.push_str(PREFIX);
    path.push_str(module);
    path.push_str(SUFFIX);
    path
}

/// The validated `module::harness` identity of a harness, built once where the harness is
/// generated. The names are `kob_`-prefixed readable components, so a refusal is an internal
/// invariant failing and is reported as invalid generated Rust.
pub(super) fn harness_path(
    module: &str,
    harness: &str,
) -> Result<HarnessPath, UnsupportedObligation> {
    let invalid = |error: SymbolError| UnsupportedObligation::InvalidGeneratedSyntax {
        error: error.to_string(),
    };
    Ok(HarnessPath {
        module: ModuleSymbol::try_from(module).map_err(invalid)?,
        harness: HarnessSymbol::try_from(harness).map_err(invalid)?,
    })
}

/// The persisted `kani-obligations/{module}.json` record of one harness.
pub(super) fn record<T: Serialize>(
    module: &str,
    identity: &T,
    rust: &Artifact,
) -> Result<Artifact, UnsupportedObligation> {
    let record = HarnessRecord {
        identity,
        rust_path: &rust.path,
    };
    let mut json = Vec::new();
    record
        .write(&mut json)
        .map_err(|_| UnsupportedObligation::RenderFailed)?;
    let json = String::from_utf8(json).map_err(|_| UnsupportedObligation::RenderFailed)?;
    Ok(Artifact::new(record_path(module, String::new()), json))
}

#[derive(Debug)]
pub(super) enum ScopedRecordError {
    RenderFailed,
    Stopped(Stop),
}

impl From<Stop> for ScopedRecordError {
    fn from(stop: Stop) -> Self {
        Self::Stopped(stop)
    }
}

/// Fund the record and the generation seal's retained copy before rendering either.
pub(super) fn scoped_record<T: Serialize>(
    module: &str,
    identity: &T,
    rust: &Artifact,
    (bounds, storage): (&Bounds, &StorageBudget),
    retained: &mut StorageLease,
) -> Result<Artifact, ScopedRecordError> {
    bounds.poll()?;
    let capacity = || {
        Stop::Physical(PhysicalStop::Capacity {
            requested: Needed::Unrepresentable,
        })
    };
    let path_bytes = (PREFIX.len() + SUFFIX.len())
        .checked_add(module.len())
        .ok_or_else(capacity)?;
    let fixed_bytes = path_bytes.checked_add(1).ok_or_else(capacity)?;
    let fixed = length_amount(fixed_bytes)
        .checked_mul(SEALED_COPIES.get())
        .ok_or_else(capacity)?;
    let mut lease = storage.reserve(fixed)?;
    let record = HarnessRecord {
        identity,
        rust_path: &rust.path,
    };
    let json_bytes = funded_projection_len(&record, bounds, &mut lease, SEALED_COPIES)
        .map_err(|error| match error {
            FundedProjectionError::Projection(_) => ScopedRecordError::RenderFailed,
            FundedProjectionError::Stopped(stop) => ScopedRecordError::Stopped(stop),
        })?
        .checked_add(1)
        .ok_or_else(capacity)?;

    let mut json = Vec::new();
    json.try_reserve_exact(json_bytes)
        .map_err(|_| PhysicalStop::Allocation {
            requested_bytes: json_bytes,
        })
        .map_err(Stop::Physical)?;
    json.resize(json_bytes, 0);
    let mut out = json.as_mut_slice();
    record
        .write(&mut out)
        .map_err(|_| ScopedRecordError::RenderFailed)?;
    if !out.is_empty() {
        return Err(ScopedRecordError::RenderFailed);
    }
    let json = String::from_utf8(json).map_err(|_| ScopedRecordError::RenderFailed)?;
    let mut path = String::new();
    path.try_reserve_exact(path_bytes)
        .map_err(|_| PhysicalStop::Allocation {
            requested_bytes: path_bytes,
        })
        .map_err(Stop::Physical)?;
    let path = record_path(module, path);
    bounds.poll()?;
    retained
        .merge(lease)
        .map_err(|_| ScopedRecordError::RenderFailed)?;
    Ok(Artifact::new(path, json))
}

#[cfg(test)]
mod tests {
    use super::*;
    use filament_exact::{Cancel, StorageClass};
    use ix_trace_rs::trace;

    #[test]
    #[trace("FR-015-AC-192")]
    fn scoped_record_funds_both_copies_and_preserves_legacy_bytes() {
        let bounds = Bounds::new(crate::kani::abi::SCALAR_HARNESS_LIMITS, Cancel::new());
        let rust = Artifact::new("src/quoted\".rs", "");
        let identity = ["line\n", "café"];
        let legacy = record("example", &identity, &rust).unwrap();
        assert_eq!(legacy.path, "kani-obligations/example.json");
        assert_eq!(
            legacy.contents,
            concat!(
                r#"{"identity":["line\n","café"],"rustPath":"src/quoted\".rs"}"#,
                "\n"
            ),
        );
        let needed = 2 * length_amount(legacy.path.len() + legacy.contents.len());

        let limited = StorageBudget::new(StorageClass::Workspace, needed - 1);
        let mut retained = limited.reserve(0).unwrap();
        assert!(matches!(
            scoped_record(
                "example",
                &identity,
                &rust,
                (&bounds, &limited),
                &mut retained
            ),
            Err(ScopedRecordError::Stopped(Stop::Physical(
                PhysicalStop::WorkspaceLimit { .. }
            )))
        ));
        assert_eq!(limited.live(), 0);

        let exact = StorageBudget::new(StorageClass::Workspace, needed);
        let mut retained = exact.reserve(0).unwrap();
        let funded = scoped_record(
            "example",
            &identity,
            &rust,
            (&bounds, &exact),
            &mut retained,
        )
        .unwrap();
        assert_eq!(funded, legacy);
        assert_eq!(retained.bytes(), needed);
    }
}
