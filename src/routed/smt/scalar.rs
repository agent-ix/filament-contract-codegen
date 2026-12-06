//! CG-owned process evidence for FSL-authored linked scalar SMT queries.
//!
//! This module deliberately carries FSL's opaque query binding and canonical
//! bytes without interpreting scalar models, replaying candidates, or deciding
//! proof status.

use std::{ffi::OsString, num::NonZeroU64, path::PathBuf};

use filament_exact::Cancel;

use super::{
    ProcessLimits, ProcessRun, SolverRunError, SolverStatus, next_attempt, run_query_bytes,
};

/// One authenticated FSL binding paired with its exact canonical query bytes.
///
/// The binding type is supplied by FSL. Its constructor is crate-private so
/// callers cannot create a CG-authenticated query from a caller assertion.
#[derive(Debug)]
pub struct ScalarInvocationSelection<Query> {
    query: Query,
    query_bytes: Vec<u8>,
}

impl<Query> ScalarInvocationSelection<Query> {
    /// Retain the opaque FSL query and the exact bytes returned by its encoder.
    pub(crate) fn from_fsl(query: Query, query_bytes: Vec<u8>) -> Self {
        Self { query, query_bytes }
    }

    /// Return the opaque FSL query, including its authenticated request binding.
    #[must_use]
    pub fn fsl_query(&self) -> &Query {
        &self.query
    }

    /// Return the exact canonical query bytes supplied by FSL.
    #[must_use]
    pub fn query_bytes(&self) -> &[u8] {
        &self.query_bytes
    }
}

/// An FSL scalar selection paired with the unique CG invocation attempt.
#[derive(Debug)]
pub struct ScalarQueryAssociation<Query> {
    selection: ScalarInvocationSelection<Query>,
    attempt: NonZeroU64,
}

impl<Query> ScalarQueryAssociation<Query> {
    /// The opaque FSL association retained for the solver invocation.
    #[must_use]
    pub fn selection(&self) -> &ScalarInvocationSelection<Query> {
        &self.selection
    }

    /// The unique CG attempt assigned to this invocation.
    #[must_use]
    pub fn attempt(&self) -> NonZeroU64 {
        self.attempt
    }
}

/// One bounded solver invocation associated with the exact FSL scalar query.
#[derive(Debug)]
pub struct ScalarSmtExecution<Query> {
    association: ScalarQueryAssociation<Query>,
    status: SolverStatus,
    process: ProcessRun,
}

impl<Query> ScalarSmtExecution<Query> {
    /// Return the authenticated binding and invocation attempt.
    #[must_use]
    pub fn association(&self) -> &ScalarQueryAssociation<Query> {
        &self.association
    }

    /// Return the interpreted status from this invocation's bounded stdout.
    #[must_use]
    pub fn status(&self) -> SolverStatus {
        self.status
    }

    /// Return the retained bounded child record, including both raw streams.
    #[must_use]
    pub fn process(&self) -> &ProcessRun {
        &self.process
    }

    /// Return this invocation's raw stdout for FSL's model/proof handling.
    ///
    /// The bytes are not decoded or interpreted here; non-success and stopped
    /// invocations retain their bounded prefix for audit but are not eligible
    /// for an evidence handoff.
    #[must_use]
    pub fn response_stdout(&self) -> Option<&[u8]> {
        matches!(self.status, SolverStatus::Sat | SolverStatus::Unsat)
            .then_some(())
            .and_then(|()| self.process.stdout.as_deref())
    }
}

/// Invoke one solver for exactly the bytes returned by FSL's scalar encoder.
///
/// This uses the same attempt allocator, bounded process runner, status parser
/// and process limits as the temporal `run_solver_query` path.
pub fn run_scalar_query<Query>(
    selection: ScalarInvocationSelection<Query>,
    executable: PathBuf,
    arguments: Vec<OsString>,
    limits: ProcessLimits,
    cancel: Cancel,
) -> Result<ScalarSmtExecution<Query>, SolverRunError> {
    let association = ScalarQueryAssociation {
        selection,
        attempt: next_attempt()?,
    };
    let (status, process) = run_query_bytes(
        association.selection.query_bytes(),
        executable,
        arguments,
        limits,
        cancel,
    )?;
    Ok(ScalarSmtExecution {
        association,
        status,
        process,
    })
}
