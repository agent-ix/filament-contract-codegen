//! The shared, process-free recipe for capturing the original native Twin frame pair.

use super::{
    model,
    native_twin::{Run, Twin},
    subject,
};
use filament_contract_codegen::{
    generate_state_frame_obligations, parse_assertion_playback, FrameReplay, FrameReplayError,
    PlaybackRefusal, ProofCeilings, StateFrameHarness, StateFrameIdentity, StateFrameRefusal,
    StateFrameRequest, WitnessDecodeLimits,
};
use ix_trace_rs::implements;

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

/// Generate the original forbidden frame harness, retaining caller ceilings and unwind four.
#[implements("FR-017-AC-70")]
pub fn forbidden_harness(ceilings: ProofCeilings) -> Result<StateFrameHarness, StateFrameRefusal> {
    forbidden_harness_with_state_fields(ceilings, &[model::FIELDS[0].0, model::FIELDS[1].0])
}

/// Generate the forbidden frame harness for the supplied caller-known fields.
#[implements("FR-017-AC-70")]
pub fn forbidden_harness_with_state_fields(
    ceilings: ProofCeilings,
    state_fields: &[&str],
) -> Result<StateFrameHarness, StateFrameRefusal> {
    let twin = Twin::new();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    generate_state_frame_obligations(
        &StateFrameRequest {
            ceilings,
            package: &package,
            clause: &clause,
            state_path: "crate::subject::Account",
            state_fields,
            subject_path: "crate::subject::deposit_touching_audit",
            unwind: 4,
        },
        twin.minted_role_identities("BalanceNeverDrops"),
    )
    .map(|obligations| obligations.frame)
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
        "//! Generated obligation check crate.\n\n{}\npub mod subject {{\n{}}}\n",
        harness.rust.contents,
        subject_source(),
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
