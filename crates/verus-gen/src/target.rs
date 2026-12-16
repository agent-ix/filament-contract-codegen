// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{
    fs::{self, File},
    io::{self, Read},
    ops::Range,
    path::Path,
};

use filament_checked::model::observation::Observation;
use filament_codegen_core::core::artifact::{Artifact, MAX_GENERATED_SOURCE_BYTES};
use fsl_foundation::source::provenance::SourceRegion;
use fsl_semantics::check::{FrameBinding, ObjectBinding};
use ix_trace_rs::implements;
use sha2::{Digest, Sha256};
use syn::{
    Field, Fields, ImplItem, ImplItemFn, Item, ItemImpl, ItemStruct, Type, spanned::Spanned,
};

use crate::{
    UnsupportedPostcondition as Unsupported, VerusItemRefusal, invalid_rust_binding,
    lower::{self, ReceiverInhabitant, Rule, Rules},
};

pub(super) struct Annotated {
    pub rust: Artifact,
    pub function: Vec<String>,
    pub source_sha256: [u8; 32],
    pub source_body: Range<usize>,
    pub generated_body: Range<usize>,
    pub inhabitant: ReceiverInhabitant,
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
    frame: &FrameBinding,
    object: &ObjectBinding,
    field: &lower::Field<'_>,
    condition: &str,
    authored_precondition: Option<&str>,
    locus: &SourceRegion,
    rules: &impl Rules,
) -> Result<Annotated, VerusItemRefusal> {
    let invalid_function = || invalid_rust_binding(frame.function.as_str(), root, locus);
    let invalid_type = || invalid_rust_binding(object.rust_type.as_str(), root, locus);
    let function = path_components(frame.function.as_str()).ok_or_else(invalid_function)?;
    let (method_name, receiver_path) = function.split_last().ok_or_else(invalid_function)?;
    if path_components(object.rust_type.as_str()).as_deref() != Some(receiver_path) {
        return Err(invalid_type());
    }
    if frame.parameters.len() != usize::from(field.parameter.is_some()) {
        return Err(invalid_function());
    }
    let (type_name, modules) = receiver_path.split_last().ok_or_else(invalid_type)?;
    let source = read_source(root)?;
    let tree = syn::parse_file(&source).map_err(|_| invalid_function())?;
    let items = module_items(&tree, modules).ok_or_else(invalid_function)?;
    let receiver = unique(items.iter().filter_map(|item| match item {
        Item::Struct(item) if item.ident == type_name => Some(item),
        _ => None,
    }))
    .ok_or_else(invalid_type)?;
    if !receiver.attrs.is_empty()
        || !receiver.generics.params.is_empty()
        || receiver.generics.where_clause.is_some()
        || shadows_primitive(items)
    {
        return Err(invalid_type());
    }

    let (implementation, method) =
        inherent_method(items, type_name, method_name).ok_or_else(invalid_function)?;
    let return_type = method_return_type(implementation, method, field.parameter.as_ref())
        .ok_or_else(invalid_function)?;
    let inhabitant = checked_inhabitant(root, receiver, receiver_path, field)?;

    let representation = &field.representation;
    let entry = lower::read(&representation.rust_field, Observation::Pre);
    let exit = lower::read(&representation.rust_field, Observation::Post);
    let entry = rules.apply(Rule::EntryRange, membership(&entry, representation));
    let exit = rules.apply(Rule::ExitRange, membership(&exit, representation));
    let original_body = method.block.span().byte_range();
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
    let (contents, generated_body) = splice(
        &source,
        Edits {
            receiver: receiver.span().byte_range(),
            implementation: implementation.span().byte_range(),
            return_type: return_type.map(|ty| ty.span().byte_range()),
            body: original_body.clone(),
            return_binding: &return_binding,
            specifications: &specifications,
            unit_parameter: field.parameter.is_some(),
        },
    )
    .ok_or_else(invalid_function)?;
    if contents.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(source_too_large(root));
    }
    let file_name = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(invalid_function)?;
    Ok(Annotated {
        rust: Artifact::new(file_name, contents),
        function,
        source_sha256: Sha256::digest(source.as_bytes()).into(),
        source_body: original_body,
        generated_body,
        inhabitant,
    })
}

fn read_source(root: &Path) -> Result<String, VerusItemRefusal> {
    let read_error = |cause| VerusItemRefusal::SourceRead {
        path: root.to_owned(),
        cause,
    };
    if !root.is_absolute() || !fs::metadata(root).map_err(read_error)?.is_file() {
        return Err(read_error(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected an absolute library source file",
        )));
    }
    let mut bytes = Vec::new();
    File::open(root)
        .map_err(read_error)?
        .take((MAX_GENERATED_SOURCE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(source_too_large(root));
    }
    String::from_utf8(bytes)
        .map_err(|error| read_error(io::Error::new(io::ErrorKind::InvalidData, error)))
}

fn source_too_large(root: &Path) -> VerusItemRefusal {
    VerusItemRefusal::SourceTooLarge {
        path: root.to_owned(),
        limit: MAX_GENERATED_SOURCE_BYTES,
    }
}

fn path_components(spelling: &str) -> Option<Vec<String>> {
    let path = syn::parse_str::<syn::Path>(spelling).ok()?;
    if path.leading_colon.is_some()
        || path
            .segments
            .iter()
            .any(|segment| !segment.arguments.is_empty())
    {
        return None;
    }
    let mut parts = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .peekable();
    if parts.peek().is_some_and(|name| name == "crate") {
        parts.next();
    }
    Some(parts.collect())
}

fn module_items<'a>(tree: &'a syn::File, modules: &[String]) -> Option<&'a [Item]> {
    let mut items = tree.items.as_slice();
    if tree
        .attrs
        .iter()
        .any(|attribute| attribute.path().is_ident("cfg") || attribute.path().is_ident("cfg_attr"))
    {
        return None;
    }
    for name in modules {
        let module = unique(items.iter().filter_map(|item| match item {
            Item::Mod(module) if module.ident == name => Some(module),
            _ => None,
        }))?;
        if !module.attrs.is_empty() {
            return None;
        }
        items = module.content.as_ref()?.1.as_slice();
    }
    Some(items)
}

fn unique<T>(mut candidates: impl Iterator<Item = T>) -> Option<T> {
    let selected = candidates.next()?;
    candidates.next().is_none().then_some(selected)
}

fn shadows_primitive(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
        // A macro invocation or import can introduce a type binding without a local
        // declaration bearing its name. This slice resolves plain local declarations.
        Item::Macro(_) | Item::Use(_) => true,
        Item::Type(item) => item.ident == "i64" || item.ident == "bool",
        Item::Struct(item) => item.ident == "i64" || item.ident == "bool",
        Item::Enum(item) => item.ident == "i64" || item.ident == "bool",
        Item::Union(item) => item.ident == "i64" || item.ident == "bool",
        _ => false,
    })
}

fn inherent_method<'a>(
    items: &'a [Item],
    type_name: &str,
    method_name: &str,
) -> Option<(&'a ItemImpl, &'a ImplItemFn)> {
    unique(items.iter().flat_map(|item| {
        let matching = match item {
            Item::Impl(implementation)
                if implementation.trait_.is_none()
                    && plain_type_path(&implementation.self_ty)
                        .is_some_and(|path| path.is_ident(type_name)) =>
            {
                Some(implementation)
            }
            _ => None,
        };
        matching.into_iter().flat_map(|implementation| {
            implementation
                .items
                .iter()
                .filter_map(move |item| match item {
                    ImplItem::Fn(method) if method.sig.ident == method_name => {
                        Some((implementation, method))
                    }
                    _ => None,
                })
        })
    }))
}

fn plain_type_path(ty: &Type) -> Option<&syn::Path> {
    match ty {
        Type::Path(path) if path.qself.is_none() => Some(&path.path),
        _ => None,
    }
}

fn method_return_type<'a>(
    implementation: &ItemImpl,
    method: &'a ImplItemFn,
    parameter: Option<&lower::IntegerParameter>,
) -> Option<Option<&'a Type>> {
    let sig = &method.sig;
    if !implementation.attrs.is_empty()
        || !implementation.generics.params.is_empty()
        || implementation.generics.where_clause.is_some()
        || !method.attrs.is_empty()
        || !sig.generics.params.is_empty()
        || sig.generics.where_clause.is_some()
        || sig.constness.is_some()
        || sig.asyncness.is_some()
        || sig.unsafety.is_some()
        || sig.abi.is_some()
        || sig.variadic.is_some()
        || sig.inputs.len() != if parameter.is_some() { 2 } else { 1 }
    {
        return None;
    }
    let receiver = sig.receiver()?;
    if receiver.reference.is_none()
        || receiver.mutability.is_none()
        || receiver.colon_token.is_some()
    {
        return None;
    }
    if let Some(parameter) = parameter {
        let mut inputs = sig.inputs.iter();
        let _ = inputs.next()?;
        let syn::FnArg::Typed(argument) = inputs.next()? else {
            return None;
        };
        let syn::Pat::Ident(pattern) = argument.pat.as_ref() else {
            return None;
        };
        if pattern.ident != parameter.rust_name
            || plain_type_path(&argument.ty)?.is_ident("i64") == false
        {
            return None;
        }
        return matches!(sig.output, syn::ReturnType::Default).then_some(None);
    }
    let syn::ReturnType::Type(_, ty) = &sig.output else {
        return None;
    };
    plain_type_path(ty)
        .filter(|path| path.is_ident("bool"))
        .map(|_| Some(ty.as_ref()))
}

#[implements("FR-059-AC-2", "FR-059-AC-3", "FSpec-FR-350-AC-8")]
fn checked_inhabitant(
    root: &Path,
    receiver: &ItemStruct,
    receiver_path: &[String],
    field: &lower::Field<'_>,
) -> Result<ReceiverInhabitant, VerusItemRefusal> {
    let range = &field.representation;
    let field_name = &range.rust_field;
    let missing = || invalid_rust_binding(field_name, root, &range.locus);
    let Fields::Named(fields) = &receiver.fields else {
        return Err(missing());
    };
    let concrete = unique(fields.named.iter().filter(|candidate| {
        candidate
            .ident
            .as_ref()
            .is_some_and(|name| name == field_name)
    }))
    .ok_or_else(missing)?;
    let unsupported = |reason| VerusItemRefusal::Postcondition {
        reason,
        locus: range.locus.clone(),
    };
    if !concrete.attrs.is_empty() {
        return Err(missing());
    }
    let bits = signed_width(concrete).ok_or_else(|| unsupported(Unsupported::RustStorage))?;
    let limit = 1_i128 << (bits.min(64) - 1);
    if i128::from(range.lower) < -limit || i128::from(range.upper) >= limit {
        return Err(unsupported(Unsupported::InexactIntegerRepresentation));
    }
    if bits != 64 {
        return Err(unsupported(Unsupported::RustStorage));
    }
    if fields.named.len() != 1 || !(range.lower..=range.upper).contains(&0) {
        return Err(unsupported(Unsupported::ReceiverInhabitant));
    }
    Ok(ReceiverInhabitant {
        initializer: format!("{} {{ {field_name}: 0_i64 }}", receiver_path.join("::")),
        model_value: 0,
    })
}

fn signed_width(field: &Field) -> Option<u32> {
    let name = plain_type_path(&field.ty)?.get_ident()?.to_string();
    match name.as_str() {
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        "i64" => Some(64),
        "i128" => Some(128),
        _ => None,
    }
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
fn splice(source: &str, edits: Edits<'_>) -> Option<(String, Range<usize>)> {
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
    let mut contents = String::with_capacity(source.len());
    let mut start = 0;
    let mut generated_body = None;
    for (span, replacement) in patches {
        contents.push_str(source.get(start..span.start)?);
        contents.push_str(replacement);
        if span.start == body.start {
            let offset = contents.len();
            generated_body = Some(offset..offset + body.len());
        }
        start = span.end;
    }
    contents.push_str(source.get(start..)?);
    let generated_body = generated_body?;
    (contents.get(generated_body.clone())? == source.get(body)?)
        .then_some((contents, generated_body))
}
