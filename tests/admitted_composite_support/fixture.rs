// SPDX-License-Identifier: AGPL-3.0-or-later
//! Authentic record and tuple sources compiled only through the public replay root.
use fsl_replay::{
    compile_admitted, AdmittedContext, CompileUnit, DependencyInput, EmittedUnit, ReplayLimits,
    SourceIdentity, StageLimits, SuppliedLibrary,
};

pub const SOURCE: &str = r#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
tuple Pair(Boolean, Boolean);
tuple OtherPair(Boolean, Boolean);
record Holder { flag: Boolean; pair: Pair; }
record OtherHolder { flag: Boolean; pair: Pair; }
enum Marker { UNUSED, ALSO_UNUSED }
function pair_same using v(a: Pair,b: Pair): Boolean pure { a = b }
function pair_different using v(a: Pair,b: Pair): Boolean pure { a != b }
function holder_same using v(a: Holder,b: Holder): Boolean pure { a = b }
function holder_different using v(a: Holder,b: Holder): Boolean pure { a != b }
function other_pair_same using v(a: OtherPair,b: OtherPair): Boolean pure { a = b }
function other_holder_same using v(a: OtherHolder,b: OtherHolder): Boolean pure { a = b }
"#;

pub fn compile(source: &str, dependencies: &DependencyInput) -> EmittedUnit<AdmittedContext> {
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 28);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.admitted_composite_compile"),
    );
    compile_admitted(
        fsl_replay::CompileRequest::new(
            CompileUnit {
                source: SourceIdentity::new("test", "admitted-composites.native"),
                package_name: "admitted-composites".to_owned(),
                path: "admitted-composites.native",
                bytes: source.as_bytes(),
            },
            &fsl_replay::ModelPackageInput::new(),
            dependencies,
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("authentic composite source compiles")
}

pub fn imported(
    transitive: bool,
) -> (
    EmittedUnit<AdmittedContext>,
    Vec<(String, EmittedUnit<AdmittedContext>)>,
) {
    let header = "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n";
    let library = |identity: &str, name: &str, body: &str| SuppliedLibrary {
        identity: identity.to_owned(),
        source: SourceIdentity::new("test", name),
        path: format!("{name}.native"),
        bytes: format!("{header}{body}").into_bytes(),
    };
    let compile_library = |item: &SuppliedLibrary, dependencies: &DependencyInput| {
        let bounds = filament_exact::Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 28);
        let exec = fsl_foundation::exec::Exec::route_root(
            &bounds,
            fsl_foundation::exec::StorageOwner::new(storage, "test.admitted_composite_library"),
        );
        compile_admitted(
            fsl_replay::CompileRequest::new(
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
            ),
            &exec,
        )
        .expect("real library compiles")
    };
    let leaf = library(
        "test/composites",
        "composites",
        "tuple ImportedPair(Boolean, Boolean);\nrecord ImportedHolder { flag: Boolean; pair: ImportedPair; }\n",
    );
    let original = compile_library(&leaf, &DependencyInput::default());
    let mut retained = vec![(leaf.identity.clone(), original)];
    let (supplied, import) = if transitive {
        let mid = library(
            "test/composite-mid",
            "composite-mid",
            "import \"test/composites\" as c;\nfunction h using v(): Boolean pure { true }\n",
        );
        let compiled = compile_library(
            &mid,
            &DependencyInput::new([leaf.clone()]).expect("original library"),
        );
        retained.push((mid.identity.clone(), compiled));
        (vec![leaf, mid], "import \"test/composite-mid\" as m;\n")
    } else {
        (vec![leaf], "import \"test/composites\" as c;\n")
    };
    let source = SOURCE.replacen("tuple Pair", &format!("{import}tuple Pair"), 1);
    (
        compile(
            &source,
            &DependencyInput::new(supplied).expect("original dependencies"),
        ),
        retained,
    )
}

pub const UNION_SOURCE: &str = r#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
record Payload { flag: Boolean; }
union Shape { Empty, Flag(Boolean), Boxed(Payload) }
union Other { Empty, Flag(Boolean), Boxed(Payload) }
union Wrap { Plain, Nested(Shape), Both(Shape, Other) }
enum Marker { ZERO, ONE }
function shape_same using v(a: Shape,b: Shape): Boolean pure { a = b }
function other_same using v(a: Other,b: Other): Boolean pure { a = b }
function wrap_same using v(a: Wrap,b: Wrap): Boolean pure { a = b }
function healthy using v(a: Boolean,b: Boolean): Boolean pure { a = b }
"#;
