//! Bounded execution and fail-closed interpretation of Verus results.

use std::{
    ffi::OsString,
    num::{NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use filament_exact::Cancel;
use filament_process_runner::process::{
    run_bounded_process, ProcessLimits, ProcessOutcome, ProcessRequest,
};

/// Verus release accepted by this runner.
pub const SUPPORTED_VERUS_VERSION: &str = "0.2026.11.02.8bf68ee";

/// Finite resource ceilings applied to both the version probe and verification run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunLimits {
    pub wall_clock: Duration,
    pub memory_bytes: NonZeroU64,
    pub output_bytes: NonZeroUsize,
}

/// A Verus invocation over one generated crate directory.
#[derive(Debug)]
pub struct VerusRunRequest {
    pub executable: PathBuf,
    pub crate_dir: PathBuf,
    /// Exact Rust module path containing the generated proof target.
    pub verify_module: String,
    /// Crate-qualified Verus function symbol, such as `store::Version::attempt_update`.
    pub selected_function: String,
    pub limits: RunLimits,
    pub cancel: Cancel,
}

/// The exact command and tool identity are retained with every result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerusRunRecord {
    pub version: String,
    pub executable: PathBuf,
    pub arguments: Vec<OsString>,
}

/// Terminal result. Only `Proved` represents successful proof evidence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerusRunOutcome {
    Proved,
    ObligationFailed {
        obligation: String,
    },
    TimedOut,
    /// Execution stopped for cancellation or a bounded-resource cause.
    Stopped {
        cause: VerusStopCause,
    },
    Refused {
        reason: String,
    },
    MissingTool,
}

/// Typed process stop causes that cannot establish proof evidence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerusStopCause {
    Cancelled { source: filament_exact::CancelCause },
    OutputOverLimit,
    MemoryLimitExceeded,
    MemoryObservationFailed { detail: String },
    OutputUnread { detail: String },
    InputOverLimit,
    InputUnread { detail: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerusRunResult {
    pub record: Option<VerusRunRecord>,
    pub outcome: VerusRunOutcome,
}

/// Probe the selected executable, then verify `src/lib.rs` under the same process boundary.
pub fn run_verus(request: VerusRunRequest) -> VerusRunResult {
    run_verus_with(request, execute, Instant::now)
}

fn run_verus_with(
    request: VerusRunRequest,
    mut execute: impl FnMut(
        &Path,
        Vec<OsString>,
        RunLimits,
        Cancel,
    ) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), VerusRunOutcome>,
    mut now: impl FnMut() -> Instant,
) -> VerusRunResult {
    let Some(deadline) = now().checked_add(request.limits.wall_clock) else {
        return refused("caller wall-clock duration cannot be represented as a deadline");
    };
    if !request.crate_dir.is_absolute() || !request.crate_dir.join("Cargo.toml").is_file() {
        return refused("crate directory must be absolute and contain Cargo.toml");
    }
    if request.verify_module.is_empty()
        || request.verify_module.chars().any(char::is_whitespace)
        || request.selected_function.is_empty()
        || request.selected_function.chars().any(char::is_whitespace)
    {
        return refused("Verus module and function selectors must be nonempty names");
    }
    let lib = request.crate_dir.join("src/lib.rs");
    let Ok(source) = std::fs::read_to_string(&lib) else {
        return refused("generated Verus library source is unreadable");
    };
    if !source_binds_target(&source, &request.verify_module, &request.selected_function) {
        return refused(
            "selected Verus module/function is absent or ambiguous in generated source",
        );
    }
    let probe = execute(
        &request.executable,
        vec![OsString::from("--version")],
        with_remaining_at(request.limits, deadline, now()),
        request.cancel.clone(),
    );
    let (probe_code, probe_out, probe_err) = match probe {
        Ok(v) => v,
        Err(outcome) => {
            return VerusRunResult {
                record: None,
                outcome,
            }
        }
    };
    if probe_code != Some(0) {
        return refused("Verus version probe did not exit successfully");
    }
    let version_lines = std::str::from_utf8(&probe_out)
        .ok()
        .into_iter()
        .flat_map(str::lines)
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("Version:"))
        .map(str::trim)
        .collect::<Vec<_>>();
    let version = match version_lines.as_slice() {
        [version] if !version.is_empty() && !version.chars().any(char::is_whitespace) => {
            (*version).to_owned()
        }
        _ => {
            return refused(format!(
                "unrecognized Verus version response: stdout={:?}, stderr={:?}",
                String::from_utf8_lossy(&probe_out),
                String::from_utf8_lossy(&probe_err)
            ));
        }
    };
    if version != SUPPORTED_VERUS_VERSION {
        return refused(format!("unsupported Verus version {version}"));
    }

    let mut arguments = vec![
        lib.clone().into_os_string(),
        OsString::from("--crate-type=lib"),
        OsString::from("--edition=2021"),
        OsString::from("--num-threads"),
        OsString::from("1"),
    ];
    if request.verify_module == "root" {
        arguments.push(OsString::from("--verify-root"));
    } else {
        arguments.push(OsString::from("--verify-only-module"));
        arguments.push(OsString::from(&request.verify_module));
    }
    arguments.extend([
        OsString::from("--verify-function"),
        OsString::from(
            request
                .selected_function
                .rsplit("::")
                .next()
                .unwrap_or_default(),
        ),
        OsString::from("--output-json"),
    ]);
    let record = VerusRunRecord {
        version,
        executable: request.executable.clone(),
        arguments: arguments.clone(),
    };
    let run = execute(
        &request.executable,
        arguments,
        with_remaining_at(request.limits, deadline, now()),
        request.cancel,
    );
    let outcome = match run {
        Ok((Some(0), stdout, _stderr))
            if recognized_success(&stdout, &request.verify_module, &request.selected_function) =>
        {
            VerusRunOutcome::Proved
        }
        Ok((Some(_), stdout, stderr)) => match failed_obligation(&stdout, &stderr) {
            Some(obligation) => VerusRunOutcome::ObligationFailed { obligation },
            None => VerusRunOutcome::Refused {
                reason: "Verus exited unsuccessfully without a recognized obligation failure"
                    .into(),
            },
        },
        Ok(_) => VerusRunOutcome::Refused {
            reason: "Verus completed without a recognized exit status".into(),
        },
        Err(outcome) => outcome,
    };
    VerusRunResult {
        record: Some(record),
        outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn summary_accepts_only_the_selected_function_detail() {
        let exact = output_json(1, 0, false);
        let target = "store::Version::attempt_update";
        assert!(recognized_success(&exact, "store", target));
        assert!(!recognized_success(
            &output_json(0, 0, false),
            "other",
            target
        ));
        assert!(!recognized_success(
            &exact,
            "other",
            "other::Other::attempt_update"
        ));
        assert!(!recognized_success(
            &output_json(0, 1, false),
            "store",
            "store::Version::unrelated"
        ));
        assert!(!recognized_success(
            &output_json(2, 0, false),
            "store",
            target
        ));
        assert!(!recognized_success(
            &output_json(1, 2, false),
            "store",
            target
        ));
        assert!(!recognized_success(
            &output_json(1, 0, true),
            "store",
            target
        ));
        assert!(!recognized_success(b"not json", "store", target));
        assert!(!recognized_success(&exact, "", target));
        assert!(!recognized_success(&exact, "store", ""));
    }

    #[test]
    fn source_selector_rejects_wrong_module_and_substring_ambiguity() {
        let source = "mod store { struct Version; verus! { impl Version { fn attempt_update() {} } } } mod unrelated { fn helper() {} }";
        assert!(source_binds_target(
            source,
            "store",
            "store::Version::attempt_update"
        ));
        assert!(!source_binds_target(
            source,
            "missing",
            "missing::Version::attempt_update"
        ));
        assert!(!source_binds_target(
            source,
            "store",
            "store::Version::attempt_update_ext"
        ));
        let prefix_ambiguity = "mod store { struct Version; verus! { impl Version { fn attempt_update() {} fn attempt_update_extended() {} } } }";
        assert!(!source_binds_target(
            prefix_ambiguity,
            "store",
            "store::Version::attempt_update"
        ));
        let duplicate_target = "mod store { struct Version; verus! { impl Version { fn attempt_update() {} } } } mod unrelated { struct Version; verus! { impl Version { fn attempt_update() {} } } }";
        assert!(!source_binds_target(
            duplicate_target,
            "store",
            "store::Version::attempt_update"
        ));
        assert!(!recognized_success(
            &output_json(2, 0, false),
            "store",
            "store::Version::attempt_update"
        ));
    }

    fn output_json(verified: u64, errors: u64, entire_crate: bool) -> Vec<u8> {
        serde_json::json!({
            "verification-results": {
                "is-verifying-entire-crate": entire_crate,
                "verified": verified,
                "errors": errors
            },
            "func-details": {
                "lib::store::Version::attempt_update": {
                    "obligation_proof_notes": [],
                    "failed_proof_notes": []
                },
                "vstd::helper": {
                    "obligation_proof_notes": [],
                    "failed_proof_notes": []
                }
            }
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn caller_deadline_is_shared_across_probe_and_proof() {
        use std::cell::Cell;

        let path = fixture("mod store { struct Version; impl Version { fn attempt_update() {} fn unrelated() {} } }\n");
        let mut run = request(path.clone(), Duration::from_secs(60));
        run.verify_module = "store".into();
        run.selected_function = "store::Version::attempt_update".into();
        let start = Instant::now();
        let elapsed = Cell::new(Duration::ZERO);
        let mut observed = Vec::new();
        let result = run_verus_with(
            run,
            |_, args, limits, _| {
                observed.push((args.clone(), limits.wall_clock));
                if args == [OsString::from("--version")] {
                    elapsed.set(Duration::from_secs(30));
                    Ok((
                        Some(0),
                        format!("Version: {SUPPORTED_VERUS_VERSION}").into_bytes(),
                        vec![],
                    ))
                } else {
                    assert!(args.windows(2).any(|w| {
                        w == [
                            OsString::from("--verify-only-module"),
                            OsString::from("store"),
                        ]
                    }));
                    assert!(args.windows(2).any(|w| w
                        == [
                            OsString::from("--verify-function"),
                            OsString::from("attempt_update")
                        ]));
                    Ok((Some(0), output_json(1, 0, false), vec![]))
                }
            },
            || start + elapsed.get(),
        );
        assert_eq!(result.outcome, VerusRunOutcome::Proved);
        assert_eq!(observed[0].1, Duration::from_secs(60));
        assert_eq!(observed[1].1, Duration::from_secs(30));
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn version_mismatch_refuses_before_proof() {
        use std::cell::Cell;

        let path = fixture("fn identity() {}\n");
        let started_proof = Cell::new(false);
        let start = Instant::now();
        let result = run_verus_with(
            request(path.clone(), Duration::from_secs(10)),
            |_, args, _, _| {
                if args == [OsString::from("--version")] {
                    Ok((Some(0), b"Version: 0.1900.01.01.wrong".to_vec(), vec![]))
                } else {
                    started_proof.set(true);
                    Ok((Some(0), output_json(1, 0, false), vec![]))
                }
            },
            || start,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::Refused { reason } if reason.contains("unsupported Verus version"))
        );
        assert!(!started_proof.get());
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn unrepresentable_wall_clock_deadline_is_refused_without_panicking() {
        use std::cell::Cell;

        let path = fixture("fn identity() {}\n");
        let calls = Cell::new(0);
        let result = run_verus_with(
            request(path.clone(), Duration::MAX),
            |_, _, _, _| {
                calls.set(calls.get() + 1);
                Err(VerusRunOutcome::MissingTool)
            },
            Instant::now,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::Refused { reason } if reason.contains("cannot be represented"))
        );
        assert_eq!(calls.get(), 0);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn process_stops_preserve_cancel_and_resource_causes() {
        use filament_process_runner::launch::CaptureStream;

        let source = filament_exact::CancelCause::Requested;
        assert_eq!(
            map_stop(ProcessOutcome::Cancelled { source }).unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::Cancelled { source }
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::OutputOverLimit {
                stream: CaptureStream::Stdout
            })
            .unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::OutputOverLimit
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::MemoryLimitExceeded).unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::MemoryLimitExceeded
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::MemoryObservationFailed {
                detail: "rss".into()
            })
            .unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::MemoryObservationFailed {
                    detail: "rss".into()
                }
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::OutputUnread {
                stream: CaptureStream::Stderr,
                detail: "pipe".into()
            })
            .unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::OutputUnread {
                    detail: "pipe".into()
                }
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::InputOverLimit).unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::InputOverLimit
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::InputUnread {
                detail: "stdin".into()
            })
            .unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::InputUnread {
                    detail: "stdin".into()
                }
            }
        );
    }

    fn fixture(source: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "verus-run-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(path.join("src")).unwrap();
        fs::write(
            path.join("Cargo.toml"),
            "[package]\nname='proof-fixture'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        fs::write(path.join("src/lib.rs"), source).unwrap();
        path
    }

    fn executable() -> PathBuf {
        std::env::var_os("VERUS_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(
                    "/home/peter/.local/opt/verus/0.2026.11.02.8bf68ee/verus-x86-linux/verus",
                )
            })
    }

    fn request(crate_dir: PathBuf, wall_clock: Duration) -> VerusRunRequest {
        VerusRunRequest {
            executable: executable(),
            crate_dir,
            verify_module: "root".into(),
            selected_function: "identity".into(),
            limits: RunLimits {
                wall_clock,
                memory_bytes: NonZeroU64::new(4 * 1024 * 1024 * 1024).unwrap(),
                output_bytes: NonZeroUsize::new(1024 * 1024).unwrap(),
            },
            cancel: Cancel::new(),
        }
    }

    #[test]
    fn real_verus_proves_small_function() {
        let path = fixture(
            "use vstd::prelude::*;\nverus! { proof fn identity() { assert(1 + 1 == 2); } }\n",
        );
        let result = run_verus(request(path.clone(), Duration::from_secs(30)));
        assert_eq!(result.outcome, VerusRunOutcome::Proved, "{result:?}");
        assert!(result
            .record
            .unwrap()
            .arguments
            .iter()
            .any(|arg| arg == path.join("src/lib.rs").as_os_str()));
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn real_verus_proves_function_inside_selected_module() {
        let path = fixture(
            "pub mod store { use vstd::prelude::*; verus! { proof fn healthy() { assert(1 + 1 == 2); } } }\n",
        );
        let mut run = request(path.clone(), Duration::from_secs(30));
        run.verify_module = "store".into();
        run.selected_function = "store::healthy".into();
        let result = run_verus(run);
        assert_eq!(result.outcome, VerusRunOutcome::Proved, "{result:?}");
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn real_verus_reports_failed_function_inside_selected_module() {
        let path = fixture(
            "pub mod store { use vstd::prelude::*; verus! { proof fn broken() { assert(false); } } }\n",
        );
        let mut run = request(path.clone(), Duration::from_secs(30));
        run.verify_module = "store".into();
        run.selected_function = "store::broken".into();
        let result = run_verus(run);
        assert!(
            matches!(result.outcome, VerusRunOutcome::ObligationFailed { .. }),
            "{result:?}"
        );
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn real_verus_reports_failed_obligation() {
        let path = fixture(
            "use vstd::prelude::*;\nverus! { proof fn false_claim() { assert(false); } }\n",
        );
        let mut run = request(path.clone(), Duration::from_secs(30));
        run.selected_function = "false_claim".into();
        let result = run_verus(run);
        assert!(
            matches!(result.outcome, VerusRunOutcome::ObligationFailed { .. }),
            "{result:?}"
        );
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn real_verus_run_times_out() {
        let path = fixture(
            "use vstd::prelude::*;\nverus! { proof fn timeout() { assert(forall |x: int| x * x >= 0); } }\n",
        );
        let mut run = request(path.clone(), Duration::from_millis(1));
        run.selected_function = "timeout".into();
        let result = run_verus(run);
        assert_eq!(result.outcome, VerusRunOutcome::TimedOut, "{result:?}");
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn missing_verus_is_not_a_pass() {
        let path = fixture("use vstd::prelude::*;\nverus! { proof fn identity() {} }\n");
        let mut run = request(path.clone(), Duration::from_secs(1));
        run.executable = path.join("missing-verus");
        assert_eq!(run_verus(run).outcome, VerusRunOutcome::MissingTool);
        fs::remove_dir_all(path).unwrap();
    }
}

fn execute(
    executable: &Path,
    arguments: Vec<OsString>,
    limits: RunLimits,
    cancel: Cancel,
) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), VerusRunOutcome> {
    let request = ProcessRequest {
        executable: executable.to_owned(),
        arguments,
        stdin: Vec::new(),
        limits: ProcessLimits {
            input_bytes: NonZeroUsize::new(1).expect("one is nonzero"),
            wall_clock: limits.wall_clock,
            output_bytes: limits.output_bytes,
            memory_bytes: Some(limits.memory_bytes),
        },
        cancel,
    };
    let run = run_bounded_process(request).map_err(|error| VerusRunOutcome::Refused {
        reason: format!("bounded process failed: {error}"),
    })?;
    match run.outcome {
        ProcessOutcome::MissingTool => Err(VerusRunOutcome::MissingTool),
        ProcessOutcome::TimedOut => Err(VerusRunOutcome::TimedOut),
        ProcessOutcome::Completed { exit_code, .. } => match (run.stdout, run.stderr) {
            (Some(stdout), Some(stderr)) => Ok((exit_code, stdout, stderr)),
            _ => Err(VerusRunOutcome::Stopped {
                cause: VerusStopCause::OutputUnread {
                    detail: "stdout or stderr was unread".into(),
                },
            }),
        },
        other => match map_stop(other) {
            Some(stopped) => Err(stopped),
            None => Err(VerusRunOutcome::Refused {
                reason: "unrecognized bounded process outcome".into(),
            }),
        },
    }
}

fn map_stop(outcome: ProcessOutcome) -> Option<VerusRunOutcome> {
    let cause = match outcome {
        ProcessOutcome::Cancelled { source } => VerusStopCause::Cancelled { source },
        ProcessOutcome::OutputOverLimit { .. } => VerusStopCause::OutputOverLimit,
        ProcessOutcome::MemoryLimitExceeded => VerusStopCause::MemoryLimitExceeded,
        ProcessOutcome::MemoryObservationFailed { detail } => {
            VerusStopCause::MemoryObservationFailed { detail }
        }
        ProcessOutcome::OutputUnread { detail, .. } => VerusStopCause::OutputUnread { detail },
        ProcessOutcome::InputOverLimit => VerusStopCause::InputOverLimit,
        ProcessOutcome::InputUnread { detail } => VerusStopCause::InputUnread { detail },
        _ => return None,
    };
    Some(VerusRunOutcome::Stopped { cause })
}

fn recognized_success(stdout: &[u8], verify_module: &str, selected_function: &str) -> bool {
    if verify_module.is_empty()
        || verify_module.chars().any(char::is_whitespace)
        || selected_function.is_empty()
        || selected_function.chars().any(char::is_whitespace)
    {
        return false;
    }
    let Ok(summary) = serde_json::from_slice::<serde_json::Value>(stdout) else {
        return false;
    };
    let results = &summary["verification-results"];
    let qualified = format!("lib::{selected_function}");
    let Some(details) = summary["func-details"].as_object() else {
        return false;
    };
    let Some(target) = details.get(&qualified) else {
        return false;
    };
    let notes_clear = target["obligation_proof_notes"]
        .as_array()
        .is_some_and(Vec::is_empty)
        && target["failed_proof_notes"]
            .as_array()
            .is_some_and(Vec::is_empty);
    results["is-verifying-entire-crate"] == false
        && results["verified"].as_u64() == Some(1)
        && results["errors"].as_u64() == Some(0)
        && notes_clear
}

fn source_binds_target(source: &str, module_path: &str, selected_function: &str) -> bool {
    let Ok(file) = syn::parse_file(source) else {
        return false;
    };
    let selected_path = selected_function.split("::").collect::<Vec<_>>();
    let (items, remaining) = if module_path == "root" {
        (&file.items[..], selected_path.as_slice())
    } else {
        let module_segments = module_path.split("::").collect::<Vec<_>>();
        if selected_path.len() <= module_segments.len()
            || selected_path[..module_segments.len()] != module_segments
        {
            return false;
        }
        let Some(items) = module_items(&file.items, module_path) else {
            return false;
        };
        (items, &selected_path[module_segments.len()..])
    };
    let Some(leaf) = selected_path.last() else {
        return false;
    };
    let (exact_mentions, substring_mentions) = function_name_mentions(&file.items, leaf);
    exact_target_count(items, remaining) == 1 && exact_mentions == 1 && substring_mentions == 1
}

fn module_items<'a>(items: &'a [syn::Item], module_path: &str) -> Option<&'a [syn::Item]> {
    if module_path == "root" {
        return Some(items);
    }
    let mut selected = items;
    for segment in module_path.split("::") {
        let mut modules = selected.iter().filter_map(|item| match item {
            syn::Item::Mod(module) if module.ident == segment => Some(module),
            _ => None,
        });
        let module = modules.next()?;
        if modules.next().is_some() || !module.attrs.is_empty() {
            return None;
        }
        selected = module.content.as_ref()?.1.as_slice();
    }
    Some(selected)
}

fn exact_target_count(items: &[syn::Item], path: &[&str]) -> usize {
    match path {
        [function] => items
            .iter()
            .map(|item| match item {
                syn::Item::Fn(item) => usize::from(item.sig.ident == *function),
                syn::Item::Macro(mac) => token_named_functions(mac.mac.tokens.clone(), function),
                _ => 0,
            })
            .sum(),
        [type_name, method] => items
            .iter()
            .map(|item| match item {
                syn::Item::Impl(item) if item.trait_.is_none() => {
                    let matches_type = match item.self_ty.as_ref() {
                        syn::Type::Path(path) if path.qself.is_none() => path.path.is_ident(type_name),
                        _ => false,
                    };
                    if matches_type {
                        item.items
                            .iter()
                            .filter(|item| matches!(item, syn::ImplItem::Fn(function) if function.sig.ident == *method))
                            .count()
                    } else {
                        0
                    }
                }
                syn::Item::Macro(mac) => token_method_functions(mac.mac.tokens.clone(), type_name, method),
                _ => 0,
            })
            .sum(),
        [module, rest @ ..] if !rest.is_empty() => {
            let mut modules = items.iter().filter_map(|item| match item {
                syn::Item::Mod(item) if item.ident == *module => Some(item),
                _ => None,
            });
            let Some(module) = modules.next() else { return 0 };
            if modules.next().is_some() || !module.attrs.is_empty() {
                return 0;
            }
            module
                .content
                .as_ref()
                .map_or(0, |(_, items)| exact_target_count(items, rest))
        }
        _ => 0,
    }
}

fn function_name_mentions(items: &[syn::Item], selected_name: &str) -> (usize, usize) {
    items.iter().fold((0, 0), |sum, item| {
        let found = match item {
            syn::Item::Fn(function) => {
                name_mentions(&function.sig.ident.to_string(), selected_name)
            }
            syn::Item::Impl(implementation) => {
                implementation
                    .items
                    .iter()
                    .fold((0, 0), |sum, item| match item {
                        syn::ImplItem::Fn(function) => {
                            let found =
                                name_mentions(&function.sig.ident.to_string(), selected_name);
                            (sum.0 + found.0, sum.1 + found.1)
                        }
                        _ => sum,
                    })
            }
            syn::Item::Mod(module) => module.content.as_ref().map_or((0, 0), |(_, items)| {
                function_name_mentions(items, selected_name)
            }),
            syn::Item::Macro(mac) => {
                token_function_name_mentions(mac.mac.tokens.clone(), selected_name)
            }
            _ => (0, 0),
        };
        (sum.0 + found.0, sum.1 + found.1)
    })
}

fn name_mentions(name: &str, selected_name: &str) -> (usize, usize) {
    (
        usize::from(name == selected_name),
        usize::from(name.contains(selected_name)),
    )
}

fn token_function_name_mentions(
    tokens: proc_macro2::TokenStream,
    selected_name: &str,
) -> (usize, usize) {
    let trees = tokens.into_iter().collect::<Vec<_>>();
    let local = trees
        .windows(2)
        .filter_map(|pair| {
            if !matches!(&pair[0], proc_macro2::TokenTree::Ident(ident) if ident == "fn") {
                return None;
            }
            let proc_macro2::TokenTree::Ident(name) = &pair[1] else {
                return None;
            };
            Some(name_mentions(&name.to_string(), selected_name))
        })
        .fold((0, 0), |sum, found| (sum.0 + found.0, sum.1 + found.1));
    trees
        .into_iter()
        .filter_map(|tree| match tree {
            proc_macro2::TokenTree::Group(group) => {
                Some(token_function_name_mentions(group.stream(), selected_name))
            }
            _ => None,
        })
        .fold(local, |sum, found| (sum.0 + found.0, sum.1 + found.1))
}

fn token_named_functions(tokens: proc_macro2::TokenStream, name: &str) -> usize {
    let trees = tokens.into_iter().collect::<Vec<_>>();
    let local = trees
        .windows(2)
        .filter(|pair| {
            matches!(&pair[0], proc_macro2::TokenTree::Ident(ident) if ident == "fn")
                && matches!(&pair[1], proc_macro2::TokenTree::Ident(ident) if ident == name)
        })
        .count();
    local
        + trees
            .into_iter()
            .filter_map(|tree| match tree {
                proc_macro2::TokenTree::Group(group) => {
                    Some(token_named_functions(group.stream(), name))
                }
                _ => None,
            })
            .sum::<usize>()
}

fn token_method_functions(
    tokens: proc_macro2::TokenStream,
    type_name: &str,
    method: &str,
) -> usize {
    let trees = tokens.into_iter().collect::<Vec<_>>();
    let mut count = 0;
    for window in trees.windows(2) {
        if matches!(&window[0], proc_macro2::TokenTree::Ident(ident) if ident == type_name)
            && matches!(&window[1], proc_macro2::TokenTree::Group(_))
        {
            if let proc_macro2::TokenTree::Group(group) = &window[1] {
                count += token_named_functions(group.stream(), method);
            }
        }
    }
    count
        + trees
            .into_iter()
            .filter_map(|tree| match tree {
                proc_macro2::TokenTree::Group(group) => {
                    Some(token_method_functions(group.stream(), type_name, method))
                }
                _ => None,
            })
            .sum::<usize>()
}

fn with_remaining_at(limits: RunLimits, deadline: Instant, now: Instant) -> RunLimits {
    RunLimits {
        wall_clock: deadline.saturating_duration_since(now),
        ..limits
    }
}

fn failed_obligation(stdout: &[u8], stderr: &[u8]) -> Option<String> {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    text.lines()
        .map(str::trim)
        .find(|line| {
            line.starts_with("error:")
                && [
                    "assertion failed",
                    "precondition not satisfied",
                    "postcondition not satisfied",
                    "loop invariant",
                    "invariant not maintained",
                    "cannot prove",
                ]
                .iter()
                .any(|diagnostic| line.contains(diagnostic))
        })
        .map(str::to_owned)
}

fn refused(reason: impl Into<String>) -> VerusRunResult {
    VerusRunResult {
        record: None,
        outcome: VerusRunOutcome::Refused {
            reason: reason.into(),
        },
    }
}
