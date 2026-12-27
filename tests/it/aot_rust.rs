//! Production rendering over real checked value functions.

use filament_contract_codegen::aot::{
    assemble_crate, render_rust, ArchiveRegion, CrateInputs, RenderError,
};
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
) -> (Projection, OccurrenceKey) {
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
    let occurrence = OccurrenceKey::new(node, origin);
    let projection = Projection::freeze(lowered.plan, &[(&occurrence, selected)], digest, wire)
        .expect("freeze checked projection");
    (projection, occurrence)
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
    let (projection, occurrence) = lower_entry(&package, "choose", digest, &wire, &mut meter);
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

    // These linker inputs exercise archive identity and layout. Child execution
    // is qualified separately with the FSL-supplied entry and runtime lock.
    let inputs = CrateInputs {
        cargo_manifest:
            b"[package]\nname = \"aot-probe\"\nversion = \"0.0.0\"\nedition = \"2021\"\n",
        cargo_lock: b"version = 4\n",
        child_main: b"mod body;\nfn main() {}\n",
        package: "test:aot-rust",
        package_bytes: emitted.package().bytes(),
        occurrences: &[&occurrence],
        identity_witness: b"[]",
        equality_witness: Some(b"[]"),
        executor_interface: "filament.aot-call/v1",
        dependencies: &[],
        plan_bytes: 1 << 20,
    };
    let archive = assemble_crate(&projection, &inputs, &wire, &mut meter).expect("crate archive");
    let mut members = Vec::new();
    let mut offset = 0;
    loop {
        let header = &archive.bytes[offset..offset + 512];
        if header.iter().all(|&byte| byte == 0) {
            assert_eq!(&archive.bytes[offset..], &[0; 1024]);
            break;
        }
        let end = header[..100]
            .iter()
            .position(|&byte| byte == 0)
            .expect("short member name");
        let path = std::str::from_utf8(&header[..end]).expect("portable path");
        assert_eq!(&header[100..108], b"0000644\0");
        assert_eq!(&header[136..148], b"00000000000\0");
        assert_eq!(&header[257..265], b"ustar\x0000");
        let number =
            |text: &[u8]| usize::from_str_radix(std::str::from_utf8(text).unwrap(), 8).unwrap();
        let size = number(&header[124..135]);
        let checksum = header
            .iter()
            .enumerate()
            .map(|(at, &byte)| {
                if (148..156).contains(&at) {
                    usize::from(b' ')
                } else {
                    usize::from(byte)
                }
            })
            .sum::<usize>();
        assert_eq!(number(&header[148..154]), checksum);
        let start = offset + 512;
        let end = start + size;
        offset = end.div_ceil(512) * 512;
        assert!(archive.bytes[end..offset].iter().all(|&byte| byte == 0));
        members.push((path, start..end));
    }
    assert_eq!(
        members.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        [
            "Cargo.lock",
            "Cargo.toml",
            "aot.json",
            "equality.json",
            "identities.json",
            "package.qpkg",
            "plan.json",
            "src/body.rs",
            "src/main.rs",
        ]
    );
    assert_eq!(&archive.bytes[members[5].1.clone()], inputs.package_bytes);
    assert_eq!(&archive.bytes[members[7].1.clone()], rust.source.as_bytes());
    assert!(
        matches!(&archive.regions[0], ArchiveRegion::Plan { bytes, .. } if bytes == &members[6].1)
    );
    assert!(archive.regions.iter().any(|region| match region {
        ArchiveRegion::Rust { bytes, .. } => std::str::from_utf8(&archive.bytes[bytes.clone()])
            .unwrap()
            .contains(".wrapping_add("),
        ArchiveRegion::Plan { .. } => false,
    }));
    let repeat =
        assemble_crate(&projection, &inputs, &wire, &mut meter).expect("deterministic archive");
    assert_eq!(archive.bytes, repeat.bytes);
    assert_eq!(archive.digest, repeat.digest);
    let wrong = CrateInputs {
        package_bytes: b"different package",
        ..inputs
    };
    assert!(matches!(
        assemble_crate(&projection, &wrong, &wire, &mut meter),
        Err(RenderError::Projection(ProjectionError::Binding))
    ));

    let (tail, _) = lower_entry(&package, "countdown", digest, &wire, &mut meter);
    assert!(matches!(
        render_rust(&tail, &mut meter),
        Err(RenderError::Projection(ProjectionError::Unsupported {
            construct: "tail call",
            ..
        }))
    ));
}
