// SPDX-License-Identifier: AGPL-3.0-or-later
//! Read the original library under the shared proof budget.

use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::Path;

use filament_codegen_core::core::artifact::MAX_GENERATED_SOURCE_BYTES;
use filament_exact::StorageLease;
use filament_process_runner::proof::ProofBudget;

pub(super) struct BoundedSource {
    pub(super) bytes: Vec<u8>,
    _storage: Option<StorageLease>,
}

pub(super) fn read_bounded_source(
    path: &Path,
    budget: Option<&ProofBudget>,
) -> Result<BoundedSource, &'static str> {
    let poll = || {
        budget
            .map_or(Ok(()), ProofBudget::poll)
            .map_err(|_| "source read stopped under the original proof budget")
    };
    poll()?;
    if !path.is_absolute() {
        return Err("source path is not absolute");
    }
    let path_metadata =
        fs::symlink_metadata(path).map_err(|_| "source metadata could not be read")?;
    if !path_metadata.file_type().is_file() {
        return Err("source is not a regular file");
    }
    if path_metadata.len() > MAX_GENERATED_SOURCE_BYTES as u64 {
        return Err("source exceeds the generator byte limit");
    }
    let mut file = open_regular_source(path).map_err(|_| "source file could not be opened")?;
    let metadata = file
        .metadata()
        .map_err(|_| "source metadata could not be read")?;
    if !metadata.is_file() {
        return Err("source is not a regular file");
    }
    if metadata.len() > MAX_GENERATED_SOURCE_BYTES as u64 {
        return Err("source exceeds the generator byte limit");
    }
    let storage = budget
        .map(|budget| budget.retain(metadata.len()))
        .transpose()
        .map_err(|_| "source read exhausted the original proof storage")?;
    let capacity =
        usize::try_from(metadata.len()).map_err(|_| "source length is unrepresentable")?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(capacity)
        .map_err(|_| "source bytes could not be allocated")?;
    bytes.resize(capacity, 0);
    for chunk in bytes.chunks_mut(4096) {
        poll()?;
        file.read_exact(chunk)
            .map_err(|_| "source bytes could not be read")?;
    }
    if file
        .read(&mut [0])
        .map_err(|_| "source bytes could not be read")?
        != 0
    {
        return Err("source grew during the read");
    }
    poll()?;
    Ok(BoundedSource {
        bytes,
        _storage: storage,
    })
}

#[cfg(unix)]
fn open_regular_source(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(not(unix))]
fn open_regular_source(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use filament_exact::Cancel;
    use filament_process_runner::proof::ProofCeilings;
    use ix_trace_rs::trace;
    use std::num::NonZeroU64;
    use std::time::{Duration, Instant};

    #[test]
    #[trace("FSpec-FR-833-AC-27", "FSpec-FR-833-AC-28")]
    fn linked_source_retains_and_releases_bytes_under_the_original_budget() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("lib.rs");
        let source = b"fn reached() {}";
        fs::write(&path, source).unwrap();
        let budget = |memory_bytes| {
            ProofBudget::new(
                Instant::now(),
                ProofCeilings {
                    wall_clock: Duration::from_secs(60),
                    memory_bytes: NonZeroU64::new(memory_bytes).unwrap(),
                },
                None,
                None,
                &Cancel::new(),
            )
        };
        let bytes = source.len() as u64;
        let proof = budget(bytes);
        let read = read_bounded_source(&path, Some(&proof)).unwrap();
        assert_eq!(read.bytes, source);
        assert_eq!(proof.memory().live(), bytes);
        drop(read);
        assert_eq!(proof.memory().live(), 0);

        let proof = budget(bytes - 1);
        assert!(read_bounded_source(&path, Some(&proof)).is_err());
        assert!(proof.stopped().is_some());
        assert_eq!(proof.memory().live(), 0);
    }
}
