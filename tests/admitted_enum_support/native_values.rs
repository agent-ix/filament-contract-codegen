//! Native agreement values from genuine owner declarations and retained source selection.
use super::fixture::imported;
use filament_exact::{
    Bounds, Cancel, EnumMember, EnumShape, StorageBudget, StorageClass, Value, ValueLimits,
    ValueType,
};
use filament_semantic_value::enumeration::{EnumDeclaration, EnumMemberIndex, EnumValue};
use fsl_replay::{AdmittedContext, EmittedUnit};

pub struct EnumData {
    pub shape: ValueType,
    pub index: EnumMemberIndex,
    pub values: Vec<Value>,
    pub members: Vec<EnumValue>,
    pub names: Vec<String>,
}

pub fn enum_data(context: &AdmittedContext, name: &str) -> EnumData {
    let limits = ValueLimits {
        integer_bits: u64::MAX,
        decimal_digits: u64::MAX,
        scale_expansion: u64::MAX,
        text_input_bytes: u64::MAX,
        text_scalars: u64::MAX,
        normalized_scalars: u64::MAX,
        unit_edges: u64::MAX,
        value_occurrences: u64::MAX,
    };
    let bounds = Bounds::new(limits, Cancel::new());
    let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
    let admitted = context
        .enums()
        .find(|item| {
            item.qualified_name()
                .iter()
                .map(|part| part.as_str())
                .eq([name])
        })
        .expect("the source declared this enum");
    let declaration = EnumDeclaration::new(
        admitted.key().clone(),
        admitted.is_ordered(),
        admitted
            .cases()
            .iter()
            .map(|case| case.case().as_str().to_owned())
            .collect(),
        &bounds,
        &storage,
    )
    .expect("genuine declaration reconstructs within bounds")
    .expect("genuine declaration cases reconstruct");
    let wire = admitted.key();
    let mut index = EnumMemberIndex::default();
    let mut members = Vec::new();
    for case in admitted.cases() {
        let selected = context
            .enum_case(wire, case.case())
            .expect("every declared case resolves");
        let value = declaration
            .member(
                selected.case().as_str(),
                selected.key().clone(),
                &bounds,
                &storage,
            )
            .expect("the owner case is within bounds")
            .expect("the owner case belongs to its declaration");
        index
            .record(value.clone(), &bounds, &storage)
            .expect("the owner case is recorded within bounds");
        members.push(value);
    }
    let shape = ValueType::Enum(
        EnumShape::construct(
            admitted.is_ordered(),
            members.iter().map(EnumValue::variant).collect(),
            &bounds,
            &storage,
        )
        .expect("the finite fixture shape is within bounds"),
    );
    let values = members
        .iter()
        .map(|member| {
            Value::Enum(
                EnumMember::construct(
                    member.variant(),
                    u32::try_from(member.position()).expect("finite fixture rank fits u32"),
                    &bounds,
                    &storage,
                )
                .expect("the finite fixture member is within bounds"),
            )
        })
        .collect();
    let names = members
        .iter()
        .map(|member| member.case().to_owned())
        .collect();
    EnumData {
        shape,
        index,
        values,
        members,
        names,
    }
}

/// Real direct or transitive imports; returned libraries are the exact independently compiled inputs.
/// The host runner records which genuine source/dependency fixture produced these exact artifacts.
pub fn native_compilation() -> (
    EmittedUnit<AdmittedContext>,
    Vec<(String, EmittedUnit<AdmittedContext>)>,
) {
    let mode = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/context-mode"))
        .expect("the generator retained its actual source/dependency mode");
    match mode.as_str() {
        "direct" => imported(false),
        "transitive" => imported(true),
        other => panic!("unknown native fixture mode {other}"),
    }
}
