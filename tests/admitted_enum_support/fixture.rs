//! Authentic public-facade enum fixture, shared by generator and generated native tests.

use fsl_replay::{
    compile_admitted, AdmittedContext, CompileUnit, DependencyInput, EmittedUnit, ReplayLimits,
    SourceIdentity, StageLimits,
};

fn compile_request(request: fsl_replay::CompileRequest<'_>) -> EmittedUnit<AdmittedContext> {
    let bounds = filament_exact::Bounds::new(
        filament_exact::ValueLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
        },
        filament_exact::Cancel::new(),
    );
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24),
            "storage.builder_bytes",
        ),
    );
    compile_admitted(request, &exec)
        .expect("authentic enum source compiles through the public root facade")
}

pub const SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\n\
profile v = \"filament.value.complete/v1\";\n\
ordered enum Ordered { READY, DONE, UNUSED }\n\
enum Unordered { READY, DONE, UNUSED }\n\
ordered enum Other { READY, DONE, UNUSED }\n\
function ordered_same using v(a: Ordered,b: Ordered): Boolean pure { a = b }\n\
function ordered_different using v(a: Ordered,b: Ordered): Boolean pure { a != b }\n\
function unordered_same using v(a: Unordered,b: Unordered): Boolean pure { a = b }\n\
function other_same using v(a: Other,b: Other): Boolean pure { a = b }\n";

pub fn compile(source: &str) -> EmittedUnit<AdmittedContext> {
    compile_request(fsl_replay::CompileRequest::new(
        CompileUnit {
            source: SourceIdentity::new("test", "admitted-enums.native"),
            package_name: "admitted-enums".to_owned(),
            path: "admitted-enums.native",
            bytes: source.as_bytes(),
        },
        &fsl_replay::ModelPackageInput::new(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    ))
}

pub fn imported(
    transitive: bool,
) -> (
    EmittedUnit<AdmittedContext>,
    Vec<(String, EmittedUnit<AdmittedContext>)>,
) {
    const HEADER: &str = "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n";
    let library = |identity: &str, name: &str, body: &str| fsl_replay::SuppliedLibrary {
        identity: identity.to_owned(),
        source: SourceIdentity::new("test", name),
        path: format!("{name}.native"),
        bytes: format!("{HEADER}{body}").into_bytes(),
    };
    let compile_library = |item: &fsl_replay::SuppliedLibrary, dependencies: &DependencyInput| {
        compile_request(fsl_replay::CompileRequest::new(
            CompileUnit {
                source: item.source.clone(),
                package_name: item.identity.clone(),
                path: &item.path,
                bytes: &item.bytes,
            },
            &fsl_replay::ModelPackageInput::new(),
            dependencies,
            StageLimits::default(),
            ReplayLimits::default(),
        ))
    };
    let shades = library("test/shades", "shades", "enum Shade { DARK, LIGHT }\n");
    let shade_compiled = compile_library(&shades, &DependencyInput::default());
    let mut retained = vec![(shades.identity.clone(), shade_compiled)];
    let (supplied, import) = if transitive {
        let mid = library(
            "test/mid",
            "mid",
            "import \"test/shades\" as s;\nfunction h using v(): Boolean pure { true }\n",
        );
        let mid_compiled = compile_library(
            &mid,
            &DependencyInput::new([shades.clone()]).expect("shade input"),
        );
        retained.push((mid.identity.clone(), mid_compiled));
        (vec![shades, mid], "import \"test/mid\" as m;\n")
    } else {
        (vec![shades], "import \"test/shades\" as s;\n")
    };
    let text = SOURCE.replacen(
        "ordered enum Ordered",
        &format!("{import}ordered enum Ordered"),
        1,
    );
    let compiled = compile_request(fsl_replay::CompileRequest::new(
        CompileUnit {
            source: SourceIdentity::new("test", "admitted-enums.native"),
            package_name: "admitted-enums".to_owned(),
            path: "admitted-enums.native",
            bytes: text.as_bytes(),
        },
        &fsl_replay::ModelPackageInput::new(),
        &DependencyInput::new(supplied).expect("real dependency provision"),
        StageLimits::default(),
        ReplayLimits::default(),
    ));
    (compiled, retained)
}
