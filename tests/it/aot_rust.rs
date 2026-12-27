//! Production rendering over real checked value functions.

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use filament_contract_codegen::aot::{
    assemble_crate, generate_value_function, render_rust, ArchiveRegion, CrateInputs, RenderError,
};
use filament_exact::{Bounds, Cancel, Origin, Role, StorageBudget, StorageClass};
use filament_semantic_value::checking::{CheckMode, CheckingLimits};
use filament_semantic_value::provenance::OccurrenceKey;
use fsl_eval::execution::{PrepareLimits, PrepareSteps};
use fsl_eval::value::S6aRewardEvaluator;
use fsl_foundation::identity_text::WireLimits;
use fsl_package::contract_model::{NativeJoinLocus, NativeJoinLocusSource};
use fsl_package::input_preparation::InputPreparation;
use fsl_package::{
    read_original_package, AnalysisView, BarePackage, BareSupply, CanonicalPackageRead,
    CheckedPackage, EmitLimits, OriginalPackageRead, ReadEqualityRows, ReadIdentityRows,
    V2ReadLimits,
};
use fsl_plan::aot::{Projection, ProjectionError, ReaderInput};
use fsl_plan::{coverage, lower, CallKind, Instr, Machine, Root, Terminator};
use fsl_semantics::check::PackageDeclarations;
use fsl_semantics::library::bundle::DefinitionCatalog;
use fsl_semantics::library::LibraryName;
use fsl_semantics::model::intake::ModelPackageInput;
use ix_trace_rs::trace;

const SOURCE: &str = concat!(
    "language \"ix:native\" edition \"1-draft\";\n",
    "profile v = \"filament.value.complete/v1\";\n",
    "function add_one using v(n: Int[0, 9]): Int[1, 10] pure { n + 1 }\n",
    "function add_words using v(a: Int[0, 9], b: Int[0, 9]): Integer pure { a + b }\n",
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
    read: &OriginalPackageRead<'_>,
    name: &str,
    wire: &WireLimits<'_>,
    meter: &mut PrepareSteps<'_>,
) -> (Projection, OccurrenceKey) {
    let graph = read.admitted_read().source().checker_record();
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
    let projection = Projection::freeze_source(lowered, &[(&occurrence, selected)], read, wire)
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
    let read = read_original_package(
        &package,
        LibraryName::new("test:aot-rust").expect("fixture package identity"),
        &ModelPackageInput::new(),
        V2ReadLimits::fixture(),
        EmitLimits::fixture(),
        &cancel,
    )
    .expect("original E5 fixture");
    let limits = PrepareLimits::default();
    let mut meter = PrepareSteps::new(&limits, &cancel);
    let (projection, occurrence) = lower_entry(&read, "choose", &wire, &mut meter);
    let rust = render_rust(&projection, &mut meter).expect("render selected checked entry");
    syn::parse_file(&rust.source).expect("generated body parses as Rust");
    assert!(rust.source.contains("runtime.invoke_function("));
    assert!(rust.source.contains("if slots["));
    let addition = projection
        .functions()
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instrs)
        .find_map(|instruction| match instruction {
            Instr::Kernel {
                op,
                args: [Some(_), Some(_)],
                ..
            } => Some(op),
            _ => None,
        })
        .expect("the checked addition with an exact literal uses the boxed kernel");
    let checked_call = format!("runtime.invoke(OpId({}),", addition.0);
    assert!(rust
        .regions
        .windows(2)
        .all(|ranges| ranges[0].bytes.end <= ranges[1].bytes.start));
    assert!(rust
        .regions
        .iter()
        .any(|region| rust.source[region.bytes.clone()].contains(&checked_call)));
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
        package_bytes: read.admitted_read().canonical_bytes(),
        occurrences: &[&occurrence],
        identity_witness: b"[]",
        equality_witness: Some(b"[]"),
        executor_interface: "filament.aot-call/v1",
        dependencies: &[],
        plan_bytes: 1 << 20,
    };
    let archive = assemble_crate(&projection, &inputs, &wire, &mut meter).expect("crate archive");
    let members = crate_members(&archive.bytes);
    assert_eq!(&archive.bytes[members[5].1.clone()], inputs.package_bytes);
    assert_eq!(&archive.bytes[members[7].1.clone()], rust.source.as_bytes());
    assert!(
        matches!(&archive.regions[0], ArchiveRegion::Plan { bytes, .. } if bytes == &members[6].1)
    );
    assert!(archive.regions.iter().any(|region| match region {
        ArchiveRegion::Rust { bytes, .. } => std::str::from_utf8(&archive.bytes[bytes.clone()])
            .unwrap()
            .contains(&checked_call),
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

    let (native, _) = lower_entry(&read, "add_words", &wire, &mut meter);
    let native_check = native
        .functions()
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instrs)
        .find_map(|instruction| match instruction {
            Instr::Native {
                machine: Machine::Add,
                check,
                ..
            } => Some(check),
            _ => None,
        })
        .expect("two bounded register parameters produce the proved native addition");
    let native_rust = render_rust(&native, &mut meter).expect("render proved native addition");
    syn::parse_file(&native_rust.source).expect("generated native Rust parses");
    let native_call = format!("runtime.invoke(OpId({}),", native_check.0);
    assert!(native_rust.regions.iter().any(|region| {
        let source = &native_rust.source[region.bytes.clone()];
        source
            .find(&native_call)
            .zip(source.find(".wrapping_add("))
            .is_some_and(|(check, add)| check < add)
    }));

    let (recursive, _) = lower_entry(&read, "countdown", &wire, &mut meter);
    let activation = recursive
        .functions()
        .iter()
        .flat_map(|function| &function.blocks)
        .find_map(|block| match &block.end {
            Terminator::Call {
                kind: CallKind::Activation,
                location,
                ..
            } => Some(location),
            _ => None,
        })
        .expect("the guarded checked recursion needs to resume an activation");
    assert!(matches!(
        render_rust(&recursive, &mut meter),
        Err(RenderError::Projection(ProjectionError::Unsupported {
            construct: "call requiring a heap activation",
            location,
        })) if location.as_ref() == activation
    ));
}

fn crate_members(bytes: &[u8]) -> Vec<(&str, Range<usize>)> {
    let mut members = Vec::new();
    let mut offset = 0;
    loop {
        let header = &bytes[offset..offset + 512];
        if header.iter().all(|&byte| byte == 0) {
            assert_eq!(&bytes[offset..], &[0; 1024]);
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
        assert!(bytes[end..offset].iter().all(|&byte| byte == 0));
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
    members
}

#[test]
#[ignore = "requires the independently built FSL qualification launcher and a fresh output path"]
#[trace("FR-1059-AC-7", "FR-1059-AC-9")]
fn materializes_renderer_archive_for_the_independent_child_check() {
    let fixture =
        PathBuf::from(std::env::var_os("CG_AOT_FSL_FIXTURE").expect("FSL qualification fixture"));
    let output = PathBuf::from(std::env::var_os("CG_AOT_SMOKE_CRATE").expect("fresh output path"));
    let profile = PathBuf::from(
        std::env::var_os("CG_AOT_RUNTIME_PROFILE")
            .expect("resolved standalone runtime manifest and lock"),
    );
    let revision = std::env::var("CG_AOT_RUNTIME_REVISION").expect("exact selected FSL revision");
    let (cargo_manifest, cargo_lock) = qualification_runtime_profile(&profile, &revision);
    let read = |path: &str| fs::read(fixture.join(path)).expect("independent FSL fixture member");
    let main = read("src/main.rs");
    assert!(std::str::from_utf8(&main)
        .unwrap()
        .contains("body::compiled_body"));
    let package_bytes = read("package.qpkg");
    let identity_bytes = read("identities.json");
    let equality_bytes = read("equality.json");

    let cancel = Cancel::new();
    let bounds = Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        cancel.clone(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 25);
    let wire = WireLimits::new(&bounds, &storage);
    let evidence =
        fsl_package::checked_package_evidence(&ModelPackageInput::new(), &Default::default())
            .expect("independent fixture package evidence");
    let admitted = CanonicalPackageRead::admit(
        &package_bytes,
        &evidence,
        &DefinitionCatalog::default(),
        V2ReadLimits::fixture(),
        &bounds,
        &storage,
    )
    .expect("E5 admission without source");
    let identities =
        ReadIdentityRows::read(&identity_bytes, admitted.admitted(), &bounds, &storage)
            .expect("the E5 package joins the original identity witness");
    let equality = ReadEqualityRows::read(&equality_bytes, admitted.admitted(), &bounds, &storage)
        .expect("the E5 package joins the original equality witness");
    let bare = BarePackage::new(admitted.admitted())
        .with_supply(
            BareSupply {
                identities: &identities,
                equality: Some(&equality),
            },
            &bounds,
            &storage,
        )
        .expect("reader owns the admitted E5 package");
    let world = bare
        .world_with_source_objects(&bounds, &storage)
        .expect("admitted checked world");
    let function = bare
        .value_function("same")
        .expect("the FSL fixture selects equality");
    let node = bare
        .node_key(&function.node, &bounds, &storage)
        .expect("portable function identity")
        .expect("function has a structural identity");
    let role = Role::construct(
        function.declaration.role.as_wire().to_owned(),
        &bounds,
        &storage,
    )
    .expect("checked declaration role");
    let origin = Origin::construct(role, function.declaration.ordinal, &bounds, &storage)
        .expect("checked declaration origin");
    let occurrence = OccurrenceKey::new(node, origin);
    let request = ReaderInput::new(admitted.binding(), &bare, &world, &function, &occurrence)
        .expect("strict E5 graph, package bytes and selected function share one admission");
    let mut preparation = InputPreparation::new(
        &bounds,
        &storage,
        NativeJoinLocus {
            source: NativeJoinLocusSource::Package,
            form: "aot-codegen-qualification",
        },
    );
    let prepare_limits = PrepareLimits::default();
    let mut meter = PrepareSteps::new(&prepare_limits, &cancel);
    let archive = generate_value_function(
        &request,
        &mut preparation,
        &CrateInputs {
            cargo_manifest: &cargo_manifest,
            cargo_lock: &cargo_lock,
            child_main: &main,
            package: admitted.name(),
            package_bytes: &package_bytes,
            occurrences: &[&occurrence],
            identity_witness: &identity_bytes,
            equality_witness: Some(&equality_bytes),
            executor_interface: "filament.aot-call/v1",
            dependencies: &[],
            plan_bytes: 1 << 20,
        },
        &wire,
        &mut meter,
    )
    .expect("render Rust from the package-only checked input");

    fs::create_dir(&output).expect("new Codegen standalone verification directory");
    fs::create_dir(output.join("src")).expect("generated Rust source directory");
    fs::write(output.join("crate.tar"), &archive.bytes).expect("exact generated crate archive");
    for (member, payload) in crate_members(&archive.bytes) {
        if member == "plan.json" {
            assert_eq!(
                &archive.bytes[payload.clone()],
                read("plan.json").as_slice()
            );
        }
        fs::write(output.join(member), &archive.bytes[payload])
            .expect("extract validated fixed member");
    }
    for name in ["request.bin", "expected.json", "rust-toolchain.toml"] {
        fs::write(output.join(name), read(name)).expect("external verification input");
    }
    let body = fs::read_to_string(output.join("src/body.rs")).expect("rendered Rust body");
    syn::parse_file(&body).expect("valid Rust from the production body renderer");
    assert!(body.contains("pub fn compiled_body("));
    assert_ne!(body.as_bytes(), read("src/body.rs"));
}

fn qualification_runtime_profile(directory: &Path, revision: &str) -> (Vec<u8>, Vec<u8>) {
    assert_eq!(
        revision.len(),
        40,
        "the profile requires a full Git commit ID"
    );
    assert!(revision
        .bytes()
        .all(|digit| digit.is_ascii_digit() || (b'a'..=b'f').contains(&digit)));
    let manifest = fs::read(directory.join("Cargo.toml")).expect("standalone runtime manifest");
    let lock = fs::read(directory.join("Cargo.lock")).expect("resolved standalone runtime lock");
    let source = format!(
        "source = \"git+https://github.com/agent-ix/filament-spec-language?rev={revision}#{revision}\""
    );
    let lock_text = std::str::from_utf8(&lock).expect("Cargo lock UTF-8");
    let mut locked = std::collections::BTreeSet::new();
    for package in lock_text.split("[[package]]").skip(1) {
        let name = package
            .lines()
            .find_map(|line| line.strip_prefix("name = \"")?.strip_suffix('"'))
            .expect("locked package name");
        if name.starts_with("fsl-") {
            assert!(
                package.lines().any(|line| line == source),
                "wrong FSL source for {name}"
            );
            assert!(locked.insert(name), "multiple locked identities for {name}");
        }
    }
    assert!([
        "fsl-eval",
        "fsl-foundation",
        "fsl-package",
        "fsl-plan",
        "fsl-semantics"
    ]
    .into_iter()
    .all(|name| locked.contains(name)));
    (manifest, lock)
}
