//! Production rendering over real checked value functions.

use filament_contract_codegen::aot::{render_rust, RenderError};
use filament_exact::{Bounds, Cancel, StorageBudget, StorageClass};
use filament_semantic_value::checking::{CheckMode, CheckingLimits};
use filament_semantic_value::provenance::OccurrenceKey;
use fsl_eval::execution::{PrepareLimits, PrepareSteps};
use fsl_eval::value::S6aRewardEvaluator;
use fsl_foundation::identity_text::WireLimits;
use fsl_package::{emit, CheckedPackage, EmitLimits, EmitRequest};
use fsl_plan::aot::{ContentDigest, Projection, ProjectionError};
use fsl_plan::{coverage, lower, Root};
use fsl_semantics::check::PackageDeclarations;
use ix_trace_rs::trace;

const SOURCE: &str = concat!(
    "language \"ix:native\" edition \"1-draft\";\n",
    "profile v = \"filament.value.complete/v1\";\n",
    "function add_one using v(n: Int[0, 9]): Int[1, 10] pure { n + 1 }\n",
    "function choose using v(p: Boolean, n: Int[0, 9]): Int[0, 10] pure { if p then add_one(n) else 0 }\n",
    "function countdown using v(n: Int[0, 9]): Boolean pure decreases(n) { if n = 0 then true else countdown(n - 1) }\n",
);

fn package(bounds: &Bounds, storage: &StorageBudget) -> CheckedPackage {
    let parser = fsl_cst::ParserContext::new();
    let parsed = fsl_cst::parse(
        &parser,
        fsl_foundation::SourceIdentity::new("test", "aot-rust"),
        "aot-rust.native",
        SOURCE.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("parse checked fixture");
    let declarations = PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "aot-rust".to_owned(),
        fsl_forms::build_unit(&parsed).expect("build fixture forms"),
        Vec::new(),
        Vec::new(),
        bounds,
        storage,
    )
    .expect("assemble fixture");
    CheckedPackage::link(
        declarations
            .check(
                CheckMode::Linked,
                CheckingLimits::default(),
                &S6aRewardEvaluator,
            )
            .expect("check fixture"),
    )
}

fn lower_entry(
    package: &CheckedPackage,
    name: &str,
    digest: ContentDigest,
    wire: &WireLimits<'_>,
    meter: &mut PrepareSteps<'_>,
) -> Projection {
    let graph = package.checker_record();
    let state = graph
        .checked()
        .functions()
        .callable(name)
        .expect("selected callable");
    let (index, _) = (0..)
        .map_while(|index| {
            graph
                .function_identity_at(index)
                .map(|identity| (index, identity))
        })
        .find(|(_, identity)| identity == state.identity())
        .expect("selected callable index");
    let function = graph
        .checked()
        .functions()
        .function_state(index)
        .expect("checked function");
    let (node, origin, _) = graph
        .occurrences(wire.bounds, wire.storage)
        .expect("checked occurrences")
        .find(|(_, _, location)| *location == function.body().location())
        .expect("body selection");
    let lowered =
        lower(graph, &[Root::Function(index)], coverage(), meter).expect("lower checked entry");
    let selected = *lowered.roots[0].as_ref().expect("covered shared plan");
    Projection::freeze(
        lowered.plan,
        &[(&OccurrenceKey::new(node, origin), selected)],
        digest,
        wire,
    )
    .expect("freeze checked projection")
}

#[test]
#[trace("FR-1059-AC-1", "FR-1059-AC-7")]
fn renders_checked_blocks_and_refuses_unavailable_targets() {
    let cancel = Cancel::new();
    let bounds = Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        cancel.clone(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let wire = WireLimits::new(&bounds, &storage);
    let package = package(&bounds, &storage);
    let emitted = emit(&package, &EmitRequest::new(EmitLimits::fixture())).expect("E5 fixture");
    let digest = ContentDigest::package(emitted.package().bytes());
    let limits = PrepareLimits::default();
    let mut meter = PrepareSteps::new(&limits, &cancel);
    let projection = lower_entry(&package, "choose", digest, &wire, &mut meter);
    let rust = render_rust(&projection, &mut meter).expect("render selected checked entry");
    syn::parse_file(&rust.source).expect("generated body parses as Rust");
    assert!(rust.source.contains("runtime.invoke_function("));
    assert!(rust.source.contains("runtime.invoke(OpId("));
    assert!(rust.source.contains(".wrapping_add("));
    assert!(rust.source.contains("if slots["));
    assert!(rust
        .regions
        .windows(2)
        .all(|ranges| ranges[0].bytes.end <= ranges[1].bytes.start));
    assert!(rust
        .regions
        .iter()
        .any(|region| rust.source[region.bytes.clone()].contains(".wrapping_add(")));
    let deterministic = render_rust(&projection, &mut PrepareSteps::new(&limits, &cancel))
        .expect("repeat rendering");
    assert_eq!(rust.source, deterministic.source);

    let tail = lower_entry(&package, "countdown", digest, &wire, &mut meter);
    assert!(matches!(
        render_rust(&tail, &mut meter),
        Err(RenderError::Projection(ProjectionError::Unsupported {
            construct: "tail call",
            ..
        }))
    ));
}
