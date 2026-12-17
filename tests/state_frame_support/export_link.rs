//! Real FSL admission and binding export for code generation fixtures.

use std::path::Path;

use filament_contract_codegen::OwnedRuleFunctionLink;
use filament_semantic_value::checking::{CheckMode, CheckingLimits};

pub fn export_from_source(
    identity: fsl_foundation::SourceIdentity,
    name: &str,
    source: &str,
    domain: &[u8],
    clauses: &[&str],
    user_crate: &Path,
) -> Vec<OwnedRuleFunctionLink> {
    export_from_source_with_imports(
        identity,
        name,
        source,
        domain,
        clauses,
        user_crate,
        Vec::new(),
    )
}

pub fn export_from_source_with_imports(
    identity: fsl_foundation::SourceIdentity,
    name: &str,
    source: &str,
    domain: &[u8],
    clauses: &[&str],
    user_crate: &Path,
    imports: Vec<fsl_semantics::check::AdmittedImport>,
) -> Vec<OwnedRuleFunctionLink> {
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        identity,
        name,
        source.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("linked fixture parses");
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    let built = fsl_forms::build_unit(&parsed).expect("linked fixture builds");
    let packages = fsl_model_intake::package_input([domain]).expect("linked model input");
    let models = fsl_semantics::model::intake::admit_unit(
        &built.selections().models,
        &packages,
        fsl_semantics::model::accounting::ModelNormalizationLimits::default(),
    )
    .expect("linked model admits");
    let checked = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        name.to_owned(),
        built,
        models,
        imports,
    )
    .expect("linked fixture assembles")
    .check(
        CheckMode::Linked,
        CheckingLimits::default(),
        &fsl_eval::value::S6aRewardEvaluator,
    )
    .expect("linked fixture checks");
    let checked = fsl_package::CheckedPackage::link(checked);
    let occurrences = clauses
        .iter()
        .map(|name| {
            let clause = checked
                .checked()
                .state_clause(name)
                .expect("selected linked clause");
            fsl_replay::OccurrenceKey::new(clause.identity().clone(), clause.claim().clone())
        })
        .collect::<Vec<_>>();
    fsl_package::export_bindings(&checked, &occurrences)
        .into_iter()
        .map(|bound| OwnedRuleFunctionLink {
            bound: bound.expect("fixture has its FSL link"),
            user_crate: user_crate.to_owned(),
        })
        .collect()
}
