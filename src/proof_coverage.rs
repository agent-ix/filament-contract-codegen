//! Proof-tool decisions and per-tool Codegen status for the FSL vocabulary.
//!
//! Tool choices follow the FSL proof roadmap. Kani and Verus statuses describe their independent
//! Codegen paths today; each is separate from whether a real harness currently exercises it.

/// The kind of FSL item described by a coverage row.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CoverageKind {
    /// An identity in the checked operation catalog.
    Operation,
    /// A clause or claim form accepted by the checked package model.
    ClauseKind,
    /// A value type in the checked package model.
    ValueType,
}

/// A proof tool selected by the FSL proof roadmap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProofTool {
    /// Kani is the selected route.
    Kani,
    /// Verus is the selected route.
    Verus,
    /// Neither proof tool is selected for this area.
    Neither,
}

/// Roadmap conditions that qualify a row's first selected tool.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolCondition {
    /// Kani covers native integer division through 8 bits; wider cases use Verus.
    IntegerDivisionWidth,
    /// Fraction comparisons use Verus with hints; Kani is limited to small comparisons.
    FractionComparisonSize,
    /// Cents use Kani or Verus as integers; `rust_decimal` is open to measurement without Exact.
    DecimalRepresentation,
    /// The quantity carrier chooses the route; its proof cost remains open to measurement.
    QuantityCarrierMeasurement,
    /// Small collection sizes use Kani; larger sizes use Verus.
    CollectionCardinality,
    /// The roadmap leaves feasibility open pending measurement; Kani is this row's first candidate.
    OpenMeasurementKaniFirst,
    /// No condition changes the selected tool for this row.
    Unconditional,
}

/// The source-derived status of Codegen's current handling for a coverage row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodeStatus {
    /// Codegen emits some form for the item, but only for a restricted route or subset.
    Partial,
    /// Codegen emits a harness, but it checks a kernel or runtime rather than the user subject.
    KernelOnly,
    /// Codegen returns a typed refusal for this item.
    Refused,
    /// Codegen does not derive or read this item.
    NotImplemented,
}

/// A named test module and test function that exercises real Kani for one coverage area.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HarnessReference {
    /// Rust module registered by `tests/it/main.rs`.
    pub module: &'static str,
    /// Existing named test in that module.
    pub test: &'static str,
}

/// A real, named Verus integration test that verifies generated code for a coverage area.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerusHarnessReference {
    /// Rust source file containing the registered test module.
    pub source: &'static str,
    /// Existing named test function in that source file.
    pub test: &'static str,
}

/// One row of the FSL proof-tool and per-tool Codegen status inventory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoverageRow {
    /// The kind of item this row covers.
    pub kind: CoverageKind,
    /// Exact catalog identities or clause/type names covered by this row.
    pub items: &'static [&'static str],
    /// Roadmap-selected tool.
    pub tool: ProofTool,
    /// Qualification on the roadmap's first selected tool.
    pub tool_condition: ToolCondition,
    /// Status on the current Codegen Kani path.
    pub kani_status: Option<CodeStatus>,
    /// A real Kani test when one currently exercises the item.
    pub kani_harness: Option<HarnessReference>,
    /// Kani source that determines this status.
    pub kani_source: &'static str,
    /// Status on the current Codegen Verus path.
    pub verus_status: Option<CodeStatus>,
    /// A real Verus test when one currently exercises the item.
    pub verus_harness: Option<VerusHarnessReference>,
    /// Verus source that determines this status.
    pub verus_source: &'static str,
}

const fn harness(module: &'static str, test: &'static str) -> Option<HarnessReference> {
    Some(HarnessReference { module, test })
}

macro_rules! row {
    ($kind:ident, $tool:ident, $status:ident, $harness:expr, $source:literal; $($item:literal),+ $(,)?) => {
        CoverageRow {
            kind: CoverageKind::$kind,
            items: &[$($item),+],
            tool: ProofTool::$tool,
            tool_condition: ToolCondition::Unconditional,
            kani_status: Some(CodeStatus::$status),
            kani_harness: $harness,
            kani_source: $source,
            verus_status: Some(CodeStatus::Refused),
            verus_harness: None,
            verus_source: "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        }
    };
}

impl CoverageRow {
    const fn with_tool_condition(mut self, condition: ToolCondition) -> Self {
        self.tool_condition = condition;
        self
    }

    const fn with_verus(
        mut self,
        status: CodeStatus,
        harness: Option<VerusHarnessReference>,
        source: &'static str,
    ) -> Self {
        self.verus_status = Some(status);
        self.verus_harness = harness;
        self.verus_source = source;
        self
    }
}

const fn verus_harness(source: &'static str, test: &'static str) -> Option<VerusHarnessReference> {
    Some(VerusHarnessReference { source, test })
}

/// The single current inventory of proof tool, per-tool Codegen status and real-harness evidence.
///
/// Operation rows enumerate their exact identities. The integration test compares their union
/// with the pinned checked-operation catalog, so a catalog addition cannot disappear behind a
/// family or prefix rule. Clause and value-type rows use the names reported by the source readers.
pub static FSL_PROOF_COVERAGE: &[CoverageRow] = &[
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/scalar.rs; crates/kani-gen/src/kani/generate/mod.rs";
        "filament.op.boolean.not", "filament.op.boolean.and")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/scalar.rs; crates/kani-gen/src/kani/generate/mod.rs";
        "filament.op.boolean.or", "filament.op.boolean.eq", "filament.op.boolean.ne"),
    row!(Operation, Kani, Partial,
        harness("kani_obligations", "tc_025_boolean_implication_subject_mutation_is_falsified_with_false_left"),
        "crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.boolean.implies")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/scalar.rs; crates/kani-gen/src/kani/generate/mod.rs";
        "filament.op.integer.add")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/scalar.rs; crates/kani-gen/src/kani/generate/mod.rs";
        "filament.op.integer.sub")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_proves_unit_withdrawal_and_rejects_body_and_translation_mutants"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/scalar.rs; crates/kani-gen/src/kani/generate/mod.rs";
        "filament.op.integer.mul", "filament.op.integer.negate"),
    row!(Operation, Kani, Partial,
        harness("integer_division_harness", "native_constant_divisor_8_bit_div_truncating_verifies"),
        "crates/kani-gen/src/kani/generate/scalar/division.rs";
        "filament.op.integer.div").with_tool_condition(ToolCondition::IntegerDivisionWidth),
    row!(Operation, Kani, Partial,
        harness("integer_division_harness", "native_constant_divisor_8_bit_rem_truncating_verifies"),
        "crates/kani-gen/src/kani/generate/scalar/division.rs";
        "filament.op.integer.rem").with_tool_condition(ToolCondition::IntegerDivisionWidth),
    row!(Operation, Kani, Partial,
        harness("integer_division_harness", "native_constant_divisor_8_bit_mod_verifies"),
        "crates/kani-gen/src/kani/generate/scalar/division.rs";
        "filament.op.integer.mod").with_tool_condition(ToolCondition::IntegerDivisionWidth),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/scalar.rs; crates/kani-gen/src/kani/generate/mod.rs";
        "filament.op.integer.eq")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/scalar.rs; crates/kani-gen/src/kani/generate/mod.rs";
        "filament.op.integer.ne", "filament.op.integer.gt", "filament.op.integer.ge"),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/scalar.rs; crates/kani-gen/src/kani/generate/mod.rs";
        "filament.op.integer.lt")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_checks_selected_authored_preconditions_and_callers"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/scalar.rs; crates/kani-gen/src/kani/generate/mod.rs";
        "filament.op.integer.le")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_proves_unit_withdrawal_and_rejects_body_and_translation_mutants"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(Operation, Verus, Refused, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.rational.negate", "filament.op.rational.add", "filament.op.rational.sub",
        "filament.op.rational.mul", "filament.op.rational.div"),
    // Fractions use Verus with hints; the roadmap keeps Kani only for small comparisons.
    row!(Operation, Verus, Refused, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.rational.eq", "filament.op.rational.ne", "filament.op.rational.lt",
        "filament.op.rational.le", "filament.op.rational.gt", "filament.op.rational.ge")
        .with_tool_condition(ToolCondition::FractionComparisonSize),
    // Decimal values stored as whole units use the integer route; rust_decimal remains open to
    // Kani measurement without Exact. Kani is the default first measurement in the roadmap.
    row!(Operation, Kani, Refused, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.decimal.negate", "filament.op.decimal.add", "filament.op.decimal.sub",
        "filament.op.decimal.mul", "filament.op.decimal.div", "filament.op.numeric.convert_rounding")
        .with_tool_condition(ToolCondition::DecimalRepresentation),
    row!(Operation, Kani, Refused, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.decimal.eq", "filament.op.decimal.ne", "filament.op.decimal.lt",
        "filament.op.decimal.le", "filament.op.decimal.gt", "filament.op.decimal.ge")
        .with_tool_condition(ToolCondition::DecimalRepresentation),
    row!(Operation, Kani, Refused, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.quantity.add", "filament.op.quantity.sub", "filament.op.quantity.negate",
        "filament.op.quantity.mul", "filament.op.quantity.div", "filament.op.quantity.pow",
        "filament.op.quantity.scale", "filament.op.quantity.scale_div")
        .with_tool_condition(ToolCondition::QuantityCarrierMeasurement),
    row!(Operation, Kani, Refused, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.quantity.eq", "filament.op.quantity.ne", "filament.op.quantity.lt",
        "filament.op.quantity.le", "filament.op.quantity.gt", "filament.op.quantity.ge")
        .with_tool_condition(ToolCondition::QuantityCarrierMeasurement),
    row!(Operation, Kani, Refused, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/frame.rs";
        "filament.op.quantity.convert").with_tool_condition(ToolCondition::QuantityCarrierMeasurement),
    // Floating arithmetic is open to measurement; the roadmap's first candidate is Kani.
    row!(Operation, Kani, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "filament.op.ieee.float32.add", "filament.op.ieee.float32.sub", "filament.op.ieee.float32.mul",
        "filament.op.ieee.float32.div", "filament.op.ieee.float32.sqrt", "filament.op.ieee.float32.fma",
        "filament.op.ieee.float32.negate", "filament.op.ieee.float64.add", "filament.op.ieee.float64.sub",
        "filament.op.ieee.float64.mul", "filament.op.ieee.float64.div", "filament.op.ieee.float64.sqrt",
        "filament.op.ieee.float64.fma", "filament.op.ieee.float64.negate")
        .with_tool_condition(ToolCondition::OpenMeasurementKaniFirst),
    row!(Operation, Kani, KernelOnly,
        harness("float_scalar_harness", "kani_numeric_equal_asked_as_bit_identical_is_falsified"),
        "crates/kani-gen/src/kani/generate/float_scalar.rs";
        "filament.op.ieee.numeric_equal"),
    row!(Operation, Kani, KernelOnly,
        harness("float_scalar_harness", "kani_total_order_asked_as_bit_identical_is_falsified"),
        "crates/kani-gen/src/kani/generate/float_scalar.rs";
        "filament.op.ieee.total_order"),
    row!(Operation, Kani, KernelOnly,
        harness("float_scalar_harness", "kani_bit_identical_asked_as_numeric_equal_is_falsified"),
        "crates/kani-gen/src/kani/generate/float_scalar.rs";
        "filament.op.ieee.bit_identical"),
    row!(Operation, Kani, Refused, None, "crates/oracle/src/oracle/scalar/derive.rs";
        "filament.op.ieee.to_float32", "filament.op.ieee.to_float64", "filament.op.ieee.to_rational",
        "filament.op.ieee.from_exact"),
    row!(Operation, Kani, Refused, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.text.eq", "filament.op.text.ne", "filament.op.text.lt", "filament.op.text.le",
        "filament.op.text.gt", "filament.op.text.ge").with_tool_condition(ToolCondition::OpenMeasurementKaniFirst),
    row!(Operation, Neither, NotImplemented, None, "crates/oracle/src/oracle/scalar/derive.rs";
        "filament.op.text.size"),
    row!(Operation, Neither, NotImplemented, None, "crates/oracle/src/oracle/scalar/derive.rs";
        "filament.op.text.to_integer", "filament.op.text.to_decimal", "filament.op.text.to_rational",
        "filament.op.text.to_float32", "filament.op.text.to_float64", "filament.op.text.to_quantity"),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.string.eq", "filament.op.string.ne"),
    row!(Operation, Kani, NotImplemented, None, "crates/oracle/src/oracle/scalar/derive.rs";
        "filament.op.string.to_integer", "filament.op.string.to_decimal", "filament.op.string.to_rational",
        "filament.op.string.to_float32", "filament.op.string.to_float64", "filament.op.string.to_quantity"),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.uuid.eq", "filament.op.uuid.ne"),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.timestamp.eq", "filament.op.timestamp.ne"),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.bytes.eq", "filament.op.bytes.ne", "filament.op.bytes.length", "filament.op.bytes.concat"),
    row!(Operation, Neither, Refused, None, "crates/kani-gen/src/kani/generate/scalar.rs";
        "filament.op.json_object.eq", "filament.op.json_object.ne"),
    row!(Operation, Kani, KernelOnly,
        harness("enum_scalar_harness", "kani_eq_verifies"), "crates/kani-gen/src/kani/generate/enum_scalar.rs";
        "filament.op.enum.eq"),
    row!(Operation, Kani, KernelOnly,
        harness("enum_scalar_harness", "kani_ne_verifies"), "crates/kani-gen/src/kani/generate/enum_scalar.rs";
        "filament.op.enum.ne"),
    row!(Operation, Kani, KernelOnly,
        harness("enum_scalar_harness", "kani_lt_verifies"), "crates/kani-gen/src/kani/generate/enum_scalar.rs";
        "filament.op.enum.lt"),
    row!(Operation, Kani, KernelOnly,
        harness("enum_scalar_harness", "kani_le_verifies"), "crates/kani-gen/src/kani/generate/enum_scalar.rs";
        "filament.op.enum.le"),
    row!(Operation, Kani, KernelOnly,
        harness("enum_scalar_harness", "kani_gt_verifies"), "crates/kani-gen/src/kani/generate/enum_scalar.rs";
        "filament.op.enum.gt"),
    row!(Operation, Kani, KernelOnly,
        harness("enum_scalar_harness", "kani_ge_verifies"), "crates/kani-gen/src/kani/generate/enum_scalar.rs";
        "filament.op.enum.ge"),
    row!(Operation, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "filament.op.step_identity.eq", "filament.op.step_identity.ne", "filament.op.step_identity.project"),
    row!(Operation, Kani, KernelOnly, None, "crates/kani-gen/src/kani/generate/shadow.rs";
        "filament.op.structural.eq", "filament.op.structural.ne"),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.reference.eq", "filament.op.reference.ne", "filament.op.reference.upcast"),
    row!(Operation, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "filament.op.clock_reference.ref", "filament.op.clock_reference.eq", "filament.op.clock_reference.ne"),
    row!(Operation, Kani, Partial, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.numeric.convert")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(Operation, Kani, Partial, None, "crates/oracle/src/oracle/scalar/derive.rs; crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.numeric.narrow", "filament.op.rational.narrow"),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.record.project"),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.tuple.project"),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.collection.index"),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.option.present", "filament.op.option.slots", "filament.op.option.value"),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.state.pre")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(Operation, Kani, Partial,
        harness("kani_obligations_v2_control", "tc_025_installed_if_healthy_subject_verifies"),
        "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.control.if"),
    row!(Operation, Kani, Partial,
        harness("kani_obligations_v2_control", "tc_025_installed_let_healthy_subject_verifies"),
        "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.control.let"),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.control.case"),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/collection.rs";
        "filament.op.collection.sequence", "filament.op.collection.set", "filament.op.collection.bag",
        "filament.op.collection.ordered_set", "filament.op.collection.convert")
        .with_tool_condition(ToolCondition::CollectionCardinality),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/collection.rs";
        "filament.op.collection.map", "filament.op.collection.filter", "filament.op.collection.sequence.drop_first",
        "filament.op.collection.ordered_set.drop_first", "filament.op.collection.remove_one",
        "filament.op.collection.flat_map", "filament.op.collection.flatten", "filament.op.collection.fold",
        "filament.op.collection.reduce", "filament.op.collection.seq")
        .with_tool_condition(ToolCondition::CollectionCardinality),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/collection.rs";
        "filament.op.collection.count", "filament.op.collection.only", "filament.op.collection.size",
        "filament.op.collection.contains").with_tool_condition(ToolCondition::CollectionCardinality),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/collection.rs";
        "filament.op.collection.forall", "filament.op.collection.exists")
        .with_tool_condition(ToolCondition::CollectionCardinality),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/collection.rs";
        "filament.op.collection.sum.integer", "filament.op.collection.sum.rational",
        "filament.op.collection.sum.decimal", "filament.op.collection.sum.float32",
        "filament.op.collection.sum.float64", "filament.op.collection.sum.quantity",
        "filament.op.collection.sum.carried_quantity")
        .with_tool_condition(ToolCondition::CollectionCardinality),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/graph.rs";
        "filament.op.model.deref"),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/graph.rs";
        "filament.op.model.navigate"),
    row!(Operation, Kani, Partial,
        harness("kani_obligations_symbolic_graphs", "real_kani_unique_end_claim_verifies_with_its_cover"),
        "crates/kani-gen/src/kani/generate/graph.rs";
        "filament.op.model.reaches"),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/graph.rs";
        "filament.op.model.reaches_field"),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/graph.rs";
        "filament.op.model.lookup", "filament.op.model.all_instances"),
    row!(Operation, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "filament.op.refinement.history"),
    row!(Operation, Kani, Refused, None, "crates/routed/src/routed/capability.rs";
        "filament.op.model.dispatch_call"),
    row!(Operation, Kani, Refused, None, "crates/routed/src/routed/capability.rs";
        "filament.op.function.call"),
    row!(Operation, Kani, Refused, None, "crates/kani-gen/src/kani/generate/negotiate.rs";
        "filament.op.temporal.clause", "filament.op.temporal.holds", "filament.op.temporal.aggregate",
        "filament.op.temporal.true", "filament.op.temporal.false", "filament.op.temporal.not",
        "filament.op.temporal.and", "filament.op.temporal.or", "filament.op.temporal.implies",
        "filament.op.temporal.eventually", "filament.op.temporal.always", "filament.op.temporal.once",
        "filament.op.temporal.historically", "filament.op.temporal.until", "filament.op.temporal.release",
        "filament.op.temporal.since", "filament.op.temporal.triggered", "filament.op.temporal.fair"),
    row!(Operation, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "filament.op.protocol.control"),
    row!(Operation, Kani, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "filament.op.state.transition"),
    row!(Operation, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "filament.op.claim.clause"),
    row!(Operation, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs";
        "filament.op.state.clause"),
    row!(ClauseKind, Kani, Partial,
        harness("kani_obligations_v2_profiles", "tc_025_real_kani_verifies_the_profile_precondition_with_its_cover_satisfied"),
        "crates/kani-gen/src/kani/generate/clause/mod.rs"; "precondition")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_checks_selected_authored_preconditions_and_callers"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(ClauseKind, Kani, Partial,
        harness("kani_obligations_v2_profiles", "tc_025_real_kani_verifies_the_profile_postcondition_with_its_cover_satisfied"),
        "crates/kani-gen/src/kani/generate/clause/mod.rs"; "postcondition")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(ClauseKind, Kani, Partial,
        harness("kani_obligations_state_frame", "tc_025_real_kani_proves_the_state_postcondition_and_a_mutated_subject_falsifies_it"),
        "crates/kani-gen/src/kani/generate/clause/mod.rs"; "state-postcondition")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_proves_unit_withdrawal_and_rejects_body_and_translation_mutants"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(ClauseKind, Kani, Partial,
        harness("kani_obligations_v2_profiles", "tc_025_real_kani_verifies_the_profile_invariant_with_its_cover_satisfied"),
        "crates/kani-gen/src/kani/generate/clause/mod.rs"; "invariant"),
    row!(ClauseKind, Kani, Partial,
        harness("kani_obligations_v2_clause_controls", "tc_036_real_kani_runner_verifies_an_in_domain_produced_result"),
        "crates/kani-gen/src/kani/generate/constrained.rs";
        "postcondition-with-result")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(ClauseKind, Kani, Partial, None, "crates/kani-gen/src/kani/generate/constrained.rs";
        "state-constraint"),
    row!(ClauseKind, Kani, Partial,
        harness("kani_obligations_state_frame", "tc_025_real_kani_proves_allowed_and_forbidden_frame_effects_and_a_mutated_frame_falsifies"),
        "crates/kani-gen/src/kani/generate/frame.rs"; "frame-modifies"),
    row!(ClauseKind, Kani, Refused, None, "crates/kani-gen/src/kani/generate/frame.rs";
        "frame-population-effects"),
    row!(ClauseKind, Kani, Refused, None, "crates/kani-gen/src/kani/generate/negotiate.rs";
        "imported-operation-clause"),
    row!(ClauseKind, Kani, Refused, None, "crates/kani-gen/src/kani/generate/negotiate.rs";
        "temporal"),
    row!(ClauseKind, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "probabilistic"),
    row!(ClauseKind, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "hybrid"),
    row!(ClauseKind, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "protocol"),
    row!(ClauseKind, Kani, Refused, None, "crates/kani-gen/src/kani/generate/negotiate.rs";
        "value-clause"),
    row!(ClauseKind, Kani, NotImplemented, None, "crates/kani-gen/src/kani/generate/negotiate.rs";
        "type-invariant"),
    row!(ClauseKind, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "claim-clause"),
    row!(ClauseKind, Kani, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "state-transition"),
    row!(ClauseKind, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "timed-model"),
    row!(ClauseKind, Neither, Refused, None, "crates/oracle/src/oracle/scalar/lower.rs";
        "refinement-correspondence"),
    row!(ValueType, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "boolean")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(ValueType, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "bounded-integer-i64")
        .with_verus(
            CodeStatus::Partial,
            verus_harness("crates/verus-gen/src/tests/proof.rs", "real_verus_rejects_changed_implementations_for_each_supported_rule"),
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(ValueType, Neither, Refused, None, "crates/kani-gen/src/kani/generate/negotiate.rs"; "unbounded-integer"),
    row!(ValueType, Verus, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "rational")
        .with_tool_condition(ToolCondition::FractionComparisonSize),
    // Same cents versus rust_decimal distinction as the decimal operation rows above.
    row!(ValueType, Kani, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "decimal")
        .with_tool_condition(ToolCondition::DecimalRepresentation),
    row!(ValueType, Kani, KernelOnly,
        harness("float_scalar_harness", "kani_total_order_asked_as_bit_identical_is_falsified"),
        "crates/kani-gen/src/kani/generate/float_scalar.rs"; "float32")
        .with_tool_condition(ToolCondition::OpenMeasurementKaniFirst),
    row!(ValueType, Kani, KernelOnly,
        harness("float_scalar_harness", "kani_numeric_equal_asked_as_bit_identical_is_falsified"),
        "crates/kani-gen/src/kani/generate/float_scalar.rs"; "float64")
        .with_tool_condition(ToolCondition::OpenMeasurementKaniFirst),
    row!(ValueType, Kani, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "text")
        .with_tool_condition(ToolCondition::OpenMeasurementKaniFirst),
    row!(ValueType, Kani, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "string"),
    row!(ValueType, Kani, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "bytes"),
    row!(ValueType, Neither, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "json-object"),
    row!(ValueType, Kani, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "uuid"),
    row!(ValueType, Kani, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "timestamp"),
    row!(ValueType, Neither, NotImplemented, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "duration-not-in-ir")
        .with_verus(
            CodeStatus::NotImplemented,
            None,
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(ValueType, Kani, Refused, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "quantity")
        .with_tool_condition(ToolCondition::QuantityCarrierMeasurement),
    row!(ValueType, Kani, KernelOnly,
        harness("enum_scalar_harness", "kani_eq_verifies"), "crates/kani-gen/src/kani/generate/enum_scalar.rs";
        "enum"),
    row!(ValueType, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "option"),
    row!(ValueType, Kani, KernelOnly, None, "crates/kani-gen/src/kani/generate/shadow.rs"; "tuple"),
    row!(ValueType, Kani, KernelOnly, None, "crates/kani-gen/src/kani/generate/shadow.rs"; "record-value"),
    row!(ValueType, Kani, Partial, None, "crates/kani-gen/src/kani/generate/clause/mod.rs"; "union"),
    row!(ValueType, Kani, Partial, None, "crates/kani-gen/src/kani/generate/graph.rs"; "reference-identity"),
    row!(ValueType, Kani, Refused, None, "crates/kani-gen/src/kani/generate/collection.rs"; "set-bag")
        .with_tool_condition(ToolCondition::CollectionCardinality),
    row!(ValueType, Kani, Partial, None, "crates/kani-gen/src/kani/generate/collection.rs"; "sequence-ordered-set")
        .with_tool_condition(ToolCondition::CollectionCardinality),
    row!(ValueType, Neither, NotImplemented, None, "crates/kani-gen/src/kani/generate/collection.rs"; "map-not-in-ir")
        .with_verus(
            CodeStatus::NotImplemented,
            None,
            "crates/verus-gen/src/lib.rs; crates/verus-gen/src/lower.rs",
        ),
    row!(ValueType, Kani, Refused, None, "crates/kani-gen/src/kani/generate/collection.rs"; "nested-values"),
    row!(ValueType, Neither, Refused, None, "crates/kani-gen/src/kani/generate/graph.rs"; "clock-clock-reference-dimension-unit"),
];
