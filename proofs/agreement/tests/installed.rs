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
        ])
    {
        assert!(functions.remove(name), "missing or duplicate proof {name}");
    }
    assert!(functions.is_empty(), "unregistered proofs {functions:?}");
}

#[test]
#[ignore = "requires installed Kani and CaDiCaL"]
#[trace("FR-038-AC-4")]
fn installed_agreement() {
    for (name, control) in PROOFS
        .iter()
        .map(|row| (row.2, false))
        .chain(CONTROLS.iter().map(|row| (row.1, true)))
        .chain([
            (table::COMPOSITE_EQUALITY_STEP, false),
            (table::COMPOSITE_EQUALITY_STEP_CONTROL, true),
        ])
    {
        check_installed_agreement(name, control, 600);
    }
}

#[test]
#[ignore = "requires installed Kani and CaDiCaL"]
#[trace("FR-038-AC-4")]
fn installed_multiplication_agreement() {
    check_installed_agreement("mul", false, 600);
}

#[test]
#[ignore = "requires installed Kani and CaDiCaL"]
#[trace("FR-038-AC-4")]
fn installed_decimal_equality_agreement() {
    check_installed_agreement("decimal_eq", false, 300);
    check_installed_agreement("decimal_ne", false, 300);
    check_installed_agreement("bad_decimal_eq", true, 300);
}

fn check_installed_agreement(name: &str, control: bool, timeout_seconds: u64) {
    eprintln!("Checking {name}");
    let mut command = std::process::Command::new(env!("CARGO"));
    command.args([
        "kani",
        "-p",
        "codegen-agreement",
        "--harness",
        name,
        "--exact",
        "--solver",
        "cadical",
        "--unwind",
        "8",
        "--output-format",
        "regular",
    ]);
    let output = filament_codegen_kani_run::kani::run::run_installed_control(
        command,
        std::time::Duration::from_secs(timeout_seconds),
        None,
    )
    .expect("run the agreement selector under an enforced memory scope");
    eprintln!(
        "{name} applied memory ceiling={} bytes, observation={:?}",
        output.memory_ceiling, output.memory
    );
    let text = String::from_utf8_lossy(&output.streams.stdout);
    let valid = if control {
        output.exit_code == 1
            && text.contains("Failed Checks: \"machine agrees with Exact\"")
            && text.matches(" - Status: FAILURE").count() == 1
    } else {
        output.exit_code == 0
            && text.contains("VERIFICATION:- SUCCESSFUL")
            && text.contains("2 of 2 cover properties satisfied")
    };
    if !valid {
        let tail = text.lines().rev().take(26).collect::<Vec<_>>();
        panic!(
            "{name} unexpected Kani result {:?} {tail:?} {}",
            output.exit_code,
            String::from_utf8_lossy(&output.streams.stderr)
        );
    }
}
