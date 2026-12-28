//! The one place CG calls `filament-canonical`'s RFC 8785 encoder and digest (AD-004, AD-003 E-1).
//!
//! A digest preimage is encoded here and nowhere else. Serde may project an owning record into a
//! bounded JSON value; only `filament-canonical` orders and hashes its bytes.

use std::{fmt, io, num::NonZeroU64};

use filament_canonical::{Encode, Limits};
use filament_exact::{length_amount, Bounds, Needed, PhysicalStop, Stop, StorageLease};
use serde::Serialize;

use crate::core::artifact::MAX_ARTIFACT_BYTES;

/// The canonical byte ceiling of one digest preimage.
const PREIMAGE_BYTES: usize = 1 << 20;
const PREIMAGE_LIMITS: Limits = Limits::new(PREIMAGE_BYTES as u64);
// FiniteInput's owning serializer writes each object/reference as a three-field map. The corpus
// identity replaces those maps with three-string tuples before hashing. Each map is 35 bytes
// longer than its tuple, and validated fields are nonempty: a map is less than four times its
// tuple's bytes. A final preimage within 1 MiB therefore has an owning input projection within
// 4 MiB. Keep this intermediate allocation bounded without refusing a valid compact identity.
const OWNER_INPUT_PROJECTION_BYTES: usize = 4 * PREIMAGE_BYTES;
// Reserve one byte for the required trailing newline in the artifact itself.
const ARTIFACT_LIMITS: Limits = Limits::new((MAX_ARTIFACT_BYTES - 1) as u64);

/// Why a value has no canonical bytes or digest.
#[derive(Debug)]
pub struct DigestError(DigestErrorKind);

#[derive(Debug)]
enum DigestErrorKind {
    Projection(serde_json::Error),
    Shape(&'static str),
    Encode(filament_canonical::Error),
}

impl fmt::Display for DigestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            DigestErrorKind::Projection(error) => {
                write!(f, "JSON preimage projection failed: {error}")
            }
            DigestErrorKind::Shape(message) => write!(f, "JSON preimage shape changed: {message}"),
            DigestErrorKind::Encode(error) => {
                write!(f, "the value is not RFC 8785 encodable: {error}")
            }
        }
    }
}

impl std::error::Error for DigestError {}

/// The SHA-256 digest of the RFC 8785 encoding of `preimage`, with no domain label. This is
/// interim: ADR-013 O-09 records that the obligation identity's digest domain is not in the closed
/// FR-201 set today, and QC-4 / TK-07 may add one, which would change every identity.
///
/// # Errors
///
/// [`DigestError`] when `preimage` has no RFC 8785 encoding within the ceilings.
pub fn content_digest<T: Encode + ?Sized>(preimage: &T) -> Result<[u8; 32], DigestError> {
    content_digest_with_limits(preimage, PREIMAGE_LIMITS)
}

/// The SHA-256 digest of an RFC 8785 encoding with a caller-selected bounded ceiling.
///
/// This stays in the canonical boundary so specialized identities can retain a larger documented
/// bound without introducing another direct encoder call elsewhere in the crate.
pub fn content_digest_with_limits<T: Encode + ?Sized>(
    preimage: &T,
    limits: Limits,
) -> Result<[u8; 32], DigestError> {
    filament_canonical::sha256(preimage, limits)
        .map(|digest| *digest.as_bytes())
        .map_err(|error| DigestError(DigestErrorKind::Encode(error)))
}

/// The RFC 8785 canonical bytes of `value`: the bytes [`content_digest`] hashes, for a document
/// that is provided as well as addressed by its `sha256-jcs` digest.
///
/// # Errors
///
/// [`DigestError`] when `value` has no RFC 8785 encoding within the ceilings.
pub fn content_bytes<T: Encode + ?Sized>(value: &T) -> Result<Vec<u8>, DigestError> {
    filament_canonical::to_vec(value, PREIMAGE_LIMITS)
        .map_err(|error| DigestError(DigestErrorKind::Encode(error)))
}

/// Projects an owning serializer into a JSON value under the digest-preimage ceiling. The
/// counted first pass refuses oversized input before `to_value` allocates its tree. The returned
/// value must still pass through `content_digest` or `content_bytes`; serde does not emit the
/// canonical digest bytes.
///
/// # Errors
///
/// [`DigestError`] when the owning record cannot be projected within the ceiling.
pub fn preimage_value<T: Serialize + ?Sized>(value: &T) -> Result<serde_json::Value, DigestError> {
    projected_value(
        value,
        PREIMAGE_BYTES,
        "canonical preimage exceeds the byte ceiling",
    )
}

/// Projects the owning `FiniteInput` before its object/reference maps become compact tuples.
/// The final normalized preimage is still checked against [`PREIMAGE_LIMITS`].
///
/// # Errors
///
/// [`DigestError`] when the owning record exceeds its derived intermediate ceiling.
pub fn owner_input_value<T: Serialize + ?Sized>(
    value: &T,
) -> Result<serde_json::Value, DigestError> {
    projected_value(
        value,
        OWNER_INPUT_PROJECTION_BYTES,
        "finite input projection exceeds the byte ceiling",
    )
}

fn projected_value<T: Serialize + ?Sized>(
    value: &T,
    byte_limit: usize,
    error: &'static str,
) -> Result<serde_json::Value, DigestError> {
    counted_projection(value, byte_limit, error)
        .map_err(|error| DigestError(DigestErrorKind::Projection(error)))?;
    serde_json::to_value(value).map_err(|error| DigestError(DigestErrorKind::Projection(error)))
}

/// Refuses a change to the owning serializer's required identity shape.
pub fn preimage_shape_changed(message: &'static str) -> DigestError {
    DigestError(DigestErrorKind::Shape(message))
}

/// A typed generated JSON artifact could not be encoded within the artifact ceiling.
#[derive(Debug)]
pub enum ArtifactJsonError {
    /// The typed record could not be projected into JSON values.
    Projection(serde_json::Error),
    /// The canonical encoder refused the projected value.
    Encode(filament_canonical::Error),
    /// Canonical JSON bytes could not be represented as Rust text.
    Utf8(std::string::FromUtf8Error),
}

/// The finite generated record shapes allowed through the JSON artifact projection. Each
/// implementation must be a derived, bounded-depth `Serialize` record with no user-defined
/// serializer that can emit unbounded nested values.
pub trait ArtifactJsonRecord: Serialize {}

/// Discards a serde projection while bounding the bytes it can ask us to write. The preflight
/// runs before `to_value`, so an oversized record never materializes an unbounded JSON tree.
struct ProjectionCounter<F>(F);

impl<F: FnMut(usize) -> io::Result<()>> io::Write for ProjectionCounter<F> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (self.0)(bytes.len())?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn counted_projection<T: Serialize + ?Sized>(
    value: &T,
    limit: usize,
    message: &'static str,
) -> Result<(), serde_json::Error> {
    let mut remaining = limit;
    serde_json::to_writer(
        ProjectionCounter(|bytes| {
            remaining = remaining
                .checked_sub(bytes)
                .ok_or_else(|| io::Error::other(message))?;
            Ok(())
        }),
        value,
    )
}

/// Why a storage-funded serde projection could not be counted.
#[derive(Debug)]
pub enum FundedProjectionError {
    /// The serializer refused the value.
    Projection(serde_json::Error),
    /// The original execution or storage owner stopped the projection.
    Stopped(Stop),
}

/// Count a serde JSON projection and fund the specified copies before they are allocated.
/// The lease keeps its original charge on error. JSON output retains serde's own field order.
///
/// # Errors
/// Returns the original stop or the serializer's error.
pub fn funded_projection_len<T: Serialize + ?Sized>(
    value: &T,
    bounds: &Bounds,
    lease: &mut StorageLease,
    copies: NonZeroU64,
) -> Result<usize, FundedProjectionError> {
    use FundedProjectionError::{Projection, Stopped};

    let before = lease.bytes();
    let mut counted = 0usize;
    let mut stopped = None;
    let capacity = || {
        Stop::Physical(PhysicalStop::Capacity {
            requested: Needed::Unrepresentable,
        })
    };
    bounds.poll().map_err(Stopped)?;
    let projection = serde_json::to_writer(
        ProjectionCounter(|bytes| {
            let mut fund = || {
                bounds.poll()?;
                let size = counted.checked_add(bytes).ok_or_else(capacity)?;
                let retained = length_amount(size)
                    .checked_mul(copies.get())
                    .and_then(|retained| before.checked_add(retained))
                    .ok_or_else(capacity)?;
                lease.resize(retained)?;
                counted = size;
                Ok::<_, Stop>(())
            };
            fund().map_err(|stop| {
                stopped = Some(stop);
                io::Error::other("funded JSON projection stopped")
            })
        }),
        value,
    );
    let result = match stopped {
        Some(stop) => Err(Stopped(stop)),
        None => projection
            .map_err(Projection)
            .and_then(|()| bounds.poll().map_err(Stopped)),
    };
    if let Err(error) = result {
        lease.resize(before).map_err(Stopped)?;
        return Err(error);
    }
    Ok(counted)
}

impl fmt::Display for ArtifactJsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Projection(error) => error.fmt(f),
            Self::Encode(error) => error.fmt(f),
            Self::Utf8(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ArtifactJsonError {}

/// RFC 8785 text for a typed generated artifact, followed by one newline. The record's own
/// `Serialize` implementation defines its schema; `serde_json::Value` is only an intermediate
/// tree. A counted serde preflight limits its size before allocation. The sole emitted byte
/// encoder is `filament-canonical`, which walks that tree with an explicit stack.
///
/// # Errors
///
/// [`ArtifactJsonError`] when projection or canonical encoding fails, including the byte ceiling.
pub fn artifact_json<T: ArtifactJsonRecord + ?Sized>(
    value: &T,
) -> Result<String, ArtifactJsonError> {
    counted_projection(
        value,
        MAX_ARTIFACT_BYTES - 1,
        "generated JSON projection exceeds the artifact ceiling",
    )
    .map_err(ArtifactJsonError::Projection)?;
    let tree = serde_json::to_value(value).map_err(ArtifactJsonError::Projection)?;
    let mut bytes =
        filament_canonical::to_vec(&tree, ARTIFACT_LIMITS).map_err(ArtifactJsonError::Encode)?;
    bytes.push(b'\n');
    String::from_utf8(bytes).map_err(ArtifactJsonError::Utf8)
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;
    use serde::Serialize;

    use super::artifact_json;

    #[derive(Serialize)]
    struct Unsorted<'a> {
        zeta: &'a str,
        alpha: u8,
    }

    impl super::ArtifactJsonRecord for Unsorted<'_> {}

    /// The emitted file has canonical key order and one newline;
    /// an ordinary serde_json serializer would preserve this struct's opposite field order.
    #[trace("TC-023")]
    #[test]
    fn generated_json_uses_canonical_bytes() {
        let text = artifact_json(&Unsorted {
            zeta: "z",
            alpha: 1,
        })
        .expect("bounded record");
        assert_eq!(text, "{\"alpha\":1,\"zeta\":\"z\"}\n");
    }

    /// A typed artifact above its byte ceiling refuses rather than
    /// returning a truncated or partially encoded JSON file.
    #[trace("TC-023")]
    #[test]
    fn generated_json_refuses_an_over_bound_record() {
        let large = "x".repeat(super::MAX_ARTIFACT_BYTES);
        let error = artifact_json(&Unsorted {
            zeta: &large,
            alpha: 1,
        })
        .expect_err("the counted projection must refuse before materializing a JSON tree");
        assert!(matches!(
            error,
            super::ArtifactJsonError::Projection(ref source)
                if source.is_io()
                    && source.to_string().contains("exceeds the artifact ceiling")
        ));
    }
}
