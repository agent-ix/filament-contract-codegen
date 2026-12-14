// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

/// Builds a Codegen negotiation envelope around the shared FSL registry descriptor for fixtures.
#[macro_export]
macro_rules! negotiation_descriptor {
    {
        identity: $identity:expr,
        advertised: $advertised:expr,
        origin: $origin:expr,
        profile: $profile:expr,
        domains: $domains:expr,
        bounds: $bounds:expr $(,)?
    } => {{
        let profile: filament_contract_codegen::BackendProfile = $profile;
        let advertised: Vec<(
            filament_contract_codegen::CapabilityKind,
            filament_contract_codegen::Mode,
        )> = $advertised;
        let raw_domains: Option<std::collections::BTreeSet<fsl_foundation::bound::DomainKind>> =
            $domains;
        let domains = raw_domains.filter(|domains| !domains.is_empty()).or_else(|| {
                advertised
                    .iter()
                    .any(|(_, mode)| *mode == filament_contract_codegen::Mode::Bounded)
                    .then(|| {
                        std::collections::BTreeSet::from([
                            fsl_foundation::bound::DomainKind::Integer,
                        ])
                    })
            });
        let solver_bounds = (!profile.dynamics.is_empty()).then_some(fsl_route::SolverBounds {
            max_solver_steps: Some(1),
            max_solver_time: Some(1),
        });
        let backend = fsl_route::BackendDescriptor::new(
            fsl_route::Candidate::new(fsl_foundation::BackendId::new($identity)),
            $origin,
            fsl_route::ProviderParty::FirstParty,
            advertised.into_iter().map(|(kind, mode)| {
                (
                    fsl_semantics::check::capability_from_wire(kind.label())
                        .expect("Codegen capability is in FSL's vocabulary"),
                    mode,
                )
            }),
            domains,
            Some(profile.evidence_kinds.clone()),
        )
        .expect("test backend descriptor is valid")
        .with_fairness_kinds(profile.fairness_kinds.iter().map(|kind| match kind {
            filament_contract_codegen::FairnessKind::Weak => {
                filament_semantic_value::fairness::FairnessKind::Weak
            }
            filament_contract_codegen::FairnessKind::Strong => {
                filament_semantic_value::fairness::FairnessKind::Strong
            }
        }))
        .with_reductions(profile.reductions.iter().map(|kind| match kind {
            filament_contract_codegen::Reduction::Symmetry => {
                fsl_foundation::ReductionKind::Symmetry
            }
            filament_contract_codegen::Reduction::PartialOrder => {
                fsl_foundation::ReductionKind::PartialOrder
            }
            filament_contract_codegen::Reduction::Constraint => {
                fsl_foundation::ReductionKind::StateConstraint
            }
        }))
        .with_state_graph_forms(profile.state_graph_forms.iter().map(|form| match form {
            filament_contract_codegen::StateGraphForm::Possible => {
                fsl_route::StateGraphFormKind::Possible
            }
            filament_contract_codegen::StateGraphForm::AlwaysPossible => {
                fsl_route::StateGraphFormKind::AlwaysPossible
            }
            filament_contract_codegen::StateGraphForm::UniquePath => {
                fsl_route::StateGraphFormKind::UniquePath
            }
        }))
        .with_dynamics(
            (!profile.dynamics.is_empty()).then(|| {
                profile.dynamics.iter().map(|kind| match kind {
                    filament_contract_codegen::Dynamics::Discrete => {
                        fsl_route::DynamicsKind::Discrete
                    }
                    filament_contract_codegen::Dynamics::Hybrid => {
                        fsl_route::DynamicsKind::Hybrid
                    }
                }).collect()
            }),
            solver_bounds,
        )
        .expect("test dynamics are valid");
        let mut descriptor: filament_contract_codegen::NegotiationDescriptor = backend.into();
        descriptor.bounds = $bounds;
        descriptor.profile.obligation_forms = profile.obligation_forms;
        descriptor
    }};
}
