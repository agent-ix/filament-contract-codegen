// SPDX-License-Identifier: AGPL-3.0-or-later
#[path = "../../../crates/kani-gen/src/kani/generate/proof_table.rs"]
mod table;
use ix_trace_rs::trace;
use std::collections::BTreeSet;
use table::{CONTROLS, DECIMAL_CONTROLS, DECIMAL_PROOFS, PROOFS};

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
        .chain(DECIMAL_PROOFS.iter().map(|row| row.4))
        .chain(DECIMAL_CONTROLS.iter().map(|row| row.1))
    {
        assert!(functions.remove(name), "missing or duplicate proof {name}");
    }
    assert!(functions.is_empty(), "unregistered proofs {functions:?}");
}

#[test]
#[ignore = "requires installed Kani and CaDiCaL"]
#[trace("FR-038-AC-4")]
fn installed_agreement() {
    for (name, control, unwind) in PROOFS
        .iter()
        .map(|row| (row.2, false, 8))
        .chain(CONTROLS.iter().map(|row| (row.1, true, 8)))
        .chain(DECIMAL_PROOFS.iter().map(|row| (row.4, false, row.5)))
        .chain(DECIMAL_CONTROLS.iter().map(|control| {
            let row = DECIMAL_PROOFS
                .iter()
                .find(|row| row.0 == control.0)
                .expect("Decimal control must name a proof row");
            (control.1, true, row.5)
        }))
    {
        eprintln!("Checking {name}");
        let unwind = unwind.to_string();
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
                &unwind,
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
