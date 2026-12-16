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
    /// Exact Verus module path selected for this invocation.
    pub verify_module: String,
    /// Selected function name within `verify_module`.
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

    let arguments = vec![
        OsString::from("--verify-only-module"),
        OsString::from(&request.verify_module),
        OsString::from("--verify-function"),
        OsString::from(&request.selected_function),
        OsString::from("--crate-type"),
        OsString::from("lib"),
        OsString::from("--output-json"),
        lib.into_os_string(),
    ];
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
    fn summary_accepts_only_one_selected_module_function() {
        let exact = output_json(1, 0, false);
        assert!(recognized_success(&exact, "store", "attempt_update"));
        assert!(!recognized_success(
            &output_json(0, 0, false),
            "other",
            "attempt_update"
        ));
        assert!(!recognized_success(
            &output_json(0, 1, false),
            "store",
            "unrelated"
        ));
        assert!(!recognized_success(
            &output_json(2, 0, false),
            "store",
            "attempt_update"
        ));
        assert!(!recognized_success(
            &output_json(1, 2, false),
            "store",
            "attempt_update"
        ));
        assert!(!recognized_success(
            &output_json(1, 0, true),
            "store",
            "attempt_update"
        ));
        assert!(!recognized_success(b"not json", "store", "attempt_update"));
        assert!(!recognized_success(&exact, "", "attempt_update"));
        assert!(!recognized_success(&exact, "store", ""));
    }

    #[test]
    fn source_selector_rejects_wrong_module_and_missing_exact_function() {
        let source = "mod store { verus! { impl Version { fn attempt_update() {} fn attempt_update_extended() {} } } } mod unrelated { verus! { impl Other { fn attempt_update() {} } } }";
        assert!(source_binds_target(source, "store", "attempt_update"));
        assert!(!source_binds_target(source, "missing", "attempt_update"));
        assert!(!source_binds_target(source, "store", "attempt_update_ext"));
        assert!(source_binds_target(source, "unrelated", "attempt_update"));
        // A Verus substring match can include both store methods; require its
        // aggregate to report exactly one verified function or refuse evidence.
        assert!(!recognized_success(
            &output_json(2, 0, false),
            "store",
            "attempt_update"
        ));
    }

    fn output_json(verified: u64, errors: u64, entire_crate: bool) -> Vec<u8> {
        serde_json::json!({"verification-results": {
            "is-verifying-entire-crate": entire_crate,
            "verified": verified,
            "errors": errors
        }})
        .to_string()
        .into_bytes()
    }

    #[test]
    fn caller_deadline_is_shared_across_probe_and_proof() {
        use std::cell::Cell;

        let path = fixture("mod store { fn attempt_update() {} fn unrelated() {} }\n");
        let mut run = request(path.clone(), Duration::from_secs(60));
        run.verify_module = "store".into();
        run.selected_function = "attempt_update".into();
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
                    assert!(args.windows(2).any(|w| w
                        == [
                            OsString::from("--verify-only-module"),
                            OsString::from("store")
                        ]));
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
    results["is-verifying-entire-crate"] == false
        && results["verified"].as_u64() == Some(1)
        && results["errors"].as_u64() == Some(0)
}

fn source_binds_target(source: &str, module_path: &str, selected_function: &str) -> bool {
    let Ok(file) = syn::parse_file(source) else {
        return false;
    };
    let Some(items) = module_items(&file.items, module_path) else {
        return false;
    };
    function_mentions(items, selected_function) == 1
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

fn function_mentions(items: &[syn::Item], selected_function: &str) -> usize {
    items
        .iter()
        .map(|item| match item {
            syn::Item::Fn(function) => usize::from(function.sig.ident == selected_function),
            syn::Item::Impl(implementation) => implementation
                .items
                .iter()
                .filter(|item| matches!(item, syn::ImplItem::Fn(function) if function.sig.ident == selected_function))
                .count(),
            syn::Item::Mod(module) => module
                .content
                .as_ref()
                .map_or(0, |(_, items)| function_mentions(items, selected_function)),
            syn::Item::Macro(mac) => {
                token_function_mentions(mac.mac.tokens.clone(), selected_function)
            }
            _ => 0,
        })
        .sum()
}

fn token_function_mentions(tokens: proc_macro2::TokenStream, selected_function: &str) -> usize {
    let trees = tokens.into_iter().collect::<Vec<_>>();
    let local = trees
        .windows(2)
        .filter(|pair| {
            matches!(&pair[0], proc_macro2::TokenTree::Ident(ident) if ident == "fn")
                && matches!(&pair[1], proc_macro2::TokenTree::Ident(ident) if ident == selected_function)
        })
        .count();
    local
        + trees
            .into_iter()
            .filter_map(|tree| match tree {
                proc_macro2::TokenTree::Group(group) => {
                    Some(token_function_mentions(group.stream(), selected_function))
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
