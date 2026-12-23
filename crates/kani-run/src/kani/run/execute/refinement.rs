//! The typed refinement execution entry (FR-028-AC-24): one native process, launched through
//! FR-017's bounded launcher and held to the wall-clock ceiling of its shadow harness identity.
//!
//! The runner applies the same host-enforced process-group memory ceiling as Kani runs
//! (FR-028-AC-21); a ceiling stop is incomplete, never a refinement agreement or disagreement.

use std::{fs, io, num::NonZeroUsize, path::Path, time::Instant};

use filament_exact::Cancel;
use ix_trace_rs::implements;

use serde::Serialize;

use super::{settle, Concluded, KaniExecutionRefusal};
use crate::kani::{
    identity::{
        refinement::{
            plan_refinement, CaseCount, RefinementBudget, RefinementClass, RefinementDisagreement,
            RefinementOutcome, RefinementPlanError, RefinementSummary, RefinementVersions,
        },
        shadow::KaniShadowHarness,
        ProofCeilings,
    },
    run::{
        launch::{run_bounded_launcher_with_memory_limit, LaunchOutcome},
        memory::MemoryObservation,
        tool::{KaniInstallation, KaniTool, KaniToolError},
    },
};

/// One refinement run of one shadow harness's obligation.
pub struct KaniRefinementRequest<'a> {
    /// Caller-owned cancellation handle.
    pub cancel: &'a Cancel,
    /// The installation whose launch owners and peak-memory source the run uses.
    pub installation: &'a KaniInstallation,
    /// The shadow harness whose obligation runs.
    pub harness: &'a KaniShadowHarness,
    /// The compiled native refinement program (the obligation's source, built with the
    /// production subject). It takes the path of a cases file as its one argument.
    pub program: &'a Path,
    /// A directory the run may write its cases file in.
    pub work_directory: &'a Path,
    /// The case cap, sample size and seed.
    pub budget: RefinementBudget,
    /// The versions the program was built with.
    pub versions: RefinementVersions,
}

/// What one refinement run did (FR-028-AC-24).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefinementEvidence {
    /// The `module::harness` path of the shadow harness this refinement accompanies.
    pub harness_path: String,
    /// Exhaustive or sampled, as planned.
    pub class: RefinementClass,
    /// The size of the domain.
    pub case_count: CaseCount,
    /// How many cases the process executed.
    pub cases_run: u64,
    /// How many cases the plan held.
    pub cases_planned: u64,
    /// Boundary cases in a sampled plan.
    pub boundary_cases: u64,
    /// Seeded cases in a sampled plan.
    pub sample_size: u64,
    /// The seed.
    pub seed: u64,
    /// The applied wall-clock and memory ceilings.
    pub ceilings: ProofCeilings,
    /// The peak the environment provided, when it provided one.
    pub memory: MemoryObservation,
    /// How the run ended.
    pub outcome: RefinementOutcome,
    /// The versions the run used.
    pub versions: RefinementVersions,
}

impl RefinementEvidence {
    /// The summary strength mapping reads.
    #[must_use]
    pub fn summary(&self) -> RefinementSummary {
        match &self.outcome {
            RefinementOutcome::Agreed => RefinementSummary::Agreed(self.class),
            RefinementOutcome::Disagreed { .. } => RefinementSummary::Disagreed,
            RefinementOutcome::ReachedWallClockCeiling
            | RefinementOutcome::ReachedMemoryCeiling
            | RefinementOutcome::EndedBySignal => RefinementSummary::ReachedCeiling,
        }
    }
}

/// Why a refinement run was refused or produced no evidence.
#[derive(Debug)]
pub enum KaniRefinementRefusal {
    /// The domain has no plan.
    Plan(RefinementPlanError),
    /// The cases file could not be written.
    CasesUnwritable(io::Error),
    /// The launcher refused or could not start the program.
    Execution(KaniExecutionRefusal),
    /// The caller's cancellation handle stopped the run. A cancellation is neither a ceiling nor
    /// a signal (FR-028-AC-24), so it yields no evidence and no strength.
    Cancelled {
        /// The first observed cancellation source.
        source: filament_contract_ir::kani::KaniCancellationSource,
    },
    /// The program exited unsuccessfully on its own, which is neither a verdict nor a signal.
    ProcessFailed {
        /// Its exit code.
        exit_code: Option<i32>,
    },
    /// The program's output does not state a complete result.
    ReportMalformed(String),
    /// The program ran a different number of cases than the plan held.
    CasesRunMismatch {
        /// Planned.
        planned: u64,
        /// Reported.
        run: u64,
    },
}

/// Runs the refinement obligation of `request.harness` and records its evidence.
///
/// # Errors
///
/// A refusal where the run produced no complete result: no plan, an unwritable cases file, a
/// launcher failure, a program that failed on its own, or output that is not a complete result.
#[implements("FR-028-AC-24")]
pub fn execute_kani_refinement(
    request: &KaniRefinementRequest<'_>,
) -> Result<RefinementEvidence, KaniRefinementRefusal> {
    let obligation = &request.harness.obligation;
    let plan =
        plan_refinement(&obligation.domain, request.budget).map_err(KaniRefinementRefusal::Plan)?;
    let planned = plan.cases.len() as u64;
    let cases_path = request.work_directory.join(format!(
        "refinement-cases-{}-{}.txt",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos())
    ));
    let text: String = plan
        .cases
        .iter()
        .map(|case| {
            let line: Vec<String> = case.iter().map(ToString::to_string).collect();
            format!("{}\n", line.join(" "))
        })
        .collect();
    fs::write(&cases_path, text).map_err(KaniRefinementRefusal::CasesUnwritable)?;

    let ceilings = applied_refinement_ceilings(request.harness.identity.ceilings);
    let mut command = std::process::Command::new(request.program);
    command.arg(&cases_path).current_dir(request.work_directory);
    let launched = run_bounded_launcher_with_memory_limit(
        command,
        ceilings.wall_clock,
        NonZeroUsize::MIN,
        Instant::now().checked_add(ceilings.wall_clock),
        request.cancel,
        request.installation.owners(),
        Some(ceilings.memory_bytes),
    );
    let _ = fs::remove_file(&cases_path);
    let launch = launched.map_err(|error| {
        KaniRefinementRefusal::Execution(KaniExecutionRefusal::Tool(KaniToolError::Io {
            tool: KaniTool::Launcher,
            path: request.program.to_path_buf(),
            error,
        }))
    })?;
    let memory = launch.memory;
    // An external signal ends the run incomplete. Under the memory ceiling the launcher reports
    // it as a failed observation, which `settle` refuses, so it is read before settling.
    let concluded = match launch.outcome {
        LaunchOutcome::MemoryObservationFailed {
            terminating_signal: Some(_),
            ..
        } => None,
        launched => Some(settle(launched).map_err(KaniRefinementRefusal::Execution)?),
    };
    let (outcome, cases_run) = match concluded {
        Some(Concluded::TimedOut) => (RefinementOutcome::ReachedWallClockCeiling, 0),
        Some(Concluded::MemoryExhausted) => (RefinementOutcome::ReachedMemoryCeiling, 0),
        Some(Concluded::Cancelled { source }) => {
            return Err(KaniRefinementRefusal::Cancelled { source })
        }
        None
        | Some(Concluded::Completed {
            exit_code: None, ..
        }) => (RefinementOutcome::EndedBySignal, 0),
        Some(Concluded::Completed {
            exited_successfully: false,
            exit_code,
            ..
        }) => return Err(KaniRefinementRefusal::ProcessFailed { exit_code }),
        Some(Concluded::Completed { streams, .. }) => {
            let report = parse_report(&String::from_utf8_lossy(&streams.stdout))?;
            if report.run != planned {
                return Err(KaniRefinementRefusal::CasesRunMismatch {
                    planned,
                    run: report.run,
                });
            }
            let outcome = match report.first {
                None if report.disagreements == 0 => RefinementOutcome::Agreed,
                Some(first) => RefinementOutcome::Disagreed {
                    first,
                    disagreements: report.disagreements,
                },
                None => {
                    return Err(KaniRefinementRefusal::ReportMalformed(
                        "disagreements counted but none listed".to_owned(),
                    ));
                }
            };
            (outcome, report.run)
        }
    };
    Ok(RefinementEvidence {
        harness_path: request.harness.harness_path(),
        class: plan.class,
        case_count: plan.case_count,
        cases_run,
        cases_planned: planned,
        boundary_cases: plan.boundary_cases as u64,
        sample_size: plan.sample_size,
        seed: plan.seed,
        ceilings,
        memory,
        outcome,
        versions: request.versions.clone(),
    })
}

fn applied_refinement_ceilings(identity: ProofCeilings) -> ProofCeilings {
    ProofCeilings {
        memory_bytes: std::num::NonZeroU64::new(
            identity
                .memory_bytes
                .get()
                .min(super::KANI_MEMORY_LIMIT_BYTES),
        )
        .expect("identity memory ceiling is nonzero"),
        wall_clock: identity.wall_clock,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kani::identity::refinement::{CaseCount, RefinementClass};

    #[test]
    fn refinement_uses_the_identity_cap_and_maps_memory_stop_to_incomplete_strength() {
        let strict = ProofCeilings {
            memory_bytes: std::num::NonZeroU64::new(8 * 1024 * 1024).unwrap(),
            wall_clock: std::time::Duration::from_secs(2),
        };
        assert_eq!(applied_refinement_ceilings(strict), strict);
        let product_larger = ProofCeilings {
            memory_bytes: std::num::NonZeroU64::new(super::super::KANI_MEMORY_LIMIT_BYTES * 2)
                .unwrap(),
            wall_clock: strict.wall_clock,
        };
        assert_eq!(
            applied_refinement_ceilings(product_larger)
                .memory_bytes
                .get(),
            super::super::KANI_MEMORY_LIMIT_BYTES
        );
        let evidence = RefinementEvidence {
            harness_path: "harness".to_owned(),
            class: RefinementClass::Exhaustive,
            case_count: CaseCount::Exact(1),
            cases_run: 0,
            cases_planned: 1,
            boundary_cases: 0,
            sample_size: 0,
            seed: 0,
            ceilings: strict,
            memory: MemoryObservation::default(),
            outcome: RefinementOutcome::ReachedMemoryCeiling,
            versions: RefinementVersions {
                rust_compiler: "rustc".to_owned(),
                subject_crate: "subject".to_owned(),
            },
        };
        assert_eq!(evidence.summary(), RefinementSummary::ReachedCeiling);
    }
}

struct ProgramReport {
    run: u64,
    disagreements: u64,
    first: Option<RefinementDisagreement>,
}

fn parse_report(stdout: &str) -> Result<ProgramReport, KaniRefinementRefusal> {
    let malformed = |detail: &str| KaniRefinementRefusal::ReportMalformed(detail.to_owned());
    let mut first = None;
    let mut done = None;
    for line in stdout.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["DISAGREE", case, production, shadow] => {
                if first.is_none() {
                    let case = case
                        .split(' ')
                        .map(str::parse)
                        .collect::<Result<Vec<i64>, _>>()
                        .map_err(|_| malformed("case value"))?;
                    first = Some(RefinementDisagreement {
                        case,
                        production: (*production).to_owned(),
                        shadow: (*shadow).to_owned(),
                    });
                }
            }
            ["DONE", run, disagreements] => {
                done = Some((
                    run.parse().map_err(|_| malformed("cases run"))?,
                    disagreements
                        .parse()
                        .map_err(|_| malformed("disagreements"))?,
                ));
            }
            _ => {}
        }
    }
    let (run, disagreements) = done.ok_or_else(|| malformed("no DONE line"))?;
    Ok(ProgramReport {
        run,
        disagreements,
        first,
    })
}
