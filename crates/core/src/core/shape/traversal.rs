// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{Needed, PhysicalStop, Stop, StorageBudget, StorageLease};

use super::{Part, Refusal, Site};

/// A traversal stack whose backing capacity is charged to the proof owner.
#[derive(Debug)]
pub(super) struct WorkStack<T> {
    entries: Vec<T>,
    lease: StorageLease,
}

impl<T> WorkStack<T> {
    pub(super) fn new(storage: &StorageBudget) -> Result<Self, Stop> {
        Ok(Self {
            entries: Vec::new(),
            lease: storage.reserve(0)?,
        })
    }

    pub(super) fn push(&mut self, entry: T) -> Result<(), Stop> {
        if self.entries.len() == self.entries.capacity() {
            let current = self.entries.capacity();
            let capacity = current.checked_mul(2).ok_or_else(capacity_stop)?.max(4);
            let bytes = capacity
                .checked_mul(std::mem::size_of::<T>())
                .ok_or_else(capacity_stop)?;
            self.lease
                .resize(u64::try_from(bytes).map_err(|_| capacity_stop())?)?;
            self.entries
                .try_reserve_exact(capacity - current)
                .map_err(|_| {
                    Stop::Physical(PhysicalStop::Allocation {
                        requested_bytes: bytes,
                    })
                })?;
        }
        self.entries.push(entry);
        Ok(())
    }

    pub(super) fn pop(&mut self) -> Option<T> {
        self.entries.pop()
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn as_slice(&self) -> &[T] {
        &self.entries
    }

    pub(super) fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.entries
    }

    pub(super) fn truncate(&mut self, length: usize) {
        self.entries.truncate(length);
    }
}

fn capacity_stop() -> Stop {
    Stop::Physical(PhysicalStop::Capacity {
        requested: Needed::Unrepresentable,
    })
}

/// The path components contributed by one edge in the shape tree.
pub(super) type Edge<'a> = [Option<Part<'a>>; 2];

pub(super) fn root() -> Edge<'static> {
    [None, None]
}

pub(super) fn one(part: Part<'_>) -> Edge<'_> {
    [Some(part), None]
}

pub(super) fn two<'a>(outer: Part<'a>, inner: Part<'a>) -> Edge<'a> {
    [Some(outer), Some(inner)]
}

pub(super) enum Action<'a, Item> {
    Enter {
        site: Site,
        item: Item,
        edge: Edge<'a>,
    },
    Leave(usize),
}

pub(super) fn enter<'a>(
    path: &mut WorkStack<Part<'a>>,
    edge: Edge<'a>,
) -> Result<usize, Refusal<'a>> {
    let length = path.len();
    for part in edge.into_iter().flatten() {
        path.push(part).map_err(Refusal::Stopped)?;
    }
    Ok(length)
}
