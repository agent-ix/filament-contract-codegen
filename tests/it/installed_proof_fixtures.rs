// SPDX-License-Identifier: AGPL-3.0-or-later
//! Checks the authored W01 inputs and the finite host oracles.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ix_trace_rs::trace;
use serde_json::Value;

use crate::scratch_crate::TemporaryDirectory;

#[allow(dead_code)]
#[path = "../fixtures/installed-proof/w01/src/lib.rs"]
mod subject;

fn bundle() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/installed-proof/w01")
}

fn json_file(file: &Path) -> Value {
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

#[test]
#[trace("FSpec-FR-839-AC-3")]
fn w01_brake_controls_keep_bounded_and_contract_dispositions_distinct() {
    let request = json_file(&bundle().join("brake.json"));
    let items = request["request"]["items"].as_array().unwrap();
    let [safe, decode] = items.as_slice() else {
        panic!("the brake request needs one temporal item and one operation contract");
    };
    assert_eq!(safe["claim"], "Safe");
    assert_eq!(safe["kind"], "temporal-satisfaction");
    assert_eq!(safe["backend"], "kani");
    assert_eq!(safe["options"]["steps"], "3");
    assert_eq!(decode["claim"], "DecodeMatches");
    assert_eq!(decode["kind"], "operation-contract");

    let manifest = json_file(&bundle().join("manifest.json"));
    let controls = manifest["controls"].as_array().unwrap();
    let control = |id: &str| {
        controls
            .iter()
            .find(|control| control["id"] == id)
            .unwrap_or_else(|| panic!("missing authored control {id}"))
    };
    let healthy = control("brake/healthy");
    assert_eq!(healthy["expected_item"], safe["claim"]);
    assert_eq!(healthy["expected"], "inconclusive");
    assert_eq!(healthy["expected_product"], "bound-reached");
    assert_eq!(healthy["depth"], 3);
    for id in ["brake/threshold", "brake/validity"] {
        let mutant = control(id);
        assert_eq!(mutant["expected_item"], safe["claim"]);
        assert_eq!(mutant["expected"], "refuted");
        assert_eq!(mutant["expected_product"], "falsified");
    }
    for id in ["brake/decoder", "brake/stale"] {
        let mutant = control(id);
        assert_eq!(mutant["expected_item"], decode["claim"]);
        assert_eq!(mutant["expected"], "refuted");
        assert!(mutant.get("expected_product").is_none());
    }
}

#[test]
#[trace("FSpec-FR-840-AC-5")]
fn w01_ring_maps_nonreserved_model_occupancy_to_rust_size() {
    let model = fs::read_to_string(bundle().join("model.fsl")).unwrap();
    let program = fs::read_to_string(bundle().join("queue.fsl")).unwrap();

    assert!(model.contains("occupancy: Int[0,2];"));
    assert!(model.contains("modifies self.occupancy, self.slots;"));
    assert!(!model.contains("size: Int[0,2];"));
    assert!(program.contains("construct \"Ring::new\"(head,occupancy,slots)"));
    assert!(program.contains("occupancy to \"size\";"));
    assert!(program.contains("effects (occupancy,slots);"));
    assert!(program.contains("self.occupancy"));
    assert!(!program.contains("Ring::new\"(head,size,slots)"));
    assert!(!program.contains("effects (size,slots)"));
    assert!(!program.contains("self.size"));
}

#[test]
#[trace("FSpec-FR-840-AC-5")]
fn w01_matrix_covers_the_published_inventory() {
    let manifest = json_file(&bundle().join("manifest.json"));
    let matrix = fs::read_to_string(bundle().join("matrix.tsv")).unwrap();
    let mut rows = matrix.lines();
    assert_eq!(
        rows.next(),
        Some("shape\trule\tkani\tverus\tlean\tobligation")
    );

    let mut keys = BTreeSet::new();
    for (index, line) in rows.enumerate() {
        let fields: Vec<_> = line.split('\t').collect();
        let [shape, rule, kani, verus, lean, obligation] = fields.as_slice() else {
            panic!("invalid W01 matrix row: {line}");
        };
        assert_eq!(*shape, format!("S{:02}", index / 17 + 1));
        assert_eq!(*rule, format!("R{:02}", index % 17 + 1));
        let expected = match *rule {
            "R10" | "R11" | "R12" => ("bounded-refutation", "independent-safety-only"),
            "R15" => ("monitored-timing", "universal"),
            _ => ("finite-exhaustive", "universal"),
        };
        assert_eq!((*kani, *verus), expected, "{shape}/{rule}");
        assert_eq!(*lean, "model-proof", "{shape}/{rule}");
        assert!(!obligation.is_empty(), "{shape}/{rule}");
        for tool in ["kani", "verus", "lean"] {
            assert!(keys.insert((*shape, *rule, tool)));
        }
    }
    assert_eq!(keys.len(), 26 * 17 * 3);
    assert_eq!(manifest["matrix"]["tool_keys"], keys.len());

    let cases = manifest["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 5);
    let mut case_ids = BTreeSet::new();
    for case in cases {
        let id = case["id"].as_str().unwrap();
        assert!(case_ids.insert(id));
        let request = json_file(&bundle().join(case["request"].as_str().unwrap()));
        assert_eq!(request["format"], "native-prove/1");
        let input = &request["request"];
        assert!(input.get("package").is_none());
        let program = input["program"]["source"]["file"].as_str().unwrap();
        assert!(bundle().join(program).is_file());
        for model in input["models"].as_array().unwrap() {
            let file = model["source"]["file"].as_str().unwrap();
            assert!(bundle().join(file).is_file());
        }
        let items = input["items"].as_array().unwrap();
        assert!(!items.is_empty(), "{id}");
        for item in items {
            assert_eq!(item["options"]["crate"], "./Cargo.toml");
        }
        for rule in case["rules"].as_array().unwrap() {
            assert!(keys.contains(&(
                case["shape"].as_str().unwrap(),
                rule.as_str().unwrap(),
                "kani",
            )));
        }
    }

    let mut controls = BTreeSet::new();
    for control in manifest["controls"].as_array().unwrap() {
        let id = control["id"].as_str().unwrap();
        assert!(controls.insert(id));
        assert!(bundle().join(control["input"].as_str().unwrap()).is_file());
        if let Some(edit) = control.get("edit") {
            let original =
                fs::read_to_string(bundle().join(edit["file"].as_str().unwrap())).unwrap();
            let before = edit["before"].as_str().unwrap();
            let after = edit["after"].as_str().unwrap();
            assert_eq!(original.matches(before).count(), 1, "{id}");
            assert_ne!(before, after, "{id}");
            assert_eq!(control["expected"], "refuted");
            assert!(control["replay"].is_object(), "{id}");
        }
    }
}

#[test]
#[trace("FSpec-FR-838-AC-9")]
fn w01_role_calls_match_the_authored_oracle() {
    let table = fs::read_to_string(bundle().join("role-calls.tsv")).unwrap();
    let mut rows = table.lines();
    assert_eq!(
        rows.next(),
        Some("id\tbalance\tamount\taudit\tpost_role\tpost_balance\tpost_audit\ttoken")
    );
    let mut authorized = 0;
    let mut refused = 0;
    for balance in 0..=7 {
        for amount in 1..=3 {
            for audit in 0..=1 {
                let line = rows.next().expect("every role input has an oracle row");
                let fields: Vec<_> = line.split('\t').collect();
                let [id, before_balance, argument, before_audit, role, after_balance, after_audit, token] =
                    fields.as_slice()
                else {
                    panic!("invalid role row: {line}");
                };
                assert_eq!(*id, format!("authorize-b{balance}-a{amount}-u{audit}"));
                assert_eq!(*before_balance, balance.to_string());
                assert_eq!(*argument, amount.to_string());
                assert_eq!(*before_audit, audit.to_string());
                let mut state = subject::ItemState {
                    role: subject::Role::Pending,
                    balance,
                    audit,
                };
                let result = subject::authorize(&mut state, amount);
                assert_eq!(format!("{:?}", state.role), *role, "{id}");
                assert_eq!(state.balance.to_string(), *after_balance, "{id}");
                assert_eq!(state.audit.to_string(), *after_audit, "{id}");
                match result {
                    Some(value) => {
                        authorized += 1;
                        assert_eq!(value.amount.to_string(), *token, "{id}");
                    }
                    None => {
                        refused += 1;
                        assert_eq!(*token, "none", "{id}");
                    }
                }
            }
        }
    }
    assert_eq!(rows.next(), None);
    assert_eq!((authorized, refused), (36, 12));
}

fn item(letter: char) -> bool {
    match letter {
        'A' => false,
        'B' => true,
        _ => panic!("invalid ring item {letter}"),
    }
}

fn slot(value: Option<bool>) -> &'static str {
    match value {
        Some(false) => "A",
        Some(true) => "B",
        None => "none",
    }
}

#[test]
#[trace("FSpec-FR-838-AC-9")]
fn w01_ring_transitions_match_the_authored_oracle() {
    let table = fs::read_to_string(bundle().join("ring-transitions.tsv")).unwrap();
    let mut rows = table.lines();
    assert_eq!(
        rows.next(),
        Some("id\thead\titems\toperation\tresult\tpost_head\tpost_items\tpost_slot_0\tpost_slot_1")
    );
    let mut counts = [0; 4];
    for head in 0..2 {
        for items in ["empty", "A", "B", "AA", "AB", "BA", "BB"] {
            let sequence = if items == "empty" { "" } else { items };
            let mut initial = [None; 2];
            for (offset, letter) in sequence.chars().enumerate() {
                initial[(head + offset) % 2] = Some(item(letter));
            }
            for operation in ["enqueue-A", "enqueue-B", "dequeue"] {
                let line = rows.next().expect("every ring input has an oracle row");
                let fields: Vec<_> = line.split('\t').collect();
                let [id, before_head, before_items, op, result, after_head, after_items, slot_0, slot_1] =
                    fields.as_slice()
                else {
                    panic!("invalid ring row: {line}");
                };
                assert_eq!(*id, format!("ring-h{head}-{items}-{operation}"));
                assert_eq!(*before_head, head.to_string());
                assert_eq!((*before_items, *op), (items, operation));
                let mut ring = subject::Ring::new(head, sequence.len(), initial);
                let value = match operation {
                    "dequeue" => {
                        let removed = ring.dequeue();
                        counts[if removed.is_some() { 2 } else { 3 }] += 1;
                        slot(removed)
                    }
                    _ => {
                        let letter = operation.chars().last().unwrap();
                        if ring.enqueue(item(letter)) {
                            counts[0] += 1;
                            "true"
                        } else {
                            counts[1] += 1;
                            "false"
                        }
                    }
                };
                assert_eq!(value, *result, "{id}");
                assert_eq!(ring.head.to_string(), *after_head, "{id}");
                assert_eq!(
                    [slot(ring.slots[0]), slot(ring.slots[1])],
                    [*slot_0, *slot_1],
                    "{id}"
                );
                let mut mapped = String::new();
                for offset in 0..ring.size {
                    let value = ring.slots[(ring.head + offset) % 2].expect("live slot");
                    mapped.push_str(slot(Some(value)));
                }
                let mapped = if mapped.is_empty() { "empty" } else { &mapped };
                assert_eq!(mapped, *after_items, "{id}");
            }
        }
    }
    assert_eq!(rows.next(), None);
    assert_eq!(counts, [12, 16, 12, 2]);
}

fn scalar(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn observer(directory: &Path, source: &str) -> PathBuf {
    fs::write(directory.join("subject.rs"), source).unwrap();
    fs::copy(
        bundle().join("mutation_observer.rs"),
        directory.join("mutation_observer.rs"),
    )
    .unwrap();
    let executable = directory.join(format!("observer{}", std::env::consts::EXE_SUFFIX));
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .args(["--edition", "2021"])
        .arg(directory.join("mutation_observer.rs"))
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    executable
}

fn run_observer(executable: &Path, args: &[String]) -> BTreeMap<String, String> {
    let output = Command::new(executable).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let (key, value) = line.split_once('\t').expect("observer column separator");
            (key.to_owned(), value.to_owned())
        })
        .collect()
}

#[test]
#[trace("FSpec-FR-838-AC-9")]
fn w01_mutations_discriminate_the_authored_witnesses() {
    let manifest = json_file(&bundle().join("manifest.json"));
    let original = fs::read_to_string(bundle().join("src/lib.rs")).unwrap();
    let healthy_directory = TemporaryDirectory::new("w01-healthy-observer");
    let healthy = observer(&healthy_directory.path, &original);
    let mut checked = 0;
    for control in manifest["controls"].as_array().unwrap() {
        let Some(edit) = control.get("edit") else {
            continue;
        };
        let id = control["id"].as_str().unwrap();
        let (operation, _) = id.split_once('/').unwrap();
        let example = &control["example"];
        let mut args = vec![operation.to_owned()];
        let fields: &[&str] = match operation {
            "deposit" | "withdrawal" | "role" => &["balance", "amount", "audit"],
            "relation" => &["tier", "amount", "left_cached", "right_cached"],
            "queue" => &["head", "items"],
            "brake" => &[],
            _ => panic!("{id}"),
        };
        args.extend(fields.iter().map(|field| scalar(&example[*field])));
        if operation == "brake" {
            args.extend(example["packet"].as_array().unwrap().iter().map(scalar));
        }
        let before = edit["before"].as_str().unwrap();
        let after = edit["after"].as_str().unwrap();
        assert_eq!(original.matches(before).count(), 1, "{id}");
        let mutant_directory = TemporaryDirectory::new("w01-mutant-observer");
        let mutant = observer(&mutant_directory.path, &original.replacen(before, after, 1));
        let expected = control["replay"].as_object().unwrap();
        let original = run_observer(&healthy, &args);
        let changed = run_observer(&mutant, &args);
        let mut discriminating = false;
        for (key, value) in expected {
            if let Some(field) = key.strip_prefix("expected_") {
                let field = format!("observed_{field}");
                assert_eq!(original.get(&field), Some(&scalar(value)), "{id}/{key}");
            } else if !matches!(key.as_str(), "calls" | "location" | "unauthorized_location") {
                let observed = changed.get(key).unwrap_or_else(|| panic!("{id}/{key}"));
                assert_eq!(*observed, scalar(value), "{id}/{key}");
                discriminating |= original.get(key) != Some(observed);
            }
        }
        assert!(
            discriminating,
            "{id} must distinguish the real edited library"
        );
        checked += 1;
    }
    assert_eq!(checked, 11);
}
