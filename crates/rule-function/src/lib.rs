// SPDX-License-Identifier: AGPL-3.0-or-later
#![forbid(unsafe_code)]

//! Resolves an admitted FSL rule binding to its concrete Rust function.

use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

use filament_codegen_core::core::artifact::MAX_GENERATED_SOURCE_BYTES;
use fsl_package::BoundItem;
use fsl_semantics::check::{AbstractionKey, CheckedBinding, RustReceiver};
use ix_trace_rs::implements;
use syn::{spanned::Spanned, Field, Fields, ImplItem, Item, ItemImpl, ItemStruct, Type};

/// Inclusive integer range from an admitted model declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IntegerRange {
    /// Inclusive lower bound.
    pub lower: i64,
    /// Inclusive upper bound.
    pub upper: i64,
}

/// Model range facts supplied by the checked-clause lowering path.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RangeFacts {
    /// Model ranges associated with the bound object's Rust fields.
    pub fields: BTreeMap<String, IntegerRange>,
    /// Model ranges associated with Rust parameters.
    pub parameters: BTreeMap<String, IntegerRange>,
    /// Every range assumption the selected backend will report.
    pub assumed: Vec<IntegerRange>,
}

/// A Rust field selected by the FSL object's binding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedField {
    /// FSL model field name.
    pub model_name: String,
    /// Bound Rust field name.
    pub rust_name: String,
    /// Signed Rust integer width, in bits.
    pub rust_width: u32,
    /// Checked model range, if this field participates in numeric lowering.
    pub model_range: Option<IntegerRange>,
}

/// A Rust parameter selected by the FSL frame binding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedParameter {
    /// FSL model parameter name.
    pub model_name: String,
    /// Bound Rust parameter name.
    pub rust_name: String,
    /// Rust type spelling.
    pub rust_type: String,
    /// Signed Rust integer width, in bits.
    pub rust_width: u32,
    /// Checked model range, if this parameter participates in numeric lowering.
    pub model_range: Option<IntegerRange>,
}

/// A Rust receiver and function selected by one FSL `BoundItem`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedFunction {
    /// Qualified function path from the FSL binding.
    pub function: Vec<String>,
    /// Qualified receiver type from the FSL object binding.
    pub receiver: Vec<String>,
    /// Bound fields in model-name order.
    pub fields: Vec<ResolvedField>,
    /// Bound operation parameters in model-name order.
    pub parameters: Vec<ResolvedParameter>,
    /// The concrete Rust return type, or `None` for unit.
    pub return_type: Option<String>,
    /// Range assumptions the checked lowering path supplied to this resolver.
    pub assumed_ranges: Vec<IntegerRange>,
    /// Original source contents, retained for source-preserving generation.
    pub source: String,
    /// Byte span of the selected receiver struct.
    pub receiver_span: std::ops::Range<usize>,
    /// Byte span of the selected inherent implementation.
    pub implementation_span: std::ops::Range<usize>,
    /// Byte span of the selected function body.
    pub body_span: std::ops::Range<usize>,
    /// Byte span of the return type, when present.
    pub return_type_span: Option<std::ops::Range<usize>>,
    /// Whether the method has a mutable self receiver.
    pub mutable_receiver: bool,
    /// Whether the receiver has only the one mapped field.
    pub single_field_receiver: bool,
}

/// Why a link from an FSL rule to Rust could not be resolved.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolveCode {
    /// The user crate source could not be read.
    SourceRead,
    /// The user crate source exceeded the bounded reader limit.
    SourceTooLarge,
    /// The selected item did not contain one unambiguous frame and object binding.
    MissingBinding,
    /// The Rust path or its lexical form was invalid.
    InvalidPath,
    /// The bound receiver type did not resolve uniquely.
    InvalidReceiver,
    /// The bound function did not resolve uniquely.
    InvalidFunction,
    /// A bound field did not resolve to a supported signed integer field.
    InvalidField,
}

/// A failed FSL-to-Rust target resolution.
#[derive(Debug, thiserror::Error)]
#[error("cannot resolve FSL rule link ({code:?}): {element}")]
pub struct ResolveError {
    /// Stable machine-readable failure category.
    pub code: ResolveCode,
    /// Element name that failed resolution.
    pub element: String,
}

/// Resolve the checked rule's Rust link and attach model ranges from checked lowering.
///
/// `user_crate` is the absolute path of the crate root source file. This function consumes
/// the FSL `BoundItem` export as the sole source of link spellings.
#[implements("FR-059-AC-2", "FR-059-AC-3", "FSpec-FR-350-AC-8")]
pub fn resolve(
    bound: &BoundItem,
    user_crate: &Path,
    ranges: &RangeFacts,
) -> Result<ResolvedFunction, ResolveError> {
    let fail = |code, element: &str| ResolveError {
        code,
        element: element.to_owned(),
    };
    if !user_crate.is_absolute() {
        return Err(fail(
            ResolveCode::SourceRead,
            user_crate.display().to_string().as_str(),
        ));
    }
    let source = read_source(user_crate)
        .map_err(|code| fail(code, user_crate.display().to_string().as_str()))?;
    let tree = syn::parse_file(&source).map_err(|_| {
        fail(
            ResolveCode::InvalidFunction,
            bound.item.to_string().as_str(),
        )
    })?;
    let frames: Vec<_> = bound
        .bindings
        .iter()
        .filter_map(|(key, value)| match (key, value) {
            (AbstractionKey::Frame(_), CheckedBinding::Frame(frame)) => Some(frame.binding()),
            _ => None,
        })
        .collect();
    let objects: Vec<_> = bound
        .bindings
        .iter()
        .filter_map(|(key, value)| match (key, value) {
            (AbstractionKey::Object(_), CheckedBinding::Object(object)) => Some(object),
            _ => None,
        })
        .collect();
    let [frame] = frames.as_slice() else {
        return Err(fail(ResolveCode::MissingBinding, "operation frame"));
    };
    let [object] = objects.as_slice() else {
        return Err(fail(ResolveCode::MissingBinding, "object type"));
    };
    if frame.receiver != RustReceiver::SelfValue {
        return Err(fail(ResolveCode::InvalidFunction, frame.function.as_str()));
    }
    let function = path_components(frame.function.as_str())
        .ok_or_else(|| fail(ResolveCode::InvalidPath, frame.function.as_str()))?;
    let (method_name, receiver) = function
        .split_last()
        .ok_or_else(|| fail(ResolveCode::InvalidPath, frame.function.as_str()))?;
    let receiver_path = path_components(object.rust_type.as_str())
        .ok_or_else(|| fail(ResolveCode::InvalidPath, object.rust_type.as_str()))?;
    if receiver != receiver_path.as_slice() {
        return Err(fail(
            ResolveCode::InvalidReceiver,
            object.rust_type.as_str(),
        ));
    }
    let (type_name, modules) = receiver_path
        .split_last()
        .ok_or_else(|| fail(ResolveCode::InvalidReceiver, object.rust_type.as_str()))?;
    let items = module_items(&tree, modules)
        .ok_or_else(|| fail(ResolveCode::InvalidReceiver, object.rust_type.as_str()))?;
    let receiver_struct = unique(items.iter().filter_map(|item| match item {
        Item::Struct(item) if item.ident == type_name => Some(item),
        _ => None,
    }))
    .ok_or_else(|| fail(ResolveCode::InvalidReceiver, object.rust_type.as_str()))?;
    if !receiver_struct.attrs.is_empty()
        || !receiver_struct.generics.params.is_empty()
        || receiver_struct.generics.where_clause.is_some()
        || shadows_primitive(items)
    {
        return Err(fail(
            ResolveCode::InvalidReceiver,
            object.rust_type.as_str(),
        ));
    }
    let (implementation, method) = inherent_method(items, type_name, method_name)
        .ok_or_else(|| fail(ResolveCode::InvalidFunction, frame.function.as_str()))?;
    let signature = &method.sig;
    let Some(receiver_arg) = signature.receiver() else {
        return Err(fail(ResolveCode::InvalidFunction, frame.function.as_str()));
    };
    if receiver_arg.reference.is_none()
        || receiver_arg.mutability.is_none()
        || receiver_arg.colon_token.is_some()
        || !signature.generics.params.is_empty()
        || signature.generics.where_clause.is_some()
        || !implementation.attrs.is_empty()
        || !implementation.generics.params.is_empty()
        || implementation.generics.where_clause.is_some()
        || !method.attrs.is_empty()
        || signature.constness.is_some()
        || signature.asyncness.is_some()
        || signature.unsafety.is_some()
        || signature.abi.is_some()
        || signature.variadic.is_some()
    {
        return Err(fail(ResolveCode::InvalidFunction, frame.function.as_str()));
    }
    let return_ty = match &signature.output {
        syn::ReturnType::Default => None,
        syn::ReturnType::Type(_, ty) => Some(ty.as_ref()),
    };
    let return_type = return_ty.map(TypeSpelling::to_token_stream_string);
    let mut fields = Vec::new();
    for (model_name, rust_field) in &object.fields {
        let rust_name = rust_field.as_str();
        let field = named_field(receiver_struct, rust_name)
            .ok_or_else(|| fail(ResolveCode::InvalidField, rust_name))?;
        if !field.attrs.is_empty() {
            return Err(fail(ResolveCode::InvalidField, rust_name));
        }
        let rust_width =
            signed_width(field).ok_or_else(|| fail(ResolveCode::InvalidField, rust_name))?;
        fields.push(ResolvedField {
            model_name: model_name.as_str().to_owned(),
            rust_name: rust_name.to_owned(),
            rust_width,
            model_range: ranges.fields.get(model_name.as_str()).copied(),
        });
    }
    let single_field_receiver =
        matches!(&receiver_struct.fields, Fields::Named(fields) if fields.named.len() == 1);
    let parameters = frame.parameters.iter().map(|(name, rust_name)| {
        let spelling = rust_name.as_str();
        let argument = signature.inputs.iter().filter_map(|arg| match arg {
            syn::FnArg::Typed(argument) if matches!(argument.pat.as_ref(), syn::Pat::Ident(pat) if pat.ident == spelling) => Some(argument),
            _ => None,
        }).next().ok_or_else(|| fail(ResolveCode::InvalidFunction, spelling))?;
        Ok(ResolvedParameter {
            model_name: name.as_str().to_owned(),
            rust_name: spelling.to_owned(),
            rust_type: argument.ty.to_token_stream_string(),
            rust_width: signed_width_type(&argument.ty)
                .ok_or_else(|| fail(ResolveCode::InvalidFunction, spelling))?,
            model_range: ranges.parameters.get(name.as_str()).copied(),
        })
    }).collect::<Result<Vec<_>, ResolveError>>()?;
    let expected_args = 1 + parameters.len();
    if signature.inputs.len() != expected_args {
        return Err(fail(ResolveCode::InvalidFunction, frame.function.as_str()));
    }
    if signature.inputs.iter().any(|argument| match argument {
        syn::FnArg::Typed(argument) => !argument.attrs.is_empty(),
        syn::FnArg::Receiver(argument) => !argument.attrs.is_empty(),
    }) {
        return Err(fail(ResolveCode::InvalidFunction, frame.function.as_str()));
    }
    let plain_return =
        return_ty.is_none_or(|ty| plain_type_path(ty).is_some_and(|path| path.is_ident("bool")));
    if !plain_return || parameters.is_empty() != return_type.is_some() {
        return Err(fail(ResolveCode::InvalidFunction, frame.function.as_str()));
    }
    Ok(ResolvedFunction {
        function,
        receiver: receiver_path,
        fields,
        parameters,
        return_type,
        assumed_ranges: ranges.assumed.clone(),
        source,
        receiver_span: receiver_struct.span().byte_range(),
        implementation_span: implementation.span().byte_range(),
        body_span: method.block.span().byte_range(),
        return_type_span: return_ty.map(|ty| ty.span().byte_range()),
        mutable_receiver: receiver_arg.mutability.is_some(),
        single_field_receiver,
    })
}

fn read_source(path: &Path) -> Result<String, ResolveCode> {
    if !path.is_absolute() {
        return Err(ResolveCode::SourceRead);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| ResolveCode::SourceRead)?
        .take((MAX_GENERATED_SOURCE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| ResolveCode::SourceRead)?;
    if bytes.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(ResolveCode::SourceTooLarge);
    }
    String::from_utf8(bytes).map_err(|_| ResolveCode::SourceRead)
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
        .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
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

fn unique<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

fn shadows_primitive(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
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
) -> Option<(&'a ItemImpl, &'a syn::ImplItemFn)> {
    unique(
        items
            .iter()
            .filter_map(|item| match item {
                Item::Impl(implementation)
                    if implementation.trait_.is_none()
                        && plain_type_path(&implementation.self_ty)
                            .is_some_and(|path| path.is_ident(type_name)) =>
                {
                    Some(implementation)
                }
                _ => None,
            })
            .flat_map(|implementation| {
                implementation
                    .items
                    .iter()
                    .filter_map(move |item| match item {
                        ImplItem::Fn(method) if method.sig.ident == method_name => {
                            Some((implementation, method))
                        }
                        _ => None,
                    })
            }),
    )
}

fn plain_type_path(ty: &Type) -> Option<&syn::Path> {
    match ty {
        Type::Path(path) if path.qself.is_none() => Some(&path.path),
        _ => None,
    }
}

fn named_field<'a>(receiver: &'a ItemStruct, name: &str) -> Option<&'a Field> {
    let Fields::Named(fields) = &receiver.fields else {
        return None;
    };
    unique(
        fields
            .named
            .iter()
            .filter(|field| field.ident.as_ref().is_some_and(|ident| ident == name)),
    )
}

fn signed_width(field: &Field) -> Option<u32> {
    signed_width_type(&field.ty)
}

fn signed_width_type(ty: &Type) -> Option<u32> {
    let name = plain_type_path(ty)?.get_ident()?.to_string();
    match name.as_str() {
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        "i64" => Some(64),
        "i128" => Some(128),
        _ => None,
    }
}

trait TypeSpelling {
    fn to_token_stream_string(&self) -> String;
}
impl TypeSpelling for Type {
    fn to_token_stream_string(&self) -> String {
        quote::ToTokens::to_token_stream(self).to_string()
    }
}
