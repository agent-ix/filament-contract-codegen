//! The generated harness of any kind this crate can run, and exactly what execution reads from
//! it (FR-017).

use crate::{
    core::artifact::Artifact,
    kani::abi::{KaniSolver, KaniUnwind},
    kani::generate::caller_text::{
        CALLER_TEXT_ASSERTION, CALLER_TEXT_DRAWS, CallerTextHarness, CallerTextIdentity,
    },
    kani::identity::{
        CollectionElementIdentity, CollectionObligationIdentity, KaniCollectionObligationHarness,
        KaniGraphObligationHarness, KaniObligationHarness, KaniScalarObligationHarness,
        KaniV2ClauseObligationHarness, ObligationKind, StateFrameHarness, StateFrameProperty,
        SymbolicArgumentBounds, SymbolicBounds,
    },
};

/// A generated harness this module can run.
///
/// The families carry their own identity types but share every fact execution reads, so
/// `view()` projects those facts once and the byte-for-byte source check, the launch and the classification stay one code path (FR-017).
#[derive(Clone, Copy, Debug)]
pub enum KaniExecutableHarness<'a> {
    /// A method-qualified constrained search, accepted only by its dedicated execution entry.
    Constrained(&'a crate::kani::identity::constrained::KaniConstrainedMethodHarness),
    /// A caller-built FR-017 contract execution input.
    Contract(&'a KaniObligationHarness),
    /// A generated proof of caller Text admission (FR-035).
    CallerText(&'a CallerTextHarness),
    /// A V2 exact-scalar harness, as `generate_routed` returns it (FR-022).
    Scalar(&'a KaniScalarObligationHarness),
    /// A V2 state-clause operation-contract or frame-effect harness (IR-412).
    StateFrame(&'a StateFrameHarness),
    /// A V2 admitted symbolic collection claim.
    Collection(&'a KaniCollectionObligationHarness),
    /// An admitted symbolic graph claim.
    Graph(&'a KaniGraphObligationHarness),
    /// A V2 operation-clause precondition harness, including admitted collection clauses.
    V2Clause(&'a KaniV2ClauseObligationHarness),
    /// A bounded shadow harness; its refinement obligation runs through
    /// `execute_kani_refinement` (FR-028-AC-24).
    Shadow(&'a crate::kani::identity::shadow::KaniShadowHarness),
}

impl<'a> From<&'a KaniObligationHarness> for KaniExecutableHarness<'a> {
    fn from(harness: &'a KaniObligationHarness) -> Self {
        Self::Contract(harness)
    }
}

impl<'a> From<&'a CallerTextHarness> for KaniExecutableHarness<'a> {
    fn from(harness: &'a CallerTextHarness) -> Self {
        Self::CallerText(harness)
    }
}

impl<'a> From<&'a KaniScalarObligationHarness> for KaniExecutableHarness<'a> {
    fn from(harness: &'a KaniScalarObligationHarness) -> Self {
        Self::Scalar(harness)
    }
}

impl<'a> From<&'a StateFrameHarness> for KaniExecutableHarness<'a> {
    fn from(harness: &'a StateFrameHarness) -> Self {
        Self::StateFrame(harness)
    }
}

impl<'a> From<&'a KaniGraphObligationHarness> for KaniExecutableHarness<'a> {
    fn from(harness: &'a KaniGraphObligationHarness) -> Self {
        Self::Graph(harness)
    }
}

impl<'a> From<&'a KaniCollectionObligationHarness> for KaniExecutableHarness<'a> {
    fn from(harness: &'a KaniCollectionObligationHarness) -> Self {
        Self::Collection(harness)
    }
}

impl<'a> From<&'a crate::kani::identity::shadow::KaniShadowHarness> for KaniExecutableHarness<'a> {
    fn from(harness: &'a crate::kani::identity::shadow::KaniShadowHarness) -> Self {
        Self::Shadow(harness)
    }
}

impl<'a> From<&'a KaniV2ClauseObligationHarness> for KaniExecutableHarness<'a> {
    fn from(harness: &'a KaniV2ClauseObligationHarness) -> Self {
        Self::V2Clause(harness)
    }
}

/// Exactly what execution reads from a harness, whichever kind it is.
pub(super) struct HarnessView<'a> {
    pub(super) ceilings: crate::kani::identity::ProofCeilings,
    pub(super) rust: &'a Artifact,
    /// The `module::harness` path Kani names the harness by, which a batch passes to `--harness`
    /// and finds again as the `harness_id` of the report entry.
    pub(super) selection: String,
    pub(super) kind: Option<ObligationKind>,
    pub(super) unwind: crate::kani::abi::KaniUnwind,
    pub(super) solver: KaniSolver,
    /// The proof option vector.
    pub(super) options: &'a [String],
    /// The witness option vector.
    pub(super) witness_options: &'a [String],
    /// The size figures of a bounded-shadow harness; `None` for every other family.
    pub(super) shadow_size: Option<crate::kani::identity::shadow::ShadowSizeRecord>,
}

impl<'a> KaniExecutableHarness<'a> {
    pub(super) fn program_checks(
        self,
    ) -> Option<crate::kani::generate::checked_program::ProgramChecks> {
        match self {
            Self::V2Clause(harness) => harness.program_checks(),
            _ => None,
        }
    }

    pub(super) fn caller_text_identity(self) -> Option<&'a CallerTextIdentity> {
        match self {
            Self::CallerText(harness) => Some(harness.identity()),
            _ => None,
        }
    }

    pub(super) fn playback_assertion(self) -> Option<&'a str> {
        self.program_checks()
            .map(|checks| checks.assertion_message())
            .or_else(|| match self {
                Self::CallerText(_) => Some(CALLER_TEXT_ASSERTION),
                _ => self.preservation_assertion(),
            })
    }

    pub(super) fn preservation_assertion(self) -> Option<&'a str> {
        let Self::V2Clause(harness) = self else {
            return None;
        };
        harness
            .identity
            .preservation_operation
            .as_ref()
            .map(|operation| operation.assertion.as_str())
    }

    pub(super) fn collection_precondition(
        self,
    ) -> Option<&'a crate::kani::identity::CollectionPreconditionIdentity> {
        match self {
            Self::V2Clause(harness) => harness.identity.collection_precondition.as_ref(),
            Self::Contract(_)
            | Self::CallerText(_)
            | Self::Scalar(_)
            | Self::StateFrame(_)
            | Self::Collection(_)
            | Self::Graph(_)
            | Self::Shadow(_)
            | Self::Constrained(_) => None,
        }
    }

    pub(super) fn value_clause_scope(self) -> Option<&'a crate::kani::identity::ValueClauseScope> {
        match self {
            Self::V2Clause(harness) => harness.identity.value_clause.as_ref(),
            _ => None,
        }
    }
    pub(super) fn has_valid_provenance(self) -> bool {
        match self {
            Self::Collection(harness) => harness.has_valid_provenance(),
            Self::Graph(harness) => harness.has_valid_provenance(),
            #[cfg(test)]
            Self::V2Clause(harness) if harness.has_valid_fixture_seal() => true,
            Self::V2Clause(harness) => harness.has_valid_provenance(),
            Self::Contract(_)
            | Self::CallerText(_)
            | Self::Scalar(_)
            | Self::StateFrame(_)
            | Self::Shadow(_)
            | Self::Constrained(_) => true,
        }
    }

    /// Record argument bounds only when producing execution evidence.
    pub(super) fn symbolic_arguments(self) -> Vec<SymbolicArgumentBounds> {
        match self {
            Self::Constrained(harness) => {
                let mut arguments = Vec::new();
                if let Some(last) = harness.identity.operations.last() {
                    let maximum = i64::from(last.choice);
                    arguments.push(SymbolicArgumentBounds {
                        identifier: "step[*].operation".into(),
                        bounds: SymbolicBounds::Integer {
                            minimum: 0,
                            maximum,
                        },
                    });
                }
                arguments.extend(
                    harness
                        .identity
                        .operations
                        .iter()
                        .flat_map(|operation| {
                            operation.parameters.iter().map(|(name, domain)| {
                                SymbolicArgumentBounds {
                                    identifier: format!("step[*].{}::{name}", operation.name),
                                    bounds: domain.bounds.clone(),
                                }
                            })
                        })
                        .collect::<Vec<_>>(),
                );
                arguments
            }
            Self::Contract(harness) => {
                let identity = &harness.identity;
                identity
                    .arguments
                    .iter()
                    .map(|argument| SymbolicArgumentBounds {
                        identifier: argument.identifier.clone(),
                        bounds: match (&argument.primitive_type, &argument.integer_bounds) {
                            (crate::kani::abi::KaniPrimitiveType::Boolean, _) => {
                                SymbolicBounds::Boolean
                            }
                            (crate::kani::abi::KaniPrimitiveType::I64, Some(bounds)) => {
                                SymbolicBounds::Integer {
                                    minimum: bounds.minimum,
                                    maximum: bounds.maximum,
                                }
                            }
                            (crate::kani::abi::KaniPrimitiveType::I64, None) => {
                                SymbolicBounds::Integer {
                                    minimum: i64::MIN,
                                    maximum: i64::MAX,
                                }
                            }
                        },
                    })
                    .collect()
            }
            Self::CallerText(_) => CALLER_TEXT_DRAWS
                .into_iter()
                .map(|(identifier, maximum)| SymbolicArgumentBounds {
                    identifier: identifier.to_owned(),
                    bounds: SymbolicBounds::Integer {
                        minimum: 0,
                        maximum,
                    },
                })
                .collect(),
            Self::Scalar(harness) => {
                let identity = &harness.identity;
                let boolean =
                    identity.operation_identity == crate::kani::identity::BOOLEAN_IMPLIES_IDENTITY;
                identity
                    .arguments
                    .iter()
                    .map(|argument| SymbolicArgumentBounds {
                        identifier: argument.identifier.clone(),
                        bounds: if boolean {
                            SymbolicBounds::Boolean
                        } else {
                            SymbolicBounds::Integer {
                                minimum: argument.minimum,
                                maximum: argument.maximum,
                            }
                        },
                    })
                    .collect()
            }
            Self::StateFrame(harness) => {
                let identity = &harness.identity;
                identity
                    .state_fields
                    .iter()
                    .map(|field| SymbolicArgumentBounds {
                        identifier: field.clone(),
                        bounds: identity
                            .domains
                            .iter()
                            .find(|domain| &domain.field == field)
                            .map_or(
                                SymbolicBounds::Integer {
                                    minimum: i64::MIN,
                                    maximum: i64::MAX,
                                },
                                |domain| SymbolicBounds::Integer {
                                    minimum: domain.minimum,
                                    maximum: domain.maximum,
                                },
                            ),
                    })
                    .collect()
            }
            Self::Collection(harness) => collection_arguments(&harness.identity),
            Self::Graph(harness) => graph_arguments(&harness.identity),
            Self::Shadow(harness) => harness
                .identity
                .leaves
                .iter()
                .map(|leaf| SymbolicArgumentBounds {
                    identifier: leaf.name.clone(),
                    bounds: SymbolicBounds::Integer {
                        minimum: leaf.drawn.0,
                        maximum: leaf.drawn.1,
                    },
                })
                .collect(),
            Self::V2Clause(harness) => {
                if let Some(scope) = &harness.identity.value_clause {
                    scope.parameters.clone()
                } else if let Some(context) = &harness.identity.collection_operation {
                    let mut arguments = context
                        .fields
                        .iter()
                        .map(|field| SymbolicArgumentBounds {
                            identifier: format!("self.{}", field.field_name),
                            bounds: field.bounds.clone(),
                        })
                        .collect::<Vec<_>>();
                    arguments.extend(context.parameters.iter().map(|parameter| {
                        SymbolicArgumentBounds {
                            identifier: parameter.name.clone(),
                            bounds: match parameter.domain {
                                CollectionElementIdentity::Boolean => SymbolicBounds::Boolean,
                                CollectionElementIdentity::Integer { minimum, maximum } => {
                                    SymbolicBounds::Integer { minimum, maximum }
                                }
                            },
                        }
                    }));
                    arguments
                } else if let Some(collection) = harness
                    .identity
                    .collection_precondition
                    .as_ref()
                    .and_then(|marker| marker.collection.as_ref())
                {
                    collection_arguments(collection)
                } else {
                    harness
                        .identity
                        .arguments
                        .iter()
                        .map(|argument| SymbolicArgumentBounds {
                            identifier: argument.identifier.clone(),
                            bounds: if harness.program_checks().is_some()
                                && harness
                                    .identity
                                    .boolean_draws
                                    .contains(&argument.identifier)
                            {
                                SymbolicBounds::Boolean
                            } else {
                                SymbolicBounds::Integer {
                                    minimum: argument.minimum,
                                    maximum: argument.maximum,
                                }
                            },
                        })
                        .collect()
                }
            }
        }
    }

    pub(super) fn view(self) -> HarnessView<'a> {
        match self {
            Self::Constrained(harness) => HarnessView {
                ceilings: harness.identity.ceilings,
                rust: &harness.rust,
                selection: format!("{}::search", harness.identity.module_symbol),
                kind: None,
                unwind: harness.identity.unwind,
                solver: KaniSolver::Cadical,
                options: &harness.identity.options,
                witness_options: &harness.identity.witness_options,
                shadow_size: None,
            },
            Self::CallerText(harness) => {
                let identity = harness.identity();
                HarnessView {
                    ceilings: identity.ceilings,
                    rust: harness.rust(),
                    selection: identity.harness_path.clone(),
                    kind: None,
                    unwind: KaniUnwind::Explicit(identity.unwind),
                    solver: identity.solver,
                    options: &identity.options,
                    witness_options: &identity.witness_options,
                    shadow_size: None,
                }
            }
            Self::Contract(harness) => {
                let identity = &harness.identity;
                HarnessView {
                    ceilings: identity.ceilings,
                    rust: &harness.rust,
                    selection: identity.harness_path().to_string(),
                    kind: Some(identity.kind),
                    unwind: identity.unwind,
                    solver: identity.solver,
                    options: &identity.options,
                    witness_options: &identity.witness_options,
                    shadow_size: None,
                }
            }
            Self::Scalar(harness) => {
                let identity = &harness.identity;
                HarnessView {
                    ceilings: identity.ceilings,
                    rust: &harness.rust,
                    selection: identity.harness_path().to_string(),
                    kind: None,
                    unwind: identity.unwind,
                    solver: identity.solver,
                    options: &identity.options,
                    witness_options: &identity.witness_options,
                    shadow_size: None,
                }
            }
            Self::StateFrame(harness) => {
                let identity = &harness.identity;
                HarnessView {
                    ceilings: identity.ceilings,
                    rust: &harness.rust,
                    selection: format!("{}::{}", identity.module_symbol, identity.harness_symbol),
                    kind: Some(match identity.property {
                        StateFrameProperty::Postcondition { .. } => ObligationKind::Postcondition,
                        StateFrameProperty::Frame { .. } => ObligationKind::Frame,
                    }),
                    unwind: identity.unwind,
                    solver: identity.solver,
                    options: &identity.options,
                    witness_options: &identity.witness_options,
                    shadow_size: None,
                }
            }
            Self::Collection(harness) => {
                let identity = &harness.identity;
                HarnessView {
                    ceilings: identity.ceilings,
                    rust: &harness.rust,
                    selection: format!("{}::{}", identity.module_symbol, identity.harness_symbol),
                    kind: None,
                    unwind: identity.unwind,
                    solver: identity.solver,
                    options: &identity.options,
                    witness_options: &identity.witness_options,
                    shadow_size: None,
                }
            }
            Self::Graph(harness) => {
                let identity = &harness.identity;
                HarnessView {
                    ceilings: identity.ceilings,
                    rust: &harness.rust,
                    selection: format!("{}::{}", identity.module_symbol, identity.harness_symbol),
                    kind: Some(identity.kind),
                    unwind: identity.unwind,
                    solver: identity.solver,
                    options: &identity.options,
                    witness_options: &identity.witness_options,
                    shadow_size: None,
                }
            }
            Self::Shadow(harness) => {
                let identity = &harness.identity;
                HarnessView {
                    ceilings: identity.ceilings,
                    rust: &harness.rust,
                    selection: harness.harness_path(),
                    kind: None,
                    unwind: identity.unwind,
                    solver: identity.solver,
                    options: &identity.options,
                    witness_options: &identity.witness_options,
                    shadow_size: Some(identity.size_record()),
                }
            }
            Self::V2Clause(harness) => {
                let identity = &harness.identity;
                HarnessView {
                    ceilings: identity.ceilings,
                    rust: &harness.rust,
                    selection: format!("{}::{}", identity.module_symbol, identity.harness_symbol),
                    kind: Some(identity.kind),
                    unwind: identity.unwind,
                    solver: identity.solver,
                    options: &identity.options,
                    witness_options: &identity.witness_options,
                    shadow_size: None,
                }
            }
        }
    }
}

/// The symbolic slots of a graph harness, in the order its generated source draws them.
fn graph_arguments(
    identity: &crate::kani::identity::GraphObligationIdentity,
) -> Vec<SymbolicArgumentBounds> {
    let clamp = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
    let last = clamp(identity.maximum_population.saturating_sub(1));
    let slot = |identifier: String, maximum: i64| SymbolicArgumentBounds {
        identifier,
        bounds: SymbolicBounds::Integer {
            minimum: 0,
            maximum,
        },
    };
    let mut slots = vec![
        slot("object_count".into(), clamp(identity.maximum_population)),
        slot("start".into(), last),
        slot("target".into(), last),
    ];
    for row in 0..identity.maximum_population {
        slots.push(slot(format!("degree_{row}"), clamp(identity.edge.upper)));
        for column in 0..identity.edge.upper {
            slots.push(slot(format!("edge_{row}_{column}"), last));
        }
    }
    slots
}

fn collection_arguments(identity: &CollectionObligationIdentity) -> Vec<SymbolicArgumentBounds> {
    let element = match identity.element {
        CollectionElementIdentity::Boolean => SymbolicBounds::Boolean,
        CollectionElementIdentity::Integer { minimum, maximum } => {
            SymbolicBounds::Integer { minimum, maximum }
        }
    };
    vec![SymbolicArgumentBounds {
        identifier: format!(
            "{}::{}::{}",
            crate::core::provenance::node_subject(&identity.declaration_id),
            crate::core::provenance::node_subject(&identity.function_id),
            identity.field_name
        ),
        bounds: SymbolicBounds::Sequence {
            minimum_length: identity.minimum_length,
            maximum_length: identity.maximum_length,
            element: Box::new(element),
        },
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kani::{identity::StateComparison, test_support::state_frame_harness};
    use ix_trace_rs::trace;

    /// A state-clause harness reports the contract role of what it proves, so execution
    /// evidence tells an operation-contract proof from a frame-effect proof.
    #[trace("TC-027")]
    #[test]
    fn tc_027_a_state_frame_harness_reports_the_kind_of_what_it_proves() {
        let harness = |property| state_frame_harness(property, Vec::new());
        let contract = harness(StateFrameProperty::Postcondition {
            field: "balance".to_owned(),
            comparison: StateComparison::Ge,
            left_is_pre: false,
        });
        let frame = harness(StateFrameProperty::Frame {
            granted: Vec::new(),
            checked: vec!["audit".to_owned()],
        });
        assert_eq!(
            KaniExecutableHarness::from(&contract).view().kind,
            Some(ObligationKind::Postcondition)
        );
        assert_eq!(
            KaniExecutableHarness::from(&frame).view().kind,
            Some(ObligationKind::Frame)
        );
    }
    #[trace("FR-028-AC-4")]
    #[test]
    fn unranged_state_draws_record_the_full_i64_domain() {
        let mut harness = state_frame_harness(
            StateFrameProperty::Frame {
                granted: vec!["input".to_owned()],
                checked: vec!["audit".to_owned()],
            },
            Vec::new(),
        );
        harness.identity.state_fields = vec!["input".to_owned(), "audit".to_owned()];
        harness.identity.domains = vec![crate::kani::identity::StateFieldDomain {
            field: "input".to_owned(),
            minimum: -3,
            maximum: 7,
        }];
        assert_eq!(
            KaniExecutableHarness::from(&harness).symbolic_arguments(),
            vec![
                SymbolicArgumentBounds {
                    identifier: "input".to_owned(),
                    bounds: SymbolicBounds::Integer {
                        minimum: -3,
                        maximum: 7
                    }
                },
                SymbolicArgumentBounds {
                    identifier: "audit".to_owned(),
                    bounds: SymbolicBounds::Integer {
                        minimum: i64::MIN,
                        maximum: i64::MAX
                    }
                },
            ]
        );
    }
}
