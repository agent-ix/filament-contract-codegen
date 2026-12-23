// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{
    Bounds, Needed, Outcome, PhysicalStop, Refusal, SemanticStop, Stop, StorageBudget,
    StorageLease, Value,
};

struct Execution {
    bounds: Bounds,
    storage: StorageBudget,
    builder: StorageBudget,
}

fn completed<T>(outcome: Outcome<T>) -> Result<T, Stop> {
    match outcome {
        Outcome::Completed(value) => Ok(value),
        Outcome::Stopped(stop) => Err(stop),
    }
}

fn invalid_value() -> Stop {
    Stop::Semantic(SemanticStop::Refused(Refusal::CheckedInvariant {
        cause: filament_exact::CheckedInvariantCause::GeneratedDescriptorReconstructionFailed,
    }))
}

fn capacity_stop() -> Stop {
    Stop::Physical(PhysicalStop::Capacity {
        requested: Needed::Unrepresentable,
    })
}

struct ValueBuffer {
    values: Vec<Value>,
    _lease: StorageLease,
}

impl ValueBuffer {
    fn new(execution: &Execution, capacity: usize) -> Result<Self, Stop> {
        execution.bounds.poll()?;
        let bytes = capacity
            .checked_mul(core::mem::size_of::<Value>())
            .ok_or_else(capacity_stop)?;
        let lease = execution
            .builder
            .reserve(filament_exact::length_amount(bytes))?;
        let mut values = Vec::new();
        values.try_reserve_exact(capacity).map_err(|_| {
            Stop::Physical(PhysicalStop::Allocation {
                requested_bytes: bytes,
            })
        })?;
        Ok(Self {
            values,
            _lease: lease,
        })
    }
}
