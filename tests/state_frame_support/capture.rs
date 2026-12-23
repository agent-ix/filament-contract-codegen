//! The shared, process-free recipe for capturing the original native Twin frame pair.

use super::native_twin;
use super::{
    native_twin::{Run, Twin},
    subject,
};
use filament_contract_codegen::{
    generate_state_frame_obligations, parse_assertion_playback, FrameReplay, FrameReplayError,
    KaniObligationError, PlaybackRefusal, ProofCeilings, StateFrameHarness, StateFrameIdentity,
    StateFrameObligations, StateFrameRefusal, StateFrameRequest, WitnessDecodeLimits,
};
use ix_trace_rs::implements;

#[path = "bound_link.rs"]
pub(crate) mod bound_link;

/// A typed refusal while interpreting the original playback or constructing its native pair.
#[derive(Debug)]
pub enum NativeFrameCaptureError {
    /// The original bounded playback parser's refusal with harness/module attribution.
    Playback(PlaybackRefusal),
    /// The fixture requires exactly two eight-byte integer draws in original order.
    DrawShape,
    /// The unchanged native producer's refusal.
    Producer(Box<FrameReplayError>),
}

impl std::fmt::Display for NativeFrameCaptureError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "native frame capture: {self:?}")
    }
}

impl std::error::Error for NativeFrameCaptureError {
    #[implements("FR-017-AC-70")]
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Producer(refusal) => Some(refusal.as_ref()),
            Self::Playback(_) | Self::DrawShape => None,
        }
    }
}

/// The unchanged producer pair followed by its actual native pre-state and post-state.
pub type NativeFramePair = (FrameReplay, (i64, i64), (i64, i64));

/// The generation workspace the forbidden fixture requires: the most live bytes its generation
/// asks the storage owner for. One byte less stops generation.
pub(crate) const FORBIDDEN_FRAME_WORKSPACE_BYTES: u64 = 4923;

/// The forbidden fixture's checked inputs, generated under a caller's workspace bound.
pub(crate) struct ForbiddenFrame {
    twin: Twin,
    package: filament_contract_model::CheckedPackageV2,
    clause: filament_contract_model::CheckedNodeId,
    link: filament_contract_codegen::OwnedRuleFunctionLink,
}

impl ForbiddenFrame {
    pub(crate) fn new() -> Self {
        let twin = Twin::new();
        let (package, clause) = twin.emitted_package("BalanceNeverDrops");
        let link = frame_link(
            &twin,
            "BalanceNeverDrops",
            "deposit",
            "deposit_touching_audit",
        );
        Self {
            twin,
            package,
            clause,
            link,
        }
    }

    pub(crate) fn obligations(
        &self,
        ceilings: ProofCeilings,
        workspace_bytes: u64,
    ) -> Result<Result<StateFrameObligations, StateFrameRefusal>, KaniObligationError> {
        generate_state_frame_obligations(
            &mut filament_contract_codegen::kani::generate::context::GenerationContext::new(
                filament_exact::Bounds::new(
                    filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
                    filament_exact::Cancel::new(),
                ),
                filament_exact::StorageBudget::new(
                    filament_exact::StorageClass::Workspace,
                    workspace_bytes,
                ),
            ),
            &StateFrameRequest {
                ceilings,
                package: &self.package,
                clause: &self.clause,
                link: self.link.as_link(),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
            },
            self.twin.minted_role_identities("BalanceNeverDrops"),
        )
    }
}

/// Generate the original forbidden frame harness, retaining caller ceilings and unwind four.
#[implements("FR-017-AC-70")]
pub fn forbidden_harness(ceilings: ProofCeilings) -> Result<StateFrameHarness, StateFrameRefusal> {
    Ok(ForbiddenFrame::new()
        .obligations(ceilings, FORBIDDEN_FRAME_WORKSPACE_BYTES)
        .expect("state-frame generation completes")
        .expect("the native fixture produces both roles")
        .frame)
}

/// Check the requested frame fixture's link against the same Rust module used by Kani.
pub(crate) fn frame_link(
    twin: &Twin,
    clause: &str,
    operation: &str,
    method: &str,
) -> filament_contract_codegen::OwnedRuleFunctionLink {
    let relation = format!(
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {{
    type Bank::Account to "Account" {{ balance to "balance"{}; audit to "audit"{}; }};
    population Bank::accounts to "accounts";
    operation Bank::Account::{operation} to "Account::{method}" receiver "self" ();
}}
"#,
        twin.integer_field_view("balance"),
        twin.integer_field_view("audit"),
    );
    bound_link::link_for(
        twin,
        clause,
        &relation,
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    )
}

/// Bind the fixture implementation to the node used by a synthetic IR control.
///
/// The operation and object bindings come from the checked FSL fixture. Only the
/// occurrence key is selected from the synthetic package, whose caller is testing
/// a frame-lowering condition independently of FSL source emission.
#[allow(dead_code)]
pub(crate) fn synthetic_frame_link(
    package: &filament_contract_model::CheckedPackageV2,
    clause: &filament_contract_model::CheckedNodeId,
    method: &str,
) -> &'static filament_contract_codegen::OwnedRuleFunctionLink {
    use std::{collections::BTreeMap, sync::Mutex};
    type OwnedLink = filament_contract_codegen::OwnedRuleFunctionLink;
    static LINKS: Mutex<BTreeMap<String, OwnedLink>> = Mutex::new(BTreeMap::new());
    let mut link = LINKS
        .lock()
        .expect("fixture registry")
        .entry(method.to_owned())
        .or_insert_with(|| frame_link(&Twin::new(), "BalanceNeverDrops", "deposit", method))
        .clone();
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
    if let Some(node) = package
        .structural_key(clause)
        .and_then(|node| fsl_package::wire_id::structural_key(node, &bounds, &storage).ok())
    {
        link.bound.item = fsl_replay::OccurrenceKey::new(node, link.bound.item.origin().clone());
    }
    Box::leak(Box::new(link))
}

/// Original subject bytes used by both the proof crate and actual native invocations.
#[implements("FR-017-AC-70")]
pub fn subject_source() -> &'static str {
    include_str!("subject.rs")
}

/// Complete library text that embeds the original generated harness and subject unchanged.
#[implements("FR-017-AC-70")]
pub fn compiled_source(harness: &StateFrameHarness) -> String {
    format!(
        "{}\nextern crate self as filament_user_crate;\n{}\n",
        subject_source(),
        harness.rust.contents
    )
}

/// Read the actual two native pre-state draws under explicit original decoder bounds.
#[implements("FR-017-AC-70")]
pub fn playback_state(
    harness: &StateFrameIdentity,
    transcript: &str,
    limits: WitnessDecodeLimits,
) -> Result<(i64, i64), NativeFrameCaptureError> {
    let parsed = parse_assertion_playback(
        transcript,
        harness.harness_symbol.as_str(),
        harness.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .map_err(NativeFrameCaptureError::Playback)?;
    let [(_, balance), (_, audit)] = parsed.entries.as_slice() else {
        return Err(NativeFrameCaptureError::DrawShape);
    };
    let balance = balance
        .as_slice()
        .try_into()
        .map_err(|_| NativeFrameCaptureError::DrawShape)?;
    let audit = audit
        .as_slice()
        .try_into()
        .map_err(|_| NativeFrameCaptureError::DrawShape)?;
    Ok((i64::from_le_bytes(balance), i64::from_le_bytes(audit)))
}

/// Execute the original forbidden subject and construct its unchanged native producer pair.
#[implements("FR-017-AC-70")]
pub fn forbidden_pair(
    harness: &StateFrameIdentity,
    transcript: &str,
    limits: WitnessDecodeLimits,
) -> Result<NativeFramePair, NativeFrameCaptureError> {
    pair(harness, transcript, limits, subject::deposit_touching_audit)
}

/// Execute the permitted subject independently while retaining the original adverse playback.
#[implements("FR-017-AC-70")]
pub fn permitted_pair(
    harness: &StateFrameIdentity,
    transcript: &str,
    limits: WitnessDecodeLimits,
) -> Result<NativeFramePair, NativeFrameCaptureError> {
    pair(harness, transcript, limits, subject::deposit)
}

#[implements("FR-017-AC-70")]
fn pair(
    harness: &StateFrameIdentity,
    transcript: &str,
    limits: WitnessDecodeLimits,
    invoke: fn(&mut subject::Account),
) -> Result<NativeFramePair, NativeFrameCaptureError> {
    let pre = playback_state(harness, transcript, limits)?;
    let mut account = subject::Account {
        balance: pre.0,
        audit: pre.1,
    };
    invoke(&mut account);
    let post = (account.balance, account.audit);
    let twin = Twin::new();
    let invocation = twin.invocation("account", pre, post);
    let run = Run {
        harness: harness.clone(),
        playback: transcript.to_owned(),
        decode_limits: limits,
    };
    let replay = twin
        .try_frame_replay("deposit", &invocation, "account", "audit", &run)
        .map_err(|error| NativeFrameCaptureError::Producer(Box::new(error)))?;
    Ok((replay, pre, post))
}
