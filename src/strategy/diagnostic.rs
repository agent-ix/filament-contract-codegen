// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Shared structured diagnostics for strategy generation.

use filament_contract_model::{ClauseRef, SourceSpan};
use serde::{Deserialize, Serialize};

use crate::core::diagnostic::{GenerationErrorCode, GenerationTerminalState};

/// Stable reason a strategy could not be generated.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StrategyErrorCode {
    /// A range had reversed endpoints.
    InvalidRange,
    /// A membership was empty, duplicated, or exceeded the bounded census.
    InvalidMembership,
    /// A correlated offset could overflow at a declared endpoint.
    CorrelationOverflow,
    /// The strategy identity was empty or contained control characters.
    InvalidStrategyIdentity,
    /// The customer enum type or one of its variants was not a Rust path/identifier.
    InvalidEnumIdentity,
    /// Generated source did not parse as Rust.
    InvalidGeneratedSyntax,
    /// The requested campaign cannot satisfy its required population shape.
    UnsupportedCampaignConstraint,
    /// Generated Rust exceeded the source-size limit.
    ResourceLimitExceeded,
    /// A requested population side has no value over the shared domain.
    EmptyPopulation,
    /// The selected clause kind cannot drive a numeric campaign.
    UnsupportedClauseKind,
    /// The selected expression is not one admitted numeric relation.
    UnsupportedRelation,
}

impl StrategyErrorCode {
    pub(crate) const fn terminal_state(self) -> GenerationTerminalState {
        match self {
            Self::InvalidRange
            | Self::InvalidMembership
            | Self::CorrelationOverflow
            | Self::InvalidStrategyIdentity
            | Self::InvalidEnumIdentity => GenerationTerminalState::InvalidInput,
            Self::UnsupportedCampaignConstraint
            | Self::ResourceLimitExceeded
            | Self::EmptyPopulation
            | Self::UnsupportedClauseKind
            | Self::UnsupportedRelation => GenerationTerminalState::Unsupported,
            Self::InvalidGeneratedSyntax => GenerationTerminalState::Inconclusive,
        }
    }
}

/// Structured strategy-generation failure.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StrategyDiagnostic {
    /// Stable diagnostic category.
    pub code: StrategyErrorCode,
    /// Interface-001 terminal state for this failure.
    pub terminal_state: GenerationTerminalState,
    /// Preserved syntax failure code, when one exists.
    pub generation_code: Option<GenerationErrorCode>,
    /// Complete clause identity for clause-scoped generation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clause: Option<Box<ClauseRef>>,
    /// Exact rejected IR locus for expression-scoped failures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_span: Option<Box<SourceSpan>>,
    /// Stable input path associated with the failure.
    pub path: String,
    /// Human-readable detail not used as machine identity.
    pub message: String,
}
