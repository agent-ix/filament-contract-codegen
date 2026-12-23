// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! FR-039: position-preserving access to Contract IR's admitted FR-330 package.

use std::collections::{BTreeMap, BTreeSet};

use filament_exact::{Bounds, Stop, StorageBudget};
use ix_trace_rs::implements;
use serde::Serialize;

use filament_contract_model::{
    CheckedNodeId, CheckedNodeTag, CheckedPackageV2, CheckedSourceMapEntry,
    CompleteLoweringProfileV2, ContractFeatureRecordV1, ContractOccurrenceKeyV1, ContractPackageV1,
    ContractReachedClosureV1, ContractRootViewError, ContractRootViewV1, ContractSourceKeyV1,
    ContractSourceV1, LoweringProfileRef,
};

/// The CG-owned lowering profile for one mixed routed request.
///
/// The driver passes this profile to Contract IR before submitting the single
/// admitted package to negotiation and generation. Its tags cover the built-in
/// scalar, equality and exact-function arms and the `temporal` and `model` tags
/// (a temporal clause's `over` subject is a model-typed node), so a temporal
/// clause lowers and reaches FR-290 negotiation instead of settling as an
/// `Unsupported` record before it. Process providers do not enlarge that set.
/// A lowered scalar with an unbounded operand still receives CG's typed
/// `RequiresBound` refusal from its admitted reached closure.
#[must_use]
#[implements("FR-039-AC-12")]
pub fn routed_contract_lowering_profile() -> CompleteLoweringProfileV2 {
    CompleteLoweringProfileV2 {
        reference: LoweringProfileRef {
            authority: "agent-ix".into(),
            identity: "filament.codegen.routed-contract/v1".into(),
        },
        required_source_selections: Vec::new(),
        supported_tags: BTreeSet::from([
            CheckedNodeTag::ScalarType,
            CheckedNodeTag::CompositeType,
            CheckedNodeTag::BoundedDomain,
            CheckedNodeTag::Value,
            CheckedNodeTag::Expression,
            CheckedNodeTag::Function,
            CheckedNodeTag::Claim,
            CheckedNodeTag::Correspondence,
            CheckedNodeTag::Temporal,
            CheckedNodeTag::Model,
        ]),
        require_bounds: false,
    }
}

/// The role of one root in the exact sequence passed to Contract IR lowering.
///
/// Bound and excluded driver positions retain their original indexes even when
/// context-only roots are interleaved. Excluded and context positions have
/// FR-330 accounting but no backend settlement or generated claim of their own.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ContractRequestPosition {
    /// One original driver request, including repeated requested node IDs.
    DriverItem {
        /// Exact root key of this original driver request.
        node_id: CheckedNodeId,
        /// Caller-authored result occurrence for scalar expressions.
        result_selection: ContractDriverResultSelection,
    },
    /// Accounting-only driver position with no envelope item or generated claim.
    Excluded {
        /// Exact root key retained in admitted accounting.
        node_id: CheckedNodeId,
    },
    /// A root needed to represent the meaning of a driver item.
    ContextRoot {
        /// Exact root key submitted only to represent request context.
        node_id: CheckedNodeId,
    },
}

/// The result occurrence selected by the driver for one request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ContractDriverResultSelection {
    /// This request has no scalar result-context query.
    NotApplicable,
    /// The caller selected this application's own result and optional direct narrow.
    OwnResult {
        /// Exact checked application occurrence.
        application: ContractOccurrenceKeyV1,
        /// Exact checked conversion occurrence, when the result is narrowed.
        conversion: Option<ContractOccurrenceKeyV1>,
    },
}

impl ContractRequestPosition {
    /// The exact root key submitted at this lowering position.
    #[must_use]
    pub fn node_id(&self) -> &CheckedNodeId {
        match self {
            Self::DriverItem { node_id, .. }
            | Self::Excluded { node_id }
            | Self::ContextRoot { node_id } => node_id,
        }
    }
}

/// A mismatch between the driver's request and one admitted package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageRequestError {
    /// The caller's request owner stopped structural identity reconstruction.
    Stopped(Stop),
    /// The supplied source package differs from the admitted package's source identity or lock.
    SourceMismatch {
        /// Source identity and lock recorded by the admitted package.
        expected: Box<ContractSourceV1>,
        /// Source identity and lock supplied by the caller.
        actual: Box<ContractSourceV1>,
    },
    /// The caller supplied a different number of descriptors and request positions.
    ItemPositions {
        /// Number of descriptors.
        items: usize,
        /// Number of request positions.
        positions: usize,
    },
    /// The package has a different number of accounting records.
    Count {
        /// Number of keys the caller requested.
        requested: usize,
        /// Number of admitted accounting records.
        accounted: usize,
    },
    /// An accounting record has a different source-frame structural key.
    Identity {
        /// Position of the disagreement.
        request_index: usize,
        /// Exact key requested by the caller.
        requested: CheckedNodeId,
        /// Exact key in the admitted accounting record.
        accounted: CheckedNodeId,
    },
    /// A lowering root, driver or context, disagrees with IR source-key accounting.
    AccountingIdentity {
        /// Position in the full lowering request.
        accounting_index: usize,
        /// Exact root key passed to lowering.
        requested: CheckedNodeId,
        /// Exact key in admitted FR-330 accounting.
        accounted: CheckedNodeId,
    },
    /// A requested position is outside the admitted accounting.
    Position {
        /// Position outside the admitted accounting.
        request_index: usize,
    },
    /// A generator selected an accounting-only driver position.
    ExcludedDriverIndex {
        /// Original driver request index.
        request_index: usize,
        /// Exact key of the excluded position.
        node_id: CheckedNodeId,
    },
    /// A context root follows an excluded position, so no bound item owns it.
    OrphanContextRoot {
        /// Position in the complete lowering sequence.
        accounting_index: usize,
        /// Exact unowned root key.
        node_id: CheckedNodeId,
    },
    /// The admitted traversal could not reproduce a lowered item's closure.
    ReachedClosure {
        /// Position of the lowered record.
        request_index: usize,
        /// Exact key whose closure failed.
        node_id: CheckedNodeId,
        /// Reader traversal's typed failure.
        cause: Box<ContractRootViewError>,
    },
}

/// The exact admitted FR-330 decision and source occurrences at one request position.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[implements("FR-022-AC-39")]
pub struct AdmittedItemAccounting {
    /// Contract IR's original typed record, including a `Lowered` disposition.
    pub record: ContractFeatureRecordV1,
    /// Exact source occurrences in the admitted request-position source map.
    pub occurrences: Vec<CheckedSourceMapEntry>,
}

/// The admitted meaning and exact available source occurrences for one position.
pub enum PackageItem<'a> {
    /// The root is represented in the package's semantic graph.
    Lowered {
        record: &'a ContractFeatureRecordV1,
        closure: ContractReachedClosureV1<'a>,
        occurrences: &'a [CheckedSourceMapEntry],
    },
    /// The original typed accounting record remains the cause of refusal.
    Refused {
        record: &'a ContractFeatureRecordV1,
        occurrences: &'a [CheckedSourceMapEntry],
    },
}

impl PackageItem<'_> {
    /// Own the record and occurrences once for a public production decision.
    pub fn accounting(&self) -> AdmittedItemAccounting {
        match self {
            Self::Lowered {
                record,
                occurrences,
                ..
            }
            | Self::Refused {
                record,
                occurrences,
            } => AdmittedItemAccounting {
                record: (**record).clone(),
                occurrences: occurrences.to_vec(),
            },
        }
    }
}

/// A checked correspondence between request positions and one admitted package.
pub struct PackageItems<'a> {
    source: &'a CheckedPackageV2,
    package: &'a ContractPackageV1,
    positions: &'a [ContractRequestPosition],
    driver_to_accounting: Vec<usize>,
    bound_driver_indices: Vec<usize>,
    source_key_indices: BTreeMap<&'a CheckedNodeId, usize>,
    source_structural_indices: BTreeMap<CheckedNodeId, usize>,
    original_nodes: BTreeMap<&'a CheckedNodeId, &'a CheckedNodeId>,
    represented_nodes: BTreeMap<&'a CheckedNodeId, &'a CheckedNodeId>,
    original_represented_nodes: BTreeMap<&'a CheckedNodeId, &'a CheckedNodeId>,
}

impl<'a> PackageItems<'a> {
    /// Match every position through its admitted source key before any item can be consumed.
    pub fn new(
        source: &'a CheckedPackageV2,
        package: &'a ContractPackageV1,
        positions: &'a [ContractRequestPosition],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Self, PackageRequestError> {
        let actual = ContractSourceV1 {
            name: source.name().into(),
            lock: source.lock().clone(),
        };
        let expected = &package.wire().package.source;
        if &actual != expected {
            return Err(PackageRequestError::SourceMismatch {
                expected: Box::new(expected.clone()),
                actual: Box::new(actual),
            });
        }
        let accounted = &package.wire().feature_accounting;
        if positions.len() != accounted.len() {
            return Err(PackageRequestError::Count {
                requested: positions.len(),
                accounted: accounted.len(),
            });
        }
        let mut driver_to_accounting = Vec::new();
        let mut bound_driver_indices = Vec::new();
        let source_key_indices: BTreeMap<_, _> = package
            .wire()
            .source_keys
            .iter()
            .enumerate()
            .map(|(index, key)| (key, index))
            .collect();
        let source_structural_indices = (0..package.wire().source_keys.len())
            .filter_map(|index| {
                package
                    .source_key_at(index)
                    .map(|key| (key.structural_key().clone(), index))
            })
            .collect();
        let mut after_excluded = false;
        for (accounting_index, (position, record)) in positions.iter().zip(accounted).enumerate() {
            let requested = ContractSourceKeyV1::from_v2_request(source, position.node_id());
            let accounted = source_key_indices
                .get(record.node_id())
                .copied()
                .and_then(|index| package.source_key_at(index));
            if requested.is_none() || requested != accounted {
                return Err(PackageRequestError::AccountingIdentity {
                    accounting_index,
                    requested: position.node_id().clone(),
                    accounted: record.node_id().clone(),
                });
            }
            match position {
                ContractRequestPosition::DriverItem { .. } => {
                    bound_driver_indices.push(driver_to_accounting.len());
                    driver_to_accounting.push(accounting_index);
                    after_excluded = false;
                }
                ContractRequestPosition::Excluded { .. } => {
                    driver_to_accounting.push(accounting_index);
                    after_excluded = true;
                }
                ContractRequestPosition::ContextRoot { node_id } if after_excluded => {
                    return Err(PackageRequestError::OrphanContextRoot {
                        accounting_index,
                        node_id: node_id.clone(),
                    });
                }
                ContractRequestPosition::ContextRoot { .. } => {}
            }
        }
        let output_frame = match fsl_package::wire_id::WireGraph::new(
            package
                .wire()
                .semantic_graph
                .nodes
                .iter()
                .map(|node| &node.node_id),
            bounds,
            storage,
        ) {
            Ok(frame) => Some(frame),
            Err(fsl_package::wire_id::WireIdError::Stopped(stop)) => {
                return Err(PackageRequestError::Stopped(stop));
            }
            Err(_) => None,
        };
        let source_frame = match fsl_package::wire_id::WireGraph::new(
            source
                .resolved_graph()
                .nodes
                .iter()
                .map(|node| &node.node_id),
            bounds,
            storage,
        ) {
            Ok(frame) => Some(frame),
            Err(fsl_package::wire_id::WireIdError::Stopped(stop)) => {
                return Err(PackageRequestError::Stopped(stop));
            }
            Err(_) => None,
        };
        let represented_nodes: BTreeMap<_, _> = source
            .resolved_graph()
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let key = source_frame.as_ref()?.keys().get(index)?;
                let position = usize::try_from(output_frame.as_ref()?.index_of(key)?).ok()?;
                Some((
                    &node.node_id,
                    &package.wire().semantic_graph.nodes.get(position)?.node_id,
                ))
            })
            .collect();
        let original_represented_nodes = represented_nodes
            .iter()
            .map(|(source, output)| (*output, *source))
            .collect();
        Ok(Self {
            source,
            package,
            positions,
            driver_to_accounting,
            bound_driver_indices,
            source_key_indices,
            source_structural_indices,
            represented_nodes,
            original_represented_nodes,
            original_nodes: source
                .resolved_graph()
                .nodes
                .iter()
                .filter_map(|node| {
                    source
                        .structural_key(&node.node_id)
                        .map(|key| (key, &node.node_id))
                })
                .collect(),
        })
    }

    /// Resolve a caller's authenticated V2 node identity into the admitted V1 frame.
    pub fn accounted_node(&self, node_id: &CheckedNodeId) -> Option<&'a CheckedNodeId> {
        let key = ContractSourceKeyV1::from_v2_request(self.source, node_id)?;
        let index = self.source_structural_indices.get(key.structural_key())?;
        self.package.wire().source_keys.get(*index)
    }

    /// Compare two FSL keys through their owning admitted V2 frame.
    pub fn same_source_node(&self, left: &CheckedNodeId, right: &CheckedNodeId) -> bool {
        ContractSourceKeyV1::from_v2_request(self.source, left)
            .zip(ContractSourceKeyV1::from_v2_request(self.source, right))
            .is_some_and(|(left, right)| left == right)
    }

    /// Resolve a V2 request into the represented output-graph frame.
    pub fn represented_node(&self, request: &CheckedNodeId) -> Option<&'a CheckedNodeId> {
        self.represented_nodes.get(request).copied()
    }

    /// Translate a represented graph identity into its authenticated V2 frame.
    pub fn original_represented_node(&self, node: &CheckedNodeId) -> Option<&'a CheckedNodeId> {
        self.original_represented_nodes.get(node).copied()
    }

    /// Translate a resolved structural identity into its authenticated V2 frame.
    pub fn original_structural_node(&self, node: &CheckedNodeId) -> Option<&'a CheckedNodeId> {
        self.original_nodes.get(node).copied()
    }

    /// Translate a retained accounting identity through its own source table.
    pub fn original_node(&self, accounted: &CheckedNodeId) -> Option<&'a CheckedNodeId> {
        let index = self.source_key_indices.get(accounted)?;
        let key = self.package.source_key_at(*index)?;
        self.original_nodes.get(key.structural_key()).copied()
    }

    /// Number of positions with their own envelope item.
    pub fn bound_count(&self) -> usize {
        self.bound_driver_indices.len()
    }

    /// Driver index associated with one FR-331 envelope item.
    pub fn bound_driver_index(&self, envelope_index: usize) -> Option<usize> {
        self.bound_driver_indices.get(envelope_index).copied()
    }

    /// Original driver indexes for FR-331 items in envelope order.
    pub fn bound_driver_indices(&self) -> &[usize] {
        &self.bound_driver_indices
    }

    /// Exact key when this original driver position is accounting-only.
    pub fn excluded_node(&self, request_index: usize) -> Option<&'a CheckedNodeId> {
        let accounting_index = *self.driver_to_accounting.get(request_index)?;
        match self.positions.get(accounting_index)? {
            ContractRequestPosition::Excluded { node_id } => Some(node_id),
            ContractRequestPosition::DriverItem { .. }
            | ContractRequestPosition::ContextRoot { .. } => None,
        }
    }

    /// Exact key of one driver request, independently of context-root order.
    pub fn driver_node(&self, request_index: usize) -> Option<&'a CheckedNodeId> {
        let accounting_index = *self.driver_to_accounting.get(request_index)?;
        self.positions
            .get(accounting_index)
            .map(ContractRequestPosition::node_id)
    }

    /// Accounting slot for one bound driver; context roots may occupy slots
    /// between drivers, so the driver index is not the accounting index.
    pub fn accounting_index(&self, request_index: usize) -> Result<usize, PackageRequestError> {
        self.bound_driver_node(request_index)?;
        self.driver_to_accounting
            .get(request_index)
            .copied()
            .ok_or(PackageRequestError::Position { request_index })
    }

    /// Exact key only for a bound driver position; refuse excluded indexes before generation.
    pub fn bound_driver_node(
        &self,
        request_index: usize,
    ) -> Result<&'a CheckedNodeId, PackageRequestError> {
        if let Some(node_id) = self.excluded_node(request_index) {
            return Err(PackageRequestError::ExcludedDriverIndex {
                request_index,
                node_id: node_id.clone(),
            });
        }
        self.driver_node(request_index)
            .ok_or(PackageRequestError::Position { request_index })
    }

    /// Caller-authored result selection for one driver position.
    pub fn result_selection(
        &self,
        request_index: usize,
    ) -> Option<&'a ContractDriverResultSelection> {
        let accounting_index = *self.driver_to_accounting.get(request_index)?;
        match self.positions.get(accounting_index)? {
            ContractRequestPosition::DriverItem {
                result_selection, ..
            } => Some(result_selection),
            ContractRequestPosition::Excluded { .. }
            | ContractRequestPosition::ContextRoot { .. } => None,
        }
    }

    /// Whether the selected conversion root belongs to this driver's
    /// contiguous context span, before the next driver position.
    pub fn has_context_root(&self, request_index: usize, node_id: &CheckedNodeId) -> bool {
        let Some(accounting_index) = self.driver_to_accounting.get(request_index).copied() else {
            return false;
        };
        self.positions[accounting_index + 1..]
            .iter()
            .take_while(|position| matches!(position, ContractRequestPosition::ContextRoot { .. }))
            .any(|position| position.node_id() == node_id)
    }

    /// Return the exact admitted outcome at one request position.
    pub fn at(
        &self,
        request_index: usize,
        node_id: &CheckedNodeId,
    ) -> Result<PackageItem<'a>, PackageRequestError> {
        self.bound_driver_node(request_index)?;
        let accounting_index = *self
            .driver_to_accounting
            .get(request_index)
            .ok_or(PackageRequestError::Position { request_index })?;
        let wire = self.package.wire();
        let record = wire
            .feature_accounting
            .get(accounting_index)
            .ok_or(PackageRequestError::Position { request_index })?;
        let requested = ContractSourceKeyV1::from_v2_request(self.source, node_id);
        let accounted = self
            .source_key_indices
            .get(record.node_id())
            .and_then(|index| self.package.source_key_at(*index));
        if requested.is_none() || requested != accounted {
            return Err(PackageRequestError::Identity {
                request_index,
                requested: node_id.clone(),
                accounted: record.node_id().clone(),
            });
        }
        // The sole IR reader guarantees source-map alignment with accounting.
        let occurrences = wire.source_map.requested_items[accounting_index]
            .occurrences
            .as_slice();
        match record {
            ContractFeatureRecordV1::Lowered { node_id } => {
                let source_key = self
                    .source_key_indices
                    .get(node_id)
                    .and_then(|index| self.package.source_key_at(*index))
                    .ok_or_else(|| PackageRequestError::ReachedClosure {
                        request_index,
                        node_id: node_id.clone(),
                        cause: Box::new(ContractRootViewError::Inconsistent),
                    })?;
                let view = self.package.reached_closure(&source_key).map_err(|cause| {
                    PackageRequestError::ReachedClosure {
                        request_index,
                        node_id: node_id.clone(),
                        cause: Box::new(cause),
                    }
                })?;
                let ContractRootViewV1::Lowered(closure) = view else {
                    return Err(PackageRequestError::ReachedClosure {
                        request_index,
                        node_id: node_id.clone(),
                        cause: Box::new(ContractRootViewError::Inconsistent),
                    });
                };
                Ok(PackageItem::Lowered {
                    record,
                    closure,
                    occurrences,
                })
            }
            ContractFeatureRecordV1::Unsupported { .. }
            | ContractFeatureRecordV1::RequiresBound { .. }
            | ContractFeatureRecordV1::InvalidInput { .. }
            | ContractFeatureRecordV1::Failed { .. }
            | ContractFeatureRecordV1::InvalidBody { .. }
            | ContractFeatureRecordV1::BodyIncomplete { .. } => Ok(PackageItem::Refused {
                record,
                occurrences,
            }),
        }
    }
}
