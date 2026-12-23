//! NFR-005 / TC-042: no panic token on a generation or analysis path.
//!
//! The scan (AC-1), the public-surface seam (AC-3) and the body scan of the selected
//! functions (AC-8) live here. The seams that are private to the crate (AC-2, AC-4 to AC-7) are
//! `#[cfg(test)]` tests beside the code they reach, named `tc_042_*`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use filament_contract_codegen::{
    negotiate_kani_obligations, CapabilityKind, Cause, ClaimDisposition, ItemSettlement,
    KaniObligationOutcome, KaniObligationRequest, ObligationDisposition, ObligationItem,
    SettlementDisposition, UnsupportedObligation,
};
use filament_contract_model::CheckedNodeId;
use ix_trace_rs::trace;

use crate::common::panic_scan::{
    non_test_code_outside_literals, panic_tokens_in, TEST_SUPPORT_ATTRIBUTES,
};
use crate::kani_obligations::{admitted_scalar_claims, scalar_package};

/// The corpus file formerly holding the dated exception (NFR-005 Scope, IR-746).
const CORPUS: &str = "crates/kani-gen/src/kani/generate/corpus/bounded_kani_corpus.rs";

/// Files holding measured sites and source locations named by the applicable criteria.
const MUST_SCAN: [&str; 12] = [
    "crates/oracle/src/oracle/function/mod.rs",
    "crates/kani-gen/src/kani/generate/scalar.rs",
    CORPUS,
    "crates/routed/src/routed/capability.rs",
    "crates/routed/src/routed/generate.rs",
    "crates/oracle/src/evidence/llvm.rs",
    "crates/routed/src/routed/live_coverage.rs",
    "crates/oracle/src/oracle/scalar/mod.rs",
    "crates/oracle/src/oracle/scalar/derive.rs",
    "crates/oracle/src/oracle/scalar/lower.rs",
    "crates/oracle/src/oracle/scalar/render.rs",
    "crates/oracle/src/oracle/equality/mod.rs",
];

/// The fewest files the walk must read.
const MIN_FILES: usize = 60;

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read a source directory")
        .map(|entry| entry.expect("read a directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// Every Rust file of the root facade, the process runner and each workspace crate.
fn implementation_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("process-runner/src"), &mut files);
    let mut crates: Vec<PathBuf> = fs::read_dir(root.join("crates"))
        .expect("read the crates directory")
        .map(|entry| entry.expect("read a crate entry").path())
        .collect();
    crates.sort();
    for directory in crates {
        rust_files(&directory.join("src"), &mut files);
    }
    files
}

/// Whether the predicate of a `cfg` attribute, as tokens, makes what it gates test code: `test`,
/// or the `test-support` feature with or without `any(test, ..)` around it, and nothing wider.
fn is_test_predicate(predicate: &str) -> bool {
    let spelled: String = predicate.split_whitespace().collect();
    matches!(
        spelled.as_str(),
        "test" | "feature=\"test-support\"" | "any(test,feature=\"test-support\")"
    )
}

/// True when the module file `file` is declared by its parent as test code: a `mod <name>;` (with
/// any visibility), or a `#[path]` module naming it, under `#[cfg(test)]` or a `test-support`
/// gate.
pub(crate) fn declared_under_cfg_test(file: &Path) -> bool {
    // A path attribute may name a test module differently from its file stem.
    // Resolve that actual declaration rather than exempting files by naming convention.
    fn path_module_is_test(
        items: &[syn::Item],
        directory: &Path,
        file: &Path,
        inherited: bool,
    ) -> bool {
        items.iter().any(|item| {
            let syn::Item::Mod(module) = item else {
                return false;
            };
            let gated = inherited
                || module.attrs.iter().any(|attribute| {
                    attribute.path().is_ident("cfg")
                        && matches!(&attribute.meta,
                    syn::Meta::List(list) if is_test_predicate(&list.tokens.to_string()))
                });
            let path = module.attrs.iter().find_map(|attribute| {
                if !attribute.path().is_ident("path") {
                    return None;
                }
                let syn::Meta::NameValue(value) = &attribute.meta else {
                    return None;
                };
                let syn::Expr::Lit(value) = &value.value else {
                    return None;
                };
                let syn::Lit::Str(value) = &value.lit else {
                    return None;
                };
                Some(directory.join(value.value()))
            });
            if gated
                && path
                    .as_ref()
                    .and_then(|path| path.canonicalize().ok())
                    .is_some_and(|path| file.canonicalize().ok().as_ref() == Some(&path))
            {
                return true;
            }
            module.content.as_ref().is_some_and(|(_, children)| {
                path_module_is_test(
                    children,
                    &directory.join(module.ident.to_string()),
                    file,
                    gated,
                )
            })
        })
    }
    let directory = file.parent().expect("source directory");
    if fs::read_dir(directory)
        .expect("read module siblings")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .filter_map(|path| fs::read_to_string(path).ok())
        .filter_map(|source| syn::parse_file(&source).ok())
        .any(|syntax| path_module_is_test(&syntax.items, directory, file, false))
    {
        return true;
    }
    let stem = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("");
    let directory = file.parent().expect("a source file has a directory");
    let (name, parents) = if stem == "mod" {
        let name = directory.file_name().and_then(|name| name.to_str());
        let grand = directory.parent().expect("a module directory has a parent");
        (
            name.unwrap_or("").to_owned(),
            vec![
                grand.join("mod.rs"),
                grand.with_extension("rs"),
                grand.join("lib.rs"),
            ],
        )
    } else {
        (
            stem.to_owned(),
            vec![
                directory.join("mod.rs"),
                directory.with_extension("rs"),
                directory.join("lib.rs"),
            ],
        )
    };
    parents
        .iter()
        .filter(|parent| parent.as_path() != file)
        .filter_map(|parent| Some((parent, fs::read_to_string(parent).ok()?)))
        .any(|(parent, parent_source)| {
            let mut gated = false;
            for line in parent_source.lines().map(str::trim) {
                if line.starts_with("#[") {
                    gated |= line.starts_with("#[cfg(test)]")
                        || TEST_SUPPORT_ATTRIBUTES
                            .iter()
                            .any(|gate| line.starts_with(gate));
                    continue;
                }
                let declares = line
                    .strip_suffix(';')
                    .and_then(|line| line.rsplit_once("mod "))
                    .is_some_and(|(prefix, declared)| {
                        declared.trim() == name && (prefix.is_empty() || prefix.starts_with("pub"))
                    });
                // A module declared inside a test-only module is test code too.
                if declares && (gated || declared_under_cfg_test(parent)) {
                    return true;
                }
                gated = false;
            }
            false
        })
}

/// The byte range of the first braced block of `code` at or after `from`, braces included.
fn braced_body(code: &str, from: usize) -> Option<std::ops::Range<usize>> {
    let open = from + code[from..].find('{')?;
    let mut depth = 0usize;
    for (offset, byte) in code[open..].bytes().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open..open + offset + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The byte range of the body of `fn digest` of `impl CaseIdentity<'_>` in `code`, braces included.
fn digest_body(code: &str) -> Option<std::ops::Range<usize>> {
    let implementation = code.find("impl CaseIdentity<'_>")?;
    let function = implementation + code[implementation..].find("fn digest")?;
    braced_body(code, function)
}

/// The byte range of the body of `fn <name>` in `code`, braces included: the first `fn <name>`
/// whose name ends there, so `fn observe_clause_row` is not `observe_clause`.
fn function_body(code: &str, name: &str) -> Option<std::ops::Range<usize>> {
    let needle = format!("fn {name}");
    let mut from = 0;
    while let Some(found) = code[from..].find(&needle) {
        let end = from + found + needle.len();
        let named = code[end..]
            .bytes()
            .next()
            .is_none_or(|byte| !(byte.is_ascii_alphanumeric() || byte == b'_'));
        if named {
            return braced_body(code, end);
        }
        from = end;
    }
    None
}

/// The selected functions NFR-005-AC-8 scans: the file its body lives in, its name, and an identifier
/// that only that function's own body holds, so a locator that returned an empty or wrong range
/// would fail the scan instead of passing it vacuously.
const INDEX_FREE_BODIES: [(&str, &str, &str); 5] = [
    (
        "crates/routed/src/routed/generate.rs",
        "generate_kani",
        "route_records(",
    ),
    (
        "crates/routed/src/routed/generate.rs",
        "route_records",
        "pair_records(",
    ),
    (
        "crates/routed/src/routed/generate.rs",
        "rewrite_duplicate_position",
        "KaniDuplicatePositionOutOfRange",
    ),
    (
        "crates/oracle/src/evidence/llvm.rs",
        "analyze_v2_llvm_coverage",
        "check_output_size(",
    ),
    (
        "crates/routed/src/routed/live_coverage.rs",
        "run_live_v2_numeric_coverage",
        "validate_v2_run_identity(",
    ),
];

/// The keywords a body can precede a `[` or `-` with; any other identifier ends an operand.
const NON_OPERAND_KEYWORDS: [&str; 12] = [
    "in", "let", "mut", "ref", "return", "break", "if", "else", "match", "while", "as", "move",
];

/// What NFR-005-AC-8 forbids in the four bodies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Unchecked {
    /// A `[` whose previous non-whitespace token ends an operand: an index or a range slice.
    Index,
    /// A `-` (or `-=`) that is not `->` and follows an operand.
    Subtraction,
}

/// Every index and subtraction token of `body`, with its byte offset. An operand-ending token is
/// `)`, `]`, `}`, `?`, a numeric literal, or an identifier that is not one of
/// [`NON_OPERAND_KEYWORDS`]; the body is literal-free, so a string is not a token here.
fn unchecked_tokens(body: &str) -> Vec<(Unchecked, usize)> {
    let bytes = body.as_bytes();
    let mut found = Vec::new();
    let mut after_operand = false;
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte.is_ascii_whitespace() {
            at += 1;
        } else if byte.is_ascii_alphanumeric() || byte == b'_' {
            let start = at;
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
            after_operand =
                byte.is_ascii_digit() || !NON_OPERAND_KEYWORDS.contains(&&body[start..at]);
        } else {
            match byte {
                b'[' if after_operand => found.push((Unchecked::Index, at)),
                b'-' if after_operand && bytes.get(at + 1) != Some(&b'>') => {
                    found.push((Unchecked::Subtraction, at));
                }
                _ => {}
            }
            after_operand = matches!(byte, b')' | b']' | b'}' | b'?');
            at += 1;
        }
    }
    found
}

/// The helper keeps a panic token in code and drops one in a string
/// literal, a character literal, a comment and a `#[cfg(test)]` item, and keeps `abort` as a bare
/// identifier.
#[trace("NFR-005-AC-1", "TC-042")]
#[test]
fn tc_042_ac1_the_literal_free_scan_keeps_code_and_drops_literals_comments_and_test_items() {
    let source = "\
// a.unwrap() in a comment
fn code() { a.unwrap() }
fn literal() -> &'static str { \"b.unwrap() assert!(x)\" }
fn character() -> char { '!' }
fn raw() -> &'static str { r#\"panic!(\"x\")\"# }
#[cfg(test)]
mod tests { fn t() { c.expect(\"m\") } }
fn bare() { abort() }
";
    let code = non_test_code_outside_literals(source);
    assert_eq!(
        panic_tokens_in(&code),
        vec!["abort".to_owned(), "unwrap".to_owned()],
        "code kept: {code}"
    );
    assert_eq!(
        code.matches("unwrap").count(),
        1,
        "only the code one: {code}"
    );
    for dropped in ["assert", "panic", "expect", "comment"] {
        assert!(!code.contains(dropped), "`{dropped}` survived in:\n{code}");
    }
}

/// What a `test-support` gate governs is removed, and so is the `expect` of a lint attribute; a
/// panic token at a site production builds too is still found, whether it follows a gated
/// variant, field, arm or function, or sits under a gate that also admits another predicate.
#[trace("NFR-005-AC-1", "TC-042")]
#[test]
fn tc_042_ac1_the_scan_exempts_test_support_gates_and_still_catches_production_sites() {
    let exempt = "\
#[cfg(feature = \"test-support\")]
#[doc(hidden)]
pub fn a<T>(t: T) -> Result<T, E> { t.unwrap() }
#[cfg(any(test, feature = \"test-support\"))]
mod support { fn s() { panic!() } }
struct S {
    #[cfg(feature = \"test-support\")]
    seen: Map<u8, u8>,
}
#[expect(clippy::result_large_err, reason = \"r\")]
fn b() {}
";
    let code = non_test_code_outside_literals(exempt);
    assert_eq!(panic_tokens_in(&code), Vec::<String>::new(), "{code}");

    for production in [
        "enum E { #[cfg(feature = \"test-support\")] F, }\nfn p() { a.unwrap() }\n",
        "struct S {\n#[cfg(feature = \"test-support\")]\nf: u8,\n}\nfn p() { a.unwrap() }\n",
        "fn p() { match e {\n#[cfg(feature = \"test-support\")]\nF => false,\n_ => a.unwrap(),\n} }\n",
        "#[cfg(any(test, feature = \"test-support\"))]\nfn t() {}\nfn p() { a.unwrap() }\n",
        "#[cfg(any(test, feature = \"other\"))]\nfn p() { a.unwrap() }\n",
        "#[cfg(any(test, feature = \"test-support\", unix))]\nfn p() { a.unwrap() }\n",
        "#[cfg(not(feature = \"test-support\"))]\nfn p() { a.unwrap() }\n",
        "#[cfg(not(test))]\nfn p() { a.unwrap() }\n",
    ] {
        let code = non_test_code_outside_literals(production);
        assert_eq!(
            panic_tokens_in(&code),
            vec!["unwrap".to_owned()],
            "{production}"
        );
    }
}

/// No file under `src/` holds a panic token in its non-test,
/// literal-free code; the scan read every file that holds a measured site.
#[trace("NFR-005-AC-1", "NFR-005-M-1", "TC-042")]
#[test]
fn tc_042_ac1_src_holds_no_panic_token() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let files = implementation_files(&root);

    let mut scanned = BTreeSet::new();
    let mut exempt = BTreeSet::new();
    let mut offences = Vec::new();
    for file in &files {
        let relative = file
            .strip_prefix(&root)
            .expect("a file under the manifest directory")
            .to_string_lossy()
            .replace('\\', "/");
        if declared_under_cfg_test(file) {
            exempt.insert(relative);
            continue;
        }
        let source = fs::read_to_string(file).expect("read a source file");
        let code = non_test_code_outside_literals(&source);
        if relative == CORPUS {
            assert!(
                digest_body(&code).is_some(),
                "`fn digest` of `impl CaseIdentity<'_>` exists"
            );
        }
        let tokens = panic_tokens_in(&code);
        if !tokens.is_empty() {
            offences.push(format!("{relative}: {tokens:?}"));
        }
        scanned.insert(relative);
    }

    assert!(
        exempt.contains("crates/kani-run/src/kani/test_support.rs"),
        "the `#[cfg(test)]` file is exempt: {exempt:?}"
    );
    for required in MUST_SCAN {
        assert!(
            scanned.contains(required),
            "the scan did not read {required}"
        );
    }
    assert!(
        scanned.len() >= MIN_FILES,
        "the scan read {} files, fewer than {MIN_FILES}",
        scanned.len()
    );
    assert!(
        offences.is_empty(),
        "panic tokens on a generation or analysis path: {offences:#?}"
    );
}

/// This guards the canonical encoding boundary described by AD-004 L-9: only the
/// core boundary may call the canonical byte encoder or digest. It checks removed serializer and
/// artifact-wrapper definitions without banning
/// legitimate `FixedShape` or `Encode` type use elsewhere in the crate.
#[trace("TC-023")]
#[test]
fn tc_023_canonical_encoding_has_one_source_boundary() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let files = implementation_files(&root);
    let mut core_seen = false;
    for file in files {
        if declared_under_cfg_test(&file) {
            continue;
        }
        let relative = file.strip_prefix(&root).unwrap().to_string_lossy();
        let source = fs::read_to_string(&file).unwrap();
        let code = non_test_code_outside_literals(&source);
        assert!(!code.contains("fn deterministic_json"), "{relative}");
        assert!(!code.contains("fn artifact("), "{relative}");
        if relative == "crates/core/src/core/canonical.rs" {
            core_seen = true;
            assert!(code.contains("filament_canonical::to_vec("));
            assert!(code.contains("filament_canonical::sha256("));
        } else {
            for call in ["filament_canonical::to_vec(", "filament_canonical::sha256("] {
                assert!(!code.contains(call), "{relative} calls {call}");
            }
        }
    }
    assert!(core_seen, "the canonical boundary was not scanned");
}

/// The bodies of the routing and V2 coverage entry points hold no index token or subtraction token.
#[trace("NFR-005-AC-8", "NFR-005-M-3", "TC-042")]
#[test]
fn tc_042_ac8_routing_and_v2_coverage_bodies_hold_no_index_or_subtraction() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut offences = Vec::new();
    for (file, name, marker) in INDEX_FREE_BODIES {
        let source = fs::read_to_string(root.join(file)).expect("read a source file");
        let code = non_test_code_outside_literals(&source);
        let body = function_body(&code, name)
            .unwrap_or_else(|| panic!("`fn {name}` was not found in {file}"));
        assert!(
            code[body.clone()].contains(marker),
            "the located body of `fn {name}` ({} bytes) does not hold `{marker}`",
            body.len()
        );
        for (kind, at) in unchecked_tokens(&code[body.clone()]) {
            let from = body.start + at;
            let context = code[from.saturating_sub(30)..]
                .chars()
                .take(60)
                .collect::<String>();
            offences.push(format!(
                "{name}: {kind:?} near `{}`",
                context.replace('\n', " ")
            ));
        }
    }
    assert!(
        offences.is_empty(),
        "index or subtraction in an IR-577 body: {offences:#?}"
    );
}

/// The body check flags every index, range slice and subtraction
/// spelling the requirement names, and passes the array, pattern, attribute, macro, arrow and
/// unary-minus shapes it names.
#[trace("NFR-005-AC-8", "TC-042")]
#[test]
fn tc_042_ac8_the_body_check_flags_index_and_subtraction_and_passes_their_lookalikes() {
    for (body, expected) in [
        ("a[1]", Unchecked::Index),
        ("a[2..]", Unchecked::Index),
        ("f(x)[0]", Unchecked::Index),
        ("x?[0]", Unchecked::Index),
        ("t.0[1]", Unchecked::Index),
        ("{ v }[0]", Unchecked::Index),
        ("n - 1", Unchecked::Subtraction),
        ("x? - 1", Unchecked::Subtraction),
        ("n -= 1", Unchecked::Subtraction),
    ] {
        assert_eq!(
            unchecked_tokens(body)
                .into_iter()
                .map(|(kind, _)| kind)
                .collect::<Vec<_>>(),
            vec![expected],
            "`{body}`"
        );
    }
    for body in [
        "for l in [a, b] {}",
        "vec![a]",
        "let [x, ..] = y;",
        "#[must_use]",
        "let a: [u8; 4] = b;",
        "fn f() -> u8 { 0 }",
        "-n",
        "(-n)",
        "f(a, -1)",
        "x = -1",
        "match x { _ => -1 }",
    ] {
        assert!(
            unchecked_tokens(body).is_empty(),
            "`{body}` is not an index or subtraction: {:?}",
            unchecked_tokens(body)
        );
    }
}

/// `classify_claim` reports a generated claim with no checked bound,
/// and one whose first checked bound is not among the derived integer ranges, as
/// `OperationNotRendered`; the unmodified claim is supported.
#[trace("NFR-005-AC-2", "NFR-005-M-2", "TC-042")]
#[test]
fn tc_042_ac2_a_claim_map_this_generator_did_not_produce_is_operation_not_rendered() {
    let (package, claim_map, _) = scalar_package();
    let target = claim_map
        .items
        .iter()
        .find(|claim| {
            claim.operation.identity == "filament.op.integer.add"
                && matches!(claim.result, ClaimDisposition::Generated(_))
        })
        .map(|claim| claim.node_id.clone())
        .expect("the corpus generates an integer.add claim");
    let absent: CheckedNodeId = serde_json::from_value(serde_json::json!({
        "package": "kani-no-generation-test",
        "path": ["absent-bound"],
        "ordinal": 0,
    }))
    .expect("a node id");

    let disposition_of = |claim_map: &filament_contract_codegen::ClaimMap<_>| {
        let admitted = admitted_scalar_claims(&package, claim_map);
        let items = [ObligationItem::ScalarClaim {
            path_condition: &[],
            requirement_occurrence: None,
            source: &package,
            package: &admitted,
            claim_map,
            node_id: &target,
            claim_index: claim_map
                .items
                .iter()
                .position(|claim| claim.node_id == target)
                .expect("selected claim"),
            result_selection:
                &filament_contract_codegen::ContractDriverResultSelection::NotApplicable,
        }];
        let outcome = negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: &items,
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(1),
            },
        )
        .expect("FR-015 accepts the request");
        let (KaniObligationOutcome::Emitted { mut records, .. }
        | KaniObligationOutcome::Rejected { mut records }) = outcome;
        assert_eq!(records.len(), 1);
        records.remove(0).disposition
    };

    assert!(matches!(
        disposition_of(&claim_map),
        ObligationDisposition::Supported { .. }
    ));
    for checked_bounds in [Vec::new(), vec![absent]] {
        let mut altered = claim_map.clone();
        for claim in &mut altered.items {
            if claim.node_id == target {
                let ClaimDisposition::Generated(generated) = &mut claim.result else {
                    panic!("the target is generated");
                };
                generated.checked_bounds.clone_from(&checked_bounds);
            }
        }
        assert!(
            matches!(
                disposition_of(&altered),
                ObligationDisposition::Unsupported {
                    reason: UnsupportedObligation::OperationNotRendered { .. }
                }
            ),
            "checked bounds {checked_bounds:?}"
        );
    }
}

/// A hand-built `Unsupported` settlement carrying an
/// `invalid_capability` cause has no warning to name; each `unsupported_projection` cause still
/// carries its warning.
#[trace("NFR-005-AC-3", "NFR-005-M-2", "TC-042")]
#[test]
fn tc_042_ac3_an_unsupported_settlement_warns_only_for_an_unsupported_projection_cause() {
    let settle = |cause: Cause| ItemSettlement {
        request_index: 0,
        kind: Some(CapabilityKind::Refinement),
        disposition: SettlementDisposition::Unsupported { cause },
    };
    let invalid = [
        Cause::AbsentKind,
        Cause::UnknownKind {
            received: "nope".to_owned(),
        },
        Cause::AbsentExtent,
        Cause::UnknownBackend {
            backend: "cvc5".to_owned(),
        },
        Cause::InconsistentCandidates {
            candidates: Vec::new(),
        },
        Cause::AmbiguousBackend {
            candidates: Vec::new(),
        },
    ];
    for cause in invalid {
        assert_eq!(cause.code(), "invalid_capability");
        let debug = format!("{cause:?}");
        assert_eq!(settle(cause).warning(), None, "{debug}");
    }
    let projection = [
        Cause::UnsupportedRequestedCapability {
            kind: CapabilityKind::Refinement,
            backend: None,
        },
        Cause::UnboundedExtent {
            kind: CapabilityKind::Refinement,
            backend: "kani".to_owned(),
        },
    ];
    for cause in projection {
        assert_eq!(cause.code(), "unsupported_projection");
        let debug = format!("{cause:?}");
        let warning = settle(cause).warning();
        assert!(
            warning
                .as_deref()
                .is_some_and(|text| text.contains(CapabilityKind::Refinement.label())),
            "{debug} still warns: {warning:?}"
        );
    }
}
