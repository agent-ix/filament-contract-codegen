//! CG-owned process evidence for FSL-authored linked scalar SMT queries.
//!
//! This module deliberately carries FSL's opaque query binding and canonical
//! bytes without interpreting scalar models, replaying candidates, or deciding
//! proof status.

use std::{ffi::OsString, num::NonZeroU64, path::PathBuf};

use filament_exact::Cancel;
use fsl_foundation::RequestIndex;
use fsl_foundation::budget::OutputAdmission;
use ix_trace_rs::implements;

use super::{
    ProcessLimits, ProcessRun, SolverRunError, SolverStatus, next_attempt, run_query_bytes,
};

/// FSL's original authenticated provider selection and encoded query bytes.
#[derive(Clone, Debug)]
pub struct ScalarInvocationSelection<ProviderSelection, Query> {
    provider_selection: ProviderSelection,
    query: Query,
}

impl<ProviderSelection, Query> ScalarInvocationSelection<ProviderSelection, Query> {
    /// Retain the opaque FSL selection, query and exact bytes returned by its encoder.
    pub(crate) fn from_fsl(provider_selection: ProviderSelection, query: Query) -> Self {
        Self {
            provider_selection,
            query,
        }
    }

    /// Return FSL's authenticated request, item and paired-target selection.
    #[must_use]
    pub fn provider_selection(&self) -> &ProviderSelection {
        &self.provider_selection
    }

    /// Return the opaque FSL scalar query and its source-level binding.
    #[must_use]
    pub fn fsl_query(&self) -> &Query {
        &self.query
    }

    /// Return the exact canonical query bytes supplied by FSL.
    #[must_use]
    pub fn query_bytes(&self) -> &[u8]
    where
        Query: ScalarQueryBytes,
    {
        self.query.scalar_query_bytes()
    }
}

/// Read the exact immutable bytes retained by FSL's scalar query object.
pub trait ScalarQueryBytes {
    /// The query bytes that must be passed unchanged to a solver.
    fn scalar_query_bytes(&self) -> &[u8];
}

impl ScalarQueryBytes for fsl_replay::ScalarSmtQuery<'_, '_> {
    fn scalar_query_bytes(&self) -> &[u8] {
        self.bytes()
    }
}

/// Why Codegen could not prepare an FSL-authenticated scalar query.
#[derive(Debug)]
pub enum ScalarQueryPreparationError {
    /// The provider request could not authenticate the selected item and target.
    Selection(fsl_analyze::provider::ScalarQuerySelectionRefusal),
    /// FSL refused to encode the selected source obligation.
    Encoding(fsl_analyze::provider::ScalarQueryEncodingRefusal),
}

impl std::fmt::Display for ScalarQueryPreparationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Selection(error) => write!(formatter, "FSL scalar selection: {error}"),
            Self::Encoding(error) => write!(formatter, "FSL scalar encoding: {error}"),
        }
    }
}

impl std::error::Error for ScalarQueryPreparationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Selection(error) => Some(error),
            Self::Encoding(error) => Some(error),
        }
    }
}

/// Authenticate one provider item/target pair and ask FSL for its actual query.
///
/// The same mutable request owner is forwarded to FSL's encoder. Codegen does
/// not construct or rewrite the scalar formula.
#[implements("FR-058-AC-1", "FR-058-AC-3", "FR-058-AC-5")]
pub fn prepare_scalar_query<'request, 'data>(
    request: &'request fsl_analyze::provider::ProviderRequest<'data>,
    request_index: RequestIndex,
    limits: &fsl_replay::SmtEncodingLimits,
    output_admission: &mut OutputAdmission,
    cancel: &Cancel,
) -> Result<
    ScalarInvocationSelection<
        fsl_analyze::provider::ScalarQuerySelection<'request, 'data>,
        fsl_replay::ScalarSmtQuery<'request, 'data>,
    >,
    ScalarQueryPreparationError,
> {
    let provider_selection = request
        .scalar_query_selection(request_index)
        .map_err(ScalarQueryPreparationError::Selection)?;
    let query = fsl_analyze::provider::encode_scalar_smt_query(
        &provider_selection,
        limits,
        output_admission,
        cancel,
    )
    .map_err(ScalarQueryPreparationError::Encoding)?;
    Ok(ScalarInvocationSelection::from_fsl(
        provider_selection,
        query,
    ))
}

/// An FSL scalar selection paired with the unique CG invocation attempt.
#[derive(Debug)]
pub struct ScalarQueryAssociation<ProviderSelection, Query> {
    selection: ScalarInvocationSelection<ProviderSelection, Query>,
    attempt: NonZeroU64,
}

impl<ProviderSelection, Query> ScalarQueryAssociation<ProviderSelection, Query> {
    /// The opaque FSL association retained for the solver invocation.
    #[must_use]
    pub fn selection(&self) -> &ScalarInvocationSelection<ProviderSelection, Query> {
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
pub struct ScalarSmtExecution<ProviderSelection, Query> {
    association: ScalarQueryAssociation<ProviderSelection, Query>,
    status: SolverStatus,
    process: ProcessRun,
}

impl<ProviderSelection, Query> ScalarSmtExecution<ProviderSelection, Query> {
    /// Return the authenticated binding and invocation attempt.
    #[must_use]
    pub fn association(&self) -> &ScalarQueryAssociation<ProviderSelection, Query> {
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
pub fn run_scalar_query<ProviderSelection, Query: ScalarQueryBytes>(
    selection: ScalarInvocationSelection<ProviderSelection, Query>,
    executable: PathBuf,
    arguments: Vec<OsString>,
    limits: ProcessLimits,
    cancel: Cancel,
) -> Result<ScalarSmtExecution<ProviderSelection, Query>, SolverRunError> {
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

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, num::NonZeroUsize, path::PathBuf, time::Duration};

    use filament_exact::Cancel;
    use ix_trace_rs::trace;

    use super::{ScalarInvocationSelection, run_scalar_query};
    use crate::routed::smt::{ProcessLimits, SolverStatus};

    fn limits() -> ProcessLimits {
        ProcessLimits {
            input_bytes: NonZeroUsize::new(4096).expect("input limit is nonzero"),
            wall_clock: Duration::from_secs(5),
            output_bytes: NonZeroUsize::new(4096).expect("output limit is nonzero"),
            memory_bytes: None,
        }
    }

    #[trace("FR-058-AC-3", "FR-058-AC-5")]
    #[test]
    fn scalar_runner_keeps_exact_fsl_bytes_and_distinct_attempts() {
        // This echo process checks the runner seam only; it is not solver qualification.
        let query = b"(declare-const x Int)\n".to_vec();
        let run = || {
            run_scalar_query(
                ScalarInvocationSelection::from_fsl((), TestQuery(query.clone())),
                PathBuf::from("/bin/sh"),
                vec![OsString::from("-c"), OsString::from("printf 'sat\\n'; cat")],
                limits(),
                Cancel::new(),
            )
            .expect("the bounded echo process completes")
        };

        let first = run();
        let second = run();
        assert_eq!(first.status(), SolverStatus::Sat);
        assert_eq!(second.status(), SolverStatus::Sat);
        assert_ne!(
            first.association().attempt(),
            second.association().attempt()
        );
        assert_eq!(first.association().selection().query_bytes(), query);
        let expected_stdout = [b"sat\n".as_slice(), query.as_slice()].concat();
        assert_eq!(
            first.process().stdout.as_deref(),
            Some(expected_stdout.as_slice())
        );
        assert_eq!(first.response_stdout(), first.process().stdout.as_deref());
        assert!(first.process().started);
    }

    #[derive(Clone, Debug)]
    struct TestQuery(Vec<u8>);

    impl super::ScalarQueryBytes for TestQuery {
        fn scalar_query_bytes(&self) -> &[u8] {
            &self.0
        }
    }
}
