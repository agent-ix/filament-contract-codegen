//! Reader admission for fixtures whose producers assign structural node IDs.
//!
//! The fixture builder keeps the same IDs in the authored wire and in expected
//! values. A body edit does not change a node's source position or identity.

use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult,
};
use serde_json::Value;

/// The exact wire submitted to the reader and its admission result.
pub struct ResolvedWire {
    pub wire: Value,
    pub outcome: CheckedPackageV2ReadResult,
    pub ids: FixtureIds,
}

/// Producer-assigned fixture IDs need no post-read substitution.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FixtureIds;

impl FixtureIds {
    /// Keep an expected node ID identical to the producer's graph ID.
    pub fn resolve(&self, node: &CheckedNodeId) -> CheckedNodeId {
        node.clone()
    }

    /// Expected typed references already use the producer's graph IDs.
    pub fn resolve_value(&self, _value: &mut Value) {}
}

/// Structural package identity is its name and exact lock; body changes do not rekey it.
pub(super) fn refresh_identity(wire: &mut Value) {
    assert!(wire["name"].is_string(), "fixture package needs a name");
    assert!(wire["lock"].is_object(), "fixture package needs a lock");
}

/// Author empty operand rows for name-only fixture nodes, then let the reader admit the wire.
/// Existing operand rows and all producer identities remain unchanged; operation-contract records are
/// appended after the producer's nodes.
pub fn resolve_wire(
    raw: &Value,
    evidence: &CheckedPackageEvidence,
    limits: CheckedPackageReadLimits,
) -> ResolvedWire {
    let mut wire = raw.clone();
    author_reader_rows(&mut wire);
    let bytes = serde_json::to_vec(&wire).expect("fixture wire serializes");
    let outcome = CheckedPackageV2::read(&bytes, limits, evidence);
    ResolvedWire {
        wire,
        outcome,
        ids: FixtureIds,
    }
}

fn is_name_only_fixture_wire(wire: &Value) -> bool {
    wire["semantic_graph"]["nodes"]
        .as_array()
        .is_some_and(|nodes| {
            nodes.iter().all(|node| {
                node["node_id"]["path"]
                    .as_array()
                    .is_some_and(|path| path.iter().all(Value::is_string))
            })
        })
}

/// Author every row the reader requires of a producer-built fixture: the empty operand rows, the
/// clause population groups, the operation-contract records of its state clauses and the
/// consuming-use rows of its named claims.
pub fn author_reader_rows(wire: &mut Value) {
    author_name_only_operand_rows(wire);
    let name_only = is_name_only_fixture_wire(wire);
    if name_only || wire.get("checked_term_data").is_some_and(Value::is_object) {
        let checked_term_data = wire
            .as_object_mut()
            .expect("fixture wire is an object")
            .entry("checked_term_data".to_owned())
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .expect("checked-term fixture sidecar is an object");
        for field in [
            "equality_decisions",
            "protocol_locations",
            "dispatch_tables",
            "probabilistic_claims",
            "body_locations",
            "clause_population_bounds",
            "clause_population_domains",
        ] {
            checked_term_data
                .entry(field.to_owned())
                .or_insert_with(|| serde_json::json!([]));
        }
    }
    if name_only {
        author_empty_population_domain_rows(wire);
        author_operation_contract_records(wire);
        filament_contract_model::test_support::author_use_locations(wire, |declaration| {
            serde_json::from_value(declaration.clone())
                .expect("claim root declaration is a checked node id")
        });
    }
}

/// Name-only fixture claims have no retained model population domains. The reader still requires
/// one bounds group for each claim occurrence of a temporal clause or local state clause, and one
/// census group, with an empty domain list, for each temporal or constraint clause. Both tables
/// are ordered by clause identity and then occurrence ordinal.
fn author_empty_population_domain_rows(wire: &mut Value) {
    let Some(nodes) = wire
        .get("semantic_graph")
        .and_then(|graph| graph.get("nodes"))
        .and_then(Value::as_array)
    else {
        return;
    };
    let mut domains = wire["checked_term_data"]["clause_population_domains"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut bounds = wire["checked_term_data"]["clause_population_bounds"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let authored = (domains.len(), bounds.len());
    for node in nodes {
        let uses_census = match node["semantic_form"].as_str() {
            Some("temporal_clause") => true,
            Some("state_clause") if is_local_state_clause(node) => {
                node["body"]["operation"]["member"]["clause"] == "constraint"
            }
            _ => continue,
        };
        let clause = &node["node_id"];
        for occurrence in claim_occurrences(node) {
            let present =
                |row: &Value| row["clause"] == *clause && row["occurrence"] == *occurrence;
            if uses_census && !domains.iter().any(present) {
                domains.push(serde_json::json!({
                    "clause": clause,
                    "occurrence": occurrence,
                    "domains": [],
                }));
            }
            if !bounds.iter().any(present) {
                bounds.push(serde_json::json!({
                    "clause": clause,
                    "occurrence": occurrence,
                    "bounds": [],
                }));
            }
        }
    }
    // Rows a test authored itself keep their order unless a row was added beside them.
    if domains.len() != authored.0 {
        domains.sort_by_key(|row| clause_key(&row["clause"], &row["occurrence"]));
    }
    if bounds.len() != authored.1 {
        bounds.sort_by_key(|row| clause_key(&row["clause"], &row["occurrence"]));
    }
    wire["checked_term_data"]["clause_population_domains"] = Value::Array(domains);
    wire["checked_term_data"]["clause_population_bounds"] = Value::Array(bounds);
}

fn is_local_state_clause(node: &Value) -> bool {
    node["semantic_form"] == "state_clause"
        && node["body"]["operation"]["member"]
            .get("imported_operation")
            .is_none()
}

fn claim_occurrences(node: &Value) -> impl Iterator<Item = &Value> {
    node["occurrences"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|occurrence| occurrence["role"] == "claim")
}

fn node_id(value: &Value) -> CheckedNodeId {
    serde_json::from_value(value.clone()).expect("fixture node id")
}

/// The reader's order of clause-keyed rows.
fn clause_key(clause: &Value, occurrence: &Value) -> (CheckedNodeId, Option<u64>) {
    (node_id(clause), occurrence["ordinal"].as_u64())
}

/// The reader requires exactly one operation-contract record, named by one requirement row, for
/// each claim occurrence of a local invariant, precondition or postcondition. A constraint has
/// none. Appends the record nodes, their operand and source rows, and the requirement rows; a
/// wire that already carries requirement rows is left as its author wrote it.
fn author_operation_contract_records(wire: &mut Value) {
    if wire.get("requirement_items").is_some() {
        return;
    }
    let nodes = wire["semantic_graph"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut claims = Vec::new();
    for (position, node) in nodes.iter().enumerate() {
        if !is_local_state_clause(node)
            || node["body"]["operation"]["member"]["clause"] == "constraint"
        {
            continue;
        }
        for occurrence in claim_occurrences(node) {
            claims.push((
                clause_key(&node["node_id"], occurrence),
                position,
                occurrence.clone(),
            ));
        }
    }
    if claims.is_empty() {
        return;
    }
    claims.sort_by(|left, right| left.0.cmp(&right.0));

    let scalar_type = |form: &str| {
        nodes
            .iter()
            .find(|node| node["node_tag"] == "scalar_type" && node["semantic_form"] == form)
            .map(|node| node["node_id"].clone())
    };
    let integer_type = scalar_type("integer").expect("fixture integer type");
    let string_type =
        scalar_type("string").unwrap_or_else(|| push_string_type(wire, &integer_type));

    let package = wire["name"].clone();
    let mut items = Vec::new();
    for (ordinal, (_, claim_position, occurrence)) in claims.into_iter().enumerate() {
        let claim = &nodes[claim_position];
        let claim_id = &claim["node_id"];
        let result_bound = &claim["semantic_type"];
        let bound_position = nodes
            .iter()
            .position(|node| node["node_id"] == *result_bound)
            .expect("fixture clause result type");
        let record_path = |claim_segment: Value, bound_segment: Value| {
            serde_json::json!([
                "claim",
                "operation_contract",
                claim_segment,
                occurrence["role"],
                occurrence["ordinal"].to_string(),
                "bound",
                bound_segment,
                "invariant",
                "true",
                "operation",
                "none",
                "objects",
                "0",
                "populations",
                "0",
                "extent",
                "bounded"
            ])
        };
        let node_id_in_row = serde_json::json!({"package": package, "ordinal": 0,
        "path": record_path(
            serde_json::json!({"operand": 0}),
            serde_json::json!({"operand": 1}),
        )});
        let reference = serde_json::json!({"package": package, "ordinal": 0,
        "path": record_path(
            serde_json::json!({"node": claim_position}),
            serde_json::json!({"node": bound_position}),
        )});
        let binding = |name: &str, value: Value| serde_json::json!({"term": "binding", "name": name, "value": value});
        let literal = |ty: &Value, kind: &str, value: Value| serde_json::json!({"term": "literal", "type": ty, "value_kind": kind, "value": value});
        let empty = || serde_json::json!({"term": "aggregate", "members": []});
        let mut dependencies = [claim_id, result_bound, &string_type, &integer_type].to_vec();
        dependencies.sort_by_key(|id| node_id(id));
        let record = serde_json::json!({
            "node_id": node_id_in_row,
            "schema_version": "filament.checked-semantic-graph/v2",
            "node_tag": "claim",
            "semantic_form": "operation_contract",
            "semantic_type": result_bound,
            "dependencies": dependencies,
            "occurrences": [{"role": "generated", "ordinal": ordinal}],
            "body": {"term": "aggregate", "members": [
                binding("claim", serde_json::json!({"term": "reference", "target": claim_id})),
                binding("occurrence", serde_json::json!({"term": "aggregate", "members": [
                    binding("role", literal(&string_type, "string", occurrence["role"].clone())),
                    binding("ordinal", literal(&integer_type, "integer", occurrence["ordinal"].clone())),
                ]})),
                binding("result_bound", serde_json::json!({"term": "reference", "target": result_bound})),
                binding("invariant", literal(result_bound, "boolean", serde_json::json!(true))),
                binding("operation", empty()),
                binding("model_objects", empty()),
                binding("populations", empty()),
            ]},
        });
        let regions = wire["source_map"]
            .as_array()
            .expect("fixture source map")
            .iter()
            .find(|entry| {
                entry["node_id"] == *claim_id
                    && entry["role"] == occurrence["role"]
                    && entry["ordinal"] == occurrence["ordinal"]
            })
            .map(|entry| entry["regions"].clone())
            .expect("fixture claim source entry");
        push_node(
            wire,
            record,
            serde_json::json!([claim_position, bound_position]),
            serde_json::json!({
                "node_id": reference, "role": "generated", "ordinal": ordinal,
                "regions": regions,
            }),
        );
        items.push(serde_json::json!({
            "claim": {"node": claim_id, "occurrence": occurrence},
            "kind": "operation-contract",
            "extent": {"classification": "bounded"},
            "record": reference,
        }));
    }
    wire["requirement_items"] = Value::Array(items);
}

/// Append the `string` scalar type a record's occurrence role is a literal of.
fn push_string_type(wire: &mut Value, integer_type: &Value) -> Value {
    let id = serde_json::json!({
        "package": wire["name"], "path": ["operation_contract_string"], "ordinal": 0
    });
    let mut node = wire["semantic_graph"]["nodes"]
        .as_array()
        .expect("fixture nodes")
        .iter()
        .find(|node| node["node_id"] == *integer_type)
        .expect("fixture integer type")
        .clone();
    node["node_id"] = id.clone();
    node["semantic_type"] = id.clone();
    node["semantic_form"] = serde_json::json!("string");
    // The cloned occurrence role decides whether the reader wants a declaration.
    let role = node["occurrences"][0]["role"].clone();
    node["dependencies"] = serde_json::json!([]);
    node["body"] = serde_json::json!({"term": "aggregate", "members": []});
    if node.get("declaration").is_some() {
        node["declaration"] =
            serde_json::json!({"qualified_name": ["fixture", "operation_contract_string"]});
    }
    let start = wire["source_map"].as_array().map_or(0, Vec::len);
    let source = serde_json::json!({
        "node_id": id, "role": role, "ordinal": 0,
        "regions": [{"source": wire["lock"]["sources"][0], "start": start, "end": start + 1}],
    });
    push_node(wire, node, serde_json::json!([]), source);
    id
}

fn push_node(wire: &mut Value, node: Value, operand_row: Value, source: Value) {
    wire["semantic_graph"]["nodes"]
        .as_array_mut()
        .expect("fixture nodes")
        .push(node);
    wire["semantic_graph"]["operand_rows"]
        .as_array_mut()
        .expect("fixture operand rows")
        .push(operand_row);
    wire["source_map"]
        .as_array_mut()
        .expect("fixture source map")
        .push(source);
}

/// Supply the required empty rows for this producer's name-only fixture graph.
/// Existing rows, slot identities and document-index identities are never rewritten.
pub fn author_name_only_operand_rows(wire: &mut Value) {
    if !is_name_only_fixture_wire(wire) {
        return;
    }
    if let Some(graph) = wire
        .get_mut("semantic_graph")
        .and_then(Value::as_object_mut)
    {
        if !graph.contains_key("operand_rows") {
            if let Some(nodes) = graph.get("nodes").and_then(Value::as_array) {
                let rows = vec![Vec::<u64>::new(); nodes.len()];
                graph.insert("operand_rows".to_owned(), serde_json::json!(rows));
            }
        }
    }
}
