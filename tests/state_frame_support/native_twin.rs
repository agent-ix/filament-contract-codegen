//! The FSL twin of the state-frame fixture: the `test/bank` domain package, the native unit
//! whose `post` clause and operation frame produce the checked package used for harnesses, and
//! the invocation documents of one concrete run.
//!
//! The twin's fields, their ranges and the fields its frame grants come from `model`, the same
//! source the Rust fixture's checked package is built from. The rest is tied to the Rust side only
//! by names: the model `Bank`, its object `Account` and its operation `deposit`. The request and
//! envelope that put a run before FSL are built by the crate under test
//! (`filament_contract_codegen::FrameReplay`), which asks FSL for the node identities a
//! counterexample names. The frame replay is given the falsified harness's identity and its
//! playback and carries the selected FSL obligation identity, so the twin supplies none.

use super::model;

use filament_contract_codegen::{
    parse_assertion_playback, DependencyLock, DocumentLabel, FrameReplay, FrameReplayError,
    FrameReplayInputs, InvariantReplayInputs, LockedSource, ProvidedDocument, ReplayInputs,
    SelectedFrameItem, SelectedFrameTarget, StateClauseReplayInputs, StateFrameIdentity,
    StateObjectAddress,
};
use filament_contract_model::{
    CheckedNodeId, CheckedNodePathSegment, CheckedOccurrenceRole, CheckedPackageEvidence,
    CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult, ExecutionPoint,
};
use fsl_replay::{
    call_site, compile_package, AnchorKind, CallSiteInputs, CallSiteRefusal, CallSiteSelection,
    CallSiteUnit, ClaimedChange, ClauseName, ClauseSite, CompileRequest, CompileUnit,
    DependencyInput, DocumentRef, FrameReplayResult, Identifier, OccurrenceKey, OperationName,
    OperationSite, ReplayLimits, ReplayRefusal, SelectedAnchor, SelectedObject, SourceIdentity,
    StageLimits, WitnessEnvelope, DEFAULT_REPLAY_INPUT_BYTES,
};
use serde_json::{json, Value};

const AUTHORITY: &str = "agent-ix";
const IDENTITY: &str = "test:state-frame-twin";
const PACKAGE: &str = "test/bank";

fn scalar_harness_limits() -> filament_exact::ValueLimits {
    filament_exact::ValueLimits {
        integer_bits: 65_536,
        decimal_digits: 16_384,
        scale_expansion: 4_096,
        text_input_bytes: 1_048_576,
        text_scalars: 1_048_576,
        normalized_scalars: 4_194_304,
        unit_edges: 1_024,
        value_occurrences: 1_048_576,
    }
}

fn locate<S: CallSiteSelection>(
    identity: &str,
    unit: &[u8],
    domain: &[u8],
    selection: &S,
) -> Result<fsl_replay::CallSite<S::Site>, Box<CallSiteRefusal>> {
    let bounds =
        filament_exact::Bounds::new(scalar_harness_limits(), filament_exact::Cancel::new());
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    let packages = fsl_model_intake::package_input_from_documents([domain], &bounds, &storage)
        .expect("the twin domain is a valid package input");
    let dependencies = DependencyInput::default();
    let clocks = fsl_replay::RequestClocks::default();
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.native_twin.call_site"),
    );
    call_site(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new(AUTHORITY, identity),
        CallSiteUnit::new(identity.to_owned(), identity, unit),
        CallSiteInputs {
            packages: &packages,
            dependencies: &dependencies,
            clocks: &clocks,
        },
        selection,
        &exec,
    )
}

fn fixture_identifier(value: &str) -> Identifier {
    let bounds =
        filament_exact::Bounds::new(scalar_harness_limits(), filament_exact::Cancel::new());
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
    Identifier::construct(value.to_owned(), &bounds, &storage)
        .expect("fixture identifier fits its owners")
}

pub(crate) fn node_matches_site(id: &CheckedNodeId, key: filament_exact::NodeKeyView<'_>) -> bool {
    if id.package.as_ref() != key.package() || id.ordinal != key.ordinal() {
        return false;
    }
    let mut path = key.path();
    for segment in &id.path {
        let matches = match (segment, path.next()) {
            (
                CheckedNodePathSegment::Name(left),
                Some(filament_exact::PathSegmentView::Text(right)),
            ) => left.as_ref() == right,
            (
                CheckedNodePathSegment::Node(left),
                Some(filament_exact::PathSegmentView::Node(right)),
            ) => node_matches_site(left, right),
            _ => false,
        };
        if !matches {
            return false;
        }
    }
    path.next().is_none()
}

/// The clock the clause added by [`with_clock_clause`] reads.
pub const CLOCK: &str = "unit-ms";

/// `source` with a temporal clause on [`CLOCK`], which FSL refuses unless the request selects that
/// clock: the clause's profile goes after the `language` line, the clause at the end.
pub fn with_clock_clause(source: &[u8]) -> Vec<u8> {
    let text = std::str::from_utf8(source).expect("a UTF-8 unit");
    let (language, rest) = text.split_once('\n').expect("a language line");
    format!(
        "{language}\nprofile cw = \"filament.temporal.timestamped-event.finite-window/v1\";\n{rest}\
         record ClockReading {{ level: Int[0, 9]; }}\n\
         temporal ClockLate using cw over (r: ClockReading) clock \"unit-ms\" \
         on origin {{ eventually[0,5] holds(r.level > 0) }}\n"
    )
    .into_bytes()
}

/// The recorded selection of [`CLOCK`] in the program namespace.
pub fn recorded_clocks() -> filament_contract_codegen::ReplayClocks {
    filament_contract_codegen::ReplayClocks {
        program: std::collections::BTreeMap::from([(
            CLOCK.to_owned(),
            fsl_package::ClockConfiguration::TimestampedEvent {
                timestamp_unit: "ms".into(),
            },
        )]),
        dependencies: std::collections::BTreeMap::new(),
    }
}

/// `run`'s unit with a clause on [`CLOCK`], replayed under `clocks`.
pub fn clocked(run: &mut ReplayInputs, clocks: filament_contract_codegen::ReplayClocks) {
    run.source.bytes = with_clock_clause(&run.source.bytes);
    run.clocks = clocks;
}

const fn unbounded_decode_limits() -> filament_contract_codegen::WitnessDecodeLimits {
    filament_contract_codegen::WitnessDecodeLimits {
        bytes: usize::MAX,
        values: usize::MAX,
    }
}

pub(crate) const fn frame_decode_limits() -> filament_contract_codegen::WitnessDecodeLimits {
    filament_contract_codegen::WitnessDecodeLimits {
        bytes: 1_048_576,
        values: 1024,
    }
}

fn account_type() -> String {
    format!("ix://{PACKAGE}/Account")
}

fn population() -> String {
    format!("ix://{PACKAGE}/accounts")
}

/// The value type of a field: one per field, each with the range `model` gives it.
fn range_type(field: &str) -> String {
    format!("ix://{PACKAGE}/{field}_range")
}

fn generated(identity: &str) -> Value {
    json!({"generated": {
        "generatorIdentity": identity,
        "generatorVersion": "1.0.0",
        "inputIdentities": [identity],
    }})
}

fn construct(name: &str, meaning: &str) -> Value {
    json!({
        "kind": {"module": PACKAGE, "name": name},
        "moduleVersion": "1.0.0",
        "construct": {
            "identity": "none", "shape": "record", "members": {}, "meaning": meaning,
        },
    })
}

fn option_declaration(identity: &str, inner: &str) -> Value {
    json!({
        "identity": identity,
        "displayName": identity,
        "kind": "option",
        "inner": inner,
        "origin": generated(identity),
        "roles": [],
        "constraints": [],
        "extensions": [],
        "unknownPolicy": "reject",
    })
}

fn field(owner: &str, name: &str) -> Value {
    let identity = format!("{owner}/{name}");
    json!({
        "identity": identity,
        "name": name,
        "typeRef": range_type(name),
        "presence": "required",
        "nullable": false,
        "defaultKind": "none",
        "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
        "origin": generated(&identity),
    })
}

/// The `test/bank` domain package: `Account` with the integer fields and ranges of `model`, one
/// operation `deposit` whose frame modifies the fields `model` grants, a declared operation
/// `transfer` no clause names, and one closed population. Neither operation declares a parameter
/// or a result, the shape the state-clause replay supports.
fn domain_document(granted: &[&str]) -> Vec<u8> {
    let account = account_type();
    let bound = |field: &str, keyword: &str, value: i64| {
        let range = range_type(field);
        json!({
            "identity": format!("{range}/constraints/{keyword}"),
            "keyword": keyword,
            "operands": {"value": value.to_string()},
            "appliesTo": "ix://filament/native/Integer",
            "diagnosticCode": format!("bound.{keyword}"),
            "origin": generated(&range),
        })
    };
    let value_type = |(field, (minimum, maximum)): (&str, (i64, i64))| {
        let range = range_type(field);
        json!({
            "identity": range,
            "displayName": range,
            "kind": {"module": PACKAGE, "name": "value_type"},
            "roles": [],
            "origin": generated(&range),
            "extensions": [],
            "unknownPolicy": "reject",
            "scalar": "integer",
            "constraints": [bound(field, "min", minimum), bound(field, "max", maximum)],
        })
    };
    // `transfer` is declared by the domain package, but no clause of the unit names it.
    let operation = |name: &str| {
        json!({
            "identity": format!("{account}/{name}"),
            "name": name,
            "params": [],
            "pre": [],
            "post": [],
            "origin": {"source": {
                "sourceIdentity": format!("ix://{PACKAGE}/spec"),
                "path": "spec.fspec",
                "startLine": 1,
                "startColumn": 1,
            }},
            "frame": {
                "modifies": granted.iter().map(|name| format!("{account}/{name}")).collect::<Vec<_>>(),
                "creates": [],
                "deletes": [],
            },
        })
    };
    let mut types = model::FIELDS.map(value_type).to_vec();
    types.push(json!({
        "identity": account,
        "displayName": account,
        "kind": {"module": PACKAGE, "name": "object_type"},
        "roles": [],
        "origin": generated(&account),
        "constraints": [],
        "extensions": [],
        "unknownPolicy": "reject",
        "supertypes": [],
        "fields": model::FIELDS.map(|(name, _)| field(&account, name)),
        "operations": [operation("deposit"), operation("transfer")],
    }));
    json!({
        "contractVersion": "2.0.0",
        "canonicalization": {"algorithm": "rfc8785-v1"},
        "source": {
            "identity": format!("ix://{PACKAGE}/spec"),
            "version": "1.0.0",
            "dialect": "spec-bundle",
        },
        "package": {
            "identity": PACKAGE,
            "version": "1.0.0",
            "mappingVersions": [],
            "profileVersions": [],
        },
        "occurrences": [],
        "extensions": [],
        "constructs": [
            construct("object_type", "filament.meaning.model.object-type/v1"),
            construct("population", "filament.meaning.model.population/v1"),
            construct("value_type", "filament.meaning.model.value-type/v1"),
        ],
        "types": types,
        "populations": [{
            "identity": population(),
            "displayName": population(),
            "kind": {"module": PACKAGE, "name": "population"},
            "members": [account],
            "extent": "closed",
            "origin": generated(&population()),
        }],
    })
    .to_string()
    .into_bytes()
}

/// The clauses of the twin's unit: `(name, operation, field)`, each `post <name> ... on
/// Bank::Account::<operation> { self.<field> >= pre(self.<field>) }`.
pub const CLAUSES: [(&str, &str, &str); 2] = [
    ("BalanceNeverDrops", "deposit", "balance"),
    ("AuditNeverDrops", "deposit", "audit"),
];

fn unit_source(clauses: &[(&str, &str, &str)], blank_lines: usize) -> String {
    let header = format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         model Bank = {PACKAGE:?};\n"
    );
    let clauses = clauses
        .iter()
        .map(|(name, operation, field)| {
            format!(
                "post {name} using v on Bank::Account::{operation} {{ \
                 self.{field} >= pre(self.{field}) }}\n"
            )
        })
        .collect::<String>();
    format!("{header}{}{clauses}", "\n".repeat(blank_lines))
}

/// Which envelope identity a replay makes differ from the payload's.
#[derive(Clone, Copy)]
pub enum Tamper {
    /// Neither: the envelope agrees with its payload.
    Nothing,
    /// The envelope's `clause_node`.
    ClauseNode,
    /// The envelope's `occurrence_key`.
    Occurrence,
}

/// One falsified frame run: the harness's identity and the playback text its run printed.
#[derive(Clone)]
pub struct Run {
    /// The harness's identity, as the generator persisted it.
    pub harness: StateFrameIdentity,
    /// The concrete-playback text.
    pub playback: String,
    /// The proving run's witness decode limits.
    pub decode_limits: filament_contract_codegen::WitnessDecodeLimits,
}

/// The playback block Kani prints for `harness`'s falsified assertion `check`, binding one `i64`
/// per entry of `values` in order: the block the decoder reads, with each value's own decoded
/// comment before its bytes. Built here for the default lane; the `kani` lane replays the real
/// text.
pub fn playback_text(harness: &StateFrameIdentity, check: &str, values: &[i64]) -> String {
    playback_text_for_path(&harness.harness_path().to_string(), check, values)
}

/// [`playback_text`] for a harness named by its qualified `module::harness` path.
pub fn playback_text_for_path(path: &str, check: &str, values: &[i64]) -> String {
    let entries = values
        .iter()
        .map(|value| {
            let bytes = value
                .to_le_bytes()
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!("        // {value}\n        vec![{bytes}],\n")
        })
        .collect::<String>();
    format!(
        "/// Test generated for harness `{path}`\n\
         /// Check for `assertion`: \"{check}\"\n\
         #[test]\n\
         fn kani_concrete_playback_check_1() {{\n\
         \x20   let concrete_vals: Vec<Vec<u8>> = vec![\n\
         {entries}\
         \x20   ];\n\
         \x20   kani::concrete_playback_run(concrete_vals, check);\n\
         }}\n",
    )
}

/// The twin: the domain package and the native unit selecting it.
pub struct Twin {
    unit: Vec<u8>,
    domain: Vec<u8>,
    /// The unit the replay compiles when it differs from the emitted one, and the clocks it replays under.
    replay_unit: Option<Vec<u8>>,
    replay_clocks: filament_contract_codegen::ReplayClocks,
    /// The source and package identity the unit is compiled under.
    identity: &'static str,
}

/// One invocation of `deposit` on account `account`, with its pre and post snapshots.
pub struct Invocation {
    reference: DocumentRef,
    documents: Vec<(DocumentRef, Vec<u8>)>,
}

/// The position of the invocation document in [`Invocation`]'s documents.
pub const INVOCATION_DOCUMENT: usize = 0;
/// The position of the pre snapshot.
pub const PRE_DOCUMENT: usize = 1;

impl Invocation {
    /// This invocation with the document at `index` edited as JSON, retaining its identity.
    pub fn edited(&self, index: usize, edit: impl FnOnce(&mut Value)) -> Self {
        let mut documents = self.documents.clone();
        let mut value: Value =
            serde_json::from_slice(&documents[index].1).expect("a JSON document");
        edit(&mut value);
        documents[index].1 = value.to_string().into_bytes();
        Self {
            reference: documents[INVOCATION_DOCUMENT].0.clone(),
            documents,
        }
    }

    /// This invocation with the bytes of the document at `index` replaced under its identity.
    pub fn replaced(&self, index: usize, bytes: &[u8]) -> Self {
        let mut documents = self.documents.clone();
        documents[index].1 = bytes.to_vec();
        Self {
            reference: self.reference.clone(),
            documents,
        }
    }

    /// This invocation with the document at `index` not provided.
    pub fn without(&self, index: usize) -> Self {
        let mut documents = self.documents.clone();
        documents.remove(index);
        Self {
            reference: self.reference.clone(),
            documents,
        }
    }
}

fn document(bytes: &[u8]) -> ProvidedDocument {
    ProvidedDocument {
        bytes: bytes.to_vec(),
    }
}

/// The `Int[min, max]` view of the bounded integer value type `type_ref` names.
fn integer_range_view(types: &[Value], type_ref: &Value) -> Option<String> {
    let declaration = types.iter().find(|ty| &ty["identity"] == type_ref)?;
    let bound = |keyword: &str| {
        declaration["constraints"]
            .as_array()?
            .iter()
            .find(|constraint| constraint["keyword"] == keyword)?["operands"]["value"]
            .as_str()?
            .parse::<i64>()
            .ok()
    };
    Some(format!("Int[{}, {}]", bound("min")?, bound("max")?))
}

impl Twin {
    /// Add an authored abstraction declaration to the checked source unit.
    pub fn with_abstraction_source(mut self, abstraction: &str) -> Self {
        let unit = String::from_utf8(self.unit).expect("native unit is UTF-8");
        let (language, body) = unit.split_once('\n').expect("fixture language header");
        let (profile, abstraction) = abstraction
            .trim_start()
            .split_once('\n')
            .expect("linked fixture has a profile and an abstraction");
        self.unit = format!("{language}\n{profile}\n{body}\n{abstraction}").into_bytes();
        self
    }

    /// Builds the twin.
    pub fn new() -> Self {
        Self::build(&model::GRANTED, &CLAUSES, 0)
    }

    /// The same frame with a subtype that inherits `Account::deposit`.
    pub fn with_inherited_account() -> Self {
        let mut twin = Self::new();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let types = domain["types"].as_array_mut().expect("types");
        let mut child = types
            .iter()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type")
            .clone();
        let child_identity = format!("ix://{PACKAGE}/ChildAccount");
        child["identity"] = json!(child_identity);
        child["displayName"] = json!(child_identity);
        child["origin"] = generated(&child_identity);
        child["supertypes"] = json!([account_type()]);
        child["fields"] = json!([]);
        child["operations"] = json!([]);
        types.push(child);
        twin.domain = domain.to_string().into_bytes();
        twin
    }

    /// `Account` inherits `audit` across two levels and redefines `balance` with a narrower type;
    /// the selected receiver view remains `Account`.
    pub fn with_two_level_inherited_fields(mut self) -> Self {
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let types = domain["types"].as_array_mut().expect("types");
        let account_index = types
            .iter()
            .position(|ty| ty["identity"] == account_type())
            .expect("account type");
        let mut account = types[account_index].clone();
        let base_identity = format!("ix://{PACKAGE}/BaseAccount");
        let middle_identity = format!("ix://{PACKAGE}/MiddleAccount");
        let mut base = account.clone();
        base["identity"] = json!(base_identity);
        base["displayName"] = json!("BaseAccount");
        base["origin"] = generated(&base_identity);
        base["operations"] = json!([]);
        base["supertypes"] = json!([]);
        for field in base["fields"].as_array_mut().expect("base fields") {
            let name = field["name"].as_str().expect("field name").to_owned();
            let identity = format!("{base_identity}/{name}");
            field["identity"] = json!(identity);
            field["origin"] = generated(&identity);
        }
        let mut middle = account.clone();
        middle["identity"] = json!(middle_identity);
        middle["displayName"] = json!("MiddleAccount");
        middle["origin"] = generated(&middle_identity);
        middle["supertypes"] = json!([base_identity]);
        middle["operations"] = json!([]);
        let narrow_range = format!("ix://{PACKAGE}/narrow_balance_range");
        let mut range = types
            .iter()
            .find(|ty| ty["identity"] == range_type("balance"))
            .expect("balance range")
            .clone();
        range["identity"] = json!(narrow_range);
        range["displayName"] = json!(narrow_range);
        range["origin"] = generated(&narrow_range);
        for constraint in range["constraints"].as_array_mut().expect("constraints") {
            let keyword = constraint["keyword"].as_str().expect("keyword").to_owned();
            constraint["identity"] = json!(format!("{narrow_range}/constraints/{keyword}"));
            constraint["origin"] = generated(&narrow_range);
            if constraint["keyword"] == "max" {
                constraint["operands"]["value"] = json!("500");
            }
        }
        types.push(range);

        let mut narrowed_balance = field(&middle_identity, "balance");
        narrowed_balance["typeRef"] = json!(narrow_range);
        narrowed_balance["redefines"] = json!(format!("{base_identity}/balance"));
        middle["fields"] = json!([narrowed_balance]);
        account["supertypes"] = json!([middle_identity]);
        account["fields"] = json!([]);
        for operation in account["operations"].as_array_mut().expect("operations") {
            for modification in operation["frame"]["modifies"]
                .as_array_mut()
                .expect("frame modifications")
            {
                if modification.as_str() == Some(&format!("{}/balance", account_type())) {
                    *modification = json!(format!("{middle_identity}/balance"));
                }
            }
        }
        types[account_index] = account;
        types.push(base);
        types.push(middle);
        self.domain = domain.to_string().into_bytes();
        let unit = String::from_utf8(self.unit).expect("native unit");
        self.unit = format!(
            "{unit}pre InheritedAuditFloor using v on Bank::Account::deposit {{ self.audit >= 0 }}\n\
             invariant InheritedAuditInvariant using v on Bank::Account at current {{ self.audit >= 0 }}\n"
        )
        .into_bytes();
        self
    }

    /// The same bank with a second model object, `Vault`, that declares its own `balance` typed
    /// `Int[0, 7]`: the fields a different object contributes under a name the clause reads.
    pub fn with_vault_declaring_balance(mut self) -> Self {
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let types = domain["types"].as_array_mut().expect("types");
        let vault_range = format!("ix://{PACKAGE}/vault_balance_range");
        let mut range = types
            .iter()
            .find(|ty| ty["identity"] == range_type("balance"))
            .expect("balance value type")
            .clone();
        range["identity"] = json!(vault_range);
        range["displayName"] = json!(vault_range);
        range["origin"] = generated(&vault_range);
        for constraint in range["constraints"].as_array_mut().expect("constraints") {
            let keyword = constraint["keyword"].as_str().expect("keyword").to_owned();
            constraint["identity"] = json!(format!("{vault_range}/constraints/{keyword}"));
            constraint["origin"] = generated(&vault_range);
            if constraint["keyword"] == "min" {
                constraint["operands"]["value"] = json!("0");
            }
            if constraint["keyword"] == "max" {
                constraint["operands"]["value"] = json!("7");
            }
        }
        let vault_identity = format!("ix://{PACKAGE}/Vault");
        let mut vault = types
            .iter()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type")
            .clone();
        vault["identity"] = json!(vault_identity);
        vault["displayName"] = json!(vault_identity);
        vault["origin"] = generated(&vault_identity);
        vault["operations"] = json!([]);
        for field in vault["fields"].as_array_mut().expect("fields") {
            let identity = format!("{vault_identity}/{}", field["name"].as_str().expect("name"));
            field["identity"] = json!(identity);
            field["origin"] = generated(&identity);
            if field["name"] == "balance" {
                field["typeRef"] = json!(vault_range);
            }
        }
        types.push(range);
        types.push(vault);
        self.domain = domain.to_string().into_bytes();
        self
    }

    /// FSL-emitted postcondition package whose operation declares one `other` parameter.
    pub fn with_deposit_parameter() -> Self {
        Self::with_deposit_declaration(true, false)
    }

    /// FSL clause over one `Int[0, 1000]` operation parameter named `other`.
    pub fn with_bounded_other_condition() -> Self {
        let mut twin = Self::with_deposit_parameter();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        deposit["params"][0]["typeRef"] = json!(range_type("balance"));
        twin.domain = domain.to_string().into_bytes();
        let source = unit_source(&[CLAUSES[0]], 0);
        twin.unit = source
            .replace("self.balance >= pre(self.balance)", "self.balance >= other")
            .into_bytes();
        twin
    }

    /// A `Bank` whose `Account` declares only `balance`, typed `Int[range]`, and a unit of the
    /// named `(name, condition)` invariants over it, in that order. The invariant fixtures of
    /// FR-024-AC-59 and FR-024-AC-64.
    pub fn with_bank_invariants(invariants: &[(&str, &str)], range: (i64, i64)) -> Self {
        let mut twin = Self::build(&["balance"], &[], 0);
        let mut document: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let types = document["types"].as_array_mut().expect("types");
        let value_type = types
            .iter_mut()
            .find(|ty| ty["identity"] == range_type("balance"))
            .expect("balance value type");
        for (keyword, value) in [("min", range.0), ("max", range.1)] {
            let bound = value_type["constraints"]
                .as_array_mut()
                .expect("constraints")
                .iter_mut()
                .find(|constraint| constraint["keyword"] == keyword)
                .expect("bound");
            bound["operands"]["value"] = json!(value.to_string());
        }
        let account = types
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        account["fields"]
            .as_array_mut()
            .expect("fields")
            .retain(|field| field["name"] != "audit");
        twin.domain = document.to_string().into_bytes();
        let mut unit = unit_source(&[], 0);
        for (name, condition) in invariants {
            unit.push_str(&format!(
                "invariant {name} using v on Bank::Account at current {{ {condition} }}\n"
            ));
        }
        twin.unit = unit.into_bytes();
        twin
    }

    /// A complete two-operation preservation fixture with an optional transfer guard.
    pub fn with_preservation_contract(transfer_precondition: &str) -> Self {
        let mut twin = Self::with_bank_invariants(
            &[
                ("NonNegative", "self.balance >= 0"),
                ("AtMostFive", "self.balance <= 5"),
            ],
            (-10, 10),
        );
        let mut document: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = document["types"]
            .as_array_mut()
            .expect("model types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account declaration");
        let transfer = account["operations"]
            .as_array_mut()
            .expect("model operations")
            .iter_mut()
            .find(|operation| operation["name"] == "transfer")
            .expect("transfer declaration");
        let amount = format!("{}/transfer/amount", account_type());
        transfer["params"] = json!([{
            "identity": amount,
            "name": "amount",
            "typeRef": range_type("balance"),
            "presence": "required",
            "nullable": false,
            "defaultKind": "none",
            "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
            "origin": generated(&amount),
        }]);
        transfer["returns"] = json!({
            "typeRef": range_type("balance"),
            "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
            "nullable": false,
        });
        twin.domain = document.to_string().into_bytes();
        let mut source = String::from_utf8(twin.unit).expect("checked fixture source");
        source.push_str("post DepositContract using v on Bank::Account::deposit { self.balance >= pre(self.balance) }\n");
        source.push_str(&format!(
            "pre TransferContract using v on Bank::Account::transfer {{ {transfer_precondition} }}\n"
        ));
        source.push_str(
            "post TransferEnsures using v on Bank::Account::transfer { self.balance >= 0 }\n",
        );
        twin.unit = source.into_bytes();
        twin
    }

    /// Give transfer an aggregate return with only an unchecked Boolean field.
    pub fn with_preservation_boolean_record(mut self) -> Self {
        let record = format!("ix://{PACKAGE}/Receipt");
        let mut flag = field(&record, "flag");
        flag["typeRef"] = json!("ix://filament/native/Boolean");
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        domain["constructs"].as_array_mut().unwrap().push(construct(
            "record_value_type",
            "filament.meaning.model.record-value-type/v1",
        ));
        let types = domain["types"].as_array_mut().unwrap();
        let account = types
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .unwrap();
        let transfer = account["operations"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|operation| operation["name"] == "transfer")
            .unwrap();
        transfer["returns"]["typeRef"] = json!(record);
        types.push(json!({
            "identity": record,
            "displayName": record,
            "kind": {"module": PACKAGE, "name": "record_value_type"},
            "roles": [],
            "origin": generated(&record),
            "constraints": [],
            "extensions": [],
            "unknownPolicy": "reject",
            "supertypes": [],
            "fields": [flag],
            "operations": [],
        }));
        self.domain = domain.to_string().into_bytes();
        self
    }

    /// Add one current, unpointed state constraint for Kani invariant preservation fixtures.
    pub fn with_preservation_constraint(mut self, condition: &str) -> Self {
        self = self.with_named_preservation_constraint("PreservationDomain", condition);
        self
    }

    /// Add a named current, unpointed state constraint for occurrence identity controls.
    pub fn with_named_preservation_constraint(mut self, name: &str, condition: &str) -> Self {
        let mut source = String::from_utf8(self.unit).expect("checked fixture source");
        source.push_str(&format!(
            "constraint {name} using v on Bank::Account at current {{ {condition} }}\n"
        ));
        self.unit = source.into_bytes();
        self
    }

    /// The `test/bank` domain package of the V2 pre/post/invariant profile: `Account` declares
    /// `balance: Int[balance]`, its operation `withdraw` takes `amount: Int[0, 100]` and its
    /// frame modifies `balance`. The unit authors a precondition, a postcondition and an
    /// invariant from the given conditions (`CanAfford`, `Debited`, `NonNegative`).
    pub fn with_withdraw_profile(
        balance: (i64, i64),
        precondition: &str,
        postcondition: &str,
        invariant: &str,
    ) -> Self {
        let mut twin = Self::with_bank_invariants(&[], balance);
        let mut document: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let types = document["types"].as_array_mut().expect("types");
        let amount_range = format!("ix://{PACKAGE}/amount_range");
        let mut range = types
            .iter()
            .find(|ty| ty["identity"] == range_type("balance"))
            .expect("balance value type")
            .clone();
        range["identity"] = json!(amount_range);
        range["displayName"] = json!(amount_range);
        range["origin"] = generated(&amount_range);
        for constraint in range["constraints"].as_array_mut().expect("constraints") {
            let keyword = constraint["keyword"].as_str().expect("keyword").to_owned();
            constraint["identity"] = json!(format!("{amount_range}/constraints/{keyword}"));
            constraint["origin"] = generated(&amount_range);
            constraint["operands"]["value"] = json!(if keyword == "min" { "0" } else { "100" });
        }
        types.push(range);
        let account = types
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let withdraw = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("operation");
        withdraw["name"] = json!("withdraw");
        withdraw["identity"] = json!(format!("{}/withdraw", account_type()));
        let identity = format!("{}/withdraw/amount", account_type());
        withdraw["params"] = json!([{
            "identity": identity,
            "name": "amount",
            "typeRef": amount_range,
            "presence": "required",
            "nullable": false,
            "defaultKind": "none",
            "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
            "origin": generated(&identity),
        }]);
        twin.domain = document.to_string().into_bytes();
        let mut unit = unit_source(&[], 0);
        for (kind, name, location, condition) in [
            ("pre", "CanAfford", "::withdraw", precondition),
            ("post", "Debited", "::withdraw", postcondition),
            ("invariant", "NonNegative", " at current", invariant),
        ] {
            unit.push_str(&format!(
                "{kind} {name} using v on Bank::Account{location} {{ {condition} }}\n"
            ));
        }
        twin.unit = unit.into_bytes();
        twin
    }

    /// The invariant replay inputs for the clause `clause` over the drawn `state_fields` of the
    /// object declaration `object_node`, the snapshot anchored at the handler `deposit`. The
    /// playback is empty: the test decodes it from a harness.
    pub fn invariant_inputs<'a>(
        &self,
        bounds: &'a std::sync::Arc<filament_exact::Bounds>,
        storage: &'a std::sync::Arc<filament_exact::StorageBudget>,
        package: &'a CheckedPackageV2,
        clause_node: &'a CheckedNodeId,
        object_node: &'a CheckedNodeId,
        clause: &str,
        state_fields: &[&str],
    ) -> InvariantReplayInputs<'a> {
        InvariantReplayInputs {
            bounds,
            storage,
            run: self.run_with_owners(
                std::sync::Arc::clone(bounds),
                std::sync::Arc::clone(storage),
            ),
            packages: self.packages(),
            package,
            clause_node,
            object_node,
            state_fields: state_fields.iter().map(|name| (*name).to_owned()).collect(),
            clause: ClauseName(fixture_identifier(clause)),
            object: StateObjectAddress {
                population: population(),
                key: "account".to_owned(),
                object_type: account_type(),
            },
            anchor: SelectedAnchor {
                kind: AnchorKind::Handler,
                name: self.handler(),
            },
            snapshot_label: DocumentLabel {
                authority: "test".to_owned(),
                identity: "twin-current".to_owned(),
            },
            playback: Vec::new(),
            unread_values: Vec::new(),
            obligation_identity: self.clause_identity(clause),
        }
    }

    /// The operation the invariant snapshot is anchored at: the first operation `Account`
    /// declares in the domain package.
    fn handler(&self) -> String {
        let document: Value = serde_json::from_slice(&self.domain).expect("domain document");
        document["types"]
            .as_array()
            .expect("types")
            .iter()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type")["operations"][0]["name"]
            .as_str()
            .expect("operation name")
            .to_owned()
    }

    /// The `contract` identity FSL's selected clause site mints for `clause`: the identity a
    /// caller supplies for a postcondition harness (FR-024-AC-71).
    pub fn clause_identity(&self, clause: &str) -> fsl_package::ObligationIdentity {
        let site = self.clause_site(clause).expect("FSL clause site");
        fsl_package::ObligationIdentity::new(
            site.node,
            None,
            u32::try_from(site.occurrence.origin().ordinal()).expect("claim ordinal"),
        )
    }

    /// The identities FSL mints for the two roles of `clause` on `deposit`: the clause site's for
    /// the `contract` role and the operation site's for the `frame` role (FR-024-AC-73).
    pub fn minted_role_identities(
        &self,
        clause: &str,
    ) -> filament_contract_codegen::StateFrameRoleIdentities {
        let frame = self
            .operation_site("deposit")
            .expect("FSL operation site")
            .obligation_identity()
            .clone();
        filament_contract_codegen::StateFrameRoleIdentities::new(
            self.clause_identity(clause),
            frame,
        )
        .expect("the clause and frame sites mint distinct identities")
    }

    /// This twin with its postcondition replaced by the invariant `BalanceNonnegative` over
    /// `condition`, so `balance` is drawn and every other field is unread (FR-024-AC-58).
    pub fn with_invariant_condition(self, condition: &str) -> Self {
        Self::invariant_from(self, condition)
    }

    /// `Account` with `balance` and an unread `audit` of the given ranges, and the invariant
    /// `BalanceNonnegative` over `condition` (FR-024-AC-69).
    pub fn with_unread_audit_invariant(
        balance: (i64, i64),
        audit: (i64, i64),
        condition: &str,
    ) -> Self {
        Self::invariant_from(Self::with_field_ranges(balance, audit), condition)
    }

    /// The invariant `BalanceNonnegative` over a twin whose unread `audit` is an unbounded
    /// integer (no `i64` accessor range).
    pub fn with_unbounded_audit_invariant() -> Self {
        Self::invariant_from(
            Self::with_field_native_type("audit", "ix://filament/native/Integer"),
            "self.balance >= 0",
        )
    }

    /// This twin with a second unread field `note`, `Int[0, 1000]`, declared after `audit`.
    pub fn with_unread_note(mut self) -> Self {
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let types = domain["types"].as_array_mut().expect("types");
        let audit_range = types
            .iter()
            .find(|ty| ty["identity"] == range_type("audit"))
            .expect("audit value type")
            .to_string()
            .replace(&range_type("audit"), &range_type("note"));
        types.push(serde_json::from_str(&audit_range).expect("note value type"));
        let account = types
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        account["fields"]
            .as_array_mut()
            .expect("fields")
            .push(field(&account_type(), "note"));
        self.domain = domain.to_string().into_bytes();
        self
    }

    /// A FSL invariant over the selected model object's bounded `balance` field.
    pub fn with_balance_invariant() -> Self {
        Self::with_balance_invariant_condition("self.balance >= 0")
    }

    /// A FSL invariant whose condition can be mutated while its declared field stays fixed.
    pub fn with_balance_invariant_condition(condition: &str) -> Self {
        Self::invariant_from(Self::build(&model::GRANTED, &[CLAUSES[0]], 0), condition)
    }

    /// An invariant whose two selected field declarations have distinct inclusive ranges.
    pub fn with_distinct_invariant_field_ranges(condition: &str) -> Self {
        Self::invariant_from(Self::with_field_ranges((-5, 10), (7, 12)), condition)
    }

    /// A FSL invariant whose read field is a selected but unbounded Integer.
    pub fn with_unbounded_balance_invariant() -> Self {
        Self::invariant_from(Self::without_balance_range(), "self.balance >= 0")
    }

    fn invariant_from(mut twin: Self, condition: &str) -> Self {
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance >= pre(self.balance) }",
            &format!(
                "invariant BalanceNonnegative using v on Bank::Account at current {{ {condition} }}"
            ),
        );
        assert_ne!(changed, source, "the invariant replaced the postcondition");
        twin.unit = changed.into_bytes();
        twin
    }

    /// The same unit with the head of the authored clause (`post BalanceNeverDrops using v on
    /// Bank::Account::deposit`) replaced by `head`.
    pub fn with_clause_head(mut self, head: &str) -> Self {
        let source = String::from_utf8(self.unit).expect("native unit");
        let changed = source.replace(
            "post BalanceNeverDrops using v on Bank::Account::deposit",
            head,
        );
        assert_ne!(changed, source, "the clause head was replaced");
        self.unit = changed.into_bytes();
        self
    }

    /// The same unit with `lines` blank lines before `anchor`, moving every later source span.
    pub fn with_blank_lines_before(mut self, anchor: &str, lines: usize) -> Self {
        let source = String::from_utf8(self.unit).expect("native unit");
        let changed = source.replacen(anchor, &format!("{}{anchor}", "\n".repeat(lines)), 1);
        assert_ne!(changed, source, "the anchor is present");
        self.unit = changed.into_bytes();
        self
    }

    /// Two FSL preconditions on different operations of `Account`, each reading one state
    /// field: `ClauseA` on `deposit` reads `balance` (range `-5..=10`) and `ClauseB` on
    /// `transfer` reads `audit` (range `50..=60`) (FR-015-AC-135).
    pub fn with_preconditions_on_two_operations() -> Self {
        let mut twin = Self::with_field_ranges((-5, 10), (50, 60));
        let source = String::from_utf8(twin.unit).expect("native unit");
        let header = source
            .lines()
            .take(3)
            .map(|line| format!("{line}\n"))
            .collect::<String>();
        twin.unit = format!(
            "{header}pre ClauseA using v on Bank::Account::deposit {{ self.balance >= 0 }}\n\
             pre ClauseB using v on Bank::Account::transfer {{ self.audit >= 55 }}\n"
        )
        .into_bytes();
        twin
    }

    /// A source-authored precondition over one bounded operation parameter and no state field.
    pub fn with_bounded_other_precondition() -> Self {
        Self::with_bounded_other_precondition_condition("other < 1000")
    }

    /// A FSL precondition reading the selected model's own integer field.
    pub fn with_balance_field_precondition() -> Self {
        let mut twin = Self::with_field_ranges((-5, 10), (50, 60));
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance >= pre(self.balance) }",
            "pre BalanceAboveFloor using v on Bank::Account::deposit { self.balance >= 0 }",
        );
        assert_ne!(
            changed, source,
            "the precondition replaced the postcondition"
        );
        twin.unit = changed.into_bytes();
        twin
    }

    /// A source-authored precondition over one bounded operation parameter and no state field.
    pub fn with_bounded_other_precondition_condition(condition: &str) -> Self {
        let mut twin = Self::with_bounded_other_condition();
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance >= other }",
            &format!("pre OtherBelowLimit using v on Bank::Account::deposit {{ {condition} }}"),
        );
        assert_ne!(
            changed, source,
            "the precondition replaced the postcondition"
        );
        twin.unit = changed.into_bytes();
        twin
    }

    /// The Boolean-result package over the one parameter `amount`, typed `Int[0, upper]`, with
    /// `result = (expression)` as the postcondition.
    pub fn with_bounded_amount_result_postcondition(upper: i64, expression: &str) -> Self {
        let mut twin =
            Self::with_bounded_amount_implication_condition(&format!("result = ({expression})"));
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let value_type = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == range_type("balance"))
            .expect("balance value type");
        let bound = value_type["constraints"]
            .as_array_mut()
            .expect("constraints")
            .iter_mut()
            .find(|constraint| constraint["keyword"] == "max")
            .expect("maximum bound");
        bound["operands"]["value"] = json!(upper.to_string());
        twin.domain = domain.to_string().into_bytes();
        twin
    }

    /// A FSL precondition over two operation parameters with different integer ranges.
    pub fn with_two_bounded_parameter_precondition() -> Self {
        Self::with_two_parameter_precondition((0, 1000), (-5, 10), "other < 1000 and offset > 0")
    }

    /// A FSL precondition `condition` over the operation parameters `other` (range `balance`)
    /// and `offset` (range `audit`).
    pub fn with_two_parameter_precondition(
        balance: (i64, i64),
        audit: (i64, i64),
        condition: &str,
    ) -> Self {
        let mut twin = Self::with_field_ranges(balance, audit);
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        let params = [
            ("other", range_type("balance")),
            ("offset", range_type("audit")),
        ]
        .into_iter()
        .map(|(name, type_ref)| {
            let identity = format!("{}/deposit/{name}", account_type());
            json!({
                "identity": identity,
                "name": name,
                "typeRef": type_ref,
                "presence": "required",
                "nullable": false,
                "defaultKind": "none",
                "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
                "origin": generated(&identity),
            })
        })
        .collect::<Vec<_>>();
        deposit["params"] = json!(params);
        twin.domain = domain.to_string().into_bytes();
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance >= pre(self.balance) }",
            &format!("pre TwoParameters using v on Bank::Account::deposit {{ {condition} }}"),
        );
        assert_ne!(
            changed, source,
            "the precondition replaced the postcondition"
        );
        twin.unit = changed.into_bytes();
        twin
    }

    /// The same FSL precondition with an unbounded second operation parameter.
    pub fn with_unbounded_second_parameter_precondition() -> Self {
        let mut twin = Self::with_two_bounded_parameter_precondition();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        deposit["params"][1]["typeRef"] = json!("ix://filament/native/Integer");
        twin.domain = domain.to_string().into_bytes();
        twin
    }

    /// The second parameter keeps a finite IR range that exceeds the `i64` harness ABI.
    pub fn with_wide_second_parameter_precondition() -> Self {
        let mut twin = Self::with_two_bounded_parameter_precondition();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let offset = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == range_type("audit"))
            .expect("offset value type");
        let maximum = offset["constraints"]
            .as_array_mut()
            .expect("constraints")
            .iter_mut()
            .find(|constraint| constraint["keyword"] == "max")
            .expect("maximum bound");
        maximum["operands"]["value"] = json!("9223372036854775808");
        twin.domain = domain.to_string().into_bytes();
        twin
    }

    /// Source-authored condition over the existing `Int[0, 1000]` parameter.
    pub fn with_bounded_amount_condition(condition: &str) -> Self {
        let mut twin = Self::with_bounded_other_condition();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        deposit["params"][0]["name"] = json!("amount");
        deposit["params"][0]["identity"] = json!(format!("{}/deposit/amount", account_type()));
        twin.domain = domain.to_string().into_bytes();
        twin.unit = unit_source(&[CLAUSES[0]], 0)
            .replace("self.balance >= pre(self.balance)", condition)
            .into_bytes();
        twin
    }

    /// The same twin with `declaration` appended to its unit source, whose header profile is
    /// replaced by the model profile an operation body needs.
    pub fn with_model_profile_declaration(mut self, declaration: &str) -> Self {
        let text = String::from_utf8(self.unit).expect("native unit");
        let mut text = text.replace("filament.value.complete/v1", "filament.model.complete/v1");
        text.push_str(declaration);
        self.unit = text.into_bytes();
        self
    }

    /// The same twin with the `amount` parameter typed by an option type over the `balance` range,
    /// the shape FSL reads as `Option<Int[...]>`.
    pub fn with_option_amount(self) -> Self {
        self.with_option_amount_over(range_type("balance"))
    }

    /// The same twin with the `amount` parameter typed by an option over `inner`, a type reference.
    pub fn with_option_amount_over(self, inner: String) -> Self {
        let option = format!("ix://{PACKAGE}/amount_option");
        let declaration = option_declaration(&option, &inner);
        self.with_amount_type(vec![], vec![declaration], option)
    }

    /// The same twin with `amount` typed by an option over a declared, unconstrained value type
    /// of the given `scalar` family (for example `"string"`).
    pub fn with_scalar_option_amount(self, scalar: &str) -> Self {
        let payload = format!("ix://{PACKAGE}/scalar_payload");
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let mut declaration = domain["types"]
            .as_array()
            .expect("types")
            .iter()
            .find(|ty| ty["identity"] == range_type("balance"))
            .expect("balance value type")
            .clone();
        declaration["identity"] = json!(payload);
        declaration["displayName"] = json!(payload);
        declaration["origin"] = generated(&payload);
        declaration["scalar"] = json!(scalar);
        let constraints = if scalar == "string" {
            json!([
                {"keyword":"minLength", "operands":{"value":0}, "appliesTo":payload},
                {"keyword":"maxLength", "operands":{"value":8}, "appliesTo":payload},
                {"keyword":"format", "operands":{"name":"text-profile:nfc"}, "appliesTo":payload},
            ])
        } else {
            json!([])
        };
        declaration["constraints"] = constraints;
        for constraint in declaration["constraints"]
            .as_array_mut()
            .expect("constraints")
        {
            let keyword = constraint["keyword"].as_str().expect("keyword").to_owned();
            constraint["identity"] = json!(format!("{payload}/constraints/{keyword}"));
            constraint["diagnosticCode"] = json!(format!("text.{keyword}"));
            constraint["origin"] = generated(&payload);
        }
        domain["types"]
            .as_array_mut()
            .expect("types")
            .push(declaration);
        let mut twin = self;
        twin.domain = domain.to_string().into_bytes();
        twin.with_option_amount_over(payload)
    }

    /// The same twin with the `amount` parameter typed `Option<Option<inner>>`.
    pub fn with_nested_option_amount(self) -> Self {
        let inner = format!("ix://{PACKAGE}/inner_option");
        let outer = format!("ix://{PACKAGE}/amount_option");
        let declarations = vec![
            option_declaration(&inner, &range_type("balance")),
            option_declaration(&outer, &inner),
        ];
        self.with_amount_type(vec![], declarations, outer)
    }

    /// The same twin with the `amount` parameter typed by an option over a record `Pair` of the
    /// given `(field, type reference)` members, the composite option of FR-054-AC-8.
    pub fn with_record_option_amount_of(self, members: &[(&str, String)]) -> Self {
        let record = format!("ix://{PACKAGE}/Pair");
        let option = format!("ix://{PACKAGE}/pair_option");
        let member = |name: &str, type_ref: &String| {
            let mut member = field(&record, name);
            member["typeRef"] = json!(type_ref);
            member
        };
        let declarations = vec![
            json!({
                "identity": record,
                "displayName": record,
                "kind": {"module": PACKAGE, "name": "record_value_type"},
                "roles": [],
                "origin": generated(&record),
                "constraints": [],
                "extensions": [],
                "unknownPolicy": "reject",
                "supertypes": [],
                "fields": members.iter().map(|(name, type_ref)| member(name, type_ref)).collect::<Vec<_>>(),
                "operations": [],
            }),
            option_declaration(&option, &record),
        ];
        self.with_amount_type(
            vec![construct(
                "record_value_type",
                "filament.meaning.model.record-value-type/v1",
            )],
            declarations,
            option,
        )
    }

    /// The composite option of FR-054-AC-8: a record of `n: Int[balance range]` and `flag: Boolean`.
    pub fn with_record_option_amount(self) -> Self {
        self.with_record_option_amount_of(&[
            ("n", range_type("balance")),
            ("flag", "ix://filament/native/Boolean".to_owned()),
        ])
    }

    pub fn with_tuple_option_amount(self) -> Self {
        self.with_tuple_option_amount_positions([
            range_type("balance"),
            "ix://filament/native/Boolean".to_owned(),
        ])
    }

    /// An option tuple whose equal-typed positions expose tuple-order mistakes in Kani.
    pub fn with_boolean_tuple_option_amount(self) -> Self {
        self.with_tuple_option_amount_positions([
            "ix://filament/native/Boolean".to_owned(),
            "ix://filament/native/Boolean".to_owned(),
        ])
    }

    /// A plain tuple parameter whose equal-typed positions expose tuple-order mistakes in Kani.
    pub fn with_boolean_tuple_amount(self) -> Self {
        let tuple = format!("ix://{PACKAGE}/Duo");
        let mut shape = construct(
            "tuple_value_type",
            "filament.meaning.model.tuple-value-type/v1",
        );
        shape["construct"]["shape"] = json!("tuple");
        shape["construct"]["members"] = json!({"positions": "required"});
        let positions = [
            "ix://filament/native/Boolean",
            "ix://filament/native/Boolean",
        ]
        .into_iter()
        .enumerate()
        .map(|(index, type_ref)| {
            let identity = format!("{tuple}/p{index}");
            json!({"identity": identity, "origin": generated(&identity), "typeRef": type_ref})
        })
        .collect::<Vec<_>>();
        self.with_amount_type(
            vec![shape],
            vec![json!({
                "identity": tuple.clone(), "displayName": tuple.clone(),
                "kind": {"module": PACKAGE, "name": "tuple_value_type"},
                "roles": [], "origin": generated(&tuple), "constraints": [],
                "extensions": [], "unknownPolicy": "reject",
                "positions": positions,
            })],
            tuple,
        )
    }

    /// A plain bounded-integer tuple parameter linked to an i32 Rust ABI.
    pub fn with_integer_tuple_amount(self) -> Self {
        let tuple = format!("ix://{PACKAGE}/IntegerDuo");
        let mut shape = construct(
            "tuple_value_type",
            "filament.meaning.model.tuple-value-type/v1",
        );
        shape["construct"]["shape"] = json!("tuple");
        shape["construct"]["members"] = json!({"positions": "required"});
        let positions = (0..2)
            .map(|index| {
                let identity = format!("{tuple}/p{index}");
                json!({
                    "identity": identity,
                    "origin": generated(&identity),
                    "typeRef": range_type("balance"),
                })
            })
            .collect::<Vec<_>>();
        self.with_amount_type(
            vec![shape],
            vec![json!({
                "identity": tuple.clone(), "displayName": tuple,
                "kind": {"module": PACKAGE, "name": "tuple_value_type"},
                "roles": [], "origin": generated(&tuple), "constraints": [],
                "extensions": [], "unknownPolicy": "reject",
                "positions": positions,
            })],
            tuple,
        )
    }

    /// A tuple-valued `balance` field for tuple projection from current and pre-state.
    pub fn with_integer_tuple_balance(mut self) -> Self {
        let tuple = format!("ix://{PACKAGE}/BalancePair");
        let mut shape = construct(
            "tuple_value_type",
            "filament.meaning.model.tuple-value-type/v1",
        );
        shape["construct"]["shape"] = json!("tuple");
        shape["construct"]["members"] = json!({"positions": "required"});
        let positions = (0..2)
            .map(|index| {
                let identity = format!("{tuple}/p{index}");
                json!({
                    "identity": identity,
                    "origin": generated(&identity),
                    "typeRef": range_type("balance"),
                })
            })
            .collect::<Vec<_>>();
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        domain["constructs"]
            .as_array_mut()
            .expect("constructs")
            .push(shape);
        let types = domain["types"].as_array_mut().expect("types");
        types.push(json!({
            "identity": tuple,
            "displayName": tuple,
            "kind": {"module": PACKAGE, "name": "tuple_value_type"},
            "roles": [],
            "origin": generated(&tuple),
            "constraints": [],
            "extensions": [],
            "unknownPolicy": "reject",
            "positions": positions,
        }));
        let account = types
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let balance = account["fields"]
            .as_array_mut()
            .expect("fields")
            .iter_mut()
            .find(|field| field["name"] == "balance")
            .expect("balance field");
        balance["typeRef"] = json!(tuple);
        self.domain = domain.to_string().into_bytes();
        self.unit = unit_source(&[CLAUSES[0]], 0)
            .replace(
                "self.balance >= pre(self.balance)",
                "self.balance[0] >= pre(self.balance)[0] and self.balance[1] >= pre(self.balance)[1]",
            )
            .into_bytes();
        self
    }

    /// A wrong-position tuple-state projection control. The current tuple positions are crossed
    /// with the pre-state positions while keeping the same checked tuple declaration.
    pub fn with_integer_tuple_balance_swapped(mut self) -> Self {
        let source = String::from_utf8(self.unit).expect("native unit");
        let changed = source.replace(
            "self.balance[0] >= pre(self.balance)[0] and self.balance[1] >= pre(self.balance)[1]",
            "self.balance[1] >= pre(self.balance)[0] and self.balance[0] >= pre(self.balance)[1]",
        );
        assert_ne!(changed, source, "the tuple-state positions were swapped");
        self.unit = changed.into_bytes();
        self
    }

    fn with_tuple_option_amount_positions(self, member_types: [String; 2]) -> Self {
        let tuple = format!("ix://{PACKAGE}/Duo");
        let option = format!("ix://{PACKAGE}/duo_option");
        let mut shape = construct(
            "tuple_value_type",
            "filament.meaning.model.tuple-value-type/v1",
        );
        shape["construct"]["shape"] = json!("tuple");
        shape["construct"]["members"] = json!({"positions": "required"});
        let positions = member_types
            .into_iter()
            .enumerate()
            .map(|(index, type_ref)| {
                let identity = format!("{tuple}/p{index}");
                json!({"identity": identity, "origin": generated(&identity), "typeRef": type_ref})
            })
            .collect::<Vec<_>>();
        let declarations = vec![
            json!({
                "identity": tuple, "displayName": tuple,
                "kind": {"module": PACKAGE, "name": "tuple_value_type"},
                "roles": [], "origin": generated(&tuple), "constraints": [],
                "extensions": [], "unknownPolicy": "reject",
                "positions": positions,
            }),
            option_declaration(&option, &tuple),
        ];
        self.with_amount_type(vec![shape], declarations, option)
    }

    /// The tuple Option fixture with a wide, declaration-ordered set of bounded integer positions.
    #[allow(dead_code)]
    pub fn with_wide_tuple_option_amount(self, width: usize) -> Self {
        assert!(width >= 2, "the wide tuple needs multiple positions");
        let tuple = format!("ix://{PACKAGE}/Duo");
        let option = format!("ix://{PACKAGE}/duo_option");
        let mut shape = construct(
            "tuple_value_type",
            "filament.meaning.model.tuple-value-type/v1",
        );
        shape["construct"]["shape"] = json!("tuple");
        shape["construct"]["members"] = json!({"positions": "required"});
        let positions = (0..width)
            .map(|index| {
                let identity = format!("{tuple}/p{index}");
                json!({
                    "identity": identity,
                    "origin": generated(&identity),
                    "typeRef": range_type("balance"),
                })
            })
            .collect::<Vec<_>>();
        let declarations = vec![
            json!({
                "identity": tuple, "displayName": tuple,
                "kind": {"module": PACKAGE, "name": "tuple_value_type"},
                "roles": [], "origin": generated(&tuple), "constraints": [],
                "extensions": [], "unknownPolicy": "reject",
                "positions": positions,
            }),
            option_declaration(&option, &tuple),
        ];
        self.with_amount_type(vec![shape], declarations, option)
    }

    /// The same selected tuple option plus a distinct tuple declaration with the same leaves.
    pub fn with_same_layout_foreign_tuple(mut self) -> Self {
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let selected = format!("ix://{PACKAGE}/Duo");
        let foreign = format!("ix://{PACKAGE}/OtherDuo");
        let types = domain["types"].as_array_mut().expect("types");
        let mut declaration = types
            .iter()
            .find(|ty| ty["identity"] == selected)
            .cloned()
            .expect("selected tuple declaration");
        declaration["identity"] = json!(foreign);
        declaration["displayName"] = json!(foreign);
        for position in declaration["positions"].as_array_mut().expect("positions") {
            let index = position["identity"]
                .as_str()
                .and_then(|identity| identity.rsplit('/').next())
                .expect("position suffix")
                .to_owned();
            let identity = format!("{foreign}/{index}");
            position["identity"] = json!(identity);
            position["origin"] = generated(&identity);
        }
        types.push(declaration);
        self.domain = domain.to_string().into_bytes();
        self
    }

    /// Give `amount` a nominal union whose first case has the selected payload type.
    pub fn with_union_amount(self, payload: &str) -> Self {
        self.with_union_payloads(payload, None, false)
    }

    fn with_union_payloads(mut self, payload: &str, second: Option<&str>, returns: bool) -> Self {
        let identity = format!("ix://{PACKAGE}/Kind");
        let mut shape = construct("variant_type", "filament.meaning.model.variant-type/v1");
        shape["construct"]["shape"] = json!("enumeration");
        shape["construct"]["members"] = json!({"variants": "required"});
        let mut cases = ["A", "B", "C"].map(|name| {
            json!({
                "identity": format!("ix://{PACKAGE}/variant/Kind-{name}"),
                "name": name,
                "origin": {"source": {
                    "sourceIdentity": format!("ix://{PACKAGE}/spec"),
                    "path": "tests/state_frame_support/native_twin.rs",
                    "startLine": line!(),
                    "startColumn": column!(),
                }},
            })
        });
        cases[0]["payloadType"] = json!(payload);
        if let Some(second) = second {
            cases[1]["payloadType"] = json!(second);
        }
        let declaration = json!({
            "identity": identity,
            "displayName": identity,
            "kind": {"module": PACKAGE, "name": "variant_type"},
            "roles": [],
            "origin": generated(&identity),
            "constraints": [],
            "extensions": [],
            "unknownPolicy": "reject",
            "supertypes": [],
            "variants": cases,
        });
        if returns {
            let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
            domain["constructs"].as_array_mut().unwrap().push(shape);
            let types = domain["types"].as_array_mut().unwrap();
            let deposit = types
                .iter_mut()
                .find(|ty| ty["identity"] == account_type())
                .unwrap()["operations"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|operation| operation["name"] == "deposit")
                .unwrap();
            deposit["returns"]["typeRef"] = json!(identity);
            types.push(declaration);
            self.domain = domain.to_string().into_bytes();
            self
        } else {
            self.with_amount_type(vec![shape], vec![declaration], identity)
        }
    }

    /// Use the positive bounded audit domain for A and Boolean for B.
    pub fn with_finite_payload_union(self, returns: bool) -> Self {
        let mut twin = self.with_union_payloads(
            &range_type("audit"),
            Some("ix://filament/native/Boolean"),
            returns,
        );
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let audit = domain["types"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|ty| ty["identity"] == range_type("audit"))
            .unwrap();
        let minimum = audit["constraints"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|bound| bound["keyword"] == "min")
            .unwrap();
        minimum["operands"]["value"] = json!("1");
        twin.domain = domain.to_string().into_bytes();
        twin
    }

    pub fn with_same_payload_union_argument(self) -> Self {
        self.with_amount_type(Vec::new(), Vec::new(), format!("ix://{PACKAGE}/Kind"))
    }

    pub fn integer_field_view(&self, name: &str) -> String {
        let document: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let Some(types) = document["types"].as_array() else {
            return String::new();
        };
        // The nearest declaration wins: an inherited field is declared on a supertype.
        let mut declaring = types.iter().find(|ty| ty["identity"] == account_type());
        let mut field = None;
        while let Some(ty) = declaring {
            field = ty["fields"]
                .as_array()
                .and_then(|fields| fields.iter().find(|field| field["name"] == name));
            if field.is_some() {
                break;
            }
            let parent = &ty["supertypes"][0];
            declaring = types.iter().find(|ty| &ty["identity"] == parent);
        }
        field
            .and_then(|field| integer_range_view(types, &field["typeRef"]))
            .map_or_else(String::new, |view| format!(" means {view}"))
    }

    /// The `result means` clause an abstraction writes after the parameters of `operation`, or
    /// nothing when the operation declares no bounded integer result.
    #[allow(dead_code)]
    pub fn operation_result_view(&self, operation: &str) -> String {
        let document: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let Some(types) = document["types"].as_array() else {
            return String::new();
        };
        types
            .iter()
            .find(|ty| ty["identity"] == account_type())
            .and_then(|account| account["operations"].as_array())
            .and_then(|operations| operations.iter().find(|op| op["name"] == operation))
            .and_then(|found| integer_range_view(types, &found["returns"]["typeRef"]))
            .map_or_else(String::new, |view| format!(" result means {view}"))
    }

    /// Whether FSL requires `means` on the first operation parameter: a scalar value type, or an
    /// option of one, carries its meaning in the view; records, tuples and enumerations carry it
    /// in their model type.
    #[allow(dead_code)]
    pub fn amount_needs_view(&self) -> bool {
        self.needs_parameter_view("deposit")
    }

    /// The `means` clause an abstraction writes for the first parameter of `operation`, or
    /// nothing when FSL takes the meaning from the model type.
    #[allow(dead_code)]
    pub fn operation_parameter_view(&self, operation: &str) -> String {
        if self.needs_parameter_view(operation) {
            format!(" means {}", self.parameter_view(operation))
        } else {
            String::new()
        }
    }

    fn needs_parameter_view(&self, name: &str) -> bool {
        let document: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let types = document["types"].as_array().expect("domain types");
        let declaration_of = |identity: &Value| types.iter().find(|ty| &ty["identity"] == identity);
        let mut declaration = declaration_of(&json!(account_type()))
            .and_then(|account| account["operations"].as_array())
            .and_then(|operations| operations.iter().find(|op| op["name"] == name))
            .and_then(|operation| operation["params"].as_array())
            .and_then(|parameters| parameters.first())
            .and_then(|parameter| declaration_of(&parameter["typeRef"]));
        while let Some(current) = declaration {
            if current["kind"] != "option" {
                // FSL takes the meaning of a record or tuple from its model type.
                return current["kind"]["name"] == "value_type" && current["scalar"].is_string();
            }
            declaration = declaration_of(&current["inner"]);
        }
        false
    }

    /// The authored FSL value type for the first operation parameter of this fixture.
    pub fn amount_parameter_view(&self) -> String {
        self.parameter_view("deposit")
    }

    fn parameter_view(&self, name: &str) -> String {
        let document: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let types = document["types"].as_array().expect("domain types");
        let account = types
            .iter()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let type_ref = account["operations"]
            .as_array()
            .and_then(|operations| {
                operations
                    .iter()
                    .find(|operation| operation["name"] == name)
            })
            .and_then(|operation| operation["params"].as_array())
            .and_then(|parameters| parameters.first())
            .and_then(|parameter| parameter["typeRef"].as_str())
            .expect("operation parameter type");
        fn view(type_ref: &str, types: &[Value]) -> String {
            let declaration = types
                .iter()
                .find(|ty| ty["identity"] == type_ref)
                .expect("parameter value type declaration");
            if declaration["kind"] == "option" {
                return format!(
                    "Option<{}>",
                    view(
                        declaration["inner"].as_str().expect("option inner type"),
                        types,
                    )
                );
            }
            let bound = |keyword: &str| {
                declaration["constraints"]
                    .as_array()?
                    .iter()
                    .find(|constraint| constraint["keyword"] == keyword)?["operands"]["value"]
                    .as_i64()
                    .or_else(|| {
                        declaration["constraints"]
                            .as_array()?
                            .iter()
                            .find(|constraint| constraint["keyword"] == keyword)?["operands"]
                            ["value"]
                            .as_str()?
                            .parse::<i64>()
                            .ok()
                    })
            };
            if declaration["scalar"] == "string" {
                let minimum = bound("minLength").expect("text minimum");
                let maximum = bound("maxLength").expect("text maximum");
                let profile = declaration["constraints"]
                    .as_array()
                    .and_then(|constraints| {
                        constraints
                            .iter()
                            .find(|constraint| constraint["keyword"] == "format")
                    })
                    .and_then(|constraint| constraint["operands"]["name"].as_str())
                    .and_then(|name| name.strip_prefix("text-profile:"))
                    .expect("text profile");
                return format!("Text[{minimum}, {maximum}; {profile}]");
            }
            let minimum = bound("min").expect("integer minimum");
            let maximum = bound("max").expect("integer maximum");
            format!("Int[{minimum}, {maximum}]")
        }
        view(type_ref, types)
    }

    /// Add a second operation parameter of type Option over the balance range.
    pub fn with_additional_option_parameter(self) -> Self {
        self.with_other_parameter(true)
    }

    /// Add a second operation parameter of the balance range.
    pub fn with_additional_integer_parameter(self) -> Self {
        self.with_other_parameter(false)
    }

    fn with_other_parameter(mut self, optional: bool) -> Self {
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let types = domain["types"].as_array_mut().expect("types");
        let other_type = if optional {
            let option = format!("ix://{PACKAGE}/other_option");
            types.push(option_declaration(&option, &range_type("balance")));
            option
        } else {
            range_type("balance")
        };
        let account = types
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let operation = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit");
        let parameters = operation["params"].as_array_mut().expect("parameters");
        let mut other = parameters[0].clone();
        other["name"] = json!("other");
        other["identity"] = json!(format!("{}/deposit/other", account_type()));
        other["typeRef"] = json!(other_type);
        parameters.push(other);
        self.domain = domain.to_string().into_bytes();
        self
    }

    /// The same twin with `amount` typed by a record `Pair` whose member `f` holds the `balance`
    /// range, or an option over it when `option_typed`, with optional presence (`f?`) when
    /// `optional`.
    pub fn with_record_field_amount(self, optional: bool, option_typed: bool) -> Self {
        let record = format!("ix://{PACKAGE}/Pair");
        let option = format!("ix://{PACKAGE}/field_option");
        let mut member = field(&record, "f");
        member["typeRef"] = json!(if option_typed {
            option.clone()
        } else {
            range_type("balance")
        });
        member["presence"] = json!(if optional { "optional" } else { "required" });
        let mut declarations = vec![json!({
            "identity": record,
            "displayName": record,
            "kind": {"module": PACKAGE, "name": "record_value_type"},
            "roles": [],
            "origin": generated(&record),
            "constraints": [],
            "extensions": [],
            "unknownPolicy": "reject",
            "supertypes": [],
            "fields": [member],
            "operations": [],
        })];
        if option_typed {
            declarations.push(option_declaration(&option, &range_type("balance")));
        }
        self.with_amount_type(
            vec![construct(
                "record_value_type",
                "filament.meaning.model.record-value-type/v1",
            )],
            declarations,
            record,
        )
    }

    /// Declare `constructs` and `declarations` in the domain package and type `amount` by `type_ref`.
    fn with_amount_type(
        mut self,
        constructs: Vec<Value>,
        declarations: Vec<Value>,
        type_ref: String,
    ) -> Self {
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        domain["constructs"]
            .as_array_mut()
            .expect("constructs")
            .extend(constructs);
        let types = domain["types"].as_array_mut().expect("types");
        types.extend(declarations);
        let account = types
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        deposit["params"][0]["typeRef"] = json!(type_ref);
        self.domain = domain.to_string().into_bytes();
        self
    }

    /// The same twin with the `balance` range, which types the `amount` parameter, ending at `maximum`.
    pub fn with_amount_maximum(mut self, maximum: i64) -> Self {
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let range = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == range_type("balance"))
            .expect("balance value type");
        let bound = range["constraints"]
            .as_array_mut()
            .expect("constraints")
            .iter_mut()
            .find(|constraint| constraint["keyword"] == "max")
            .expect("maximum bound");
        bound["operands"]["value"] = json!(maximum.to_string());
        self.domain = domain.to_string().into_bytes();
        self
    }

    /// The original guarded arithmetic condition with the same declared bounds.
    pub fn with_bounded_amount_implication() -> Self {
        Self::with_bounded_amount_implication_condition(
            "result = (amount < 1000 implies amount + 1 <= 1000)",
        )
    }

    /// The same Boolean-result package with `condition` as the postcondition body.
    pub fn with_bounded_amount_implication_condition(condition: &str) -> Self {
        let mut twin = Self::with_bounded_amount_condition(condition);
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        deposit["returns"] = json!({
            "typeRef": "ix://filament/native/Boolean",
            "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
            "nullable": false,
        });
        twin.domain = domain.to_string().into_bytes();
        twin
    }

    /// FSL-emitted postcondition package whose operation declares a Boolean result.
    pub fn with_deposit_result() -> Self {
        Self::with_deposit_declaration(false, true)
    }

    /// FSL postcondition whose condition reads the Boolean value returned by the subject.
    pub fn with_boolean_result_postcondition(condition: &str) -> Self {
        let mut twin = Self::with_deposit_result();
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance >= pre(self.balance) }",
            &format!("post DepositResult using v on Bank::Account::deposit {{ {condition} }}"),
        );
        assert_ne!(
            changed, source,
            "the Boolean result replaced the field clause"
        );
        twin.unit = changed.into_bytes();
        twin
    }

    /// A Boolean result and one declared Boolean operation parameter.
    pub fn with_boolean_result_parameter_postcondition() -> Self {
        let mut twin = Self::with_deposit_declaration(true, true);
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance >= pre(self.balance) }",
            "post DepositResult using v on Bank::Account::deposit { result = other }",
        );
        assert_ne!(
            changed, source,
            "the Boolean result replaced the field clause"
        );
        twin.unit = changed.into_bytes();
        twin
    }

    /// FSL postcondition over a bounded operation result and no parameters.
    pub fn with_bounded_result_postcondition() -> Self {
        Self::with_bounded_result_postcondition_condition("result >= 0")
    }

    /// FSL postcondition over a bounded operation result with a caller-selected predicate.
    pub fn with_bounded_result_postcondition_condition(condition: &str) -> Self {
        let mut twin = Self::with_deposit_declaration(false, true);
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        deposit["returns"]["typeRef"] = json!(range_type("balance"));
        twin.domain = domain.to_string().into_bytes();
        let source = unit_source(&[CLAUSES[0]], 0);
        let changed = source.replace(
            "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance >= pre(self.balance) }",
            &format!("post DepositResult using v on Bank::Account::deposit {{ {condition} }}"),
        );
        assert_ne!(
            changed, source,
            "the result postcondition replaced the field clause"
        );
        twin.unit = changed.into_bytes();
        twin
    }

    /// A declared Integer result with no finite selected model domain.
    pub fn with_unbounded_result_postcondition() -> Self {
        let mut twin = Self::with_bounded_result_postcondition();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        deposit["returns"]["typeRef"] = json!("ix://filament/native/Integer");
        twin.domain = domain.to_string().into_bytes();
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "post DepositResult using v on Bank::Account::deposit { result >= 0 }",
            "post DepositResult using v on Bank::Account::deposit { true }",
        );
        assert_ne!(
            changed, source,
            "the unbounded result no longer enters a comparison"
        );
        twin.unit = changed.into_bytes();
        twin
    }

    /// A result postcondition whose two declared parameters have a different draw order.
    pub fn with_two_parameter_result_postcondition() -> Self {
        let mut twin = Self::with_two_bounded_parameter_precondition();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        deposit["returns"] = json!({
            "typeRef": range_type("balance"),
            "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
            "nullable": false,
        });
        twin.domain = domain.to_string().into_bytes();
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "pre TwoParameters using v on Bank::Account::deposit { other < 1000 and offset > 0 }",
            "post ResultWithParameters using v on Bank::Account::deposit { result >= other }",
        );
        assert_ne!(
            changed, source,
            "the result postcondition replaced the precondition"
        );
        twin.unit = changed.into_bytes();
        twin
    }

    /// FSL postcondition with a bounded result and parameter, but no result read.
    pub fn with_unused_bounded_result_postcondition() -> Self {
        let mut twin = Self::with_bounded_other_condition();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        deposit["returns"] = json!({
            "typeRef": range_type("balance"),
            "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
            "nullable": false,
        });
        twin.domain = domain.to_string().into_bytes();
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance >= other }",
            "post DepositParameter using v on Bank::Account::deposit { other < 1000 }",
        );
        assert_ne!(
            changed, source,
            "the parameter clause replaced the field clause"
        );
        twin.unit = changed.into_bytes();
        twin
    }

    fn with_deposit_declaration(parameter: bool, result: bool) -> Self {
        let mut twin = Self::new();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let account = domain["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let deposit = account["operations"]
            .as_array_mut()
            .expect("operations")
            .iter_mut()
            .find(|operation| operation["name"] == "deposit")
            .expect("deposit operation");
        if parameter {
            let identity = format!("{}/deposit/other", account_type());
            deposit["params"] = json!([{
                "identity": identity,
                "name": "other",
                "typeRef": "ix://filament/native/Boolean",
                "presence": "required",
                "nullable": false,
                "defaultKind": "none",
                "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
                "origin": generated(&identity),
            }]);
        }
        if result {
            deposit["returns"] = json!({
                "typeRef": "ix://filament/native/Boolean",
                "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
                "nullable": false,
            });
        }
        twin.domain = domain.to_string().into_bytes();
        twin.unit = unit_source(&CLAUSES, 0).into_bytes();
        twin
    }

    fn with_field_native_type(name: &str, type_ref: &str) -> Self {
        let mut twin = Self::new();
        let mut domain: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        let types = domain["types"].as_array_mut().expect("types");
        types.retain(|ty| ty["identity"] != range_type(name));
        let account = types
            .iter_mut()
            .find(|ty| ty["identity"] == account_type())
            .expect("account type");
        let field = account["fields"]
            .as_array_mut()
            .expect("fields")
            .iter_mut()
            .find(|field| field["name"] == name)
            .expect("field");
        field["typeRef"] = json!(type_ref);
        twin.domain = domain.to_string().into_bytes();
        twin.unit = unit_source(&[CLAUSES[0]], 0).into_bytes();
        twin
    }

    /// A twin whose present, unread `audit` field is Boolean, with no `i64` range.
    pub fn without_audit_range() -> Self {
        Self::with_field_native_type("audit", "ix://filament/native/Boolean")
    }

    /// A current invariant over the original Boolean audit field.
    pub fn with_boolean_audit_invariant(condition: &str) -> Self {
        let mut twin = Self::without_audit_range();
        let mut source = String::from_utf8(twin.unit).expect("native unit");
        source.push_str(&format!(
            "invariant AuditCondition using v on Bank::Account at current {{ {condition} }}\n"
        ));
        twin.unit = source.into_bytes();
        twin
    }

    /// A selected model whose `balance` field is an unbounded integer.
    pub fn without_balance_range() -> Self {
        Self::with_field_native_type("balance", "ix://filament/native/Integer")
    }

    /// Both clauses over a selected model whose `audit` field is an unbounded integer.
    pub fn with_unbounded_audit_clause() -> Self {
        let mut twin = Self::with_field_native_type("audit", "ix://filament/native/Integer");
        twin.unit = unit_source(
            &[
                CLAUSES[0],
                CLAUSES[1],
                ("BalanceAlso", "deposit", "balance"),
            ],
            0,
        )
        .into_bytes();
        let source = String::from_utf8(twin.unit).expect("native unit");
        let changed = source.replace(
            "post BalanceAlso using v on Bank::Account::deposit { self.balance >= pre(self.balance) }",
            "post BalanceAlso using v on Bank::Account::deposit { self.balance > pre(self.balance) }",
        );
        assert_ne!(changed, source, "the third clause has a distinct operator");
        twin.unit = changed.into_bytes();
        twin
    }

    /// A selected frame whose one postcondition has an unsupported negated comparison.
    pub fn with_negated_balance_clause() -> Self {
        let mut twin = Self::build(&model::GRANTED, &[CLAUSES[0]], 0);
        let source = String::from_utf8(twin.unit).expect("native unit");
        twin.unit = source
            .replace(
                "self.balance >= pre(self.balance)",
                "not (self.balance >= pre(self.balance))",
            )
            .into_bytes();
        twin
    }

    /// A selected FSL postcondition with one alternate Boolean balance expression.
    pub fn with_balance_condition(condition: &str) -> Self {
        Self::build(&model::GRANTED, &[CLAUSES[0]], 0).balance_condition(condition)
    }

    /// A source-authored balance comparison over a model-declared inclusive range.
    pub fn with_balance_condition_in_range(condition: &str, range: (i64, i64)) -> Self {
        Self::with_field_ranges(range, model::FIELDS[1].1).balance_condition(condition)
    }

    fn balance_condition(mut self, condition: &str) -> Self {
        let source = String::from_utf8(self.unit).expect("native unit");
        let changed = source.replace("self.balance >= pre(self.balance)", condition);
        assert_ne!(changed, source, "the balance condition changed");
        self.unit = changed.into_bytes();
        self
    }

    /// A bounded literal comparison and an independent clause in one FSL unit.
    pub fn with_literal_narrow_and_sibling() -> Self {
        let mut twin = Self::build(
            &model::GRANTED,
            &[CLAUSES[0], ("SpareA", "deposit", "balance")],
            0,
        );
        let source = String::from_utf8(twin.unit).expect("native unit");
        let original = "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance >= pre(self.balance) }";
        let narrowed =
            "post BalanceNeverDrops using v on Bank::Account::deposit { self.balance = 0 }";
        let source = source.replace(original, narrowed);
        assert!(
            source.contains(narrowed),
            "the bounded literal clause changed"
        );
        twin.unit = source.into_bytes();
        twin
    }

    /// Four clauses of one operation with distinct checked node identities for item validation.
    pub fn with_distinct_balance_clauses() -> Self {
        let mut twin = Self::build(
            &model::GRANTED,
            &[
                CLAUSES[0],
                ("SpareA", "deposit", "balance"),
                ("SpareB", "deposit", "balance"),
                ("SpareC", "deposit", "balance"),
            ],
            0,
        );
        let mut source = String::from_utf8(twin.unit).expect("native unit");
        for (name, operator) in [("SpareA", ">"), ("SpareB", "<"), ("SpareC", "<=")] {
            let original = format!(
                "post {name} using v on Bank::Account::deposit {{ self.balance >= pre(self.balance) }}"
            );
            let changed = format!(
                "post {name} using v on Bank::Account::deposit {{ self.balance {operator} pre(self.balance) }}"
            );
            let updated = source.replace(&original, &changed);
            assert_ne!(updated, source, "{name} is a distinct clause");
            source = updated;
        }
        twin.unit = source.into_bytes();
        twin
    }

    /// Four admitted postconditions with distinct implication counts for one coverage census.
    pub fn with_mixed_coverage_clauses() -> Self {
        let mut twin = Self::build(
            &model::GRANTED,
            &[
                CLAUSES[0],
                ("SpareA", "deposit", "balance"),
                ("SpareB", "deposit", "balance"),
                ("SpareC", "deposit", "balance"),
            ],
            0,
        );
        let mut source = String::from_utf8(twin.unit).expect("native unit");
        for (name, condition) in [
            (
                "BalanceNeverDrops",
                "self.balance >= 0 implies self.balance <= 1000",
            ),
            (
                "SpareA",
                "self.balance >= 0 implies (self.balance <= 1000 implies self.balance >= pre(self.balance))",
            ),
            ("SpareB", "self.balance < pre(self.balance)"),
            ("SpareC", "self.balance <= pre(self.balance)"),
        ] {
            let original = format!(
                "post {name} using v on Bank::Account::deposit {{ self.balance >= pre(self.balance) }}"
            );
            let changed =
                format!("post {name} using v on Bank::Account::deposit {{ {condition} }}");
            let updated = source.replace(&original, &changed);
            assert_ne!(updated, source, "{name} condition changed");
            source = updated;
        }
        twin.unit = source.into_bytes();
        twin
    }

    /// One selected model whose two declared fields have deliberately different bounds.
    pub fn with_field_ranges(balance: (i64, i64), audit: (i64, i64)) -> Self {
        let mut twin = Self::build(&["balance"], &[CLAUSES[0]], 0);
        let mut document: Value = serde_json::from_slice(&twin.domain).expect("domain document");
        for (name, (lower, upper)) in [("balance", balance), ("audit", audit)] {
            let value_type = document["types"]
                .as_array_mut()
                .expect("types")
                .iter_mut()
                .find(|ty| ty["identity"] == range_type(name))
                .expect("field value type");
            for (keyword, value) in [("min", lower), ("max", upper)] {
                let bound = value_type["constraints"]
                    .as_array_mut()
                    .expect("constraints")
                    .iter_mut()
                    .find(|constraint| constraint["keyword"] == keyword)
                    .expect("bound");
                bound["operands"]["value"] = json!(value.to_string());
            }
        }
        twin.domain = document.to_string().into_bytes();
        twin.unit = unit_source(&[CLAUSES[0]], 0).into_bytes();
        twin
    }

    /// Admit FSL's emitted graph against an unread model range outside `i64`. FSL itself
    /// refuses an integer operand past 2^53 before it can emit the package.
    pub fn emitted_package_with_wide_audit_range(
        &self,
        clause: &str,
    ) -> (CheckedPackageV2, CheckedNodeId) {
        let mut document: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let audit = document["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == range_type("audit"))
            .expect("audit value type");
        let maximum = audit["constraints"]
            .as_array_mut()
            .expect("constraints")
            .iter_mut()
            .find(|constraint| constraint["keyword"] == "max")
            .expect("maximum bound");
        maximum["operands"]["value"] = json!("9223372036854775808");
        // FSL rejects an authored integer operand above 2^53. The clause graph is
        // unchanged; IR reads this selected model document to test the wider bound.
        self.admit_emitted_package(
            clause,
            &self.unit,
            &self.domain,
            document.to_string().into_bytes(),
        )
    }

    /// A twin whose operations' frames modify `granted`, whose unit holds `clauses` and has
    /// `blank_lines` empty lines before the first of them.
    pub fn build(granted: &[&str], clauses: &[(&str, &str, &str)], blank_lines: usize) -> Self {
        let domain = domain_document(granted);
        let unit = unit_source(clauses, blank_lines).into_bytes();
        Self {
            unit,
            domain,
            replay_unit: None,
            replay_clocks: Default::default(),
            identity: IDENTITY,
        }
    }

    /// The replay compiles the unit with a clocked clause appended and selects `clocks`; the
    /// emitted packages stay the unclocked unit.
    pub fn with_replay_clock_clause(
        mut self,
        clocks: filament_contract_codegen::ReplayClocks,
    ) -> Self {
        self.replay_unit = Some(with_clock_clause(&self.unit));
        self.replay_clocks = clocks;
        self
    }

    /// The same twin compiled under another source and package identity, so its checked package
    /// is a different package (a lock names its sources by authority and identity only).
    pub fn with_source_identity(mut self, identity: &'static str) -> Self {
        self.identity = identity;
        self
    }

    /// Remove all populations while retaining the selected object type and its operations.
    pub fn without_populations(mut self) -> Self {
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        domain["populations"] = json!([]);
        self.domain = domain.to_string().into_bytes();
        self
    }

    /// Give the fixture's `accounts` population an authored maximum.
    pub fn with_account_population_bound(mut self, maximum: u64) -> Self {
        let mut source = String::from_utf8(self.unit).expect("checked fixture source");
        source.push_str(&format!(
            "bound AccountCount on Bank::accounts [{maximum}]\n"
        ));
        self.unit = source.into_bytes();
        self
    }

    /// Add an independent population whose objects do not conform to `Account`.
    pub fn with_archive_population(mut self) -> Self {
        let mut domain: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let archive = format!("ix://{PACKAGE}/Archive");
        domain["types"].as_array_mut().expect("types").push(json!({
            "identity": archive,
            "displayName": archive,
            "kind": {"module": PACKAGE, "name": "object_type"},
            "roles": [],
            "origin": generated(&archive),
            "constraints": [],
            "extensions": [],
            "unknownPolicy": "reject",
            "supertypes": [],
            "fields": [],
            "operations": [],
        }));
        let archives = format!("ix://{PACKAGE}/archives");
        domain["populations"]
            .as_array_mut()
            .expect("populations")
            .push(json!({
                "identity": archives,
                "displayName": archives,
                "kind": {"module": PACKAGE, "name": "population"},
                "members": [archive],
                "extent": "closed",
                "origin": generated(&archives),
            }));
        self.domain = domain.to_string().into_bytes();
        self
    }

    /// Source names of every population declared by this twin's selected model.
    pub fn population_names(&self) -> Vec<String> {
        serde_json::from_slice::<Value>(&self.domain).expect("domain document")["populations"]
            .as_array()
            .expect("populations")
            .iter()
            .filter_map(|population| population["identity"].as_str())
            .filter_map(|identity| identity.rsplit('/').next())
            .map(str::to_owned)
            .collect()
    }

    /// One FSL-authored numeric clause at the requested state-clause kind. Its condition has
    /// valuations on both sides, so the V2 numeric runner can construct a broad population.
    pub fn numeric_clause(kind: &str, name: &str) -> Self {
        let mut twin = Self::build(&["balance"], &[(name, "deposit", "balance")], 0);
        let source = String::from_utf8(twin.unit).expect("native unit");
        let original = format!(
            "post {name} using v on Bank::Account::deposit {{ self.balance >= pre(self.balance) }}"
        );
        let selected = match kind {
            "invariant" => format!(
                "invariant {name} using v on Bank::Account at current {{ self.balance >= 500 }}"
            ),
            "pre" => {
                format!("pre {name} using v on Bank::Account::deposit {{ self.balance >= 500 }}")
            }
            "post" => {
                format!("post {name} using v on Bank::Account::deposit {{ self.balance >= 500 }}")
            }
            other => panic!("unsupported test clause kind: {other}"),
        };
        assert_eq!(source.matches(&original).count(), 1, "one source clause");
        twin.unit = source.replacen(&original, &selected, 1).into_bytes();
        twin
    }

    /// The `OperationSite` `fsl_replay::call_site` returns for `Bank::Account::<operation>`,
    /// read directly and not through the crate under test.
    pub fn operation_site(&self, operation: &str) -> Result<OperationSite, Box<CallSiteRefusal>> {
        self.operation_site_for_object("Account", operation)
    }

    /// The operation site selected through `object`, including inherited operations.
    pub fn operation_site_for_object(
        &self,
        object: &str,
        operation: &str,
    ) -> Result<OperationSite, Box<CallSiteRefusal>> {
        locate(
            self.identity,
            &self.unit,
            &self.domain,
            &self.operation_for_object(object, operation),
        )
        .map(|located| located.site)
    }

    /// The checked package FSL compiles from the twin's unit and the node of the clause named
    /// `clause`, both as `fsl_replay::call_site` returns them: the package bytes are read and
    /// admitted by the model reader, with the twin's domain package as the evidence of its model
    /// selection. Nothing here is hand-built, so a harness generated from it carries the node
    /// ids FSL itself names.
    pub fn emitted_package(&self, clause: &str) -> (CheckedPackageV2, CheckedNodeId) {
        self.emitted_package_with_model(clause, None)
    }

    /// The wire document FSL emitted for the one located clause, whole: every sidecar the reader
    /// requires (`claim_names`, `checked_term_data`, temporal rows, ...) is carried exactly as FSL
    /// wrote it, so a test that rewrites nodes starts from a document the reader admits.
    pub fn emitted_wire(&self, clause: &str) -> Value {
        let name = ClauseName(fixture_identifier(clause));
        let located =
            locate(self.identity, &self.unit, &self.domain, &name).expect("the clause is located");
        serde_json::from_slice(&located.package).expect("FSL emits a JSON package")
    }

    /// Compile one package with FSL-accepted points and locate each authored clause by its
    /// admitted claim source region. A point changes the clause node's identity, so an unpointed
    /// `call_site` node id cannot be reused for this package.
    pub fn emitted_package_with_execution_points(
        &self,
        points: &[(&str, ExecutionPoint)],
    ) -> (CheckedPackageV2, Vec<CheckedNodeId>) {
        let selected = points
            .iter()
            .map(|(name, point)| ((*name).to_owned(), point.clone()))
            .collect();
        let bounds =
            filament_exact::Bounds::new(scalar_harness_limits(), filament_exact::Cancel::new());
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        let packages = fsl_model_intake::package_input_from_documents(
            [self.domain.as_slice()],
            &bounds,
            &storage,
        )
        .expect("the twin domain is a valid package input");
        let dependencies = DependencyInput::default();
        let exec = fsl_foundation::exec::Exec::route_root(
            &bounds,
            fsl_foundation::exec::StorageOwner::new(storage, "test.native_twin.compile"),
        );
        let compiled = compile_package(
            CompileRequest {
                unit: CompileUnit {
                    source: SourceIdentity::new(AUTHORITY, self.identity),
                    package_name: self.identity.to_owned(),
                    path: self.identity,
                    bytes: &self.unit,
                },
                packages: &packages,
                dependencies: &dependencies,
                execution_points: Some(&selected),
                temporal_selections: &[],
                integer_division: None,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
            },
            &exec,
        )
        .expect("FSL accepts the authored clause points");
        let mut evidence = CheckedPackageEvidence::new();
        evidence
            .insert_domain_package_document(PACKAGE, self.domain.clone())
            .expect("retain emitted model document");
        evidence.support_feature("filament.value.complete/v1");
        let package = match CheckedPackageV2::read(
            compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) {
            CheckedPackageV2ReadResult::Admitted(package) => *package,
            other => panic!("FSL's pointed package is admitted: {other:?}"),
        };
        let source = std::str::from_utf8(&self.unit).expect("native unit is UTF-8");
        let clauses = points
            .iter()
            .map(|(name, _)| {
                let authored = ["invariant", "pre", "post"]
                    .into_iter()
                    .filter_map(|kind| {
                        let prefix = format!("{kind} {name} using");
                        source.find(&prefix).map(|offset| (kind, offset))
                    })
                    .collect::<Vec<_>>();
                assert_eq!(authored.len(), 1, "one authored clause named {name}");
                let declaration = authored[0].1;
                let body = source[declaration..]
                    .find('{')
                    .expect("authored clause body")
                    + declaration
                    + 1;
                let body = body
                    + source[body..]
                        .find(|character: char| !character.is_whitespace())
                        .expect("nonempty clause body");
                let body = u64::try_from(body).expect("source offset fits wire domain");
                let matches = package
                    .source_map()
                    .iter()
                    .filter(|entry| {
                        entry.role == CheckedOccurrenceRole::Claim
                            && entry.regions.iter().any(|region| {
                                region.source.authority.as_ref() == AUTHORITY
                                    && region.source.identity.as_ref() == self.identity
                                    && region.start <= body
                                    && region.end > body
                            })
                    })
                    .collect::<Vec<_>>();
                assert_eq!(matches.len(), 1, "one FSL claim at {name}'s source region");
                let clause = &matches[0].node_id;
                let node = package
                    .resolved_graph()
                    .nodes
                    .iter()
                    .find(|node| &node.node_id == clause)
                    .expect("source-map node in admitted graph");
                assert_eq!(node.semantic_form.as_ref(), "state_clause");
                clause.clone()
            })
            .collect();
        (package, clauses)
    }

    /// Compile the twin with an unread model field changed in its selected source document.
    pub fn emitted_package_with_unread_string_audit(
        &self,
        clause: &str,
    ) -> (CheckedPackageV2, CheckedNodeId) {
        let mut document: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let audit = document["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == range_type("audit"))
            .expect("audit value type");
        audit["scalar"] = json!("string");
        audit["constraints"] = json!([
            {"keyword":"minLength", "operands":{"value":0}, "appliesTo":range_type("audit")},
            {"keyword":"maxLength", "operands":{"value":8}, "appliesTo":range_type("audit")},
            {"keyword":"format", "operands":{"name":"text-profile:nfc"}, "appliesTo":range_type("audit")},
        ]);
        for constraint in audit["constraints"]
            .as_array_mut()
            .expect("text constraints")
        {
            let keyword = constraint["keyword"].as_str().expect("keyword");
            constraint["identity"] =
                json!(format!("{}/constraints/{keyword}", range_type("audit")));
            constraint["diagnosticCode"] = json!(format!(
                "text.{}",
                constraint["keyword"].as_str().expect("keyword")
            ));
            constraint["origin"] = generated(&range_type("audit"));
        }
        self.emitted_package_with_model(clause, Some(document.to_string().into_bytes()))
    }

    /// Admit the balance clause against a selected model whose unread audit names a clock.
    pub fn emitted_package_with_unread_clock_reference_audit(
        &self,
        clause: &str,
    ) -> (CheckedPackageV2, CheckedNodeId) {
        let mut document: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let audit = document["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == range_type("audit"))
            .expect("audit value type");
        *audit = json!({
            "identity": range_type("audit"),
            "kind": "reference",
            "target": "ix://filament/native/Clock",
        });
        self.admit_emitted_package(
            clause,
            &self.unit,
            &self.domain,
            document.to_string().into_bytes(),
        )
    }

    /// Admit FSL's emitted graph with an unread field declared as a selected model variant.
    pub fn emitted_package_with_unread_variant_audit(
        &self,
        clause: &str,
    ) -> (CheckedPackageV2, CheckedNodeId) {
        let mut document: Value = serde_json::from_slice(&self.domain).expect("domain document");
        let mut variant = construct("variant_type", "filament.meaning.model.variant-type/v1");
        variant["construct"]["shape"] = json!("enumeration");
        variant["construct"]["members"] = json!({"variants": "required"});
        document["constructs"]
            .as_array_mut()
            .expect("constructs")
            .push(variant);
        let audit = document["types"]
            .as_array_mut()
            .expect("types")
            .iter_mut()
            .find(|ty| ty["identity"] == range_type("audit"))
            .expect("audit value type");
        audit["kind"]["name"] = json!("variant_type");
        audit
            .as_object_mut()
            .expect("audit declaration")
            .remove("scalar");
        audit["constraints"] = json!([]);
        audit["variants"] = json!(["Clear", "Flagged"].map(|name| {
            json!({
                "identity": format!("ix://{PACKAGE}/variant/audit_range-{name}"),
                "name": name,
                "origin": {"source": {
                    "sourceIdentity": format!("ix://{PACKAGE}/spec"),
                    "path": "tests/state_frame_support/native_twin.rs",
                    "startLine": line!(),
                    "startColumn": column!(),
                }},
            })
        }));
        let domain = document.to_string().into_bytes();
        let twin = Self {
            unit: self.unit.clone(),
            domain,
            identity: self.identity,
            replay_unit: None,
            replay_clocks: Default::default(),
        };
        twin.emitted_package(clause)
    }

    fn emitted_package_with_model(
        &self,
        clause: &str,
        model_override: Option<Vec<u8>>,
    ) -> (CheckedPackageV2, CheckedNodeId) {
        let document = model_override.unwrap_or_else(|| self.domain.clone());
        self.admit_emitted_package(clause, &self.unit, &document, document.clone())
    }

    fn admit_emitted_package(
        &self,
        clause: &str,
        unit: &[u8],
        fsl_document: &[u8],
        selected_document: Vec<u8>,
    ) -> (CheckedPackageV2, CheckedNodeId) {
        let name = ClauseName(fixture_identifier(clause));
        let located =
            locate(self.identity, unit, fsl_document, &name).expect("the clause is located");
        let mut evidence = CheckedPackageEvidence::new();
        evidence
            .insert_domain_package_document(PACKAGE, selected_document)
            .expect("retain emitted model document");
        evidence.support_feature("filament.value.complete/v1");
        let package = match CheckedPackageV2::read(
            &located.package,
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) {
            CheckedPackageV2ReadResult::Admitted(package) => *package,
            other => panic!("FSL's emitted package is admitted: {other:?}"),
        };
        let clause_node = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                package
                    .structural_key(&node.node_id)
                    .is_some_and(|key| node_matches_site(key, located.site.node.view()))
            })
            .expect("FSL clause site names an admitted structural node")
            .node_id
            .clone();
        (package, clause_node)
    }

    /// The invocation of `deposit` on `account` from `pre` to `post`, each `(balance, audit)`.
    pub fn invocation(&self, account: &str, pre: (i64, i64), post: (i64, i64)) -> Invocation {
        let model_header = json!({"identity": PACKAGE});
        let snapshot = |name: &str, observation: &str, (balance, audit): (i64, i64)| {
            let label = label(name);
            let bytes = json!({
                "format": "filament.state.snapshot/v1",
                "identity": identity_json(&label),
                "observation": observation,
                "model": model_header,
                "populations": [{
                    "population": population(), "complete": true,
                    "objects": [{
                        "key": account, "type": account_type(),
                        "fields": {
                            "balance": {"integer": balance.to_string()},
                            "audit": {"integer": audit.to_string()},
                        },
                    }],
                }],
            })
            .to_string()
            .into_bytes();
            stamped(label, bytes)
        };
        let (pre_ref, pre_bytes) = snapshot("twin-pre", "pre", pre);
        let (post_ref, post_bytes) = snapshot("twin-post", "post", post);
        let invocation_label = label("twin-invocation");
        let invocation_bytes = json!({
            "format": "filament.state.invocation/v1",
            "identity": identity_json(&invocation_label),
            "model": model_header,
            "context": account_type(),
            "operation": "deposit",
            "self": {"population": population(), "key": account},
            "pre": {"identity": identity_json(&pre_ref)},
            "post": {"identity": identity_json(&post_ref)},
            "parameters": {},
            "result": null,
            "created": [],
            "deleted": [],
        })
        .to_string()
        .into_bytes();
        let (reference, bytes) = stamped(invocation_label, invocation_bytes);
        Invocation {
            documents: vec![
                (reference.clone(), bytes),
                (pre_ref, pre_bytes),
                (post_ref, post_bytes),
            ],
            reference,
        }
    }

    /// The frame-replay request and envelope for `invocation` as a counterexample to the frame of
    /// `deposit`, claiming `field` of `account` was written, from the falsified `run`.
    pub fn frame_replay(
        &self,
        invocation: &Invocation,
        account: &str,
        field: &str,
        run: &Run,
    ) -> FrameReplay {
        self.try_frame_replay("deposit", invocation, account, field, run)
            .expect("the twin's operation frame is located")
    }

    /// [`Self::frame_replay`] for the operation named `operation` of `Bank::Account`.
    pub fn try_frame_replay(
        &self,
        operation: &str,
        invocation: &Invocation,
        account: &str,
        field: &str,
        run: &Run,
    ) -> Result<FrameReplay, FrameReplayError> {
        self.try_frame_replay_with_limits(
            operation,
            invocation,
            account,
            field,
            run,
            frame_decode_limits(),
        )
    }

    /// Build a frame replay with the caller's witness decode bounds.
    pub fn try_frame_replay_with_limits(
        &self,
        operation: &str,
        invocation: &Invocation,
        account: &str,
        field: &str,
        run: &Run,
        limits: filament_contract_codegen::WitnessDecodeLimits,
    ) -> Result<FrameReplay, FrameReplayError> {
        let effective_limits = filament_contract_codegen::WitnessDecodeLimits {
            bytes: limits.bytes.min(run.decode_limits.bytes),
            values: limits.values.min(run.decode_limits.values),
        };
        self.try_frame_replay_with_parse_limits(
            operation,
            invocation,
            account,
            field,
            run,
            limits,
            effective_limits,
        )
    }

    /// The parse limits are separately selectable to verify replay's own bound check.
    pub fn try_frame_replay_with_parse_limits(
        &self,
        operation: &str,
        invocation: &Invocation,
        account: &str,
        field: &str,
        run: &Run,
        limits: filament_contract_codegen::WitnessDecodeLimits,
        parse_limits: filament_contract_codegen::WitnessDecodeLimits,
    ) -> Result<FrameReplay, FrameReplayError> {
        self.try_frame_replay_with_target_edit(
            ("Account", operation),
            invocation,
            account,
            field,
            run,
            (limits, parse_limits),
            |_, _, _| {},
        )
    }

    /// Build a frame replay after replacing one selected-target input for a refusal test.
    pub fn try_frame_replay_with_target_edit(
        &self,
        selection: (&str, &str),
        invocation: &Invocation,
        account: &str,
        field: &str,
        run: &Run,
        limits: (
            filament_contract_codegen::WitnessDecodeLimits,
            filament_contract_codegen::WitnessDecodeLimits,
        ),
        edit: impl FnOnce(&mut Option<SelectedFrameTarget>, &mut OccurrenceKey, &mut CheckedPackageV2),
    ) -> Result<FrameReplay, FrameReplayError> {
        let (limits, parse_limits) = limits;
        let mut inputs = self.run();
        inputs.decode_limits = run.decode_limits;
        let playback = parse_assertion_playback(
            &run.playback,
            run.harness.harness_symbol.as_str(),
            run.harness.module_symbol.as_str(),
            parse_limits.bytes,
            parse_limits.values,
        )
        .map_err(|refusal| FrameReplayError::Decode(refusal.into()))?;
        let mut selected_package = self.emitted_package("BalanceNeverDrops").0;
        let selected_site = self
            .operation_site_for_object(selection.0, selection.1)
            .ok();
        let mut selected_occurrence = selected_site
            .as_ref()
            .map(|site| site.frame_occurrence.clone())
            .unwrap_or_else(|| {
                self.operation_site("deposit")
                    .expect("the fixture's deposit frame")
                    .frame_occurrence
            });
        let mut selected_target = selected_site.map(|site| SelectedFrameTarget {
            operation: site.frame_operation,
            package_id: filament_contract_model::ContractSourceV1 {
                name: selected_package.name().into(),
                lock: selected_package.lock().clone(),
            },
            request_index: 0,
            occurrence: selected_occurrence.clone(),
        });
        edit(
            &mut selected_target,
            &mut selected_occurrence,
            &mut selected_package,
        );
        FrameReplay::new(FrameReplayInputs {
            run: inputs,
            packages: self.packages(),
            state_documents: invocation
                .documents
                .iter()
                .map(|(_, bytes)| document(bytes))
                .collect(),
            operation: self.operation_for_object(selection.0, selection.1),
            selected_item: SelectedFrameItem {
                package: &selected_package,
                request_index: 0,
                occurrence: &selected_occurrence,
            },
            selected_target,
            invocation: invocation.reference.clone(),
            change: ClaimedChange::FieldWrite {
                object: SelectedObject {
                    population: fsl_semantics::model::key::PopulationKey::decode(population()),
                    key: account.to_owned(),
                },
                field: field.to_owned(),
            },
            harness: run.harness.clone(),
            playback,
            requested_decode_limits: limits,
        })
    }

    /// The proving run's lock: the unit, no dependency, and the limits the twin replays under.
    fn run(&self) -> ReplayInputs {
        let bounds = std::sync::Arc::new(filament_exact::Bounds::new(
            scalar_harness_limits(),
            filament_exact::Cancel::new(),
        ));
        let storage = std::sync::Arc::new(filament_exact::StorageBudget::new(
            filament_exact::StorageClass::Workspace,
            1 << 24,
        ));
        self.run_with_owners(bounds, storage)
    }

    fn run_with_owners(
        &self,
        bounds: std::sync::Arc<filament_exact::Bounds>,
        storage: std::sync::Arc<filament_exact::StorageBudget>,
    ) -> ReplayInputs {
        ReplayInputs {
            clocks: self.replay_clocks.clone(),
            decode_limits: unbounded_decode_limits(),
            package_name: self.identity.to_owned(),
            invocation: crate::test_invocation_ref(),
            function_observation: None,
            source: LockedSource {
                authority: AUTHORITY.to_owned(),
                identity: self.identity.to_owned(),
                bytes: self
                    .replay_unit
                    .clone()
                    .unwrap_or_else(|| self.unit.clone()),
            },
            dependencies: Vec::<DependencyLock>::new(),
            bounds,
            storage,
            stage_limits: StageLimits::default()
                .with_named("s1.input_bytes", DEFAULT_REPLAY_INPUT_BYTES)
                .unwrap(),
            supplied_limits: None,
            declared_domains: Vec::new(),
            replay_limits: ReplayLimits::default(),
        }
    }

    /// The domain package, provided by its declared identity and version.
    fn packages(&self) -> Vec<ProvidedDocument> {
        vec![ProvidedDocument {
            bytes: self.domain.clone(),
        }]
    }

    /// The `ClauseSite` `fsl_replay::call_site` returns for the clause named `clause`: the
    /// identities FSL itself gives it, read directly and not through the crate under test.
    pub fn clause_site(&self, clause: &str) -> Result<ClauseSite, Box<CallSiteRefusal>> {
        let name = ClauseName(fixture_identifier(clause));
        locate(self.identity, &self.unit, &self.domain, &name).map(|located| located.site)
    }

    /// Source identity, unit and model bytes for a second S4 check of this fixture.
    #[allow(dead_code)]
    pub fn link_fixture_inputs(&self) -> (SourceIdentity, &str, &[u8], &[u8]) {
        (
            SourceIdentity::new(AUTHORITY, self.identity),
            self.identity,
            &self.unit,
            &self.domain,
        )
    }

    /// `Bank::Account::<operation>`.
    fn operation(&self, operation: &str) -> OperationName {
        self.operation_for_object("Account", operation)
    }

    fn operation_for_object(&self, object: &str, operation: &str) -> OperationName {
        let identifier = |name| fixture_identifier(name);
        OperationName {
            model: identifier("Bank"),
            object: identifier(object),
            operation: identifier(operation),
        }
    }

    /// The state-clause replay inputs for the clause `clause` of `deposit` on `account`, over the
    /// pre state the playback binds and the post state the subject ran to, each
    /// `(balance, audit)`, with the admitted `package` and `clause_node` the harness was
    /// generated from.
    pub fn state_clause_inputs<'a>(
        &self,
        package: &'a CheckedPackageV2,
        clause_node: &'a CheckedNodeId,
        clause: &str,
        playback: (i64, i64),
        post: (i64, i64),
    ) -> StateClauseReplayInputs<'a> {
        let label = |name: &str| DocumentLabel {
            authority: "test".to_owned(),
            identity: name.to_owned(),
        };
        let [balance, audit] = model::FIELDS.map(|(name, _)| name.to_owned());
        StateClauseReplayInputs {
            run: self.run(),
            packages: self.packages(),
            package,
            clause_node,
            state_fields: model::FIELDS.map(|(name, _)| name.to_owned()).to_vec(),
            operation: self.operation("deposit"),
            clause: ClauseName(fixture_identifier(clause)),
            object: StateObjectAddress {
                population: population(),
                key: "account".to_owned(),
                object_type: account_type(),
            },
            invocation_label: label("twin-invocation"),
            pre_label: label("twin-pre"),
            post_label: label("twin-post"),
            playback: vec![(balance.clone(), playback.0), (audit.clone(), playback.1)],
            post_state: vec![(balance, post.0), (audit, post.1)],
            obligation_identity: {
                let site = self.clause_site(clause).expect("FSL clause site");
                fsl_package::ObligationIdentity::new(
                    site.node,
                    None,
                    u32::try_from(site.occurrence.origin().ordinal()).expect("claim ordinal"),
                )
            },
        }
    }

    /// Replays `invocation` as a counterexample to the frame of `deposit`, claiming `field` of
    /// `account` was written.
    pub fn replay(
        &self,
        invocation: &Invocation,
        account: &str,
        field: &str,
        run: &Run,
    ) -> Result<FrameReplayResult, ReplayRefusal> {
        self.replay_tampered(invocation, account, field, run, Tamper::Nothing)
    }

    /// [`Self::replay`] with one envelope identity made to differ from the payload's.
    pub fn replay_tampered(
        &self,
        invocation: &Invocation,
        account: &str,
        field: &str,
        run: &Run,
        tamper: Tamper,
    ) -> Result<FrameReplayResult, ReplayRefusal> {
        let FrameReplay {
            wire, mut packet, ..
        } = self.frame_replay(invocation, account, field, run);
        let payload = packet
            .family_payload
            .as_ref()
            .expect("the payload is built");
        // The anchor node stands in for any node other than the frame.
        let other = payload.anchor.clone();
        match tamper {
            Tamper::Nothing => {}
            Tamper::ClauseNode => packet.clause_node = Some(other),
            Tamper::Occurrence => {
                packet.occurrence_key = Some(OccurrenceKey::new(
                    other,
                    payload.occurrence.origin().clone(),
                ));
            }
        }
        let replay_limits = ReplayLimits::default();
        let bounds =
            filament_exact::Bounds::new(scalar_harness_limits(), filament_exact::Cancel::new());
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        let envelope = WitnessEnvelope::reconstruct(packet, replay_limits, &bounds, &storage)
            .expect("a complete packet reconstructs");
        let packages = fsl_model_intake::package_input_from_documents(
            self.packages()
                .iter()
                .map(|document| document.bytes.as_slice()),
            &bounds,
            &storage,
        )
        .expect("the twin domain is a valid package input");
        fsl_replay::replay_frame(
            wire,
            &packages,
            &envelope,
            replay_limits,
            &bounds,
            &storage,
            bounds.cancel(),
        )
    }
}

fn label(name: &str) -> DocumentRef {
    DocumentRef {
        authority: "test".to_owned(),
        identity: name.to_owned(),
    }
}

fn identity_json(reference: &DocumentRef) -> Value {
    json!({
        "authority": reference.authority,
        "identity": reference.identity,
    })
}

fn stamped(label: DocumentRef, bytes: Vec<u8>) -> (DocumentRef, Vec<u8>) {
    (label, bytes)
}
