//! Proposed genuine-source regression. No source conversion node is claimed.
mod generated {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));

    #[ix_trace_rs::trace("FR-018-AC-43", "TC-029")]
    #[test]
    fn prepared_numeric_descriptors_preserve_exact_source_domains() {
        let compiled = super::compile_source();
        let prepared =
            super::with_owners(|bounds, storage| environment_numeric(None, bounds, storage))
                .expect("actual context-free package preparation");
        assert!(prepared.context.is_none());
        assert!(!prepared.requires_context);
        assert_eq!(prepared.left_source, super::bounded_integer());
        assert_eq!(prepared.left_target, Some(exact::ValueType::Integer));
        assert_eq!(prepared.right_source, exact::ValueType::Integer);
        assert_eq!(prepared.right_target, None);
    }
}
use filament_exact::{
    Bounds, Cancel, Integer, IntegerInterval, Outcome, StorageBudget, StorageClass, Value,
    ValueLimits, ValueType,
};
use filament_semantic_value::declaration::{EqualityOperand, EqualityOperator, TypeEnvironment};
use ix_trace_rs::trace;

const OWNER_LIMITS: ValueLimits = ValueLimits {
    integer_bits: u64::MAX,
    decimal_digits: u64::MAX,
    scale_expansion: u64::MAX,
    text_input_bytes: u64::MAX,
    text_scalars: u64::MAX,
    normalized_scalars: u64::MAX,
    unit_edges: u64::MAX,
    value_occurrences: u64::MAX,
};

fn with_owners<T>(run: impl FnOnce(&Bounds, &StorageBudget) -> T) -> T {
    let bounds = Bounds::new(OWNER_LIMITS, Cancel::new());
    let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
    run(&bounds, &storage)
}

fn compile(
    source: fsl_replay::CompileUnit<'_>,
) -> fsl_replay::EmittedUnit<fsl_replay::AdmittedContext> {
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        Cancel::new(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 28);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.admitted_integer_compile"),
    );
    fsl_replay::compile_admitted(
        fsl_replay::CompileRequest::new(
            source,
            &fsl_replay::ModelPackageInput::new(),
            &fsl_replay::DependencyInput::default(),
            fsl_replay::StageLimits::default(),
            fsl_replay::ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("actual source package compiles")
}

fn compile_source() -> fsl_replay::EmittedUnit<fsl_replay::AdmittedContext> {
    let source = "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nfunction f using v(a: Int[0, 9],b: Integer): Boolean pure { convert<Integer>(a) = b }\n";
    compile(fsl_replay::CompileUnit {
        source: fsl_replay::SourceIdentity::new("test", "admitted-enums.native"),
        package_name: "admitted-enums".to_owned(),
        path: "admitted-enums.native",
        bytes: source.as_bytes(),
    })
}
fn bounded_integer() -> ValueType {
    ValueType::Int(
        with_owners(|bounds, storage| {
            IntegerInterval::construct(Integer::from(0_i64), Integer::from(9_i64), bounds, storage)
        })
        .expect("valid source interval"),
    )
}
const LIMITS: ValueLimits = ValueLimits {
    integer_bits: 1000,
    decimal_digits: 1000,
    scale_expansion: 1000,
    text_input_bytes: 1000,
    text_scalars: 1000,
    normalized_scalars: 1000,
    unit_edges: 1000,
    value_occurrences: 1000,
};
fn observed(run: impl FnOnce(&Bounds, &StorageBudget) -> Outcome<bool>) -> Outcome<bool> {
    let bounds = Bounds::new(LIMITS, Cancel::new());
    let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
    run(&bounds, &storage)
}

#[trace("FR-018-AC-43", "TC-029")]
#[test]
fn unbounded_right_values_outside_sibling_interval_still_complete() {
    let compiled = compile_source();
    let prepared = with_owners(|bounds, storage| {
        generated::environment_numeric(Some(compiled.context()), bounds, storage)
    })
    .expect("same original context");
    let no_context =
        with_owners(|bounds, storage| generated::environment_numeric(None, bounds, storage))
            .expect("context-free preparation");
    let environment = TypeEnvironment::default();
    let checked = with_owners(|bounds, storage| {
        environment.check_equality(
            EqualityOperator::Equal,
            EqualityOperand::converted(bounded_integer(), ValueType::Integer),
            EqualityOperand::typed(ValueType::Integer),
            &filament_semantic_value::enumeration::EnumMemberIndex::default(),
            bounds,
            storage,
        )
    })
    .expect("FSpec admits Int[0,9] to unbounded Integer");
    for left in [0_i64, 9] {
        for right in [-100_i64, -1, 0, 9, 10, 42, 100] {
            let l = Value::Integer(Integer::from(left));
            let r = Value::Integer(Integer::from(right));
            let direct =
                observed(|bounds, storage| checked.evaluate(&environment, &l, &r, bounds, storage));
            assert_eq!(direct, Outcome::Completed(left == right));
            let actual = observed(|bounds, storage| {
                generated::oracle_numeric(&prepared, &l, &r, bounds, storage)
            });
            assert_eq!(
                actual, direct,
                "right source Integer is not Int[0,9]: ({left},{right})"
            );
            assert_eq!(
                observed(|bounds, storage| {
                    generated::oracle_numeric(&no_context, &l, &r, bounds, storage)
                }),
                direct
            );
        }
    }
    for left in [-1_i64, 10] {
        let l = Value::Integer(Integer::from(left));
        let r = Value::Integer(Integer::from(42_i64));
        let direct =
            observed(|bounds, storage| checked.evaluate(&environment, &l, &r, bounds, storage));
        assert_eq!(
            direct,
            Outcome::Stopped(filament_exact::Stop::Semantic(
                filament_exact::SemanticStop::Refused(filament_exact::Refusal::CheckedInvariant {
                    cause: filament_exact::CheckedInvariantCause::EqualityOperandSourceNotAdmitted,
                }),
            )),
            "left source bound is preserved"
        );
        let actual = observed(|bounds, storage| {
            generated::oracle_numeric(&prepared, &l, &r, bounds, storage)
        });
        assert_eq!(actual, direct, "fix must not widen left Int source");
    }
}

#[trace("FR-018-AC-40", "FR-018-AC-42", "TC-029")]
#[test]
fn context_free_constructor_rejects_explicit_wrong_context() {
    let other = compile(fsl_replay::CompileUnit {
        source: fsl_replay::SourceIdentity::new("test", "other.native"),
        package_name: "other".to_owned(),
        path: "other.native",
        bytes: b"language \"ix:native\" edition \"1-draft\"; profile v = \"filament.value.complete/v1\"; function other using v(): Boolean pure { true }",
    });
    assert!(matches!(
        with_owners(|bounds, storage| {
            generated::environment_numeric(Some(other.context()), bounds, storage)
        }),
        Err(generated::EnvironmentError::ContextPackageMismatch { .. })
    ));
}
