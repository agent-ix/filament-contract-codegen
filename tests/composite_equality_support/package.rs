//! Admitted CheckedPackage V2 fixtures for composite/structural equality
//! generation (FR-018).
//!
//! Built on the same `tests/checked_package_support/base.rs` base as
//! `exact_scalar_support::package`, with `scalar_type`, `composite_type`,
//! `bounded_domain` and `expression` nodes appended under readable
//! zero-padded keys. Composite/collection bodies use the encoding
//! `filament_contract_codegen::composite_equality` documents: `record` and
//! `tuple` as an `aggregate` of `binding`/`reference` terms, `option` as a
//! one-member `aggregate` of a `reference`, `sequence`/`set`/`bag`/
//! `ordered_set` as one element `reference`, with collection bounds carried by
//! a separate `bounded_domain` node. `collection_bounds` uses two canonical
//! decimal `integer`
//! literals.

#![allow(dead_code)] // Each test binary uses a different subset.

use std::collections::BTreeSet;

use filament_contract_codegen::{
    CompositeEqualityItem, EqualityOperandDescriptor, EqualityOperatorKind,
};
use filament_contract_model::{
    CheckedNodeId, CheckedNodePathSegment, CheckedPackageEvidence, CheckedPackageReadLimits,
    CheckedPackageV2, CheckedPackageV2ReadResult,
};
use serde_json::{json, Value};

#[path = "../checked_package_support/rekey.rs"]
mod rekey;
#[path = "../checked_package_support/temporal.rs"]
mod temporal;

/// Resolves the base fixture's authored paths under the imported package's name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixtureIds {
    package_name: Box<str>,
    /// Nodes the fixture re-identified after authoring, as (resolved authored ID, new ID).
    renames: Vec<(CheckedNodeId, CheckedNodeId)>,
}

impl FixtureIds {
    fn for_wire(wire: &Value) -> Self {
        Self {
            package_name: wire["name"].as_str().expect("fixture package name").into(),
            renames: Vec::new(),
        }
    }

    /// Record that the fixture submitted `to` where the authored `from` resolves, wherever the
    /// ID occurs, including as a path segment of another node's ID.
    pub fn renamed(mut self, from: &CheckedNodeId, to: CheckedNodeId) -> Self {
        let from = self.resolve(from);
        self.renames.push((from, to));
        self
    }

    /// Resolve a fixture node while preserving IDs already owned by the imported package.
    pub fn resolve(&self, node: &CheckedNodeId) -> CheckedNodeId {
        let mut node = node.clone();
        if node.package.as_ref() == BASE_PACKAGE_NAME {
            node.package = self.package_name.clone().into();
        }
        for segment in &mut node.path {
            if let CheckedNodePathSegment::Node(child) = segment {
                *std::sync::Arc::make_mut(child) = self.resolve(child);
            }
        }
        for (from, to) in &self.renames {
            if &node == from {
                return to.clone();
            }
            let renamed_child = node.path.iter().any(|segment| {
                matches!(segment, CheckedNodePathSegment::Node(child) if child.as_ref() == from)
            });
            if renamed_child {
                for segment in &mut node.path {
                    if let CheckedNodePathSegment::Node(child) = segment {
                        if child.as_ref() == from {
                            *std::sync::Arc::make_mut(child) = to.clone();
                        }
                    }
                }
            }
        }
        node
    }

    /// Resolve fixture references in a JSON term submitted with the imported wire.
    pub fn resolve_value(&self, value: &mut Value) {
        match value {
            Value::Object(object) => {
                if object.get("package") == Some(&json!(BASE_PACKAGE_NAME))
                    && object.contains_key("path")
                    && object.contains_key("ordinal")
                {
                    object.insert("package".to_owned(), json!(self.package_name));
                }
                for child in object.values_mut() {
                    self.resolve_value(child);
                }
            }
            Value::Array(items) => {
                for child in items {
                    self.resolve_value(child);
                }
            }
            _ => {}
        }
    }
}

#[path = "codes.rs"]
mod codes;
pub use codes::*;

/// The base package's enum declaration path.
pub fn enum_type_path() -> String {
    base_node_ids().enum_type
}

pub fn enum_type_id() -> CheckedNodeId {
    id(&enum_type_path())
}

pub fn id(path: &str) -> CheckedNodeId {
    serde_json::from_value(node_ref(path)).expect("fixture node id")
}

/// Each fixture code is a producer-assigned source path, independent of its body.
pub fn code_id(code: u32) -> CheckedNodeId {
    id(&key(code))
}

/// Give numeric fixture codes source-name segments accepted by IR's identifier grammar.
fn authored_path(path: &str) -> Vec<String> {
    path.split('/')
        .map(|segment| {
            if segment.bytes().all(|byte| byte.is_ascii_digit()) {
                format!("n{segment}")
            } else {
                segment.to_owned()
            }
        })
        .collect()
}

fn node_ref(path: &str) -> Value {
    if path == key(REFERENCE_MODEL_ROOT) {
        json!({"package": REFERENCE_MODEL, "path": ["model", "model_root", REFERENCE_MODEL], "ordinal": 0})
    } else if path == key(REFERENCE_OBJECT_TYPE) {
        json!({"package": REFERENCE_MODEL, "path": ["model", "object_type", REFERENCE_OBJECT], "ordinal": 0})
    } else {
        json!({"package": BASE_PACKAGE_NAME, "path": authored_path(path), "ordinal": 0})
    }
}

pub fn reference(code: u32) -> Value {
    json!({"term": "reference", "target": node_ref(&key(code))})
}

pub fn binding(name: &str, code: u32) -> Value {
    json!({"term": "binding", "name": name, "value": reference(code)})
}

/// A bound-body member in checked-package v2's shape (FR-322): a `binding` term naming the
/// member and carrying its literal, not the bare literal.
pub fn bound_member(name: &str, value: Value) -> Value {
    json!({"term": "binding", "name": name, "value": value})
}

pub fn aggregate(members: Vec<Value>) -> Value {
    json!({"term": "aggregate", "members": members})
}

/// The corpus's own scalar-type node for a literal `value_kind`. Contract IR
/// requires `literal.type` as a member and validates only that it
/// resolves to a real node (FR-038-AC-17); every literal this module builds
/// types itself by kind, matching the base package's convention
/// (`literal.type` == the node's own `semantic_type`).
fn literal_type(kind: &str) -> String {
    match kind {
        "boolean" => key(T_BOOLEAN),
        "integer" => key(T_INTEGER),
        "text" => key(T_TEXT),
        other => panic!("no corpus scalar type registered for literal kind {other}"),
    }
}

pub fn literal(kind: &str, value: &str) -> Value {
    json!({
        "term": "literal",
        "type": node_ref(&literal_type(kind)),
        "value_kind": kind,
        "value": value,
    })
}

pub fn integer_literal(value: i64) -> Value {
    literal("integer", &value.to_string())
}

/// Contract IR (FR-038-AC-17) requires `application.operation`
/// and `application.result_type` as members; Contract IR's
/// `validate_operations` checks `operation` against the checked-operation
/// catalog `filament-verification-contracts` publishes, so `operation` must name a real catalogued identity, not an opaque
/// placeholder. `operation` is still not read by this crate's own
/// generators (they classify a body by `term`/`operator`/`arguments` and the
/// request item's own descriptor, never by `operation`), so which
/// catalogued identity is used is otherwise irrelevant to what this crate
/// generates; `result_type` names the caller's own declared node type, a
/// node every caller of this helper has already registered via
/// `corpus_package`.
fn application(operator: &str, operation: Value, result_type: u32, arguments: Vec<Value>) -> Value {
    json!({
        "term": "application",
        "operator": operator,
        "operation": operation,
        "result_type": node_ref(&key(result_type)),
        "arguments": arguments,
    })
}

/// The operand family (FR-322 operation catalog) of a corpus type node, by code: what
/// Contract IR resolves for a `literal` operand typed by that node.
fn family_of(code: u32) -> &'static str {
    match code {
        T_BOOLEAN => "boolean",
        T_INTEGER | T_INTEGER_BOUNDED => "integer",
        T_TEXT => "text",
        T_FLOAT64 => "structural",
        T_DECIMAL_SMALL | T_DECIMAL_WIDE => "decimal",
        T_RATIONAL_NARROW | T_RATIONAL_WIDE | T_RATIONAL_INT => "rational",
        R_POINT | R_FLOAT | R_DUP | R_SELF | R_PAIR_OF_POINTS | R_WITH_REF | R_TREE_CYCLE => {
            "structural"
        }
        SEQ_R_FLOAT | SEQ_INT | CB_SMALL | CB_INT | TUP_PAIR | OPT_INT | OPT_SELF
        | SEQ_TREE_CYCLE => "structural",
        REF_TYPE => "reference",
        other => panic!("no operand family registered for corpus type code {other}"),
    }
}

/// The `filament.op.<family>.eq` operation FR-093's `Equality` row lowers an equality over
/// `family` operands to: Contract IR checks every operand's family against the operation's
/// declared operands, so the identity must match the operands' own type. `text` carries its
/// `text_profile` law and mode, selected by [`PackageBuilder::select_definition`]; `structural`
/// carries no leaves here, see [`operation_for`].
fn equality_operation(family: &str) -> Value {
    let plain = |identity: &str| {
        json!({
            "identity": identity,
            "laws": [],
            "mode": null,
            "member": null,
            "leaves": [],
        })
    };
    match family {
        "text" => json!({
            "identity": "filament.op.text.eq",
            "laws": [{"role": "text_profile", "definition": text_profile_definition()}],
            "mode": {"kind": "text_profile", "value": "nfc"},
            "member": null,
            "leaves": [],
        }),
        other => plain(&format!("filament.op.{other}.eq")),
    }
}

/// The equality operation for operands of type `code`. A structural equality lists one leaf
/// per `text` leaf of the compared type (FR-322), each with the `text_profile` law and mode, and
/// none for a type with no text; Contract IR counts them against the type.
fn operation_for(code: u32) -> Value {
    let family = family_of(code);
    let mut operation = equality_operation(family);
    if family == "structural" {
        operation["leaves"] = match code {
            // `Tuple<Int, Text>`: the one text leaf is position 1.
            TUP_PAIR => json!([{
                "path": ["position:1"],
                "laws": [{"role": "text_profile", "definition": text_profile_definition()}],
                "mode": {"kind": "text_profile", "value": "nfc"},
            }]),
            _ => json!([]),
        };
    }
    operation
}

/// The catalog's `text_profile` law definition, read from the catalog's home.
fn text_profile_definition() -> Value {
    let catalog: Value = serde_json::from_str(
        filament_verification_contracts::operation_catalog::CHECKED_OPERATION_CATALOG_V1,
    )
    .expect("the operation catalog is JSON");
    catalog["law_roles"]["text_profile"][0].clone()
}

/// The first code of the parameter nodes: one `value`/`parameter` node per operand type, at
/// `PARAMETER_BASE + <type code>`.
const PARAMETER_BASE: u32 = 3000;
/// The parameter typed by the base package's enum declaration, which has no corpus code.
const ENUM_PARAMETER: u32 = 3999;
/// The first code of the `convert` nodes [`PackageBuilder::converting_equality`] adds: the
/// conversion for equality node `code` is node `CONVERSION_BASE + code`.
const CONVERSION_BASE: u32 = 4000;
/// The operand types a corpus equality compares, each of which gets a parameter node.
const PARAMETER_TYPES: [u32; 18] = [
    T_INTEGER,
    T_INTEGER_BOUNDED,
    T_TEXT,
    T_DECIMAL_SMALL,
    T_DECIMAL_WIDE,
    T_RATIONAL_NARROW,
    T_RATIONAL_WIDE,
    T_RATIONAL_INT,
    R_POINT,
    R_DUP,
    R_SELF,
    R_PAIR_OF_POINTS,
    R_WITH_REF,
    SEQ_R_FLOAT,
    SEQ_INT,
    TUP_PAIR,
    OPT_INT,
    REF_TYPE,
];

/// The code of the parameter node typed by `type_code`.
fn parameter_code(type_code: u32) -> u32 {
    PARAMETER_BASE + type_code
}

/// The body FSL emits for a parameter's `value` node (form `parameter`): an `aggregate` of its
/// `name` (a `text` literal) and its `level` (an `integer` literal) as `binding` members.
fn parameter_body(name: &str) -> Value {
    aggregate(vec![
        bound_member("name", literal("text", name)),
        bound_member("level", integer_literal(0)),
    ])
}

/// A reference to a node at its producer-assigned path.
fn reference_to(path: &str) -> Value {
    json!({"term": "reference", "target": node_ref(path)})
}

/// A `reference` operand to the parameter typed by `type_code`. FSL keys every operand as its
/// own node and puts a `reference` to it in the equality's `arguments`; the generator reads the
/// operand's type from that node, and Contract IR resolves its family from the node's
/// `semantic_type`.
fn operand(type_code: u32) -> Value {
    reference(parameter_code(type_code))
}

/// A Boolean equality over two declared parameter references. The application's result type
/// agrees with its containing expression; distinct expressions use distinct operand nodes.
pub fn binary_body(left_type: u32, right_type: u32) -> Value {
    application(
        "binary",
        operation_for(left_type),
        T_BOOLEAN,
        vec![operand(left_type), operand(right_type)],
    )
}

/// [`binary_body`] over two operands of the base package's `Example.Phase` enum, which has no
/// corpus code: its own `filament.op.enum.eq` is the operation.
pub fn binary_body_enum() -> Value {
    application(
        "binary",
        equality_operation("enum"),
        T_BOOLEAN,
        vec![reference(ENUM_PARAMETER), reference(ENUM_PARAMETER)],
    )
}

/// The body of a `filament.op.numeric.convert` application: `argument` converted to `target`,
/// with FSL's `type_argument` member naming the `target` type node as its declaration.
fn convert_body(argument: Value, target: u32) -> Value {
    application(
        "convert",
        json!({
            "identity": "filament.op.numeric.convert",
            "laws": [],
            "mode": null,
            "member": {"kind": "type_argument", "declaration": node_ref(&key(target))},
            "leaves": [],
        }),
        target,
        vec![argument],
    )
}

/// FR-322's application-node dependency join for `body`: every `reference` target and every
/// operation member `declaration` of an `application` term, deduplicated in ID order.
/// `result_type` and a `literal`'s own `type` are not dependencies.
fn application_dependencies(body: &Value) -> Vec<CheckedNodeId> {
    fn walk(value: &Value, targets: &mut BTreeSet<CheckedNodeId>) {
        match value {
            Value::Object(map) => {
                match map.get("term").and_then(Value::as_str) {
                    Some("reference") => {
                        if let Ok(target) = serde_json::from_value(map["target"].clone()) {
                            targets.insert(target);
                        }
                    }
                    Some("application") => {
                        if let Ok(target) = serde_json::from_value(
                            map["operation"]["member"]["declaration"].clone(),
                        ) {
                            targets.insert(target);
                        }
                    }
                    _ => {}
                }
                for member in map.values() {
                    walk(member, targets);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, targets)),
            _ => {}
        }
    }
    let mut targets = BTreeSet::new();
    walk(body, &mut targets);
    targets.into_iter().collect()
}

/// Contract IR (FR-208 `DeclarationTagRules`/`DeclarationOccurrenceRule`)
/// forbids `declaration` on `expression`/`relation`/`state`/`temporal`/
/// `correspondence` nodes and on `value`/`enum_value` and `value`/`parameter` nodes (FSL emits a
/// parameter with no declaration), and otherwise requires it exactly when the node carries a
/// `declaration`-role occurrence — which every node built by this module does but a parameter,
/// whose occurrence role is `expression`. The reader requires each declared
/// node's assigned path to equal its qualified name segment for segment.
fn declaration_for(tag: &str, form: &str, path: &str) -> Option<Value> {
    let forbidden = matches!(
        tag,
        "expression" | "relation" | "state" | "temporal" | "correspondence"
    ) || (tag == "value" && matches!(form, "enum_value" | "parameter"));
    if forbidden {
        None
    } else {
        Some(json!({"qualified_name": authored_path(path)}))
    }
}

/// A V2 package under construction.
pub struct PackageBuilder {
    value: Value,
}

impl FixtureIds {
    /// Resolves one request against the checked package built from the same fixture.
    pub fn resolve_item(&self, mut item: CompositeEqualityItem) -> CompositeEqualityItem {
        item.node_id = self.resolve(&item.node_id);
        for operand in [&mut item.left, &mut item.right] {
            operand.source_type = self.resolve(&operand.source_type);
            operand.conversion_target = operand
                .conversion_target
                .as_ref()
                .map(|target| self.resolve(target));
        }
        item
    }
}

include!("../checked_package_support/base.rs");

pub const REFERENCE_MODEL: &str = "test/cg-composite-reference";
const REFERENCE_OBJECT: &str = "ix://test/cg-composite-reference/Point";
const REFERENCE_MODEL_ROOT: u32 = 9200;
const REFERENCE_OBJECT_TYPE: u32 = 9201;

pub fn reference_model_document() -> Value {
    json!({
        "contractVersion": "2.0.0",
        "package": {"identity": REFERENCE_MODEL, "version": "1"},
        "constructs": [{
            "kind": {"module": REFERENCE_MODEL, "name": "entity"},
            "construct": {"meaning": "filament.meaning.model.object-type/v1"},
        }],
        "types": [{
            "identity": REFERENCE_OBJECT, "displayName": "Point",
            "kind": {"module": REFERENCE_MODEL, "name": "entity"},
            "roles": [], "constraints": [], "extensions": [], "unknownPolicy": "reject",
            "supertypes": [], "fields": [], "operations": [], "relationships": [],
        }],
    })
}

impl Default for PackageBuilder {
    fn default() -> Self {
        let mut value = base_package();
        value["lock"]
            .as_object_mut()
            .expect("fixture lock")
            .remove("model_selections");
        let mut builder = Self { value };
        let root_id = key(REFERENCE_MODEL_ROOT);
        let source = builder.value["lock"]["sources"][0].clone();
        builder.value["semantic_graph"]["nodes"]
            .as_array_mut()
            .expect("nodes")
            .push(json!({
                "node_id": node_ref(&root_id),
                "schema_version": "filament.checked-semantic-graph/v2",
                "node_tag": "model",
                "semantic_form": "model_root",
                "semantic_type": node_ref(&root_id),
                "dependencies": [],
                "occurrences": [{"role": "generated", "ordinal": 0}],
                "body": aggregate(vec![]),
                "owner": {"kind": "model_root", "identity": REFERENCE_MODEL},
            }));
        let position = builder.value["source_map"]
            .as_array()
            .expect("source map")
            .len();
        builder.value["source_map"]
            .as_array_mut()
            .expect("source map")
            .push(json!({
                "node_id": node_ref(&root_id), "role": "generated", "ordinal": 0,
                "regions": [{"source": source, "start": position, "end": position + 1}],
            }));
        builder.model_owned_object_type(REFERENCE_OBJECT_TYPE, REFERENCE_MODEL, REFERENCE_OBJECT);
        builder
    }
}

impl PackageBuilder {
    fn node_ref(&self, path: &str) -> Value {
        let mut node = node_ref(path);
        if node["package"] == BASE_PACKAGE_NAME {
            node["package"] = self.value["name"].clone();
        }
        node
    }

    fn repackage(&self, value: &mut Value) {
        match value {
            Value::Object(object) => {
                if object.get("package") == Some(&json!(BASE_PACKAGE_NAME))
                    && object.contains_key("path")
                    && object.contains_key("ordinal")
                {
                    object.insert("package".to_owned(), self.value["name"].clone());
                }
                for child in object.values_mut() {
                    self.repackage(child);
                }
            }
            Value::Array(items) => {
                for child in items {
                    self.repackage(child);
                }
            }
            _ => {}
        }
    }

    fn omit_code(&mut self, code: u32) {
        let node_id = self.node_ref(&key(code));
        let nodes = self.value["semantic_graph"]["nodes"]
            .as_array_mut()
            .expect("nodes");
        let before = nodes.len();
        nodes.retain(|node| node["node_id"] != node_id);
        assert_eq!(nodes.len() + 1, before, "one node for code {code}");
        let map = self.value["source_map"].as_array_mut().expect("source map");
        let before = map.len();
        map.retain(|entry| entry["node_id"] != node_id);
        assert_eq!(map.len() + 1, before, "one source entry for code {code}");
    }

    /// Extend an authoritative checked-package document in memory for a
    /// reader-to-oracle test; the source document remains in its own repo.
    pub fn from_wire(value: Value) -> Self {
        Self { value }
    }

    /// Add a model-owned object type using the selected FSpec model namespace.
    /// The fixture assigns this model-owned node a stable source path.
    pub fn model_owned_object_type(&mut self, code: u32, identity: &str, node: &str) -> &mut Self {
        let path = key(code);
        let node_id = self.node_ref(&path);
        // A model declaration node carries the one generated occurrence of its model root, with the
        // root's regions.
        let root_regions = self.value["semantic_graph"]["nodes"]
            .as_array()
            .expect("nodes")
            .iter()
            .find(|node| {
                node["owner"]["kind"] == "model_root" && node["owner"]["identity"] == identity
            })
            .map(|root| root["node_id"].clone())
            .and_then(|root| {
                self.value["source_map"]
                    .as_array()?
                    .iter()
                    .find(|entry| entry["node_id"] == root)
                    .map(|entry| entry["regions"].clone())
            })
            .expect("the model root has a source-map entry");
        self.value["semantic_graph"]["nodes"]
            .as_array_mut()
            .expect("nodes")
            .push(json!({
                "node_id": node_id,
                "schema_version": "filament.checked-semantic-graph/v2",
                "node_tag": "model",
                "semantic_form": "object_type",
                "semantic_type": node_id,
                "dependencies": [],
                "occurrences": [{"role": "generated", "ordinal": 0}],
                "body": aggregate(vec![]),
                "owner": {"kind": "model", "identity": identity, "node": node},
            }));
        let source_map = self.value["source_map"].as_array_mut().expect("source map");
        source_map.push(json!({
            "node_id": node_id,
            "role": "generated",
            "ordinal": 0,
            "regions": root_regions,
        }));
        self
    }

    pub fn node(
        &mut self,
        path: &str,
        tag: &str,
        form: &str,
        semantic_type: &str,
        body: Value,
    ) -> &mut Self {
        self.node_in_group(path, tag, form, semantic_type, body, None)
    }

    /// A node whose body-reference cycle needs an explicit `recursion_group`:
    /// every node on one cycle must share the same non-empty group string.
    pub fn node_in_group(
        &mut self,
        path: &str,
        tag: &str,
        form: &str,
        semantic_type: &str,
        body: Value,
        recursion_group: Option<&str>,
    ) -> &mut Self {
        self.node_in_group_labeled(path, path, tag, form, semantic_type, body, recursion_group)
    }

    /// As [`Self::node_in_group`], with a caller-selected declaration label.
    fn node_in_group_labeled(
        &mut self,
        path: &str,
        label: &str,
        tag: &str,
        form: &str,
        semantic_type: &str,
        mut body: Value,
        recursion_group: Option<&str>,
    ) -> &mut Self {
        // The schema's `BodyBindingRules` fix a parameter's occurrence role.
        let role = if path == key(T_INTEGER) && (tag, form) == ("scalar_type", "integer") {
            "generated"
        } else if (tag, form) == ("value", "parameter") {
            "expression"
        } else if (tag, form) == ("temporal", "temporal_clause") {
            "claim"
        } else {
            "declaration"
        };
        self.repackage(&mut body);
        let node_id = self.node_ref(path);
        let semantic_type_id = self.node_ref(semantic_type);
        let source = self.value["lock"]["sources"][0].clone();
        let nodes = self.value["semantic_graph"]["nodes"]
            .as_array_mut()
            .expect("nodes");
        let mut node = json!({
            "node_id": node_id,
            "schema_version": "filament.checked-semantic-graph/v2",
            "node_tag": tag,
            "semantic_form": form,
            "semantic_type": semantic_type_id,
            "dependencies": [],
            "occurrences": [{"role": role, "ordinal": 0}],
            "body": body,
        });
        if tag == "function" {
            node["check_mode"] = json!("linked");
        }
        if let Some(group) = recursion_group {
            node["recursion_group"] = json!(group);
        }
        if let Some(declaration) = (role != "generated")
            .then(|| declaration_for(tag, form, label))
            .flatten()
        {
            node["declaration"] = declaration;
            // This declaration's region below names the selected source. The checked reader
            // requires its SourceOwner to name that same source; application bodies are keyed
            // from their operation and carry no owner.
            if node["body"]["term"] != "application" {
                node["owner"] = json!({
                    "kind": "source",
                    "authority": source["authority"],
                    "identity": source["identity"],
                });
            }
        }
        let original_count = nodes.len();
        nodes.push(node);
        if let Some(rows) = self.value["semantic_graph"].get_mut("operand_rows") {
            let rows = rows.as_array_mut().expect("authored operand rows");
            assert_eq!(
                rows.len(),
                original_count,
                "one row per existing producer node"
            );
            rows.push(json!([]));
        }
        let map = self.value["source_map"].as_array_mut().expect("source map");
        let start = map.len();
        map.push(json!({
            "node_id": node_id,
            "role": role,
            "ordinal": 0,
            "regions": [{
                "source": source,
                "start": start,
                "end": start + 1,
            }],
        }));
        self
    }

    /// Registers an application under its producer-assigned source path.
    pub fn application_code(&mut self, code: u32, form: &str, body: Value) -> &mut Self {
        self.application_node(code, form, &key(T_BOOLEAN), body)
    }

    /// As [`Self::application_code`], with the node typed by `semantic_type`. FR-322's
    /// application-node dependency join fixes the node's `dependencies`: exactly the unique,
    /// ID-ordered `reference` targets and operation member declarations of its body.
    pub fn application_node(
        &mut self,
        code: u32,
        form: &str,
        semantic_type: &str,
        body: Value,
    ) -> &mut Self {
        self.application_node_tagged(code, "expression", form, semantic_type, body)
    }

    /// As [`Self::application_node`], with the node under `tag` rather than `expression`: the
    /// `temporal` clause and formula nodes carry an application body too.
    pub fn application_node_tagged(
        &mut self,
        code: u32,
        tag: &str,
        form: &str,
        semantic_type: &str,
        body: Value,
    ) -> &mut Self {
        let label = code.to_string();
        self.node_in_group_labeled(&key(code), &label, tag, form, semantic_type, body, None);
        let node = self.value["semantic_graph"]["nodes"]
            .as_array_mut()
            .and_then(|nodes| nodes.last_mut())
            .expect("the node just added");
        let dependencies = application_dependencies(&node["body"]);
        node["dependencies"] = Value::Array(
            dependencies
                .iter()
                .map(|target| serde_json::to_value(target).expect("dependency ID serializes"))
                .collect(),
        );
        self
    }

    /// Adds `count` Boolean equalities, node `BYTE_CHAIN_BASE + k` comparing node
    /// `BYTE_CHAIN_BASE + k - 1` with itself (the first compares a literal with itself). Each node
    /// reaches every node before it, so a lowered record lists its whole chain in
    /// `dependencies`. ContractPackage V1 represents the graph nodes once.
    pub fn boolean_equality_chain(&mut self, count: u32) -> &mut Self {
        self.boolean_equality_chain_from(BYTE_CHAIN_BASE, count, "true")
    }

    /// As [`Self::boolean_equality_chain`], numbering the chain from `base` and starting it from
    /// the Boolean literal `seed`. Distinct seeds make each body's expected meaning inspectable;
    /// every node keeps its producer-assigned structural ID independently of that body.
    pub fn boolean_equality_chain_from(&mut self, base: u32, count: u32, seed: &str) -> &mut Self {
        let equality = |operand: Value| {
            application(
                "binary",
                equality_operation("boolean"),
                T_BOOLEAN,
                vec![operand.clone(), operand],
            )
        };
        self.application_code(base, "binary", equality(literal("boolean", seed)));
        for offset in 1..count {
            let previous = key(base + offset - 1);
            self.application_code(base + offset, "binary", equality(reference_to(&previous)));
        }
        self
    }

    /// An equality node `code` whose left operand is a conversion, spelled as FSL spells
    /// `convert<T>`: a `filament.op.numeric.convert` `expression` node of its own (node
    /// `CONVERSION_BASE + code`, typed `target`, with the `type_argument` member naming the
    /// `target` type node as its declaration) over the `source`-typed parameter, and a
    /// `reference` to that node as the equality's first argument. The right operand is the
    /// `right_type` parameter. The equality is then over two `target`-family operands, so
    /// Contract IR admits it where two operands of different families would be
    /// `OperatorIneligible`.
    pub fn converting_equality(
        &mut self,
        code: u32,
        source: u32,
        target: u32,
        right_type: u32,
    ) -> &mut Self {
        let conversion = CONVERSION_BASE + code;
        self.application_node(
            conversion,
            "conversion",
            &key(target),
            convert_body(operand(source), target),
        );
        let conversion_digest = key(conversion);
        self.application_code(
            code,
            "binary",
            application(
                "binary",
                operation_for(right_type),
                T_BOOLEAN,
                vec![reference_to(&conversion_digest), operand(right_type)],
            ),
        )
    }

    pub fn code(
        &mut self,
        code: u32,
        tag: &str,
        form: &str,
        semantic_type: u32,
        body: Value,
    ) -> &mut Self {
        self.node(&key(code), tag, form, &key(semantic_type), body)
    }

    /// Adds a declaration node with an explicit qualified name. Function
    /// fixture declarations use the same source name as their typed generator
    /// descriptor instead of deriving a synthetic name from the fixture code.
    pub fn code_named(
        &mut self,
        code: u32,
        name: &str,
        tag: &str,
        form: &str,
        semantic_type: u32,
        body: Value,
    ) -> &mut Self {
        self.node_in_group_labeled(&key(code), name, tag, form, &key(semantic_type), body, None)
    }

    pub fn code_in_group(
        &mut self,
        code: u32,
        tag: &str,
        form: &str,
        semantic_type: u32,
        body: Value,
        recursion_group: &str,
    ) -> &mut Self {
        self.node_in_group(
            &key(code),
            tag,
            form,
            &key(semantic_type),
            body,
            Some(recursion_group),
        )
    }

    /// The producer's wire document, submitted unchanged for reader admission.
    pub fn wire(&self) -> Value {
        self.resolved_wire(CheckedPackageReadLimits::bounded()).wire
    }

    /// The authored wire for direct reader negatives.
    pub fn raw_wire(&self) -> Value {
        self.value.clone()
    }

    /// This fixture's wire and the map from its readable IDs to admitted IDs.
    fn resolved_wire(&self, limits: CheckedPackageReadLimits) -> rekey::ResolvedWire {
        rekey::resolve_wire(&self.value, &evidence_for_wire(&self.value), limits)
    }

    /// Admits the package and returns its per-artifact ID resolver.
    pub fn admit_resolved(&self) -> (CheckedPackageV2, FixtureIds) {
        self.admit_with_resolved(CheckedPackageReadLimits::bounded())
    }

    /// Admits under explicit reader limits and returns this artifact's ID resolver.
    pub fn admit_with_resolved(
        &self,
        limits: CheckedPackageReadLimits,
    ) -> (CheckedPackageV2, FixtureIds) {
        let rekey::ResolvedWire { outcome, wire, .. } = self.resolved_wire(limits);
        let ids = FixtureIds::for_wire(&wire);
        match outcome {
            CheckedPackageV2ReadResult::Admitted(package) => (*package, ids),
            other => panic!("expected V2 admission, got {other:?}"),
        }
    }

    /// Returns the reader result and wire with the IDs used by that wire.
    pub fn read_resolved(&self) -> (CheckedPackageV2ReadResult, Value, FixtureIds) {
        let rekey::ResolvedWire { wire, outcome, .. } =
            self.resolved_wire(CheckedPackageReadLimits::bounded());
        let ids = FixtureIds::for_wire(&wire);
        (outcome, wire, ids)
    }

    /// Registers `definition` under `role` in `lock.profile_selections` (deduplicated): IR
    /// admits a `temporal_profile` law only when the lock selected that definition.
    pub fn select_profile(&mut self, role: &str, definition: Value) -> &mut Self {
        let selection = json!({"role": role, "definition": definition});
        let selections = self.value["lock"]["profile_selections"]
            .as_array_mut()
            .expect("profile_selections");
        if !selections.contains(&selection) {
            selections.push(selection);
        }
        self
    }

    /// Registers `definition` in `lock.definition_selections` (deduplicated).
    /// Contract IR refuses an operation law whose definition the lock did not select.
    pub fn select_definition(&mut self, definition: Value) -> &mut Self {
        let selections = self.value["lock"]["definition_selections"]
            .as_array_mut()
            .expect("definition_selections");
        if !selections.contains(&definition) {
            selections.push(definition);
        }
        self
    }

    /// Replaces the body of the node `code` built by [`Self::code`].
    pub fn set_body(&mut self, code: u32, body: Value) -> &mut Self {
        let path = key(code);
        let node_id = self.node_ref(&path);
        let mut body = body;
        self.repackage(&mut body);
        let node = self.value["semantic_graph"]["nodes"]
            .as_array_mut()
            .expect("nodes")
            .iter_mut()
            .find(|node| node["node_id"] == node_id)
            .unwrap_or_else(|| panic!("no node for code {code}"));
        node["body"] = body;
        self
    }

    /// The reader's verdict on this package, admitted or refused, with the wire it read.
    pub fn read(&self) -> (CheckedPackageV2ReadResult, Value) {
        let (result, wire, _) = self.read_resolved();
        (result, wire)
    }

    pub fn admit(&self) -> CheckedPackageV2 {
        self.admit_with(CheckedPackageReadLimits::bounded())
    }

    /// As [`Self::admit`], reading under `limits`.
    pub fn admit_with(&self, limits: CheckedPackageReadLimits) -> CheckedPackageV2 {
        self.admit_with_resolved(limits).0
    }
}

fn evidence_for_wire(wire: &Value) -> CheckedPackageEvidence {
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let selected_model = |identity: &str| {
        wire["semantic_graph"]["nodes"]
            .as_array()
            .is_some_and(|nodes| {
                nodes.iter().any(|node| {
                    node["semantic_form"] == "model_root"
                        && node["owner"]["kind"] == "model_root"
                        && node["owner"]["identity"] == identity
                })
            })
    };
    if selected_model(REFERENCE_MODEL) {
        let document = reference_model_document();
        evidence
            .insert_domain_package_document(
                REFERENCE_MODEL,
                serde_json::to_vec(&document).expect("fixture model bytes"),
            )
            .expect("retain fixture model document");
    }
    if let Some(fspec_dir) = std::env::var_os("FSPEC_DIR") {
        let fspec = std::path::PathBuf::from(fspec_dir);
        crate::checked_package_evidence::retain_selected_extensions(&fspec, wire, &mut evidence);
        let root = fspec.join("proposals/checked-package-v2");
        if selected_model("acme/orders") {
            evidence
                .insert_domain_package_document(
                    "acme/orders",
                    std::fs::read(root.join("domain-package-acme-orders.json"))
                        .expect("read published selected FSpec model package"),
                )
                .expect("retain selected FSpec model package");
        }
    }
    evidence
}

fn evidence() -> CheckedPackageEvidence {
    evidence_for_wire(&base_package())
}

/// Read a deliberate mutation under its refreshed package identity.
pub fn read_mutated_wire(mut wire: Value) -> CheckedPackageV2ReadResult {
    rekey::refresh_identity(&mut wire);
    rekey::author_reader_rows(&mut wire);
    let bytes = serde_json::to_vec(&wire).expect("mutated fixture wire");
    CheckedPackageV2::read(
        &bytes,
        CheckedPackageReadLimits::bounded(),
        &evidence_for_wire(&wire),
    )
}

/// Submit a deliberately malformed body before typed identity construction is possible.
pub fn read_malformed_body_wire(wire: Value) -> CheckedPackageV2ReadResult {
    let bytes = serde_json::to_vec(&wire).expect("malformed fixture wire");
    CheckedPackageV2::read(
        &bytes,
        CheckedPackageReadLimits::bounded(),
        &evidence_for_wire(&wire),
    )
}

// ---------------------------------------------------------------------------
// The composite/structural corpus (codes in `codes.rs`)
// ---------------------------------------------------------------------------

/// [`corpus_package`] plus [`E_REFERENCE_DIRECT`]: `filament.op.reference.eq` over a selected
/// model-object reference and a record. Contract IR refuses the non-reference second operand,
/// before the generator runs; `tc_029_ac7_a_direct_reference_operand_is_refused_by_ir_today`
/// pins the reader refusal.
pub fn direct_reference_package() -> PackageBuilder {
    let mut builder = corpus_package();
    builder.application_code(E_REFERENCE_DIRECT, "binary", binary_body(REF_TYPE, R_POINT));
    builder
}

/// A reader-admitted sequence with no separate collection bound, for CG's
/// missing-bound refusal at the type-resolution boundary.
pub fn unbounded_sequence_package() -> PackageBuilder {
    let mut builder = corpus_package();
    builder.omit_code(CB_INT);
    builder
}

/// [`corpus_package`] with `TUP_PAIR`'s members replaced by references to `members` (the text
/// leaf must stay at position 1) and the variant nodes `extras` added first, so a test can
/// reference a `bounded_domain` node, or a scalar, as a member's type (FR-018-AC-16).
pub fn tuple_members_package(extras: &[u32], members: &[u32]) -> PackageBuilder {
    let mut builder = corpus_package();
    let text_members = |profile_member: bool| {
        let mut bounds = vec![
            bound_member("min", integer_literal(0)),
            bound_member("max", integer_literal(16)),
        ];
        if profile_member {
            bounds.push(bound_member("text_profile", literal("text", "nfc")));
        }
        aggregate(bounds)
    };
    for extra in extras {
        match *extra {
            BD_TEXT_SIBLING => builder.code(
                BD_TEXT_SIBLING,
                "bounded_domain",
                "text_bounds",
                T_TEXT,
                aggregate(vec![
                    bound_member("min", integer_literal(1)),
                    bound_member("max", integer_literal(5)),
                    bound_member("text_profile", literal("text", "nfc")),
                ]),
            ),
            BD_INTEGER_WRONG_FORM => builder.code(
                BD_INTEGER_WRONG_FORM,
                "bounded_domain",
                "text_bounds",
                T_INTEGER,
                text_members(true),
            ),
            BD_BOOLEAN => builder.code(
                BD_BOOLEAN,
                "bounded_domain",
                "integer_range",
                T_BOOLEAN,
                aggregate(vec![
                    bound_member("min", integer_literal(0)),
                    bound_member("max", integer_literal(1)),
                ]),
            ),
            BD_ENUM => builder.node(
                &key(BD_ENUM),
                "bounded_domain",
                "integer_range",
                &enum_type_path(),
                aggregate(vec![
                    bound_member("min", integer_literal(0)),
                    bound_member("max", integer_literal(1)),
                ]),
            ),
            BD_OVER_COMPOSITE => builder.code(
                BD_OVER_COMPOSITE,
                "bounded_domain",
                "collection_bounds",
                R_POINT,
                text_members(false),
            ),
            BD_FLOAT_ROUNDING => builder.code(
                BD_FLOAT_ROUNDING,
                "bounded_domain",
                "float_rounding",
                T_FLOAT64,
                aggregate(vec![bound_member(
                    "rounding",
                    literal("text", "nearest-even"),
                )]),
            ),
            other => panic!("no variant node registered for code {other}"),
        };
    }
    builder.set_body(
        TUP_PAIR,
        aggregate(members.iter().map(|member| reference(*member)).collect()),
    );
    builder
}

/// [`corpus_package`] plus [`E_NESTED_CONV`]: the first operand is a conversion of a
/// conversion (`T_INTEGER_BOUNDED` to `T_RATIONAL_WIDE` to `T_DECIMAL_WIDE`), each its own node, so the
/// operand's source type is the innermost operand's type, not the inner conversion's result.
pub fn nested_conversion_package() -> PackageBuilder {
    let mut builder = corpus_package();
    let inner = CONVERSION_BASE + E_NESTED_CONV;
    let outer = inner + 1000;
    builder.application_node(
        inner,
        "conversion",
        &key(T_RATIONAL_WIDE),
        convert_body(operand(T_INTEGER_BOUNDED), T_RATIONAL_WIDE),
    );
    let inner_operand = reference_to(&key(inner));
    builder.application_node(
        outer,
        "conversion",
        &key(T_DECIMAL_WIDE),
        convert_body(inner_operand, T_DECIMAL_WIDE),
    );
    let outer_operand = reference_to(&key(outer));
    builder.application_code(
        E_NESTED_CONV,
        "binary",
        application(
            "binary",
            operation_for(T_DECIMAL_WIDE),
            T_BOOLEAN,
            vec![outer_operand, operand(T_DECIMAL_WIDE)],
        ),
    );
    builder
}

/// [`corpus_package`] plus [`E_APPLICATION_OPERAND`]: the first operand is a `rational.div`
/// application node over two integer parameters, typed `T_RATIONAL_WIDE`. It is not a
/// conversion, so its type is its own `semantic_type`, never its first argument's.
pub fn application_operand_package() -> PackageBuilder {
    let mut builder = corpus_package();
    let division = 6000 + E_APPLICATION_OPERAND;
    builder.application_node(
        division,
        "binary",
        &key(T_RATIONAL_WIDE),
        application(
            "binary",
            json!({
                "identity": "filament.op.rational.div",
                "laws": [],
                "mode": null,
                "member": null,
                "leaves": [],
            }),
            T_RATIONAL_WIDE,
            vec![operand(T_INTEGER), operand(T_INTEGER)],
        ),
    );
    let division_operand = reference_to(&key(division));
    builder.application_code(
        E_APPLICATION_OPERAND,
        "binary",
        application(
            "binary",
            operation_for(T_RATIONAL_WIDE),
            T_BOOLEAN,
            vec![division_operand, operand(T_RATIONAL_WIDE)],
        ),
    );
    builder
}

/// A package carrying the full composite/structural equality corpus.
fn corpus_package_with_nested_ieee() -> PackageBuilder {
    let mut builder = PackageBuilder::default();

    // The bounded Integer type is the integer_range node itself; its base is
    // the reader's one canonical anonymous Integer scalar node.

    builder.select_definition(text_profile_definition());
    for type_code in PARAMETER_TYPES {
        builder.code(
            parameter_code(type_code),
            "value",
            "parameter",
            type_code,
            parameter_body(&format!("p{type_code}")),
        );
    }
    builder.node(
        &key(ENUM_PARAMETER),
        "value",
        "parameter",
        &enum_type_path(),
        parameter_body("phase"),
    );
    builder
        .code(
            T_BOOLEAN,
            "scalar_type",
            "boolean",
            T_BOOLEAN,
            aggregate(vec![]),
        )
        .code(
            T_INTEGER,
            "scalar_type",
            "integer",
            T_INTEGER,
            aggregate(vec![]),
        )
        .code(T_TEXT, "scalar_type", "text", T_TEXT, aggregate(vec![]))
        .code(
            T_FLOAT64,
            "scalar_type",
            "float64",
            T_FLOAT64,
            aggregate(vec![]),
        )
        .code(
            BD_TEXT,
            "bounded_domain",
            "text_bounds",
            T_TEXT,
            aggregate(vec![
                bound_member("min", integer_literal(0)),
                bound_member("max", integer_literal(16)),
                bound_member("text_profile", literal("text", "nfc")),
            ]),
        )
        .code(
            BD_INTEGER,
            "bounded_domain",
            "integer_range",
            T_INTEGER,
            aggregate(vec![
                bound_member("min", integer_literal(-100)),
                bound_member("max", integer_literal(100)),
            ]),
        )
        .code(
            T_DECIMAL_SMALL,
            "scalar_type",
            "decimal",
            T_DECIMAL_SMALL,
            aggregate(vec![]),
        )
        .code(
            BD_DECIMAL,
            "bounded_domain",
            "decimal_range",
            T_DECIMAL_SMALL,
            aggregate(vec![
                bound_member("coefficient_min", integer_literal(-100)),
                bound_member("coefficient_max", integer_literal(100)),
                bound_member("scale_min", integer_literal(0)),
                bound_member("scale_max", integer_literal(0)),
                bound_member("rounding", literal("text", "nearest-even")),
            ]),
        )
        .code(
            T_RATIONAL_NARROW,
            "scalar_type",
            "rational",
            T_RATIONAL_NARROW,
            aggregate(vec![]),
        )
        .code(
            BD_RATIONAL_NARROW,
            "bounded_domain",
            "rational_range",
            T_RATIONAL_NARROW,
            aggregate(vec![
                bound_member("numerator_min", integer_literal(-10)),
                bound_member("numerator_max", integer_literal(10)),
                bound_member("denominator_min", integer_literal(1)),
                bound_member("denominator_max", integer_literal(1)),
            ]),
        )
        .code(
            T_RATIONAL_WIDE,
            "scalar_type",
            "rational",
            T_RATIONAL_WIDE,
            aggregate(vec![]),
        )
        .code(
            BD_RATIONAL_WIDE,
            "bounded_domain",
            "rational_range",
            T_RATIONAL_WIDE,
            aggregate(vec![
                bound_member("numerator_min", integer_literal(-100)),
                bound_member("numerator_max", integer_literal(100)),
                bound_member("denominator_min", integer_literal(1)),
                bound_member("denominator_max", integer_literal(5)),
            ]),
        )
        .code(
            T_RATIONAL_INT,
            "scalar_type",
            "rational",
            T_RATIONAL_INT,
            aggregate(vec![]),
        )
        .code(
            BD_RATIONAL_INT,
            "bounded_domain",
            "rational_range",
            T_RATIONAL_INT,
            aggregate(vec![
                bound_member("numerator_min", integer_literal(-50)),
                bound_member("numerator_max", integer_literal(50)),
                bound_member("denominator_min", integer_literal(1)),
                bound_member("denominator_max", integer_literal(1)),
            ]),
        )
        .code(
            T_DECIMAL_WIDE,
            "scalar_type",
            "decimal",
            T_DECIMAL_WIDE,
            aggregate(vec![]),
        )
        .code(
            BD_DECIMAL_WIDE,
            "bounded_domain",
            "decimal_range",
            T_DECIMAL_WIDE,
            aggregate(vec![
                bound_member("coefficient_min", integer_literal(-1000)),
                bound_member("coefficient_max", integer_literal(1000)),
                bound_member("scale_min", integer_literal(0)),
                bound_member("scale_max", integer_literal(2)),
                bound_member("rounding", literal("text", "nearest-even")),
            ]),
        );

    builder
        .code(
            R_POINT,
            "composite_type",
            "record",
            T_BOOLEAN,
            aggregate(vec![binding("x", T_INTEGER), binding("y", T_INTEGER)]),
        )
        .code(
            R_FLOAT,
            "composite_type",
            "record",
            T_BOOLEAN,
            aggregate(vec![binding("f", T_FLOAT64)]),
        )
        .code(
            CB_SMALL,
            "bounded_domain",
            "collection_bounds",
            SEQ_R_FLOAT,
            aggregate(vec![
                bound_member("min", integer_literal(0)),
                bound_member("max", integer_literal(8)),
            ]),
        )
        .code(
            SEQ_R_FLOAT,
            "composite_type",
            "sequence",
            SEQ_R_FLOAT,
            aggregate(vec![reference(R_FLOAT)]),
        )
        .code(
            TUP_PAIR,
            "composite_type",
            "tuple",
            T_BOOLEAN,
            // The text position names the `text_bounds` node, as FSL emits a text type: the
            // checked operation catalog's leaf rule reads the profile pin from the type chain
            // and refuses a text leaf whose type pins none.
            aggregate(vec![reference(T_INTEGER_BOUNDED), reference(BD_TEXT)]),
        )
        .code(
            OPT_INT,
            "composite_type",
            "option",
            OPT_INT,
            aggregate(vec![reference(T_INTEGER)]),
        )
        .code(
            R_WITH_REF,
            "composite_type",
            "record",
            T_BOOLEAN,
            aggregate(vec![binding("r", REF_TYPE)]),
        )
        .code(
            R_DUP,
            "composite_type",
            "record",
            T_BOOLEAN,
            aggregate(vec![binding("x", T_INTEGER), binding("x", T_INTEGER)]),
        )
        .code(
            REF_TYPE,
            "composite_type",
            "reference",
            REF_TYPE,
            aggregate(vec![reference(REFERENCE_OBJECT_TYPE)]),
        )
        .code_in_group(
            R_SELF,
            "composite_type",
            "record",
            T_BOOLEAN,
            aggregate(vec![bound_member(
                "next",
                aggregate(vec![binding("optional", OPT_SELF)]),
            )]),
            "self-cycle",
        )
        .code_in_group(
            OPT_SELF,
            "composite_type",
            "option",
            OPT_SELF,
            aggregate(vec![reference(R_SELF)]),
            "self-cycle",
        )
        .code(
            R_PAIR_OF_POINTS,
            "composite_type",
            "record",
            T_BOOLEAN,
            aggregate(vec![binding("a", R_POINT), binding("b", R_POINT)]),
        )
        .code(
            SEQ_INT,
            "composite_type",
            "sequence",
            SEQ_INT,
            aggregate(vec![reference(T_INTEGER)]),
        )
        .code(
            CB_INT,
            "bounded_domain",
            "collection_bounds",
            SEQ_INT,
            aggregate(vec![
                bound_member("min", integer_literal(0)),
                bound_member("max", integer_literal(8)),
            ]),
        );

    builder
        .code(
            M_BARE,
            "model",
            "model_import",
            T_BOOLEAN,
            aggregate(vec![]),
        )
        .code(
            F_BARE,
            "function",
            "pure_function",
            T_BOOLEAN,
            aggregate(vec![]),
        )
        .code(S_BARE, "state", "snapshot", T_BOOLEAN, aggregate(vec![]));

    // IR admits a `temporal_clause` only as a `temporal`-operator application over a declared
    // `parameter` with one `temporal_profile` law and a `temporal` formula argument (the FSpec
    // temporal-clause rule), so `T_BARE` is that minimal clause. CG refuses it as an
    // unsupported temporal family. The formula is registered first: the clause's reference to
    // it reads its node id.
    let clause_profile = json!({
        "authority": "agent-ix",
        "identity": "filament.temporal.event-position.false-extension/v1",
    });
    builder.select_profile("temporal_profile", clause_profile.clone());
    builder.application_node_tagged(
        T_BARE_FORMULA,
        "temporal",
        "formula",
        &key(T_BOOLEAN),
        application(
            "temporal_formula",
            json!({
                "identity": "filament.op.temporal.true",
                "laws": [], "mode": null, "member": null, "leaves": [],
            }),
            T_BOOLEAN,
            Vec::new(),
        ),
    );
    let clause_formula = key(T_BARE_FORMULA);
    builder.application_node_tagged(
        T_BARE,
        "temporal",
        "temporal_clause",
        &key(T_BOOLEAN),
        application(
            "temporal",
            json!({
                "identity": "filament.op.temporal.clause",
                "laws": [{"role": "temporal_profile", "definition": clause_profile}],
                "mode": null, "member": null, "leaves": [],
            }),
            T_BOOLEAN,
            vec![
                reference(parameter_code(T_INTEGER)),
                literal("text", "c"),
                aggregate(vec![]),
                aggregate(vec![]),
                aggregate(vec![]),
                reference_to(&clause_formula),
            ],
        ),
    );
    temporal::bind_clause(&mut builder.value, code_id(T_BARE));

    // The refused conversion descriptor and ordinary text equality still need distinct
    // application identities, without assigning a non-Boolean result to an equality.
    let bad_convert_parameter = parameter_code(E_BAD_CONVERT);
    builder.code(
        bad_convert_parameter,
        "value",
        "parameter",
        T_TEXT,
        parameter_body("bad_convert_left"),
    );
    let mut bad_convert_body = binary_body(T_TEXT, T_TEXT);
    bad_convert_body["arguments"][0] = reference(bad_convert_parameter);

    builder
        .application_code(E_RECORD, "binary", binary_body(R_POINT, R_POINT))
        .application_code(
            E_NESTED_IEEE,
            "binary",
            binary_body(SEQ_R_FLOAT, SEQ_R_FLOAT),
        )
        .application_code(E_TUPLE, "binary", binary_body(TUP_PAIR, TUP_PAIR))
        .application_code(E_OPTION, "binary", binary_body(OPT_INT, OPT_INT))
        .application_code(E_TEXT, "binary", binary_body(T_TEXT, T_TEXT))
        .application_code(E_ENUM, "binary", binary_body_enum())
        .application_code(E_DUP, "binary", binary_body(R_DUP, R_DUP))
        .application_code(E_BAD_CONVERT, "binary", bad_convert_body)
        .application_code(E_REFERENCE, "binary", binary_body(R_WITH_REF, R_WITH_REF))
        .application_code(E_CALL, "call", binary_body(T_INTEGER, T_INTEGER))
        .application_code(E_SELF, "binary", binary_body(R_SELF, R_SELF))
        .converting_equality(E_CONV, T_INTEGER_BOUNDED, T_INTEGER, T_INTEGER)
        .application_code(E_COLLECTION, "binary", binary_body(SEQ_INT, SEQ_INT))
        .application_code(
            E_PAIR_OF_POINTS,
            "binary",
            binary_body(R_PAIR_OF_POINTS, R_PAIR_OF_POINTS),
        )
        .converting_equality(
            E_CONV_CHARGE,
            T_INTEGER_BOUNDED,
            T_DECIMAL_SMALL,
            T_DECIMAL_SMALL,
        )
        // FR-018 Behavior's operand-type disagreement refusal (codegen#82):
        // every request over this node in this module's tests declares a
        // descriptor type other than T_INTEGER, so the body's own
        // (T_INTEGER, T_INTEGER) reference pair always disagrees.
        .application_code(
            E_OPERAND_MISMATCH,
            "binary",
            binary_body(T_INTEGER, T_INTEGER),
        )
        .converting_equality(
            E_CONV_RAT_RAT,
            T_RATIONAL_NARROW,
            T_RATIONAL_WIDE,
            T_RATIONAL_WIDE,
        )
        .converting_equality(E_CONV_RAT_INT, T_RATIONAL_INT, T_INTEGER, T_INTEGER)
        .converting_equality(
            E_CONV_DEC_RAT,
            T_DECIMAL_SMALL,
            T_RATIONAL_WIDE,
            T_RATIONAL_WIDE,
        )
        .converting_equality(
            E_CONV_DEC_DEC,
            T_DECIMAL_SMALL,
            T_DECIMAL_WIDE,
            T_DECIMAL_WIDE,
        )
        .converting_equality(E_CONV_DEC_INT, T_DECIMAL_SMALL, T_INTEGER, T_INTEGER);

    builder
}

pub fn corpus_package() -> PackageBuilder {
    let mut builder = corpus_package_with_nested_ieee();
    builder.omit_code(E_NESTED_IEEE);
    builder
}

/// A compact admitted Boolean equality for per-request lowering accounting.
pub fn byte_ceiling_package() -> PackageBuilder {
    let mut builder = PackageBuilder::default();
    builder
        .code(
            T_BOOLEAN,
            "scalar_type",
            "boolean",
            T_BOOLEAN,
            aggregate(vec![]),
        )
        .code(
            T_INTEGER,
            "scalar_type",
            "integer",
            T_INTEGER,
            aggregate(vec![]),
        )
        .code(T_TEXT, "scalar_type", "text", T_TEXT, aggregate(vec![]))
        .code(
            parameter_code(T_BOOLEAN),
            "value",
            "parameter",
            T_BOOLEAN,
            parameter_body("boolean"),
        )
        .application_code(BYTE_CHAIN_BASE, "binary", binary_body(T_BOOLEAN, T_BOOLEAN));
    builder
}

pub fn nested_ieee_package() -> PackageBuilder {
    corpus_package_with_nested_ieee()
}

/// The corpus with its nested IEEE equality replaced by an equality over two top-level `float64`
/// operands.
pub fn top_level_ieee_package() -> PackageBuilder {
    let mut builder = corpus_package_with_nested_ieee();
    builder.omit_code(E_NESTED_IEEE);
    // The corpus declares a parameter node for each operand type it compares; the top-level float
    // operands need their own, which the new equality's dependency join names.
    builder.code(
        parameter_code(T_FLOAT64),
        "value",
        "parameter",
        T_FLOAT64,
        parameter_body("p4"),
    );
    builder.application_code(
        E_TOP_LEVEL_IEEE,
        "binary",
        binary_body(T_FLOAT64, T_FLOAT64),
    );
    builder
}

// ---------------------------------------------------------------------------
// Item builders
// ---------------------------------------------------------------------------

pub fn typed(code: u32) -> EqualityOperandDescriptor {
    EqualityOperandDescriptor::typed(code_id(code))
}

pub fn converted(source: u32, target: u32) -> EqualityOperandDescriptor {
    EqualityOperandDescriptor::converted(code_id(source), code_id(target))
}

pub fn item(
    node: u32,
    operator: EqualityOperatorKind,
    left: EqualityOperandDescriptor,
    right: EqualityOperandDescriptor,
) -> CompositeEqualityItem {
    CompositeEqualityItem {
        node_id: code_id(node),
        operator,
        left,
        right,
    }
}

/// Add equality items to a recursive-type checked package held only in memory.
pub fn recursive_items_package_from_wire(
    wire: Value,
) -> (PackageBuilder, CheckedNodeId, CheckedNodeId) {
    let named_record = |name: &str| -> CheckedNodeId {
        wire["semantic_graph"]["nodes"]
            .as_array()
            .expect("FSpec graph nodes")
            .iter()
            .find(|node| node["declaration"]["qualified_name"] == json!([name]))
            .map(|node| serde_json::from_value(node["node_id"].clone()).expect("record ID"))
            .expect("FSpec named record")
    };
    let list = named_record("List");
    let tree = named_record("Tree");
    let integer = wire["semantic_graph"]["nodes"]
        .as_array()
        .expect("FSpec graph nodes")
        .iter()
        .find(|node| node["node_tag"] == "scalar_type" && node["semantic_form"] == "integer")
        .map(|node| {
            serde_json::from_value::<CheckedNodeId>(node["node_id"].clone()).expect("integer ID")
        })
        .expect("FSpec integer scalar type");
    let mut builder = PackageBuilder::from_wire(wire);
    builder.code(T_TEXT, "scalar_type", "text", T_TEXT, aggregate(Vec::new()));
    builder.code(
        T_FSPEC_BOOLEAN,
        "scalar_type",
        "boolean",
        T_FSPEC_BOOLEAN,
        aggregate(Vec::new()),
    );
    for (code, type_id, name) in [(E_FSPEC_LIST, &list, "list"), (E_FSPEC_TREE, &tree, "tree")] {
        let parameter = key(3_000 + code);
        builder.node(
            &parameter,
            "value",
            "parameter",
            &key(T_FSPEC_BOOLEAN),
            aggregate(vec![
                bound_member("name", literal("text", name)),
                bound_member(
                    "level",
                    json!({
                        "term": "literal",
                        "type": integer,
                        "value_kind": "integer",
                        "value": "0",
                    }),
                ),
            ]),
        );
        builder.value["semantic_graph"]["nodes"]
            .as_array_mut()
            .expect("fixture graph")
            .last_mut()
            .expect("parameter just appended")["semantic_type"] =
            serde_json::to_value(type_id).expect("record ID serializes");
        builder.application_node(
            code,
            "binary",
            &key(T_FSPEC_BOOLEAN),
            json!({
                "term": "application",
                "operator": "binary",
                "operation": equality_operation("structural"),
                "result_type": node_ref(&key(T_FSPEC_BOOLEAN)),
                "arguments": [reference_to(&parameter), reference_to(&parameter)],
            }),
        );
    }
    (builder, list, tree)
}

/// Compile independently authored recursive declarations through FSL's public
/// replay facade and extend the admitted package with equality items.
pub fn fsl_recursive_items_package() -> (PackageBuilder, CheckedNodeId, CheckedNodeId) {
    use fsl_replay::{
        compile_package, CompileUnit, DependencyInput, ReplayLimits, SourceIdentity, StageLimits,
    };

    let source = include_bytes!("recursive.native");
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.recursive_items"),
    );
    let compiled = compile_package(
        fsl_replay::CompileRequest::new(
            CompileUnit {
                source: SourceIdentity::new("a", "u"),
                package_name: BASE_PACKAGE_NAME.to_owned(),
                path: "recursive-items.native",
                bytes: source,
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("FSL compiles the recursive item types");
    let read = CheckedPackageV2::read(
        compiled.package().bytes(),
        filament_contract_model::CheckedPackageReadLimits::bounded(),
        &evidence(),
    );
    assert!(
        matches!(read, CheckedPackageV2ReadResult::Admitted(_)),
        "FSL package strict reader: {read:?}"
    );
    let wire =
        serde_json::from_slice(compiled.package().bytes()).expect("FSL checked package JSON");
    recursive_items_package_from_wire(wire)
}

/// A CG-owned recursive Tree whose bounded sequence points back to the record.
/// Kept separate from the corpus so only AC-24's generation case reaches it.
pub fn recursive_tree_package() -> PackageBuilder {
    let mut builder = corpus_package();
    builder
        .code(
            3_000 + R_TREE_CYCLE,
            "value",
            "parameter",
            R_TREE_CYCLE,
            parameter_body("tree"),
        )
        .code_in_group(
            R_TREE_CYCLE,
            "composite_type",
            "record",
            T_BOOLEAN,
            aggregate(vec![binding("children", CB_TREE_CYCLE)]),
            "tree-cycle",
        )
        .code_in_group(
            SEQ_TREE_CYCLE,
            "composite_type",
            "sequence",
            SEQ_TREE_CYCLE,
            aggregate(vec![reference(R_TREE_CYCLE)]),
            "tree-cycle",
        )
        .code_in_group(
            CB_TREE_CYCLE,
            "bounded_domain",
            "collection_bounds",
            SEQ_TREE_CYCLE,
            aggregate(vec![
                bound_member("min", integer_literal(0)),
                bound_member("max", integer_literal(2)),
            ]),
            "tree-cycle",
        )
        .application_code(
            E_TREE_CYCLE,
            "binary",
            binary_body(R_TREE_CYCLE, R_TREE_CYCLE),
        );
    builder
}

/// The complete admitted corpus's equality requests. The agreement and
/// compile tests build their crate from this list. Deterministic order is not
/// load-bearing here; the generator re-sorts by descriptor key.
pub fn golden_items() -> Vec<CompositeEqualityItem> {
    vec![
        item(
            E_RECORD,
            EqualityOperatorKind::Equal,
            typed(R_POINT),
            typed(R_POINT),
        ),
        item(
            E_RECORD,
            EqualityOperatorKind::NotEqual,
            typed(R_POINT),
            typed(R_POINT),
        ),
        item(
            E_TUPLE,
            EqualityOperatorKind::Equal,
            typed(TUP_PAIR),
            typed(TUP_PAIR),
        ),
        item(
            E_OPTION,
            EqualityOperatorKind::Equal,
            typed(OPT_INT),
            typed(OPT_INT),
        ),
        item(
            E_TEXT,
            EqualityOperatorKind::Equal,
            typed(T_TEXT),
            typed(T_TEXT),
        ),
        item(
            E_ENUM,
            EqualityOperatorKind::Equal,
            EqualityOperandDescriptor::typed(enum_type_id()),
            EqualityOperandDescriptor::typed(enum_type_id()),
        ),
        item(
            E_COLLECTION,
            EqualityOperatorKind::Equal,
            typed(SEQ_INT),
            typed(SEQ_INT),
        ),
        item(
            E_PAIR_OF_POINTS,
            EqualityOperatorKind::Equal,
            typed(R_PAIR_OF_POINTS),
            typed(R_PAIR_OF_POINTS),
        ),
        item(
            E_SELF,
            EqualityOperatorKind::Equal,
            typed(R_SELF),
            typed(R_SELF),
        ),
        item(
            E_CONV,
            EqualityOperatorKind::Equal,
            converted(T_INTEGER_BOUNDED, T_INTEGER),
            typed(T_INTEGER),
        ),
        item(
            E_CONV_CHARGE,
            EqualityOperatorKind::Equal,
            converted(T_INTEGER_BOUNDED, T_DECIMAL_SMALL),
            typed(T_DECIMAL_SMALL),
        ),
        // codegen#83: one vector per remaining `admits_equality_conversion`
        // row (`Int -> *` is already exercised above by E_CONV/
        // E_CONV_CHARGE).
        item(
            E_CONV_RAT_RAT,
            EqualityOperatorKind::Equal,
            converted(T_RATIONAL_NARROW, T_RATIONAL_WIDE),
            typed(T_RATIONAL_WIDE),
        ),
        item(
            E_CONV_RAT_INT,
            EqualityOperatorKind::Equal,
            converted(T_RATIONAL_INT, T_INTEGER),
            typed(T_INTEGER),
        ),
        item(
            E_CONV_DEC_RAT,
            EqualityOperatorKind::Equal,
            converted(T_DECIMAL_SMALL, T_RATIONAL_WIDE),
            typed(T_RATIONAL_WIDE),
        ),
        item(
            E_CONV_DEC_DEC,
            EqualityOperatorKind::Equal,
            converted(T_DECIMAL_SMALL, T_DECIMAL_WIDE),
            typed(T_DECIMAL_WIDE),
        ),
        item(
            E_CONV_DEC_INT,
            EqualityOperatorKind::Equal,
            converted(T_DECIMAL_SMALL, T_INTEGER),
            typed(T_INTEGER),
        ),
    ]
}

#[cfg(test)]
mod fixture_identity_tests {
    use filament_contract_model::{
        CheckedPackageLimit, CheckedPackageRefusalCause, CheckedPackageRefusalCode, CheckedTerm,
        ClockConfiguration,
    };
    use ix_trace_rs::trace;

    use super::*;

    fn node<'a>(wire: &'a Value, id: &CheckedNodeId) -> &'a Value {
        wire["semantic_graph"]["nodes"]
            .as_array()
            .expect("fixture nodes")
            .iter()
            .find(|node| node["node_id"] == json!(id))
            .expect("producer-assigned node")
    }

    fn replace_node_id(wire: &mut Value, old: &Value, replacement: &Value) {
        if wire == old {
            *wire = replacement.clone();
            return;
        }
        match wire {
            Value::Array(items) => {
                for item in items {
                    replace_node_id(item, old, replacement);
                }
            }
            Value::Object(members) => {
                for member in members.values_mut() {
                    replace_node_id(member, old, replacement);
                }
            }
            _ => {}
        }
    }

    #[trace("TC-029")]
    #[test]
    fn corpus_temporal_clause_requires_its_authored_clock_binding() {
        let builder = corpus_package();
        let admitted = builder.admit_resolved().0;
        let [binding] = admitted.temporal_bindings().expect("clock binding") else {
            panic!("the corpus has one clock-configured clause");
        };
        assert_eq!(binding.declaration, code_id(T_BARE));
        assert_eq!(binding.occurrence, 0);
        assert_eq!(binding.clock_name.as_ref(), "c");
        let [name] = admitted.temporal_clause_names().expect("clause name") else {
            panic!("the corpus has one named clause occurrence");
        };
        assert_eq!(name.declaration, binding.declaration);
        assert_eq!(name.occurrence, binding.occurrence);
        assert_eq!(name.name.as_ref(), "Clause0");
        assert_eq!(
            binding.clock,
            ClockConfiguration::EventPosition {
                sequence_authority: "c".into(),
            }
        );

        let mut without_binding = builder.raw_wire();
        without_binding
            .as_object_mut()
            .expect("fixture wire")
            .remove("temporal_bindings");
        let CheckedPackageV2ReadResult::Refused(refusal) = read_mutated_wire(without_binding)
        else {
            panic!("clock-configured clause without a binding must refuse");
        };
        assert_eq!(refusal.code, CheckedPackageRefusalCode::InvalidPackage);
        assert_eq!(
            refusal.cause,
            Some(CheckedPackageRefusalCause::TimedNodeReference)
        );
    }

    #[trace("FR-037-AC-6", "TC-052")]
    #[test]
    fn composite_application_keeps_producer_assigned_node_id() {
        let mut builder = byte_ceiling_package();
        let producer_id = code_id(BYTE_CHAIN_BASE);
        let dependent_id = code_id(BYTE_CHAIN_BASE + 1);
        builder.application_code(
            BYTE_CHAIN_BASE + 1,
            "binary",
            application(
                "binary",
                equality_operation("boolean"),
                T_BOOLEAN,
                vec![reference_to(&key(BYTE_CHAIN_BASE)); 2],
            ),
        );
        let raw = builder.raw_wire();
        assert_eq!(node(&raw, &producer_id)["node_id"], json!(producer_id));
        assert_eq!(
            node(&raw, &dependent_id)["dependencies"],
            json!([producer_id])
        );
        assert_eq!(
            node(&raw, &dependent_id)["body"]["arguments"][0]["target"],
            json!(producer_id)
        );

        let (admitted, ids) = builder.admit_resolved();
        let admitted_id = ids.resolve(&producer_id);
        let checked = admitted
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == admitted_id)
            .expect("admitted equality");
        assert_eq!(checked.node_id, producer_id);
        let dependent = admitted
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == dependent_id)
            .expect("admitted dependent equality");
        assert_eq!(dependent.dependencies, vec![producer_id.clone()]);
        let CheckedTerm::Application { arguments, .. } = &dependent.body else {
            panic!("dependent body is not an application")
        };
        assert!(
            matches!(arguments.first(), Some(CheckedTerm::Reference { target }) if target == &producer_id)
        );
    }

    fn grouped_applications() -> (PackageBuilder, CheckedNodeId, CheckedNodeId) {
        let mut builder = byte_ceiling_package();
        let first = code_id(BYTE_CHAIN_BASE);
        let old_second = code_id(BYTE_CHAIN_BASE + 1);
        let mut second = first.clone();
        second.ordinal = 3;
        // An unrelated application separates the group members in wire order.
        builder.application_code(
            BYTE_CHAIN_BASE + 11,
            "binary",
            binary_body(T_BOOLEAN, T_BOOLEAN),
        );
        // Keep the group nonrecursive: FR-038-AC-638 rejects expression-only cycles.
        builder.application_code(
            BYTE_CHAIN_BASE + 1,
            "binary",
            binary_body(T_BOOLEAN, T_BOOLEAN),
        );
        builder.set_body(
            BYTE_CHAIN_BASE,
            application(
                "binary",
                equality_operation("boolean"),
                T_BOOLEAN,
                vec![reference_to(&key(BYTE_CHAIN_BASE + 1)); 2],
            ),
        );
        let first_node = builder.value["semantic_graph"]["nodes"]
            .as_array_mut()
            .expect("fixture nodes")
            .iter_mut()
            .find(|node| node["node_id"] == json!(first))
            .expect("first group member");
        first_node["dependencies"] = json!([old_second.clone()]);
        replace_node_id(&mut builder.value, &json!(old_second), &json!(second));
        for node in builder.value["semantic_graph"]["nodes"]
            .as_array_mut()
            .expect("fixture nodes")
        {
            if node["node_id"] == json!(first) || node["node_id"] == json!(second) {
                node["recursion_group"] = json!("draft");
            }
        }
        (builder, first, second)
    }

    #[trace("FR-037-AC-7", "FR-037-AC-9", "TC-052")]
    #[test]
    fn grouped_application_keeps_each_structural_member_and_refuses_broken_inputs() {
        let (builder, first, second) = grouped_applications();
        let raw = builder.raw_wire();
        let nodes = raw["semantic_graph"]["nodes"].as_array().expect("nodes");
        let first_position = nodes
            .iter()
            .position(|node| node["node_id"] == json!(first))
            .unwrap();
        let second_position = nodes
            .iter()
            .position(|node| node["node_id"] == json!(second))
            .unwrap();
        assert!(
            second_position > first_position + 1,
            "group members need not be adjacent"
        );
        assert_eq!(first.path, second.path);
        assert_eq!((first.ordinal, second.ordinal), (0, 3));
        assert_eq!(node(&raw, &first)["dependencies"], json!([second]));
        let expected_operand = code_id(parameter_code(T_BOOLEAN));
        assert_eq!(
            node(&raw, &second)["dependencies"],
            json!([expected_operand])
        );
        assert_eq!(
            node(&raw, &first)["body"]["arguments"][0]["target"],
            json!(second)
        );
        assert_eq!(
            node(&raw, &second)["body"]["arguments"][0]["target"],
            json!(expected_operand)
        );

        let (admitted, ids) = builder.admit_resolved();
        assert_eq!(ids.resolve(&second), second);
        let nodes = &admitted.resolved_graph().nodes;
        let first_checked = nodes
            .iter()
            .find(|node| node.node_id == first)
            .expect("first group member");
        assert_eq!(first_checked.recursion_group.as_deref(), Some("draft"));
        assert_eq!(first_checked.dependencies, vec![second.clone()]);
        let CheckedTerm::Application {
            arguments: first_arguments,
            ..
        } = &first_checked.body
        else {
            panic!("first group member is not an application")
        };
        assert!(matches!(
            first_arguments.first(),
            Some(CheckedTerm::Reference { target }) if target == &second
        ));

        let second_checked = nodes
            .iter()
            .find(|node| node.node_id == second)
            .expect("second group member");
        assert_eq!(second_checked.recursion_group.as_deref(), Some("draft"));
        assert_eq!(second_checked.node_id, second);
        assert_eq!(second_checked.dependencies, vec![expected_operand.clone()]);
        let CheckedTerm::Application {
            arguments: second_arguments,
            ..
        } = &second_checked.body
        else {
            panic!("second group member is not an application")
        };
        assert!(matches!(
            second_arguments.first(),
            Some(CheckedTerm::Reference { target }) if target == &expected_operand
        ));

        let mut missing = raw.clone();
        missing["semantic_graph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .retain(|node| node["node_id"] != json!(second));
        missing["source_map"]
            .as_array_mut()
            .unwrap()
            .retain(|entry| entry["node_id"] != json!(second));
        let CheckedPackageV2ReadResult::Refused(refusal) = read_mutated_wire(missing) else {
            panic!("a missing referenced group member must not be admitted")
        };
        assert_eq!(
            refusal.code,
            CheckedPackageRefusalCode::InvalidSemanticGraph
        );

        let mut mismatched = raw.clone();
        let enum_type = enum_type_id();
        let declaration = mismatched["semantic_graph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|node| node["node_id"] == json!(enum_type))
            .expect("enum declaration");
        declaration["declaration"]["qualified_name"][1] = json!("Other");
        let CheckedPackageV2ReadResult::Refused(refusal) = read_mutated_wire(mismatched) else {
            panic!("a declaration path mismatch must not be admitted")
        };
        assert_eq!(refusal.code, CheckedPackageRefusalCode::InvalidPackage);

        let bytes = serde_json::to_vec(&raw).expect("grouped wire");
        let limits = CheckedPackageReadLimits {
            bytes: u64::try_from(bytes.len()).unwrap() - 1,
            ..CheckedPackageReadLimits::bounded()
        };
        let CheckedPackageV2ReadResult::Incomplete(incomplete) =
            builder.resolved_wire(limits).outcome
        else {
            panic!("the complete group exceeds the byte ceiling")
        };
        assert_eq!(incomplete.limit_kind, CheckedPackageLimit::Bytes);
    }

    #[trace("FR-037-AC-8", "TC-052")]
    #[test]
    fn enum_member_case_uses_the_producers_structural_id() {
        let builder = byte_ceiling_package();
        let open = id(&base_node_ids().enum_member);
        let (admitted, _) = builder.admit_resolved();
        let member = admitted
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == open)
            .expect("admitted OPEN member");
        assert_eq!(member.node_id, open);
        assert_eq!(
            serde_json::to_value(&member.body).unwrap()["value"],
            json!("OPEN")
        );

        let mut shut = open.clone();
        shut.path
            .last_mut()
            .expect("member case path")
            .clone_from(&CheckedNodePathSegment::Name("SHUT".into()));
        let mut wire = builder.raw_wire();
        replace_node_id(&mut wire, &json!(open), &json!(shut));
        let changed = wire["semantic_graph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|node| node["node_id"] == json!(shut))
            .expect("SHUT member");
        changed["body"]["value"] = json!("SHUT");
        let CheckedPackageV2ReadResult::Admitted(admitted) = read_mutated_wire(wire) else {
            panic!("the producer's SHUT member should admit")
        };
        let changed = admitted
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == shut)
            .expect("admitted SHUT member");
        assert_eq!(changed.node_id, shut);
        assert_eq!(
            serde_json::to_value(&changed.body).unwrap()["value"],
            json!("SHUT")
        );
        assert!(admitted
            .resolved_graph()
            .nodes
            .iter()
            .all(|node| node.node_id != open));
    }

    #[trace("FR-037-AC-9", "TC-052")]
    #[test]
    fn changed_body_and_unused_ordinal_are_measured_separately_from_identity() {
        let builder = byte_ceiling_package();
        let (admitted, _) = builder.admit_resolved();
        let parameter = code_id(parameter_code(T_BOOLEAN));
        let expected = admitted
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == parameter)
            .expect("admitted parameter")
            .body
            .clone();
        let mut changed_body = builder.raw_wire();
        let node = changed_body["semantic_graph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|node| node["node_id"] == json!(parameter))
            .expect("parameter");
        node["body"] = parameter_body("renamed");
        let CheckedPackageV2ReadResult::Admitted(changed) = read_mutated_wire(changed_body) else {
            panic!("a valid body change under the same structural key should admit")
        };
        let actual = changed
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == parameter)
            .expect("same structural parameter");
        assert_ne!(
            actual.body, expected,
            "a changed admitted body is not the original source body"
        );

        let unused = code_id(T_TEXT);
        let mut alternate = unused.clone();
        alternate.ordinal = 4;
        let mut changed_ordinal = builder.raw_wire();
        replace_node_id(&mut changed_ordinal, &json!(unused), &json!(alternate));
        let CheckedPackageV2ReadResult::Admitted(changed) = read_mutated_wire(changed_ordinal)
        else {
            panic!("a consistent unused ordinal does not cause a reader refusal")
        };
        assert!(changed
            .resolved_graph()
            .nodes
            .iter()
            .any(|node| node.node_id == alternate));
        assert!(changed
            .resolved_graph()
            .nodes
            .iter()
            .all(|node| node.node_id != unused));
    }
}
