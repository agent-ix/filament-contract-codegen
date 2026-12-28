//! Pure ordered emission of validated harness descriptions (FR-015).

mod collection_operation;
pub(super) mod constrained;
pub(super) mod shadow;
mod source;

use std::fmt::{self, Write};

use filament_exact::{Bounds, Stop, StorageBudget, StorageLease};
use fsl_proof_ir::term::{Diagnostic, DiagnosticCode, Occurrence, ProofRefusal};

use self::source::Source;

use super::{
    outcome::UnsupportedObligation,
    spec::{
        CollectionElement, CollectionSpec, FrameAssertion, FrameSpec, HarnessShape, HarnessSpec,
        Init, LetBinding, LetType, ProofKind, Statement,
    },
};
use crate::{
    core::artifact::{Artifact, MAX_GENERATED_SOURCE_BYTES},
    kani::{
        abi::{i64_literal, scalar_limit_fields, KaniPrimitiveType},
        identity::CollectionKindIdentity,
    },
};

/// The statement that draws one symbolic primitive.
pub(super) fn draw_statement(name: &str, ty: KaniPrimitiveType) -> String {
    let mut statement = String::new();
    write_draw(&mut statement, name, ty).expect("formatting into a String succeeds");
    statement
}

fn write_draw(source: &mut impl Write, name: &str, ty: KaniPrimitiveType) -> fmt::Result {
    write!(source, "let {name}: {} = kani::any();", ty.source_name())
}

/// Whether a line of emitted source draws a symbolic value.
pub(super) fn is_draw_statement(line: &str) -> bool {
    line.contains("kani::any")
}

fn binding(source: &mut impl Write, binding: &LetBinding) -> fmt::Result {
    let mutable = if binding.mutable { "mut " } else { "" };
    let ty = match binding.ty {
        None => "",
        Some(LetType::I128) => ": i128",
        Some(LetType::I64) => ": i64",
        Some(LetType::Boolean) => ": bool",
        Some(LetType::Unit) => ": ()",
    };
    write!(source, "let {mutable}{}{ty} = ", binding.name)?;
    match &binding.init {
        Init::Expression(expression) => writeln!(source, "{};", expression.as_str()),
        Init::ExecutionOwner {
            limits,
            storage_bytes,
        } => {
            source.write_str("(rt::Bounds::new(rt::ValueLimits {\n")?;
            for (name, value) in scalar_limit_fields(limits) {
                if value == u64::MAX {
                    writeln!(source, "{name}: u64::MAX,")?;
                } else {
                    writeln!(source, "{name}: {value},")?;
                }
            }
            writeln!(
                source,
                "}}, rt::Cancel::new()), rt::StorageBudget::new(rt::StorageClass::Workspace, {storage_bytes}));"
            )
        }
    }
}
fn literal(ty: KaniPrimitiveType, value: i128) -> Result<String, UnsupportedObligation> {
    match ty {
        KaniPrimitiveType::I64 => i64::try_from(value).map(i64_literal).map_err(|error| {
            UnsupportedObligation::InvalidGeneratedSyntax {
                error: error.to_string(),
            }
        }),
        KaniPrimitiveType::Boolean => Ok((value != 0).to_string()),
    }
}
pub(super) fn render(spec: &HarnessSpec) -> Result<Artifact, UnsupportedObligation> {
    match spec.shape() {
        HarnessShape::Statements { .. } => render_statement_artifact(spec, Source::legacy(), None)
            .map(|(artifact, _)| artifact)
            .map_err(|failure| match failure {
                StatementFailure::Unsupported(reason) => reason,
                _ => UnsupportedObligation::RenderFailed,
            }),
        HarnessShape::Collection(collection) => render_collection(spec, collection),
        HarnessShape::CollectionOperation(operation) => {
            collection_operation::render(spec, operation)
        }
        HarnessShape::Frame(frame) => render_frame(spec, frame),
        HarnessShape::Constrained {
            identity,
            conditions,
        } => constrained::render(identity, conditions)
            .map_err(|reason| UnsupportedObligation::ConstrainedMethod { reason }),
    }
}

pub(super) fn render_with_material<'a>(
    spec: &HarnessSpec,
    original: Occurrence<'a>,
    (bounds, storage): (&Bounds, &StorageBudget),
    mut draws: impl FnMut(&mut dyn Write) -> Result<(), ProofRefusal<'a>>,
) -> Result<(Artifact, StorageLease), ProofRefusal<'a>> {
    let (artifact, lease) =
        render_statement_artifact(spec, Source::scoped(bounds, storage)?, Some(&mut draws))
            .map_err(|failure| match failure {
                StatementFailure::Draws(refusal) => refusal,
                StatementFailure::Stopped(stop) => ProofRefusal::Stopped(stop),
                StatementFailure::Unsupported(UnsupportedObligation::ResourceLimitExceeded {
                    ..
                }) => Diagnostic::at(DiagnosticCode::Capacity, original).into(),
                StatementFailure::Unsupported(_) | StatementFailure::Formatting => {
                    Diagnostic::at(DiagnosticCode::InvalidProgram, original).into()
                }
            })?;
    bounds.poll()?;
    let lease = lease.ok_or_else(|| Diagnostic::at(DiagnosticCode::MissingMember, original))?;
    Ok((artifact, lease))
}

fn render_frame(spec: &HarnessSpec, frame: &FrameSpec) -> Result<Artifact, UnsupportedObligation> {
    let path = spec.path();
    let fields = frame
        .state_fields
        .iter()
        .map(|field| {
            let name = &field.name;
            let width = field.width;
            match width {
                64 => format!("{name}: kani::any()"),
                128 => format!("{name}: i128::from(kani::any::<i64>())"),
                _ => format!(
                    "{name}: {{ let draw: i64 = kani::any(); kani::assume(draw >= i64::from(i{width}::MIN) && draw <= i64::from(i{width}::MAX)); draw as i{width} }}"
                ),
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut source = format!(
        "{}#[cfg(kani)]\nmod {} {{\n    use super::*;\n\n    #[kani::proof]\n    fn {}() {{\n        let pre: {} = {} {{ {fields} }};\n",
        frame.prefix, path.module, path.harness, frame.state_path, frame.state_path,
    );
    for domain in &frame.domains {
        let field = frame
            .state_fields
            .iter()
            .find(|field| field.name == domain.field)
            .ok_or(UnsupportedObligation::RenderFailed)?;
        let (read, minimum, maximum) = match field.width {
            64 => (
                format!("pre.{}", field.name),
                i64_literal(domain.minimum),
                i64_literal(domain.maximum),
            ),
            _ => (
                format!("i128::from(pre.{})", field.name),
                format!("{}_i128", domain.minimum),
                format!("{}_i128", domain.maximum),
            ),
        };
        source.push_str(&format!(
            "        kani::assume({read} >= {minimum} && {read} <= {maximum});\n",
        ));
    }
    let field_copies = frame
        .state_fields
        .iter()
        .map(|field| format!("{}: pre.{}", field.name, field.name))
        .collect::<Vec<_>>()
        .join(", ");
    source.push_str(&format!(
        "        let mut post = {} {{ {field_copies} }};\n        {}(&mut post);\n",
        frame.state_path, frame.subject_path
    ));
    let comparison = |op: &str, left: &str, right: &str, field: &str| {
        super::agreement::expression(
            op,
            &[(i128::MIN, i128::MAX); 2],
            &format!("i128::from({left}.{field})"),
            &format!("i128::from({right}.{field})"),
        )
        .ok_or(UnsupportedObligation::RenderFailed)
    };
    match &frame.assertion {
        FrameAssertion::Postcondition {
            field,
            operator,
            left_is_pre,
            message,
        } => {
            let (left, right) = if *left_is_pre {
                ("pre", "post")
            } else {
                ("post", "pre")
            };
            let check = comparison(operator, left, right, field)?;
            source.push_str(&format!(
                "        assert!(\n            {check},\n            \"{{}}\",\n            {message:?}\n        );\n"
            ));
        }
        FrameAssertion::Effects(checked) => {
            for (field, message) in checked {
                let check = comparison("integer.eq", "post", "pre", field)?;
                source.push_str(&format!(
                    "        assert!({check}, \"{{}}\", {message:?});\n"
                ));
            }
        }
    }
    source.push_str(&format!(
        "        kani::cover!({}, {:?});\n    }}\n}}\n",
        spec.cover().condition.as_str(),
        spec.cover().message
    ));
    if source.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(UnsupportedObligation::ResourceLimitExceeded {
            bytes: source.len(),
        });
    }
    syn::parse_file(&source).map_err(|error| UnsupportedObligation::InvalidGeneratedSyntax {
        error: error.to_string(),
    })?;
    Ok(Artifact::new(
        format!("src/generated/{}.rs", path.module),
        source,
    ))
}

type Draws<'a, 'callback> = dyn FnMut(&mut dyn Write) -> Result<(), ProofRefusal<'a>> + 'callback;

enum StatementFailure<'a> {
    Unsupported(UnsupportedObligation),
    Draws(ProofRefusal<'a>),
    Stopped(Stop),
    Formatting,
}

impl From<UnsupportedObligation> for StatementFailure<'_> {
    fn from(reason: UnsupportedObligation) -> Self {
        Self::Unsupported(reason)
    }
}

impl From<fmt::Error> for StatementFailure<'_> {
    fn from(_: fmt::Error) -> Self {
        Self::Formatting
    }
}

fn render_statement_artifact<'a>(
    spec: &HarnessSpec,
    mut source: Source<'_>,
    draws: Option<&mut Draws<'a, '_>>,
) -> Result<(Artifact, Option<StorageLease>), StatementFailure<'a>> {
    let rendered = render_statements(spec, &mut source, draws);
    // fmt::Write cannot return the caller's Stop. Read the writer's failure
    // even if a draw producer already translated fmt::Error into a refusal.
    if let Some(stop) = source.take_stop() {
        return Err(StatementFailure::Stopped(stop));
    }
    if source.bytes() > MAX_GENERATED_SOURCE_BYTES {
        return Err(UnsupportedObligation::ResourceLimitExceeded {
            bytes: source.bytes(),
        }
        .into());
    }
    rendered?;
    let (contents, lease) = source.into_parts();
    syn::parse_file(&contents).map_err(|error| UnsupportedObligation::InvalidGeneratedSyntax {
        error: error.to_string(),
    })?;
    Ok((
        Artifact::new(format!("src/generated/{}.rs", spec.path().module), contents),
        lease,
    ))
}

fn render_statements<'a>(
    spec: &HarnessSpec,
    source: &mut Source<'_>,
    mut draws: Option<&mut Draws<'a, '_>>,
) -> Result<(), StatementFailure<'a>> {
    let HarnessShape::Statements {
        label,
        oracle_source,
        proof,
        body,
    } = spec.shape()
    else {
        return Err(UnsupportedObligation::RenderFailed.into());
    };
    if draws.is_some() != matches!(body.first(), Some(Statement::MaterialDraws)) {
        return Err(UnsupportedObligation::RenderFailed.into());
    }
    let path = spec.path();
    write!(
        source,
        "// SPDX-License-Identifier: MIT OR Apache-2.0\n// @generated by filament-contract-codegen. Do not edit.\n// Obligation: {}\n\n{}\n#[cfg(kani)]\nmod {} {{\nuse super::*;\n\n",
        label, oracle_source, path.module
    )?;
    if body
        .iter()
        .any(|statement| matches!(statement, Statement::SubjectImplicationCall))
    {
        let expected = super::agreement::expression("boolean.implies", &[], "left", "right")
            .ok_or(UnsupportedObligation::RenderFailed)?;
        writeln!(
            source,
            "#[inline(never)]\nfn subject_boolean_implication(left: bool, right: bool) -> bool {{\nlet subject = filament_contract_runtime::operators::implies_short_circuit(left, || right);\nsubject\n}}\n#[inline(never)]\nfn expected_boolean_implication(left: bool, right: bool) -> bool {{\n{expected}\n}}",
        )?;
    }
    match proof {
        ProofKind::Proof => source.write_str("#[kani::proof]\n")?,
    }
    writeln!(source, "fn {}() {{", path.harness)?;
    let mut covered = false;
    let mut mark_return_assertions = false;
    for statement in body {
        match statement {
            Statement::MaterialDraws => {
                let write_draws = draws.take().ok_or(UnsupportedObligation::RenderFailed)?;
                write_draws(source).map_err(StatementFailure::Draws)?;
            }
            Statement::AssertionSelector(name) => {
                write_draw(source, name, KaniPrimitiveType::Boolean)?;
                source.write_char('\n')?;
            }
            Statement::Input {
                name,
                ty,
                domain: (minimum, maximum),
                then,
            } => {
                source.write_str("        ")?;
                write_draw(source, name, *ty)?;
                source.write_char('\n')?;
                writeln!(
                    source,
                    "kani::assume({name} >= {} && {name} <= {});",
                    literal(*ty, *minimum)?,
                    literal(*ty, *maximum)?
                )?;
                for item in then {
                    binding(source, item)?;
                }
            }
            Statement::Assume { condition } => writeln!(
                source, "kani::assume({});", condition.as_str()
            )?,
            Statement::Let(item) => binding(source, item)?,
            Statement::BeginValueRegion { name, condition } => match condition {
                Some(condition) => writeln!(source, "let {name}: bool = if {} {{", condition.as_str())?,
                None => writeln!(source, "let {name}: bool = {{")?,
            },
            Statement::Otherwise(value) => writeln!(source, "{}\n}} else {{", value.as_str())?,
            Statement::EndValueRegion(value) => writeln!(source, "{}\n}};", value.as_str())?,
            Statement::Call { result, callee, args } => {
                write!(source, "let {result} = {callee}(")?;
                if let Some((first, rest)) = args.split_first() {
                    write!(source, "{first}")?;
                    for argument in rest {
                        write!(source, ", {argument}")?;
                    }
                }
                source.write_str(");\n")?;
            }
            Statement::SubjectImplicationCall => source.write_str(
                "let subject = subject_boolean_implication(left, right);\nlet expected = expected_boolean_implication(left, right);\nassert!(subject == expected, \"the compiled implication subject must equal the independent expectation\");\nassert!(matches!(&outcome, Ok(rt::Outcome::Completed(value)) if *value == expected), \"the implication oracle must equal the independent expectation\");\n",
            )?,
            Statement::Assert { condition, message }
            | Statement::ProducedResultDomainAssert { condition, message } => writeln!(
                source, "assert!({}, \"{message}\");", condition.as_str()
            )?,
            Statement::CoverHere => {
                writeln!(
                    source,
                    "kani::cover!({}, \"{}\");",
                    spec.cover().condition.as_str(),
                    spec.cover().message,
                )?;
                covered = true;
            }
            Statement::SuccessfulReturnCover => {
                writeln!(
                    source,
                    "kani::cover!(!check_preservation && subject_result.is_ok(), {:?});",
                    super::clause::PRESERVATION_RESULT_COVER
                )?;
                mark_return_assertions = true;
            }
            Statement::FallibleResultAssert { condition, message } => {
                if mark_return_assertions {
                    writeln!(source, "{}", super::clause::FALLIBLE_RESULT_ASSERTION_MARKER)?;
                }
                writeln!(source, "assert!({}, \"{message}\");", condition.as_str())?;
            }
            Statement::Forget(_) => {}
            Statement::ConditionalProbe { condition, body } => {
                writeln!(source, "if {} {{", condition.as_str())?;
                for item in body {
                    match item {
                        Statement::Let(item) => binding(source, item)?,
                        Statement::Assert { condition, message } => writeln!(
                            source, "assert!({}, \"{message}\");", condition.as_str()
                        )?,
                        Statement::Forget(name) => {
                            writeln!(source, "core::mem::forget({name});")?;
                        }
                        _ => return Err(UnsupportedObligation::InvalidGeneratedSyntax {
                            error: "invalid conditional probe statement".to_owned(),
                        }.into()),
                    }
                }
                source.write_str("}\n")?;
            }
        }
    }
    let mut forgotten = body
        .iter()
        .filter_map(|statement| match statement {
            Statement::Forget(name) => Some(name),
            _ => None,
        })
        .peekable();
    let mut cover_condition = spec.cover().condition.as_str();
    if !covered && forgotten.peek().is_some() {
        // The cover stays last, with its condition captured before forgetting
        // the fat runtime values, so no symbolic drop glue enters the proof.
        writeln!(source, "let cover_reached: bool = {cover_condition};")?;
        cover_condition = "cover_reached";
    }
    for name in forgotten {
        writeln!(source, "core::mem::forget({name});")?;
    }
    if !covered {
        writeln!(
            source,
            "kani::cover!({cover_condition}, \"{}\");",
            spec.cover().message
        )?;
    }
    source.write_str("}\n}\n")?;
    Ok(())
}

fn render_collection(
    spec: &HarnessSpec,
    collection: &CollectionSpec,
) -> Result<Artifact, UnsupportedObligation> {
    let path = spec.path();
    let quantifier = collection.quantifier.name();
    let collection_call = collection.quantifier.iterator_method();
    let item_name = &collection.item_name;
    let length_name = &collection.length_name;
    let minimum_length = collection.minimum_length;
    let maximum_length = collection.maximum_length;
    let array_len = collection.array_len;
    let uniqueness_assumption = match collection.kind {
        CollectionKindIdentity::Sequence => String::new(),
        CollectionKindIdentity::OrderedSet => format!(
            "                for prior in 0..index {{\n\
                     kani::assume(item != {item_name}[prior as usize]);\n\
                     }}\n"
        ),
        CollectionKindIdentity::Set | CollectionKindIdentity::Bag => {
            return Err(UnsupportedObligation::RenderFailed);
        }
    };
    let (element_type, element_assumption) = match collection.element {
        CollectionElement::Boolean => ("bool", String::new()),
        CollectionElement::Integer { minimum, maximum } => (
            "i64",
            format!("                kani::assume(item >= {minimum} && item <= {maximum});\n"),
        ),
    };
    let predicate = collection.predicate_expression();
    let claim_loop = format!(
        "let claim = (0..{length_name}).{collection_call}(|index| {{\n\
         let item = {item_name}[index as usize];\n\
         {predicate}\n\
         }});"
    );
    let oracle_source = String::new();
    let claim_source = format!("                 {claim_loop}\n");
    let evaluation = String::new();
    let assertion = format!(
        "assert!(claim, \"the symbolic collection satisfies the selected FSL {quantifier} body\");"
    );
    let source = format!(
        "// SPDX-License-Identifier: MIT OR Apache-2.0\n\
         // Claim: {quantifier} over admitted model field `{}`\n\
         #[cfg(kani)]\n\
         mod {} {{\n\
{oracle_source}\
             #[kani::proof]\n\
             fn {}() {{\n\
                 let {length_name}: i64 = kani::any();\n\
                 kani::assume({length_name} >= {minimum_length} && {length_name} <= {maximum_length});\n\
                 let {item_name}: [{element_type}; {array_len}] = kani::any();\n\
                 for index in 0..{length_name} {{\n\
                     let item = {item_name}[index as usize];\n\
{element_assumption}\
{uniqueness_assumption}\
                 }}\n\
{claim_source}\
{evaluation}\
                 {assertion}\n\
                 kani::cover!({}, \"{}\");\n\
             }}\n\
         }}\n",
        collection.field_name,
        path.module,
        path.harness,
        spec.cover().condition.as_str(),
        spec.cover().message,
    );
    if source.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(UnsupportedObligation::ResourceLimitExceeded {
            bytes: source.len(),
        });
    }
    syn::parse_file(&source).map_err(|error| UnsupportedObligation::InvalidGeneratedSyntax {
        error: error.to_string(),
    })?;
    Ok(Artifact::new(
        format!("src/generated/{}.rs", path.module),
        source,
    ))
}

#[cfg(any(test, feature = "test-support"))]
pub(super) mod tests {
    use super::super::spec::{Argument, Cover, ExprText, HarnessSpecError};
    use super::*;
    use crate::{
        core::identity::{HarnessPath, HarnessSymbol, ModuleSymbol},
        kani::abi::KaniSolver,
    };
    use ix_trace_rs::trace;

    fn expression(text: &str) -> ExprText {
        ExprText::new(text).unwrap()
    }
    fn input(name: &str) -> Statement {
        Statement::Input {
            name: name.into(),
            ty: KaniPrimitiveType::I64,
            domain: (-1, 1),
            then: vec![],
        }
    }
    fn call() -> Statement {
        Statement::Call {
            result: "answer".into(),
            callee: "probe".into(),
            args: vec![Argument::Borrow("x".into())],
        }
    }
    fn make_spec(oracle: String, body: Vec<Statement>) -> HarnessSpec {
        HarnessSpec::new(
            "independent control".into(),
            HarnessPath {
                module: ModuleSymbol::try_from("control").unwrap(),
                harness: HarnessSymbol::try_from("check").unwrap(),
            },
            oracle,
            ProofKind::Proof,
            body,
            vec![Cover {
                condition: expression("answer"),
                message: "a positive result is reachable".into(),
            }],
            2,
            KaniSolver::Cadical,
        )
        .unwrap()
    }
    fn oracle() -> String {
        "fn probe(x: &i64) -> bool { *x >= 0 }".into()
    }
    fn fixture() -> HarnessSpec {
        make_spec(
            oracle(),
            vec![
                input("x"),
                Statement::Assume {
                    condition: expression("x != -1"),
                },
                call(),
                Statement::Assert {
                    condition: expression("answer"),
                    message: "nonnegative input".into(),
                },
            ],
        )
    }

    #[test]
    fn checked_value_regions_render_each_arm_inside_its_scope() {
        let build = |body| {
            HarnessSpec::new_without_oracle(
                "checked regions".into(),
                HarnessPath {
                    module: ModuleSymbol::try_from("checked_regions").unwrap(),
                    harness: HarnessSymbol::try_from("check").unwrap(),
                },
                ProofKind::Proof,
                body,
                vec![Cover {
                    condition: expression("answer"),
                    message: "a checked result is reachable".into(),
                }],
                2,
                KaniSolver::Cadical,
            )
        };
        let binding = |value| {
            Statement::Let(LetBinding {
                name: "local".into(),
                ty: Some(LetType::Boolean),
                mutable: false,
                init: Init::Expression(expression(value)),
            })
        };
        let mut body = vec![
            Statement::MaterialDraws,
            Statement::BeginValueRegion {
                name: "answer".into(),
                condition: Some(expression("input")),
            },
            binding("false"),
            Statement::Otherwise(expression("local")),
            binding("true"),
            Statement::EndValueRegion(expression("local")),
        ];
        let mut with_selector = body.clone();
        with_selector.insert(1, Statement::AssertionSelector("selector".into()));
        assert!(build(with_selector.clone()).is_ok());
        with_selector.insert(2, Statement::AssertionSelector("second_selector".into()));
        assert!(matches!(
            build(with_selector),
            Err(HarnessSpecError::InputAfterCall)
        ));
        let spec = build(body.clone()).unwrap();
        let mut draws = |writer: &mut dyn Write| {
            writer
                .write_str("let input: bool = kani::any();\n")
                .unwrap();
            Ok(())
        };
        let Ok((artifact, _)) =
            render_statement_artifact(&spec, Source::legacy(), Some(&mut draws))
        else {
            panic!("the normal statement writer must render a balanced branch");
        };
        assert!(artifact.contents.contains(
            "let answer: bool = if input {\nlet local: bool = false;\nlocal\n} else {\nlet local: bool = true;\nlocal\n};"
        ));
        body.remove(3);
        assert!(build(body).is_err());
    }

    #[test]
    fn execution_owner_renders_one_bounds_storage_pair() {
        let limits = crate::kani::abi::SCALAR_HARNESS_LIMITS;
        let mut source = String::new();
        binding(
            &mut source,
            &LetBinding {
                name: "execution_owner".into(),
                ty: None,
                mutable: false,
                init: Init::ExecutionOwner {
                    limits,
                    storage_bytes: crate::kani::abi::SCALAR_HARNESS_STORAGE_BYTES,
                },
            },
        )
        .unwrap();

        let fields = source
            .strip_prefix("let execution_owner = (rt::Bounds::new(rt::ValueLimits {\n")
            .and_then(|literal| {
                literal.strip_suffix(&format!(
                    "}}, rt::Cancel::new()), rt::StorageBudget::new(rt::StorageClass::Workspace, {}));\n",
                    crate::kani::abi::SCALAR_HARNESS_STORAGE_BYTES
                ))
            })
            .expect("bounds declaration");
        let expected: Vec<_> = scalar_limit_fields(&limits)
            .map(|(name, value)| format!("{name}: {value},"))
            .collect();
        assert_eq!(fields.lines().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn borrowed_owner_tuple_fields_validate_and_render_as_borrows() {
        let spec = make_spec(
            "fn probe(_: &i64, _: &i64) -> bool { true }".into(),
            vec![
                Statement::Let(LetBinding {
                    name: "execution_owner".into(),
                    ty: None,
                    mutable: false,
                    init: Init::Expression(expression("(1_i64, 2_i64)")),
                }),
                Statement::Call {
                    result: "answer".into(),
                    callee: "probe".into(),
                    args: vec![
                        Argument::BorrowTupleField {
                            base: "execution_owner".into(),
                            index: 0,
                        },
                        Argument::BorrowTupleField {
                            base: "execution_owner".into(),
                            index: 1,
                        },
                    ],
                },
                Statement::Assert {
                    condition: expression("answer"),
                    message: "the owner fields are borrowed".into(),
                },
            ],
        );
        let source = render(&spec).unwrap().contents;
        assert!(source.contains("probe(&execution_owner.0, &execution_owner.1)"));
    }

    #[trace(
        "FR-015-AC-113",
        "FR-015-AC-114",
        "FR-015-AC-116",
        "TC-025",
        "TC-001",
        "NFR-002-AC-1",
        "NFR-002-AC-2"
    )]
    #[test]
    fn renderer_emits_only_fixed_structure_and_supplied_data_in_order() {
        let spec = fixture();
        let artifact = render(&spec).unwrap();
        assert_eq!(artifact.path, "src/generated/control.rs");
        let header = artifact
            .contents
            .lines()
            .take_while(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(header.contains("// @generated by filament-contract-codegen"));
        assert!(header.contains("// SPDX-License-Identifier: MIT OR Apache-2.0"));
        assert!(header.contains("independent control"));
        assert!(!header
            .replacen("// @generated by filament-contract-codegen", "", 1)
            .contains("// @generated by filament-contract-codegen"));
        assert!(!header
            .replacen("// SPDX-License-Identifier: MIT OR Apache-2.0", "", 1)
            .contains("// SPDX-License-Identifier: MIT OR Apache-2.0"));
        assert!(!header
            .replace("independent control", "")
            .contains("independent control"));
        assert_eq!(
            artifact.contents,
            "// SPDX-License-Identifier: MIT OR Apache-2.0\n// @generated by filament-contract-codegen. Do not edit.\n// Obligation: independent control\n\nfn probe(x: &i64) -> bool { *x >= 0 }\n#[cfg(kani)]\nmod control {\nuse super::*;\n\n#[kani::proof]\nfn check() {\n        let x: i64 = kani::any();\nkani::assume(x >= -1_i64 && x <= 1_i64);\nkani::assume(x != -1);\nlet answer = probe(&x);\nassert!(answer, \"nonnegative input\");\nkani::cover!(answer, \"a positive result is reachable\");\n}\n}\n"
        );
        assert_eq!(artifact, render(&spec).unwrap());
        for body in [
            vec![input("x"), input("y"), call()],
            vec![input("y"), input("x"), call()],
            vec![
                Statement::Assume {
                    condition: expression("true"),
                },
                input("x"),
                call(),
            ],
            vec![
                input("x"),
                call(),
                Statement::Let(LetBinding {
                    name: "copy".into(),
                    ty: None,
                    mutable: false,
                    init: Init::Expression(expression("answer")),
                }),
                Statement::Assert {
                    condition: expression("copy"),
                    message: "copied result".into(),
                },
            ],
        ] {
            let artifact = render(&make_spec(oracle(), body)).unwrap();
            let parsed = syn::parse_file(&artifact.contents).unwrap();
            let syn::Item::Mod(module) = parsed.items.last().unwrap() else {
                panic!("module wrapper");
            };
            let syn::Item::Fn(proof) = module.content.as_ref().unwrap().1.last().unwrap() else {
                panic!("proof function");
            };
            let syn::Stmt::Macro(last) = proof.block.stmts.last().unwrap() else {
                panic!("final cover");
            };
            assert_eq!(last.mac.path.segments.last().unwrap().ident, "cover");
            assert_eq!(artifact.contents.matches("kani::cover!(").count(), 1);
        }
        let first = render(&make_spec(oracle(), vec![input("x"), input("y"), call()])).unwrap();
        let swapped = render(&make_spec(oracle(), vec![input("y"), input("x"), call()])).unwrap();
        assert_ne!(first.contents, swapped.contents);
        assert!(first.contents.find("let x:").unwrap() < first.contents.find("let y:").unwrap());
        assert!(
            swapped.contents.find("let y:").unwrap() < swapped.contents.find("let x:").unwrap()
        );
    }

    #[trace("FR-015-AC-114", "TC-025")]
    #[test]
    fn rendering_is_identical_in_another_process() {
        const OUTPUT_ENV: &str = "IR858_RENDER_PROCESS_OUTPUT";
        if let Some(path) = std::env::var_os(OUTPUT_ENV) {
            std::fs::write(path, render(&fixture()).unwrap().contents).unwrap();
            return;
        }
        let directory = crate::core::test_support::discover_scratch("render-determinism");
        let path = directory.join("output.rs");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "kani::generate::render::tests::rendering_is_identical_in_another_process",
                "--test-threads=1",
            ])
            .env(OUTPUT_ENV, &path)
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            render(&fixture()).unwrap().contents
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[trace("FR-015-AC-115", "TC-025")]
    #[test]
    fn renderer_refuses_size_before_invalid_syntax_with_exact_byte_count() {
        let valid = render(&make_spec(oracle(), vec![input("x"), call()])).unwrap();
        let overhead = valid.contents.len() - oracle().len();
        for oracle in [
            " ".repeat(MAX_GENERATED_SOURCE_BYTES),
            "?".repeat(MAX_GENERATED_SOURCE_BYTES),
            "é".repeat(MAX_GENERATED_SOURCE_BYTES),
        ] {
            let bytes = oracle.len() + overhead;
            assert_eq!(
                render(&make_spec(oracle, vec![input("x"), call()])).unwrap_err(),
                UnsupportedObligation::ResourceLimitExceeded { bytes }
            );
        }
        assert!(matches!(
            render(&make_spec("?".into(), vec![input("x"), call()])),
            Err(UnsupportedObligation::InvalidGeneratedSyntax { .. })
        ));
        let at_limit = format!(
            "{}{}",
            oracle(),
            " ".repeat(MAX_GENERATED_SOURCE_BYTES - valid.contents.len())
        );
        assert_eq!(
            render(&make_spec(at_limit, vec![input("x"), call()]))
                .unwrap()
                .contents
                .len(),
            MAX_GENERATED_SOURCE_BYTES
        );
    }

    #[trace("FR-833-AC-29")]
    #[test]
    fn explicit_and_toolchain_default_render_without_an_unwind_attribute() {
        for unwind in [
            crate::kani::abi::KaniUnwind::Explicit(2),
            crate::kani::abi::KaniUnwind::ToolchainDefault,
        ] {
            let spec = HarnessSpec::new(
                "unwind policy control".into(),
                HarnessPath {
                    module: ModuleSymbol::try_from("unwind_control").unwrap(),
                    harness: HarnessSymbol::try_from("check").unwrap(),
                },
                oracle(),
                ProofKind::Proof,
                vec![input("x"), call()],
                vec![Cover {
                    condition: expression("answer"),
                    message: "the selected condition is reachable".into(),
                }],
                unwind,
                KaniSolver::Cadical,
            )
            .unwrap();
            let source = render(&spec).unwrap();
            assert!(!source.contents.contains("kani::unwind"));
        }
    }

    pub fn unsatisfiable_harness() -> crate::kani::identity::KaniScalarObligationHarness {
        use crate::kani::identity::{
            KaniScalarObligationHarness, ScalarObligationArgument, ScalarObligationIdentity,
        };
        // The safe addition is reached before the contradiction. Its overflow check gives
        // the classifier a successful property; the final cover is then unsatisfied.
        let spec = make_spec(
            oracle(),
            vec![
                input("x"),
                Statement::Let(LetBinding {
                    name: "_shifted".into(),
                    ty: None,
                    mutable: false,
                    init: Init::Expression(expression("x + 1_i64")),
                }),
                Statement::Assume {
                    condition: expression("x < 0 && x >= 0"),
                },
                call(),
            ],
        );
        let rust = render(&spec).unwrap();
        let identity = ScalarObligationIdentity {
                integer_representation: crate::kani::identity::ScalarIntegerRepresentation::General,
                native_integer_selection: None,
            ceilings: crate::kani::identity::ProofCeilings {
                memory_bytes: std::num::NonZeroU64::new(128 * 1024 * 1024).unwrap(),
                wall_clock: std::time::Duration::from_secs(30),
            },
            node_id: serde_json::from_value(serde_json::json!({"package":"kani-render-test", "path":["operation"], "ordinal":0})).unwrap(),
            operation_identity: "independent.control".into(), oracle_symbol: "probe".into(),
            module_symbol: spec.path().module.clone(), harness_symbol: spec.path().harness.clone(),
            arguments: vec![ScalarObligationArgument { identifier: "x".into(), minimum: -1, maximum: 1 }],
            inferred_operands: vec![], requirement_occurrence: None, path_condition: vec![], guard_inputs: vec![], enum_scalar: None,
 float_scalar: None, division_scalar: None, solver: spec.solver(), unwind: spec.unwind(), options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
        };
        let record =
            super::super::record::record(spec.path().module.as_str(), &identity, &rust).unwrap();
        KaniScalarObligationHarness::generated(identity, rust, record)
    }
}
