// SPDX-License-Identifier: AGPL-3.0-or-later
//! Verus coverage proof over executed caller Text outcomes for the finite TC-050 class.

use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs,
    num::{NonZeroU64, NonZeroUsize},
    path::Path,
    time::Duration,
};

use filament_process_runner::process::{
    run_bounded_process_with_env_removed, ProcessLimits, ProcessOutcome, ProcessRequest,
};

use super::*;

const DRAW_COUNT: u32 = 3 * 4 * 4;
const COMPLETE: u64 = (1 << DRAW_COUNT) - 1;
const PROOF_MEMORY: u64 = 16_000_000_000;
const VERUS_VERSION: &str = "0.2026.11.02.8bf68ee";
const VERUS_TOOLCHAIN: &str = "1.99.1-x86_64-unknown-linux-gnu";
const ROW: &str = "TC050_ROW";
const EXECUTE_ALL_DRAWS: &str = r#"
    #[test]
    fn execute_caller_text_draws() {
        let alphabet = ["e", "\u{301}", "\u{e9}", "\u{1f600}"];
        for length in 0..3 {
            for first in 0..4 {
                for second in 0..4 {
                    let (utf8, used) = caller_text_payload(length, first, second);
                    let expected = [alphabet[first as usize], alphabet[second as usize]];
                    assert_eq!(&utf8[..used], expected[..length as usize].concat().as_bytes());
                    let agrees = caller_text_agrees(&utf8[..used]);
                    let index = 16 * length + 4 * first + second;
                    println!("TC050_ROW {} {index} {agrees}", module_path!());
                }
            }
        }
    }
}
"#;

/// Run the same generated comparison that the symbolic harness calls, on every
/// draw triple. Each row is present even if the generated admission disagrees.
fn observe(
    crate_directory: &Path,
    target: &Path,
    harnesses: &[CallerTextHarness],
) -> BTreeMap<String, u64> {
    let mut library = String::new();
    let mut rows = BTreeMap::new();
    for harness in harnesses {
        let (module, _) = harness.identity().harness_path.rsplit_once("::").unwrap();
        let (runtime, proof) = harness
            .rust()
            .contents
            .split_once("#[kani::proof]")
            .unwrap();
        assert!(proof.contains("let agrees = caller_text_agrees(&utf8[..used]);"));
        library.push_str(runtime);
        library.push_str(EXECUTE_ALL_DRAWS);
        assert!(rows.insert(module.to_owned(), (0u64, 0u64)).is_none());
    }
    fs::write(crate_directory.join("src/lib.rs"), library).unwrap();
    let manifest = crate_directory.join("Cargo.toml");
    let (outcome, output) = run_bounded(
        Path::new(env!("CARGO")),
        &[
            OsStr::new("test"),
            OsStr::new("--locked"),
            OsStr::new("--offline"),
            OsStr::new("-j"),
            OsStr::new("4"),
            OsStr::new("--lib"),
            OsStr::new("--manifest-path"),
            manifest.as_os_str(),
            OsStr::new("--target-dir"),
            target.as_os_str(),
            OsStr::new("--"),
            OsStr::new("--test-threads=4"),
            OsStr::new("--nocapture"),
        ],
        Some(PROOF_MEMORY),
        &["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"].map(OsStr::new),
    );
    assert!(
        matches!(outcome, ProcessOutcome::Completed { success: true, .. }),
        "caller Text execution: {outcome:?}\n{output}"
    );
    for line in output.lines() {
        let Some((_, row)) = line.split_once(ROW) else {
            continue;
        };
        let values: Vec<_> = row.split_whitespace().collect();
        let [qualified, index, outcome] = values.as_slice() else {
            panic!("invalid TC-050 row: {row}");
        };
        let index: u32 = index.parse().unwrap();
        assert!(index < DRAW_COUNT);
        let bit = 1 << index;
        let (_, module) = qualified.rsplit_once("::").unwrap();
        let (seen, matches) = rows.get_mut(module).expect("an emitted caller Text module");
        assert_eq!(*seen & bit, 0, "duplicate row {module} {index}");
        *seen |= bit;
        if outcome.parse::<bool>().unwrap() {
            *matches |= bit;
        }
    }
    rows.into_iter()
        .map(|(module, (seen, matches))| {
            assert_eq!(seen, COMPLETE, "incomplete execution for {module}");
            (module, matches)
        })
        .collect()
}

fn run_bounded(
    path: &Path,
    args: &[&OsStr],
    memory: Option<u64>,
    clear_env: &[&OsStr],
) -> (ProcessOutcome, String) {
    let run = run_bounded_process_with_env_removed(
        ProcessRequest {
            executable: path.to_path_buf(),
            arguments: args
                .iter()
                .map(|argument| argument.to_os_string())
                .collect(),
            stdin: Vec::new(),
            limits: ProcessLimits {
                input_bytes: NonZeroUsize::MIN,
                output_bytes: NonZeroUsize::new(1 << 20).unwrap(),
                wall_clock: Duration::from_secs(300),
                memory_bytes: memory.map(|bytes| NonZeroU64::new(bytes).unwrap()),
            },
            cancel: filament_exact::Cancel::new(),
        },
        clear_env,
    )
    .expect("invoke the bounded qualification tool");
    let stdout = String::from_utf8(run.stdout.unwrap_or_default()).unwrap();
    let stderr = String::from_utf8(run.stderr.unwrap_or_default()).unwrap();
    (run.outcome, format!("{stdout}\n{stderr}"))
}

fn prove(path: &Path, source: &Path, observations: &BTreeMap<String, u64>, mutated: bool) {
    let mut proof = String::from("use vstd::prelude::*;\nverus! {\n");
    for (module, mask) in observations {
        use std::fmt::Write;
        writeln!(
            proof,
            r#"proof fn {module}(length: u64, first: u64, second: u64)
    requires length < 3, first < 4, second < 4,
{{
    let index = (16 * length + 4 * first + second) as u64;
    assert(index < 48);
    assert(({mask}u64 >> index) & 1u64 == 1u64) by (bit_vector)
        requires index < 48;
}}"#
        )
        .unwrap();
    }
    proof.push_str("}\n");
    fs::write(source, proof).unwrap();
    let (outcome, text) = run_bounded(
        path,
        &[
            OsStr::new("--no-cheating"),
            OsStr::new("--crate-type"),
            OsStr::new("lib"),
            source.as_os_str(),
        ],
        Some(PROOF_MEMORY),
        &[OsStr::new("RUSTUP_TOOLCHAIN")],
    );
    eprintln!("TC-050 Verus {outcome:?}\n{text}");
    if mutated {
        assert!(matches!(
            outcome,
            ProcessOutcome::Completed { success: false, .. }
        ));
        assert!(
            text.contains("`bit_vector` assertion not satisfied")
                && text.contains("1 verified, 1 errors"),
            "{text}"
        );
    } else {
        assert!(matches!(
            outcome,
            ProcessOutcome::Completed { success: true, .. }
        ));
        let summary = format!(
            "verification results:: {} verified, 0 errors",
            2 * observations.len()
        );
        assert!(text.lines().any(|line| line.trim() == summary), "{text}");
    }
}

#[test]
#[ignore = "requires the supported installed Verus and the Exact bounded UTF-8 constructor"]
#[trace("TC-050", "FR-035-AC-4", "FR-035-AC-5")]
fn tc_050_verus_finite_admission_and_mutation() {
    let tool = PathBuf::from(env::var_os("VERUS_BIN").expect("set the supported Verus executable"));
    let (outcome, version) = run_bounded(
        &tool,
        &[OsStr::new("--version")],
        None,
        &[OsStr::new("RUSTUP_TOOLCHAIN")],
    );
    assert!(matches!(
        outcome,
        ProcessOutcome::Completed { success: true, .. }
    ));
    assert!(version
        .lines()
        .any(|line| line.trim().strip_prefix("Version: ") == Some(VERUS_VERSION)));
    assert!(version.lines().any(|line| {
        line.trim()
            .strip_prefix("Toolchain: ")
            .and_then(|value| value.split_whitespace().next())
            == Some(VERUS_TOOLCHAIN)
    }));
    eprintln!("{version}");

    let scratch = caller_text_exact_scratch();
    let target = scratch.path.join("host-target");
    let source = scratch.path.join("finite_caller_text.rs");
    let make = |profile, min, max| {
        generate_caller_text_kani_harness(
            TextType::new(min, max, profile).unwrap(),
            CALLER_TEXT_PAYLOAD_CLASS,
        )
        .unwrap()
    };
    let baselines: Vec<_> = TextProfile::ALL
        .into_iter()
        .flat_map(|profile| [make(profile, 0, 8), make(profile, 1, 1)])
        .collect();
    let observed = observe(&scratch.path, &target, &baselines);
    assert_eq!(observed.len(), 12);
    prove(&tool, &source, &observed, false);

    let mutant = make(TextProfile::Nfc, 1, 1).wrong_admission_for_test();
    let observations = observe(&scratch.path, &target, &[mutant]);
    assert_eq!(observations.len(), 1);
    assert_eq!(
        observations.values().next().unwrap() & 1,
        0,
        "empty payload must disagree"
    );
    prove(&tool, &source, &observations, true);

    let restored = observe(&scratch.path, &target, &[make(TextProfile::Nfc, 1, 1)]);
    assert_eq!(
        restored["caller_text_nfc_1_1"],
        observed["caller_text_nfc_1_1"]
    );
    prove(&tool, &source, &restored, false);
}
