//! The statement renderer's single bounded source buffer.

use std::fmt::{self, Write};

use filament_exact::{length_amount, Bounds, PhysicalStop, Stop, StorageBudget, StorageLease};

use crate::core::artifact::MAX_GENERATED_SOURCE_BYTES;

pub(super) struct Source<'a> {
    contents: String,
    bytes: usize,
    scope: Option<Scope<'a>>,
    stopped: Option<Stop>,
}

struct Scope<'a> {
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
    lease: StorageLease,
}

impl<'a> Source<'a> {
    pub(super) fn legacy() -> Self {
        Self {
            contents: String::new(),
            bytes: 0,
            scope: None,
            stopped: None,
        }
    }

    pub(super) fn scoped(bounds: &'a Bounds, storage: &'a StorageBudget) -> Result<Self, Stop> {
        Ok(Self {
            scope: Some(Scope {
                bounds,
                storage,
                lease: storage.reserve(0)?,
            }),
            ..Self::legacy()
        })
    }

    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(super) fn take_stop(&mut self) -> Option<Stop> {
        self.stopped.take()
    }

    pub(super) fn into_parts(self) -> (String, Option<StorageLease>) {
        (self.contents, self.scope.map(|scope| scope.lease))
    }

    fn grow(&mut self, required: usize) -> Result<(), Stop> {
        let current = self.contents.capacity();
        if required <= current {
            return Ok(());
        }
        let preferred = required.max(
            current
                .saturating_mul(2)
                .clamp(64, MAX_GENERATED_SOURCE_BYTES),
        );
        let (capacity, reservation) = match &self.scope {
            None => (preferred, None),
            Some(scope) => match scope.storage.reserve(length_amount(preferred)) {
                Ok(lease) => (preferred, Some(lease)),
                Err(Stop::Physical(PhysicalStop::WorkspaceLimit { .. }))
                    if preferred != required =>
                {
                    (
                        required,
                        Some(scope.storage.reserve(length_amount(required))?),
                    )
                }
                Err(stop) => return Err(stop),
            },
        };
        self.contents
            .try_reserve_exact(capacity - self.contents.len())
            .map_err(|_| {
                Stop::Physical(PhysicalStop::Allocation {
                    requested_bytes: capacity,
                })
            })?;
        if let (Some(scope), Some(mut lease)) = (&mut self.scope, reservation) {
            lease.resize(length_amount(self.contents.capacity()))?;
            // The earlier allocation stays funded until the replacement exists.
            scope.lease = lease;
        }
        Ok(())
    }

    fn poll(&mut self) -> fmt::Result {
        if self.stopped.is_some() {
            return Err(fmt::Error);
        }
        if let Some(scope) = &self.scope {
            if let Err(stop) = scope.bounds.poll() {
                self.stopped = Some(stop);
                return Err(fmt::Error);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use filament_exact::{Cancel, CancelCause, StorageClass};

    #[test]
    fn scoped_source_retains_its_bytes_through_a_stopped_growth() {
        let bounds = Bounds::new(crate::kani::abi::SCALAR_HARNESS_LIMITS, Cancel::new());
        let storage = StorageBudget::new(StorageClass::Workspace, 96);
        let mut source = Source::scoped(&bounds, &storage).unwrap();
        source.write_str(&"a".repeat(64)).unwrap();
        assert_eq!(storage.live(), 64);
        assert!(source.write_str("b").is_err());
        assert!(matches!(
            source.take_stop(),
            Some(Stop::Physical(PhysicalStop::WorkspaceLimit { .. }))
        ));

        let (contents, lease) = source.into_parts();
        assert_eq!(contents.len(), 64);
        assert_eq!(storage.live(), 64);
        drop(contents);
        drop(lease);
        assert_eq!(storage.live(), 0);
    }

    #[test]
    fn scoped_source_checks_cancellation_even_without_a_new_allocation() {
        let cancel = Cancel::new();
        let bounds = Bounds::new(crate::kani::abi::SCALAR_HARNESS_LIMITS, cancel.clone());
        let storage = StorageBudget::new(StorageClass::Workspace, 64);
        let mut source = Source::scoped(&bounds, &storage).unwrap();
        source.write_str("a").unwrap();
        cancel.cancel(CancelCause::Requested);
        assert!(source.write_str("b").is_err());
        assert!(matches!(source.take_stop(), Some(Stop::Cancelled { .. })));
    }
}

impl Write for Source<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.poll()?;
        self.bytes = self.bytes.saturating_add(text.len());
        if self.bytes > MAX_GENERATED_SOURCE_BYTES {
            // Legacy diagnostics report the whole would-be byte count. A
            // material callback stops at its first write past the same cap.
            return if self.scope.is_some() {
                Err(fmt::Error)
            } else {
                Ok(())
            };
        }
        if let Err(stop) = self.grow(self.bytes) {
            self.stopped = Some(stop);
            return Err(fmt::Error);
        }
        self.contents.push_str(text);
        Ok(())
    }
}
