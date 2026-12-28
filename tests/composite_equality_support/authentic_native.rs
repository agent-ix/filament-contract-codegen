// SPDX-License-Identifier: AGPL-3.0-or-later
//! Each legacy agreement vector retains its own genuine source/context and original scalar domains.
use fsl_replay::{
    AdmittedContext, CheckedClosureCompilation, CompileUnit, DependencyInput, EmittedUnit,
    ReplayLimits, SourceIdentity, StageLimits,
};

pub const CASES: &[&str] = &[
    "record",
    "tuple",
    "option",
    "collection",
    "recursive",
    "nested",
    "text",
    "enum",
    "conv",
    "conv_charge",
    "conv_rat_rat",
    "conv_rat_int",
    "conv_dec_rat",
    "conv_dec_dec",
    "conv_dec_int",
];

/// Boolean and bounded-integer shapes whose refinement domains fit the case cap: a record
/// with an optional field, a tuple, an option and a nested option (FR-018-AC-21..23).
pub const BOUNDED_CASE: &str = "bounded";

const BOUNDED_SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nrecord Flags { a: Boolean; b: Int[0, 2]; c: Int[0, 2]?; }\ntuple Duo(Boolean, Int[0, 2]);\nfunction fr using v(a: Flags, b: Flags): Boolean pure { a = b }\nfunction ft using v(a: Duo, b: Duo): Boolean pure { a = b }\nfunction fo using v(a: Option<Int[0, 2]>, b: Option<Int[0, 2]>): Boolean pure { a = b }\nfunction fq using v(a: Option<Option<Boolean>>, b: Option<Option<Boolean>>): Boolean pure { a = b }\nunion Shape { Empty, Flag(Boolean), Both(Boolean, Int[0, 2]) }\nfunction fu using v(a: Shape, b: Shape): Boolean pure { a = b }\n";

/// A record of two integers each bounded by the whole `i64` range: its refinement domain is
/// far above any case cap, so the refinement run is sampled (FR-015-AC-74).
pub const WIDE_CASE: &str = "wide";

const WIDE_SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nrecord Wide { a: Int[-9223372036854775808, 9223372036854775807]; b: Int[-9223372036854775808, 9223372036854775807]; }\nfunction fw using v(a: Wide, b: Wide): Boolean pure { a = b }\n";

pub fn source(case: &str) -> String {
    if case == BOUNDED_CASE {
        return BOUNDED_SOURCE.to_owned();
    }
    if case == WIDE_CASE {
        return WIDE_SOURCE.to_owned();
    }
    let (declarations, left, right, target) = match case {
        "record" => (
            "record Point { x: Integer; y: Integer; }\nrecord OtherPoint { x: Integer; y: Integer; }\n",
            "Point",
            "Point",
            None,
        ),
        "tuple" => (
            "tuple Pair(Int[-100, 100], Text[0, 16; nfc]);\n",
            "Pair",
            "Pair",
            None,
        ),
        "option" => ("", "Option<Int[-100, 100]>", "Option<Int[-100, 100]>", None),
        "collection" => (
            "",
            "Sequence<Int[-100, 100]>[0, 8]",
            "Sequence<Int[-100, 100]>[0, 8]",
            None,
        ),
        "recursive" => (
            "record SelfRecord { next: SelfRecord?; }\n",
            "SelfRecord",
            "SelfRecord",
            None,
        ),
        "nested" => (
            "record Point { x: Integer; y: Integer; }\nrecord PairOfPoints { a: Point; b: Point; }\n",
            "PairOfPoints",
            "PairOfPoints",
            None,
        ),
        "text" => ("", "Text[0, 16; nfc]", "Text[0, 16; nfc]", None),
        "enum" => (
            "ordered enum Phase { OPEN, SHUT }\n",
            "Phase",
            "Phase",
            None,
        ),
        "conv" => ("", "Int[-100, 100]", "Integer", Some("Integer")),
        "conv_charge" => (
            "",
            "Int[-100, 100]",
            "Decimal[-100, 100; 0, 0; nearest-even]",
            Some("Decimal[-100, 100; 0, 0; nearest-even]"),
        ),
        "conv_rat_rat" => (
            "",
            "Rational[-10, 10; 1, 1]",
            "Rational[-100, 100; 1, 5]",
            Some("Rational[-100, 100; 1, 5]"),
        ),
        "conv_rat_int" => ("", "Rational[-50, 50; 1, 1]", "Integer", Some("Integer")),
        "conv_dec_rat" => (
            "",
            "Decimal[-100, 100; 0, 0; nearest-even]",
            "Rational[-100, 100; 1, 5]",
            Some("Rational[-100, 100; 1, 5]"),
        ),
        "conv_dec_dec" => (
            "",
            "Decimal[-100, 100; 0, 0; nearest-even]",
            "Decimal[-1000, 1000; 0, 2; nearest-even]",
            Some("Decimal[-1000, 1000; 0, 2; nearest-even]"),
        ),
        "conv_dec_int" => (
            "",
            "Decimal[-100, 100; 0, 0; nearest-even]",
            "Integer",
            Some("Integer"),
        ),
        other => panic!("unknown agreement source case {other}"),
    };
    let left_expression =
        target.map_or_else(|| "a".to_owned(), |target| format!("convert<{target}>(a)"));
    format!(
        "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n{declarations}function f using v(a: {left},b: {right}): Boolean pure {{ {left_expression} = b }}\n"
    )
}

pub fn compile(case: &str) -> EmittedUnit<AdmittedContext> {
    assert!(
        CASES.contains(&case) || case == BOUNDED_CASE || case == WIDE_CASE,
        "the retained source case is declared"
    );
    compile_source(&source(case))
}

pub fn compile_source(source: &str) -> EmittedUnit<AdmittedContext> {
    let bounds = source_bounds();
    fsl_replay::compile_admitted(
        fsl_replay::CompileRequest::new(
            source_unit(source),
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &source_exec(&bounds),
    )
    .expect("the original agreement source must admit before any key is used")
}

pub fn acquire_source(
    source: &str,
    stage_limits: StageLimits,
    replay_limits: ReplayLimits,
) -> CheckedClosureCompilation {
    let bounds = source_bounds();
    fsl_replay::acquire_checked_closure(
        source_unit(source),
        &fsl_model_intake::ModelPackageInput::new(),
        &DependencyInput::default(),
        stage_limits,
        replay_limits,
        &source_exec(&bounds),
    )
    .expect("the original agreement source and its checked closure must admit")
}

fn source_unit(source: &str) -> CompileUnit<'_> {
    CompileUnit {
        source: SourceIdentity::new("test", "composite-agreement.native"),
        package_name: "composite-agreement".to_owned(),
        path: "composite-agreement.native",
        bytes: source.as_bytes(),
    }
}

fn source_bounds() -> filament_exact::Bounds {
    filament_exact::Bounds::new(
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
    )
}

fn source_exec(bounds: &filament_exact::Bounds) -> fsl_foundation::exec::Exec<'_> {
    fsl_foundation::exec::Exec::route_root(
        bounds,
        fsl_foundation::exec::StorageOwner::new(
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24),
            "storage.builder_bytes",
        ),
    )
}
