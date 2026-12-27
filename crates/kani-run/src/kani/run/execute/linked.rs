//! Source attribution and evidence transfer from the ordinary selected Kani launch.

use std::{fs::File, io::Read, num::NonZeroU32, ops::Range, path::Path, str};

use filament_process_runner::proof::ProofBudget;
use fsl_replay_settle::{
    LinkedMemberLaunch, LinkedMemberReport, LinkedProperty, LinkedPropertyRole,
    LinkedPropertyStatus,
};
use ix_trace_rs::implements;

use super::{
    bind_artifact_line, execute_kani_obligations_with_budget, plan_groups, KaniCheckClass,
    KaniCheckResult, KaniCheckStatus, KaniExecutionRefusal, KaniExecutionRequest, KaniGroupRun,
    KaniRunOutcome, Phase,
};

/// One role-bearing source location carried with the selected emitted member.
pub struct KaniPropertySite<'a> {
    /// The one-based line of the complete assertion or cover in the emitted artifact.
    pub artifact_line: NonZeroU32,
    /// What the emitter was required to establish at this position.
    pub role: LinkedPropertyRole<'a>,
}

/// The original selectors and proof sites in the same order as the backend requests.
pub struct KaniLinkedMember<'a> {
    pub launch: LinkedMemberLaunch<'a>,
    pub sites: &'a [KaniPropertySite<'a>],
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
    let mut all_sites = Vec::new();
    let mut joint = false;
    for (position, (request, member)) in requests.iter().zip(&members).enumerate() {
        budget.poll().map_err(|_| KaniLinkedRefusal::Stopped)?;
        let library = read_library(
            &request.crate_directory.join("src/lib.rs"),
            budget,
            position,
        )?;
        let sites = bind_member(request, member, library, position)
            .ok_or(KaniLinkedRefusal::Attribution { position })?;
        joint |= !member.launch.contracts().is_empty();
        all_sites.push(sites);
    }
    if joint && plan_groups(requests.iter().enumerate(), Phase::Proof).len() != 1 {
        return Err(KaniLinkedRefusal::Attribution { position: 0 });
    }
    let groups = execute_kani_obligations_with_budget(requests, Some(budget))
        .map_err(KaniLinkedRefusal::Execution)?;
    let mut run = KaniLinkedRun {
        groups,
        proofs: Vec::new(),
        _capture: capture,
    };
    if joint && run.groups.len() != 1 {
        return Ok(run);
    }
    let mut classified = vec![None; members.len()];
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
            if !matches!(evidence.outcome, KaniRunOutcome::Verified)
                || result.replace(evidence).is_some()
            {
                return Ok(run);
            }
        }
    }
    let Some(classified) = classified.into_iter().collect::<Option<Vec<_>>>() else {
        return Ok(run);
    };
    let mut proofs = Vec::new();
    for (position, (((member, bound), evidence), request)) in members
        .into_iter()
        .zip(all_sites)
        .zip(classified)
        .zip(requests)
        .enumerate()
    {
        budget.poll().map_err(|_| KaniLinkedRefusal::Stopped)?;
        if !matches_library(
            &request.crate_directory.join("src/lib.rs"),
            bound.library.bytes.as_bytes(),
        ) {
            return Err(KaniLinkedRefusal::Attribution { position });
        }
        let properties = attributed_properties(&evidence.checks, &bound.sites)
            .ok_or(KaniLinkedRefusal::Attribution { position })?;
        let contracts: Vec<_> = bound
            .contracts
            .iter()
            .map(|(path, range)| fsl_package::ContractArtifact {
                path,
                bytes: &bound.library.bytes.as_bytes()[range.clone()],
            })
            .collect();
        let proof = member
            .launch
            .complete_kani(&contracts, &properties)
            .map_err(|_| KaniLinkedRefusal::Attribution { position })?;
        proofs.push(proof);
    }
    run.proofs = proofs;
    Ok(run)
}

struct BoundLibrary {
    bytes: String,
    _storage: filament_exact::StorageLease,
}

struct BoundMember<'a> {
    library: BoundLibrary,
    contracts: Vec<(&'a str, Range<usize>)>,
    sites: Vec<(u32, LinkedPropertyRole<'a>)>,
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

fn matches_library(path: &Path, expected: &[u8]) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut actual = [0; 4096];
    for chunk in expected.chunks(actual.len()) {
        let actual = &mut actual[..chunk.len()];
        if file.read_exact(actual).is_err() || actual != chunk {
            return false;
        }
    }
    matches!(file.read(&mut actual[..1]), Ok(0))
}

fn bind_member<'a>(
    request: &KaniExecutionRequest<'_>,
    member: &KaniLinkedMember<'a>,
    library: BoundLibrary,
    position: usize,
) -> Option<BoundMember<'a>> {
    let harness = request.harness.view();
    let source = &harness.rust.contents;
    if position != member.launch.position()
        || !member.launch.matches_artifact(&harness.rust.path, source)
    {
        return None;
    }
    contract_targets(source, &harness.selection, &member.launch)?;
    let mut contracts = Vec::new();
    for contract in member.launch.contracts() {
        let bytes = str::from_utf8(contract.bytes).ok()?;
        let mut matched = library.bytes.match_indices(bytes);
        let (start, _) = matched.next()?;
        if matched.next().is_some() {
            return None;
        }
        contracts.push((contract.path, start..start + bytes.len()));
    }
    let sites = member
        .sites
        .iter()
        .map(|site| {
            let source_line = source
                .lines()
                .nth(usize::try_from(site.artifact_line.get() - 1).ok()?)?
                .trim();
            let expected_macro = match site.role {
                LinkedPropertyRole::Cover => "kani::cover!(",
                LinkedPropertyRole::Goal
                | LinkedPropertyRole::CallerDomain(_)
                | LinkedPropertyRole::CalleePreconditions(_) => "assert!(",
            };
            if !source_line.starts_with(expected_macro) {
                return None;
            }
            Some((
                bind_artifact_line(&library.bytes, source, site.artifact_line.get())?,
                site.role,
            ))
        })
        .collect::<Option<_>>()?;
    Some(BoundMember {
        library,
        contracts,
        sites,
    })
}

fn contract_targets(source: &str, selector: &str, member: &LinkedMemberLaunch<'_>) -> Option<()> {
    let parsed = syn::parse_file(source).ok()?;
    let mut path = selector.split("::").peekable();
    let mut items = parsed.items.as_slice();
    let harness = loop {
        let name = path.next()?;
        if path.peek().is_none() {
            break items.iter().find_map(|item| match item {
                syn::Item::Fn(function) if function.sig.ident == name => Some(function),
                _ => None,
            })?;
        }
        items = items.iter().find_map(|item| match item {
            syn::Item::Mod(module) if module.ident == name => {
                module.content.as_ref().map(|(_, items)| items.as_slice())
            }
            _ => None,
        })?;
    };
    let mut stubs = member.stub_targets();
    let mut contract = member.contract_target();
    for attribute in &harness.attrs {
        let mut path = attribute.path().segments.iter();
        if !path.next().is_some_and(|segment| segment.ident == "kani") {
            continue;
        }
        let Some(kind) = path.next().filter(|_| path.next().is_none()) else {
            continue;
        };
        let expected = if kind.ident == "stub_verified" {
            stubs.next()?
        } else if kind.ident == "proof_for_contract" {
            contract.take()?
        } else {
            continue;
        };
        let target = attribute.parse_args::<syn::Path>().ok()?;
        if !target
            .segments
            .iter()
            .map(|part| part.ident.to_string())
            .eq(expected.iter().cloned())
        {
            return None;
        }
    }
    (contract.is_none() && stubs.next().is_none()).then_some(())
}

fn attributed_properties<'a>(
    checks: &[KaniCheckResult],
    sites: &[(u32, LinkedPropertyRole<'a>)],
) -> Option<Vec<LinkedProperty<'a>>> {
    sites
        .iter()
        .map(|&(line, role)| {
            let cover = matches!(role, LinkedPropertyRole::Cover);
            let mut matches = checks.iter().filter(|check| {
                check.location.file == "src/lib.rs"
                    && check.location.line == Some(line)
                    && match &check.class {
                        KaniCheckClass::Cover => cover,
                        KaniCheckClass::Other(class) => !cover && class.as_str() == "assertion",
                        KaniCheckClass::Unwind | KaniCheckClass::RecursionUnwind => false,
                    }
            });
            let check = matches.next()?;
            if matches.next().is_some() {
                return None;
            }
            let status = match check.status {
                KaniCheckStatus::Success => LinkedPropertyStatus::Held,
                KaniCheckStatus::Satisfied => LinkedPropertyStatus::Reached,
                _ => LinkedPropertyStatus::Unproved,
            };
            Some(LinkedProperty {
                report_id: check.id,
                role,
                status,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::kani::{
        classify::classify_member,
        output::report::KaniHarnessReport,
        test_support::{report, COVER_NO, COVER_OK, PASSED},
    };

    #[test]
    #[trace("FSpec-FR-331-AC-91")]
    fn linked_kani_attributes_the_selected_classified_property_and_cover() {
        let classify = |checks: &[(&str, &str)]| {
            let members = KaniHarnessReport::parse_batch(&report("Success", checks)).unwrap();
            classify_member(true, &members[0], || None, None)
        };
        let sites = [
            (10, LinkedPropertyRole::Goal),
            (10, LinkedPropertyRole::Cover),
        ];
        let verified = classify(&[PASSED, COVER_OK]);
        assert!(matches!(verified.outcome, KaniRunOutcome::Verified));
        let attributed = attributed_properties(&verified.checks, &sites).unwrap();
        assert_eq!(attributed[0].report_id, 1);
        assert_eq!(attributed[1].report_id, 2);
        assert!(matches!(attributed[0].status, LinkedPropertyStatus::Held));
        assert!(matches!(
            attributed[1].status,
            LinkedPropertyStatus::Reached
        ));

        let wrong_line = [(11, LinkedPropertyRole::Goal), sites[1]];
        assert!(attributed_properties(&verified.checks, &wrong_line).is_none());
        let missing_goal = classify(&[COVER_OK]);
        assert!(attributed_properties(&missing_goal.checks, &sites).is_none());
        let duplicate_goal = classify(&[PASSED, COVER_OK, PASSED]);
        assert!(attributed_properties(&duplicate_goal.checks, &sites).is_none());
        let unreachable = classify(&[PASSED, COVER_NO]);
        assert!(!matches!(unreachable.outcome, KaniRunOutcome::Verified));
    }
}
