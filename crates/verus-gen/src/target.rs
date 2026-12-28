// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{ops::Range, path::Path};

use filament_checked::model::observation::Observation;
use filament_codegen_core::core::artifact::{Artifact, MAX_GENERATED_SOURCE_BYTES};
use filament_codegen_rule_function::{
    resolve, IntegerRange, RangeFacts, ResolveCode, ResolvedFunction,
};
use filament_exact::{Bounds, PhysicalStop, Stop, StorageBudget, StorageLease};
use fsl_foundation::source::provenance::SourceRegion;
use fsl_package::BoundItem;
use ix_trace_rs::implements;
use sha2::{Digest, Sha256};

use crate::{
    invalid_rust_binding,
    lower::{self, ReceiverInhabitant, Rule, Rules},
    UnsupportedPostcondition as Unsupported, VerusGenerationError, VerusItemRefusal,
};

pub(super) struct Annotated {
    pub rust: Artifact,
    pub function: Vec<String>,
    pub source_sha256: [u8; 32],
    pub source_body: Range<usize>,
    pub generated_body: Range<usize>,
    pub inhabitant: ReceiverInhabitant,
    pub retained_artifact: Option<StorageLease>,
}

#[implements(
    "FR-059-AC-1",
    "FR-059-AC-2",
    "FR-059-AC-3",
    "FR-059-AC-7",
    "FR-059-AC-8",
    "FSpec-FR-350-AC-7"
)]
pub(super) fn annotate(
    root: &Path,
    bound: &BoundItem,
    field: &lower::Field<'_>,
    condition: &str,
    authored_precondition: Option<&str>,
    locus: &SourceRegion,
    bounds: &Bounds,
    storage: &StorageBudget,
    rules: &impl Rules,
    entry: crate::VerusEntryWitness,
    retain_artifact: bool,
) -> Result<Annotated, VerusGenerationError> {
    let mut range_facts = RangeFacts::default();
    let representation = &field.representation;
    let field_range = IntegerRange {
        lower: representation.lower,
        upper: representation.upper,
    };
    range_facts
        .fields
        .insert(representation.model_field.clone(), field_range);
    range_facts.assumed.push(field_range);
    if let Some(parameter) = &field.parameter {
        let parameter_range = IntegerRange {
            lower: parameter.lower,
            upper: parameter.upper,
        };
        range_facts
            .parameters
            .insert(parameter.name.clone(), parameter_range);
        range_facts.assumed.push(parameter_range);
    }
    let item_name = bound.item.render(bounds, storage)?;
    let invalid_function = || invalid_rust_binding(&item_name, root, locus);
    let resolved = resolve(bound, root, &range_facts, bounds, storage).map_err(|error| {
        if let Some(stop) = error.stop {
            return VerusGenerationError::Stopped(stop);
        }
        let refusal = match error.code {
            ResolveCode::SourceRead => VerusItemRefusal::SourceRead {
                path: root.to_owned(),
                cause: std::io::Error::new(std::io::ErrorKind::InvalidData, error.element),
            },
            ResolveCode::SourceTooLarge => VerusItemRefusal::SourceTooLarge {
                path: root.to_owned(),
                limit: MAX_GENERATED_SOURCE_BYTES,
            },
            _ => invalid_rust_binding(&error.element, root, locus),
        };
        VerusGenerationError::from(refusal)
    })?;
    if resolved.parameters.len() != usize::from(field.parameter.is_some())
        || !resolved.mutable_receiver
    {
        return Err(
            invalid_rust_binding(resolved.function.join("::").as_str(), root, locus).into(),
        );
    }
    let return_type = resolved.return_type.as_ref();
    let inhabitant = checked_inhabitant(root, &resolved, field, entry)?;

    let representation = &field.representation;
    let entry = lower::read_entry(&representation.rust_field);
    let exit = lower::read_exit(&representation.rust_field);
    let entry = rules.apply(Rule::EntryRange, membership(&entry, representation));
    let exit = rules.apply(Rule::ExitRange, membership(&exit, representation));
    let original_body = resolved.body_span.clone();
    let authored_requires = authored_precondition
        .map(|condition| format!("        {condition},\n"))
        .unwrap_or_default();
    let parameter_requires = field
        .parameter
        .as_ref()
        .map(|parameter| {
            format!(
        "        {}int <= ({} as ::vstd::prelude::int) && ({} as ::vstd::prelude::int) <= {}int,\n",
        parameter.lower, parameter.rust_name, parameter.rust_name, parameter.upper
    )
        })
        .unwrap_or_default();
    let specifications = format!(
        "\n        requires {entry},\n{parameter_requires}{authored_requires}        ensures {exit}, {condition},\n    "
    );
    let return_binding = return_type
        .map(|_| format!("({}: bool)", lower::RESULT))
        .unwrap_or_default();
    let file_name = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(&invalid_function)?;
    let (contents, generated_body, retained_artifact) = splice(
        &resolved.source,
        Edits {
            receiver: resolved.receiver_span.clone(),
            implementation: resolved.implementation_span.clone(),
            return_type: resolved.return_type_span.clone(),
            body: original_body.clone(),
            return_binding: &return_binding,
            specifications: &specifications,
            unit_parameter: field.parameter.is_some(),
        },
        retain_artifact.then_some((storage, file_name.len())),
    )
    .map_err(|failure| match failure {
        SpliceFailure::Invalid => invalid_function().into(),
        SpliceFailure::TooLarge => VerusItemRefusal::SourceTooLarge {
            path: root.to_owned(),
            limit: MAX_GENERATED_SOURCE_BYTES,
        }
        .into(),
        SpliceFailure::Stopped(stop) => VerusGenerationError::Stopped(stop),
    })?;
    Ok(Annotated {
        rust: Artifact::new(file_name, contents),
        function: resolved.function,
        source_sha256: Sha256::digest(resolved.source.as_bytes()).into(),
        source_body: original_body,
        generated_body,
        inhabitant,
        retained_artifact,
    })
}

#[implements("FR-059-AC-2", "FR-059-AC-3", "FR-059-AC-8", "FSpec-FR-350-AC-8")]
fn checked_inhabitant(
    root: &Path,
    resolved: &ResolvedFunction,
    field: &lower::Field<'_>,
    entry: crate::VerusEntryWitness,
) -> Result<ReceiverInhabitant, VerusItemRefusal> {
    let range = &field.representation;
    let field_name = &range.rust_field;
    let missing = || invalid_rust_binding(field_name, root, &range.locus);
    let unsupported = |reason| VerusItemRefusal::Postcondition {
        reason,
        locus: range.locus.clone(),
    };
    let resolved_field = resolved
        .fields
        .iter()
        .find(|candidate| candidate.rust_name == *field_name)
        .ok_or_else(missing)?;
    let bits = resolved_field.rust_width.ok_or_else(missing)?;
    if bits < 64 {
        let limit = 1_i64 << (bits - 1);
        if range.lower < -limit || range.upper >= limit {
            return Err(unsupported(Unsupported::InexactIntegerRepresentation));
        }
    }
    let parameter_in_range = match (&field.parameter, entry.parameter) {
        (Some(parameter), Some(value)) => (parameter.lower..=parameter.upper).contains(&value),
        (None, None) => true,
        _ => false,
    };
    if !resolved.single_field_receiver
        || !(range.lower..=range.upper).contains(&entry.receiver)
        || !parameter_in_range
    {
        return Err(unsupported(Unsupported::ReceiverInhabitant));
    }
    Ok(ReceiverInhabitant {
        initializer: format!(
            "{} {{ {field_name}: {}_i{bits} }}",
            resolved.receiver.join("::"),
            entry.receiver
        ),
        model_value: entry.receiver,
    })
}

fn membership(value: &str, domain: &lower::IntegerRepresentation) -> String {
    format!(
        "({}int <= {value} && {value} <= {}int)",
        domain.lower, domain.upper
    )
}

struct Edits<'a> {
    receiver: Range<usize>,
    implementation: Range<usize>,
    return_type: Option<Range<usize>>,
    body: Range<usize>,
    return_binding: &'a str,
    specifications: &'a str,
    unit_parameter: bool,
}

#[implements("FR-059-AC-1")]
enum SpliceFailure {
    Invalid,
    TooLarge,
    Stopped(Stop),
}

fn splice(
    source: &str,
    edits: Edits<'_>,
    retained: Option<(&StorageBudget, usize)>,
) -> Result<(String, Range<usize>, Option<StorageLease>), SpliceFailure> {
    let Edits {
        receiver,
        implementation,
        return_type,
        body,
        return_binding,
        specifications,
        unit_parameter,
    } = edits;
    let macro_start = "::vstd::prelude::verus! {\n";
    // Verus operators resolve through these traits. Anonymous imports leave
    // the original source's names available in the surrounding module.
    let implementation_start = if unit_parameter {
        "use ::vstd::prelude::{SpecAdd as _, SpecOrd as _, SpecSub as _};\n::vstd::prelude::verus! {\n"
    } else {
        "use ::vstd::prelude::{SpecAdd as _, SpecOrd as _};\n::vstd::prelude::verus! {\n"
    };
    let macro_end = "\n}";
    let mut patches = vec![
        (receiver.start..receiver.start, macro_start),
        (receiver.end..receiver.end, macro_end),
        (
            implementation.start..implementation.start,
            implementation_start,
        ),
        (implementation.end..implementation.end, macro_end),
        (body.start..body.start, specifications),
    ];
    if let Some(return_type) = return_type {
        patches.push((return_type, return_binding));
    }
    patches.sort_by_key(|(span, _)| span.start);
    let mut expected_bytes = 0_usize;
    let mut cursor = 0;
    for (span, replacement) in &patches {
        let unchanged = source
            .get(cursor..span.start)
            .ok_or(SpliceFailure::Invalid)?;
        source.get(span.clone()).ok_or(SpliceFailure::Invalid)?;
        expected_bytes = expected_bytes
            .checked_add(unchanged.len())
            .and_then(|bytes| bytes.checked_add(replacement.len()))
            .ok_or(SpliceFailure::TooLarge)?;
        cursor = span.end;
    }
    expected_bytes = expected_bytes
        .checked_add(source.len() - cursor)
        .ok_or(SpliceFailure::TooLarge)?;
    if expected_bytes > MAX_GENERATED_SOURCE_BYTES {
        return Err(SpliceFailure::TooLarge);
    }
    let retained_artifact = retained
        .map(|(storage, path_bytes)| {
            let bytes = expected_bytes
                .checked_add(path_bytes)
                .ok_or(SpliceFailure::TooLarge)?;
            storage
                .reserve(bytes as u64)
                .map_err(SpliceFailure::Stopped)
        })
        .transpose()?;
    let mut contents = String::new();
    contents.try_reserve_exact(expected_bytes).map_err(|_| {
        SpliceFailure::Stopped(Stop::Physical(PhysicalStop::Allocation {
            requested_bytes: expected_bytes,
        }))
    })?;
    let mut start = 0;
    let mut generated_body = None;
    for (span, replacement) in patches {
        contents.push_str(&source[start..span.start]);
        contents.push_str(replacement);
        if span.start == body.start {
            let offset = contents.len();
            generated_body = Some(offset..offset + body.len());
        }
        start = span.end;
    }
    contents.push_str(&source[start..]);
    let generated_body = generated_body.ok_or(SpliceFailure::Invalid)?;
    let original_body = source.get(body).ok_or(SpliceFailure::Invalid)?;
    if contents.get(generated_body.clone()) != Some(original_body) {
        return Err(SpliceFailure::Invalid);
    }
    Ok((contents, generated_body, retained_artifact))
}
