// SPDX-License-Identifier: AGPL-3.0-or-later
//! Consuming-use rows for fixture packages whose claims the checked reader roots.
//!
//! The reader requires one `checked_term_data/use_locations` row per walked term of each
//! named claim root (FSpec FR-322). The fixture builders author the graph and the claim
//! names, so the rows are derived from them here, by the same walk the contract-IR
//! fixtures use (filament-contract-ir tests/it/support/use_location_inputs.rs, at the
//! pinned revision). Besides the rows, it writes the source facts they name (source_map
//! regions, node occurrences and temporal_intervals); the reader still validates every row.

use filament_contract_model::CheckedNodeId;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

fn binding<'a>(term: &'a Value, name: &str) -> Option<&'a Value> {
    term["members"]
        .as_array()?
        .iter()
        .find(|member| member["name"] == name)
        .map(|member| &member["value"])
}
fn refs<'a>(term: &'a Value, out: &mut Vec<&'a Value>) {
    let mut stack = vec![term];
    while let Some(term) = stack.pop() {
        match term["term"].as_str() {
            Some("reference") => out.push(&term["target"]),
            Some("application") => {
                stack.extend(term["arguments"].as_array().into_iter().flatten().rev())
            }
            Some("aggregate") => {
                stack.extend(term["members"].as_array().into_iter().flatten().rev())
            }
            Some("binding") => stack.push(&term["value"]),
            _ => {}
        }
    }
}
fn walk(
    start: &Value,
    formula: bool,
    nodes: &[Value],
    positions: &HashMap<String, usize>,
    local: &Value,
) -> Vec<usize> {
    let mut initial = Vec::new();
    refs(start, &mut initial);
    let mut pending: Vec<_> = initial.into_iter().rev().map(|id| (id, false)).collect();
    let mut active = vec![false; nodes.len()];
    let mut result = Vec::new();
    while let Some((id, exit)) = pending.pop() {
        let Some(&at) = positions.get(&id.to_string()) else {
            continue;
        };
        if exit {
            active[at] = false;
            continue;
        }
        if id["package"] != *local {
            continue;
        }
        let node = &nodes[at];
        let follows = if formula {
            node["node_tag"] == "temporal" && node["semantic_form"] == "formula"
        } else {
            node["node_tag"] == "expression"
                || (node["node_tag"] == "value"
                    && matches!(
                        node["semantic_form"].as_str(),
                        Some("record_value" | "tuple_value" | "option_value")
                    ))
        };
        if !follows || active[at] {
            continue;
        }
        active[at] = true;
        pending.push((id, true));
        let operation = node["body"]["operation"]["identity"].as_str();
        let control = matches!(
            operation,
            Some("filament.op.control.let" | "filament.op.control.if" | "filament.op.control.case")
        );
        if formula
            || (node["node_tag"] == "expression"
                && node["semantic_form"] != "reference"
                && !control)
        {
            result.push(at);
        }
        if formula
            && matches!(
                operation,
                Some("filament.op.temporal.holds" | "filament.op.temporal.aggregate")
            )
        {
            continue;
        }
        let mut next = Vec::new();
        refs(&node["body"], &mut next);
        pending.extend(next.into_iter().rev().map(|id| (id, false)));
    }
    result
}

/// Build the use-location rows, and the source facts they name, for the fixture's claim roots.
pub fn author_use_locations(package: &mut Value) {
    // Only name-only fixture graphs are authored here; a package a producer built keeps its rows.
    let name_only = package["semantic_graph"]["nodes"]
        .as_array()
        .is_some_and(|nodes| {
            nodes.iter().all(|node| {
                node["node_id"]["path"]
                    .as_array()
                    .is_some_and(|path| path.iter().all(Value::is_string))
            })
        });
    if !name_only {
        return;
    }
    let Some(nodes) = package["semantic_graph"]["nodes"].as_array() else {
        return;
    };
    let positions: HashMap<_, _> = nodes
        .iter()
        .enumerate()
        .map(|(at, node)| (node["node_id"].to_string(), at))
        .collect();
    let names: Vec<_> = ["temporal_clause_names", "claim_names"]
        .into_iter()
        .flat_map(|table| {
            package[table]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .filter_map(move |(at, row)| {
                    let occurrence = if table == "claim_names" {
                        if row["occurrence"]["role"] != "claim" {
                            return None;
                        }
                        row["occurrence"]["ordinal"].clone()
                    } else {
                        row["occurrence"].clone()
                    };
                    Some((table, at, row["declaration"].clone(), occurrence))
                })
        })
        .collect();
    let mut roots = Vec::new();
    for (table, name_index, declaration, occurrence) in names {
        let Some(&at) = positions.get(&declaration.to_string()) else {
            continue;
        };
        let node = &nodes[at];
        let mut formula = None;
        let mut clause = None;
        let mut add = |slot: Value, start: &Value, is_formula: bool| {
            roots.push((
                table,
                name_index,
                json!({"declaration":declaration,"occurrence":occurrence,"slot":slot}),
                walk(start, is_formula, nodes, &positions, &package["name"]),
            ));
        };
        match (node["node_tag"].as_str(), node["semantic_form"].as_str()) {
            (Some("temporal"), Some("temporal_clause")) => clause = Some(&node["body"]),
            (Some("state"), Some("state_clause")) => add(
                json!({"kind":"state_condition"}),
                &node["body"]["arguments"][2],
                false,
            ),
            (Some("claim"), Some("hyperproperty")) => {
                if let Some(matched) = binding(&node["body"], "match") {
                    for (index, start) in matched["members"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        add(json!({"kind":"hyper_match","index":index}), start, false);
                    }
                }
                if let Some(body) = binding(&node["body"], "body") {
                    let target = positions.get(&body["target"].to_string()).copied();
                    if target.is_some_and(|at| {
                        nodes[at]["node_tag"] == "temporal"
                            && nodes[at]["semantic_form"] == "temporal_clause"
                    }) {
                        clause = target.map(|at| &nodes[at]["body"]);
                    } else {
                        add(json!({"kind":"hyper_body"}), body, false);
                    }
                }
            }
            (Some("claim"), Some("probabilistic_claim")) => {
                formula = binding(&node["body"], "form")
                    .and_then(|form| binding(form, "event"))
                    .and_then(|event| binding(event, "formula"));
                if let Some(guard) = binding(&node["body"], "activation")
                    .and_then(|activation| binding(activation, "guard"))
                {
                    add(json!({"kind":"activation_guard"}), guard, false);
                }
            }
            _ => continue,
        }
        if let Some(clause) = clause {
            formula = clause["arguments"].get(5);
            if let Some(guard) = binding(&clause["arguments"][2], "guard") {
                add(json!({"kind":"activation_guard"}), guard, false);
            }
            for (index, capture) in clause["arguments"][3]["members"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                add(
                    json!({"kind":"capture","index":index}),
                    &capture["value"],
                    false,
                );
            }
        }
        if let Some(formula) = formula {
            add(json!({"kind":"formula"}), formula, true);
            for (ordinal, at) in walk(formula, true, nodes, &positions, &package["name"])
                .into_iter()
                .enumerate()
            {
                let term = &nodes[at]["body"];
                match term["operation"]["identity"].as_str() {
                    Some("filament.op.temporal.holds") => add(
                        json!({"kind":"holds","formula_ordinal":ordinal}),
                        &term["arguments"][0],
                        false,
                    ),
                    Some("filament.op.temporal.aggregate") => {
                        for (name, kind) in [
                            ("predicate", "aggregate_predicate"),
                            ("value", "aggregate_value"),
                            ("filter", "aggregate_filter"),
                            ("threshold", "aggregate_threshold"),
                        ] {
                            if let Some(start) = binding(&term["arguments"][0], name) {
                                add(json!({"kind":kind,"formula_ordinal":ordinal}), start, false);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let mut rows = Vec::new();
    let mut reached = Vec::new();
    for (table, name_index, root, order) in roots {
        let mut counts = BTreeMap::new();
        for (visit, at) in order.into_iter().enumerate() {
            let node = &package["semantic_graph"]["nodes"][at];
            let occurrence = node["occurrences"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["role"] == "expression")
                .cloned()
                .unwrap_or(json!({"role":"expression","ordinal":0}));
            let owner = &package[table][name_index]["declaration_region"];
            let region = package["source_map"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| {
                    entry["node_id"] == node["node_id"]
                        && entry["role"] == occurrence["role"]
                        && entry["ordinal"] == occurrence["ordinal"]
                })
                .and_then(|entry| entry["regions"].as_array())
                .and_then(|regions| {
                    regions.iter().find(|region| {
                        region["source"] == owner["source"]
                            && region["start"].as_u64() >= owner["start"].as_u64()
                            && region["end"].as_u64() <= owner["end"].as_u64()
                    })
                })
                .cloned()
                .unwrap_or_else(|| {
                    if node["node_tag"] == "temporal"
                        && node["semantic_form"] == "formula"
                        && node["body"]["operation"]["member"]["kind"] == "temporal_interval"
                        && !node["body"]["operation"]["member"]["interval"].is_null()
                    {
                        if let Some(entry) = package["source_map"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|entry| entry["node_id"] == node["node_id"])
                        {
                            return entry["regions"][0].clone();
                        }
                    }
                    owner.clone()
                });
            let count = counts
                .entry((at, occurrence["ordinal"].as_u64().unwrap()))
                .or_insert(0_u64);
            rows.push(json!({"root":root,"visit":visit,"application":node["node_id"],"occurrence":occurrence,"term_ordinal":*count,"region":region,"location":{"up":0,"down":[]}}));
            *count += 1;
            reached.push((at, occurrence, region));
        }
    }
    for (at, occurrence, region) in reached {
        // An owner with no source entry yet has the empty placeholder region
        // of `occurrence_region`; no source map may carry it, and a later
        // rebuild, once the owner has its source, gives the row a real one.
        if region["start"].as_u64() >= region["end"].as_u64() {
            continue;
        }
        let node = &mut package["semantic_graph"]["nodes"][at];
        if !node["occurrences"]
            .as_array()
            .unwrap()
            .contains(&occurrence)
        {
            node["occurrences"]
                .as_array_mut()
                .unwrap()
                .push(occurrence.clone());
        }
        let interval_site = node["node_tag"] == "temporal"
            && node["semantic_form"] == "formula"
            && node["body"]["operation"]["member"]["kind"] == "temporal_interval"
            && !node["body"]["operation"]["member"]["interval"].is_null();
        let id = node["node_id"].clone();
        if let Some(entry) = package["source_map"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| {
                entry["node_id"] == id
                    && entry["role"] == occurrence["role"]
                    && entry["ordinal"] == occurrence["ordinal"]
            })
        {
            if !entry["regions"].as_array().unwrap().contains(&region) {
                entry["regions"]
                    .as_array_mut()
                    .unwrap()
                    .push(region.clone());
            }
            if interval_site {
                let intervals = entry
                    .as_object_mut()
                    .unwrap()
                    .entry("temporal_intervals")
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .unwrap();
                if !intervals
                    .iter()
                    .any(|pair| pair["operator_region"] == region)
                {
                    let mut member = region.clone();
                    member["end"] = json!(member["start"].as_u64().unwrap() + 1);
                    intervals.push(json!({
                        "operator_region": region,
                        "region": member,
                        "source_ordinal": at * 1000,
                    }));
                }
            }
        } else {
            let mut entry = json!({"node_id":id,"role":occurrence["role"],"ordinal":occurrence["ordinal"],"regions":[region]});
            if interval_site {
                let mut member = region.clone();
                member["end"] = json!(member["start"].as_u64().unwrap() + 1);
                entry["temporal_intervals"] =
                    json!([{"operator_region":region,"region":member,"source_ordinal":at*1000}]);
            }
            package["source_map"].as_array_mut().unwrap().push(entry);
        }
    }
    let mut interval_rows = Vec::new();
    for formula in rows
        .iter()
        .filter(|row| row["root"]["slot"]["kind"] == "formula")
    {
        let entry = package["source_map"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| {
                entry["node_id"] == formula["application"]
                    && entry["role"] == formula["occurrence"]["role"]
                    && entry["ordinal"] == formula["occurrence"]["ordinal"]
            });
        let pair = entry
            .and_then(|entry| entry["temporal_intervals"].as_array())
            .and_then(|pairs| {
                pairs
                    .iter()
                    .find(|pair| pair["operator_region"] == formula["region"])
            });
        if let Some(pair) = pair {
            let mut row = formula.clone();
            row["root"]["slot"] =
                json!({"kind":"temporal_interval","formula_ordinal":formula["visit"]});
            row["visit"] = json!(0);
            row["term_ordinal"] = json!(0);
            row["region"] = pair["region"].clone();
            row["location"] = json!({"up":0,"down":[]});
            interval_rows.push(row);
        }
    }
    rows.extend(interval_rows);
    let order = [
        "formula",
        "holds",
        "activation_guard",
        "capture",
        "aggregate_predicate",
        "aggregate_value",
        "aggregate_filter",
        "aggregate_threshold",
        "state_condition",
        "hyper_match",
        "hyper_body",
        "temporal_interval",
    ];
    rows.sort_by_cached_key(|row| {
        let key: CheckedNodeId = serde_json::from_value(row["root"]["declaration"].clone())
            .expect("claim root declaration is a node id");
        (
            key,
            row["root"]["occurrence"].as_u64().unwrap(),
            order
                .iter()
                .position(|kind| row["root"]["slot"]["kind"] == *kind)
                .unwrap(),
            row["root"]["slot"]
                .get("index")
                .or_else(|| row["root"]["slot"].get("formula_ordinal"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
            row["visit"].as_u64().unwrap(),
        )
    });
    if rows.is_empty() && package.get("checked_term_data").is_none() {
        return;
    }
    if package.get("checked_term_data").is_none() {
        package["checked_term_data"] = json!({"equality_decisions":[],"protocol_locations":[],"dispatch_tables":[],"probabilistic_claims":[],"body_locations":[]});
    }
    package["checked_term_data"]["use_locations"] = json!(rows);
}
