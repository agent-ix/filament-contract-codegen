//! Attach the original admitted owner's unit metadata to a checked environment.

use filament_exact::{Bounds, Stop, StorageBudget};
use filament_semantic_value::declaration::TypeEnvironment;
use fsl_replay_spine::admitted::AdmittedContext;

/// Call after package/context validation and nominal closure reconstruction.
/// A missing context preserves the caller's existing context-free environment;
/// it does not authorize a nominal item or enable Quantity oracle generation.
pub(super) fn attach_owner_units(
    environment: TypeEnvironment,
    context: Option<&AdmittedContext>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<TypeEnvironment, Stop> {
    match context {
        Some(context) => {
            Ok(environment.with_units(context.unit_table().checked_copy(bounds, storage)?))
        }
        None => Ok(environment),
    }
}

#[cfg(test)]
mod tests {
    use super::attach_owner_units;
    use filament_codegen_core::core::fsl_replay::compile_admitted;
    use filament_exact::{Integer, Quantity, Rational, ValueType};
    use filament_semantic_value::declaration::TypeEnvironment;
    use fsl_foundation::SourceIdentity;
    use fsl_foundation::exec::{Exec, StorageOwner};
    use fsl_replay_base::{bounds::ReplayLimits, limits::spine_limits::StageLimits};
    use fsl_replay_spine::spine::{
        DependencyInput,
        compile::{CompileRequest, CompileUnit},
    };
    use ix_trace_rs::trace;

    #[trace("TC-029", "FR-018-AC-45")]
    #[test]
    fn preparation_preserves_the_complete_owner_table_and_returned_unit_ids() {
        let bounds = filament_exact::Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
        let exec = Exec::route_root(&bounds, StorageOwner::new(storage.clone(), "test.units"));
        let compiled = compile_admitted(
            CompileRequest::new(
                CompileUnit {
                    source: SourceIdentity::new("agent-ix", "unit-environment"),
                    package_name: "unit-environment".to_owned(),
                    path: "unit-environment.native",
                    bytes: br#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
dimension Length;
unit m : Length = rational(1, 1);
unit km : Length = rational(1000, 1) * m;
function keep using v(a: Quantity<m>): Boolean pure { true }
"#,
                },
                &fsl_model_intake::ModelPackageInput::new(),
                &DependencyInput::default(),
                StageLimits::default(),
                ReplayLimits::default(),
            ),
            &exec,
        )
        .expect("genuine owner quantity declarations compile");
        let context = compiled.context();
        let original = TypeEnvironment::default();
        let m = context
            .units()
            .find(|unit| unit.qualified_name().last().unwrap().as_str() == "m")
            .expect("the declared metre unit");
        let km = context
            .units()
            .find(|unit| unit.qualified_name().last().unwrap().as_str() == "km")
            .expect("the declared but unused kilometre unit");
        assert_ne!(m.id(), km.id());
        assert!(
            m.converts_to(km, &bounds, &storage)
                .expect("bounded conversion")
        );
        assert!(original.units().get(m.id()).is_none());
        let one = Rational::from_parts(
            &Integer::from(1_i64),
            &Integer::from(1_i64),
            &bounds,
            &storage,
        )
        .expect("bounded rational");
        let metre = Quantity::new(one, m.id());
        assert!(original.units().resolve(&metre).is_none());

        let (bounds, storage) = crate::core::ir::checked_term::reader_context();
        let context_free = super::super::admit_environment(
            None,
            Vec::new(),
            &Default::default(),
            &bounds,
            &storage,
        )
        .unwrap_or_else(|_| panic!("context-free production preparation failed"));
        assert_eq!(context_free.units(), original.units());
        let prepared = super::super::admit_environment(
            Some(context),
            Vec::new(),
            &Default::default(),
            &bounds,
            &storage,
        )
        .unwrap_or_else(|_| panic!("production preparation lost the admitted owner's units"));
        assert_eq!(prepared.units(), context.unit_table());
        for unit in [m, km] {
            let looked_up = context
                .unit_declaration(unit.node())
                .expect("lookup uses the owner's node, not a fabricated unit id");
            assert_eq!(looked_up.id(), unit.id());
            assert_eq!(prepared.units().get(unit.id()), Some(unit.quantity_unit()));
            let quantity = Quantity::new(
                Rational::from_parts(
                    &Integer::from(1_i64),
                    &Integer::from(1_i64),
                    &bounds,
                    &storage,
                )
                .expect("bounded rational"),
                unit.id(),
            );
            let resolved = prepared
                .units()
                .resolve(&quantity)
                .expect("owner metadata resolves its quantity");
            assert_eq!(resolved.quantity(), &quantity);
            assert_eq!(resolved.unit(), unit.quantity_unit());
            prepared
                .try_check_type(&ValueType::Quantity(unit.id()), &bounds, &storage)
                .expect("quantity remains a recognized type");
        }
        let preserved = attach_owner_units(prepared, None, &bounds, &storage)
            .expect("context-free owner table remains available");
        assert_eq!(preserved.units(), context.unit_table());
    }
}
