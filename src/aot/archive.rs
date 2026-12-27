//! Deterministic USTAR output over the admitted package and pinned runtime.

use std::ops::Range;

use filament_semantic_value::location::ExpressionLocation;
use filament_semantic_value::provenance::OccurrenceKey;
use fsl_eval::execution::PrepareSteps;
use fsl_foundation::identity_text::WireLimits;
use fsl_foundation::runtime_value_path_wire::OccurrenceWire;
use fsl_package::input_preparation::InputPreparation;
use fsl_plan::aot::{
    lower_reader_function, ContentDigest, Projection, ProjectionError, ReaderInput,
};
use ix_trace_rs::implements;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{render_rust, RenderError};

const BLOCK: usize = 512;

/// Identity of a dependency already admitted for this invocation.
#[derive(Serialize)]
pub struct DependencyIdentity<'a> {
    /// Checked dependency package identifier.
    pub package: &'a str,
    /// Lower-case SHA-256 of the exact admitted dependency bytes.
    pub digest: &'a str,
}

/// Inputs from the admitted checked package and the pinned runtime profile.
pub struct CrateInputs<'a> {
    /// The independently supplied manifest for the pinned child.
    pub cargo_manifest: &'a [u8],
    /// The independently supplied runtime dependency lock.
    pub cargo_lock: &'a [u8],
    /// The linked FSL child entry source including the generated body module.
    pub child_main: &'a [u8],
    /// Identity of the selected checked package.
    pub package: &'a str,
    /// The exact original E5 bytes.
    pub package_bytes: &'a [u8],
    /// The selected checked occurrences in request order.
    pub occurrences: &'a [&'a OccurrenceKey],
    /// The canonical package-keyed identity rows.
    pub identity_witness: &'a [u8],
    /// Canonical package-keyed equality rows where required.
    pub equality_witness: Option<&'a [u8]>,
    /// Identity of the pinned child and executor interface.
    pub executor_interface: &'a str,
    /// Admitted dependencies in stable closure order.
    pub dependencies: &'a [DependencyIdentity<'a>],
    /// Maximum bytes for the exact canonical plan.
    pub plan_bytes: usize,
}

/// Source-map evidence addressed against the final archive.
pub enum ArchiveRegion {
    /// Checked provenance of an emitted Rust operation or call.
    Rust {
        /// Half-open range in the archive's generated Rust payload.
        bytes: Range<usize>,
        /// Checked location to resolve in the admitted occurrence table.
        location: ExpressionLocation,
    },
    /// The embedded plan and its selected checked entry.
    Plan {
        /// Half-open payload range in the archive.
        bytes: Range<usize>,
        /// Checked occurrence whose closed plan is embedded.
        occurrence: OccurrenceWire,
    },
}

/// Binary crate archive and its externally recorded content identities.
pub struct CrateArchive {
    /// Exact USTAR bytes.
    pub bytes: Vec<u8>,
    /// SHA-256 of the exact USTAR bytes, in lower-case hexadecimal.
    pub digest: String,
    /// Digest of the exact admitted checked package.
    pub package_digest: ContentDigest,
    /// Domain-qualified identity of the canonical plan bytes.
    pub plan_digest: ContentDigest,
    /// Source evidence in ascending archive offset order.
    pub regions: Vec<ArchiveRegion>,
}

#[derive(Serialize)]
struct Descriptor<'a> {
    version: &'static str,
    package: &'a str,
    occurrences: &'a [OccurrenceWire],
    executor_interface: &'a str,
    dependencies: &'a [DependencyIdentity<'a>],
    package_digest: String,
    plan_digest: String,
}

/// Generate a crate from one checked value function with package-only reader authority.
///
/// # Errors
///
/// Refuses a checked construct or unavailable authority at preparation and
/// requires the output metadata to bind to the same package and selection.
#[implements("FR-1059-AC-1", "FR-1059-AC-9")]
pub fn generate_value_function(
    input: &ReaderInput<'_, '_>,
    preparation: &mut InputPreparation<'_>,
    inputs: &CrateInputs<'_>,
    limits: &WireLimits<'_>,
    meter: &mut PrepareSteps<'_>,
) -> Result<CrateArchive, RenderError> {
    if inputs.package != input.package_name() || inputs.package_bytes != input.package_bytes() {
        return Err(ProjectionError::Binding.into());
    }
    let plan = lower_reader_function(input, preparation, limits, meter)?;
    assemble_crate(&plan, inputs, limits, meter)
}

/// Render and package a standalone AOT crate with its pinned runtime inputs.
///
/// # Errors
///
/// Refuses unsupported entries, inconsistent checked identities, or the
/// invocation's preparation bounds before returning an archive.
#[implements("FR-1059-AC-1", "FR-1059-AC-6")]
pub fn assemble_crate(
    projection: &Projection,
    inputs: &CrateInputs<'_>,
    limits: &WireLimits<'_>,
    meter: &mut PrepareSteps<'_>,
) -> Result<CrateArchive, RenderError> {
    let entry = projection.check_embedded_function()?;
    if projection.function_identity(entry, limits)?.is_none() {
        return Err(ProjectionError::Unsupported {
            construct: "state clause execution",
            location: Box::new(projection.functions()[entry.0].location.clone()),
        }
        .into());
    }
    let plan = projection.encode(inputs.plan_bytes)?;
    let package_digest = ContentDigest::package(inputs.package_bytes);
    let plan_digest = ContentDigest::plan(&plan);
    Projection::read(
        &plan,
        inputs.plan_bytes,
        package_digest,
        plan_digest,
        inputs.occurrences,
        limits,
    )?;
    let occurrences = inputs
        .occurrences
        .iter()
        .map(|key| OccurrenceWire::of(key, limits))
        .collect::<Result<Vec<_>, _>>()
        .map_err(ProjectionError::from)?;
    let descriptor = fsl_foundation::canonical_json::encode(&Descriptor {
        version: "filament.aot-crate/v1",
        package: inputs.package,
        occurrences: &occurrences,
        executor_interface: inputs.executor_interface,
        dependencies: inputs.dependencies,
        package_digest: package_digest.to_string(),
        plan_digest: plan_digest.to_string(),
    })
    .map_err(|_| RenderError::DescriptorEncoding)?;
    let body = render_rust(projection, meter)?;
    let mut members = vec![
        ("Cargo.lock", inputs.cargo_lock),
        ("Cargo.toml", inputs.cargo_manifest),
        ("aot.json", descriptor.as_slice()),
        ("identities.json", inputs.identity_witness),
        ("package.qpkg", inputs.package_bytes),
        ("plan.json", plan.as_slice()),
        ("src/body.rs", body.source.as_bytes()),
        ("src/main.rs", inputs.child_main),
    ];
    if let Some(equality) = inputs.equality_witness {
        members.push(("equality.json", equality));
    }
    members.sort_unstable_by_key(|(path, _)| *path);
    let total = archive_size(&members).ok_or(RenderError::ArchiveCapacity)?;
    // The body was metered by the renderer. Charge every remaining archive byte once.
    let additional =
        u64::try_from(total - body.source.len()).map_err(|_| RenderError::ArchiveCapacity)?;
    meter
        .visit_block(additional)
        .map_err(RenderError::Preparation)?;

    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(total)
        .map_err(|_| RenderError::ArchiveCapacity)?;
    let mut regions = Vec::new();
    for (path, payload) in members {
        bytes.extend(header(path, payload.len())?);
        let start = bytes.len();
        bytes.extend_from_slice(payload);
        match path {
            "plan.json" => {
                regions.extend(
                    occurrences
                        .iter()
                        .cloned()
                        .map(|occurrence| ArchiveRegion::Plan {
                            bytes: start..bytes.len(),
                            occurrence,
                        }),
                )
            }
            "src/body.rs" => {
                regions.extend(body.regions.iter().map(|region| ArchiveRegion::Rust {
                    bytes: start + region.bytes.start..start + region.bytes.end,
                    location: region.location.clone(),
                }))
            }
            _ => {}
        }
        bytes.resize(aligned(bytes.len()).ok_or(RenderError::ArchiveCapacity)?, 0);
    }
    bytes.resize(total, 0);
    let digest = format!("{:x}", Sha256::digest(&bytes));
    Ok(CrateArchive {
        bytes,
        digest,
        package_digest,
        plan_digest,
        regions,
    })
}

fn archive_size(members: &[(&str, &[u8])]) -> Option<usize> {
    members.iter().try_fold(2 * BLOCK, |bytes, (_, payload)| {
        bytes
            .checked_add(BLOCK)?
            .checked_add(aligned(payload.len())?)
    })
}

fn aligned(bytes: usize) -> Option<usize> {
    Some(bytes.checked_add(BLOCK - 1)? / BLOCK * BLOCK)
}

fn header(path: &str, size: usize) -> Result<[u8; BLOCK], RenderError> {
    // All member names are fixed above and fit in the USTAR name field.
    let mut header = [0_u8; BLOCK];
    header[..path.len()].copy_from_slice(path.as_bytes());
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    let size = format!("{size:011o}\0");
    if size.len() != 12 {
        return Err(RenderError::ArchiveCapacity);
    }
    header[124..136].copy_from_slice(size.as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[148..156].fill(b' ');
    header[156] = b'0';
    header[257..265].copy_from_slice(b"ustar\x0000");
    header[329..337].copy_from_slice(b"0000000\0");
    header[337..345].copy_from_slice(b"0000000\0");
    let checksum = header.iter().map(|&byte| u32::from(byte)).sum::<u32>();
    header[148..156].copy_from_slice(format!("{checksum:06o}\0 ").as_bytes());
    Ok(header)
}
