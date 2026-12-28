// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{Bounds, StorageBudget};
use filament_semantic_value::{
    checking::{CheckMode, CheckingLimits},
    provenance::OccurrenceKey,
};
use fsl_foundation::SourceIdentity;
use fsl_package::CheckedPackage;
use fsl_semantics::check::PackageDeclarations;

use super::{request_owners, VerusEntryWitness};

pub(crate) fn withdrawal_unit(pre: &str, post: &str) -> String {
    format!(
        r#"language "ix:native" edition "1-draft";
profile v = "filament.model.complete/v1";
model Bank = "test/bank";
pre CanAfford using v on Bank::Account::withdraw {{ {pre} }}
post Debited using v on Bank::Account::withdraw {{ {post} }}
abstraction A using v {{
    type Bank::Account to "store::Account" {{ balance to "balance" means Int[0, 100]; }};
    population Bank::accounts to "store::accounts";
    operation Bank::Account::withdraw to "store::Account::withdraw" receiver "self" (amount to "amount" means Int[0, 100]);
}}"#
    )
}

pub(crate) fn withdrawal_model_with_amount_lower(amount_lower: i64) -> Vec<u8> {
    use serde_json::{json, Value};
    let package = "test/bank";
    let account = "ix://test/bank/Account";
    let population = "ix://test/bank/accounts";
    let range = |name: &str, min: i64, max: i64| {
        let identity = format!("ix://test/bank/{name}_range");
        json!({
            "identity": identity,
            "displayName": identity,
            "kind": {"module": package, "name": "value_type"},
            "roles": [], "origin": {"generated": {"generatorIdentity": identity, "generatorVersion": "1.0.0", "inputIdentities": [identity]}},
            "extensions": [], "unknownPolicy": "reject", "scalar": "integer",
            "constraints": [
                {"identity": format!("{identity}/constraints/min"), "keyword": "min", "operands": {"value": min.to_string()}, "appliesTo": "ix://filament/native/Integer", "diagnosticCode": "bound.min", "origin": {"generated": {"generatorIdentity": identity, "generatorVersion": "1.0.0", "inputIdentities": [identity]}}},
                {"identity": format!("{identity}/constraints/max"), "keyword": "max", "operands": {"value": max.to_string()}, "appliesTo": "ix://filament/native/Integer", "diagnosticCode": "bound.max", "origin": {"generated": {"generatorIdentity": identity, "generatorVersion": "1.0.0", "inputIdentities": [identity]}}}
            ]
        })
    };
    let mut account_type: Value = json!({
        "identity": account, "displayName": account,
        "kind": {"module": package, "name": "object_type"}, "roles": [],
        "origin": {"generated": {"generatorIdentity": account, "generatorVersion": "1.0.0", "inputIdentities": [account]}},
        "constraints": [], "extensions": [], "unknownPolicy": "reject", "supertypes": [],
        "fields": [{"identity": format!("{account}/balance"), "name": "balance", "typeRef": "ix://test/bank/balance_range", "presence": "required", "nullable": false, "defaultKind": "none", "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true}, "origin": {"generated": {"generatorIdentity": account, "generatorVersion": "1.0.0", "inputIdentities": [account]}}}],
        "operations": [{"identity": format!("{account}/withdraw"), "name": "withdraw", "params": [{"identity": format!("{account}/withdraw/amount"), "name": "amount", "typeRef": "ix://test/bank/amount_range", "presence": "required", "nullable": false, "defaultKind": "none", "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true}, "origin": {"generated": {"generatorIdentity": account, "generatorVersion": "1.0.0", "inputIdentities": [account]}}}], "pre": [], "post": [], "origin": {"source": {"sourceIdentity": "ix://test/bank/spec", "path": "spec.fspec", "startLine": 1, "startColumn": 1}}, "frame": {"modifies": [format!("{account}/balance")], "creates": [], "deletes": []}}]
    });
    account_type["operations"][0]["params"][0]["typeRef"] = json!("ix://test/bank/amount_range");
    json!({
        "contractVersion": "2.0.0", "canonicalization": {"algorithm": "rfc8785-v1"},
        "source": {"identity": "ix://test/bank/spec", "version": "1.0.0", "dialect": "spec-bundle"},
        "package": {"identity": package, "version": "1.0.0", "mappingVersions": [], "profileVersions": []},
        "occurrences": [], "extensions": [],
        "constructs": [
            {"kind": {"module": package, "name": "object_type"}, "moduleVersion": "1.0.0", "construct": {"identity": "none", "shape": "record", "members": {}, "meaning": "filament.meaning.model.object-type/v1"}},
            {"kind": {"module": package, "name": "population"}, "moduleVersion": "1.0.0", "construct": {"identity": "none", "shape": "record", "members": {}, "meaning": "filament.meaning.model.population/v1"}},
            {"kind": {"module": package, "name": "value_type"}, "moduleVersion": "1.0.0", "construct": {"identity": "none", "shape": "record", "members": {}, "meaning": "filament.meaning.model.value-type/v1"}}
        ],
        "types": [range("balance", 0, 100), range("amount", amount_lower, 100), account_type],
        "populations": [{"identity": population, "displayName": population, "kind": {"module": package, "name": "population"}, "members": [account], "extent": "closed", "origin": {"generated": {"generatorIdentity": population, "generatorVersion": "1.0.0", "inputIdentities": [population]}}}]
    }).to_string().into_bytes()
}

pub(crate) fn package_from_withdrawal(source: &str) -> CheckedPackage {
    package_from_withdrawal_with_amount_lower(source, 0)
}

pub(crate) fn package_from_withdrawal_with_amount_lower(
    source: &str,
    amount_lower: i64,
) -> CheckedPackage {
    let (bounds, storage) = request_owners();
    let identity = SourceIdentity::new("codegen", "verus-withdrawal");
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        identity,
        "withdrawal.native",
        source.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("parse withdrawal source");
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    let built = fsl_forms::build_unit(&parsed).expect("build withdrawal unit");
    let domain = withdrawal_model_with_amount_lower(amount_lower);
    let inputs = fsl_model_intake::package_input([domain.as_slice()], &bounds, &storage)
        .expect("model intake");
    let models = fsl_semantics::model::intake::admit_unit(
        &built.selections().models,
        &inputs,
        fsl_semantics::model::accounting::ModelNormalizationLimits::default(),
        &bounds,
        &storage,
    )
    .expect("admit withdrawal model");
    let graph = PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "verus-withdrawal".to_owned(),
        built,
        models,
        Vec::new(),
        &bounds,
        &storage,
    )
    .expect("assemble withdrawal package")
    .check(
        CheckMode::Linked,
        CheckingLimits::default(),
        &fsl_eval::value::S6aRewardEvaluator,
    )
    .expect("check withdrawal package");
    CheckedPackage::link(graph)
}

pub(crate) fn withdrawal_implementation(body: &str) -> String {
    format!(
        "pub mod store {{ pub struct Account {{ pub balance: i64 }} impl Account {{ pub fn withdraw(&mut self, amount: i64) {{ {body} }} }} }}"
    )
}

pub(crate) fn native_withdrawal_precondition(
    package: &CheckedPackage,
    pre: &OccurrenceKey,
    witness: VerusEntryWitness,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> bool {
    use filament_eval::FamilyOutcome;
    use filament_exact::{Identifier, Outcome, Value};
    use fsl_eval::{context::EvalContext, value::CheckedPackageEvaluation};
    use fsl_foundation::QualifiedName;
    use fsl_semantics::model::{
        key::PopulationKey,
        observation::{
            admit_observations, ClauseFacts, ClauseSelection, ClauseSelectionInput, DocumentRef,
            OperationFacts, Provisions, SelectedObject, SnapshotValue,
        },
    };
    use std::collections::BTreeMap;

    let snapshot = DocumentRef {
        authority: "test".into(),
        identity: "entry".into(),
    };
    let snapshots = BTreeMap::from([(
        snapshot.clone(),
        serde_json::json!({
            "format": "filament.state.snapshot/v1",
            "identity": {"authority": "test", "identity": "entry"},
            "observation": "pre", "model": {"identity": "test/bank"},
            "populations": [{"population": "ix://test/bank/accounts", "complete": true,
                "objects": [{"key": "alice", "type": "ix://test/bank/Account",
                    "fields": {"balance": {"integer": witness.receiver.to_string()}}}]}],
        })
        .to_string()
        .into_bytes(),
    )]);
    let clause = package.checked().state_clause("CanAfford").unwrap();
    assert_eq!(
        OccurrenceKey::new(clause.identity().clone(), clause.claim().clone()),
        *pre
    );
    let operation = clause.operation().unwrap();
    let owner = package.checker_record();
    let model = withdrawal_model_with_amount_lower(1);
    let packages = fsl_model_intake::package_input([model.as_slice()], bounds, storage).unwrap();
    let observations = admit_observations(
        owner.model_inputs(),
        owner.scope().types(),
        &ClauseFacts {
            identity: clause.identity().clone(),
            kind: clause.kind(),
            context: clause.context().clone(),
            operation: Some(OperationFacts {
                declaring: operation.declaring().clone(),
                declaration: operation
                    .declaration()
                    .checked_copy(bounds, storage)
                    .unwrap(),
            }),
            operations: owner
                .scope()
                .operations()
                .checked_copy(bounds, storage)
                .unwrap(),
            named_populations: fsl_semantics::source::state_clause_named_reads(clause),
            read_members: None,
        },
        &packages,
        Default::default(),
        &Provisions {
            snapshots: &snapshots,
            invocations: &BTreeMap::new(),
        },
        &ClauseSelection {
            name: "CanAfford".into(),
            input: ClauseSelectionInput::PreCall {
                snapshot,
                self_object: Some(SelectedObject {
                    population: PopulationKey::decode("ix://test/bank/accounts".to_owned()),
                    key: "alice".into(),
                }),
                parameters: BTreeMap::from([(
                    Identifier::construct("amount".into(), bounds, storage).unwrap(),
                    SnapshotValue::integer(witness.parameter.unwrap().to_string()),
                )]),
            },
        },
        Default::default(),
        bounds,
        storage,
    )
    .unwrap();
    let evaluated = package
        .evaluate_clause(
            &QualifiedName::unqualified("CanAfford", bounds, storage).unwrap(),
            &observations,
            &mut EvalContext::route_root_with_owner(bounds, storage.clone()),
        )
        .unwrap();
    let FamilyOutcome::Evaluated(Outcome::Completed(Value::Boolean(value))) =
        evaluated.evaluation.outcome
    else {
        panic!(
            "native precondition did not complete: {:?}",
            evaluated.evaluation.outcome
        );
    };
    value
}
