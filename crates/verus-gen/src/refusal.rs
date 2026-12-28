// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::PathBuf;

use filament_exact::Stop;
use filament_semantic_value::provenance::OccurrenceKey;
use fsl_foundation::{source::provenance::SourceRegion, Code};
use fsl_package::ExportRefusal;
use fsl_semantics::check::SourceUseRefusal;
use ix_trace_rs::implements;

/// A refusal from one individual annotation request.
#[derive(Debug, thiserror::Error)]
pub enum VerusGenerationRefusal {
    #[error(transparent)]
    Item(Box<VerusItemRefusal>),
    #[error("the selected checked occurrence's source-use projection failed")]
    SourceUse {
        occurrence: OccurrenceKey,
        form: &'static str,
        refusal: Box<SourceUseRefusal<Stop>>,
        locus: SourceRegion,
    },
}

impl From<VerusItemRefusal> for VerusGenerationRefusal {
    fn from(value: VerusItemRefusal) -> Self {
        Self::Item(Box::new(value))
    }
}

/// A bounded execution stop, kept distinct from a generation refusal.
#[derive(Debug, thiserror::Error)]
pub enum VerusGenerationError {
    #[error("bounded execution stopped")]
    Stopped(Stop),
    #[error(transparent)]
    Refused(#[from] VerusGenerationRefusal),
}

impl From<Stop> for VerusGenerationError {
    fn from(stop: Stop) -> Self {
        Self::Stopped(stop)
    }
}

impl From<VerusItemRefusal> for VerusGenerationError {
    fn from(value: VerusItemRefusal) -> Self {
        Self::Refused(VerusGenerationRefusal::from(value))
    }
}

/// The checked projection or representation outside the supported slice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnsupportedPostcondition {
    Clause,
    Term,
    Observation,
    InexactIntegerRepresentation,
    /// The model claim ranges over mathematical integers, but this route has
    /// no verified arbitrary-precision receipt bound to the original claim.
    MathematicalIntegerReceiptRequired,
    ReceiverInhabitant,
    RustStorage,
}

/// The exact typed precondition shape or inhabited-entry proof that prevented generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnsupportedPrecondition {
    /// The selected occurrence is not a supported operation precondition.
    Clause,
    /// The checked term is outside the supported field comparison form.
    Term,
    /// The checked field observation does not agree with the pre-state.
    Observation,
    /// The integer domain or projection cannot be represented exactly.
    InexactIntegerRepresentation,
    /// The model claim ranges over mathematical integers, but this route has
    /// no verified arbitrary-precision receipt bound to the original claim.
    MathematicalIntegerReceiptRequired,
    /// The retained zero-valued receiver does not satisfy this precondition.
    ReceiverInhabitant,
}

/// The exact shape or input that prevented generation.
#[derive(Debug, thiserror::Error)]
pub enum VerusItemRefusal {
    #[error("the original owner refused the selected binding export")]
    Export {
        refusal: ExportRefusal,
        locus: SourceRegion,
    },
    #[error("the supplied projection differs from the original owner's complete binding")]
    BindingMismatch { locus: SourceRegion },
    #[error("no mapped field {field} in model {model}")]
    MissingField {
        model: String,
        field: String,
        locus: SourceRegion,
    },
    #[error("the bound {binding} does not resolve in {target:?}")]
    InvalidRustBinding {
        binding: String,
        target: PathBuf,
        locus: SourceRegion,
    },
    #[error("the selected occurrence is absent from the checked owner")]
    UnknownOccurrence { occurrence: OccurrenceKey },
    #[error("the selected occurrence has incomplete source correspondence")]
    MissingLocus,
    #[error("unsupported postcondition projection: {reason:?}")]
    Postcondition {
        reason: UnsupportedPostcondition,
        locus: SourceRegion,
    },
    #[error("unsupported selected precondition {occurrence:?}: {reason:?}")]
    Precondition {
        occurrence: OccurrenceKey,
        reason: UnsupportedPrecondition,
        locus: SourceRegion,
    },
    #[error("the selected precondition binding differs from its original owner export")]
    PreconditionBindingMismatch {
        occurrence: OccurrenceKey,
        locus: SourceRegion,
    },
    #[error("the selected precondition occurrence is absent from the checked owner")]
    PreconditionUnknownOccurrence { occurrence: OccurrenceKey },
    #[error("the selected precondition has no source locus")]
    PreconditionMissingLocus { occurrence: OccurrenceKey },
    #[error("the checked owner refused the selected precondition binding export")]
    PreconditionExport {
        occurrence: OccurrenceKey,
        refusal: ExportRefusal,
        locus: SourceRegion,
    },
    #[error("Rust loop addressing is outside the supported annotation slice")]
    RustLoopInvariant { locus: SourceRegion },
    #[error("the selected source {path:?} could not be read")]
    SourceRead {
        path: PathBuf,
        #[source]
        cause: std::io::Error,
    },
    #[error("the original or generated source exceeds the generated-source byte limit")]
    SourceTooLarge { path: PathBuf, limit: usize },
}

impl VerusItemRefusal {
    /// Diagnostic code from the owning vocabulary.
    #[implements("FR-059-AC-7")]
    pub fn code(&self) -> Code {
        match self {
            Self::Export { refusal, .. } => refusal.code(),
            Self::UnknownOccurrence { .. } | Self::MissingField { .. } => Code::MissingDeclaration,
            Self::BindingMismatch { .. } | Self::InvalidRustBinding { .. } => {
                Code::InvalidModelBinding
            }
            Self::PreconditionBindingMismatch { .. } => Code::InvalidModelBinding,
            Self::PreconditionUnknownOccurrence { .. } => Code::MissingDeclaration,
            Self::PreconditionMissingLocus { .. } => Code::InvalidSourceMap,
            Self::PreconditionExport { refusal, .. } => refusal.code(),
            Self::Postcondition { .. }
            | Self::Precondition { .. }
            | Self::RustLoopInvariant { .. } => Code::UnsupportedProjection,
            Self::SourceRead { .. } => Code::IoError,
            Self::SourceTooLarge { .. } => Code::ResourceExhausted,
            Self::MissingLocus => Code::InvalidSourceMap,
        }
    }

    /// Cause for binding and unsupported projection failures.
    pub fn cause(&self) -> Option<&'static str> {
        match self.code() {
            Code::MissingDeclaration => Some("missing-name"),
            Code::InvalidModelBinding => Some("malformed-declaration"),
            Code::UnsupportedProjection => Some("unsupported-requested-capability"),
            _ => None,
        }
    }

    /// The local emission form for an unsupported projection.
    #[implements("FR-059-AC-7")]
    pub fn form(&self) -> Option<&'static str> {
        match self {
            Self::Postcondition { .. } => Some("postcondition"),
            Self::Precondition { .. }
            | Self::PreconditionBindingMismatch { .. }
            | Self::PreconditionUnknownOccurrence { .. }
            | Self::PreconditionMissingLocus { .. }
            | Self::PreconditionExport { .. } => Some("precondition"),
            Self::RustLoopInvariant { .. } => Some("loop-invariant"),
            _ => None,
        }
    }

    /// A stable reason within an unsupported annotation form.
    #[implements("FR-059-AC-7", "FSpec-FR-350-AC-12")]
    pub fn reason(&self) -> Option<&'static str> {
        match self {
            Self::RustLoopInvariant { .. } => Some("rust-loop-addressing"),
            Self::Precondition { reason, .. } => Some(match reason {
                UnsupportedPrecondition::Clause => "unsupported-clause",
                UnsupportedPrecondition::Term => "unsupported-term",
                UnsupportedPrecondition::Observation => "unsupported-observation",
                UnsupportedPrecondition::InexactIntegerRepresentation => {
                    "inexact-integer-representation"
                }
                UnsupportedPrecondition::MathematicalIntegerReceiptRequired => {
                    "mathematical-integer-receipt-required"
                }
                UnsupportedPrecondition::ReceiverInhabitant => "receiver-inhabitant",
            }),
            Self::Postcondition { reason, .. } => Some(match reason {
                UnsupportedPostcondition::Clause => "unsupported-clause",
                UnsupportedPostcondition::Term => "unsupported-term",
                UnsupportedPostcondition::Observation => "unsupported-observation",
                UnsupportedPostcondition::InexactIntegerRepresentation => {
                    "inexact-integer-representation"
                }
                UnsupportedPostcondition::MathematicalIntegerReceiptRequired => {
                    "mathematical-integer-receipt-required"
                }
                UnsupportedPostcondition::ReceiverInhabitant => "receiver-inhabitant",
                UnsupportedPostcondition::RustStorage => "unsupported-rust-storage",
            }),
            _ => None,
        }
    }
}
