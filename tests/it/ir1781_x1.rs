// SPDX-License-Identifier: AGPL-3.0-or-later
//! Measures the pinned Kani adapter against handwritten, standalone controls.

use std::{
    env, fs,
    io::{Read, Seek, SeekFrom, Write},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use filament_contract_codegen::kani::output::{
    playback::{parse_assertion_playback, playback_blocks, Playback, PlaybackRefusalCode},
    report::{
        members_in_request_order, KaniCheckClass, KaniCheckResult, KaniCheckStatus,
        KaniHarnessReport, KaniHarnessStatus, KaniMemberReport,
    },
};
use filament_exact::Cancel;
use filament_process_runner::{
    launch::{run_bounded_launcher, BoundedLaunch, LaunchOutcome},
    owners::LaunchOwners,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

#[allow(unexpected_cfgs)]
#[path = "../fixtures/ir1781_x1.rs"]
mod subject;

const SOURCE: &str = include_str!("../fixtures/ir1781_x1.rs");
const SOURCE_NAME: &str = "ir1781_x1.rs";
const MAX_MEMORY: u64 = 16_000_000_000;
const TRIAL_LIMIT: Duration = Duration::from_secs(300);
// Leave the existing scope owner time to kill, drain, and reap before the overall deadline.
const LAUNCH_LIMIT: Duration = Duration::from_secs(290);
const REPORT_LIMIT: usize = 16 * 1024 * 1024;
const MUTANT_COVER: &str = "x1 mutant passing edge input";

#[derive(Clone, Copy)]
enum Expected {
    CoveredSuccess,
    UnwindFailure,
    ZeroBoundary,
    UnreachedCover,
    MissingCover,
    PropertyFailure,
    Mutant,
    SameDrawSecond,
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
        if matches!(
            self.expected,
            Expected::Mutant | Expected::SameDrawSecond | Expected::TwoFailures
        ) {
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
        Expected::PropertyFailure,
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
        Expected::PropertyFailure,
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
        Expected::SameDrawSecond,
    ),
    Case::single(
        "two-distinct-failures",
        &["x1::assertion_mutant", "x1::distinct_second_failure"],
        "5",
        Expected::TwoFailures,
    ),
];

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn cgroup_setting(scope: &Path, name: &str) -> Option<u64> {
    fs::read_to_string(scope.join(name))
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn hard_scope() -> (PathBuf, u64) {
    let cgroups = fs::read_to_string("/proc/self/cgroup").unwrap();
    let path = cgroups
        .lines()
        .find_map(|line| line.strip_prefix("0::/"))
        .expect("X1 requires cgroup v2");
    let root = Path::new("/sys/fs/cgroup");
    root.join(path)
        .ancestors()
        .take_while(|ancestor| ancestor.starts_with(root))
        .find_map(|ancestor| {
            let bytes = cgroup_setting(ancestor, "memory.max")?;
            (bytes <= MAX_MEMORY && cgroup_setting(ancestor, "memory.swap.max") == Some(0))
                .then(|| (ancestor.to_path_buf(), bytes))
        })
        .expect("run X1 in an ix-build memory scope with swap disabled")
}

fn bounded(command: Command, start: Instant, members: usize) -> BoundedLaunch {
    run_bounded_launcher(
        command,
        LAUNCH_LIMIT.saturating_sub(start.elapsed()),
        NonZeroUsize::new(members).unwrap(),
        Some(start + LAUNCH_LIMIT),
        &Cancel::new(),
        &LaunchOwners::real(),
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
        || (flag, signed, unsigned) != (true, -3, 258)
        || !subject::admitted(flag, signed, unsigned)
        || !subject::healthy_holds(flag, signed, unsigned)
        || subject::mutant_holds(flag, signed, unsigned)
        || !subject::admitted(true, -3, 259)
        || !subject::mutant_holds(true, -3, 259)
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

// The production report reader owns harness/check status. The X1 fixture also needs the
// tool's literal descriptions and per-harness timings, which the public view omits.
#[derive(Deserialize)]
struct X1Report {
    verification_results: X1Results,
}

#[derive(Deserialize)]
struct X1Results {
    results: Vec<X1Member>,
}

#[derive(Deserialize)]
struct X1Member {
    harness_id: String,
    duration_ms: u64,
    checks: Vec<X1Check>,
}

#[derive(Deserialize)]
struct X1Check {
    id: u64,
    description: String,
}

fn authored_descriptions(
    harness: &str,
    mutant_cover: &'static str,
) -> (&'static str, Option<&'static str>) {
    match harness {
        "x1::loop_zero" | "x1::loop_one" | "x1::loop_four" => {
            (r#""x1 loop count""#, Some("x1 loop reached exit"))
        }
        "x1::false_guard" => (
            r#""x1 unreachable assertion""#,
            Some("x1 false guard cover"),
        ),
        "x1::missing_cover" => (r#""x1 property without mandatory cover""#, None),
        "x1::healthy_stub" | "x1::mutated_stub" => {
            (r#""x1 stub equivalence""#, Some("x1 callee return reached"))
        }
        "x1::recursion" => (
            r#""x1 recursive count""#,
            Some("x1 deepest recursive input"),
        ),
        "x1::panic_control" => ("x1 observed panic", Some("x1 panic input")),
        "x1::healthy_assertion" => (r#""x1 healthy threshold""#, Some("x1 edge input")),
        "x1::assertion_mutant" => (r#""x1 wrong threshold""#, Some(mutant_cover)),
        "x1::second_failure" => (
            r#""x1 second assertion failed""#,
            Some("x1 second assertion reached"),
        ),
        "x1::distinct_second_failure" => (
            r#""x1 distinct second assertion failed""#,
            Some("x1 distinct second cover"),
        ),
        _ => unreachable!("all X1 members are authored in the standalone subject"),
    }
}

fn authored_check<'a>(
    selected: &X1Member,
    member: &'a KaniMemberReport,
    description: &str,
    class: &KaniCheckClass,
) -> Option<&'a KaniCheckResult> {
    if selected.harness_id != member.harness_id {
        return None;
    }
    let mut matches = selected
        .checks
        .iter()
        .filter(|check| check.description == description);
    let id = matches.next()?.id;
    if matches.next().is_some() {
        return None;
    }
    let mut checks = member.report.checks.iter().filter(|check| check.id == id);
    let check = checks.next()?;
    (checks.next().is_none()
        && check.class == *class
        && Path::new(&check.location.file)
            .file_name()
            .is_some_and(|file| file == SOURCE_NAME))
    .then_some(check)
}

struct AuthoredStatuses {
    assertion: Option<KaniCheckStatus>,
    cover: Option<KaniCheckStatus>,
}

fn authored_statuses(
    raw: &X1Member,
    member: &KaniMemberReport,
    mutant_cover: &'static str,
) -> AuthoredStatuses {
    let (assertion, cover) = authored_descriptions(&member.harness_id, mutant_cover);
    let assertion_class = KaniCheckClass::from("assertion".to_owned());
    AuthoredStatuses {
        assertion: authored_check(raw, member, assertion, &assertion_class)
            .map(|check| check.status),
        cover: cover
            .and_then(|description| {
                authored_check(raw, member, description, &KaniCheckClass::Cover)
            })
            .map(|check| check.status),
    }
}

fn inspect_report(
    case: Case,
    report: &[u8],
    stdout: &[u8],
    exit: Option<i32>,
) -> Result<Value, String> {
    inspect_report_with_cover(case, report, stdout, exit, MUTANT_COVER)
}

fn inspect_report_with_cover(
    case: Case,
    report: &[u8],
    stdout: &[u8],
    exit: Option<i32>,
    mutant_cover: &'static str,
) -> Result<Value, String> {
    use KaniCheckStatus::{Failure, Satisfied, Success, Unreachable};

    let requested: Vec<_> = case
        .harnesses
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let members = KaniHarnessReport::parse_batch(report).map_err(|error| error.to_string())?;
    let ordered =
        members_in_request_order(&requested, &members).map_err(|error| error.to_string())?;
    let raw: X1Report = serde_json::from_slice(report).map_err(|error| error.to_string())?;
    let selected: Vec<_> = ordered
        .iter()
        .map(|member| {
            let raw = raw
                .verification_results
                .results
                .iter()
                .find(|raw| raw.harness_id == member.harness_id)
                .ok_or_else(|| format!("no measurements for {}", member.harness_id))?;
            Ok((
                raw.duration_ms,
                authored_statuses(raw, member, mutant_cover),
            ))
        })
        .collect::<Result<_, String>>()?;
    let checks: Vec<_> = ordered
        .iter()
        .zip(&selected)
        .map(|(member, (duration_ms, authored))| {
            json!({
                "harness": member.harness_id,
                "status": format!("{:?}", member.report.status),
                "duration_ms": duration_ms,
                "authored_assertion_status": authored.assertion,
                "authored_cover_status": authored.cover,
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
        && member.covers_total() == member.covers_satisfied()
        && selected[0].1.assertion == Some(Success)
        && selected[0].1.cover == Some(Satisfied);
    let property_failed = exit == Some(1)
        && ordered.iter().zip(&selected).all(|(entry, (_, authored))| {
            entry.report.status == KaniHarnessStatus::Failure
                && authored.assertion == Some(Failure)
                && authored.cover == Some(Satisfied)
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
            if exit == Some(0)
                && member.status == KaniHarnessStatus::Success
                && selected[0].1.assertion == Some(Unreachable)
                && selected[0].1.cover == Some(Unreachable)
                && member.covers_satisfied() == 0 =>
        {
            ("refused_unreached_cover", Value::Null)
        }
        Expected::MissingCover
            if exit == Some(0)
                && member.status == KaniHarnessStatus::Success
                && selected[0].1.assertion == Some(Success)
                && member.covers_total() == 0 =>
        {
            ("refused_missing_cover", Value::Null)
        }
        Expected::PropertyFailure if property_failed => ("property_failure", Value::Null),
        Expected::Mutant if property_failed => (
            "native_confirmed_failure",
            assertion_replay(console()?, case.harnesses[0])?,
        ),
        Expected::SameDrawSecond | Expected::TwoFailures if property_failed => {
            let console = console()?;
            let first = sole_assertion(console, case.harnesses[0])?;
            let first = replay_mutant(&first)?;
            let second = sole_assertion(console, case.harnesses[1]);
            let same_draw = matches!(case.expected, Expected::SameDrawSecond);
            if same_draw && matches!(&second, Err(error) if error == "assertion playback absent") {
                let blocks = playback_blocks(console);
                let mut selected = blocks
                    .iter()
                    .filter(|block| block.harness == case.harnesses[1]);
                let cover = selected
                    .next()
                    .filter(|block| {
                        !block.counterexample
                            && block.test.lines().any(|line| {
                                line == r#"/// Check for `cover`: "x1 second assertion reached""#
                            })
                    })
                    .ok_or_else(|| "missing selected second cover block".to_owned())?;
                if selected.next().is_some()
                    || !cover.test.lines().any(|line| line.trim() == "vec![7],")
                    || !matches!(
                        parse_assertion_playback(cover.test, SOURCE_NAME, case.harnesses[1], 128 * 1024, 8),
                        Err(error) if error.code == PlaybackRefusalCode::Cover
                    )
                {
                    return Err("expected only the second cover draw at byte seven".to_owned());
                }
                (
                    "refused_cover_only_second_witness",
                    json!({"first":first,"second":{
                        "cover_byte":7,"assertion_replay":"absent","native_reproduced":false,
                    }}),
                )
            } else {
                if !matches!(
                    parse_assertion_playback(console, SOURCE_NAME, "all", 128 * 1024, 8),
                    Err(error) if error.code == PlaybackRefusalCode::MultipleAssertions
                ) {
                    return Err("unselected batch did not refuse multiple assertions".to_owned());
                }
                let second = second?;
                let [(comment, bytes)] = second.entries.as_slice() else {
                    return Err("expected exactly one u8 draw for the second assertion".to_owned());
                };
                let [value] = bytes.as_slice() else {
                    return Err("second assertion draw is not one byte".to_owned());
                };
                let assertion = if same_draw {
                    r#": ""x1 second assertion failed"""#
                } else {
                    r#": ""x1 distinct second assertion failed"""#
                };
                if second.check_clause.lines().next() != Some(assertion)
                    || *value != 7
                    || comment.integer != Some(i64::from(*value))
                    || subject::second_holds(*value)
                    || (!same_draw
                        && (!subject::distinct_second_admitted(*value)
                            || !subject::distinct_second_admitted(6)
                            || !subject::second_holds(6)))
                {
                    return Err(
                        "native second assertion did not distinguish the cover and failure draws"
                            .to_owned(),
                    );
                }
                (
                    if same_draw {
                        "same_draw_second_assertion_confirmed"
                    } else {
                        "two_distinct_failures"
                    },
                    json!({"first":first,"second":{
                        "value":value,"native_reproduced":true,
                    }}),
                )
            }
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
        json!({"observed":observed,"report_sha256":digest(report),"members":checks,"replay":replay,"reported_solver":solver}),
    )
}

#[test]
fn ir1781_x1_refuses_the_retained_cover_only_second_witness() {
    let case = CASES
        .iter()
        .copied()
        .find(|case| case.name == "two-failures")
        .unwrap();
    let evidence = inspect_report_with_cover(
        case,
        include_bytes!("../../docs/qualification/ir1781-evidence/cover-only-batch.report.json"),
        include_bytes!("../../docs/qualification/ir1781-evidence/cover-only-batch.stdout.txt"),
        Some(1),
        "x1 edge input",
    )
    .unwrap();
    assert_eq!(evidence["observed"], "refused_cover_only_second_witness");
    assert_eq!(evidence["replay"]["first"]["native_reproduced"], true);
    assert_eq!(evidence["replay"]["second"]["native_reproduced"], false);
}

#[test]
fn ir1781_x1_requires_the_authored_check_and_its_status() {
    let check = |id, category: &str, status: &str, description: &str| {
        json!({
            "id": id,
            "category": category,
            "status": status,
            "description": description,
            "location": {"file": SOURCE_NAME, "line": "1"},
        })
    };
    let report = |harness: &str, status: &str, checks: Vec<Value>| {
        serde_json::to_vec(&json!({
            "metadata": {"version": "1.0"},
            "verification_results": {"results": [{
                "harness_id": harness, "status": status, "duration_ms": 4, "checks": checks,
            }]},
        }))
        .unwrap()
    };
    let positive = CASES
        .iter()
        .copied()
        .find(|case| case.name == "healthy-stub")
        .unwrap();
    let negative = CASES
        .iter()
        .copied()
        .find(|case| case.name == "wrong-stub")
        .unwrap();
    let incidental = check(1, "overflow", "Success", "compiler check");
    let cover = check(2, "cover", "Satisfied", "x1 callee return reached");
    let named = check(3, "assertion", "Success", r#""x1 stub equivalence""#);
    let failed = check(4, "assertion", "Failure", "different failed assertion");
    let no_authored = report(
        positive.harnesses[0],
        "Success",
        vec![incidental.clone(), cover.clone()],
    );
    assert!(inspect_report(positive, &no_authored, b"", Some(0)).is_err());

    let unrelated_cover = check(2, "cover", "Satisfied", "different cover");
    let wrong_cover = report(
        positive.harnesses[0],
        "Success",
        vec![incidental, unrelated_cover, named.clone()],
    );
    assert!(inspect_report(positive, &wrong_cover, b"", Some(0)).is_err());

    let wrong_failure = report(
        negative.harnesses[0],
        "Failure",
        vec![cover.clone(), named.clone(), failed],
    );
    assert!(inspect_report(negative, &wrong_failure, b"", Some(1)).is_err());

    let accepted = report(positive.harnesses[0], "Success", vec![cover, named]);
    let evidence = inspect_report(positive, &accepted, b"", Some(0)).unwrap();
    assert_eq!(evidence["members"][0]["duration_ms"], 4);
}

fn run_trial(kani: &Path, root: &Path, scope: &Path, limit: u64, round: &str, case: Case) -> Value {
    let start = Instant::now();
    let mut peak = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(scope.join("memory.peak"))
        .expect("open ix-build memory.peak for per-trial measurement");
    // The reset affects this file description only. Its reading includes the host and verifier.
    peak.write_all(b"0\n").expect("reset the per-trial peak");
    let name = format!("{round}-{}", case.name);
    let output = root.join(&name);
    fs::create_dir(&output).unwrap();
    fs::write(output.join(SOURCE_NAME), SOURCE).unwrap();
    let mut command = Command::new(kani);
    let args = case.args();
    command.current_dir(&output).args(&args);
    let launch_start = start.elapsed();
    let launch = bounded(command, start, case.harnesses.len());
    let launched = start.elapsed();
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
                report_bytes(&output.join("report.json"))
                    .and_then(|report| inspect_report(case, &report, &streams.stdout, exit_code))
            };
            match checked {
                Ok(observation) => json!({"observation":observation,"exit_code":exit_code}),
                Err(error) => json!({"error":error,"exit_code":exit_code}),
            }
        }
        outcome => json!({"error":format!("runner did not complete: {outcome:?}")}),
    };
    let mut peak_bytes = String::new();
    peak.seek(SeekFrom::Start(0))
        .expect("rewind per-trial peak");
    peak.read_to_string(&mut peak_bytes)
        .expect("read per-trial peak");
    let peak_bytes: u64 = peak_bytes.trim().parse().expect("numeric per-trial peak");
    let elapsed = start.elapsed();
    let complete = elapsed <= TRIAL_LIMIT
        && peak_bytes > 0
        && peak_bytes <= limit
        && cgroup_setting(scope, "memory.max") == Some(limit)
        && cgroup_setting(scope, "memory.swap.max") == Some(0)
        && examined["error"].is_null();
    json!({
        "case":case.name,"round":round,"directory":name,"args":args,
        "launcher_ms":(launched - launch_start).as_millis(),"wall_ms":elapsed.as_millis(),
        "postprocess_ms":(elapsed - launched).as_millis(),
        "wall_limit_ms":TRIAL_LIMIT.as_millis(),"launch_limit_ms":LAUNCH_LIMIT.as_millis(),
        "memory":{
            "source":"enclosing_cgroup_v2_memory.peak_per_open",
            "peak_bytes":peak_bytes,"effective_limit_bytes":limit,"effective_swap_limit_bytes":0,
        },
        "valid":complete,"result":examined,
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
    let (scope, limit) = hard_scope();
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
            let row = run_trial(&kani, &out, &scope, limit, round, case);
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
            "enclosing_memory_limit_bytes": limit,
            "enclosing_swap_limit_bytes": 0,
            "enclosing_lifetime_peak_at_record_bytes": cgroup_setting(&scope, "memory.peak")
                .expect("read the enclosing lifetime peak"),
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
