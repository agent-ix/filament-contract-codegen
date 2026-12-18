// SPDX-License-Identifier: AGPL-3.0-or-later
#[path = "../../../crates/kani-gen/src/kani/generate/proof_table.rs"]
mod table;
use ix_trace_rs::trace;
use std::collections::BTreeSet;
use table::{CONTROLS, PROOFS};

#[test]
#[trace("FR-038-AC-4")]
fn every_selector_names_a_generated_proof() {
    let file = syn::parse_file(include_str!(concat!(env!("OUT_DIR"), "/proofs.rs"))).unwrap();
    let mut functions = BTreeSet::new();
    for item in file.items {
        let syn::Item::Fn(f) = item else {
            continue;
        };
        if f.attrs.iter().any(|a| {
            a.path()
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .eq(["kani", "proof"])
        }) {
            assert!(functions.insert(f.sig.ident.to_string()));
        }
    }
    for name in PROOFS
        .iter()
        .map(|row| row.2)
        .chain(CONTROLS.iter().map(|row| row.1))
        .chain([
            table::COMPOSITE_EQUALITY_STEP,
            table::COMPOSITE_EQUALITY_STEP_CONTROL,
            table::ENUM_RANK_AGREEMENT,
            table::ENUM_RANK_AGREEMENT_CONTROL,
        ])
    {
        assert!(functions.remove(name), "missing or duplicate proof {name}");
    }
    assert!(functions.is_empty(), "unregistered proofs {functions:?}");
}

#[test]
#[ignore = "requires installed Kani and CaDiCaL"]
#[trace("FR-038-AC-4", "FR-049-AC-12")]
fn installed_agreement() {
    for (name, control) in PROOFS
        .iter()
        .map(|row| (row.2, false))
        .chain(CONTROLS.iter().map(|row| (row.1, true)))
        .chain([
            (table::COMPOSITE_EQUALITY_STEP, false),
            (table::COMPOSITE_EQUALITY_STEP_CONTROL, true),
            (table::ENUM_RANK_AGREEMENT, false),
            (table::ENUM_RANK_AGREEMENT_CONTROL, true),
        ])
    {
        eprintln!("Checking {name}");
        let unwind = match name {
            table::ENUM_RANK_AGREEMENT | table::ENUM_RANK_AGREEMENT_CONTROL => {
                table::ENUM_RANK_AGREEMENT_UNWIND
            }
            _ => "8",
        };
        let output = std::process::Command::new(env!("CARGO"))
            .args([
                "kani",
                "-p",
                "codegen-agreement",
                "--harness",
                name,
                "--exact",
                "--solver",
                "cadical",
                "--unwind",
                unwind,
                "--output-format",
                "regular",
            ])
            .output()
            .expect("launch cargo kani");
        let text = String::from_utf8_lossy(&output.stdout);
        let valid = if control {
            output.status.code() == Some(1)
                && text.contains("Failed Checks: \"machine agrees with Exact\"")
                && text.matches(" - Status: FAILURE").count() == 1
        } else {
            output.status.success()
                && text.contains("VERIFICATION:- SUCCESSFUL")
                && text.contains("2 of 2 cover properties satisfied")
        };
        if !valid {
            let tail = text.lines().rev().take(26).collect::<Vec<_>>();
            panic!(
                "{name} unexpected Kani result {:?} {tail:?} {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
