//! Validated, private harness descriptions (FR-015).

use super::outcome::{UnsupportedObligation, MAX_OBLIGATION_UNWIND};
use crate::kani::identity::{KaniAssumption, KaniAssumptionList};
use crate::oracle::clause::V2ClauseOracle;
use crate::{
    core::identity::HarnessPath,
    kani::abi::{adapter_options, witness_options, KaniPrimitiveType, KaniSolver, KaniUnwind},
    kani::identity::{CollectionIfBranch, CollectionKindIdentity, CollectionPredicateIdentity},
};
use ix_trace_rs::implements;
use std::collections::BTreeSet;
use syn::{
    ext::IdentExt,
    parse::{Parse, ParseStream},
    visit::{self, Visit},
    Expr, Pat, Token,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum HarnessSpecError {
    CoverCount(usize),
    LiteralTrueCover,
    CallCount(usize),
    InputAfterCall,
    AssumeAfterCall,
    AssertBeforeCall,
    /// A `Forget` statement before the subject call.
    ForgetBeforeCall,
    /// A `Forget` statement naming a value no earlier statement bound in its scope.
    ForgetUnbound(String),
    DuplicateBinding(String),
    InvalidIdentifier(String),
    InvalidDomain,
    InvalidUnwind(u32),
    InvalidMessage,
    InvalidExpression,
    ForbiddenExpression,
}
impl std::fmt::Display for HarnessSpecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for HarnessSpecError {}
impl From<HarnessSpecError> for UnsupportedObligation {
    fn from(error: HarnessSpecError) -> Self {
        Self::InvalidGeneratedSyntax {
            error: error.to_string(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ExprText(String);
impl ExprText {
    pub(super) fn new(text: impl Into<String>) -> Result<Self, HarnessSpecError> {
        let text = text.into();
        let expression =
            syn::parse_str::<Expr>(&text).map_err(|_| HarnessSpecError::InvalidExpression)?;
        let mut check = ExpressionCheck {
            forbidden: text.contains("#["),
        };
        check.visit_expr(&expression);
        if check.forbidden {
            return Err(HarnessSpecError::ForbiddenExpression);
        }
        Ok(Self(text))
    }
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}
struct Matches {
    expression: Expr,
    pattern: Pat,
}
impl Parse for Matches {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let expression = input.parse()?;
        input.parse::<Token![,]>()?;
        let pattern = Pat::parse_multi_with_leading_vert(input)?;
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
        if !input.is_empty() {
            return Err(input.error("unguarded pattern required"));
        }
        Ok(Self {
            expression,
            pattern,
        })
    }
}
struct ExpressionCheck {
    forbidden: bool,
}
impl<'ast> Visit<'ast> for ExpressionCheck {
    fn visit_expr(&mut self, expression: &'ast Expr) {
        if matches!(
            expression,
            Expr::Block(_)
                | Expr::Unsafe(_)
                | Expr::Async(_)
                | Expr::Closure(_)
                | Expr::Loop(_)
                | Expr::While(_)
                | Expr::ForLoop(_)
                | Expr::Let(_)
                | Expr::Const(_)
                | Expr::TryBlock(_)
        ) {
            self.forbidden = true;
        }
        visit::visit_expr(self, expression);
    }
    fn visit_block(&mut self, _: &'ast syn::Block) {
        self.forbidden = true;
    }
    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path.segments.pairs().any(|pair| {
            let segment = pair.value();
            identifier_identity(&segment.ident) == "kani"
                && (pair.punct().is_some()
                    || matches!(&segment.arguments, syn::PathArguments::AngleBracketed(arguments)
                        if arguments.colon2_token.is_some()))
        }) {
            self.forbidden = true;
        }
        visit::visit_path(self, path);
    }
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {
        self.forbidden = true;
    }
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if !mac
            .path
            .get_ident()
            .is_some_and(|name| identifier_identity(name) == "matches")
        {
            self.forbidden = true;
            return;
        }
        match syn::parse2::<Matches>(mac.tokens.clone()) {
            Ok(arguments) => {
                let mut nested = ExpressionCheck { forbidden: false };
                nested.visit_expr(&arguments.expression);
                nested.visit_pat(&arguments.pattern);
                self.forbidden |= nested.forbidden;
            }
            Err(_) => self.forbidden = true,
        }
    }
    fn visit_pat(&mut self, pattern: &'ast Pat) {
        if matches!(pattern, Pat::Macro(_)) {
            self.forbidden = true;
            return;
        }
        visit::visit_pat(self, pattern);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ProofKind {
    Proof,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum LetType {
    I128,
    I64,
    Boolean,
    Unit,
}
#[derive(Clone, Debug)]
pub(super) enum Init {
    Expression(ExprText),
    ScalarMeter(filament_exact::ScalarLimits),
}
#[derive(Clone, Debug)]
pub(super) struct LetBinding {
    pub(super) name: String,
    pub(super) ty: Option<LetType>,
    pub(super) mutable: bool,
    pub(super) init: Init,
}
#[derive(Clone, Debug)]
pub(super) enum Argument {
    Value(String),
    /// A fixed lazy Boolean outcome passed to the generated oracle.
    BooleanOutcomeClosure(String),
    Borrow(String),
    BorrowMut(String),
}
#[derive(Clone, Debug)]
pub(super) enum Statement {
    Input {
        name: String,
        ty: KaniPrimitiveType,
        domain: (i128, i128),
        then: Vec<LetBinding>,
    },
    /// Bounded input whose checked effective range is listed atomically with its range fact.
    BoundInput {
        name: String,
        ty: KaniPrimitiveType,
        domain: (i128, i128),
        then: Vec<LetBinding>,
        assumption: KaniAssumption,
    },
    /// Input whose checked range applies only when its option member is present.
    BoundConditionalInput {
        name: String,
        ty: KaniPrimitiveType,
        domain: (i128, i128),
        condition: ExprText,
        assumption: Option<KaniAssumption>,
    },
    Assume {
        condition: ExprText,
    },
    /// Assumption whose typed manifest entry is emitted atomically beside it.
    BoundAssume {
        condition: ExprText,
        assumption: KaniAssumption,
    },
    Let(LetBinding),
    Call {
        result: String,
        callee: String,
        args: Vec<Argument>,
    },
    /// Fixed compiled runtime subject for the V2 Boolean implication control.
    SubjectImplicationCall,
    Assert {
        condition: ExprText,
        message: String,
    },
    /// Place the harness's single cover after drawing inputs and before proving the assertion.
    CoverHere,
    /// The produced result's or state field's admitted domain, checked after the subject call and
    /// before invoking its clause oracle.
    ProducedResultDomainAssert {
        condition: ExprText,
        message: String,
    },
    /// Leak a fat runtime value so no symbolic drop glue runs. At the top level the
    /// renderer reads the cover condition into a `bool` first, emits the forgets, and ends with the
    /// cover, so the cover stays the last statement and still observes the value.
    Forget(String),
    /// A post-call probe executes only on the checked short-circuit path.
    ConditionalProbe {
        condition: ExprText,
        body: Vec<Statement>,
    },
}

/// Count generated premise-stop checks in the same recursive order used by the renderer.
pub(super) fn premise_stop_assertion_count(body: &[Statement]) -> usize {
    body.iter()
        .map(|statement| match statement {
            Statement::Assert { message, .. } if message.starts_with("kani-inconclusive-stop:") => {
                1
            }
            Statement::ConditionalProbe { body, .. } => premise_stop_assertion_count(body),
            _ => 0,
        })
        .sum()
}

pub(super) fn assumption_list(
    body: &[Statement],
) -> Result<KaniAssumptionList, UnsupportedObligation> {
    fn collect(
        body: &[Statement],
        entries: &mut Vec<KaniAssumption>,
    ) -> Result<(), UnsupportedObligation> {
        for statement in body {
            match statement {
                Statement::BoundInput { assumption, .. }
                | Statement::BoundAssume { assumption, .. } => entries.push(assumption.clone()),
                Statement::BoundConditionalInput {
                    assumption: Some(assumption),
                    ..
                } => entries.push(assumption.clone()),
                Statement::BoundConditionalInput {
                    assumption: None, ..
                } => {}
                Statement::ConditionalProbe { body, .. } => collect(body, entries)?,
                Statement::Input {
                    ty: KaniPrimitiveType::Boolean,
                    domain: (0, 1),
                    ..
                } => {}
                Statement::Input { .. } | Statement::Assume { .. } => {
                    return Err(UnsupportedObligation::RenderFailed);
                }
                _ => {}
            }
        }
        Ok(())
    }
    let mut entries = Vec::new();
    collect(body, &mut entries)?;
    Ok(KaniAssumptionList::Entries(entries))
}
#[derive(Clone, Debug)]
pub(super) struct Cover {
    pub(super) condition: ExprText,
    pub(super) message: String,
}

fn operation_cover(
    operation: &CollectionOperationSpec,
    reachability: &str,
) -> Result<Cover, HarnessSpecError> {
    Ok(Cover {
        condition: ExprText::new(format!(
            "matches!(outcome, ClauseEvaluation::Completed(true)){reachability}"
        ))?,
        message: if operation.postcondition {
            "a state satisfying the operation preconditions reaches its postcondition"
        } else {
            "the selected precondition is satisfiable in its admitted domain"
        }
        .to_owned(),
    })
}

#[derive(Clone, Copy, Debug)]
pub(super) enum CollectionQuantifier {
    ForAll,
    Exists,
}

impl CollectionQuantifier {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::ForAll => "forall",
            Self::Exists => "exists",
        }
    }
    pub(super) fn iterator_method(self) -> &'static str {
        match self {
            Self::ForAll => "all",
            Self::Exists => "any",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct CollectionSpec {
    pub(super) field_name: String,
    pub(super) item_name: String,
    pub(super) length_name: String,
    pub(super) minimum_length: i64,
    pub(super) maximum_length: i64,
    pub(super) array_len: usize,
    pub(super) kind: CollectionKindIdentity,
    pub(super) element: CollectionElement,
    pub(super) quantifier: CollectionQuantifier,
    pub(super) predicate: CollectionPredicateIdentity,
}
#[derive(Clone, Debug)]
pub(super) struct CollectionOperationSpec {
    pub(super) identity: crate::kani::identity::CollectionOperationIdentity,
    pub(super) postcondition: bool,
    pub(super) method: Option<CollectionMethod>,
}

#[derive(Clone, Debug)]
pub(super) struct CollectionMethod {
    pub(super) receiver: String,
    pub(super) function: String,
    pub(super) fields: Vec<(String, CollectionRustType)>,
    pub(super) parameters: Vec<(String, Option<u32>)>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum CollectionRustType {
    Boolean,
    Integer(u32),
    ExactValue,
}

#[derive(Clone, Debug)]
pub(super) struct FrameSpec {
    pub(super) prefix: String,
    pub(super) state_path: String,
    pub(super) subject_path: String,
    pub(super) state_fields: Vec<FrameField>,
    pub(super) assumptions: Vec<KaniAssumption>,
    pub(super) assertion: FrameAssertion,
}

#[derive(Clone, Debug)]
pub(super) struct FrameField {
    pub(super) model_name: String,
    pub(super) declaring_node_id: filament_contract_model::CheckedNodeId,
    pub(super) name: String,
    pub(super) width: u32,
}

#[derive(Clone, Debug)]
pub(super) enum FrameAssertion {
    Postcondition {
        field: String,
        operator: &'static str,
        left_is_pre: bool,
        message: String,
    },
    Effects(Vec<(String, String)>),
}
impl CollectionSpec {
    pub(super) fn predicate_expression(&self) -> String {
        match &self.predicate {
            CollectionPredicateIdentity::IntegerGreaterOrEqual { threshold } => {
                format!("item >= {threshold}")
            }
            CollectionPredicateIdentity::IntegerEqual { value } => format!("item == {value}"),
            CollectionPredicateIdentity::IntegerIfAtMost {
                split,
                then_branch,
                else_branch,
                bound,
            } => {
                let branch = |branch: &CollectionIfBranch| match branch {
                    CollectionIfBranch::Element => "item".to_owned(),
                    CollectionIfBranch::Literal { value } => value.to_string(),
                };
                format!(
                    "(if item < {split} {{ {} }} else {{ {} }}) <= {bound}",
                    branch(then_branch),
                    branch(else_branch)
                )
            }
            CollectionPredicateIdentity::BooleanNotEqual { value } => format!("item != {value}"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum CollectionElement {
    Boolean,
    Integer { minimum: i64, maximum: i64 },
}

#[derive(Clone, Debug)]
pub(super) struct HarnessSpec {
    path: HarnessPath,
    shape: HarnessShape,
    cover: Cover,
    unwind: KaniUnwind,
    solver: KaniSolver,
    options: Vec<String>,
    witness_options: Vec<String>,
}
#[derive(Clone, Debug)]
pub(super) enum HarnessShape {
    Statements {
        label: String,
        oracle_source: String,
        proof: ProofKind,
        body: Vec<Statement>,
    },
    Collection(CollectionSpec),
    CollectionOperation(Box<CollectionOperationSpec>),
    Frame(FrameSpec),
    Constrained {
        identity: Box<crate::kani::identity::constrained::ConstrainedMethodIdentity>,
        conditions: Box<ConstrainedConditionsSpec>,
    },
}
fn identifier_identity(identifier: &syn::Ident) -> String {
    identifier.unraw().to_string()
}
fn identifier(name: &str) -> Result<String, HarnessSpecError> {
    syn::parse_str::<syn::Ident>(name)
        .map(|identifier| identifier_identity(&identifier))
        .map_err(|_| HarnessSpecError::InvalidIdentifier(name.to_owned()))
}
fn message(text: &str) -> Result<(), HarnessSpecError> {
    if text.contains(['"', '\\', '{', '}', '\n', '\r']) {
        Err(HarnessSpecError::InvalidMessage)
    } else {
        Ok(())
    }
}
fn bind(names: &mut BTreeSet<String>, name: &str) -> Result<String, HarnessSpecError> {
    let identity = identifier(name)?;
    if !names.insert(identity.clone()) {
        return Err(HarnessSpecError::DuplicateBinding(name.to_owned()));
    }
    Ok(identity)
}
fn literal_true(expression: &Expr) -> bool {
    let mut expression = expression;
    loop {
        expression = match expression {
            Expr::Paren(parenthesized) => &parenthesized.expr,
            Expr::Group(group) => &group.expr,
            Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Bool(value),
                ..
            }) => return value.value,
            _ => return false,
        };
    }
}
impl HarnessSpec {
    pub(super) fn new_frame(
        path: HarnessPath,
        frame: FrameSpec,
        cover_message: String,
        unwind: impl Into<KaniUnwind>,
        solver: KaniSolver,
    ) -> Result<Self, HarnessSpecError> {
        let unwind = unwind.into();
        if !unwind.is_valid(MAX_OBLIGATION_UNWIND) {
            return Err(HarnessSpecError::InvalidUnwind(
                unwind.explicit_bound().unwrap_or(0),
            ));
        }
        message(&cover_message)?;
        if syn::parse_str::<syn::Path>(&frame.state_path).is_err()
            || syn::parse_str::<syn::Path>(&frame.subject_path).is_err()
        {
            return Err(HarnessSpecError::InvalidExpression);
        }
        let mut fields = BTreeSet::new();
        for field in &frame.state_fields {
            identifier(&field.name)?;
            if !fields.insert(field.name.clone()) {
                return Err(HarnessSpecError::DuplicateBinding(field.name.clone()));
            }
            if !matches!(field.width, 8 | 16 | 32 | 64 | 128) {
                return Err(HarnessSpecError::InvalidDomain);
            }
        }
        for assumption in &frame.assumptions {
            let KaniAssumption::EffectiveRange {
                member_path,
                lower,
                upper,
                declaring_node_id: Some(_),
                ..
            } = assumption
            else {
                return Err(HarnessSpecError::InvalidDomain);
            };
            let [model_name] = member_path.as_slice() else {
                return Err(HarnessSpecError::InvalidDomain);
            };
            if !frame
                .state_fields
                .iter()
                .any(|field| &field.model_name == model_name)
                || lower > upper
            {
                return Err(HarnessSpecError::InvalidDomain);
            }
        }
        match &frame.assertion {
            FrameAssertion::Postcondition { field, .. } if !fields.contains(field) => {
                return Err(HarnessSpecError::InvalidDomain);
            }
            FrameAssertion::Effects(checked) if checked.is_empty() => {
                return Err(HarnessSpecError::InvalidDomain);
            }
            FrameAssertion::Effects(checked)
                if checked.iter().any(|(field, _)| !fields.contains(field)) =>
            {
                return Err(HarnessSpecError::InvalidDomain);
            }
            _ => {}
        }
        let options = adapter_options(&path.to_string(), unwind, solver, false);
        let witness_options = witness_options(&path.to_string(), unwind, solver, false);
        Ok(Self {
            path,
            shape: HarnessShape::Frame(frame),
            cover: Cover {
                condition: ExprText::new("true")?,
                message: cover_message,
            },
            unwind,
            solver,
            options,
            witness_options,
        })
    }
    pub(super) fn new(
        label: String,
        path: HarnessPath,
        oracle_source: String,
        proof: ProofKind,
        body: Vec<Statement>,
        covers: Vec<Cover>,
        unwind: impl Into<KaniUnwind>,
        solver: KaniSolver,
    ) -> Result<Self, HarnessSpecError> {
        Self::new_with_call_count(
            label,
            path,
            oracle_source,
            proof,
            body,
            covers,
            unwind,
            solver,
            1,
        )
    }

    /// Construct a direct-expression harness that embeds no oracle and contains no generated
    /// `Statement::Call`. Native V2 clause harnesses use this path so their machine expectation
    /// cannot accidentally call Exact (FR-038-AC-4).
    #[implements("FR-038-AC-4")]
    pub(super) fn new_without_oracle(
        label: String,
        path: HarnessPath,
        proof: ProofKind,
        body: Vec<Statement>,
        covers: Vec<Cover>,
        unwind: impl Into<KaniUnwind>,
        solver: KaniSolver,
    ) -> Result<Self, HarnessSpecError> {
        Self::new_with_call_count(
            label,
            path,
            String::new(),
            proof,
            body,
            covers,
            unwind,
            solver,
            0,
        )
    }

    /// Attach generated source helpers without dropping any existing oracle source.
    pub(super) fn with_harness_helpers(mut self, helpers: String) -> Self {
        if let HarnessShape::Statements { oracle_source, .. } = &mut self.shape {
            if !helpers.is_empty() {
                if !oracle_source.is_empty() {
                    oracle_source.push('\n');
                }
                oracle_source.push_str(&helpers);
            }
        }
        self
    }

    fn new_with_call_count(
        label: String,
        path: HarnessPath,
        oracle_source: String,
        proof: ProofKind,
        body: Vec<Statement>,
        covers: Vec<Cover>,
        unwind: impl Into<KaniUnwind>,
        solver: KaniSolver,
        expected_calls: usize,
    ) -> Result<Self, HarnessSpecError> {
        if covers.len() != 1 {
            return Err(HarnessSpecError::CoverCount(covers.len()));
        }
        let mut covers = covers.into_iter();
        let cover = covers.next().ok_or(HarnessSpecError::CoverCount(0))?;
        message(&label)?;
        message(&cover.message)?;
        if syn::parse_str::<Expr>(cover.condition.as_str())
            .is_ok_and(|expression| literal_true(&expression))
        {
            return Err(HarnessSpecError::LiteralTrueCover);
        }
        let unwind = unwind.into();
        if !unwind.is_valid(MAX_OBLIGATION_UNWIND) {
            return Err(HarnessSpecError::InvalidUnwind(
                unwind.explicit_bound().unwrap_or(0),
            ));
        }
        let calls = body
            .iter()
            .filter(|s| matches!(s, Statement::Call { .. }))
            .count();
        if calls != expected_calls || (expected_calls == 0 && !oracle_source.is_empty()) {
            return Err(HarnessSpecError::CallCount(calls));
        }
        let mut called = false;
        let mut covered = false;
        let mut names = BTreeSet::new();
        for statement in &body {
            match statement {
                Statement::Input {
                    name,
                    ty,
                    domain: (minimum, maximum),
                    then,
                }
                | Statement::BoundInput {
                    name,
                    ty,
                    domain: (minimum, maximum),
                    then,
                    ..
                } => {
                    if called || covered {
                        return Err(HarnessSpecError::InputAfterCall);
                    }
                    let (low, high) = match ty {
                        KaniPrimitiveType::I64 => (i128::from(i64::MIN), i128::from(i64::MAX)),
                        KaniPrimitiveType::Boolean => (0, 1),
                    };
                    if minimum > maximum || *minimum < low || *maximum > high {
                        return Err(HarnessSpecError::InvalidDomain);
                    }
                    let input_identity = bind(&mut names, name)?;
                    let mut shadowed = false;
                    for binding in then {
                        if identifier(&binding.name)? == input_identity && !shadowed {
                            shadowed = true;
                        } else {
                            bind(&mut names, &binding.name)?;
                        }
                    }
                }
                Statement::BoundConditionalInput {
                    name,
                    ty,
                    domain: (minimum, maximum),
                    ..
                } => {
                    if called || covered {
                        return Err(HarnessSpecError::InputAfterCall);
                    }
                    let (low, high) = match ty {
                        KaniPrimitiveType::I64 => (i128::from(i64::MIN), i128::from(i64::MAX)),
                        KaniPrimitiveType::Boolean => (0, 1),
                    };
                    if minimum > maximum || *minimum < low || *maximum > high {
                        return Err(HarnessSpecError::InvalidDomain);
                    }
                    bind(&mut names, name)?;
                }
                Statement::Assume { .. } if called => {
                    return Err(HarnessSpecError::AssumeAfterCall);
                }
                Statement::Assume { .. } => {}
                Statement::BoundAssume { .. } if called => {
                    return Err(HarnessSpecError::AssumeAfterCall);
                }
                Statement::BoundAssume { .. } => {}
                Statement::CoverHere => {
                    if covered || called {
                        return Err(HarnessSpecError::InvalidExpression);
                    }
                    covered = true;
                }
                Statement::Let(binding) => {
                    bind(&mut names, &binding.name)?;
                }
                Statement::Call {
                    result,
                    callee,
                    args,
                } => {
                    bind(&mut names, result)?;
                    identifier(callee)?;
                    for argument in args {
                        let name = match argument {
                            Argument::Value(name)
                            | Argument::BooleanOutcomeClosure(name)
                            | Argument::Borrow(name)
                            | Argument::BorrowMut(name) => name,
                        };
                        identifier(name)?;
                    }
                    called = true;
                }
                Statement::SubjectImplicationCall if !called => {
                    return Err(HarnessSpecError::AssertBeforeCall);
                }
                Statement::SubjectImplicationCall => {}
                Statement::Assert { message: text, .. } => {
                    if !called && expected_calls != 0 {
                        return Err(HarnessSpecError::AssertBeforeCall);
                    }
                    message(text)?;
                }
                Statement::ProducedResultDomainAssert { message: text, .. } => {
                    if called || !(names.contains("subject_result") || names.contains("subject")) {
                        return Err(HarnessSpecError::AssertBeforeCall);
                    }
                    message(text)?;
                }
                Statement::Forget(name) => {
                    if !called {
                        return Err(HarnessSpecError::ForgetBeforeCall);
                    }
                    if !names.contains(name) {
                        return Err(HarnessSpecError::ForgetUnbound(name.clone()));
                    }
                }
                Statement::ConditionalProbe { body, .. } => {
                    if !called && expected_calls != 0 {
                        return Err(HarnessSpecError::AssertBeforeCall);
                    }
                    let mut local = BTreeSet::new();
                    for item in body {
                        match item {
                            Statement::Let(binding) => {
                                bind(&mut local, &binding.name)?;
                            }
                            Statement::Assert { message: text, .. } => message(text)?,
                            Statement::Forget(name) if local.contains(name) => {}
                            Statement::Forget(name) => {
                                return Err(HarnessSpecError::ForgetUnbound(name.clone()));
                            }
                            _ => return Err(HarnessSpecError::InvalidExpression),
                        }
                    }
                }
            }
        }
        let options = adapter_options(&path.to_string(), unwind, solver, false);
        let witness_options = witness_options(&path.to_string(), unwind, solver, false);
        Ok(Self {
            path,
            shape: HarnessShape::Statements {
                label,
                oracle_source,
                proof,
                body,
            },
            cover,
            unwind,
            solver,
            options,
            witness_options,
        })
    }
    pub(super) fn new_collection(
        path: HarnessPath,
        collection: CollectionSpec,
        unwind: impl Into<KaniUnwind>,
        solver: KaniSolver,
    ) -> Result<Self, HarnessSpecError> {
        let item_identity = identifier(&collection.item_name)?;
        let length_identity = identifier(&collection.length_name)?;
        if item_identity == length_identity
            || collection.minimum_length < 0
            || collection.minimum_length > collection.maximum_length
            || collection.array_len
                != usize::try_from(collection.maximum_length)
                    .map_err(|_| HarnessSpecError::InvalidDomain)?
            || matches!(collection.element, CollectionElement::Integer { minimum, maximum } if minimum > maximum)
        {
            return Err(HarnessSpecError::InvalidDomain);
        }
        let unwind = unwind.into();
        if !unwind.is_valid(MAX_OBLIGATION_UNWIND) {
            return Err(HarnessSpecError::InvalidUnwind(
                unwind.explicit_bound().unwrap_or(0),
            ));
        }
        let options = adapter_options(&path.to_string(), unwind, solver, false);
        let witness_options = witness_options(&path.to_string(), unwind, solver, false);
        let cover = Cover {
            condition: ExprText::new(format!(
                "{} == {} || {} == {}",
                collection.length_name,
                collection.minimum_length,
                collection.length_name,
                collection.maximum_length
            ))?,
            message: "a selected field cardinality endpoint is reachable".to_owned(),
        };
        Ok(Self {
            path,
            shape: HarnessShape::Collection(collection),
            cover,
            unwind,
            solver,
            options,
            witness_options,
        })
    }
    pub(super) fn into_collection_operation(
        mut self,
        operation: CollectionOperationSpec,
    ) -> Result<Self, HarnessSpecError> {
        if !matches!(self.shape, HarnessShape::Collection(_)) {
            return Err(HarnessSpecError::InvalidDomain);
        }
        self.cover = operation_cover(&operation, "")?;
        self.shape = HarnessShape::CollectionOperation(Box::new(operation));
        Ok(self)
    }

    pub(super) fn new_collection_operation(
        path: HarnessPath,
        operation: CollectionOperationSpec,
        unwind: impl Into<KaniUnwind>,
        solver: KaniSolver,
    ) -> Result<Self, HarnessSpecError> {
        let unwind = unwind.into();
        if !unwind.is_valid(MAX_OBLIGATION_UNWIND) {
            return Err(HarnessSpecError::InvalidUnwind(
                unwind.explicit_bound().unwrap_or(0),
            ));
        }
        let maximums = operation
            .identity
            .fields
            .iter()
            .filter_map(|field| match field.bounds {
                super::super::identity::SymbolicBounds::Sequence { maximum_length, .. } => {
                    Some(format!(" && {}_len == {maximum_length}", field.slot))
                }
                _ => None,
            })
            .collect::<String>();
        let cover = operation_cover(&operation, &maximums)?;
        let options = adapter_options(&path.to_string(), unwind, solver, false);
        let witness_options = witness_options(&path.to_string(), unwind, solver, false);
        Ok(Self {
            path,
            shape: HarnessShape::CollectionOperation(Box::new(operation)),
            cover,
            unwind,
            solver,
            options,
            witness_options,
        })
    }
    pub(super) fn shape(&self) -> &HarnessShape {
        &self.shape
    }
    pub(super) fn path(&self) -> &HarnessPath {
        &self.path
    }
    pub(super) fn cover(&self) -> &Cover {
        &self.cover
    }
    pub(super) fn unwind(&self) -> KaniUnwind {
        self.unwind
    }
    pub(super) fn solver(&self) -> KaniSolver {
        self.solver
    }
    pub(super) fn options(&self) -> &[String] {
        &self.options
    }
    pub(super) fn witness_options(&self) -> &[String] {
        &self.witness_options
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::identity::{HarnessSymbol, ModuleSymbol};
    use ix_trace_rs::trace;

    fn expression(text: &str) -> ExprText {
        ExprText::new(text).unwrap()
    }
    fn binding(name: &str) -> LetBinding {
        LetBinding {
            name: name.into(),
            ty: None,
            mutable: false,
            init: Init::Expression(expression("x")),
        }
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
    fn cover() -> Cover {
        Cover {
            condition: expression("answer"),
            message: "reachable".into(),
        }
    }

    #[test]
    fn assumption_list_follows_typed_emissions_recursively() {
        let range = KaniAssumption::EffectiveRange {
            operation_identity: "checked-operation".into(),
            parameter_ordinal: Some(0),
            declaring_node_id: None,
            member_path: Vec::new(),
            lower: -1,
            upper: 1,
        };
        let invariant = KaniAssumption::ContextInvariant {
            operation_identity: "checked-operation".into(),
            node_id: filament_contract_model::CheckedNodeId {
                package: "fixture".into(),
                path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                    "invariant".into(),
                )],
                ordinal: 0,
            },
            occurrence: filament_contract_model::CheckedOccurrence {
                role: filament_contract_model::CheckedOccurrenceRole::Expression,
                ordinal: 0,
            },
            object: crate::kani::identity::InvariantPreservationObject::Receiver,
        };
        let optional_range = KaniAssumption::EffectiveRange {
            operation_identity: "checked-operation".into(),
            parameter_ordinal: Some(2),
            declaring_node_id: None,
            member_path: vec!["amount".into()],
            lower: 1,
            upper: 5,
        };
        let body = vec![
            Statement::BoundInput {
                name: "x".into(),
                ty: KaniPrimitiveType::I64,
                domain: (-1, 1),
                then: Vec::new(),
                assumption: range.clone(),
            },
            Statement::ConditionalProbe {
                condition: expression("true"),
                body: vec![Statement::BoundAssume {
                    condition: expression("x >= 0"),
                    assumption: invariant.clone(),
                }],
            },
            Statement::BoundConditionalInput {
                name: "optional_amount".into(),
                ty: KaniPrimitiveType::I64,
                domain: (1, 5),
                condition: expression("present"),
                assumption: Some(optional_range.clone()),
            },
        ];
        assert_eq!(
            assumption_list(&body).unwrap(),
            KaniAssumptionList::Entries(vec![range, invariant, optional_range])
        );
        assert!(assumption_list(&[input("unattributed")]).is_err());
        assert!(assumption_list(&[Statement::Assume {
            condition: expression("true"),
        }])
        .is_err());
    }
    fn construct_with_oracle(
        body: Vec<Statement>,
        covers: Vec<Cover>,
        unwind: u32,
        oracle_source: &str,
    ) -> Result<HarnessSpec, HarnessSpecError> {
        HarnessSpec::new(
            "control".into(),
            HarnessPath {
                module: ModuleSymbol::try_from("control").unwrap(),
                harness: HarnessSymbol::try_from("check").unwrap(),
            },
            oracle_source.into(),
            ProofKind::Proof,
            body,
            covers,
            unwind,
            KaniSolver::Cadical,
        )
    }
    fn construct(
        body: Vec<Statement>,
        covers: Vec<Cover>,
        unwind: u32,
    ) -> Result<HarnessSpec, HarnessSpecError> {
        construct_with_oracle(body, covers, unwind, "fn probe(_: &i64) -> bool { true }")
    }
    fn error(body: Vec<Statement>, covers: Vec<Cover>, unwind: u32) -> HarnessSpecError {
        construct(body, covers, unwind).unwrap_err()
    }

    #[trace("FR-038-AC-4", "TC-025")]
    #[test]
    fn harness_helpers_append_without_replacing_oracle_modules() {
        const ORACLE_SOURCE: &str = "fn probe(_: &i64) -> bool { true }\npub fn oracle_clause() -> bool { true }\nmod requires_0 { pub fn oracle_clause() -> bool { true } }";
        let spec = construct_with_oracle(vec![input("x"), call()], vec![cover()], 4, ORACLE_SOURCE)
            .expect("the oracle-backed harness is valid")
            .with_harness_helpers("fn __fsl_function_UnderOne_0(_: i64) -> bool { true }".into());
        let HarnessShape::Statements { oracle_source, .. } = spec.shape else {
            panic!("the helper fixture is a statements harness");
        };
        assert!(oracle_source.contains("pub fn oracle_clause() -> bool { true }"));
        assert!(oracle_source.contains("fn probe(_: &i64) -> bool { true }"));
        assert!(
            oracle_source.contains("mod requires_0 { pub fn oracle_clause() -> bool { true } }")
        );
        assert!(oracle_source.contains("fn __fsl_function_UnderOne_0(_: i64) -> bool { true }"));
    }

    #[trace("FR-015-AC-99", "TC-025")]
    #[test]
    fn collection_constructor_refuses_invalid_domains_and_bindings() {
        let path = HarnessPath {
            module: ModuleSymbol::try_from("collection_control").unwrap(),
            harness: HarnessSymbol::try_from("check").unwrap(),
        };
        let valid = CollectionSpec {
            field_name: "items".into(),
            item_name: "selected_items".into(),
            length_name: "selected_items_len".into(),
            minimum_length: 0,
            maximum_length: 3,
            array_len: 3,
            kind: CollectionKindIdentity::Sequence,
            element: CollectionElement::Integer {
                minimum: 0,
                maximum: 3,
            },
            quantifier: CollectionQuantifier::ForAll,
            predicate: CollectionPredicateIdentity::IntegerGreaterOrEqual { threshold: 0 },
        };
        let check = |collection, unwind| {
            HarnessSpec::new_collection(path.clone(), collection, unwind, KaniSolver::Cadical)
        };
        assert!(check(valid.clone(), 4).is_ok());
        assert!(matches!(
            check(
                CollectionSpec {
                    length_name: valid.item_name.clone(),
                    ..valid.clone()
                },
                4
            ),
            Err(HarnessSpecError::InvalidDomain)
        ));
        assert!(matches!(
            check(
                CollectionSpec {
                    item_name: "r#selected_items".into(),
                    length_name: "selected_items".into(),
                    ..valid.clone()
                },
                4
            ),
            Err(HarnessSpecError::InvalidDomain)
        ));
        assert!(matches!(
            check(
                CollectionSpec {
                    minimum_length: 4,
                    ..valid.clone()
                },
                4
            ),
            Err(HarnessSpecError::InvalidDomain)
        ));
        assert!(matches!(
            check(
                CollectionSpec {
                    minimum_length: -1,
                    ..valid.clone()
                },
                4
            ),
            Err(HarnessSpecError::InvalidDomain)
        ));
        assert!(matches!(
            check(
                CollectionSpec {
                    array_len: 2,
                    ..valid.clone()
                },
                4
            ),
            Err(HarnessSpecError::InvalidDomain)
        ));
        assert!(matches!(
            check(
                CollectionSpec {
                    element: CollectionElement::Integer {
                        minimum: 4,
                        maximum: 3
                    },
                    ..valid.clone()
                },
                4
            ),
            Err(HarnessSpecError::InvalidDomain)
        ));
        assert!(matches!(
            check(valid.clone(), 0),
            Err(HarnessSpecError::InvalidUnwind(0))
        ));
        assert!(matches!(
            check(
                CollectionSpec {
                    item_name: "not valid".into(),
                    ..valid
                },
                4
            ),
            Err(HarnessSpecError::InvalidIdentifier(_))
        ));
    }

    #[trace("FR-015-AC-112", "TC-025")]
    #[test]
    fn constructor_refuses_cover_call_and_statement_order_violations() {
        assert_eq!(
            error(vec![call()], vec![], 1),
            HarnessSpecError::CoverCount(0)
        );
        assert_eq!(
            error(vec![call()], vec![cover(), cover()], 1),
            HarnessSpecError::CoverCount(2)
        );
        for text in ["true", " true ", "(true)", "((true))"] {
            assert_eq!(
                error(
                    vec![call()],
                    vec![Cover {
                        condition: expression(text),
                        ..cover()
                    }],
                    1
                ),
                HarnessSpecError::LiteralTrueCover
            );
        }
        assert_eq!(
            error(vec![], vec![cover()], 1),
            HarnessSpecError::CallCount(0)
        );
        assert_eq!(
            error(vec![call(), call()], vec![cover()], 1),
            HarnessSpecError::CallCount(2)
        );
        assert_eq!(
            error(vec![call(), input("x")], vec![cover()], 1),
            HarnessSpecError::InputAfterCall
        );
        assert_eq!(
            error(
                vec![
                    call(),
                    Statement::Assume {
                        condition: expression("false")
                    }
                ],
                vec![cover()],
                1
            ),
            HarnessSpecError::AssumeAfterCall
        );
        assert_eq!(
            error(
                vec![
                    Statement::Assert {
                        condition: expression("true"),
                        message: "check".into()
                    },
                    call()
                ],
                vec![cover()],
                1
            ),
            HarnessSpecError::AssertBeforeCall
        );
    }

    #[trace("FR-038-AC-4", "TC-025")]
    #[test]
    fn direct_machine_harness_allows_assertions_without_an_oracle_call() {
        let path = HarnessPath {
            module: ModuleSymbol::try_from("machine_control").unwrap(),
            harness: HarnessSymbol::try_from("check").unwrap(),
        };
        let spec = HarnessSpec::new_without_oracle(
            "machine expectation".into(),
            path.clone(),
            ProofKind::Proof,
            vec![
                input("x"),
                Statement::Assert {
                    condition: expression("x >= -1"),
                    message: "the machine condition holds".into(),
                },
            ],
            vec![Cover {
                condition: expression("x == 0"),
                message: "the machine condition is reachable".into(),
            }],
            1,
            KaniSolver::Cadical,
        )
        .expect("direct machine harness with no Exact call");
        assert_eq!(spec.path(), &path);

        assert_eq!(
            HarnessSpec::new_without_oracle(
                "unexpected call".into(),
                path,
                ProofKind::Proof,
                vec![call()],
                vec![Cover {
                    condition: expression("answer"),
                    message: "the generated call is reachable".into(),
                }],
                1,
                KaniSolver::Cadical,
            )
            .unwrap_err(),
            HarnessSpecError::CallCount(1)
        );
    }

    /// A `Forget` is refused with its own errors: before the call, of a value never bound, and
    /// of a probe-local value the probe did not bind.
    #[trace("FR-015-AC-143", "TC-025")]
    #[test]
    fn forget_statement_refusals_name_their_own_errors() {
        assert_eq!(
            error(
                vec![input("x"), Statement::Forget("x".into()), call()],
                vec![cover()],
                1
            ),
            HarnessSpecError::ForgetBeforeCall
        );
        assert_eq!(
            error(
                vec![input("x"), call(), Statement::Forget("ghost".into())],
                vec![cover()],
                1
            ),
            HarnessSpecError::ForgetUnbound("ghost".into())
        );
        assert_eq!(
            error(
                vec![
                    input("x"),
                    call(),
                    Statement::ConditionalProbe {
                        condition: expression("true"),
                        body: vec![Statement::Forget("x".into())],
                    }
                ],
                vec![cover()],
                1
            ),
            HarnessSpecError::ForgetUnbound("x".into())
        );
        assert!(construct(
            vec![input("x"), call(), Statement::Forget("x".into())],
            vec![cover()],
            1
        )
        .is_ok());
    }

    #[trace("FR-015-AC-112", "TC-025")]
    #[test]
    fn constructor_checks_names_domains_messages_and_unwind_boundaries() {
        for unwind in [0, MAX_OBLIGATION_UNWIND + 1] {
            assert_eq!(
                error(vec![call()], vec![cover()], unwind),
                HarnessSpecError::InvalidUnwind(unwind)
            );
        }
        for unwind in [1, MAX_OBLIGATION_UNWIND] {
            let spec = construct(
                vec![
                    Statement::Input {
                        name: "x".into(),
                        ty: KaniPrimitiveType::I64,
                        domain: (i128::from(i64::MIN), i128::from(i64::MAX)),
                        then: vec![binding("native"), binding("x")],
                    },
                    call(),
                ],
                vec![cover()],
                unwind,
            )
            .unwrap();
            assert_eq!(
                spec.options(),
                adapter_options("control::check", unwind, KaniSolver::Cadical, false)
            );
        }
        for body in [
            vec![input("x"), input("x"), call()],
            vec![input("x"), Statement::Let(binding("x")), call()],
            vec![input("answer"), call()],
            vec![
                Statement::Input {
                    name: "x".into(),
                    ty: KaniPrimitiveType::I64,
                    domain: (0, 1),
                    then: vec![binding("x"), binding("x")],
                },
                call(),
            ],
        ] {
            assert!(matches!(
                error(body, vec![cover()], 1),
                HarnessSpecError::DuplicateBinding(_)
            ));
        }
        for name in ["", "x-y", "fn", "a::b", "_"] {
            for body in [
                vec![input(name), call()],
                vec![Statement::Let(binding(name)), call()],
                vec![
                    Statement::Input {
                        name: "x".into(),
                        ty: KaniPrimitiveType::I64,
                        domain: (0, 1),
                        then: vec![binding(name)],
                    },
                    call(),
                ],
                vec![Statement::Call {
                    result: name.into(),
                    callee: "probe".into(),
                    args: vec![],
                }],
                vec![Statement::Call {
                    result: "answer".into(),
                    callee: name.into(),
                    args: vec![],
                }],
            ] {
                assert_eq!(
                    error(body, vec![cover()], 1),
                    HarnessSpecError::InvalidIdentifier(name.into())
                );
            }
        }
        for (ty, domain) in [
            (KaniPrimitiveType::I64, (1, 0)),
            (KaniPrimitiveType::I64, (i128::from(i64::MIN) - 1, 0)),
            (KaniPrimitiveType::I64, (0, i128::from(i64::MAX) + 1)),
            (KaniPrimitiveType::Boolean, (-1, 1)),
            (KaniPrimitiveType::Boolean, (0, 2)),
        ] {
            assert_eq!(
                error(
                    vec![
                        Statement::Input {
                            name: "x".into(),
                            ty,
                            domain,
                            then: vec![]
                        },
                        call()
                    ],
                    vec![cover()],
                    1
                ),
                HarnessSpecError::InvalidDomain
            );
        }
        for forbidden in ['"', '\\', '{', '}', '\n', '\r'] {
            let text = format!("bad{forbidden}message");
            assert_eq!(
                error(
                    vec![call()],
                    vec![Cover {
                        message: text.clone(),
                        ..cover()
                    }],
                    1
                ),
                HarnessSpecError::InvalidMessage
            );
            assert_eq!(
                error(
                    vec![
                        call(),
                        Statement::Assert {
                            condition: expression("answer"),
                            message: text.clone()
                        }
                    ],
                    vec![cover()],
                    1
                ),
                HarnessSpecError::InvalidMessage
            );
            let path = construct(vec![call()], vec![cover()], 1)
                .unwrap()
                .path()
                .clone();
            assert_eq!(
                HarnessSpec::new(
                    text,
                    path,
                    String::new(),
                    ProofKind::Proof,
                    vec![call()],
                    vec![cover()],
                    1,
                    KaniSolver::Cadical
                )
                .unwrap_err(),
                HarnessSpecError::InvalidMessage
            );
        }
        construct(
            vec![
                Statement::Input {
                    name: "x".into(),
                    ty: KaniPrimitiveType::Boolean,
                    domain: (0, 1),
                    then: vec![],
                },
                call(),
            ],
            vec![cover()],
            1,
        )
        .unwrap();
    }

    #[trace("FR-015-AC-112", "TC-025")]
    #[test]
    fn expression_validation_descends_into_matches_arguments_and_patterns() {
        assert_eq!(
            ExprText::new("x +"),
            Err(HarnessSpecError::InvalidExpression)
        );
        for text in [
            "kani::any()",
            "kani :: any()",
            "#[allow(unused)] x",
            "{ x }",
            "unsafe { x }",
            "async { x }",
            "|x| x",
            "loop {}",
            "while false {}",
            "for x in y {}",
            "let x = y",
            "panic!()",
            "assert!(x)",
            "matches!(x, Some(y) if y > 0)",
            "matches!(panic!(), _)",
            "matches!({ x }, _)",
            "matches!(|x| x, _)",
            "matches!(x, m!())",
            "matches!(x, Some(m!()))",
            "matches!(matches!({ x }, _), true)",
            "match x { _ => { true } }",
            "if x { true } else { false }",
            "matches!(if x { true } else { false }, true)",
        ] {
            assert!(ExprText::new(text).is_err(), "must refuse {text}");
        }
        for text in [
            "match x { Some(value) => value > 0, _ => false }",
            "matches!(x, Some(_))",
            "matches!(x, A | B,)",
            "matches!(matches!(x, A), true)",
            "i128::from(x) + 1",
        ] {
            assert_eq!(expression(text).as_str(), text);
        }
    }

    #[trace("FR-015-AC-112", "TC-025")]
    #[test]
    fn expression_namespace_checks_use_identifier_identity_and_path_position() {
        for text in [
            "kani",
            "r#kani",
            "rt::kani",
            "rt::r#kani",
            "rt /* gap */ :: r#kani",
            "not_kani::any::<i64>()",
            "Kani::value",
            "matches!(r#kani, true)",
            "matches!(value, rt::r#kani)",
            "r#matches!(rt::r#kani, _)",
        ] {
            assert_eq!(
                ExprText::new(text).map(|expression| expression.as_str().to_owned()),
                Ok(text.to_owned()),
                "legal expression {text}"
            );
        }
        for text in [
            "kani :: any::<i64>()",
            "kani /* gap */ :: assume(false)",
            "r#kani :: any::<i64>()",
            "r#kani /* gap */ :: assume(false)",
            ":: r#kani :: any::<bool>()",
            "rt :: r#kani :: value",
            "kani :: <i64>()",
            "r#kani /* gap */ :: <i64>()",
            "rt :: r#kani :: <i64>()",
            "matches!(r#kani :: any::<bool>(), true)",
            "matches!(matches!(r#kani /* gap */ :: any::<bool>(), true), true)",
            "r#matches!(r#kani :: any::<bool>(), true)",
            "matches!(value, r#kani /* gap */ :: Some(_))",
        ] {
            assert_eq!(
                ExprText::new(text),
                Err(HarnessSpecError::ForbiddenExpression),
                "Kani namespace or turbofish spelling {text}"
            );
        }
    }

    #[trace("FR-015-AC-112", "TC-025")]
    #[test]
    fn raw_identifiers_cannot_evade_duplicate_binding_checks() {
        for (first, second) in [("x", "r#x"), ("r#x", "x")] {
            for body in [
                vec![input(first), input(second), call()],
                vec![input(first), Statement::Let(binding(second)), call()],
                vec![
                    Statement::Let(binding(first)),
                    Statement::Let(binding(second)),
                    call(),
                ],
                vec![
                    input(first),
                    Statement::Call {
                        result: second.into(),
                        callee: "probe".into(),
                        args: vec![],
                    },
                ],
                vec![
                    Statement::Let(binding(first)),
                    Statement::Call {
                        result: second.into(),
                        callee: "probe".into(),
                        args: vec![],
                    },
                ],
                vec![
                    Statement::Input {
                        name: first.into(),
                        ty: KaniPrimitiveType::I64,
                        domain: (-1, 1),
                        then: vec![binding(first), binding(second)],
                    },
                    call(),
                ],
                vec![
                    Statement::Input {
                        name: "other".into(),
                        ty: KaniPrimitiveType::I64,
                        domain: (-1, 1),
                        then: vec![binding(first), binding(second)],
                    },
                    call(),
                ],
            ] {
                assert_eq!(
                    error(body, vec![cover()], 1),
                    HarnessSpecError::DuplicateBinding(second.into())
                );
            }
        }
        for (result, later) in [("answer", "r#answer"), ("r#answer", "answer")] {
            assert_eq!(
                error(
                    vec![
                        Statement::Call {
                            result: result.into(),
                            callee: "probe".into(),
                            args: vec![]
                        },
                        Statement::Let(binding(later))
                    ],
                    vec![cover()],
                    1
                ),
                HarnessSpecError::DuplicateBinding(later.into())
            );
        }
    }

    #[trace("FR-015-AC-112", "FR-015-AC-116", "TC-025")]
    #[test]
    fn own_input_shadow_accepts_raw_alias_once_and_preserves_source_spelling() {
        for (name, shadow) in [("x", "r#x"), ("r#x", "x"), ("r#x", "r#x")] {
            let spec = construct(
                vec![
                    Statement::Input {
                        name: name.into(),
                        ty: KaniPrimitiveType::I64,
                        domain: (-1, 1),
                        then: vec![binding("native"), binding(shadow)],
                    },
                    Statement::Let(binding("r#distinct")),
                    Statement::Call {
                        result: "r#answer".into(),
                        callee: "r#probe".into(),
                        args: vec![Argument::Borrow("r#x".into())],
                    },
                ],
                vec![cover()],
                1,
            )
            .unwrap();
            let source = super::super::render::render(&spec).unwrap().contents;
            assert!(source.contains(&format!("let {name}: i64 =")));
            assert!(source.contains(&format!("let {shadow} = x;")));
            assert!(source.contains("let r#answer = r#probe(&r#x);"));
            assert_eq!(
                error(
                    vec![
                        Statement::Input {
                            name: name.into(),
                            ty: KaniPrimitiveType::I64,
                            domain: (-1, 1),
                            then: vec![binding(shadow), binding(name)]
                        },
                        call()
                    ],
                    vec![cover()],
                    1
                ),
                HarnessSpecError::DuplicateBinding(name.into())
            );
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ConstrainedConditionsSpec {
    pub(super) safety: ConstrainedConditionSpec,
    pub(super) constraint: Option<ConstrainedConditionSpec>,
    pub(super) preconditions: Vec<Vec<ConstrainedConditionSpec>>,
    pub(super) type_invariants: Vec<Vec<super::clause::invariant::LinkedInvariant>>,
}

#[derive(Clone, Debug)]
pub(super) struct ConstrainedConditionSpec {
    pub(super) oracle: V2ClauseOracle,
    pub(super) inputs: Vec<crate::core::ir::clause::ClauseInput>,
}

impl HarnessSpec {
    #[implements("FR-833-AC-29")]
    pub(super) fn new_constrained(
        identity: crate::kani::identity::constrained::ConstrainedMethodIdentity,
        conditions: ConstrainedConditionsSpec,
    ) -> Result<Self, HarnessSpecError> {
        use crate::core::identity::{HarnessSymbol, ModuleSymbol};
        let unwind_valid = match identity.unwind {
            KaniUnwind::Explicit(bound) => {
                bound > identity.maximum_steps && bound <= MAX_OBLIGATION_UNWIND
            }
            KaniUnwind::ToolchainDefault => true,
        };
        if !unwind_valid || conditions.preconditions.len() != identity.operations.len() {
            return Err(HarnessSpecError::InvalidDomain);
        }
        let path = HarnessPath {
            module: ModuleSymbol::try_from(identity.module_symbol.clone())
                .map_err(|_| HarnessSpecError::InvalidIdentifier(identity.module_symbol.clone()))?,
            harness: HarnessSymbol::try_from("search")
                .map_err(|_| HarnessSpecError::InvalidIdentifier("search".into()))?,
        };
        let options = adapter_options(
            &path.to_string(),
            identity.unwind,
            KaniSolver::Cadical,
            false,
        );
        let witness_options = witness_options(
            &path.to_string(),
            identity.unwind,
            KaniSolver::Cadical,
            false,
        );
        if options != identity.options || witness_options != identity.witness_options {
            return Err(HarnessSpecError::InvalidExpression);
        }
        let unwind = identity.unwind;
        Ok(Self {
            path,
            shape: HarnessShape::Constrained {
                identity: Box::new(identity),
                conditions: Box::new(conditions),
            },
            cover: Cover {
                condition: ExprText::new("method_reached")?,
                message: "constrained ordinary nonvacuity".into(),
            },
            unwind,
            solver: KaniSolver::Cadical,
            options,
            witness_options,
        })
    }
}
