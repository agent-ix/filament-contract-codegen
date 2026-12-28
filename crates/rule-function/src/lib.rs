// SPDX-License-Identifier: AGPL-3.0-or-later
#![forbid(unsafe_code)]

//! Resolves an admitted FSL rule binding to its concrete Rust function.

mod source;
mod value_layout;

pub use value_layout::{record_layout, union_layout, ValueLayoutError, VariantLayout};

use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

use filament_codegen_core::core::artifact::MAX_GENERATED_SOURCE_BYTES;
use fsl_package::BoundItem;
use fsl_semantics::check::{
    AbstractionKey, BindingValueViews, CheckedBinding, FrameBinding, ObjectBinding, RustReceiver,
};
use ix_trace_rs::implements;
use syn::{spanned::Spanned, Field, Fields, ImplItem, Item, ItemImpl, ItemStruct, Type};

use source::{can_shadow_type, linked_attributes, require_public, LibrarySource};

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
    /// Whether the caller validates a checked nominal enum layout for this linked clause.
    pub nominal_union_abi: bool,
}

/// A Rust field selected by the FSL object's binding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedField {
    /// FSL model field name.
    pub model_name: String,
    /// Bound Rust field name.
    pub rust_name: String,
    /// Rust type spelling.
    pub rust_type: String,
    /// Signed Rust integer width, in bits, for integer fields.
    pub rust_width: Option<u32>,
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
    /// Signed Rust integer width, in bits, for integer parameters.
    pub rust_width: Option<u32>,
    /// Zero-based argument position after the receiver in the Rust declaration.
    pub rust_position: usize,
    /// Checked model range, if this parameter participates in numeric lowering.
    pub model_range: Option<IntegerRange>,
    /// A finite local struct represented by the parameter's linked Rust ABI.
    pub aggregate: Option<ResolvedAggregate>,
    /// A local nominal enum passed by value.
    pub union: Option<ResolvedUnion>,
}

/// A local public enum with unit or primitive tuple variants.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedUnion {
    /// The absolute crate-relative type path.
    pub path: Vec<String>,
    /// Complete variant names and their tuple component types.
    pub variants: BTreeMap<String, Vec<String>>,
    /// Model tags with an explicit checked outcome selection.
    pub outcomes: Option<BTreeMap<String, String>>,
}

/// How the operation receives a finite linked struct.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AggregatePassing {
    /// The operation owns the argument value.
    Value,
    /// The operation holds a shared borrow for the call.
    Shared,
    /// The operation can change the borrowed argument.
    Mutable,
}

/// A finite linked Rust struct made up of public primitive fields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedAggregate {
    /// The absolute crate-relative type path.
    pub path: Vec<String>,
    /// Whether the linked Rust ABI borrows the value.
    pub passing: AggregatePassing,
    /// The complete Rust field list in declaration order.
    pub fields: Vec<ResolvedField>,
}

/// A Rust receiver and function selected by one FSL `BoundItem`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedFunction {
    /// Name of the declared operation in the FSL frame binding.
    pub model_operation: String,
    /// The FSL node of the object that declares the linked operation.
    pub declaring_object: filament_exact::NodeKey,
    /// The FSL node of the object bound to the Rust receiver.
    pub receiver_object: filament_exact::NodeKey,
    /// Qualified function path from the FSL binding.
    pub function: Vec<String>,
    /// Qualified receiver type from the FSL object binding.
    pub receiver: Vec<String>,
    /// Bound fields in model-name order.
    pub fields: Vec<ResolvedField>,
    /// Bound operation parameters in model-name order.
    pub parameters: Vec<ResolvedParameter>,
    /// The checked recursive value meanings attached to the selected object and frame.
    ///
    /// These views remain tied to the admitted binding while downstream proof lowering
    /// constructs or observes the corresponding Rust values.
    pub value_views: BindingValueViews,
    /// The concrete Rust return type, or `None` for unit.
    pub return_type: Option<String>,
    /// The finite linked return struct, when the method returns one.
    pub return_aggregate: Option<ResolvedAggregate>,
    /// A local nominal enum returned by value.
    pub return_union: Option<ResolvedUnion>,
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
    /// Number of named fields in the receiver declaration.
    pub receiver_field_count: usize,
}

/// The bound operation identity and Rust ABI independent of source locations.
#[derive(Debug, Eq, PartialEq)]
pub struct ResolvedFunctionAbi<'a> {
    model_operation: &'a str,
    declaring_object: &'a filament_exact::NodeKey,
    receiver_object: &'a filament_exact::NodeKey,
    function: &'a [String],
    receiver: &'a [String],
    fields: &'a [ResolvedField],
    parameters: &'a [ResolvedParameter],
    value_views: &'a BindingValueViews,
    return_type: Option<&'a str>,
    return_aggregate: Option<&'a ResolvedAggregate>,
    return_union: Option<&'a ResolvedUnion>,
    assumed_ranges: &'a [IntegerRange],
    mutable_receiver: bool,
    single_field_receiver: bool,
    receiver_field_count: usize,
}

impl ResolvedFunction {
    /// Project the checked binding and Rust ABI for authored and expanded resolution.
    #[implements("FR-059-AC-14")]
    pub fn abi(&self) -> ResolvedFunctionAbi<'_> {
        let Self {
            model_operation,
            declaring_object,
            receiver_object,
            function,
            receiver,
            fields,
            parameters,
            value_views,
            return_type,
            return_aggregate,
            return_union,
            assumed_ranges,
            source: _,
            receiver_span: _,
            implementation_span: _,
            body_span: _,
            return_type_span: _,
            mutable_receiver,
            single_field_receiver,
            receiver_field_count,
        } = self;
        ResolvedFunctionAbi {
            model_operation,
            declaring_object,
            receiver_object,
            function,
            receiver,
            fields,
            parameters,
            value_views,
            return_type: return_type.as_deref(),
            return_aggregate: return_aggregate.as_ref(),
            return_union: return_union.as_ref(),
            assumed_ranges,
            mutable_receiver: *mutable_receiver,
            single_field_receiver: *single_field_receiver,
            receiver_field_count: *receiver_field_count,
        }
    }
}

/// Why a link from an FSL rule to Rust could not be resolved.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolveCode {
    /// Caller-owned execution bounds stopped checked model-key construction.
    Stopped,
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
    /// The ABI cannot carry the named model parameter.
    UnsupportedParameterAbi,
    /// The ABI cannot carry the operation's result.
    UnsupportedResultAbi,
    /// The selected source call uses generic arguments not supported by this resolver.
    UnsupportedGenericInstantiation,
    /// An adapter cannot preserve the selected model meaning on this proof path.
    UnpreservedModelMeaning(BindingEvidence),
    /// A bound field did not resolve to a supported signed integer field.
    InvalidField,
    /// The link does not belong to the requested clause or operation.
    WrongSelection,
    /// The model domain cannot be represented by the Rust type.
    InvalidDomain,
    /// A linked out-of-line module has neither conventional source file.
    MissingModuleFile,
    /// A linked out-of-line module has both conventional source files.
    AmbiguousModuleFile,
    /// A linked declaration has an unsupported path override.
    PathAttribute,
    /// A linked declaration depends on configuration.
    ConditionalDeclaration,
    /// A linked source resolves outside the user crate.
    SourceOutsideCrate,
    /// A linked name resolves through a public re-export.
    Reexport,
    /// The receiver's source module does not define the linked method.
    MethodOutsideTypeFile,
    /// An element of the linked path is inaccessible to the staged proof crate.
    Inaccessible,
    /// One proof names implementation code in different user crates.
    DifferentUserCrate,
    /// The Verus source-preserving target requires all linked modules to be inline.
    OutOfLineVerusModule,
}

/// The required preparation evidence or ABI projection that is unavailable.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingEvidence {
    /// Validation of the constructor's exact implementation and total construction.
    Constructor,
    /// A checked ghost correspondence for the selected getter.
    GetterCorrespondence,
    /// Authenticated forward and inverse conversion receipts.
    ConversionRoundTrip,
    /// The compiler-resolved receiver and method instantiation.
    TypeInstantiation,
    /// Preservation of the selected writes, including on error returns.
    EffectObservation,
    /// An authenticated controlled poll, wake and cancel observation.
    ControlledExecutor,
    /// An exhaustive constructor and payload match for the selected union return.
    OutcomeLayout,
}

/// A failed FSL-to-Rust target resolution.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("cannot resolve FSL rule link ({code:?}): {element}")]
pub struct ResolveError {
    /// Stable machine-readable failure category.
    pub code: ResolveCode,
    /// Element name that failed resolution.
    pub element: String,
    /// The owner-issued stop, when bounded checked-key construction stopped.
    pub stop: Option<filament_exact::Stop>,
}

/// Resolve the checked rule's Rust link and attach model ranges from checked lowering.
///
/// The input names the Verus library root source file.
/// The FSL `BoundItem` supplies the link spellings.
#[implements("FR-059-AC-2", "FR-059-AC-3", "FSpec-FR-350-AC-8")]
pub fn resolve(
    bound: &BoundItem,
    user_crate: &Path,
    ranges: &RangeFacts,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<ResolvedFunction, ResolveError> {
    let library = LibrarySource::from_verus(user_crate)?;
    resolve_source(
        bound,
        |modules| library.select(modules, true),
        ranges,
        true,
        false,
        bounds,
        storage,
    )
    .map(|selection| selection.function)
}

/// Resolve the authored implementation that a staged Kani proof calls through its library dependency.
pub fn resolve_in_crate(
    bound: &BoundItem,
    user_crate: &Path,
    ranges: &RangeFacts,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<ResolvedFunction, ResolveError> {
    let library = LibrarySource::from_crate(user_crate)?;
    resolve_source(
        bound,
        |modules| library.select(modules, false),
        ranges,
        false,
        false,
        bounds,
        storage,
    )
    .map(|selection| selection.function)
}

/// Resolve the authored ABI from the compiler-expanded library text.
///
/// A caller establishing proof authority must pair the result with the compiler
/// item identity and retained compilation evidence.
#[implements("FR-059-AC-12", "FSpec-FR-451-AC-1")]
pub fn resolve_expanded(
    bound: &BoundItem,
    expanded: &str,
    ranges: &RangeFacts,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<ResolvedFunction, ResolveError> {
    resolve_source(
        bound,
        |modules| source::select_expanded(expanded, modules),
        ranges,
        false,
        false,
        bounds,
        storage,
    )
    .map(|selection| selection.function)
}

/// One preservation target and the optional Rust Result ABI around its model result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedPreservationFunction {
    /// The ordinary resolved link. Its return type describes the success value.
    pub function: ResolvedFunction,
    /// Authored error payload type when the operation returns a Rust Result.
    pub error_type: Option<String>,
}

/// Resolve a preservation target, which can return a `Result` around the model result.
pub fn resolve_in_crate_for_preservation(
    bound: &BoundItem,
    user_crate: &Path,
    ranges: &RangeFacts,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<ResolvedPreservationFunction, ResolveError> {
    let library = LibrarySource::from_crate(user_crate)?;
    resolve_source(
        bound,
        |modules| library.select(modules, false),
        ranges,
        false,
        true,
        bounds,
        storage,
    )
}

#[implements("FSpec-FR-451-AC-1")]
fn resolve_source(
    bound: &BoundItem,
    select: impl FnOnce(&[String]) -> Result<source::SelectedModule, ResolveError>,
    ranges: &RangeFacts,
    verus_profile: bool,
    allow_fallible: bool,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<ResolvedPreservationFunction, ResolveError> {
    let fail = |code, element: &str| source::error(code, element);
    let frames: Vec<_> = bound
        .bindings
        .iter()
        .filter_map(|(key, value)| match (key, value) {
            (AbstractionKey::Frame(key), CheckedBinding::Frame(frame)) => {
                Some((key, frame.binding()))
            }
            _ => None,
        })
        .collect();
    let objects: Vec<_> = bound
        .bindings
        .iter()
        .filter_map(|(key, value)| match (key, value) {
            (AbstractionKey::Object(key), CheckedBinding::Object(object)) => Some((key, object)),
            _ => None,
        })
        .collect();
    let [(operation, frame)] = frames.as_slice() else {
        return Err(fail(
            ResolveCode::MissingBinding,
            &format!("operation frame for {:?}", bound.item),
        ));
    };
    let [(object_key, object)] = objects.as_slice() else {
        return Err(fail(
            ResolveCode::MissingBinding,
            &format!("object type for {:?}", bound.item),
        ));
    };
    require_binding_evidence(object, frame)?;
    let object_views = binding_value_views(
        bound,
        &AbstractionKey::Object((*object_key).clone()),
        object.rust_type.as_str(),
    )?;
    let frame_views = binding_value_views(
        bound,
        &AbstractionKey::Frame((*operation).clone()),
        frame.function.as_str(),
    )?;
    if !keys_are_subset(object_views.fields.keys(), object.fields.keys())
        || !keys_are_subset(frame_views.parameters.keys(), frame.parameters.keys())
        || !object_views.parameters.is_empty()
        || object_views.result.is_some()
        || !frame_views.fields.is_empty()
    {
        return Err(fail(ResolveCode::InvalidDomain, frame.function.as_str()));
    }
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
    let selected = select(modules)?;
    let items = selected.items.as_slice();
    let mut receiver_struct = None;
    for item in items.iter().filter_map(|item| match item {
        Item::Struct(item) if item.ident == type_name => Some(item),
        _ => None,
    }) {
        linked_attributes(&item.attrs, object.rust_type.as_str())?;
        if receiver_struct.replace(item).is_some() {
            return Err(fail(
                ResolveCode::InvalidReceiver,
                object.rust_type.as_str(),
            ));
        }
    }
    let receiver_struct = receiver_struct
        .ok_or_else(|| source::unresolved(items, type_name, object.rust_type.as_str()))?;
    if !verus_profile {
        require_public(&receiver_struct.vis, object.rust_type.as_str())?;
    }
    if receiver_struct.attrs.iter().any(|attr| {
        verus_profile || !(attr.path().is_ident("derive") || attr.path().is_ident("doc"))
    }) || !receiver_struct.generics.params.is_empty()
        || receiver_struct.generics.where_clause.is_some()
    {
        return Err(fail(
            ResolveCode::InvalidReceiver,
            object.rust_type.as_str(),
        ));
    }
    let (implementation, method) =
        inherent_method(items, &receiver_path, method_name, frame.function.as_str())?;
    if !verus_profile {
        require_public(&method.vis, frame.function.as_str())?;
    }
    let signature = &method.sig;
    if signature.asyncness.is_some() {
        return Err(fail(
            ResolveCode::UnpreservedModelMeaning(BindingEvidence::ControlledExecutor),
            frame.function.as_str(),
        ));
    }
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
    let mut return_aggregate = None;
    let mut return_union = None;
    let result = return_ty
        .filter(|_| allow_fallible)
        .and_then(|ty| result_payloads(ty, items));
    let success_ty = result.map(|(success, _)| success);
    let error_type = result.map(|(_, error)| error.to_token_stream_string());
    let return_type = match success_ty.or(return_ty) {
        None => None,
        Some(Type::Tuple(unit)) if !verus_profile && unit.elems.is_empty() => None,
        Some(ty) if verus_profile => {
            if !plain_type_path(ty)
                .and_then(syn::Path::get_ident)
                .is_some_and(|name| name == "bool" && !can_shadow_type(items, name))
            {
                return Err(fail(ResolveCode::InvalidFunction, frame.function.as_str()));
            }
            Some(ty.to_token_stream_string())
        }
        Some(ty) => {
            if let Some(union) = ranges
                .nominal_union_abi
                .then(|| enum_abi(ty, items, modules))
                .flatten()
            {
                let spelling = ty.to_token_stream_string();
                return_union = Some(union);
                Some(spelling)
            } else {
                let (spelling, _, aggregate) =
                    method_abi(ty, false, items, modules).ok_or_else(|| {
                        let code = if frame.adapters.outcomes.is_some() {
                            ResolveCode::UnpreservedModelMeaning(BindingEvidence::OutcomeLayout)
                        } else {
                            ResolveCode::UnsupportedResultAbi
                        };
                        fail(code, frame.function.as_str())
                    })?;
                if aggregate
                    .as_ref()
                    .is_some_and(|shape| shape.passing != AggregatePassing::Value)
                {
                    return Err(fail(
                        ResolveCode::UnsupportedResultAbi,
                        frame.function.as_str(),
                    ));
                }
                return_aggregate = aggregate;
                Some(spelling)
            }
        }
    };
    if let Some(outcomes) = &frame.adapters.outcomes {
        let refusal = || {
            fail(
                ResolveCode::UnpreservedModelMeaning(BindingEvidence::OutcomeLayout),
                "result",
            )
        };
        let union = return_union
            .as_mut()
            .filter(|_| error_type.is_none())
            .ok_or_else(refusal)?;
        let view = frame_views
            .result
            .as_ref()
            .filter(|view| !view.members.is_empty())
            .ok_or_else(refusal)?;
        let mut selected = BTreeMap::new();
        for (path, tag) in outcomes {
            let (variant, parent) = path.split_last().ok_or_else(refusal)?;
            if (!parent.is_empty() && parent != union.path)
                || !union.variants.contains_key(variant)
                || selected
                    .insert(tag.as_str().to_owned(), variant.clone())
                    .is_some()
            {
                return Err(fail(
                    ResolveCode::UnpreservedModelMeaning(BindingEvidence::OutcomeLayout),
                    tag.as_str(),
                ));
            }
        }
        union.outcomes = Some(selected);
        union_layout(union, Some(view)).map_err(|failure| {
            fail(
                ResolveCode::UnpreservedModelMeaning(BindingEvidence::OutcomeLayout),
                &failure.member,
            )
        })?;
    }
    let mut fields = Vec::new();
    for (model_name, rust_field) in &object.fields {
        let rust_name = rust_field.as_str();
        let field = named_field(receiver_struct, rust_name)
            .ok_or_else(|| fail(ResolveCode::InvalidField, rust_name))?;
        linked_attributes(&field.attrs, rust_name)?;
        if !verus_profile {
            require_public(&field.vis, rust_name)?;
        }
        if field
            .attrs
            .iter()
            .any(|attribute| verus_profile || !attribute.path().is_ident("doc"))
        {
            return Err(fail(ResolveCode::InvalidField, rust_name));
        }
        let (rust_type, rust_width) = abi_type(&field.ty, verus_profile, items)
            .ok_or_else(|| fail(ResolveCode::InvalidField, rust_name))?;
        fields.push(ResolvedField {
            model_name: model_name.as_str().to_owned(),
            rust_name: rust_name.to_owned(),
            rust_type,
            rust_width,
            model_range: ranges.fields.get(model_name.as_str()).copied(),
        });
    }
    let receiver_field_count = receiver_struct.fields.len();
    let single_field_receiver = receiver_field_count == 1;
    let parameters = frame.parameters.iter().map(|(name, rust_name)| {
        let spelling = rust_name.as_str();
        let (rust_position, argument) = signature.inputs.iter().skip(1).enumerate().find_map(|(index, arg)| match arg {
            syn::FnArg::Typed(argument) if matches!(argument.pat.as_ref(), syn::Pat::Ident(pat) if pat.ident == spelling) => Some((index, argument)),
            _ => None,
        }).ok_or_else(|| fail(ResolveCode::InvalidFunction, spelling))?;
        let union = (!verus_profile && ranges.nominal_union_abi)
            .then(|| enum_abi(&argument.ty, items, modules)).flatten();
        let (rust_type, rust_width, aggregate) = union.as_ref()
            .map(|_| (argument.ty.to_token_stream_string(), None, None))
            .or_else(|| parameter_abi(&argument.ty, verus_profile, items, modules))
            .ok_or_else(|| if verus_profile {
                fail(ResolveCode::InvalidFunction, spelling)
            } else {
                fail(ResolveCode::UnsupportedParameterAbi, name.as_str())
            })?;
        Ok(ResolvedParameter {
            model_name: name.as_str().to_owned(),
            rust_name: spelling.to_owned(),
            rust_type,
            rust_width,
            rust_position,
            model_range: ranges.parameters.get(name.as_str()).copied(),
            aggregate,
            union,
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
    if verus_profile && parameters.is_empty() != return_type.is_some() {
        return Err(fail(ResolveCode::InvalidFunction, frame.function.as_str()));
    }
    let value_views = BindingValueViews {
        fields: object_views.fields.clone(),
        parameters: frame_views.parameters.clone(),
        result: frame_views.result.clone(),
    };
    let function = ResolvedFunction {
        model_operation: operation.operation.as_str().to_owned(),
        declaring_object: fsl_semantics::model::key::object_type_node_key(
            &operation.declaring,
            bounds,
            storage,
        )
        .map_err(|stop| ResolveError {
            code: ResolveCode::Stopped,
            element: operation.declaring.node.as_str().to_owned(),
            stop: Some(stop),
        })?,
        receiver_object: fsl_semantics::model::key::object_type_node_key(
            object_key, bounds, storage,
        )
        .map_err(|stop| ResolveError {
            code: ResolveCode::Stopped,
            element: object_key.node.as_str().to_owned(),
            stop: Some(stop),
        })?,
        function,
        receiver: receiver_path,
        fields,
        parameters,
        value_views,
        return_type,
        return_aggregate,
        return_union,
        assumed_ranges: ranges.assumed.clone(),
        source: selected.source,
        receiver_span: receiver_struct.span().byte_range(),
        implementation_span: implementation.span().byte_range(),
        body_span: method.block.span().byte_range(),
        return_type_span: return_ty.map(|ty| ty.span().byte_range()),
        mutable_receiver: receiver_arg.mutability.is_some(),
        single_field_receiver,
        receiver_field_count,
    };
    Ok(ResolvedPreservationFunction {
        function,
        error_type,
    })
}

#[implements("FSpec-FR-450-AC-13", "FSpec-FR-450-AC-14")]
fn require_binding_evidence(
    object: &ObjectBinding,
    frame: &FrameBinding,
) -> Result<(), ResolveError> {
    let refuse = |kind, element: &str| {
        Err(source::error(
            ResolveCode::UnpreservedModelMeaning(kind),
            element,
        ))
    };
    if let Some((field, _)) = object.adapters.getters.first_key_value() {
        return refuse(BindingEvidence::GetterCorrespondence, field.as_str());
    }
    if let Some((field, _)) = object.adapters.conversions.first_key_value() {
        return refuse(BindingEvidence::ConversionRoundTrip, field.as_str());
    }
    if let Some((constructor, _)) = &object.adapters.constructor {
        return refuse(BindingEvidence::Constructor, constructor.as_str());
    }
    if frame.adapters.type_arguments.is_some() {
        return refuse(BindingEvidence::TypeInstantiation, frame.function.as_str());
    }
    if let Some(effects) = &frame.adapters.effects {
        let element = effects
            .first()
            .map_or(frame.function.as_str(), |effect| effect.as_str());
        return refuse(BindingEvidence::EffectObservation, element);
    }
    if let Some(executor) = &frame.adapters.executor {
        return refuse(BindingEvidence::ControlledExecutor, executor.as_str());
    }
    Ok(())
}

#[cfg(test)]
mod binding_evidence_tests {
    use super::*;
    use fsl_semantics::check::{FrameBindingAdapters, ObjectBindingAdapters, RustPath};
    use ix_trace_rs::trace;

    fn binding() -> (ObjectBinding, FrameBinding, filament_exact::Identifier) {
        let bounds = filament_exact::Bounds::new(
            filament_exact::ValueLimits {
                integer_bits: 64,
                decimal_digits: 64,
                scale_expansion: 64,
                text_input_bytes: 1024,
                text_scalars: 1024,
                normalized_scalars: 1024,
                unit_edges: 16,
                value_occurrences: 1024,
            },
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        let field =
            filament_exact::Identifier::construct("balance".to_owned(), &bounds, &storage).unwrap();
        let object = ObjectBinding {
            rust_type: RustPath::new("Wallet"),
            identity: None,
            fields: BTreeMap::new(),
            adapters: ObjectBindingAdapters::default(),
        };
        let frame = FrameBinding {
            function: RustPath::new("Wallet::debit"),
            receiver: RustReceiver::SelfValue,
            parameters: BTreeMap::new(),
            adapters: FrameBindingAdapters::default(),
        };
        (object, frame, field)
    }

    fn check_refusal(
        object: &ObjectBinding,
        frame: &FrameBinding,
        kind: BindingEvidence,
        locus: &str,
    ) {
        let error = require_binding_evidence(object, frame).unwrap_err();
        assert_eq!(error.code, ResolveCode::UnpreservedModelMeaning(kind));
        assert_eq!(error.element, locus);
    }

    #[trace("FSpec-FR-450-AC-14")]
    #[test]
    fn binding_getter_requires_ghost_correspondence() {
        let (mut object, frame, field) = binding();
        require_binding_evidence(&object, &frame).unwrap();
        object
            .adapters
            .getters
            .insert(field, RustPath::new("Wallet::balance"));
        check_refusal(
            &object,
            &frame,
            BindingEvidence::GetterCorrespondence,
            "balance",
        );
    }

    #[trace("FSpec-FR-450-AC-14")]
    #[test]
    fn binding_conversion_requires_both_authenticated_receipts() {
        let (mut object, frame, field) = binding();
        require_binding_evidence(&object, &frame).unwrap();
        object.adapters.conversions.insert(
            field,
            [RustPath::new("to_model"), RustPath::new("from_model")],
        );
        check_refusal(
            &object,
            &frame,
            BindingEvidence::ConversionRoundTrip,
            "balance",
        );
    }

    #[trace("FSpec-FR-450-AC-13")]
    #[test]
    fn binding_effects_require_observation_on_each_outcome() {
        let (object, mut frame, field) = binding();
        require_binding_evidence(&object, &frame).unwrap();
        frame.adapters.effects = Some([field].into_iter().collect());
        check_refusal(
            &object,
            &frame,
            BindingEvidence::EffectObservation,
            "balance",
        );
    }

    #[trace("FSpec-FR-450-AC-13")]
    #[test]
    fn binding_executor_requires_controlled_poll_and_cancel() {
        let (object, mut frame, _) = binding();
        require_binding_evidence(&object, &frame).unwrap();
        frame.adapters.executor = Some(RustPath::new("Executor::run"));
        check_refusal(
            &object,
            &frame,
            BindingEvidence::ControlledExecutor,
            "Executor::run",
        );
    }
}

fn binding_value_views<'a>(
    bound: &'a BoundItem,
    key: &AbstractionKey,
    element: &str,
) -> Result<&'a BindingValueViews, ResolveError> {
    let mut matching = bound
        .value_views
        .iter()
        .filter(|(candidate, _)| candidate == key)
        .map(|(_, views)| views);
    let Some(views) = matching.next() else {
        return Err(source::error(ResolveCode::InvalidDomain, element));
    };
    if matching.next().is_some() {
        return Err(source::error(ResolveCode::InvalidDomain, element));
    }
    Ok(views)
}

fn keys_are_subset<K: PartialEq>(
    mut subset: impl Iterator<Item = K>,
    superset: impl Iterator<Item = K>,
) -> bool {
    let superset: Vec<K> = superset.collect();
    subset.all(|key| superset.contains(&key))
}

fn result_payloads<'a>(ty: &'a Type, items: &[Item]) -> Option<(&'a Type, &'a Type)> {
    let path = plain_type_path(ty)?;
    let segment = path.segments.last()?;
    let mut names = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string());
    let standard = match names.next()?.as_str() {
        "Result" => names.next().is_none() && !can_shadow_type(items, &segment.ident),
        "core" | "std" => names.eq(["result", "Result"]),
        _ => false,
    };
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    if !standard || args.args.len() != 2 {
        return None;
    }
    match (args.args.first()?, args.args.last()?) {
        (syn::GenericArgument::Type(success), syn::GenericArgument::Type(error)) => {
            Some((success, error))
        }
        _ => None,
    }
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

fn unique<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

fn inherent_method<'a>(
    items: &'a [Item],
    receiver: &[String],
    method_name: &str,
    element: &str,
) -> Result<(&'a ItemImpl, &'a syn::ImplItemFn), ResolveError> {
    let mut found = None;
    for implementation in items.iter().filter_map(|item| match item {
        Item::Impl(implementation)
            if implementation.trait_.is_none()
                && impl_of_receiver(&implementation.self_ty, receiver) =>
        {
            Some(implementation)
        }
        _ => None,
    }) {
        for method in implementation.items.iter().filter_map(|item| match item {
            ImplItem::Fn(method) if method.sig.ident == method_name => Some(method),
            _ => None,
        }) {
            linked_attributes(&implementation.attrs, element)?;
            linked_attributes(&method.attrs, element)?;
            if found.replace((implementation, method)).is_some() {
                return Err(source::error(ResolveCode::InvalidFunction, element));
            }
        }
    }
    found.ok_or_else(|| source::error(ResolveCode::MethodOutsideTypeFile, element))
}

fn impl_of_receiver(ty: &Type, receiver: &[String]) -> bool {
    let Some(path) = plain_type_path(ty) else {
        return false;
    };
    let names = path
        .segments
        .iter()
        .map(|part| part.ident.to_string())
        .collect::<Vec<_>>();
    if path.leading_colon.is_some() || path.segments.iter().any(|part| !part.arguments.is_empty()) {
        return false;
    }
    match names.as_slice() {
        [name] | [_, name] if names.len() == 1 || names[0] == "self" => {
            receiver.last() == Some(name)
        }
        [root, rest @ ..] if root == "crate" => rest == receiver,
        _ => false,
    }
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

#[implements("FR-025-AC-22", "FR-025-AC-23")]
fn enum_abi(ty: &Type, items: &[Item], modules: &[String]) -> Option<ResolvedUnion> {
    let name = plain_type_path(ty)?.get_ident()?;
    let item = unique(items.iter().filter_map(|item| match item {
        Item::Enum(item) if item.ident == *name => Some(item),
        _ => None,
    }))?;
    if !matches!(item.vis, syn::Visibility::Public(_))
        || !item.generics.params.is_empty()
        || item.generics.where_clause.is_some()
        || item.variants.is_empty()
        || item
            .attrs
            .iter()
            .any(|attr| !attr.path().is_ident("derive") && !attr.path().is_ident("doc"))
    {
        return None;
    }
    let mut variants = BTreeMap::new();
    for variant in &item.variants {
        if variant.discriminant.is_some()
            || variant
                .attrs
                .iter()
                .any(|attr| !attr.path().is_ident("doc"))
        {
            return None;
        }
        let components = match &variant.fields {
            Fields::Unit => Vec::new(),
            Fields::Unnamed(fields) if !fields.unnamed.is_empty() => fields
                .unnamed
                .iter()
                .map(|field| {
                    let (spelling, width) = abi_type(&field.ty, false, items)?;
                    (field.attrs.iter().all(|attr| attr.path().is_ident("doc"))
                        && (spelling == "bool" || width.is_some()))
                    .then_some(spelling)
                })
                .collect::<Option<Vec<_>>>()?,
            _ => return None,
        };
        if variants
            .insert(variant.ident.to_string(), components)
            .is_some()
        {
            return None;
        }
    }
    let mut path = modules.to_vec();
    path.push(name.to_string());
    Some(ResolvedUnion {
        path,
        variants,
        outcomes: None,
    })
}

fn method_abi(
    ty: &Type,
    verus_profile: bool,
    items: &[Item],
    modules: &[String],
) -> Option<(String, Option<u32>, Option<ResolvedAggregate>)> {
    if let Some((spelling, width)) = abi_type(ty, verus_profile, items) {
        return Some((spelling, width, None));
    }
    if verus_profile {
        return None;
    }
    let (ty, passing) = match ty {
        Type::Reference(reference) if reference.lifetime.is_none() => (
            reference.elem.as_ref(),
            if reference.mutability.is_some() {
                AggregatePassing::Mutable
            } else {
                AggregatePassing::Shared
            },
        ),
        _ => (ty, AggregatePassing::Value),
    };
    let name = plain_type_path(ty)?.get_ident()?;
    let mut structs = items.iter().filter_map(|item| match item {
        Item::Struct(item) if item.ident == *name => Some(item),
        _ => None,
    });
    let item = structs.next()?;
    if structs.next().is_some()
        || !matches!(item.vis, syn::Visibility::Public(_))
        || !item.generics.params.is_empty()
        || item.generics.where_clause.is_some()
        || item
            .attrs
            .iter()
            .any(|attr| !(attr.path().is_ident("derive") || attr.path().is_ident("doc")))
    {
        return None;
    }
    let Fields::Named(named) = &item.fields else {
        return None;
    };
    let fields = named
        .named
        .iter()
        .map(|field| {
            if !matches!(field.vis, syn::Visibility::Public(_))
                || field
                    .attrs
                    .iter()
                    .any(|attribute| !attribute.path().is_ident("doc"))
            {
                return None;
            }
            let rust_name = field.ident.as_ref()?.to_string();
            let (rust_type, rust_width) = abi_type(&field.ty, false, items)?;
            if rust_type != "bool" && rust_width.is_none() {
                return None;
            }
            Some(ResolvedField {
                model_name: rust_name.clone(),
                rust_name,
                rust_type,
                rust_width,
                model_range: None,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let mut path = modules.to_vec();
    path.push(name.to_string());
    Some((
        name.to_string(),
        None,
        Some(ResolvedAggregate {
            path,
            passing,
            fields,
        }),
    ))
}

#[implements("FR-054-AC-8", "FR-054-AC-24")]
fn parameter_abi(
    ty: &Type,
    verus_profile: bool,
    items: &[Item],
    modules: &[String],
) -> Option<(String, Option<u32>, Option<ResolvedAggregate>)> {
    if let Some(abi) = method_abi(ty, verus_profile, items, modules) {
        return Some(abi);
    }
    if !verus_profile {
        if let Type::Tuple(tuple) = ty {
            if tuple.elems.is_empty() {
                return None;
            }
            let members = tuple
                .elems
                .iter()
                .map(|element| {
                    let (spelling, width) = abi_type(element, false, items)?;
                    (spelling == "bool" || width.is_some()).then_some(spelling)
                })
                .collect::<Option<Vec<_>>>()?;
            let spelling = if members.len() == 1 {
                format!("({},)", members[0])
            } else {
                format!("({})", members.join(", "))
            };
            return Some((spelling, None, None));
        }
    }
    if verus_profile {
        return None;
    }
    let payload = option_payload_type(plain_type_path(ty)?, items)?;
    if let Type::Tuple(tuple) = payload {
        if tuple.elems.is_empty() {
            return None;
        }
        let members = tuple
            .elems
            .iter()
            .map(|element| {
                let (spelling, width) = abi_type(element, false, items)?;
                (spelling == "bool" || width.is_some()).then_some(spelling)
            })
            .collect::<Option<Vec<_>>>()?;
        return Some((format!("Option<({})>", members.join(", ")), None, None));
    }
    let (spelling, _, aggregate) = method_abi(payload, false, items, modules)?;
    let aggregate = aggregate.filter(|shape| shape.passing == AggregatePassing::Value)?;
    Some((format!("Option<{spelling}>"), None, Some(aggregate)))
}

fn option_payload_type<'a>(path: &'a syn::Path, items: &[Item]) -> Option<&'a Type> {
    if path.leading_colon.is_none() && can_shadow_type(items, &path.segments.first()?.ident) {
        return None;
    }
    let names = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>();
    if !matches!(
        names
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice(),
        ["Option"] | ["std" | "core", "option", "Option"]
    ) {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &path.segments.last()?.arguments else {
        return None;
    };
    let syn::GenericArgument::Type(element) = args.args.first()? else {
        return None;
    };
    (args.args.len() == 1).then_some(element)
}

fn abi_type(ty: &Type, verus_profile: bool, items: &[Item]) -> Option<(String, Option<u32>)> {
    if !verus_profile {
        if let Type::Tuple(tuple) = ty {
            if tuple.elems.is_empty() {
                return None;
            }
            let members = tuple
                .elems
                .iter()
                .map(|element| {
                    let (spelling, width) = abi_type(element, false, items)?;
                    (spelling == "bool" || width.is_some()).then_some(spelling)
                })
                .collect::<Option<Vec<_>>>()?;
            let spelling = if members.len() == 1 {
                format!("({},)", members[0])
            } else {
                format!("({})", members.join(", "))
            };
            return Some((spelling, None));
        }
    }
    let path = plain_type_path(ty)?;
    if path.leading_colon.is_none() && can_shadow_type(items, &path.segments.first()?.ident) {
        return None;
    }
    if let Some(width) = primitive_ident(path).and_then(signed_width) {
        return Some((format!("i{width}"), Some(width)));
    }
    if verus_profile {
        return None;
    }
    if primitive_ident(path).is_some_and(|name| name == "bool") {
        return Some(("bool".to_owned(), None));
    }
    if let Some(element) = option_payload_type(path, items) {
        let (payload, width) = abi_type(element, false, items)?;
        if payload != "bool" && width.is_none() {
            return None;
        }
        return Some((format!("Option<{payload}>"), None));
    }
    if path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .eq(["Vec"])
        || path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .eq(["std", "vec", "Vec"])
    {
        let syn::PathArguments::AngleBracketed(arguments) = &path.segments.last()?.arguments else {
            return None;
        };
        if arguments.args.len() != 1 {
            return None;
        }
        let syn::GenericArgument::Type(element) = arguments.args.first()? else {
            return None;
        };
        let (kind, _) = abi_type(element, false, items)?;
        return Some((format!("Vec<{kind}>"), None));
    }
    if path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .eq(["filament_exact", "Value"])
        && path
            .segments
            .iter()
            .all(|segment| segment.arguments.is_empty())
    {
        return Some(("filament_exact::Value".to_owned(), None));
    }
    None
}

fn primitive_ident(path: &syn::Path) -> Option<&syn::Ident> {
    if let Some(name) = path.get_ident() {
        return Some(name);
    }
    if path.leading_colon.is_some()
        && path
            .segments
            .iter()
            .all(|segment| segment.arguments.is_empty())
    {
        let mut segments = path.segments.iter();
        let prefix = &segments.next()?.ident;
        let module = &segments.next()?.ident;
        let name = &segments.next()?.ident;
        if (prefix == "core" || prefix == "std")
            && module == "primitive"
            && segments.next().is_none()
        {
            return Some(name);
        }
    }
    None
}

fn signed_width(name: &syn::Ident) -> Option<u32> {
    let name = name.to_string();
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

#[cfg(test)]
mod abi_tests {
    use super::*;
    use ix_trace_rs::trace;

    fn abi(spelling: &str, source: &str, verus_profile: bool) -> Option<(String, Option<u32>)> {
        let ty = syn::parse_str(spelling).unwrap();
        let file = syn::parse_file(source).unwrap();
        abi_type(&ty, verus_profile, &file.items)
    }

    #[trace("FR-054-AC-24", "TC-068")]
    #[test]
    fn option_tuple_abi_preserves_canonical_qualified_primitive_members() {
        let file = syn::parse_file(
            "impl Account { fn check(&mut self, amount: Option<(::core::primitive::i64, ::std::primitive::bool)>) {} }",
        )
        .unwrap();
        let syn::Item::Impl(implementation) = &file.items[0] else {
            panic!("impl item")
        };
        let syn::ImplItem::Fn(method) = &implementation.items[0] else {
            panic!("method item")
        };
        let syn::FnArg::Typed(parameter) = method.sig.inputs.last().unwrap() else {
            panic!("typed parameter")
        };
        assert_eq!(
            parameter_abi(&parameter.ty, false, &file.items, &[]),
            Some(("Option<(i64, bool)>".to_owned(), None, None))
        );
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn unrelated_types_and_imports_do_not_shadow_the_selected_abi() {
        let source = "mod Vec {} mod other { pub struct Standalone; } pub use other::*; use other::Standalone as Option;";
        for verus_profile in [false, true] {
            assert_eq!(
                abi("i64", source, verus_profile),
                Some(("i64".to_owned(), Some(64)))
            );
        }
        assert_eq!(abi("Vec<i64>", source, false), None);
        assert_eq!(abi("Option<i64>", source, false), None);
        assert_eq!(
            abi("::std::vec::Vec<i64>", source, false),
            Some(("Vec<i64>".to_owned(), None))
        );
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn a_glob_that_can_shadow_the_abi_requires_an_absolute_type() {
        for source in [
            "mod other; pub use other::*;",
            "mod other { pub type i64 = i16; } pub use other::*;",
        ] {
            assert_eq!(abi("i64", source, false), None);
            assert_eq!(
                abi("::core::primitive::i64", source, false),
                Some(("i64".to_owned(), Some(64)))
            );
        }
        assert_eq!(abi("Option<i64>", "use other::Type as i64;", false), None);
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn conditional_or_duplicate_glob_modules_cannot_hide_an_abi_shadow() {
        for source in [
            "#[cfg(test)] mod helpers {} #[cfg(not(test))] mod helpers { pub type i64 = i16; } pub use helpers::*;",
            "mod helpers {} mod helpers { pub type i64 = i32; } pub use helpers::*;",
        ] {
            assert_eq!(abi("i64", source, false), None);
        }
    }
}
