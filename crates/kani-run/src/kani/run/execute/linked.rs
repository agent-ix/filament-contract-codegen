//! Source attribution and evidence transfer from the ordinary selected Kani launch.

use std::{
    fs::File,
    io::{self, Read},
    num::NonZeroU64,
    path::Path,
    process::Command,
    time::Duration,
};

use filament_process_runner::proof::ProofBudget;
use fsl_replay_settle::{
    LinkedInvocation, LinkedMemberLaunch, LinkedMemberObservation, LinkedMemberReport,
    tool_launch::{KaniCapturedReport, KaniLaunchSelection, RegisteredProofTool, run_kani_members},
};
use ix_trace_rs::implements;

use super::{
    BoundedLaunch, KaniExecutionRefusal, KaniExecutionRequest, KaniGroupRun, KaniInstallation,
    KaniReportRefusal, KaniRunOutcome, Phase, execute_kani_obligations_with_budget, plan_groups,
};

/// One original member in the same order as the backend requests.
pub struct KaniLinkedMember<'a> {
    pub launch: LinkedMemberLaunch<'a>,
}

/// Why the selected launch could not transfer complete linked evidence.
#[derive(Debug)]
pub enum KaniLinkedRefusal {
    /// An emitted source or tool report could not be associated with its checked member.
    Attribution { position: usize },
    /// The original proof account stopped before launch or while retaining evidence.
    Stopped,
    /// The ordinary selected launcher refused execution.
    Execution(KaniExecutionRefusal),
}

/// Classified results from the single invocation and any sealed positive member reports.
pub struct KaniLinkedRun {
    groups: Vec<KaniGroupRun>,
    proofs: Vec<LinkedMemberReport>,
    observations: Vec<(usize, LinkedMemberObservation)>,
    _capture: filament_exact::StorageLease,
}

impl KaniLinkedRun {
    /// Borrow the original process outcomes for diagnostics and accounting.
    pub fn groups(&self) -> &[KaniGroupRun] {
        &self.groups
    }

    /// Borrow an actual report only for its original invocation and member.
    pub fn observed_member(
        &self,
        invocation: &LinkedInvocation<'_>,
        position: usize,
    ) -> Option<&super::KaniExecutionEvidence> {
        self.observations.iter().find(|(reported, observation)| {
            *reported == position && invocation.observed_member(position, observation)
        })?;
        self.groups.iter().find_map(|group| {
            let offset = group.members.iter().position(|member| *member == position)?;
            group.evidence.as_ref().ok()?.get(offset)
        })
    }

    /// Transfer positive evidence to the original FSL settlement.
    pub fn into_proofs(self) -> Vec<LinkedMemberReport> {
        self.proofs
    }
}

/// Run the original selected invocation and bind its classified properties to its selectors.
#[implements("FSpec-FR-196-AC-12", "FSpec-FR-331-AC-91", "FSpec-FR-833-AC-27")]
pub fn execute_linked_kani_obligations(
    requests: &[KaniExecutionRequest<'_>],
    members: Vec<KaniLinkedMember<'_>>,
    budget: &ProofBudget,
) -> Result<KaniLinkedRun, KaniLinkedRefusal> {
    if requests.len() != members.len() || requests.is_empty() {
        return Err(KaniLinkedRefusal::Attribution { position: 0 });
    }
    let capture_bytes = (2 * filament_process_runner::launch::CAPTURE_LIMIT
        + super::super::report_file::REPORT_LIMIT) as u64;
    let capture = budget
        .retain(capture_bytes.saturating_mul(requests.len() as u64))
        .map_err(|_| KaniLinkedRefusal::Stopped)?;
    let required = members.len();
    let mut inputs = Vec::new();
    let mut joint = false;
    for (position, (request, member)) in requests.iter().zip(members).enumerate() {
        budget.poll().map_err(|_| KaniLinkedRefusal::Stopped)?;
        let library = read_library(
            &request.crate_directory.join("src/lib.rs"),
            budget,
            position,
        )?;
        joint |= !member.launch.contracts().is_empty();
        bind_member(request, &member, position)
            .ok_or(KaniLinkedRefusal::Attribution { position })?;
        inputs.push(Some(BoundMember {
            library,
            authorization: member.launch,
        }));
    }
    if joint && plan_groups(requests.iter().enumerate(), Phase::Proof).len() != 1 {
        return Err(KaniLinkedRefusal::Attribution { position: 0 });
    }
    let mut linked = LinkedExecution {
        inputs,
        proofs: Vec::new(),
        observations: Vec::new(),
    };
    let executed = execute_kani_obligations_with_budget(requests, Some(budget), Some(&mut linked));
    budget.poll().map_err(|_| KaniLinkedRefusal::Stopped)?;
    let groups = executed.map_err(KaniLinkedRefusal::Execution)?;
    let mut run = KaniLinkedRun {
        groups,
        proofs: Vec::new(),
        observations: linked.observations,
        _capture: capture,
    };
    if joint && run.groups.len() != 1 {
        return Ok(run);
    }
    let mut classified = vec![false; required];
    for group in &run.groups {
        budget.poll().map_err(|_| KaniLinkedRefusal::Stopped)?;
        let Ok(evidence) = &group.evidence else {
            return Ok(run);
        };
        if evidence.len() != group.members.len() {
            return Ok(run);
        }
        for (&position, evidence) in group.members.iter().zip(evidence) {
            let result = classified
                .get_mut(position)
                .ok_or(KaniLinkedRefusal::Attribution { position })?;
            if !matches!(evidence.outcome, KaniRunOutcome::Verified) || *result {
                return Ok(run);
            }
            *result = true;
        }
    }
    if classified.into_iter().all(|present| present) && linked.proofs.len() == required {
        linked
            .proofs
            .sort_unstable_by_key(|(position, _)| *position);
        run.proofs = linked.proofs.into_iter().map(|(_, proof)| proof).collect();
    }
    budget.poll().map_err(|_| KaniLinkedRefusal::Stopped)?;
    Ok(run)
}

pub(super) struct LinkedExecution<'a> {
    inputs: Vec<Option<BoundMember<'a>>>,
    proofs: Vec<(usize, LinkedMemberReport)>,
    observations: Vec<(usize, LinkedMemberObservation)>,
}

pub(super) struct AuthorizedGroup<'a, 'member> {
    pub(super) run: &'a mut LinkedExecution<'member>,
    pub(super) positions: &'a [usize],
    pub(super) report_path: &'a Path,
    pub(super) report: &'a mut Option<Result<Option<KaniCapturedReport>, KaniReportRefusal>>,
}

impl AuthorizedGroup<'_, '_> {
    pub(super) fn launch(
        self,
        command: Command,
        phase_limit: Duration,
        memory: NonZeroU64,
        tool: RegisteredProofTool<'_>,
        installation: &KaniInstallation,
    ) -> io::Result<(BoundedLaunch, NonZeroU64)> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Kani group does not match the prepared proof members",
            )
        };
        let mut libraries = Vec::new();
        let mut members = Vec::new();
        for &position in self.positions {
            let input = self
                .run
                .inputs
                .get_mut(position)
                .and_then(Option::take)
                .ok_or_else(invalid)?;
            libraries.push(input.library);
            members.push(input.authorization);
        }
        let library = &libraries.first().ok_or_else(invalid)?.bytes;
        if libraries.iter().any(|snapshot| snapshot.bytes != *library) {
            return Err(invalid());
        }
        let launched = run_kani_members(
            command,
            phase_limit,
            memory,
            tool,
            installation.owners(),
            KaniLaunchSelection {
                library,
                report_path: self.report_path,
                members,
            },
        )?;
        self.run
            .proofs
            .extend(self.positions.iter().copied().zip(launched.proofs));
        self.run
            .observations
            .extend(self.positions.iter().copied().zip(launched.observations));
        *self.report = Some(launched.report);
        Ok((launched.launch, launched.memory_bytes))
    }
}

struct BoundLibrary {
    bytes: String,
    _storage: filament_exact::StorageLease,
}

struct BoundMember<'a> {
    library: BoundLibrary,
    authorization: LinkedMemberLaunch<'a>,
}

fn read_library(
    path: &Path,
    budget: &ProofBudget,
    position: usize,
) -> Result<BoundLibrary, KaniLinkedRefusal> {
    let refused = || KaniLinkedRefusal::Attribution { position };
    let file = File::open(path).map_err(|_| refused())?;
    let metadata = file.metadata().map_err(|_| refused())?;
    let size = metadata
        .is_file()
        .then(|| metadata.len())
        .and_then(|size| size.checked_add(1))
        .ok_or_else(refused)?;
    let storage = budget
        .retain(size)
        .map_err(|_| KaniLinkedRefusal::Stopped)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(usize::try_from(size).map_err(|_| refused())?)
        .map_err(|_| refused())?;
    file.take(size)
        .read_to_end(&mut bytes)
        .map_err(|_| refused())?;
    if bytes.len() as u64 != metadata.len() {
        return Err(refused());
    }
    Ok(BoundLibrary {
        bytes: String::from_utf8(bytes).map_err(|_| refused())?,
        _storage: storage,
    })
}

fn bind_member(
    request: &KaniExecutionRequest<'_>,
    member: &KaniLinkedMember<'_>,
    position: usize,
) -> Option<()> {
    let harness = request.harness.view();
    let super::KaniExecutableHarness::V2Clause(clause) = request.harness else {
        return None;
    };
    let [goal, cover] = clause.linked_member_properties()?;
    use fsl_package::LinkedPropertyRole;
    (position == member.launch.position()
        && member
            .launch
            .matches_artifact(&harness.rust.path, &harness.rust.contents)
        && member.launch.kani_selector() == Some(harness.selection.as_str())
        && member.launch.matches_obligation(&clause.obligation)
        && request.harness.has_valid_provenance()
        && member
            .launch
            .matches_kani_member_statements(goal.statement, cover.statement)
        && member.launch.stub_contracts().all(|contract| {
            contract.call_sites().iter().all(|&site| {
                [
                    LinkedPropertyRole::CallerDomain(site),
                    LinkedPropertyRole::CalleePreconditions(site),
                    LinkedPropertyRole::CallReachability(site),
                ]
                .into_iter()
                .all(|role| {
                    clause
                        .linked_call_property(contract, role)
                        .is_some_and(|property| member.launch.matches_kani_property(property))
                })
            })
        }))
    .then_some(())
}
