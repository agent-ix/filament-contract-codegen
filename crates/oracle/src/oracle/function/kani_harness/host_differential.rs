// The emitted differential runs only in the native test build of this harness.
#[cfg(all(test, not(kani)))]
mod host_differential {
    use super::*;
    use filament_contract_codegen::oracle::function::kani_harness::{
        admitted_body_location, KaniFunctionRequest,
    };
    use filament_contract_codegen::oracle::function::owner_path::acquire_checked_source;
    use filament_contract_codegen::{CheckedFunctionErrorCode, CheckedFunctionResources};
    use filament_contract_model::CheckedPackageV2ReadResult;
    use fsl_replay_engine::application::CheckedClosureCompilation;

    #[derive(Debug, Eq, PartialEq)]
    pub(super) enum Difference {
        ReaderRefused,
        ReaderIncomplete,
        ReaderCatalogUnavailable,
        ReaderHostAllocationFailed,
        Inputs,
        Owner(CheckedFunctionErrorCode),
        MissingLocation,
        Environment,
        Parameters,
        Result,
        Location,
        Limits,
        Cancellation,
    }

    pub(super) fn embedded_request() -> KaniFunctionRequest {
        KaniFunctionRequest::from_embedded(include_str!("function-inputs.json"))
            .expect("the emitted request must decode")
    }

    pub(super) fn admitted(
        request: &KaniFunctionRequest,
        bytes: &[u8],
    ) -> Result<Box<CheckedPackageV2>, Difference> {
        match request.read_bytes(bytes).map_err(|_| Difference::Inputs)? {
            CheckedPackageV2ReadResult::Admitted(value) => Ok(value),
            CheckedPackageV2ReadResult::Refused(_) => Err(Difference::ReaderRefused),
            CheckedPackageV2ReadResult::Incomplete(_) => Err(Difference::ReaderIncomplete),
            CheckedPackageV2ReadResult::CatalogUnavailable(_) => {
                Err(Difference::ReaderCatalogUnavailable)
            }
            CheckedPackageV2ReadResult::HostAllocationFailed(_) => {
                Err(Difference::ReaderHostAllocationFailed)
            }
        }
    }

    pub(super) fn acquire(
        package: &CheckedPackageV2,
        request: &KaniFunctionRequest,
        resources: &CheckedFunctionResources,
    ) -> Result<CheckedClosureCompilation, Difference> {
        request
            .source
            .with_checked(resources.clone(), |source| {
                acquire_checked_source(package, &source)
            })
            .map_err(|_| Difference::Inputs)?
            .map_err(|cause| Difference::Owner(cause.code()))
    }

    pub(super) fn compare(
        package: &CheckedPackageV2,
        acquired: &CheckedClosureCompilation,
        function: &CheckedNodeId,
        resources: &CheckedFunctionResources,
        rebuild: impl FnOnce(&CheckedFunctionResources) -> PreparedFunction,
    ) -> Result<(), Difference> {
        let selection = select_checked_callable(package, package, function, acquired)
            .map_err(|cause| Difference::Owner(cause.code()))?;
        let location =
            admitted_body_location(package, function).ok_or(Difference::MissingLocation)?;
        // PreparedFunction::new reads declarations from this checked owner via
        // checked_function_declarations before assembling the environment.
        let genuine = PreparedFunction::new(package, acquired, &selection, resources, location)
            .map_err(|cause| Difference::Owner(cause.code()))?;
        let rebuilt = rebuild(resources);
        if genuine.environment != rebuilt.environment {
            return Err(Difference::Environment);
        }
        if genuine.parameters != rebuilt.parameters {
            return Err(Difference::Parameters);
        }
        if genuine.result != rebuilt.result {
            return Err(Difference::Result);
        }
        if genuine.location != rebuilt.location {
            return Err(Difference::Location);
        }
        Ok(())
    }

    pub(super) fn differential(
        request: &KaniFunctionRequest,
        rebuild: impl FnOnce(&CheckedFunctionResources) -> PreparedFunction,
    ) -> Result<(), Difference> {
        let package = admitted(request, &request.package_bytes)?;
        let resources = request.source.body_resources.rebuild();
        let emitted = descriptor_resources();
        if resources.environment_limits != emitted.environment_limits {
            return Err(Difference::Limits);
        }
        if resources.cancel.cause() != emitted.cancel.cause() {
            return Err(Difference::Cancellation);
        }
        let acquired = acquire(&package, request, &resources)?;
        compare(&package, &acquired, &request.function, &resources, rebuild)
    }

    #[test]
    fn prepared_function_matches_checked_owner() {
        assert_eq!(
            differential(&embedded_request(), descriptor_prepared),
            Ok(())
        );
    }
}
