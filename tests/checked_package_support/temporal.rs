// SPDX-License-Identifier: AGPL-3.0-or-later
//! Clock bindings authored beside synthetic temporal clauses.

use filament_contract_model::{
    CheckedNodeId, CheckedSourceRegion, ClockConfiguration, TemporalBinding, TemporalClauseName,
};
use serde_json::{Value, json};

/// Bind one clock-configured clause using its authored identity, clock argument, and lock profile.
#[ix_trace_rs::string_edge]
pub(super) fn bind_clause(wire: &mut Value, declaration: CheckedNodeId) {
    let node_id = json!(declaration);
    let clause = wire["semantic_graph"]["nodes"]
        .as_array()
        .expect("fixture graph nodes")
        .iter()
        .find(|node| node["node_id"] == node_id)
        .expect("authored temporal clause");
    assert_eq!(clause["node_tag"], "temporal");
    assert_eq!(clause["semantic_form"], "temporal_clause");
    let occurrences = clause["occurrences"]
        .as_array()
        .expect("temporal clause occurrences");
    let [occurrence] = occurrences.as_slice() else {
        panic!("fixture temporal clause has one claim occurrence");
    };
    assert_eq!(occurrence["role"], "claim");
    let occurrence = occurrence["ordinal"]
        .as_u64()
        .expect("fixture claim occurrence ordinal");
    let declaration_region = wire["source_map"]
        .as_array()
        .expect("fixture source map")
        .iter()
        .find(|entry| {
            entry["node_id"] == node_id
                && entry["role"] == "claim"
                && entry["ordinal"] == occurrence
        })
        .and_then(|entry| entry["regions"].as_array())
        .and_then(|regions| regions.first())
        .cloned()
        .map(serde_json::from_value::<CheckedSourceRegion>)
        .transpose()
        .expect("fixture claim source region")
        .expect("fixture claim source region exists");
    let laws = clause["body"]["operation"]["laws"]
        .as_array()
        .expect("temporal clause laws");
    let [law] = laws.as_slice() else {
        panic!("fixture temporal clause has one profile law");
    };
    assert_eq!(law["role"], "temporal_profile");
    let clock_name = clause["body"]["arguments"][1]["value"]
        .as_str()
        .expect("fixture clause clock literal");
    assert_eq!(clause["body"]["arguments"][1]["term"], "literal");
    assert_eq!(clause["body"]["arguments"][1]["value_kind"], "text");
    assert!(!clock_name.is_empty());
    let selected = wire["lock"]["profile_selections"]
        .as_array()
        .expect("fixture profile selections")
        .iter()
        .any(|selection| {
            selection["role"] == "temporal_profile" && selection["definition"] == law["definition"]
        });
    assert!(selected, "clause profile must be selected by its lock");
    let profile = law["definition"]["identity"]
        .as_str()
        .expect("fixture temporal profile identity");
    let clock = match profile {
        "filament.temporal.event-position.false-extension/v1" => {
            ClockConfiguration::EventPosition {
                sequence_authority: clock_name.into(),
            }
        }
        other => panic!("fixture needs explicit clock parameters for profile {other}"),
    };
    let source_unit = serde_json::to_value(&declaration_region.source)
        .expect("fixture declaring source serializes");
    assert!(
        wire["lock"]["sources"]
            .as_array()
            .expect("fixture locked sources")
            .contains(&source_unit),
        "the clause's declaring source must be locked"
    );
    let binding = TemporalBinding {
        declaration: declaration.clone(),
        occurrence,
        clock_name: clock_name.into(),
        clock,
        source_unit: Some(declaration_region.source.clone()),
        trace: None,
    };
    let root = wire.as_object_mut().expect("fixture package object");
    let mut rows: Vec<TemporalBinding> = serde_json::from_value(
        root.remove("temporal_bindings")
            .unwrap_or_else(|| json!([])),
    )
    .expect("fixture temporal bindings");
    rows.push(binding);
    rows.sort_by(|left, right| {
        (&left.declaration, left.occurrence).cmp(&(&right.declaration, right.occurrence))
    });
    assert!(
        rows.windows(2)
            .all(|pair| (&pair[0].declaration, pair[0].occurrence)
                != (&pair[1].declaration, pair[1].occurrence))
    );
    root.insert(
        "temporal_bindings".into(),
        serde_json::to_value(rows).expect("typed temporal bindings serialize"),
    );
    let name = TemporalClauseName {
        declaration,
        occurrence,
        name: "Clause0".into(),
        declaration_region,
    };
    let mut names: Vec<TemporalClauseName> = serde_json::from_value(
        root.remove("temporal_clause_names")
            .unwrap_or_else(|| json!([])),
    )
    .expect("fixture temporal clause names");
    names.push(name);
    names.sort_by(|left, right| {
        (&left.declaration, left.occurrence).cmp(&(&right.declaration, right.occurrence))
    });
    root.insert(
        "temporal_clause_names".into(),
        serde_json::to_value(names).expect("typed temporal clause names serialize"),
    );
}

/// Keep clock rows aligned with the graph nodes retained by a focused fixture.
pub(super) fn retain_for_nodes(wire: &mut Value, keep: impl Fn(&CheckedNodeId) -> bool) {
    let root = wire.as_object_mut().expect("fixture package object");
    if let Some(Value::Array(mut rows)) = root.remove("claim_names") {
        rows.retain(|row| {
            let declaration: CheckedNodeId = serde_json::from_value(row["declaration"].clone())
                .expect("fixture claim name declaration");
            keep(&declaration)
        });
        if !rows.is_empty() {
            root.insert("claim_names".into(), Value::Array(rows));
        }
    }
    if let Some(names) = root.remove("temporal_clause_names") {
        let mut names: Vec<TemporalClauseName> =
            serde_json::from_value(names).expect("fixture temporal clause names");
        names.retain(|row| keep(&row.declaration));
        if !names.is_empty() {
            root.insert(
                "temporal_clause_names".into(),
                serde_json::to_value(names).expect("typed temporal clause names serialize"),
            );
        }
    }
    let Some(rows) = root.remove("temporal_bindings") else {
        return;
    };
    let mut rows: Vec<TemporalBinding> =
        serde_json::from_value(rows).expect("fixture temporal bindings");
    rows.retain(|row| keep(&row.declaration));
    if !rows.is_empty() {
        root.insert(
            "temporal_bindings".into(),
            serde_json::to_value(rows).expect("typed temporal bindings serialize"),
        );
    }
}
