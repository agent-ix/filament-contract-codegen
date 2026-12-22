//! Borrowed checked terms and keyed nodes shared by oracle consumers.

use filament_contract_model::{
    ApplicationOperator, CheckedJson, CheckedNodeId, CheckedPackageV2, CheckedSemanticNodeV2,
    CheckedTerm, ContractPackageV1,
};

pub trait GraphBody: Sized {
    type Owner;

    fn nodes(owner: &Self::Owner) -> &[CheckedSemanticNodeV2<Self>];
    fn node<'a>(
        owner: &'a Self::Owner,
        ordered: &[&'a CheckedSemanticNodeV2<Self>],
        key: &CheckedNodeId,
    ) -> Option<&'a CheckedSemanticNodeV2<Self>>;
    fn term<'a>(owner: &'a Self::Owner, key: &CheckedNodeId) -> Option<&'a CheckedTerm>;
}

impl GraphBody for CheckedJson {
    type Owner = ContractPackageV1;

    fn nodes(owner: &Self::Owner) -> &[CheckedSemanticNodeV2<Self>] {
        &owner.wire().semantic_graph.nodes
    }

    fn node<'a>(
        owner: &'a Self::Owner,
        _: &[&'a CheckedSemanticNodeV2<Self>],
        key: &CheckedNodeId,
    ) -> Option<&'a CheckedSemanticNodeV2<Self>> {
        owner.node(key)
    }

    fn term<'a>(owner: &'a Self::Owner, key: &CheckedNodeId) -> Option<&'a CheckedTerm> {
        owner.term(key)
    }
}

impl GraphBody for CheckedTerm {
    type Owner = CheckedPackageV2;

    fn nodes(owner: &Self::Owner) -> &[CheckedSemanticNodeV2<Self>] {
        &owner.resolved_graph().nodes
    }

    fn node<'a>(
        _: &'a Self::Owner,
        ordered: &[&'a CheckedSemanticNodeV2<Self>],
        key: &CheckedNodeId,
    ) -> Option<&'a CheckedSemanticNodeV2<Self>> {
        ordered
            .binary_search_by(|node| node.node_id.cmp(key))
            .ok()
            .and_then(|position| ordered.get(position).copied())
    }

    fn term<'a>(owner: &'a Self::Owner, key: &CheckedNodeId) -> Option<&'a CheckedTerm> {
        owner.term(key)
    }
}

/// A view of one admitted lowered package, retaining the consumers' key-ordered walks.
/// Keyed queries use the IR owner's retained index rather than rebuilding a node map.
pub struct CheckedGraph<'a, Body: GraphBody = CheckedJson> {
    package: Package<'a, Body>,
    ordered: Vec<&'a CheckedSemanticNodeV2<Body>>,
    keys: std::sync::Arc<std::collections::BTreeMap<CheckedNodeId, filament_exact::NodeKey>>,
}

/// Failure while building a structural frame for one admitted graph.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CheckedGraphError {
    /// The caller-owned execution bounds stopped frame construction.
    Stopped(filament_exact::Stop),
    /// The admitted graph could not produce a structural frame.
    Refused,
}

enum Package<'a, Body: GraphBody> {
    Owner(&'a Body::Owner),
    #[cfg(test)]
    Fixture(Vec<(&'a CheckedNodeId, &'a fixture::Node<Body>)>),
}

impl<'a> CheckedGraph<'a, CheckedJson> {
    /// Borrow the admitted package and order its node references once.
    pub fn new(
        package: &'a ContractPackageV1,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<Self, CheckedGraphError> {
        let mut ordered: Vec<_> = CheckedJson::nodes(package).iter().collect();
        ordered.sort_unstable_by(|left, right| left.node_id.cmp(&right.node_id));
        Ok(Self {
            package: Package::Owner(package),
            keys: frame_keys(
                CheckedJson::nodes(package).iter().map(|node| &node.node_id),
                bounds,
                storage,
            )?,
            ordered,
        })
    }

    /// Borrow an original admitted source for generators that inspect its full graph.
    /// The source exposes keyed terms but no public keyed-node accessor, so the
    /// same ordered references also support binary node lookup in this case.
    pub fn from_checked(
        package: &'a CheckedPackageV2,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<CheckedGraph<'a, CheckedTerm>, CheckedGraphError> {
        Self::from_checked_with_node_visit(package, bounds, storage, || {})
    }

    /// Keep a caller's test observer attached to each actual source-node visit.
    pub fn from_checked_with_node_visit(
        package: &'a CheckedPackageV2,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
        mut visit: impl FnMut(),
    ) -> Result<CheckedGraph<'a, CheckedTerm>, CheckedGraphError> {
        let mut ordered: Vec<_> = CheckedTerm::nodes(package)
            .iter()
            .inspect(|_| visit())
            .collect();
        ordered.sort_unstable_by(|left, right| left.node_id.cmp(&right.node_id));
        Ok(CheckedGraph {
            package: Package::Owner(package),
            keys: frame_keys(
                CheckedTerm::nodes(package).iter().map(|node| &node.node_id),
                bounds,
                storage,
            )?,
            ordered,
        })
    }
}

fn frame_keys<'a>(
    ids: impl Iterator<Item = &'a CheckedNodeId>,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<
    std::sync::Arc<std::collections::BTreeMap<CheckedNodeId, filament_exact::NodeKey>>,
    CheckedGraphError,
> {
    let ids = ids.collect::<Vec<_>>();
    let graph = fsl_package::wire_id::WireGraph::new(ids.iter().copied(), bounds, storage)
        .map_err(|error| match error {
            fsl_package::wire_id::WireIdError::Stopped(stop) => CheckedGraphError::Stopped(stop),
            _ => CheckedGraphError::Refused,
        })?;
    let keys = ids
        .into_iter()
        .cloned()
        .zip(graph.keys().iter().cloned())
        .collect();
    Ok(std::sync::Arc::new(keys))
}

impl<'a, Body: GraphBody> CheckedGraph<'a, Body> {
    /// Structural keys are resolved once in this graph's own index frame.
    pub fn node_keys(
        &self,
    ) -> std::sync::Arc<std::collections::BTreeMap<CheckedNodeId, filament_exact::NodeKey>> {
        std::sync::Arc::clone(&self.keys)
    }

    /// The represented node selected by its complete admitted key.
    pub fn node(&self, key: &CheckedNodeId) -> Option<&'a CheckedSemanticNodeV2<Body>> {
        match self.package {
            Package::Owner(package) => Body::node(package, &self.ordered, key),
            #[cfg(test)]
            Package::Fixture(ref nodes) => nodes
                .binary_search_by(|(candidate, _)| (*candidate).cmp(key))
                .ok()
                .and_then(|position| nodes.get(position).map(|(_, node)| &node.metadata)),
        }
    }

    /// The IR owner's retained typed body of that same node.
    pub fn term(&self, key: &CheckedNodeId) -> Option<&'a CheckedTerm> {
        match self.package {
            Package::Owner(package) => Body::term(package, key),
            #[cfg(test)]
            Package::Fixture(ref nodes) => {
                let position = nodes
                    .binary_search_by(|(candidate, _)| (*candidate).cmp(key))
                    .ok()?;
                let node: &'a fixture::Node<Body> = nodes.get(position)?.1;
                node.body.as_ref()
            }
        }
    }

    /// Iterate in the same key order as the consumers' former node maps.
    pub fn nodes(&self) -> impl Iterator<Item = &'a CheckedSemanticNodeV2<Body>> + '_ {
        self.ordered.iter().copied()
    }

    /// The represented node count, including nodes without a body.
    pub fn len(&self) -> usize {
        self.ordered.len()
    }

    /// Whether this graph represents no nodes.
    pub fn is_empty(&self) -> bool {
        self.ordered.is_empty()
    }

    /// Arguments in the admitted application's original source order.
    pub fn arguments(&self, key: &CheckedNodeId) -> Option<&'a [CheckedTerm]> {
        match self.term(key)? {
            CheckedTerm::Application { arguments, .. } => Some(arguments),
            _ => None,
        }
    }

    /// The owner's closed application class, without a wire-string decode.
    pub fn operator(&self, key: &CheckedNodeId) -> Option<ApplicationOperator> {
        match self.term(key)? {
            CheckedTerm::Application { operator, .. } => Some(*operator),
            _ => None,
        }
    }
}

/// Diagnostic spelling of the owner's closed variant, never a dispatch input.
pub fn term_name(term: &CheckedTerm) -> &'static str {
    match term {
        CheckedTerm::Literal { .. } => "literal",
        CheckedTerm::Reference { .. } => "reference",
        CheckedTerm::Application { .. } => "application",
        CheckedTerm::Aggregate { .. } => "aggregate",
        CheckedTerm::Binding { .. } => "binding",
        CheckedTerm::DependencyReference { .. } => "dependency_reference",
        CheckedTerm::Frame { .. } => "frame",
        CheckedTerm::AbstractionRelation { .. } => "abstraction_relation",
        CheckedTerm::Refinement { .. } => "refinement",
        CheckedTerm::ExtensionForm { .. } => "extension_form",
        CheckedTerm::OperationAnchorBody(_) => "operation_anchor_body",
        CheckedTerm::NominalBody(_) => "nominal_body",
        CheckedTerm::ImplementationGuarantee { .. } => "implementation_guarantee",
        CheckedTerm::ComponentComposition { .. } => "component_composition",
        CheckedTerm::ModelCorrespondence { .. } => "model_correspondence",
        CheckedTerm::StepRead { .. } => "step_read",
        CheckedTerm::StepIdentityType { .. } => "step_identity_type",
    }
}

/// Private damaged-graph controls construct typed terms explicitly. They do not
/// decode JSON or manufacture an admitted package, and carry no admission credit.
#[cfg(test)]
pub mod fixture {
    use super::*;

    #[derive(Clone)]
    pub struct Node<Body: GraphBody = CheckedTerm> {
        pub metadata: CheckedSemanticNodeV2<Body>,
        pub body: Option<CheckedTerm>,
    }

    impl Node<CheckedTerm> {
        pub fn new(metadata: CheckedSemanticNodeV2, body: Option<CheckedTerm>) -> Self {
            let mut node = Self { metadata, body };
            node.sync_body();
            node
        }

        pub fn from_admitted(metadata: &CheckedSemanticNodeV2, body: Option<&CheckedTerm>) -> Self {
            Self {
                metadata: metadata.clone(),
                body: body.cloned(),
            }
        }

        pub fn sync_body(&mut self) {
            if let Some(body) = &self.body {
                self.metadata.body = body.clone();
            }
        }
    }

    impl<Body: GraphBody> std::ops::Deref for Node<Body> {
        type Target = CheckedSemanticNodeV2<Body>;

        fn deref(&self) -> &Self::Target {
            &self.metadata
        }
    }

    impl<Body: GraphBody> std::ops::DerefMut for Node<Body> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.metadata
        }
    }

    impl<'a> FromIterator<(&'a CheckedNodeId, &'a Node)> for CheckedGraph<'a, CheckedTerm> {
        fn from_iter<T: IntoIterator<Item = (&'a CheckedNodeId, &'a Node)>>(input: T) -> Self {
            let unique: std::collections::BTreeMap<_, _> = input.into_iter().collect();
            let nodes: Vec<_> = unique.into_iter().collect();
            let ordered = nodes.iter().map(|(_, node)| &node.metadata).collect();
            let bounds = filament_exact::Bounds::new(
                fsl_foundation::setting::default_value_limits(),
                filament_exact::Cancel::new(),
            );
            let storage = filament_exact::StorageBudget::new(
                filament_exact::StorageClass::Workspace,
                1 << 24,
            );
            Self {
                keys: std::sync::Arc::new(
                    nodes
                        .iter()
                        .filter_map(|(id, _)| {
                            fsl_package::wire_id::structural_key(id, &bounds, &storage)
                                .ok()
                                .map(|key| ((*id).clone(), key))
                        })
                        .collect(),
                ),
                package: Package::Fixture(nodes),
                ordered,
            }
        }
    }
}

#[cfg(test)]
mod tests;
