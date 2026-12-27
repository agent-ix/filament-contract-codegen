// SPDX-License-Identifier: AGPL-3.0-or-later
//! Measures the pinned Kani adapter against handwritten, standalone controls.

use std::{
    env, fs,
    io::Read,
    num::{NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use filament_contract_codegen::kani::output::{
    playback::{parse_assertion_playback, playback_blocks, Playback},
    report::{members_in_request_order, KaniHarnessReport, KaniHarnessStatus},
};
use filament_exact::Cancel;
use filament_process_runner::{
    launch::{run_bounded_launcher_with_memory_limit, BoundedLaunch, LaunchOutcome},
    owners::LaunchOwners,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

#[allow(unexpected_cfgs)]
#[path = "../fixtures/ir1781_x1.rs"]
mod subject;

const SOURCE: &str = include_str!("../fixtures/ir1781_x1.rs");
const SOURCE_NAME: &str = "ir1781_x1.rs";
const MAX_MEMORY: NonZeroU64 = NonZeroU64::new(16_000_000_000).unwrap();
const TRIAL_LIMIT: Duration = Duration::from_secs(300);
// Leave the existing scope owner time to kill, drain, and reap before the overall deadline.
const LAUNCH_LIMIT: Duration = Duration::from_secs(290);
const REPORT_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy)]
enum Expected {
    CoveredSuccess,
    UnwindFailure,
    ZeroBoundary,
    UnreachedCover,
    MissingCover,
    PropertyFailure(&'static str),
    Mutant,
    TwoFailures,
}

#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    harnesses: &'static [&'static str],
    unwind: &'static str,
    stub: bool,
    expected: Expected,
}

impl Case {
    const fn single(
        name: &'static str,
        harnesses: &'static [&'static str],
        unwind: &'static str,
        expected: Expected,
    ) -> Self {
        Self {
            name,
            harnesses,
            unwind,
            stub: false,
            expected,
        }
    }

    const fn with_stub(mut self) -> Self {
        self.stub = true;
        self
    }

    fn args(self) -> Vec<String> {
        let mut args: Vec<_> = [
            SOURCE_NAME,
            "-Z",
            "unstable-options",
            "--exact",
            "--solver",
            "cadical",
            "--unwind",
            self.unwind,
            "--export-json",
            "report.json",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        if self.stub {
            args.extend(["-Z".to_owned(), "stubbing".to_owned()]);
        }
        if matches!(self.expected, Expected::Mutant | Expected::TwoFailures) {
            args.extend([
                "-Z".to_owned(),
                "concrete-playback".to_owned(),
                "--concrete-playback".to_owned(),
                "print".to_owned(),
            ]);
        }
        for harness in self.harnesses {
            args.extend(["--harness".to_owned(), (*harness).to_owned()]);
        }
        args
    }
}

const MUTANT: Case = Case::single(
    "assertion-mutant",
    &["x1::assertion_mutant"],
    "5",
    Expected::Mutant,
);

const CASES: &[Case] = &[
    Case::single(
        "loop-zero-exact",
        &["x1::loop_zero"],
        "1",
        Expected::CoveredSuccess,
    ),
    Case::single(
        "loop-zero-short",
        &["x1::loop_zero"],
        "0",
        Expected::ZeroBoundary,
    ),
    Case::single(
        "loop-one-exact",
        &["x1::loop_one"],
        "2",
        Expected::CoveredSuccess,
    ),
    Case::single(
        "loop-one-short",
        &["x1::loop_one"],
        "1",
        Expected::UnwindFailure,
    ),
    Case::single(
        "loop-four-exact",
        &["x1::loop_four"],
        "5",
        Expected::CoveredSuccess,
    ),
    Case::single(
        "loop-four-short",
        &["x1::loop_four"],
        "4",
        Expected::UnwindFailure,
    ),
    Case::single(
        "false-guard",
        &["x1::false_guard"],
        "5",
        Expected::UnreachedCover,
    ),
    Case::single(
        "missing-cover",
        &["x1::missing_cover"],
        "5",
        Expected::MissingCover,
    ),
    Case::single(
        "healthy-stub",
        &["x1::healthy_stub"],
        "5",
        Expected::CoveredSuccess,
    )
    .with_stub(),
    Case::single(
        "wrong-stub",
        &["x1::mutated_stub"],
        "5",
        Expected::PropertyFailure("x1 stub equivalence"),
    )
    .with_stub(),
    Case::single(
        "recursion",
        &["x1::recursion"],
        "6",
        Expected::CoveredSuccess,
    ),
    Case::single(
        "short-recursion",
        &["x1::recursion"],
        "2",
        Expected::UnwindFailure,
    ),
    Case::single(
        "panic",
        &["x1::panic_control"],
        "5",
        Expected::PropertyFailure("x1 observed panic"),
    ),
    Case::single(
        "healthy-assertion",
        &["x1::healthy_assertion"],
        "5",
        Expected::CoveredSuccess,
    ),
    MUTANT,
    Case::single(
        "two-failures",
        &["x1::assertion_mutant", "x1::second_failure"],
        "5",
        Expected::TwoFailures,
    ),
];

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn bounded(command: Command, start: Instant, members: usize) -> BoundedLaunch {
    run_bounded_launcher_with_memory_limit(
        command,
        LAUNCH_LIMIT.saturating_sub(start.elapsed()),
        NonZeroUsize::new(members).unwrap(),
        Some(start + LAUNCH_LIMIT),
        &Cancel::new(),
        &LaunchOwners::real(),
        Some(MAX_MEMORY),
    )
    .expect("start the existing bounded process runner")
}

fn report_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let mut report = Vec::new();
    fs::File::open(path)
        .map_err(|error| error.to_string())?
        .take((REPORT_LIMIT + 1) as u64)
        .read_to_end(&mut report)
        .map_err(|error| error.to_string())?;
    (report.len() <= REPORT_LIMIT)
        .then_some(report)
        .ok_or_else(|| "raw report exceeded its byte bound".to_owned())
}

fn sole_assertion<'text>(console: &'text str, harness: &str) -> Result<Playback<'text>, String> {
    let blocks = playback_blocks(console);
    // The strict parser sees the complete fenced block, with its original header checked here.
    // A truncated final block must not be concealed by an earlier valid one.
    if blocks.len() != console.matches("Concrete playback unit test for").count() {
        return Err("incomplete playback framing".to_owned());
    }
    let mut matching = blocks
        .iter()
        .filter(|block| block.harness == harness && block.counterexample);
    let block = matching
        .next()
        .ok_or_else(|| "assertion playback absent".to_owned())?;
    if matching.next().is_some() {
        return Err("duplicate assertion playback".to_owned());
    }
    let playback = parse_assertion_playback(block.test, SOURCE_NAME, harness, 128 * 1024, 8)
        .map_err(|error| format!("strict assertion reader refused {:?}", error.code))?;
    if playback.harness != harness {
        return Err("assertion playback harness identity differs".to_owned());
    }
    Ok(playback)
}

fn replay_mutant(playback: &Playback<'_>) -> Result<Value, String> {
    let [(flag, flag_bytes), (signed, signed_bytes), (unsigned, unsigned_bytes)] =
        playback.entries.as_slice()
    else {
        return Err("expected the Boolean, i8, u16 draw order".to_owned());
    };
    let (flag_byte, signed_byte, unsigned_bytes) = match (
        flag_bytes.as_slice(),
        signed_bytes.as_slice(),
        unsigned_bytes.as_slice(),
    ) {
        ([flag @ (0 | 1)], [signed], [low, high]) => (*flag, *signed, [*low, *high]),
        _ => return Err("invalid Boolean, i8 or u16 playback width".to_owned()),
    };
    let decoded = (
        flag_byte == 1,
        i8::from_le_bytes([signed_byte]),
        u16::from_le_bytes(unsigned_bytes),
    );
    if flag.boolean != Some(decoded.0)
        || signed.integer != Some(i64::from(decoded.1))
        || unsigned.integer != Some(i64::from(decoded.2))
    {
        return Err("playback comments disagree with decoded values".to_owned());
    }
    let (flag, signed, unsigned) = decoded;
    if !playback.check_clause.contains("x1 wrong threshold")
        || !subject::admitted(flag, signed, unsigned)
        || !subject::healthy_holds(flag, signed, unsigned)
        || subject::mutant_holds(flag, signed, unsigned)
    {
        return Err(
            "the handwritten native subject did not reproduce the selected failure".to_owned(),
        );
    }
    Ok(json!({"flag":flag,"signed":signed,"unsigned":unsigned,"native_reproduced":true}))
}

fn assertion_replay(console: &str, harness: &str) -> Result<Value, String> {
    let playback = sole_assertion(console, harness)?;
    let mut observation = replay_mutant(&playback)?;
    // Mutate the retained console bytes as data. The closing fence of the last complete block
    // must be present even when an earlier block looks usable.
    let last_fence = console
        .rfind("```")
        .ok_or_else(|| "Kani printed no fence".to_owned())?;
    let truncated = sole_assertion(&console[..last_fence], harness).err();
    let duplicated = sole_assertion(&format!("{console}\n{console}"), harness).err();
    if truncated.as_deref() != Some("incomplete playback framing")
        || duplicated.as_deref() != Some("duplicate assertion playback")
    {
        return Err("failed to refuse truncated or duplicate playback".to_owned());
    }
    observation["truncated_refusal"] = json!(truncated);
    observation["duplicate_refusal"] = json!(duplicated);
    Ok(observation)
}

fn inspect_report(
    case: Case,
    path: &Path,
    stdout: &[u8],
    exit: Option<i32>,
) -> Result<Value, String> {
    let report = report_bytes(path)?;
    let requested: Vec<_> = case
        .harnesses
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let members = KaniHarnessReport::parse_batch(&report).map_err(|error| error.to_string())?;
    let ordered =
        members_in_request_order(&requested, &members).map_err(|error| error.to_string())?;
    let checks: Vec<_> = ordered
        .iter()
        .map(|member| {
            json!({
                "harness": member.harness_id,
                "status": format!("{:?}", member.report.status),
                "property_successes": member.report.property_successes(),
                "covers_total": member.report.covers_total(),
                "covers_satisfied": member.report.covers_satisfied(),
                "unwind_failed": member.report.failed_unwinding(),
                "check_statuses": member.report.checks.iter().map(|check| json!({
                    "id":check.id, "class":check.class, "status":check.status,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let member = &ordered[0].report;
    let complete_covered = exit == Some(0)
        && member.status == KaniHarnessStatus::Success
        && member.covers_satisfied() > 0
        && member.covers_total() == member.covers_satisfied()
        && member.property_successes() > 0;
    let property_failed = exit == Some(1)
        && ordered.iter().all(|entry| {
            entry.report.status == KaniHarnessStatus::Failure
                && entry.report.failed_property()
                && !entry.report.failed_unwinding()
        });
    let console = || std::str::from_utf8(stdout).map_err(|error| error.to_string());
    let (observed, replay) = match case.expected {
        Expected::CoveredSuccess if complete_covered => ("covered_success", Value::Null),
        Expected::UnwindFailure | Expected::ZeroBoundary
            if exit == Some(1) && member.failed_unwinding() =>
        {
            ("unwind_failure", Value::Null)
        }
        Expected::ZeroBoundary if complete_covered => ("zero_has_no_iterations", Value::Null),
        Expected::UnreachedCover
            if member.covers_total() > 0
                && member.covers_satisfied() == 0
                && !member.failed_property()
                && !member.failed_unwinding() =>
        {
            ("refused_unreached_cover", Value::Null)
        }
        Expected::MissingCover
            if member.covers_total() == 0 && member.property_successes() > 0 && exit == Some(0) =>
        {
            ("refused_missing_cover", Value::Null)
        }
        Expected::PropertyFailure(marker)
            if property_failed
                && report
                    .windows(marker.len())
                    .any(|window| window == marker.as_bytes()) =>
        {
            ("property_failure", Value::Null)
        }
        Expected::Mutant if property_failed => (
            "native_confirmed_failure",
            assertion_replay(console()?, case.harnesses[0])?,
        ),
        Expected::TwoFailures if property_failed => {
            let console = console()?;
            let first = sole_assertion(console, case.harnesses[0])?;
            let second = sole_assertion(console, case.harnesses[1])?;
            let replay = replay_mutant(&first)?;
            let second_bytes = second.entries.as_slice();
            if !second.check_clause.contains("x1 second assertion failed")
                || second_bytes.len() != 1
                || second_bytes[0].1 != [7]
                || parse_assertion_playback(console, SOURCE_NAME, "all", 128 * 1024, 8).is_ok()
            {
                return Err("failed to distinguish the two assertion witnesses".to_owned());
            }
            ("two_distinct_failures", replay)
        }
        _ => {
            return Err(format!(
                "unexpected outcome for {}: exit {exit:?}, {checks:?}",
                case.name
            ))
        }
    };
    let solver = console()?
        .lines()
        .find_map(|line| line.strip_prefix("Solving with "));
    Ok(
        json!({"observed":observed,"report_sha256":digest(&report),"members":checks,"replay":replay,"reported_solver":solver}),
    )
}

fn run_trial(kani: &Path, root: &Path, round: &str, case: Case) -> Value {
    let start = Instant::now();
    let name = format!("{round}-{}", case.name);
    let output = root.join(&name);
    fs::create_dir(&output).unwrap();
    fs::write(output.join(SOURCE_NAME), SOURCE).unwrap();
    let mut command = Command::new(kani);
    let args = case.args();
    command.current_dir(&output).args(&args);
    let launch = bounded(command, start, case.harnesses.len());
    let launcher_ms = start.elapsed().as_millis();
    let memory = serde_json::to_value(launch.memory).unwrap();
    let examined = match launch.outcome {
        LaunchOutcome::Completed {
            exit_code, streams, ..
        } => {
            fs::write(output.join("stdout.txt"), &streams.stdout).unwrap();
            fs::write(output.join("stderr.txt"), &streams.stderr).unwrap();
            let checked = if matches!(case.expected, Expected::ZeroBoundary)
                && !output.join("report.json").exists()
                && exit_code.is_some_and(|code| code != 0)
                && streams.merged_text().lines().any(|line| {
                    line.to_lowercase().contains("invalid value")
                        && line.contains("--unwind")
                        && line.contains('0')
                }) {
                Ok(json!({"observed":"tool_refused_zero_unwind"}))
            } else {
                inspect_report(
                    case,
                    &output.join("report.json"),
                    &streams.stdout,
                    exit_code,
                )
            };
            match checked {
                Ok(observation) => json!({"observation":observation,"exit_code":exit_code}),
                Err(error) => json!({"error":error,"exit_code":exit_code}),
            }
        }
        outcome => json!({"error":format!("runner did not complete: {outcome:?}")}),
    };
    let elapsed = start.elapsed();
    let complete = elapsed <= TRIAL_LIMIT
        && memory["peakResidentBytes"].as_u64().is_some()
        && memory["enforcementError"].is_null()
        && examined["error"].is_null();
    json!({
        "case":case.name,"round":round,"directory":name,"args":args,
        "launcher_ms":launcher_ms,"wall_ms":elapsed.as_millis(),
        "wall_limit_ms":TRIAL_LIMIT.as_millis(),"launch_limit_ms":LAUNCH_LIMIT.as_millis(),
        "memory_limit_bytes":MAX_MEMORY.get(),"memory":memory,"valid":complete,"result":examined,
    })
}

#[test]
#[ignore = "IR-1781 X1: installed pinned Kani/CBMC and hard process scope"]
fn ir1781_x1_pinned_standalone_controls() {
    assert_eq!(
        env::consts::ARCH,
        "x86_64",
        "the control pins little-endian draws"
    );
    let out = PathBuf::from(env::var_os("IR1781_EVIDENCE_DIR").expect("set IR1781_EVIDENCE_DIR"));
    let kani = PathBuf::from(env::var_os("IR1781_KANI_BIN").expect("set IR1781_KANI_BIN"));
    assert!(out.is_absolute() && kani.is_absolute());
    fs::create_dir(&out).expect("evidence output must be a new directory");
    let start = Instant::now();
    let mut version = Command::new(&kani);
    version.arg("--version").current_dir(&out);
    let version = bounded(version, start, 1);
    let LaunchOutcome::Completed {
        exited_successfully: true,
        streams,
        ..
    } = version.outcome
    else {
        panic!(
            "cannot verify requested Kani/CBMC versions: {:?}",
            version.outcome
        );
    };
    let version = String::from_utf8(streams.stdout).unwrap();
    assert!(version.contains("Kani Rust Verifier 0.68.0 (standalone)"));
    assert!(version.contains("CBMC 6.11.0"));
    fs::write(out.join("versions.txt"), &version).unwrap();
    let smoke = env::var_os("IR1781_SMOKE").is_some();
    let cases = if smoke {
        std::slice::from_ref(&MUTANT)
    } else {
        CASES
    };
    let rounds: &[&str] = if smoke { &["smoke"] } else { &["cold", "warm"] };
    let mut rows = Vec::new();
    for round in rounds {
        for &case in cases {
            let row = run_trial(&kani, &out, round, case);
            fs::write(
                out.join(format!("{round}-{}.json", case.name)),
                serde_json::to_vec_pretty(&row).unwrap(),
            )
            .unwrap();
            println!("{row}");
            rows.push(row);
        }
    }
    fs::write(
        out.join("summary.json"),
        serde_json::to_vec_pretty(&json!({
            "tool_versions": version.trim(),
            "launcher_sha256": digest(&fs::read(kani).unwrap()),
            "source_sha256": digest(SOURCE.as_bytes()),
            "cache_condition": "Each run uses a fresh scratch directory. Cold and warm denote first and repeated control sets; OS and installed-tool caches are not reset.",
            "runs": rows,
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(
        rows.iter().all(|row| row["valid"] == true),
        "at least one X1 control failed; retained evidence: {out:?}"
    );
}
