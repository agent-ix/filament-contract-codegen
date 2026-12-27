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
    tool_launch::{
        run_kani_members, KaniCapturedReport, KaniLaunchMember, KaniLaunchSelection,
        RegisteredProofTool,
    },
    LinkedMemberLaunch, LinkedMemberReport, LinkedPropertyRole,
};
use ix_trace_rs::implements;

use super::{
    bind_artifact_line, execute_kani_obligations_with_budget, plan_groups, BoundedLaunch,
    KaniExecutionRefusal, KaniExecutionRequest, KaniGroupRun, KaniInstallation, KaniReportRefusal,
    KaniRunOutcome, Phase,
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
    pub groups: Vec<KaniGroupRun>,
    /// Empty when the invocation did not establish complete positive evidence.
    pub proofs: Vec<LinkedMemberReport>,
    _capture: filament_exact::StorageLease,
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
        let sites = bind_member(request, &member, &library, position)
            .ok_or(KaniLinkedRefusal::Attribution { position })?;
        inputs.push(Some(BoundMember {
            library,
            authorization: KaniLaunchMember {
                member: member.launch,
                selector: request.harness.view().selection,
                sites,
            },
        }));
    }
    if joint && plan_groups(requests.iter().enumerate(), Phase::Proof).len() != 1 {
        return Err(KaniLinkedRefusal::Attribution { position: 0 });
    }
    let mut linked = LinkedExecution {
        inputs,
        proofs: Vec::new(),
    };
    let groups = execute_kani_obligations_with_budget(requests, Some(budget), Some(&mut linked))
        .map_err(KaniLinkedRefusal::Execution)?;
    let mut run = KaniLinkedRun {
        groups,
        proofs: Vec::new(),
        _capture: capture,
    };
    if joint && run.groups.len() != 1 {
        return Ok(run);
    }
    let mut classified = vec![false; required];
    for group in &run.groups {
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
    Ok(run)
}

pub(super) struct LinkedExecution<'a> {
    inputs: Vec<Option<BoundMember<'a>>>,
    proofs: Vec<(usize, LinkedMemberReport)>,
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
    authorization: KaniLaunchMember<'a>,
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

fn bind_member<'a>(
    request: &KaniExecutionRequest<'_>,
    member: &KaniLinkedMember<'a>,
    library: &BoundLibrary,
    position: usize,
) -> Option<Vec<(u32, LinkedPropertyRole<'a>)>> {
    let harness = request.harness.view();
    let source = &harness.rust.contents;
    if position != member.launch.position()
        || !member.launch.matches_artifact(&harness.rust.path, source)
    {
        return None;
    }
    let super::KaniExecutableHarness::V2Clause(clause) = request.harness else {
        return None;
    };
    if !request.harness.has_valid_provenance()
        || !member.launch.matches_obligation(&clause.obligation)
    {
        return None;
    }
    let binding = |line| bind_artifact_line(&library.bytes, source, line);
    let (goal, cover) = match clause.identity.kind {
        super::ObligationKind::Postcondition => {
            let (goal, cover) = crate::kani::generate::clause::postcondition_check_lines(
                source,
                clause.identity.harness_symbol.as_str(),
            )?;
            (binding(goal)?, binding(cover)?)
        }
        super::ObligationKind::Precondition => {
            let marker = request.harness.collection_precondition()?;
            (
                super::bound_totality_line(&library.bytes, source, marker.totality_assertion_line)?,
                binding(single_property_line(source, "kani::cover!(", "")?)?,
            )
        }
        super::ObligationKind::ValueClause => (
            binding(single_property_line(
                source,
                "assert!(",
                crate::kani::identity::V2_VALUE_CLAUSE_ASSERTION_MESSAGE,
            )?)?,
            binding(single_property_line(
                source,
                "kani::cover!(",
                "the value clause's admitted parameter population is reachable",
            )?)?,
        ),
        super::ObligationKind::Invariant => {
            let (goal, cover) = if let Some(operation) = &clause.identity.preservation_operation {
                let label = operation.assertion.strip_prefix(&format!(
                    "{} for operation ",
                    crate::kani::identity::V2_INVARIANT_ASSERTION_MESSAGE,
                ))?;
                (
                    operation.assertion.as_str(),
                    format!("admitted pre-state is reachable for operation {label}"),
                )
            } else {
                (
                    crate::kani::identity::V2_INVARIANT_ASSERTION_MESSAGE,
                    "the V2 invariant's admitted state domain is reachable".to_owned(),
                )
            };
            (
                binding(single_property_line(source, "assert!(", goal)?)?,
                binding(single_property_line(source, "kani::cover!(", &cover)?)?,
            )
        }
        super::ObligationKind::Frame => return None,
    };
    let mut sites = vec![
        (goal, LinkedPropertyRole::Goal),
        (cover, LinkedPropertyRole::Cover),
    ];
    use fsl_package::ContractSiteProperty;
    for contract in member.launch.stub_contracts() {
        for &site in contract.call_sites() {
            for (property, role, prefix) in [
                (
                    ContractSiteProperty::CallerDomain,
                    LinkedPropertyRole::CallerDomain(site),
                    "assert!(",
                ),
                (
                    ContractSiteProperty::CalleePreconditions,
                    LinkedPropertyRole::CalleePreconditions(site),
                    "assert!(",
                ),
                (
                    ContractSiteProperty::Reachability,
                    LinkedPropertyRole::CallReachability(site),
                    "kani::cover!(",
                ),
            ] {
                let label = contract.property_label(site, property)?;
                let line = binding(single_property_line(source, prefix, &label)?)?;
                sites.push((line, role));
            }
        }
    }
    let mut lines: Vec<_> = sites.iter().map(|(line, _)| *line).collect();
    lines.sort_unstable();
    if lines.windows(2).any(|pair| pair[0] == pair[1]) {
        return None;
    }
    Some(sites)
}

fn single_property_line(source: &str, macro_prefix: &str, label: &str) -> Option<u32> {
    let mut selected = source.lines().enumerate().filter(|(_, line)| {
        let line = line.trim();
        line.starts_with(macro_prefix)
            && (label.is_empty()
                || line
                    .strip_suffix("\");")
                    .and_then(|line| line.rsplit_once(", \""))
                    .is_some_and(|(_, actual)| actual == label))
    });
    let (index, _) = selected.next()?;
    if selected.next().is_some() {
        return None;
    }
    u32::try_from(index).ok()?.checked_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[test]
    #[trace("FSpec-FR-196-AC-12")]
    fn checked_contract_goals_require_one_exact_report_site() {
        let rust =
            "assert!(true, \"unrelated successful check\");\nassert!(goal, \"checked goal\");";
        assert_eq!(
            single_property_line(rust, "assert!(", "checked goal"),
            Some(2)
        );
        let ambiguous = format!("{rust}\nassert!(true, \"checked goal\");");
        assert!(single_property_line(&ambiguous, "assert!(", "checked goal").is_none());
    }
}
