// SPDX-License-Identifier: AGPL-3.0-or-later
//! Compiler item and candidate erasure comparison for resolver qualification.

use filament_canonical::{sha256_with_domain, Limits, Sha256Digest};
use filament_codegen_rule_function::{
    resolve_expanded, RangeFacts, ResolveCode, ResolveError, ResolvedFunction,
};
use filament_codegen_user_source::{compiler::CapturedCompilations, SnapshotError};
use filament_exact::{Bounds, StorageBudget};
use fsl_proof_ir::term::{Emit, Material, ProofRefusal};
use ix_trace_rs::implements;
use quote::ToTokens;

use super::{
    ensure_snapshot_identity, link_error, PreparedResolverPlan, ResolvedFunctionEmitter,
    ResolverProjection,
};

#[derive(Debug, thiserror::Error)]
pub(super) enum QualificationError<'program> {
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    #[error("source resolver refused prepared material: {0:?}")]
    Material(ProofRefusal<'program>),
}

pub(super) struct QualifiedProjection<'comparison, 'source> {
    pub(super) source: ResolverProjection,
    pub(super) expanded: ResolvedFunction,
    pub(super) receipt: &'comparison CompilerReceipt<'source>,
}

/// Why compiler evidence did not identify an equivalent implementation.
#[derive(Debug, thiserror::Error)]
pub enum CompilerReceiptError {
    /// Cargo's lock, graph, or captured dependency contents differ.
    #[error("erased Cargo manifest, lock or dependency closure differs from production")]
    Dependencies,
    /// The named compiler item is absent, ambiguous, or has a different receiver.
    #[error("cannot identify selected inherent Rust function {0} in the compiler output")]
    Item(String),
    /// The expansion printer did not return a Rust compilation unit.
    #[error("cannot parse the {0} ordinary Rust expansion")]
    Expansion(&'static str),
    /// The erased expansion changed Rust tokens.
    #[error("erased executable Rust tokens differ from production")]
    Tokens,
    /// The erased token stream cannot be sealed within the receipt limit.
    #[error("cannot seal erased Rust tokens: {0}")]
    TokenDigest(#[source] filament_canonical::Error),
    /// The ordinary compiler resolved different executable Rust.
    #[error("erased typed MIR differs from production")]
    Mir,
}

/// Opaque qualification evidence that two sealed inputs compile to the same Rust.
///
/// The production Driver and Verus artifact producer own proof authorization.
#[derive(Debug)]
pub struct CompilerReceipt<'source> {
    captures: &'source CapturedCompilations<'source>,
    function: Vec<String>,
    item_identity: String,
    tokens_sha256: Sha256Digest,
}

impl<'source> CompilerReceipt<'source> {
    /// Compare the two compiler-owned captures at the authored Rust path.
    #[implements("FR-059-AC-12", "FR-059-AC-13")]
    pub fn compare(
        captures: &'source CapturedCompilations<'source>,
        function: &[String],
    ) -> Result<Self, CompilerReceiptError> {
        let ordinary = captures.ordinary();
        let erased = captures.candidate();
        if !ordinary.same_dependencies(erased) {
            return Err(CompilerReceiptError::Dependencies);
        }
        let missing_item = || CompilerReceiptError::Item(function.join("::"));
        let item_identity = selected_identity(ordinary.hir(), function).ok_or_else(missing_item)?;
        if selected_identity(erased.hir(), function) != Some(item_identity) {
            return Err(missing_item());
        }

        let expanded_tokens = |name, expansion| {
            syn::parse_file(expansion)
                .map(|file| file.into_token_stream().to_string())
                .map_err(|_| CompilerReceiptError::Expansion(name))
        };
        let tokens = expanded_tokens("production", ordinary.expanded())?;
        if tokens != expanded_tokens("erased", erased.expanded())? {
            return Err(CompilerReceiptError::Tokens);
        }
        if !ordinary.same_mir(erased) {
            return Err(CompilerReceiptError::Mir);
        }
        let tokens_sha256 = sha256_with_domain(
            b"filament-erased-rust-tokens-v1",
            tokens.as_str(),
            Limits::new(128 * 1024 * 1024),
        )
        .map_err(CompilerReceiptError::TokenDigest)?;
        Ok(Self {
            captures,
            function: function.to_vec(),
            item_identity: item_identity.to_owned(),
            tokens_sha256,
        })
    }

    /// Compiler item identity within the pinned compilation.
    pub fn item_identity(&self) -> &str {
        &self.item_identity
    }

    /// Compiler observations and sealed input owners used for comparison.
    pub fn captures(&self) -> &CapturedCompilations<'source> {
        self.captures
    }

    /// Digest of the matching expanded Rust token stream.
    pub fn tokens_sha256(&self) -> Sha256Digest {
        self.tokens_sha256
    }

    #[implements("FR-059-AC-14")]
    pub(super) fn qualify<'comparison, 'member, 'program: 'member, Job>(
        &'comparison self,
        material: &Material<'_, 'program, PreparedResolverPlan<'member, 'program, Job>>,
        facts: &RangeFacts,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<QualifiedProjection<'comparison, 'source>, QualificationError<'program>> {
        let loan = material.plan().loan();
        let operation = loan.operation().operation();
        ensure_snapshot_identity(loan.source(), self.captures.ordinary_source(), operation)?;
        if self.function != loan.resolved().function {
            return Err(link_error(ResolveCode::WrongSelection, operation).into());
        }
        self.verify_sources()
            .map_err(|error| link_error(ResolveCode::SourceRead, error.to_string()))?;
        let expanded = resolve_expanded(
            loan.selected(),
            self.captures.ordinary().expanded(),
            facts,
            bounds,
            storage,
        )?;
        if loan.resolved().abi() != expanded.abi() {
            return Err(link_error(ResolveCode::WrongSelection, operation).into());
        }
        let source = ResolvedFunctionEmitter::new()
            .emit(material)
            .map_err(QualificationError::Material)?;
        Ok(QualifiedProjection {
            source,
            expanded,
            receipt: self,
        })
    }

    fn verify_sources(&self) -> Result<(), SnapshotError> {
        self.captures.ordinary_source().verify()?;
        self.captures.candidate_source().verify()
    }
}

fn selected_identity<'a>(hir: &'a str, function: &[String]) -> Option<&'a str> {
    let (method, receiver) = function.split_last()?;
    let (_, modules) = receiver.split_last()?;
    let receiver = receiver
        .iter()
        .map(|part| normalized_ident(part))
        .collect::<Vec<_>>()
        .join("::");
    let modules = modules
        .iter()
        .map(|part| normalized_ident(part))
        .collect::<Vec<_>>();
    let owners = hir.split("\nDefId(").filter_map(|block| {
        let block = block.strip_prefix("DefId(").unwrap_or(block);
        block.split_once(") => OwnerNodes {\n")
    });
    let mut methods = owners.clone().filter_map(|(identity, body)| {
        let mut path = local_path(identity)?.split("::");
        if !modules.iter().all(|module| path.next() == Some(*module)) {
            return None;
        }
        let implementation = path.next()?;
        let impl_number = implementation.strip_prefix("{impl#")?.strip_suffix('}')?;
        if !impl_number.bytes().all(|byte| byte.is_ascii_digit()) || path.next().is_some()
            || !body.contains("\n                kind: Impl(\n")
        {
            return None;
        }
        let (_, body) = body.split_once("\n                        of_trait: None,\n                        self_ty: Ty {\n")?;
        let (self_type, items) = body.split_once("\n                        items: [\n")?;
        let (_, self_id) = self_type.split_once("\n                                        res: Def(\n                                            Struct,\n                                            DefId(")?;
        let (self_id, _) = self_id.split_once("),\n")?;
        if local_path(self_id)? != receiver {
            return None;
        }
        let (items, _) = items.split_once("\n                        ],")?;
        let named = format!("{}::{}", identity.split_once(" ~ ")?.1, normalized_ident(method));
        let expected = items.lines().filter_map(move |line| {
            let line = line.trim().strip_prefix("owner_id: DefId(")?.strip_suffix("),")?;
            (line.split_once(" ~ ")?.1 == named).then_some(line)
        });
        Some(expected)
    })
    .flatten();
    let identity = methods.next()?;
    if methods.next().is_some() {
        return None;
    }
    let mut declarations = owners.filter(|(id, body)| {
        *id == identity
            && body.contains("\n        node: ImplItem(\n")
            && body.contains("\n                kind: Fn(\n")
    });
    declarations.next()?;
    declarations.next().is_none().then_some(identity)
}

fn normalized_ident(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

fn local_path(identity: &str) -> Option<&str> {
    let (index, identity) = identity.split_once(" ~ ")?;
    let index = index.strip_prefix("0:")?;
    if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    identity.split_once("]::").map(|(_, path)| path)
}
