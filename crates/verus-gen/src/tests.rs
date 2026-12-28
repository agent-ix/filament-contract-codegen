// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{fs, sync::OnceLock};

use filament_semantic_value::checking::{CheckMode, CheckingLimits};
use fsl_foundation::{Code, SourceIdentity};
use fsl_semantics::check::PackageDeclarations;
use ix_trace_rs::trace;
use sha2::Digest;

use super::*;

mod proof;

const MODEL_PATH: &str =
    "proposals/conformance-corpus-v1/fixtures/frame-replay-structural/model.semantic-ir.json";
const RELATION: &str = r#"
abstraction A using v {
    type Config::ConfigVersion to "store::Version" { versionNumber to "number" means Int[0, 1000]; };
    population Config::config_history to "store::history";
    operation Config::ConfigVersion::attemptUpdate to "store::Version::attempt_update" receiver "self" ();
}
"#;
const CLAUSE: &str =
    "(result implies convert<Integer>(self.versionNumber) = pre(self.versionNumber) + 1) and
                     (not result implies self.versionNumber = pre(self.versionNumber))";
const DECOY: &str = "mod unrelated { pub fn attempt_update() -> bool { true } }";

fn rule_link_owner() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    request_owners()
}

fn generate_test(
    request: VerusGenerationRequest<'_>,
) -> Result<VerusArtifact, VerusGenerationError> {
    let (bounds, storage) = request_owners();
    super::generate_verus_operation_contract(request, &bounds, &storage)
}

fn generate_rules_test(
    request: VerusGenerationRequest<'_>,
    rules: &impl lower::Rules,
) -> Result<VerusArtifact, VerusGenerationError> {
    let (bounds, storage) = request_owners();
    super::generate(request, &bounds, &storage, rules)
}

fn request_owners() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(
            filament_exact::ValueLimits {
                integer_bits: 4096,
                decimal_digits: 4096,
                scale_expansion: 4096,
                text_input_bytes: 1 << 20,
                text_scalars: 1 << 20,
                normalized_scalars: 1 << 20,
                unit_edges: 1 << 20,
                value_occurrences: 1 << 20,
            },
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24),
    )
}

// Captured by the Rust test harness from generator head 280f9d325cf7d3fd742776138301a0bbe6e82516.
// Input: MODEL_PATH, `unit(CLAUSE, RELATION)`, `VersionAdvances`, no selected precondition,
// and `implementation("self.number += 1; true")`. SHA-256: 6e92d881f365e12bf472c5d2066bc4472ef2707c8c5fa8591d77c72781319b7d.
const PARENT_NO_PRE_ARTIFACT: &str = include_str!("tests/fixtures/parent-280f9d32-no-pre.rs");
const PARENT_NO_PRE_ARTIFACT_SHA256: &str =
    "6e92d881f365e12bf472c5d2066bc4472ef2707c8c5fa8591d77c72781319b7d";

fn unit(post: &str, relation: &str) -> String {
    unit_with_precondition(post, None, relation)
}

fn unit_with_precondition(post: &str, precondition: Option<&str>, relation: &str) -> String {
    let precondition = precondition
        .map(|condition| {
            format!(
                "pre AttemptPre using v on Config::ConfigVersion::attemptUpdate {{ {condition} }}\n"
            )
        })
        .unwrap_or_default();
    unit_with_preamble(post, &precondition, relation)
}

fn unit_with_precondition_target(
    post: &str,
    condition: &str,
    target: &str,
    relation: &str,
) -> String {
    let precondition = format!("pre AttemptPre using v on {target} {{ {condition} }}\n");
    unit_with_preamble(post, &precondition, relation)
}

fn unit_with_preamble(post: &str, precondition: &str, relation: &str) -> String {
    format!(
        r#"language "ix:native" edition "1-draft";
profile v = "filament.model.complete/v1";
model Config = "example/config-version";
invariant ParentOrder using v on Config::ConfigVersion at current {{
    present(self.parent) implies deref(value(self.parent)).versionNumber < self.versionNumber
}}
invariant NoCycle using v on Config::ConfigVersion at current {{ not reaches(self, self, parent) }}
{precondition}post VersionAdvances using v on Config::ConfigVersion::attemptUpdate {{ {post} }}
function sameIdentity using v(a: Config::ConfigVersion, b: Config::ConfigVersion): Boolean pure {{ a = b }}
function bump using v(c: Config::ConfigVersion): Integer pure {{ deref(c).versionNumber + 1 }}
{relation}"#
    )
}

fn package_from(source: &str) -> CheckedPackage {
    package_from_identity(
        source,
        SourceIdentity::new("codegen", "verus-config-version"),
        "config-version.native",
    )
}

fn package_from_identity(source: &str, identity: SourceIdentity, path: &str) -> CheckedPackage {
    package_from_identity_with_models(source, identity, path, &[])
}

fn package_from_identity_with_models(
    source: &str,
    identity: SourceIdentity,
    path: &str,
    additional_models: &[&str],
) -> CheckedPackage {
    let (bounds, storage) = request_owners();
    let mut models =
        vec![filament_specification::published_file(MODEL_PATH)
            .expect("published ConfigVersion model")];
    models.extend(additional_models.iter().map(|model| {
        filament_specification::published_file(model).expect("published secondary model")
    }));
    let packages =
        fsl_model_intake::package_input(models, &bounds, &storage).expect("model package intake");
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        identity,
        path,
        source.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("parse ConfigVersion unit");
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    let built = fsl_forms::build_unit(&parsed).expect("ConfigVersion unit");
    let models = fsl_semantics::model::intake::admit_unit(
        &built.selections().models,
        &packages,
        fsl_semantics::model::accounting::ModelNormalizationLimits::default(),
        &bounds,
        &storage,
    )
    .expect("admitted ConfigVersion model");
    let graph = PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "verus-config-version".to_owned(),
        built,
        models,
        Vec::new(),
        &bounds,
        &storage,
    )
    .expect("assembled ConfigVersion unit")
    .check(
        CheckMode::Linked,
        CheckingLimits::default(),
        &fsl_eval::value::S6aRewardEvaluator,
    )
    .expect("checked ConfigVersion unit");
    CheckedPackage::link(graph)
}

fn withdrawal_unit(pre: &str, post: &str) -> String {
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

fn withdrawal_model_with_amount_lower(amount_lower: i64) -> Vec<u8> {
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

fn package_from_withdrawal(source: &str) -> CheckedPackage {
    package_from_withdrawal_with_amount_lower(source, 0)
}

fn package_from_withdrawal_with_amount_lower(source: &str, amount_lower: i64) -> CheckedPackage {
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

fn withdrawal_implementation(body: &str) -> String {
    format!(
        "pub mod store {{ pub struct Account {{ pub balance: i64 }} impl Account {{ pub fn withdraw(&mut self, amount: i64) {{ {body} }} }} }}"
    )
}

fn fixture() -> &'static CheckedPackage {
    static PACKAGE: OnceLock<CheckedPackage> = OnceLock::new();
    PACKAGE.get_or_init(|| package_from(&unit(CLAUSE, RELATION)))
}

fn preconditioned(condition: &str) -> CheckedPackage {
    package_from(&unit_with_precondition(CLAUSE, Some(condition), RELATION))
}

fn same_context_different_operation_preconditioned() -> (CheckedPackage, usize) {
    let (bounds, storage) = request_owners();
    // Derived from the published ConfigVersion SemanticIR by adding a second
    // Boolean-returning operation; both source operations map to one Rust target.
    let mut model: serde_json::Value = serde_json::from_slice(
        filament_specification::published_file(MODEL_PATH).expect("published ConfigVersion model"),
    )
    .expect("published ConfigVersion SemanticIR");
    let config = model["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|item| item["identity"] == "ix://example/config-version/ConfigVersion")
        .expect("ConfigVersion type");
    let operations = config["operations"].as_array_mut().unwrap();
    let mut alternate = operations[0].clone();
    alternate["identity"] = serde_json::Value::String(
        "ix://example/config-version/ConfigVersion/alternateUpdate".to_owned(),
    );
    alternate["name"] = serde_json::Value::String("alternateUpdate".to_owned());
    operations.push(alternate);
    let model_bytes = serde_json::to_vec(&model).expect("derived test SemanticIR");

    let source = format!(
        r#"
language "ix:native" edition "1-draft";
profile v = "filament.model.complete/v1";
model Config = "example/config-version";
invariant ParentOrder using v on Config::ConfigVersion at current {{
    present(self.parent) implies deref(value(self.parent)).versionNumber < self.versionNumber
}}
invariant NoCycle using v on Config::ConfigVersion at current {{ not reaches(self, self, parent) }}
pre AttemptPre using v on Config::ConfigVersion::alternateUpdate {{ self.versionNumber < 1000 }}
post VersionAdvances using v on Config::ConfigVersion::attemptUpdate {{ {CLAUSE} }}
function sameIdentity using v(a: Config::ConfigVersion, b: Config::ConfigVersion): Boolean pure {{ a = b }}
function bump using v(c: Config::ConfigVersion): Integer pure {{ deref(c).versionNumber + 1 }}
{}    operation Config::ConfigVersion::alternateUpdate to "store::Version::attempt_update" receiver "self" ();
}}
"#,
        RELATION
            .trim_end()
            .strip_suffix('}')
            .expect("abstraction relation closes"),
    );
    let pre_start = source
        .find("pre AttemptPre")
        .expect("selected precondition source");
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("codegen", "verus-same-context-different-operation"),
        "same-context-different-operation.native",
        source.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("parse same-context operation fixture");
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    let built = fsl_forms::build_unit(&parsed).expect("build same-context operation fixture");
    let packages = fsl_model_intake::package_input([model_bytes.as_slice()], &bounds, &storage)
        .expect("admit derived ConfigVersion SemanticIR");
    let models = fsl_semantics::model::intake::admit_unit(
        &built.selections().models,
        &packages,
        fsl_semantics::model::accounting::ModelNormalizationLimits::default(),
        &bounds,
        &storage,
    )
    .expect("admit derived ConfigVersion model selection");
    let graph = PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "verus-config-version-operation-control".to_owned(),
        built,
        models,
        Vec::new(),
        &bounds,
        &storage,
    )
    .expect("assemble same-context operation fixture")
    .check(
        CheckMode::Linked,
        CheckingLimits::default(),
        &fsl_eval::value::S6aRewardEvaluator,
    )
    .expect("check same-context operation fixture");
    (CheckedPackage::link(graph), pre_start)
}

fn occurrence(package: &CheckedPackage, name: &str) -> OccurrenceKey {
    let clause = package
        .checked()
        .state_clause(name)
        .expect("selected checked clause");
    OccurrenceKey::new(clause.identity().clone(), clause.claim().clone())
}

fn bindings(package: &CheckedPackage, item: &OccurrenceKey) -> BoundItem {
    let (bounds, storage) = request_owners();
    export_bindings(package, std::slice::from_ref(item), &bounds, &storage)
        .expect("the selected owner export completes")
        .pop()
        .unwrap()
        .expect("complete owner export")
}

fn implementation(body: &str) -> String {
    format!(
        r#"pub mod store {{
    pub struct Version {{ pub number: i64 }}
    pub static history: [Version; 0] = [];
    impl Version {{
        pub fn attempt_update(&mut self) -> bool {{ {body} }}
    }}
}}
{DECOY}
"#
    )
}

fn post_request<'a>(
    package: &'a CheckedPackage,
    occurrence: &'a OccurrenceKey,
    bindings: &'a BoundItem,
    root: &'a Path,
) -> VerusGenerationRequest<'a> {
    VerusGenerationRequest {
        package,
        occurrence,
        emission: VerusEmissionKind::Postcondition { bindings },
        requires: None,
        library_root: root,
    }
}

fn post_request_with_pre<'a>(
    package: &'a CheckedPackage,
    occurrence: &'a OccurrenceKey,
    bindings: &'a BoundItem,
    precondition: &'a OccurrenceKey,
    precondition_bindings: &'a BoundItem,
    root: &'a Path,
) -> VerusGenerationRequest<'a> {
    VerusGenerationRequest {
        package,
        occurrence,
        emission: VerusEmissionKind::Postcondition { bindings },
        requires: Some(VerusPreconditionSelection {
            occurrence: precondition,
            bindings: precondition_bindings,
        }),
        library_root: root,
    }
}

fn generated(package: &CheckedPackage, root: &Path) -> VerusArtifact {
    let occurrence = occurrence(package, "VersionAdvances");
    let bound = bindings(package, &occurrence);
    generate_test(post_request(package, &occurrence, &bound, root))
        .expect("generated selected Verus postcondition")
}

#[trace("FR-059-AC-2", "FR-059-AC-3")]
#[test]
fn shared_rule_function_resolver_retains_width_model_range_and_assumptions() {
    let package = fixture();
    let selected = occurrence(&package, "VersionAdvances");
    let bound = bindings(&package, &selected);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    fs::write(
        &root,
        "pub mod store { pub struct Version { pub number: i16 } impl Version { pub fn attempt_update(&mut self) -> bool { true } } }",
    )
    .unwrap();
    let field_range = filament_codegen_rule_function::IntegerRange {
        lower: -120,
        upper: 120,
    };
    let facts = filament_codegen_rule_function::RangeFacts {
        fields: [("versionNumber".to_owned(), field_range)].into(),
        parameters: Default::default(),
        assumed: vec![field_range],
        nominal_union_abi: false,
    };
    let (bounds, storage) = rule_link_owner();
    let resolved =
        filament_codegen_rule_function::resolve(&bound, &root, &facts, &bounds, &storage)
            .expect("the FSL link resolves into the bound Rust crate");
    assert_eq!(resolved.function, ["store", "Version", "attempt_update"]);
    assert_eq!(resolved.receiver, ["store", "Version"]);
    assert_eq!(resolved.fields.len(), 1);
    assert_eq!(resolved.fields[0].rust_name, "number");
    assert_eq!(resolved.fields[0].rust_width, Some(16));
    assert_eq!(resolved.fields[0].model_range, Some(field_range));
    assert!(resolved.parameters.is_empty());
    assert_eq!(resolved.return_type.as_deref(), Some("bool"));
    assert_eq!(resolved.assumed_ranges, [field_range]);
    assert!(resolved.mutable_receiver);
    let artifact = generate_test(post_request(&package, &selected, &bound, &root))
        .expect("Verus generation uses the shared resolver for a narrow Rust field");
    assert!(artifact.inhabitant().initializer.contains("number: 0_i16"));
}

#[trace("FR-059-AC-8")]
#[test]
fn lowers_checked_withdrawal_parameter_and_retains_its_zero_entry_witness() {
    let package = package_from_withdrawal(&withdrawal_unit(
        "amount <= self.balance",
        "self.balance = pre(self.balance) - amount",
    ));
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    let original =
        withdrawal_implementation("let balance = &mut self.balance; *balance -= amount;");
    fs::write(&root, &original).unwrap();
    let post = occurrence(&package, "Debited");
    let pre = occurrence(&package, "CanAfford");
    let post_bindings = bindings(&package, &post);
    let pre_bindings = bindings(&package, &pre);
    let parameter_range = filament_codegen_rule_function::IntegerRange {
        lower: 0,
        upper: 100,
    };
    let (bounds, storage) = rule_link_owner();
    let resolved = filament_codegen_rule_function::resolve(
        &post_bindings,
        &root,
        &filament_codegen_rule_function::RangeFacts {
            fields: [("balance".to_owned(), parameter_range)].into(),
            parameters: [("amount".to_owned(), parameter_range)].into(),
            assumed: vec![parameter_range],
            nominal_union_abi: false,
        },
        &bounds,
        &storage,
    )
    .expect("the checked bank link resolves directly for the shared resolver consumer");
    assert_eq!(resolved.parameters.len(), 1);
    assert_eq!(resolved.parameters[0].model_name, "amount");
    assert_eq!(resolved.parameters[0].rust_name, "amount");
    assert_eq!(resolved.parameters[0].rust_type, "i64");
    assert_eq!(resolved.parameters[0].rust_width, Some(64));
    assert_eq!(resolved.parameters[0].model_range, Some(parameter_range));
    assert_eq!(resolved.assumed_ranges, [parameter_range]);
    let artifact = generate_test(post_request_with_pre(
        &package,
        &post,
        &post_bindings,
        &pre,
        &pre_bindings,
        &root,
    ))
    .expect("generate checked Unit withdrawal contract");
    assert_eq!(artifact.parameter_witness(), Some(0));
    let parameter = artifact.parameter().expect("checked argument retained");
    assert_eq!(
        (
            parameter.name.as_str(),
            parameter.rust_name.as_str(),
            parameter.lower,
            parameter.upper
        ),
        ("amount", "amount", 0, 100)
    );
    assert_eq!(artifact.requires_occurrence(), Some(&pre));
    let generated = &artifact.rust().contents;
    assert!(generated.contains("0int <= (amount as ::vstd::prelude::int)"));
    assert!(generated.contains("(amount as ::vstd::prelude::int) <= 100int"));
    assert!(generated.contains(
        "(amount as ::vstd::prelude::int) <= (::vstd::prelude::old(self).balance as ::vstd::prelude::int)"
    ));
    assert!(generated.contains("(final(self).balance as ::vstd::prelude::int) == ((::vstd::prelude::old(self).balance as ::vstd::prelude::int) - (amount as ::vstd::prelude::int))"));
    assert!(generated.contains("*balance -= amount;"));
    assert_eq!(
        &generated[artifact.generated_body()],
        &original[artifact.source_body()]
    );
}

#[trace("FR-059-AC-8")]
#[test]
fn refuses_withdrawal_argument_mismatches_and_empty_zero_witnesses() {
    let source = withdrawal_unit(
        "amount <= self.balance",
        "self.balance = pre(self.balance) - amount",
    );
    let package = package_from_withdrawal(&source);
    let post = occurrence(&package, "Debited");
    let pre = occurrence(&package, "CanAfford");
    let post_bindings = bindings(&package, &post);
    let pre_bindings = bindings(&package, &pre);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    fs::write(
        &root,
        "pub mod store { pub struct Account { pub balance: i64 } impl Account { pub fn withdraw(&mut self, quantity: i64) { let balance = &mut self.balance; *balance -= quantity; } } }",
    )
    .unwrap();
    let result = generate_test(post_request_with_pre(
        &package,
        &post,
        &post_bindings,
        &pre,
        &pre_bindings,
        &root,
    ));
    assert!(matches!(
        item_refusal(result),
        VerusItemRefusal::InvalidRustBinding { .. }
    ));

    fs::write(
        &root,
        "pub mod store { pub struct Account { pub balance: i64 } impl Account { pub fn withdraw(&mut self, amount: i32) { let balance = &mut self.balance; *balance -= amount as i64; } } }",
    )
    .unwrap();
    let amount_range = filament_codegen_rule_function::IntegerRange {
        lower: 0,
        upper: 100,
    };
    let (bounds, storage) = rule_link_owner();
    let resolved = filament_codegen_rule_function::resolve(
        &post_bindings,
        &root,
        &filament_codegen_rule_function::RangeFacts {
            fields: [("balance".to_owned(), amount_range)].into(),
            parameters: [("amount".to_owned(), amount_range)].into(),
            assumed: vec![amount_range],
            nominal_union_abi: false,
        },
        &bounds,
        &storage,
    )
    .expect("the checked integer range fits the Rust i32 parameter");
    assert_eq!(resolved.parameters[0].rust_type, "i32");
    assert_eq!(resolved.parameters[0].rust_width, Some(32));
    let artifact = generate_test(post_request_with_pre(
        &package,
        &post,
        &post_bindings,
        &pre,
        &pre_bindings,
        &root,
    ))
    .expect("a representable 32-bit binding retains the checked parameter");
    let parameter = artifact.parameter().expect("checked amount parameter");
    assert_eq!(parameter.rust_name, "amount");
    assert_eq!((parameter.lower, parameter.upper), (0, 100));
    let generated = &artifact.rust().contents;
    assert!(generated.contains("0int <= (amount as ::vstd::prelude::int)"));
    assert!(generated.contains("(amount as ::vstd::prelude::int) <= 100int"));
    assert!(generated.contains("*balance -= amount as i64;"));

    let outside_zero_source = source.replace(
        "amount to \"amount\" means Int[0, 100]",
        "amount to \"amount\" means Int[1, 100]",
    );
    let outside_zero = package_from_withdrawal_with_amount_lower(&outside_zero_source, 1);
    let post = occurrence(&outside_zero, "Debited");
    let pre = occurrence(&outside_zero, "CanAfford");
    let post_bindings = bindings(&outside_zero, &post);
    let pre_bindings = bindings(&outside_zero, &pre);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    fs::write(
        &root,
        withdrawal_implementation("let balance = &mut self.balance; *balance -= amount;"),
    )
    .unwrap();
    assert!(matches!(
        item_refusal(generate_test(post_request_with_pre(
            &outside_zero,
            &post,
            &post_bindings,
            &pre,
            &pre_bindings,
            &root
        ),)),
        VerusItemRefusal::Precondition {
            reason: UnsupportedPrecondition::ReceiverInhabitant,
            ..
        }
    ));
    let (bounds, storage) = request_owners();
    let accepted = VerusEntryWitness {
        receiver: 19,
        parameter: Some(3),
    };
    assert!(native_withdrawal_precondition(
        &outside_zero,
        &pre,
        accepted,
        &bounds,
        &storage
    ));
    assert!(!native_withdrawal_precondition(
        &outside_zero,
        &pre,
        VerusEntryWitness {
            receiver: 2,
            parameter: Some(3)
        },
        &bounds,
        &storage
    ));
    let candidate = render_verus_candidate_with_entry(
        post_request_with_pre(
            &outside_zero,
            &post,
            &post_bindings,
            &pre,
            &pre_bindings,
            &root,
        ),
        accepted,
        &bounds,
        &storage,
    )
    .unwrap();
    assert!(candidate.owns_package(&outside_zero));
    assert_eq!(candidate.occurrence(), &post);
    assert_eq!(candidate.requires_occurrence(), Some(&pre));
    assert_eq!(candidate.inhabitant().model_value, 19);
    assert!(candidate
        .inhabitant()
        .initializer
        .contains("balance: 19_i64"));
    assert_eq!(candidate.parameter_witness(), Some(3));
    assert!(candidate
        .rust()
        .contents
        .contains("1int <= (amount as ::vstd::prelude::int)"));
    assert!(candidate
        .rust()
        .contents
        .contains("<= (::vstd::prelude::old(self).balance as ::vstd::prelude::int)"));
    assert!(candidate.rust().contents.contains("== ((::vstd::prelude::old(self).balance as ::vstd::prelude::int) - (amount as ::vstd::prelude::int))"));
}

fn native_withdrawal_precondition(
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
    let clause = find_clause(package, pre).unwrap();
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

#[trace("FR-059-AC-8")]
#[test]
fn refuses_an_outside_zero_withdrawal_parameter_without_a_selected_precondition() {
    let source = withdrawal_unit(
        "amount <= self.balance",
        "self.balance = pre(self.balance) - amount",
    )
    .replace(
        "amount to \"amount\" means Int[0, 100]",
        "amount to \"amount\" means Int[1, 100]",
    );
    let package = package_from_withdrawal_with_amount_lower(&source, 1);
    let post = occurrence(&package, "Debited");
    let post_bindings = bindings(&package, &post);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    fs::write(
        &root,
        withdrawal_implementation("let balance = &mut self.balance; *balance -= amount;"),
    )
    .unwrap();

    assert!(matches!(
        item_refusal(generate_test(post_request(
            &package,
            &post,
            &post_bindings,
            &root
        ))),
        VerusItemRefusal::Postcondition {
            reason: UnsupportedPostcondition::ReceiverInhabitant,
            ..
        }
    ));
}

fn item_refusal(result: Result<VerusArtifact, VerusGenerationError>) -> VerusItemRefusal {
    match result.expect_err("generation must refuse") {
        VerusGenerationError::Refused(VerusGenerationRefusal::Item(refusal)) => *refusal,
        refusal => panic!("unexpected refusal: {refusal:?}"),
    }
}

#[trace("FR-059-AC-1", "FR-059-AC-3", "FSpec-FR-350-AC-7")]
#[test]
fn emits_only_the_selected_postcondition_on_the_original_body() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    let original = implementation("/* actual body */ false");
    fs::write(&root, &original).unwrap();

    let artifact = generated(fixture(), &root);
    let twin = generated(fixture(), &root);
    let rust = &artifact.rust().contents;
    assert_eq!(artifact.rust(), twin.rust());
    assert_eq!(artifact.function(), ["store", "Version", "attempt_update"]);
    assert_eq!(artifact.library_root(), root);
    assert!(artifact.owns_package(fixture()));
    let independent = package_from(&unit(CLAUSE, RELATION));
    assert!(!artifact.owns_package(&independent));
    let independent_item = occurrence(&independent, "VersionAdvances");
    let same_projection = bindings(fixture(), artifact.occurrence());
    assert_eq!(same_projection, bindings(&independent, &independent_item));
    let independently_owned = generate_test(post_request(
        &independent,
        &independent_item,
        &same_projection,
        &root,
    ))
    .unwrap();
    assert!(independently_owned.owns_package(&independent));
    assert!(!independently_owned.owns_package(fixture()));
    assert_eq!(independently_owned.rust(), artifact.rust());
    assert_eq!(
        artifact.occurrence(),
        &occurrence(fixture(), "VersionAdvances")
    );
    assert_eq!(
        &rust[artifact.generated_body()],
        &original[artifact.source_body()]
    );
    assert!(rust.contains(DECOY));
    assert_eq!(fs::read_to_string(&root).unwrap(), original);
    assert_eq!(
        (
            artifact.representation().lower,
            artifact.representation().upper
        ),
        (0, 1000)
    );
    assert_eq!(
        artifact.inhabitant().initializer,
        "store::Version { number: 0_i64 }"
    );
    assert_eq!(artifact.inhabitant().model_value, 0);
    let entry = "(::vstd::prelude::old(self).number as ::vstd::prelude::int)";
    let exit = "(final(self).number as ::vstd::prelude::int)";
    assert!(rust.contains(&format!("requires (0int <= {entry} && {entry} <= 1000int)")));
    assert!(rust.contains(&format!("ensures (0int <= {exit} && {exit} <= 1000int)")));
    assert_eq!(rust.matches("ensures ").count(), 1);
}

#[trace("FR-059-AC-7")]
#[test]
fn emits_only_an_explicit_checked_precondition_and_preserves_the_no_pre_baseline() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    fs::write(&root, implementation("self.number += 1; true")).unwrap();

    let no_pre_package = package_from(&unit(CLAUSE, RELATION));
    let post = occurrence(&no_pre_package, "VersionAdvances");
    let post_bindings = bindings(&no_pre_package, &post);
    let no_pre = generate_test(post_request(&no_pre_package, &post, &post_bindings, &root))
        .expect("None does not synthesize an authored precondition");
    assert_eq!(
        format!(
            "{:x}",
            sha2::Sha256::digest(PARENT_NO_PRE_ARTIFACT.as_bytes())
        ),
        PARENT_NO_PRE_ARTIFACT_SHA256
    );
    assert_eq!(
        no_pre.rust().contents.as_bytes(),
        PARENT_NO_PRE_ARTIFACT.as_bytes()
    );
    assert_eq!(no_pre.requires_occurrence(), None);
    assert_eq!(no_pre.rust().contents.matches("requires ").count(), 1);
    assert!(!no_pre.rust().contents.contains("requires true"));

    let wrong_kind = occurrence(&no_pre_package, "ParentOrder");
    let wrong_bindings = bindings(&no_pre_package, &wrong_kind);
    let refusal = item_refusal(generate_test(post_request_with_pre(
        &no_pre_package,
        &post,
        &post_bindings,
        &wrong_kind,
        &wrong_bindings,
        &root,
    )));
    assert_eq!(refusal.form(), Some("precondition"));
    assert_eq!(refusal.reason(), Some("unsupported-clause"));
    assert!(matches!(
        refusal,
        VerusItemRefusal::Precondition { occurrence, locus, .. }
            if occurrence == wrong_kind
                && locus.start() as usize > unit(CLAUSE, RELATION)
                    .find("invariant ParentOrder").unwrap()
    ));

    let package = preconditioned("self.versionNumber < 1000");
    let post = occurrence(&package, "VersionAdvances");
    let post_bindings = bindings(&package, &post);
    let requires = occurrence(&package, "AttemptPre");
    let requires_bindings = bindings(&package, &requires);
    let artifact = generate_test(post_request_with_pre(
        &package,
        &post,
        &post_bindings,
        &requires,
        &requires_bindings,
        &root,
    ))
    .expect("the explicit checked precondition is owner-bound");
    let source = &artifact.rust().contents;
    assert_eq!(artifact.requires_occurrence(), Some(&requires));
    assert_eq!(source.matches("requires ").count(), 1);
    assert!(source.contains("requires (0int <= "));
    assert!(
        source.contains("((::vstd::prelude::old(self).number as ::vstd::prelude::int) < 1000int),")
    );
    assert!(!source.contains("requires true"));

    let zero = preconditioned("self.versionNumber < 0");
    let post = occurrence(&zero, "VersionAdvances");
    let post_bindings = bindings(&zero, &post);
    let requires = occurrence(&zero, "AttemptPre");
    let requires_bindings = bindings(&zero, &requires);
    let refusal = item_refusal(generate_test(post_request_with_pre(
        &zero,
        &post,
        &post_bindings,
        &requires,
        &requires_bindings,
        &root,
    )));
    assert!(matches!(
        refusal,
        VerusItemRefusal::Precondition {
            occurrence,
            reason: UnsupportedPrecondition::ReceiverInhabitant,
            locus,
        } if occurrence == requires
            && locus.start() as usize > unit_with_precondition(CLAUSE, Some("self.versionNumber < 0"), RELATION)
                .find("pre AttemptPre").unwrap()
    ));

    let composed = preconditioned("self.versionNumber + 1 < 1");
    let post = occurrence(&composed, "VersionAdvances");
    let post_bindings = bindings(&composed, &post);
    let requires = occurrence(&composed, "AttemptPre");
    let requires_bindings = bindings(&composed, &requires);
    let refusal = item_refusal(generate_test(post_request_with_pre(
        &composed,
        &post,
        &post_bindings,
        &requires,
        &requires_bindings,
        &root,
    )));
    assert_eq!(refusal.form(), Some("precondition"));
    assert_eq!(refusal.reason(), Some("unsupported-term"));
    assert!(matches!(
        refusal,
        VerusItemRefusal::Precondition { occurrence, locus, .. }
            if occurrence == requires
                && locus.start() as usize > unit_with_precondition(CLAUSE, Some("self.versionNumber + 1 < 1"), RELATION)
                    .find("pre AttemptPre").unwrap()
    ));
}

#[trace("FR-059-AC-7")]
#[test]
fn rejects_preconditions_from_other_owners_contexts_operations_and_exports() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    fs::write(&root, implementation("self.number += 1; true")).unwrap();

    let current = preconditioned("self.versionNumber < 1000");
    let post = occurrence(&current, "VersionAdvances");
    let post_bindings = bindings(&current, &post);
    let other_owner = package_from_identity(
        &unit_with_precondition(CLAUSE, Some("self.versionNumber < 999"), RELATION),
        SourceIdentity::new("codegen", "verus-config-version-foreign"),
        "foreign-config-version.native",
    );
    let foreign_pre = occurrence(&other_owner, "AttemptPre");
    let foreign_bindings = bindings(&other_owner, &foreign_pre);
    let refusal = item_refusal(generate_test(post_request_with_pre(
        &current,
        &post,
        &post_bindings,
        &foreign_pre,
        &foreign_bindings,
        &root,
    )));
    assert!(matches!(
        refusal,
        VerusItemRefusal::PreconditionUnknownOccurrence { occurrence }
            if occurrence == foreign_pre
    ));

    let relation_other_context = format!(
        "{} type Other::Counter to \"store::Version\" {{ value to \"number\" means Int[0, 20]; }}; population Other::counters to \"store::history\"; operation Other::Counter::double to \"store::Version::other_double\" receiver \"self\" (); }}",
        RELATION.trim_end().strip_suffix('}').unwrap()
    );
    let source_other_context = unit_with_precondition_target(
        CLAUSE,
        "self.value < 20",
        "Other::Counter::double",
        &relation_other_context,
    )
    .replace(
        "model Config = \"example/config-version\";",
        "model Config = \"example/config-version\";\nmodel Other = \"example/plan-counter\";",
    );
    let other_context = package_from_identity_with_models(
        &source_other_context,
        SourceIdentity::new("codegen", "verus-other-context"),
        "other-context.native",
        &["proposals/planning-v1/fixtures/counter/model.semantic-ir.json"],
    );
    let post = occurrence(&other_context, "VersionAdvances");
    let post_bindings = bindings(&other_context, &post);
    let pre = occurrence(&other_context, "AttemptPre");
    let pre_bindings = bindings(&other_context, &pre);
    let refusal = item_refusal(generate_test(post_request_with_pre(
        &other_context,
        &post,
        &post_bindings,
        &pre,
        &pre_bindings,
        &root,
    )));
    assert!(matches!(
        refusal,
        VerusItemRefusal::PreconditionBindingMismatch { occurrence, locus }
            if occurrence == pre
                && locus.start() as usize > source_other_context.find("pre AttemptPre").unwrap()
    ));

    let current_post = occurrence(&current, "VersionAdvances");
    let current_post_bindings = bindings(&current, &current_post);
    let current_pre = occurrence(&current, "AttemptPre");
    let refusal = item_refusal(generate_test(post_request_with_pre(
        &current,
        &current_post,
        &current_post_bindings,
        &current_pre,
        &foreign_bindings,
        &root,
    )));
    assert_eq!(refusal.form(), Some("precondition"));

    let mut incomplete = bindings(&current, &current_pre);
    assert!(incomplete.bindings.len() > 1);
    incomplete.bindings.pop();
    let refusal = item_refusal(generate_test(post_request_with_pre(
        &current,
        &current_post,
        &current_post_bindings,
        &current_pre,
        &incomplete,
        &root,
    )));
    assert!(matches!(
        refusal,
        VerusItemRefusal::PreconditionBindingMismatch { occurrence, locus }
            if occurrence == current_pre && locus.start() as usize > unit_with_precondition(CLAUSE, Some("self.versionNumber < 1000"), RELATION)
                .find("pre AttemptPre").unwrap()
    ));
}

#[trace("FR-059-AC-7")]
#[test]
fn rejects_same_context_different_operation_precondition() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    fs::write(&root, implementation("self.number += 1; true")).unwrap();
    let (package, pre_start) = same_context_different_operation_preconditioned();
    let post = occurrence(&package, "VersionAdvances");
    let precondition = occurrence(&package, "AttemptPre");
    let post_clause = package.checked().state_clause("VersionAdvances").unwrap();
    let pre_clause = package.checked().state_clause("AttemptPre").unwrap();
    assert_eq!(pre_clause.context(), post_clause.context());
    assert_ne!(pre_clause.operation(), post_clause.operation());

    let post_bindings = bindings(&package, &post);
    let pre_bindings = bindings(&package, &precondition);
    generate_test(post_request(&package, &post, &post_bindings, &root))
        .expect("the same checked postcondition is admissible without a selected precondition");
    let refusal = item_refusal(generate_test(post_request_with_pre(
        &package,
        &post,
        &post_bindings,
        &precondition,
        &pre_bindings,
        &root,
    )));
    assert!(matches!(
        refusal,
        VerusItemRefusal::PreconditionBindingMismatch { occurrence, locus }
            if occurrence == precondition
                && locus.start() as usize > pre_start
    ));
}

#[trace("FR-059-AC-2", "FSpec-FR-353-AC-6", "FSpec-FR-350-AC-8")]
#[test]
fn preserves_export_field_target_and_exact_representation_refusals() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    fs::write(&root, implementation("false")).unwrap();
    let fixture_item = occurrence(fixture(), "VersionAdvances");
    let full = bindings(fixture(), &fixture_item);
    let missing_operation = RELATION
        .lines()
        .filter(|line| !line.contains("operation Config"))
        .collect::<Vec<_>>()
        .join("\n");
    let package = package_from(&unit(CLAUSE, &missing_operation));
    let item = occurrence(&package, "VersionAdvances");
    let refusal = item_refusal(generate_test(post_request(&package, &item, &full, &root)));
    assert_eq!(refusal.cause(), Some("missing-name"));
    assert!(
        matches!(refusal, VerusItemRefusal::Export { refusal: fsl_package::ExportRefusal::Unbound { elements, .. }, .. }
        if elements.len() == 1 && elements[0].package == "example/config-version")
    );

    let without_field = RELATION.replace(
        "versionNumber to \"number\" means Int[0, 1000];",
        "parent to \"parent\" means Reference<Config::ConfigVersion>;",
    );
    assert_ne!(without_field, RELATION, "the field mapping is removed");
    let source = unit(CLAUSE, &without_field);
    let package = package_from(&source);
    let item = occurrence(&package, "VersionAdvances");
    let bound = bindings(&package, &item);
    let refusal = item_refusal(generate_test(post_request(&package, &item, &bound, &root)));
    assert!(
        matches!(refusal, VerusItemRefusal::MissingField { model, field, locus }
        if model == "example/config-version" && field == "versionNumber"
        && locus.start() as usize > source.find("post VersionAdvances").unwrap())
    );

    fs::write(
        &root,
        implementation("false").replace("number: i64", "wrong_name: i64"),
    )
    .unwrap();
    let (bounds, storage) = rule_link_owner();
    let error = filament_codegen_rule_function::resolve(
        &full,
        &root,
        &filament_codegen_rule_function::RangeFacts::default(),
        &bounds,
        &storage,
    )
    .expect_err("the resolver identifies a missing bound Rust field");
    assert_eq!(
        error.code,
        filament_codegen_rule_function::ResolveCode::InvalidField
    );
    assert_eq!(error.element, "number");
    assert!(error.to_string().contains("number"));

    fs::write(
        &root,
        implementation("false").replace("fn attempt_update", "fn different"),
    )
    .unwrap();
    let (bounds, storage) = rule_link_owner();
    let error = filament_codegen_rule_function::resolve(
        &full,
        &root,
        &filament_codegen_rule_function::RangeFacts::default(),
        &bounds,
        &storage,
    )
    .expect_err("the resolver identifies the missing linked function");
    assert_eq!(
        error.code,
        filament_codegen_rule_function::ResolveCode::MethodOutsideTypeFile
    );
    assert_eq!(error.element, "store::Version::attempt_update");
    assert!(error.to_string().contains("store::Version::attempt_update"));

    for original in [
        implementation("false").replace("number: i64", "wrong_name: i64"),
        implementation("false").replace("&mut self", "&self"),
        implementation("false").replace("fn attempt_update", "fn different"),
    ] {
        fs::write(&root, original).unwrap();
        let refusal = item_refusal(generate_test(post_request(
            fixture(),
            &fixture_item,
            &full,
            &root,
        )));
        assert_eq!(refusal.code(), Code::InvalidModelBinding);
        assert_eq!(refusal.cause(), Some("malformed-declaration"));
    }
    fs::write(
        &root,
        implementation("false").replace("number: i64", "number: i8"),
    )
    .unwrap();
    let refusal = item_refusal(generate_test(post_request(
        fixture(),
        &fixture_item,
        &full,
        &root,
    )));
    assert_eq!(refusal.form(), Some("postcondition"));
    assert_eq!(refusal.reason(), Some("inexact-integer-representation"));
    assert!(
        matches!(refusal, VerusItemRefusal::Postcondition { locus, .. }
        if locus.start() as usize > unit(CLAUSE, RELATION).find("post VersionAdvances").unwrap())
    );
}

#[trace("FR-059-AC-1", "FR-059-AC-4", "FSpec-FR-350-AC-8")]
#[test]
fn loop_refusal_uses_the_separate_frame_without_opening_rust() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("lib.rs");
    fs::write(&root, implementation("false")).unwrap();
    let before = generated(fixture(), &root);
    let invariant = occurrence(fixture(), "ParentOrder");
    let method = occurrence(fixture(), "VersionAdvances");
    let refusal = item_refusal(generate_test(VerusGenerationRequest {
        package: fixture(),
        occurrence: &invariant,
        emission: VerusEmissionKind::RustLoopInvariant {
            method_occurrence: &method,
        },
        requires: None,
        library_root: &directory.path().join("absent.rs"),
    }));
    assert_eq!(refusal.form(), Some("loop-invariant"));
    assert_eq!(refusal.cause(), Some("unsupported-requested-capability"));
    assert_eq!(refusal.reason(), Some("rust-loop-addressing"));
    assert!(
        matches!(refusal, VerusItemRefusal::RustLoopInvariant { locus }
        if locus == fixture().checker_record().occurrence_region(invariant.node().clone(), invariant.origin()).unwrap())
    );
    assert_eq!(before.rust(), generated(fixture(), &root).rust());
}

#[trace("FR-059-AC-1", "FR-059-AC-2")]
#[test]
fn typed_unsupported_terms_and_foreign_projection_cannot_emit() {
    let root = Path::new("/absent.rs");
    for body in [
        CLAUSE.replace(") and", ") or"),
        CLAUSE.replace(" + 1", " + 2"),
        "true".to_owned(),
    ] {
        let package = package_from(&unit(&body, RELATION));
        let item = occurrence(&package, "VersionAdvances");
        let bound = bindings(&package, &item);
        let refusal = item_refusal(generate_test(post_request(&package, &item, &bound, root)));
        assert_eq!(refusal.reason(), Some("unsupported-term"), "{body}");
    }

    let first = occurrence(fixture(), "VersionAdvances");
    let wrong = occurrence(fixture(), "ParentOrder");
    let bound = bindings(fixture(), &wrong);
    let refusal = item_refusal(generate_test(post_request(fixture(), &first, &bound, root)));
    assert!(matches!(refusal, VerusItemRefusal::BindingMismatch { .. }));
}
