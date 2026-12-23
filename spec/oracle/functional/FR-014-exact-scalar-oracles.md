---
id: FR-014
title: "Generate exact complete-V1 scalar oracles"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-specification/FR-196
    type: references
  - target: ix://agent-ix/filament-specification/FR-333
    type: references
  - target: ix://agent-ix/filament-contract-ir/FR-036
    type: references
  - target: ix://agent-ix/filament-contract-ir/FR-038
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-008
    type: references
---
# FR-014: Generate exact complete-V1 scalar oracles

## Description

### Bounded execution contract

Every emitted scalar operation receives the caller's immutable `Bounds` and,
where its owner requires it, the caller's `StorageBudget`. Generated operations
propagate the owning kernel's `Outcome::Stopped(Stop)` with its complete typed
cause. The oracle shall preserve semantic execution order, operand and result
limits, cancellation and live storage admission. A lazy Boolean connective
polls cancellation before deciding or invoking the right operand. If the right
operand stops, the complete stop propagates without publishing a result.

This contract replaces the cumulative resource-accounting observations in this
requirement: comparisons of resource charge sequences, counters and denied
charge prefixes are retired. Agreement compares completed values and typed
semantic, value-limit, physical and cancellation stops at the corresponding
semantic operation boundary. The same contract applies to the scalar, clause,
function and composite oracle requirements and their Kani proof harnesses.

The generator has no caller execution context, so it reads admitted literal bound
spellings and copies requested operations under a fixed set of generation-time
value limits and a fixed storage budget, with no cancellation source. A
spelling or operation payload beyond those limits is unreadable and refuses the
item or generation; a limit stop never becomes a verdict of a generated oracle.

When a caller supplies an admitted `filament.checked-package/v2` package and a set
of scalar expression nodes, the code generator shall emit a deterministic Rust
oracle crate whose functions evaluate each node by calling the
direct `filament-exact` kernel operators and metering, FSV semantic operators,
and only the remaining Contract Runtime functions it still owns. It never approximates a
scalar family through another family and never copies a resource charge.

FR-014 is the one oracle generator for every family it covers, the Boolean
connectives and the bounded-integer comparisons included
([ADR-001](../../decisions/ADR-001-overlapping-generators-and-input-models.md)
Q2). Its composite/structural equality sibling is
[FR-018](./FR-018-composite-equality-oracles.md).
The planned V2 clause comparison path shares CG's planned internal `lower_typed_integer_comparison` unit with
[FR-008](../../strategy/functional/FR-008-bound-domain-strategy-admission.md) for ordered direct
read/read and read/literal integer.eq/ne/lt/le/gt/ge forms. FR-008-AC-7 compares both public paths
against an independent ordered relation, and FR-008-AC-8 inspects the single CG lowering unit.

FR-014 owns the integer and Boolean `eq` and `ne` nodes. Their oracles call the
FSV's one equality relation, `TypeEnvironment::check_equality` followed by
`CheckedEquality::evaluate`, as FR-018's oracles do, and return its
`Outcome<bool>` unchanged; no oracle compares two values itself. A Boolean
connective's oracle calls `filament_exact::evaluate_boolean` with the matching
`BooleanConnective` when both operands are decided values, and
`filament_contract_runtime::scalar::evaluate_boolean_short_circuit` when its right
operand is itself an oracle that may stop, and returns `Outcome<bool>` unchanged.

The checked-package expression route includes catalogued text comparisons. Text
admission is a separate caller-ingress operation: a caller constructs a
`TextPayload` and admits it under a `TextType` before any comparison. No checked
`filament.op.numeric.convert` node represents this operation; that identity has an
`exact_numeric` operand. A generated comparison oracle does not certify how its
caller obtained either `Text` operand.

The direct-owner migration is PLANNED until implementation and focused
qualification. Kernel values, scalar types, outcomes and metering come from
`filament-exact`; declarations/equality and enum semantics come from FSV
(`filament-semantic-value`); functions still owned by Contract Runtime remain
at that owner. Historical uses of the runtime's `exact` facade below do not
authorize re-exporting removed owner APIs or retaining a compatibility shim.
Boolean/integer equality passes FSV an empty `EnumMemberIndex`, which is valid
for those domains. These scalar oracle bodies and their proof manifests need
no source recompilation or admitted enum context at execution; FR-018's
generated context ABI applies to its equality generator, not to this scalar
proof path. Existing scalar input, result, charge and proof domains remain
unchanged.

## Inputs

- An admitted `CheckedPackageV2` read through Contract IR's strict reader.
- A request of items, each naming one checked node id and one typed exact
  scalar operation descriptor.
- Direct exact/FSV dependencies and the Runtime residue dependency, named by
  the one `core/profile` emitted-manifest authority and this repository's
  `Cargo.toml`; no dependency on a FSL implementation layer.

The V2 transport carries each application term's `operation` member — its
catalogued identity, its laws and its mode — so the operation law (for example
which division law or which comparison) is present in the IR. This generator
classifies a body from its `term`, `operator` and `arguments` together with the
request item's own descriptor, and checks every descriptor parameter the IR
carries (integer, rational and decimal ranges, float rounding, text bounds)
against the node's reachable `bounded_domain` nodes. It then reads the node's
own `operation.identity` and compares it against the catalogued identity the
descriptor implies, together with the operation mode's value.

For a V1 contract package consumed by the routed path, operation mode, law
definitions and member target are admitted facts only after Contract IR's
source-authenticated handoff (FR-035-AC-25/26). Plain strict V1 reading still
admits an otherwise valid package and retains its represented terms, but its
operation-view accessors return typed `NotAdmitted`; represented fields are not
substitutes for those views. A routed operation that needs a view shall use the
authenticated package. If it receives a plain reader-admitted package instead,
`generate_routed` shall return the whole-call typed
`RoutedGenerationError::UnauthenticatedOperationView { request_index, node_id }`
for the lowest `request_index` among such routed items, independent of the
caller's routed-item slice order, before emitting an
oracle, capability settlement or harness. A view-independent plain-read
integer route remains eligible for its existing result. Source-authenticated
quantity conversion retains the exact oracle and Kani settlement below.
This is the fail-closed consequence of Contract IR FR-035-AC-25/26: a
never-validated view on the plain read is `NotAdmitted`, not an admitted absent
mode, law or member. Treating it as absence would silently omit
operation-dependent behavior that the authenticated source can prove.

A claim whose node lowers and whose descriptor agrees with that identity marks
its operation `ir_confirmed` and carries no blocked item: filament-contract-ir
validated the identity against the closed
`filament.checked-operation-catalog/v1` at package admission, before this
generator saw the package, so a consumer may treat the operation identity, and
nothing else about the oracle, as checked. A descriptor naming a different
catalogued operation over the same bounds is not confirmed, even where the two
share one operand shape.

A claim this generator never confirms marks its operation `caller_declared` and
carries the typed blocked item: the identity the claim map reports is the
request item's own descriptor-derived identity, and downstream obligations must
not treat it as checked. A claim goes unconfirmed for one of three reasons:
this generator never inspected the node; it inspected the node and refused the
item with a typed reason; or it lowered the node and the descriptor and the
node disagreed — a descriptor naming a different catalogued operation, a
descriptor naming an operation the catalogue has no entry for, or one whose
implied identity matches while its law definition or its mode value is absent
from the node's own `operation.laws` and `operation.mode`. Only the third case
still generates an oracle; it is the confirmation that is withheld, not the
code.

A bound is read from a `bounded_domain` node whose form matches the descriptor,
and each role a node uses is identified by what the node itself names, not by a
package-wide "the one bound of this form". A `reference` operand whose target is
typed by a `bounded_domain` has that domain as its own bound. The result bound
is the domain typing the node's result when the node's `semantic_type` is a
`bounded_domain`; when it is a scalar type and only narrowing conversions consume
the node, the result bound is the one `bounded_domain` they narrow it to, and a
node that a narrowing conversion and any other node both consume has no result
bound, since the narrow's bound does not bound the other use; the `value_validity` requirement record for the application is not such a use (FR-014-AC-82). FSL emits an
expression in a bounded context this way: the arithmetic node's own type is the
plain scalar type, and the declared bound types a `conversion` node whose body
is a `convert` application with identity `filament.op.numeric.narrow` and exactly
one argument, a `reference` to the node. Otherwise the result bound is the one
reachable bound of the form over that type that is not an operand's own.
A sole reachable operand-owned bound leaves the result bound missing unless
a plain reference operand requires its own bound first; where
several are reachable, exactly one must be outside the operands' own bounds.
The descriptor is compared with the result
bound only; each operand's own bound is recorded after it and ranges that
operand in a Kani harness, and need not lie inside the result bound. A
`reference` operand typed by a plain scalar type owns no bound: where another
operand owns one, or the result is typed by one, it is `RequiresBound` naming
its type, and a literal operand, being a constant, is never `RequiresBound`. A
`reference` to a `value` node whose body is a literal is a literal operand: FSL
emits a literal operand that way, typed by the plain scalar type, and it is the
referenced node's body that decides it, not its type or form. A literal operand
owns no bound: a Kani harness constrains it to exactly its own value (FR-015),
and one that is not a canonical `integer` literal is refused for an integer
operation whatever the referenced node's type. A bound's body is an `aggregate` of
`binding` members, `{term: binding, name, value: <literal>}` (FSpec
`proposals/checked-package-v2/fixtures/positive-operation-identities.json`),
each carrying a canonical decimal `integer` literal or, for a spelling, a `text`
literal. A member is looked up by its `name`, in any order; the body holds
exactly the names of its form, once each:

| Form | Member names |
|------|--------------|
| `integer_range` | `min`, `max` |
| `rational_range` | `numerator_min`, `numerator_max`, `denominator_min`, `denominator_max` |
| `decimal_range` | `coefficient_min`, `coefficient_max`, `scale_min`, `scale_max`, `rounding` (text) |
| `float_rounding` | `rounding` (text) |
| `text_bounds` | `min`, `max`, `text_profile` (text) |
| `collection_bounds` | `min`, `max` |

A bare literal member, a missing or duplicate name and an unlisted name are each
an unreadable bound.

For `integer.div`, `integer.rem` and `integer.mod` with a plain Integer result and no narrowing
consumer, absence of a result bound does not prevent generation when both
operands have finite integer bounds (a canonical integer literal is a singleton
bound). CG shall derive a result interval from those operands: let `A` be the
largest absolute dividend endpoint and `B` the largest absolute divisor
endpoint. Every admitted division profile uses `[-A, A]` for `div`; Euclidean modulo
and the Euclidean `rem` use `[0, B - 1]` when `B > 0`; the truncating and floor
`rem` use `[-(B - 1), B - 1]` when `B > 0` (planned, FR-014-AC-81). A zero-only divisor uses `[0, 0]` for the descriptor
and keeps the runtime's `Undefined(DivisionByZero)` outcome. The result bound
checks only the exposed result, not operand membership. Both operand bounds
must be finite even though the formula needs only one operand's magnitude;
an unbounded operand keeps `MissingBound`. Explicit result bounds, narrowing
contexts, ambiguous bounds and unreadable bounds retain the existing rules and
refusals; operand inference never replaces them. This exception is sound because
a nonzero integer divisor has magnitude at least one and a Euclidean remainder
is nonnegative and strictly below its divisor's magnitude. It removes the need
for a producer to invent a result type bound from facts already admitted on the
operands. Derivation and generation shall use the same interval and record only
actual operand-bound nodes in `checked_bounds`, without fabricating a result
bound node. A caller descriptor differing from this derived interval refuses as
`DerivedBoundMismatch` naming the application; a descriptor differing from an
explicit result bound continues to refuse as `BoundMismatch` naming that bound.

When a checked integer literal used by a V2 clause comparison or arithmetic
operand is wrapped in FSL's `filament.op.numeric.narrow` conversion, the generator
shall recognize only the FR-093 `Coerce` shape: one reference to an integer
literal, a `type_argument` naming the conversion's checked `Int[..]` target,
and the corresponding admitted integer-range bound. It shall parse the complete
literal spelling, admit that integer to the target interval and use the same
mathematical value as the operand. This admission is a domain check, not a
second arithmetic operation or a resource charge. The source checker already
admitted the coercion; CG still validates the represented shape and domain
before generating an oracle. A missing target or operand, a literal outside
the target, a nonliteral operand or an unparseable literal receives a typed
refusal naming the failing shape or value, with no generated oracle. An owner
reader refusal remains upstream; a defensive CG seam checks malformed shapes
that the strict reader cannot admit. This rule adds no general conversion
evaluator and changes neither arithmetic evaluation nor the checked node id.

For an integer operand that references an `expression` application with a plain
`Integer` result, the generator may establish a finite operand interval
independently of a result-domain node. It walks only `filament.op.integer.add`,
`sub`, `mul` and `negate` application arguments. A parameter is a leaf only
when its own type is an `integer_range` `bounded_domain`; an inline canonical
integer literal or a reference to a `value` node with a canonical integer
literal body is a singleton leaf. An eligible application is evaluated
recursively. The interval conservatively contains every mathematical result
for the referenced application; addition and subtraction use endpoint sums and
differences, multiplication uses the minimum and maximum of all four endpoint
products, and negate maps `[a, b]` to `[-b, -a]`. Shared or correlated leaves
may make the interval wider than the set of reachable results (for example,
`x - x` over `[0, 9]` has inferred interval `[-9, 9]`). FSL's negate application
over the literal `1` therefore has interval `[-1, -1]`. Negation is exact
before any `i64` conversion: `-0` yields `[0, 0]` and a canonical positive
literal `9223372036854775808` yields the singleton
`[-9223372036854775808, -9223372036854775808]`, which fits `i64` after
negation. An inferred interval
is recorded by operand position with its source node id and endpoints, not as
a fictitious `bounded_domain` or checked bound id.

The walk shall visit at most 4,096 distinct application/value nodes, descend
at most 64 application levels, and keep every input and calculated endpoint
at most 4,096 bits in magnitude (`0` has bit width zero; a negative
endpoint's bit width is that of its absolute value). Exceeding a limit is the typed
`OperandRangeLimitExceeded` refusal naming the operand node, limit kind,
ceiling and consumed amount. The limit kinds are `depth`, `nodes` and
`endpoint_bits`; `consumed` is the first count or bit width over the ceiling.
The walk never truncates an interval. A plain `Integer` parameter at any
depth is `RequiresBound` naming its type; a wrong-kind literal is
`OperandTypeMismatch` naming the outer argument position and literal kind;
an unsupported nested operation is `OperandUnsupported` naming the outer
argument position and nested operation identity. A malformed literal or
reference, a missing node, or a cycle keeps the typed IR admission or
lowering refusal before inference; an inference seam presented with one of
these malformed shapes returns `InvalidBody` naming its first offending
node. No conversion
that consumes the referenced application supplies this operand interval. A
conversion's result may instead be ranged by its own `bounded_domain` when
that conversion itself is the operand; a direct reference to the raw
application is ranged only from independently bounded leaves. The
`AmbiguousBound` rule for an application consumed by both a narrowing
conversion and another node remains in force when that application itself is
requested. Inference does not replace the requested outer node's result bound
or relax its descriptor comparison.

### Deriving the descriptor from the node

`derive_exact_scalar_items` builds each item's descriptor from the package
alone, so a caller that holds only node ids need not declare one. For each
node id it returns one `ExactScalarItem` or one `ExactScalarRefusal`, in
input order. It first checks that the node is in the graph and lowers, and
returns the refusal `generate_exact_scalar_oracles` gives such a node
(`InvalidInput`, `BlockedOnUpstream`, `Unsupported`, `RequiresBound`), so a
consumer classifies it as it always did. It then reads the node's
`operation.identity` and maps it to an operator by an exhaustive match over
identity strings. The descriptor's own identity check is the opposite
exhaustive match over descriptors; the two are kept aligned by a round-trip
test that walks every descriptor through both and cannot omit an
`ExactScalarOperation` variant. Its other sources are:

- the operand scalar forms, for the identities whose operator depends on them
  (`rational.div`: `IntegerDivide` when both operands are integers, `Divide`
  when both are rationals; the IEEE comparisons: the operand width);
- `operation.laws`, whose `definition.identity` selects the division profile
  of `integer.div` and of `integer.rem` (FR-014-AC-81);
- `operation.mode`, whose rounding value must equal the rounding of the bound
  the operation is read against;
- the one reachable bound of the needed form on the node's result type, read by
  the same selector the descriptor's parameter check uses: the integer, rational
  or decimal domain, the IEEE rounding, the text bounds or the decimal target.

The derivable operations are integer `add`, `sub`, `mul`, `negate`, `div`,
`mod`, `rem` (FR-014-AC-81), `eq` and `ne`; the Boolean `and`, `or`, `not`, `implies`, `eq` and `ne`;
rational `add`, `sub`, `mul`, `negate` and `div` (both operands
integers, or both rationals); `lt`, `le`, `gt` and `ge` over integers,
rationals and decimals; decimal `add`, `sub`, `mul`, `div` and `negate`;
`numeric.convert_rounding` to a decimal; IEEE `float32` and `float64` `add`,
`sub`, `mul`, `div`, `numeric_equal`, `total_order`, `bit_identical`,
`to_float32` and `to_float64` (and `sqrt` and `fma` at both widths: FR-014-AC-72..80); every `text` and `enum` comparison;
`quantity` `add`, `sub`, `mul`, `div`, `pow` and every comparison; and
`filament.op.quantity.convert`, whose `type_argument` retains either an exact
unit target or a bounded carried quantity target with its placement mode
(FR-014-AC-48 and FR-014-AC-62..65). Every other operation identity is refused as `OperationNotDerivable`. The catalogued identities refused this way
are `rational.eq`, `rational.ne`, `decimal.eq`, `decimal.ne`,
`ieee.from_exact`, `ieee.to_rational`, `ieee.float32.negate`, `ieee.float64.negate`, `numeric.narrow`,
`rational.narrow` and `text.size` (each read against the operation catalog).

On the derived path the descriptor is built from the node's own identity, laws
and mode, so the comparison of the descriptor with the node always agrees and a
derived claim is never `caller_declared` by disagreement.

A claim for a node derivation refused has operation provenance `underived`: no
descriptor was built, so no operation was declared or confirmed. Its identity is
the node's own `operation.identity` when the node carries one, and empty
otherwise.

## Outputs

- A generated crate: `Cargo.toml` (`publish = false`, direct exact/FSV and
  Runtime residue dependencies from the one profile authority) and `src/lib.rs` with one oracle function
  per supported item.
- A coverage-probe source map for the generated crate.
- `derive_exact_scalar_items`: one `Result<ExactScalarItem, ExactScalarRefusal>`
  per requested node id, in input order. A refusal is a lowering or bound
  refusal `generate_exact_scalar_oracles` also gives, or `NoDerivableClaim`
  carrying a `ClaimDerivationRefusal`, a tagged `code` enum:
  `not_application`, `missing_operation_identity`, `operation_not_derivable`,
  `operand_forms_not_derivable`, `law_not_derivable`, `mode_not_derivable`. There is no
  quantity-conversion refusal code: `filament.op.quantity.convert` is derivable, and
  its unsupported-scalar-target and unit-target non-`exact` refusals reuse
  `operand_forms_not_derivable` and `mode_not_derivable` (FR-014-AC-50).
- A typed claim map with one entry per requested item: node id, Contract IR
  semantic id, package id, semantic type, source map, claims, bounds, the
  bounds its parameters were checked against, operation identity with its
  `ir_confirmed` or `caller_declared` provenance, and either the generated
  symbol or the typed refusal; plus the map-level blocked items.

## Behavior

- Before production generation begins, the driver shall lower the full request
  once through Contract IR with CG's public routed lowering profile and admit
  the resulting FR-330 package. The generator shall consume that package's
  ordered accounting and reached graph, selecting exactly one generated or
  refused disposition per requested item without lowering again (FR-039).
  A `lowered` package record may still receive this generator's typed
  `RequiresBound` refusal for an unbounded scalar operand.
- When a requested item is requested exactly once, passes every check this
  requirement states, and its node carries the catalogued `operation.identity`
  the admission guarantees, the generator shall emit an oracle function that
  calls the runtime operator named by the descriptor with a caller-supplied
  `Meter`.
- If a requested item fails any of the checks this requirement states, then
  the generator shall return the `ExactScalarRefusal` variant naming that
  failure — see `ExactScalarRefusal` for the closed set of checks and their
  reasons — and emit no code for it, without changing any other item's
  output.
- When a requested node carries `operation.identity`
  `filament.op.ieee.float32.sqrt`, `filament.op.ieee.float64.sqrt`,
  `filament.op.ieee.float32.fma` or `filament.op.ieee.float64.fma`, the generator shall
  derive the descriptor from the identity (width), the `float_rounding`
  bound and the mode, as it does for IEEE `add`, and shall accept the catalogued
  `call` body operator with one argument (`sqrt`) or three (`fma`), the form
  FSL emits as `filament::value::ieee::sqrt` and `fma` calls; IEEE `add`'s binary
  shape is not reused. Derivation reads no operand count or width: operand
  count, width and form defects are refused by the Contract IR strict reader,
  and at CG's defensive seam in generation as `BodyMismatch`,
  `OperandTypeMismatch`, `ResultTypeMismatch` or `FormMismatch` (FR-014-AC-79). A mode unequal
  to the rounding bound is `mode_not_derivable`; a missing bound keeps IEEE
  `add`'s refusals (FR-014-AC-78). The oracle takes the operands in argument
  order and calls `evaluate_ieee(IeeeOperation::SquareRoot(a))` or
  `evaluate_ieee(IeeeOperation::FusedMultiplyAdd(a, b, c))`, the owner's single
  rounding of `a * b + c`, and returns the owner's value, flags, charges,
  consumed counters and typed stops unchanged. The Kani harness for these
  identities is FR-053's.
- Generated quantity oracles shall receive each quantity operand as FSV
  `UnitQuantity<'_>`, obtained by the caller through `UnitTable::resolve` or
  `UnitScope::resolve` over the kernel `Quantity`'s own unit id. CG shall not
  pair unrelated quantity and unit metadata or construct unit ids itself.
  Quantity comparison shall call FSV `compare_quantity` with these resolved
  operands and the caller's kernel `Meter`, preserving its `IllTyped` cause,
  outcomes, charges and consumed counters (FR-014-AC-52).
- Quantity arithmetic shall call FSV `evaluate_quantity_unit` and return
  `Result<Outcome<(Quantity, IdentifiedUnit)>, OracleStop>`, using the kernel
  quantity and outcome carriers. A completed outcome shall pair the quantity
  with FSV's actual identified result unit; a stopped outcome carries no
  quantity and no unit. On an
  error, `OracleStop` shall preserve FSV `QuantityRefusal::IllTyped` and
  `QuantityRefusal::Identity` with their typed causes, rather than replacing
  either with a semantic outcome, Boolean value, string or `InvalidConstant`.
  FSV performs type checking and result-unit identification before metered
  evaluation; the oracle shall preserve this order and the unchanged meter on
  either refusal. The caller retains the paired unit of a completed outcome
  and records it through `UnitScope::form` before resolving that result as a
  later operand
  (FR-014-AC-52). These call-time library inputs do not add FSL unit grammar,
  unit-table lowering or quantity Kani support.
- For a reader-admitted quantity operation, the generator SHALL classify a
  checked `scalar_type`/`unit` or `scalar_type`/`compound_unit` as a quantity
  operand form when the operation takes a quantity. The admitted result of
  quantity multiplication, division or integer power SHALL be the checked
  `scalar_type`/`compound_unit`, including its empty dimensionless form; its
  exact unit identity and value remain FSV's, not a CG inference from the
  expression. Addition and subtraction SHALL retain the admitted operand's
  quantity form as their result, and comparison SHALL retain Boolean. A
  descriptor or admitted node with an unrelated scalar result or a nonquantity
  operand SHALL keep its typed result or operand mismatch refusal and emit no
  oracle. This form check SHALL NOT treat a quantity-typed parameter as
  bounded: Contract IR's `RequiresBound` record remains terminal before CG
  generation. The exact quantity-conversion target rule below is unchanged
  (FR-014-AC-58..60).
- If a requested node's `operation.identity` is `filament.op.quantity.convert`
  and its result is an admitted `unit` or `compound_unit` target, then the
  generator shall derive or accept a descriptor for it whose oracle
  calls FSV `convert_quantity(operand, unit.unit(), &QuantityTarget::Exact, meter)`.
  Its call-time target argument shall be `unit: &IdentifiedUnit`: the caller
  obtains this FSV carrier through its checked constructor before execution,
  retaining both the target metadata and its owner-computed id. The admitted
  node carries the target only as a type node, `operation.member`'s
  `type_argument` (Contract IR FR-038-AC-84 and FR-038-AC-213), from which CG
  cannot build an admitted target unit. The generator reads the `exact` mode
  from the authenticated node's `operation.mode`. When FSV conversion completes, the oracle shall return a kernel
  `Quantity` constructed from the `ConvertedValue::Exact` magnitude and
  `unit.id()`, never a scalar (FR-014-AC-48). This handoff shall neither
  recompute unit identity nor introduce a fallible identity step after charges.
  The caller retains the supplied `IdentifiedUnit` and records it with
  `UnitScope::form` before resolving the returned quantity for a later operation.
  The generator reads the `type_argument` only to classify the node
  (FR-014-AC-50) and does not check the supplied target against it. When FSV returns `IllTyped` (for example `IncompatibleDimensions`), the oracle shall stop as `ill_typed` with zero admitted charges and no change to any consumed counter, matching FSV's refusal before any charge (FR-014-AC-49). The
  conversion is not an entry-point refusal. `derive_exact_scalar_items`,
  `generate_exact_scalar_oracles` and `plan_exact_scalar_oracles` shall derive
  and generate the oracle; the routed contract-package path of
  `generate_routed`, `negotiate_kani_obligations` and backend capability
  settlement, after source-authenticated admission, shall settle the claim as `OperationNotRendered` (Planned,
  IR-269, FR-014-AC-51); and the function generator and the function schedules,
  which have no quantity body, operand or argument support (FR-021), shall
  refuse a conversion without a conversion-specific refusal: the function
  generator shall refuse a function body that is one as
  `ExactFunctionRefusal::UnsupportedOperator`, and the function schedules shall
  refuse it, and a function whose parameter or result is unit-typed, as a
  per-function `ScheduleRefusal::UnsupportedOperation`, never as a request-level
  error; an earlier generator
  check that fires first (`Unsupported` for a direct unsupported form of the
  root, `NotExpression` and the other root checks, `UnsupportedOperandType` for
  a quantity-typed parameter or result, or the argument's own refusal for a call
  argument) is the accepted result (FR-021-AC-21).
- If a `filament.op.quantity.convert` node has a `unit` or `compound_unit` target
  and its `operation.mode` is not `exact`, then the generator shall refuse the
  item with `ClaimDerivationRefusal::ModeNotDerivable` and emit no descriptor or
  oracle (FR-014-AC-50). A `scalar_type` target other than an admitted
  `carried_quantity` remains a defensive `OperandFormsNotDerivable` refusal.
- If a `filament.op.quantity.convert` node's `operation.mode` is `exact` and its
  `type_argument` is an admitted `unit` or `compound_unit` quantity target,
  then the generator shall derive and generate the same exact conversion
  oracle. It shall retain the target type node id for the caller's independently
  supplied `IdentifiedUnit` and shall not infer target identity or metadata
  from the node's shape (FR-014-AC-48, FR-014-AC-61).
- If the result target of a reader-admitted `filament.op.quantity.convert` is
  `scalar_type`/`carried_quantity`, the generator shall retain its exact
  structural target node id, admitted unit and carrier domain (bounded Int,
  Decimal including its scale interval, or Rational), and carrier rounding
  mode. It shall use the admitted operation mode, which equals that rounding
  mode by FSpec FR-322-AC-302/382, and pass the corresponding owner-constructed
  `QuantityTarget::Carried` and target unit to FSV `convert_quantity`. Neither
  `QuantityTarget::Exact` nor an unbounded scalar target may replace that
  carrier. The result shall preserve FSV's converted value, loss record,
  target unit, typed refusal, complete or incomplete outcome, ordered charges
  and consumed counters. A completed Decimal or Integer carrier shall not be
  coerced to a kernel `Quantity`; a Rational carrier retains its distinct
  target type even when its converted magnitude is exact (FR-014-AC-62..65).
  Its completed result pairs FSV's unchanged `Conversion` with the kernel's
  `CarriedQuantityType`, retaining the carrier identity even for an exact
  Rational value; stopped outcomes retain no value or type pair.
  Source-to-CG agreement for the original TC-187 U16–U18/U29 packages requires
  Contract IR reader admission tracked by IR-1351; these CG criteria apply to
  reader-admitted packages and do not claim that upstream admission is complete.
- If a quantity equality reads a `filament.op.quantity.convert` node as an operand
  (FR-018-AC-15), or the composite-equality generator is asked to generate a
  conversion node, then the composite-equality generator shall refuse it before
  any artifact, as `Unsupported` with node tag `quantity` or as `FormMismatch`
  naming `conversion` respectively.
- If a node lowers, then the generator shall compare the node's own
  `operation.identity` against the catalogued identity its descriptor implies,
  and shall compare the descriptor's law definition and mode value against the
  node's `operation.laws` and `operation.mode`.
- If every one of those comparisons agrees, then the generator shall mark that
  claim's operation `ir_confirmed`.
- If any of those comparisons disagrees, then the generator shall generate the
  oracle the descriptor names and shall mark that claim's operation
  `caller_declared` with a typed blocked item, withholding the confirmation
  rather than the code.
- If the bound a descriptor parameter needs is missing, repeated, unreadable or
  unequal to the parameter, then the generator shall refuse the item with a
  typed reason.
- Where an integer node's result is typed by a `bounded_domain`, or its
  operands are typed by distinct `integer_range` `bounded_domain` nodes, the
  generator shall compare the descriptor's domain with the result bound only.
- Where an integer operand is typed by an `integer_range` `bounded_domain`, the
  generator shall record that bound among the claim's checked bounds after the
  result bound, whether or not it lies inside the result bound.
- If the result of an integer node is typed by a `bounded_domain` of a form
  other than the descriptor's, or an operand is typed by one, then the
  generator shall refuse the item as `MissingBound`.
- If a node with a scalar-typed result reaches two or more bounds of the form
  and not exactly one of them is outside the operands' own bounds, then the
  generator shall refuse the item as `AmbiguousBound`.
- If an integer operand is a `reference` typed by a plain scalar type and
  another operand owns a bound or the result is typed by one, then the
  generator shall refuse the item as `RequiresBound` naming the operand's type.
- Where a `reference` operand's target is a `value` node whose body is a
  literal, the generator shall treat the operand as a literal.
- If a literal operand of an integer operation, inline or referenced, is not a
  canonical `integer` literal, then the generator shall refuse the item as
  `OperandTypeMismatch` naming the operand's position and its literal kind.
- Where a node's result is typed by a scalar type and narrowing conversions
  consume the node, the generator shall take the one bound they narrow it to as
  the result bound, record it first among the checked bounds, and compare the
  descriptor with it.
- If the narrowing conversions consuming a node narrow it to two or more
  distinct bounds, or a narrowing conversion and a node that is neither one nor the application's `value_validity` requirement record
  both consume it, then the generator shall refuse the item as `AmbiguousBound`; if
  they narrow it to one bound of another form, or of the form over another
  scalar type, then as `MissingBound`.
- Where a `reference` operand's target is typed by a `bounded_domain` node, the
  generator shall classify the operand by that domain's own `semantic_type`, its
  base scalar type; FSL emits a bounded domain directly over its scalar base.
- Where an integer operand references an eligible plain-Integer application,
  the generator shall compute its inclusive interval from independently
  bounded leaves by the conservative endpoint rules above and record that interval
  by operand position for FR-015. It shall neither borrow a consuming
  narrowing conversion's domain for a direct reference to the application nor
  classify a plain-Integer parameter as a bounded application.
- If interval inference reaches an unbounded parameter, an unsupported or
  cyclic application, a missing referenced node, a wrong-kind or noncanonical
  literal, or an inference resource ceiling, then the generator shall refuse
  with the typed reason assigned above and emit no oracle for the item.
- If an operand is neither a literal nor a reference, or a literal stands where
  a quantity is required, then the generator shall refuse the item with a typed
  reason.
- If a node belongs to the function family, then the generator shall refuse
  it as blocked on filament-contract-runtime#34; model and relation families as
  refused with the typed refusal whose wire value is filament-spec-language#120 (a stable identifier; that issue is closed and is not an open blocker); composite, collection, state, temporal
  and protocol families as unsupported.
- When an admitted `temporal`/`formula`, `temporal`/`fairness` or
  `expression`/`case` node is requested directly, the scalar generator shall
  retain that requested node id in one claim-map entry and refuse the item as
  `ExactScalarRefusal::Unsupported` without emitting its oracle. The refusal
  retains the first unsupported reachable node and tag returned by IR
  lowering; that cause can differ from the requested root. If a `case` root
  lowers despite its reachable types, the scalar generator shall refuse that
  root as unsupported with the root id and `expression` tag, rather than
  treating its `case` form as a scalar body mismatch. Derivation and routed
  Kani shall keep their existing typed underivable or unsupported outcomes
  for the same requested node.
- If a node id appears more than once in the request, then the generator shall
  refuse every copy.
- The generator shall order output by node id so
  that equal requests in any order produce identical bytes.
- When a node id is passed to `derive_exact_scalar_items`, the generator shall
  read the node's `operation.identity`, `operation.laws`, `operation.mode`
  and operand forms and the one result bound, and return the descriptor they
  determine.
- If a node is absent, does not lower or has a refused bound, then the
  generator shall return the `ExactScalarRefusal` `generate_exact_scalar_oracles`
  gives it, and no descriptor.
- If a node has no derivable descriptor for another reason, then the
  generator shall return `NoDerivableClaim` carrying the `ClaimDerivationRefusal`
  naming why (a node that is not an application, an absent identity, an identity
  outside the derivable set, operand forms that do not select an operator, or a
  law or mode that does not select a parameter), and no descriptor.
- If the generated source exceeds its size ceiling, then the generator shall
  return a typed error and no partial output.
- If lowering a requested node's closure consumes more than 65,536 metered work
  units, then the generator shall refuse the item as `LoweringWorkExhausted`,
  naming the ceiling and the counter at the failed charge, contribute no
  generated function for it, and leave every other item's disposition
  unaffected. `LoweringWorkExhausted` is the refusal of the work ceiling and of
  nothing else.
- Lowering a requested node can also return a `failed` record whose `limit_kind`
  is `bytes`. Contract IR's FR-038-AC-95 fixes when it does, what its `limit` and
  `consumed` are (`consumed` saturating at `u64::MAX`) and whether one node or
  every requested node fails. The generator shall refuse each item whose record
  is such a failure as `LoweringByteLimitExceeded`, carrying the record's `limit`
  and `consumed` unchanged, and contribute no generated function for it; an item
  whose record did not fail keeps its own disposition.
- If a `failed` record's `limit_kind` is neither `work` nor `bytes`, then the
  generator shall refuse the item as `LoweringLimitUnrecognised`, carrying the
  kind as `limit_kind`, a `&'static str` that is the snake_case of the
  `CheckedPackageLimit` variant's name (`nodes`, `edges`, `occurrences`
  or `diagnostics`; the enum has no wire name of its own) and serialises as that
  string, with the record's `limit` and `consumed`, and shall not panic, not
  report the record as work exhaustion and not drop the item.
- The generator shall read a `failed` record's `limit_kind` in exactly one place,
  `classify_lowering_failure` of the shared `oracle` module, which FR-018 and FR-021 also call, so
  the three generators cannot disagree about which kind is which. Each generator
  carries the classifier's three outcomes as `LoweringWorkExhausted`,
  `LoweringByteLimitExceeded` and `LoweringLimitUnrecognised` variants of its own
  refusal enum, with the same fields.
- How `negotiate` reports an `ExactScalarRefusal` of either new kind is FR-015's
  (FR-015-AC-50).
- When a node is a Boolean connective (`and`, `or`, `not`, `implies`), the
  generator shall derive its descriptor and generate an oracle that calls
  `filament_exact::evaluate_boolean` or, where the right operand may stop,
  `filament_contract_runtime::scalar::evaluate_boolean_short_circuit`, and returns
  its `Outcome<bool>`. A lazy right operand accepts the same caller's mutable
  Meter and runs exactly once only when the left does not decide the result.
  Its evaluation completes before the owner connective retains the result;
  a left-decided result calls the owner's `retain_boolean` directly and never
  invokes the right operand (AC-70).
- When a node is an integer or Boolean `eq` or `ne`, the generator shall derive
  its descriptor and generate an oracle that calls
  `TypeEnvironment::check_equality` and `CheckedEquality::evaluate` and returns
  its `Outcome<bool>`.
- The generator shall emit, for each oracle, one evaluation-entry probe on its
  function-entry line and one entry-token probe inside the exact source region
  of each implication consequent, and shall declare the consequent count
  derived from the node, independent of the emitted region list.
- Planned (IR-489, IR-815): where FR-015 names a V2 clause claim, or FR-002 (IR-815) selects a V2
  precondition or postcondition for its harness, the generator shall derive a
  descriptor and generate an oracle for the Boolean condition in the third argument of that
  `state`/`state_clause` node's `filament.op.state.clause` body. When that argument is a
  reference to an admitted Boolean expression node, the referenced node supplies the
  condition expression; an inline condition supplies its own expression. The oracle claim
  is addressed by the clause node id in either case, without admitting the `state` node
  itself as an independently claimed node (FR-014-AC-7 stands). Its field reads are
  `project(deref(self), field)` terms and
  `pre(...)` of them, and FR-014-AC-10 stays in force for every other operand
  (FR-014-AC-38).
- When emitting an integer literal in a supported admitted V2 clause under
  FR-014-AC-38, the generator SHALL use the existing public kernel
  `Integer::from(i64)` constructor if and only if parsing the complete literal
  spelling as signed `i64` succeeds and formatting that value as canonical decimal
  reproduces the complete spelling exactly. The generator SHALL select the constructor based
  only on that spelling and exact representability, not on the selected proof,
  operation, claim, input domain, backend or conditional-compilation setting.
- If a V2 clause integer literal is ineligible for the primitive constructor, then the generator SHALL retain
  the original runtime canonical arbitrary-precision parse and its typed
  `InvalidConstant` failure mapping.
- The checked-package reader SHALL retain its existing malformed-input refusals.
  Defensive private-seam inputs are not evidence that a malformed spelling is
  publicly admitted.
- When the eligible literal is signed-i64 minimum, the generator SHALL emit a
  compile-safe explicitly typed i64 expression. A canonical
  `-9223372036854775808` leaf is eligible, but the positive `9223372036854775808`
  child of a negate application is not; the generator SHALL preserve that child
  and negate operation without folding the expression tree.
- This constructor selection SHALL preserve the literal's mathematical value,
  checked semantic identities, expression tree, owner operation calls, evaluation
  order, all admitted metering prefixes and consumed counters, typed stops and
  skipped-branch laziness. It SHALL preserve every input and result domain and
  the genuine arbitrary-precision continuation. Generated coordinates and
  artifact identities SHALL continue to be produced by their existing owners;
  changed generated bytes are not byte-identical to earlier output. This policy
  applies only to the V2 clause integer-leaf emitter; the separate scalar-bound
  emitter and kernel constructor and canonical-parse policies remain unchanged.
- The scalar generator, `src/oracle/scalar/mod.rs`, `src/oracle/scalar/derive.rs`, `src/oracle/scalar/lower.rs` and `src/oracle/scalar/render.rs`, and every crate it emits shall
  contain no panic token in non-test code: `unwrap`, `expect`, `unwrap_unchecked`,
  `unwrap_err`, `expect_err`, `unwrap_err_unchecked`, `panic_any` or `resume_unwind`
  however written, the macros `panic`, `unreachable`, `todo`, `unimplemented`, `assert`,
  `assert_eq`, `assert_ne`, `debug_assert`, `debug_assert_eq` or `debug_assert_ne`, or
  `abort` anywhere but as a method call, so `process::abort` is a panic token
  (FR-014-AC-39).

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-014-AC-1 | Every requested item receives exactly one generated or typed-refused disposition, and a refused item contributes no generated function while its siblings are generated unchanged. | Test (TC-024) |
| FR-014-AC-2 | Integer (add, subtract, multiply, negate, truncating/floor/Euclidean division, modulo), rational, ordering, decimal, IEEE arithmetic/comparison/width conversion, text comparison, enum comparison (including equality and inequality over a selected model-owned `model`/`variant_type`, using its original checked member identities), quantity arithmetic/comparison and exact quantity conversion (FR-014-AC-48) descriptors for admitted checked-package expression nodes each generate a function calling the matching direct owner operator described above. Entry-point dispositions for a `filament.op.quantity.convert` node: derivation and generation produce the oracle (FR-014-AC-48); the routed path, `negotiate_kani_obligations` and capability settlement settle it as `OperationNotRendered` after source-authenticated V1 admission (FR-014-AC-51); the function-application generator and the function schedules have no quantity body, operand or argument support, so the generator refuses a function whose body is a conversion as `UnsupportedOperator` and the schedules refuse it, and a function with a unit-typed parameter or result, as a per-function `ScheduleRefusal::UnsupportedOperation` (never a request-level error), each unless an earlier generator check fires first (`Unsupported` for a direct unsupported form, `NotExpression` and the other root checks, `UnsupportedOperandType` for a quantity-typed parameter or result, or the argument's own refusal for a call argument), which is accepted. The composite-equality generator never receives the operation as a requested root or as an operand: it refuses it earlier, as `FormMismatch` naming `conversion` for a root and `Unsupported` with node tag `quantity` for an operand, before any artifact. The Kani frame comparison classifier (`StateComparison::from_operation`) and the collection predicate reader (`resolve_predicate`) read a closed set of operation identities and still refuse a conversion as a non-scalar context (`None` and `UnsupportedShape`); the replay composite-equality builder reads no operation identity and takes the operator from the checked package's typed composite operator (FR-033-AC-1), so a conversion node is refused by the checked package's composite operand projection as `Operands(IneligibleOperator)` before any request; the Kani scalar renderer (`ScalarOperation::of`) renders no quantity operation, so a conversion settles as FR-014-AC-51 states. | Test (TC-024) |
| FR-014-AC-3 | A descriptor whose arity, result or operand scalar type disagrees with the lowered node, a node that is not a lowered scalar expression, a node that is unbounded, has an invalid or incomplete body, or exhausts lowering work, or a node id requested more than once, is refused with a typed reason. | Test (TC-024) |
| FR-014-AC-4 | Generated bytes are identical across repeated runs and across permutations of the request order; the generated crate is exactly `Cargo.toml`, `src/lib.rs` and `claim-map.json`, its `claim-map.json` equals the returned claim map, every generated claim's oracle symbol is defined in `src/lib.rs`, and claim-map entries are ordered by node id. | Test (TC-024) |
| FR-014-AC-6 | Executing generated oracles on the FSpec TC-185, TC-186, TC-192 and TC-193 vectors, and on these FSpec TC-187 vectors, yields outcomes, charges and consumed counters equal to direct runtime execution: U02 (dimension normalization through a product and a quotient, and a zero power), U03 (the dimension mismatch), U05 (arithmetic and a power on `degC` and `degF`, refused `ill_typed`), U09 (a base dimension of the same declaration and shape as `L` under a different node key, refused `ill_typed`), U12 (compound-unit products, quotients and powers, with the `s` family), U13 and U21 (powers), U14 (the static refusals under zero limits), U19 and U24 (same-unit sums), U20 (affine by composed offset, and a non-affine sum), U23 (comparison tuples), U27 (division by a zero quantity) and U28 (the compound product), each under FSpec's own limit tuple, unchanged, where FSpec tables one (U13, U19, U23's tabled tuples and U28), with U14 and U20 under the tuples the test names, U03 under U14's zero tuple, which FSpec gives its identical `1 m + 1 s` case, and under unlimited limits where it gives none (U02, U05, U09, U12, U21, the untabled parts of U23, and U24 and U27 with `unit_edges` 0 since no edge is traversed), with FSpec's disposition and, for an incomplete one, the whole incomplete record asserted, plus the generated grid of quantity arithmetic, comparisons and powers over `m`, `cm`, `in`, `rev`, `u2` and `s`. U06 and U11 are a Contract Runtime unit-graph admission check (Contract Runtime FR-012-AC-4, TC-033), not oracle agreement: they have no generated oracle, because an oracle takes an already admitted unit graph, and the one test that asserts them exercises no CG code, so it is not evidence about any generated oracle; it asserts the runtime's admission, which refuses a zero scale (`ZeroScale`), a second root (`DuplicateRoot`), no root (`MissingRoot`), an unknown target (`UnknownTarget`), a target under another dimension (`CrossDimensionTarget`) and a target cycle (`TargetCycle`) as `invalid_semantic_graph`. The TC-187 vectors that convert a quantity are part of this agreement set through the exact conversion oracle (FR-014-AC-48): U01, U04, U09b, U10, U15, U22, both U25 steps and U26, with U03-style `m` to `s`, U09 and U22's `N_m` to `J` agreeing as `ill_typed` with zero charges (FR-014-AC-49), each under FSpec's own limit tuple where it tables one. U07, U08, U16, U17, U18 and U29 have carried targets and are governed by FR-014-AC-62..65 when their packages are reader-admitted; this criterion's unit-target agreement does not assert them. This criterion claims no agreement with the FSL value authority (FR-014-AC-47). A vector or row of this criterion that yields no agreement fails the test. Two FSpec TC-187 dispositions are excepted and follow the locked kernel (`filament-exact` `a6968d9`), which checks `integer_bits` against the operand parts and the actual result: U22's compound `4 m^2` to `cm2` at `integer_bits` 16 and U28's product at `integer_bits` 19 both complete with the exact value (`40000 cm2`, `127/500000 m^2`); one bit under each actual result (15 and 18) stops at `integer_bits`. Every other FSpec tuple and disposition is unchanged. | Test (TC-024) |
| FR-014-AC-7 | Composite, collection, function, model, relation, state, temporal and protocol nodes are refused with their blocked or unsupported reason and never reported as generated. | Test (TC-024) |
| FR-014-AC-8 | The generated crate declares `publish = false`, names the direct exact/FSV and Runtime residue dependencies from the one profile authority without a replay-context dependency for Boolean/integer scalar proofs, contains no charge amount (every charge comes from runtime metering), and compiles. | Test (TC-024) |
| FR-014-AC-9 | Generated oracle functions do not panic: an invalid generated constant, including a decimal target, stops as `InvalidConstant`, an operand of the wrong width stops before any charge, and generated source over its ceiling is a typed error with no output. | Test (TC-024) |
| FR-014-AC-10 | A descriptor parameter whose admitted bound is missing, repeated or unequal to the reachable `bounded_domain` node, an operand that is neither a literal nor a reference, and a literal quantity operand, are each refused by CG with a typed reason. A malformed bound with a noncanonical integer endpoint such as `05` is refused by Contract IR's strict checked-package reader before CG receives an admitted item; CG retains its defensive typed `UnreadableBound` refusal for an admitted bound it cannot decode. Contract IR's FR-038 "Mode" reader rule also refuses a bare Float32 addition authored with the non-exact `nearest-even` mode and no `float_rounding` type pin as `invalid_package`/`operation-mode-type-mismatch` at `operation.mode/value`, before CG can classify a missing rounding bound. | Test (TC-024) |
| FR-014-AC-11 | A claim whose descriptor passes every check this requirement states, and whose descriptor agrees with the node's catalogued `operation.identity`, law definition and mode value, marks its operation `ir_confirmed`. An item refused by any of those checks is `caller_declared` even where its operation agrees. | Test (TC-024) |
| FR-014-AC-12 | Known red (IR-1566, QSL-2173): FSL refuses the whole package carrying a Float64 `=` (`FloatEqualityScheduleNotEmitted`), so the corpus-driven tests of this criterion listed in `spec/tests.md` fail until FSL emits float equality; the criterion is unchanged. A descriptor naming a different catalogued operation than the node's own is not confirmed, including where the two share one operand shape and one checked bound; nor is a descriptor naming an operation the catalogue has no entry for. | Test (TC-024) |
| FR-014-AC-13 | A descriptor whose implied identity matches the node's but whose law definition is absent from that node's `operation.laws`, or whose mode value disagrees with that node's `operation.mode`, is not confirmed; the item still lowers and still generates the oracle its descriptor names, marked `caller_declared` with a typed blocked item. | Test (TC-024) |
| FR-014-AC-14 | A claim whose node this generator never inspected — a duplicate copy, or a record that never lowered — or inspected and refused with a typed reason, marks its operation `caller_declared` with a typed blocked item and reports the request item's own descriptor-derived identity. | Test (TC-024) |
| FR-014-AC-15 | A requested item whose node closure exceeds the 65,536-unit lowering work ceiling is refused as `LoweringWorkExhausted`, naming the ceiling and the consumed counter, contributes no generated function, and leaves every other item's disposition unaffected. | Test (TC-024) |
| FR-014-AC-16 | A bound is read from `binding` members looked up by name in any order (`min`/`max`, `numerator_min` through `denominator_max`, `coefficient_min` through `rounding`, `rounding`, `min`/`max`/`text_profile`); a bare literal member, a missing, duplicate or unlisted name is refused as an unreadable bound. | Test (TC-024) |
| FR-014-AC-17 | A `reference` operand whose target is typed by a `bounded_domain` node is classified by that domain's base scalar type, so `x + 1` over a parameter `x` of type `Int[0, 9]` generates, and a bounded text parameter is still a text operand. | Test (TC-024) |
| FR-014-AC-18 | `derive_exact_scalar_items` over an admitted V2 package returns, per node id in input order, the descriptor determined by the node's `operation.identity`, `operation.mode`, `operation.laws`, operand forms and the one bound of the needed form on its result type, or for an unnarrowed Integer division/modulo result the sound interval derived from both finite operands as described above; a node that is not an application, has no identity, names an identity outside the derivable set, has operand forms, a law or a mode that select no parameter, is refused with the matching `ClaimDerivationRefusal` and no descriptor; a node that is absent, does not lower or has a refused bound (missing, repeated or unreadable) is refused with the `ExactScalarRefusal` generation gives it. | Test (TC-024) |
| FR-014-AC-19 | A derived item generates an oracle whose operation is `ir_confirmed`, and for every item of the corpus the derived descriptor equals the descriptor the fixture declares. | Test (TC-024) |
| FR-014-AC-20 | An integer node over two distinct bounded parameters, `Int[0, 9]` and `Int[10, 20]`, each typed by its own `integer_range` `bounded_domain`, with its result typed by a third `integer_range` `[0, 29]`, generates an `ir_confirmed` oracle whose descriptor is compared with the result bound only; the claim's checked bounds are the result bound, then each operand's own bound; derivation returns the descriptor over `[0, 29]`. | Test (TC-024) |
| FR-014-AC-21 | A node whose result is typed by a scalar type and whose reachable bounds are its operands' own and exactly one other takes that other as its result bound; a sole reachable operand-owned bound is not a result bound and yields `MissingBound` unless a plain reference operand requires a bound under FR-014-AC-25. For an unnarrowed Integer `div` or `mod`, both finite operands instead derive `[-A, A]` or `[0, max(B - 1, 0)]` respectively, using the largest absolute dividend/divisor endpoints; missing operand bounds still refuse `MissingBound`. Explicit or narrowed result bounds remain authoritative. Generation uses the identical inferred interval; a disagreeing caller descriptor refuses `DerivedBoundMismatch` at the application, and checked provenance contains only real operand-bound ids. | Test (TC-024) |
| FR-014-AC-22 | A node whose result is typed by a scalar type and whose two or more reachable bounds of the form are not exactly one outside the operands' own bounds is refused as `AmbiguousBound`, in generation and in derivation, except that an unnarrowed Integer division/modulo whose candidates are all operand-owned follows AC-21's inference rule. Multiple non-operand candidates remain ambiguous. | Test (TC-024) |
| FR-014-AC-23 | An operand, or the result, typed by a `bounded_domain` of a form other than the descriptor's is refused as `MissingBound`. | Test (TC-024) |
| FR-014-AC-24 | An operand's own bound need not lie inside the result bound: `a + wide` over `[0, 9]` and `[0, 50]` with a `[0, 29]` result, `-e` over `[1, 9]` with a `[-9, -1]` result and `e * f` over `[1, 9]` and `[100, 200]` with a `[100, 1800]` result each generate, derive the same descriptor, and record each operand's own bound. | Test (TC-024) |
| FR-014-AC-25 | A `reference` operand to a plain scalar parameter or a non-literal `value` node is refused as `RequiresBound` naming its type, in generation and in derivation, where another operand owns a bound or the result is typed by one (`x + y`, `y + y`, and `x + y` over a scalar-typed result); this refusal takes precedence over FR-014-AC-21's `MissingBound` when the only reachable result-bound candidate is another operand's own bound. A literal operand is never refused as `RequiresBound`. An eligible application reference follows FR-014-AC-45 instead. The unnarrowed division/modulo operand-derived case in AC-21 instead retains `MissingBound` for an unbounded operand. | Test (TC-024) |
| FR-014-AC-26 | A `reference` operand whose target is a `value` node with a literal body is a literal operand: `x + 1` over `x: Int[0, 9]` narrowed to `Int[0, 10]`, with the literal as a reference to its own plain-Integer-typed `value` node, generates with checked bounds `[0, 10]` then `[0, 9]` and derives the descriptor over `[0, 10]`. | Test (TC-024) |
| FR-014-AC-27 | A node whose result is typed by a scalar type and that only narrowing conversions (`filament.op.numeric.narrow`, exactly one argument referencing the node) consume takes the bound they narrow it to as its result bound: `x + y` over `Int[0, 9]` and `Int[10, 20]` narrowed to `Int[10, 29]` generates with checked bounds `[10, 29]`, `[0, 9]`, `[10, 20]` and derives the descriptor over `[10, 29]`, a descriptor over `[0, 9]` is `BoundMismatch` against `[10, 29]`, and `-z` over `Int[0, 9]` narrowed to `Int[-9, 0]` checks `[-9, 0]` then `[0, 9]`. | Test (TC-024) |
| FR-014-AC-28 | An admitted plain-Integer `value`/`parameter` node with an aggregate name/level body is not a literal: `x + n` with this unbounded parameter is refused as `RequiresBound` naming Integer, in generation and in derivation. A `value`/`literal` carrying an aggregate body is malformed wire and does not reach CG; it is not used to fabricate an admitted parameter or to attach an otherwise illegal bound dependency. | Test (TC-024) |
| FR-014-AC-29 | `x + p` narrowed to `Int[0, 29]`, where `p` is a parameter typed by the plain Integer type, is refused as `RequiresBound` naming Integer, in generation and in derivation. | Test (TC-024) |
| FR-014-AC-30 | `q + q` consumed by a narrowing conversion to `Int[0, 29]`, where `q` is an admitted plain-Integer `value`/`parameter` with an aggregate name/level body and no own bound or artificial dependency on the result bound, is refused as `RequiresBound` naming Integer, in generation and in derivation. A bound on the sum's result does not bound either parameter occurrence. If Contract IR lowering refuses the unbounded parameter first, CG preserves that typed refusal; no oracle is generated. | Test (TC-024) |
| FR-014-AC-31 | A literal operand of an integer operation that is not a canonical `integer` literal is refused as `OperandTypeMismatch` naming its position and literal kind, whatever the referenced node's type: `x + "a"` with the text literal in a plain-Integer-typed `value` node is refused at position 1 with kind `text`, in generation and in derivation. | Test (TC-024) |
| FR-014-AC-32 | A node that narrowing conversions narrow to two distinct bounds (`[10, 29]` and `[0, 40]`) is refused as `AmbiguousBound`, in generation and in derivation, except that an unnarrowed Integer division/modulo whose candidates are all operand-owned follows AC-21's inference rule. Multiple non-operand candidates remain ambiguous. | Test (TC-024) |
| FR-014-AC-33 | A node narrowed to a `text_bounds` bound over Integer, or to an `integer_range` over Rational, is refused as `MissingBound` naming Integer and `integer_range`, in generation and in derivation. | Test (TC-024) |
| FR-014-AC-34 | A node that a narrowing conversion and a node that is not a narrowing conversion both consume (`x + 2` narrowed to `Int[0, 11]` and an operand of `(x + 2) + x`) is refused as `AmbiguousBound`, in generation and in derivation, while `x + 1`, consumed only by its narrowing, generates. | Test (TC-024) |
| FR-014-AC-35 | Boolean `and`, `or`, `not`, `implies`, `eq` and `ne` nodes and integer `eq`, `ne`, `lt`, `le`, `gt` and `ge` nodes each derive a descriptor and generate an `ir_confirmed` oracle; each connective's oracle calls `evaluate_boolean` or `evaluate_boolean_short_circuit`, and each `eq`/`ne` oracle calls `check_equality` and `CheckedEquality::evaluate`, each returning `Outcome<bool>`. | Test (TC-024) |
| FR-014-AC-36 | Every oracle's source map declares the node's implication-consequent count, one evaluation-entry probe on the function-entry line disjoint from every consequent region, and one entry-token probe inside the exact region of each consequent; a dropped or duplicated region does not change the declared count. | Test (TC-024) |
| FR-014-AC-37 | A differential corpus covering every node FR-014-AC-35 names compiles against the runtime alone, and each oracle's outcome, admitted charges and consumed counters equal direct runtime execution. This criterion claims no agreement with the FSL value authority: that boundary is owned by filament-integration IR-842 (generated-oracle against FSL agreement), and FR-014-AC-47 keeps CG's artifacts from claiming it. | Test (TC-024) |
| FR-014-AC-38 | The Boolean condition in the third argument of a `state`/`state_clause` node's `filament.op.state.clause` body, addressed by the clause node id, derives a descriptor and generates an `ir_confirmed` oracle over its connectives, integer comparisons and integer add, subtract, multiply and negate, returning `Outcome<bool>`. When the condition is a reference to an admitted Boolean expression node, the oracle uses that node's expression, not the reference as a Boolean variable; an inline condition uses its own expression. In both cases the claim and generated oracle retain the clause node identity, not the condition node identity. A `project(deref(self), field)` term is an operand that takes a value in the object member's `integer_range` as a state field read, and a `pre(...)` of one takes the pre-state value of that field. FR-014-AC-10 is not weakened: an operand that is neither a literal, a reference nor one of those two terms is still refused. The `state` node itself stays refused as FR-014-AC-7 states. | Test (TC-024) |
| FR-014-AC-39 | The generated `src/lib.rs` of every crate the TC-024 corpus generates, and the non-test code of `src/oracle/scalar/mod.rs`, `src/oracle/scalar/derive.rs`, `src/oracle/scalar/lower.rs` and `src/oracle/scalar/render.rs` (comments and every `#[cfg(test)]` item removed wherever the item sits, string literals the generator emits counted), contain zero panic tokens: the identifiers `unwrap`, `expect`, `unwrap_unchecked`, `unwrap_err`, `expect_err`, `unwrap_err_unchecked`, `panic_any` and `resume_unwind` however written (called, with whitespace before the paren, named on a path such as `Option::unwrap`, or imported); the macros `panic`, `unreachable`, `todo`, `unimplemented`, `assert`, `assert_eq`, `assert_ne`, `debug_assert`, `debug_assert_eq` and `debug_assert_ne` in any delimiter form, with any whitespace before the `!` and any path prefix; and the identifier `abort` anywhere except as a method call (`.abort()`), so `process::abort` and a bare `abort` after an import are both counted. | Test (TC-024) |
| FR-014-AC-40 | A package whose lowering returns `failed` for the `bytes` limit (Contract IR FR-038-AC-95) is refused per item as `ExactScalarRefusal::LoweringByteLimitExceeded { limit, consumed }` with `limit` and `consumed` equal to the record's, never as `LoweringWorkExhausted`, and contributes no generated function. Through a whole call of `generate_exact_scalar_oracles` whose input is read under a byte ceiling that admits the checked package and is one byte below the canonical length of the lowered contract package of that call (the package `lower` returns for the call's requested nodes, not the checked package, which the fixture makes shorter), every requested item is refused so, each with `limit` equal to that ceiling and the same `consumed`, and no function is generated. A `Failed { limit_kind: Bytes }` record built by hand and given to the scalar `Failed` arm in the module's own `#[cfg(test)]` seam is refused so with the record's `limit` and `consumed` field for field (the per-node case of Contract IR FR-038-AC-95, which CG's public API cannot reach because a node preimage is shorter than any document it can read; the arm maps one record to one refusal, so it asserts no sibling isolation, which FR-014-AC-1 covers). | Test (TC-024) |
| FR-014-AC-41 | A `failed` record whose `limit_kind` is `work` is still refused as `LoweringWorkExhausted` with the record's `limit` and `consumed` (FR-014-AC-15 unchanged), and one whose `limit_kind` is neither `work` nor `bytes` (each of `nodes`, `edges`, `occurrences` and `diagnostics`) is refused as `ExactScalarRefusal::LoweringLimitUnrecognised` with `limit_kind` equal to that snake_case name and the record's `limit` and `consumed`, without a panic and without a `LoweringWorkExhausted` or `LoweringByteLimitExceeded`. Each of the two is asserted on hand-built `Failed` records given to the scalar `Failed` arm itself in the module's `#[cfg(test)]` seam, so a mapping of an unrecognised kind to `LoweringWorkExhausted` in this module fails it. | Test (TC-024) |
| FR-014-AC-42 | In each of `src/oracle/scalar/mod.rs`, `src/oracle/scalar/derive.rs`, `src/oracle/scalar/lower.rs`, `src/oracle/scalar/render.rs`, `src/oracle/equality/mod.rs` and `src/oracle/function/mod.rs`, the non-test code, as FR-014-AC-39 defines it (comments and every `#[cfg(test)]` item removed wherever the item sits, taken with `non_test_code` and `comments_stripped` of `tests/common/panic_scan.rs`), names no `CheckedPackageLimit` and accesses no `.limit_kind`: only `classify_lowering_failure` in the shared `oracle` module reads a `failed` record's `limit_kind`. Across the four scalar files, exactly one direct-lowering `Failed` arm occurs, in `src/oracle/scalar/lower.rs`; it binds nothing (`Failed { .. }`) and calls `classify_lowering_failure`. The FR-330 equality and exact-function package paths have no direct-lowering `Failed` arm and retain their admitted `Failed` record through `PackageAccounting`. In the four scalar files, `limit_kind` is named only as the field of `ExactScalarRefusal::LoweringLimitUnrecognised` in `mod.rs` and in its conversion from the shared classifier's result in `lower.rs`; `derive.rs` and `render.rs` do not name it. In `src/oracle/equality/mod.rs`, `limit_kind` is named only as the field of its own `LoweringLimitUnrecognised` refusal, with no conversion in that file. In `src/oracle/function/mod.rs`, `limit_kind` is named only as the field of its own `LoweringLimitUnrecognised` refusal and in its one conversion from `LoweringFailure::LimitUnrecognised` into `schedule::ScheduleRefusal::LoweringLimitUnrecognised`. | Test (TC-024) |
| FR-014-AC-44 | For each IR-admitted direct request naming a `temporal`/`formula`, `temporal`/`fairness` or `expression`/`case` node, the scalar claim map has exactly one entry with that requested node id and `ExactScalarRefusal::Unsupported`. For an IR `Unsupported` lowering record, the refusal's `unsupported_node_id` and `node_tag` equal that record's first unsupported reachable node and tag, even if that node is not the request root; for a lowered `case` root they name the root and `expression`. A lowered `case` is refused as `Unsupported`, not `FormMismatch`. Each refused item has no generated function or symbol, does not panic or disappear, and leaves a supported sibling's claim and source byte-identical to a run without the refused request. Derivation and routed Kani retain one typed unsupported or underivable outcome for each request without a harness. | Test (TC-024) |
| FR-014-AC-45 | For a FSL-shaped outer integer operation narrowed to an `integer_range`, a direct reference to a plain-Integer inner application over independently bounded operands supplies a conservative inclusive operand interval: `(x + 1) + 1` for `x: Int[0, 9]` supplies `[1, 10]` for its inner operand, and `-(x + 1)` supplies `[1, 10]` to the outer negate; `x * -1` for `x: Int[1, 9]` supplies `[-1, -1]` from a negate application over the canonical literal `1`. Each outer node derives and generates an `ir_confirmed` oracle, records the inferred range by argument position without inventing a checked bound id, and retains the outer result bound's descriptor check. | Test (TC-024) |
| FR-014-AC-46 | An inferred interval uses only the four named integer operations and canonical literal or `integer_range`-typed leaves. A direct reference to a raw application consumed by a separate narrowing conversion never takes that conversion's domain as its operand interval; where the raw application has another consumer, requesting that application itself still yields FR-014-AC-34's `AmbiguousBound`. A plain-Integer parameter at any depth remains `RequiresBound` naming Integer. A missing, cyclic or unsupported application, wrong-kind or noncanonical literal, and an inference depth, work or endpoint-bit ceiling each refuse with a typed cause and no generated oracle, without changing a supported sibling. | Test (TC-024) |
| FR-014-AC-47 | No test name, trace tag, test output line or doc comment of every oracle-agreement corpus of FR-014, FR-018 and FR-021 (the TC-185, TC-186, TC-187, TC-192 and TC-193 vectors, the FR-014-AC-37 corpus, the composite-equality corpus and the function-application corpus), no TC-024, TC-029 or TC-031 step and no oracle-matrix row for those cases or corpora claims, or presents as evidence, agreement with the FSL value authority; text that states this boundary is permitted. | Inspection |
| FR-014-AC-48 | For an admitted V2 package or a V1 package with source-authenticated operation views, a `filament.op.quantity.convert` node whose `type_argument` names an admitted quantity `unit` or `compound_unit` and whose `operation.mode` is `exact` derives and generates an `ir_confirmed` oracle, described by the public operation `quantity_conversion` (`ExactScalarOperation::QuantityConversion`, a unit-free variant: the target unit is a call-time argument `unit: &IdentifiedUnit`, and the generator does not check it against the `type_argument`, which the node carries only as a type node, Contract IR FR-038-AC-84 and FR-038-AC-213), with no checked bound, and the claim-map entry records the `type_argument` structural type node id (FR-014-AC-56) so a harness or agreement run selects the unit that matches the node; a caller-declared descriptor is confirmed only when it names the identity `filament.op.quantity.convert` and the mode `exact`. The oracle takes a resolved FSV `UnitQuantity<'_>` operand and calls FSV `convert_quantity` with `unit.unit()` and `QuantityTarget::Exact`. For a source and target of equal dimension it returns a completed kernel `Quantity` whose unit id is `unit.id()` and whose magnitude is the `ConvertedValue::Exact` rational, without recomputing identity or introducing a post-charge identity refusal; the caller retains the supplied target metadata and can record it through `UnitScope::form` for later resolution. The result agrees with direct FSV `convert_quantity` execution in outcome, admitted charges and consumed counters (Contract Runtime FR-007-AC-20, and FR-007-AC-22, FR-007-AC-23 and FR-007-AC-25 for the affine, charge-order and denied-charge behaviour). The FSpec TC-187 vectors U01, U04 (`0 degC` and `32 degF` to `K`, a positive affine conversion), U09b, U10, U15, U22 (positive compound, `4 m^2` to `m2` and `cm2`), both U25 steps and U26 agree under this criterion; U25's first step produces exact `1` in the caller-supplied identified `kg*m^2*s^-2` compound unit before its second conversion produces exact `1 J` (FR-014-AC-61). | Test (TC-024) |
| FR-014-AC-49 | When FSV refuses a `filament.op.quantity.convert` with `IllTyped` before any charge, the oracle stops as `ill_typed` with zero admitted charges and no change to any consumed counter, equal to direct `convert_quantity` execution (Contract Runtime FR-007-AC-21): `1 m` to `s` (U03-style `m` to `s`), U09 (a base dimension of the same declaration and shape as `L` under a different node key), `1 N_m` to `J` (U22) and compound `4 m^2` to `m`. An affine source or target converts and is not refused as `AffineUnitArithmetic`; only arithmetic on an affine unit is refused (FR-014-AC-6, U05). | Test (TC-024) |
| FR-014-AC-50 | For a reader-admitted `filament.op.quantity.convert` whose target is a `unit` or `compound_unit`, the generated oracle returns a kernel `Quantity` in the supplied target unit and a mode other than `exact` refuses `ClaimDerivationRefusal::ModeNotDerivable` with no descriptor or oracle. At CG's defensive seam, an unsupported scalar target (plain `Decimal` or `Integer`, rather than `scalar_type`/`carried_quantity`) refuses `OperandFormsNotDerivable` without changing a sibling. Reader-admitted carried targets follow FR-014-AC-62..65, including a matching non-`exact` mode; they do not take either refusal solely because their target is scalar-shaped or their carrier mode is non-`exact`. Contract IR FR-038-AC-248 refuses a conversion into a nonquantity scalar upstream. | Test (TC-024) |
| FR-014-AC-51 | After admitted V2 or source-authenticated V1 operation views are available, a selected `filament.op.quantity.convert` claim settles through capability settlement like any other quantity operation, as `OperationNotRendered` (Planned, IR-269), because the Kani scalar renderer builds no quantity harness; the conversion is credited by its oracle only and is uncredited for Kani. The settlement is not a refusal by name, and a quantity harness is IR-269's work, not this requirement's. The owning settlement row is TC-030's Quantity scalar row, which names `filament.op.quantity.convert` and cites this criterion; this criterion covers the conversion only, and the row's other quantity operations are planned under FR-050. | Test (TC-024) |
| FR-014-AC-52 | Every generated quantity operand is a FSV `UnitQuantity<'_>` resolved through the kernel quantity's own id by `UnitTable::resolve` or `UnitScope::resolve`, with no CG-created unit ids or unrelated metadata pairing. Comparison calls FSV `compare_quantity` and preserves its typed `IllTyped`. Arithmetic calls FSV `evaluate_quantity_unit` and returns `Result<Outcome<(Quantity, IdentifiedUnit)>, OracleStop>`, pairing each completed quantity with the exact owner-provided identified result unit (a stopped outcome carries no quantity and no unit), and preserves both `QuantityRefusal::IllTyped` and `QuantityRefusal::Identity` as distinct typed causes in `OracleStop` on `Err`. Both errors leave charges and counters unchanged, before evaluation. Recording the paired unit through `UnitScope::form` permits a completed product, quotient or power to resolve for a subsequent operation with its exact unit id and metadata. All existing quantity vector outcomes, admitted charges, consumed counters and denied-charge prefixes remain equal to direct FSV execution; no stopped outcome becomes a completed value. | Test |
| FR-014-AC-53 | RETIRED, replaced by FR-014-AC-57; body-only mutation under a producer-assigned structural key does not cause a stale-key reader refusal. | Inspection |
| FR-014-AC-54 | Implemented (IR-917; the tests are `a_literal_narrow_is_elided_only_when_its_value_is_inside_the_target` of `src/oracle/clause.rs`, `native_clause_expectation_accepts_only_in_range_literal_narrows` of `src/kani/generate/clause/v2.rs` and, in `tests/it/v2_clause_integer_literal_agreement.rs`, `fsl_literal_narrow_oracle_is_independent_of_a_generated_sibling` and the `self.balance = 0` case of `public_v2_integer_literals_preserve_owner_semantics_and_every_denial_prefix`; reader-rejected shapes stay with the owner boundary). A FSL-authored V2 clause comparison containing an integer literal wrapped by the checked FR-093 `filament.op.numeric.narrow` shape derives and generates its clause-identified oracle when the complete literal parses and lies in the target `Int[..]` interval. The oracle uses the unchanged integer value and yields the same ordered admitted charges, consumed counters and outcome as independent direct-owner evaluation of that clause arithmetic with that integer; the wrapper itself admits no charge. Missing target or operand, out-of-range literal, nonliteral operand and unparseable literal each refuse as `V2ClauseRefusal::UnsupportedCondition` and no oracle, independently of a generated sibling; reader-rejected shapes are tested at the owner boundary, and unreachable malformed shapes only at CG's defensive seam. A node with another `convert` identity remains refused as `UnsupportedCondition` and no oracle. | Test (TC-024) |
| FR-014-AC-55 | A plain reader-admitted V1 package with a represented application that reaches a mode, law-definition or member-target view required by a routed request is refused by `generate_routed` as the whole-call `RoutedGenerationError::UnauthenticatedOperationView { request_index, node_id }` naming the lowest `request_index` among such routed items, independent of the caller's routed-item slice order, before oracle, capability settlement or harness output. This includes quantity conversion and division-profile selection; a supported view-independent integer route over a plain-read package retains its existing disposition. The corresponding source-authenticated package uses the admitted view values and preserves all generated oracle, provenance and capability results specified by AC-18, AC-48, AC-50 and AC-51. No represented JSON field or admitted absence substitutes for a `NotAdmitted` operation view. | Test (TC-024) |
| FR-014-AC-56 | Every claim-map entry retains its item’s exact requested structural `CheckedNodeId`, the admitted `ContractSourceV1` package name and complete immutable lock as `contract_package_identity`, originating checked-package structural `package_id`, admitted `source_map`, typed `claims` and `bounds`, and the item’s operation identity and provenance; a `filament.op.quantity.convert` entry also records its `type_argument` structural type node ID (FR-014-AC-48). No generated scalar claim serializes an `ir_id` or derives a substitute node or package digest. | Test (TC-024) |
| FR-014-AC-57 | Through public V2 clause oracle generation, complete canonical signed-i64 spellings use the public `Integer::from(i64)` constructor, including both endpoints, zero, both signs and ordinary constants; endpoint neighbors, i128 boundaries and beyond-i128 values retain the original general parse and typed failure behavior. An actual i64-MIN leaf is distinct from a negate application over positive 2^63, whose child retains parse and whose tree is not folded. Packages refused by the owner reader, including malformed-bound controls, remain refused. A changed literal body under the same valid structural key is compared with the expected admitted source body or checked shape at the authority boundary and is not credited as the original fixture; it is not claimed as a stale-key reader refusal. Any general integer leaf the reader admits with an ineligible spelling retains the original runtime canonical parse and typed `InvalidConstant` failure mapping, never the primitive constructor; defensive private-seam controls retain the same fallback. Against independently prepared parse-based direct-owner operands, generated comparisons and add/subtract/multiply/negate preserve mathematical results, result-domain refusals, full typed stopped outcomes, admitted charges, counters and every charge-denial prefix, including child-stop propagation, skipped-branch laziness and genuine BigInt continuation. Existing checked identities, domains and owner calls remain unchanged; the existing determinism, provenance and oracle-embedding requirements still apply. | Test |
| FR-014-AC-58 | When the exact scalar generator receives the four reader-admitted TC-187 U12 operation nodes for `2 m * 3 s`, `6 m / 2 s`, `2 m ^ 2` and `5 m / 5 m`, it derives and generates four `ir_confirmed` oracles. Executed with the original operands, they produce exact magnitudes 6, 3, 4 and 1 with FSV-identified compound units whose root terms are respectively `m*s`, `m*s^-1`, `m^2` and empty. No `compound_unit` result is refused as `ResultTypeMismatch`; their outcomes and charges retain FR-014-AC-52's FSV agreement. | Test (TC-024; FSpec TC-187 U12) |
| FR-014-AC-59 | A completed `2 m * 3 s` result recorded through `UnitScope::form` resolves as a compound quantity operand for a subsequent multiplication by `2 m`; the generated oracle returns exact `12` in FSV's identified `m^2*s` compound unit, with no operand-form refusal and no CG-created unit id. | Test (TC-024) |
| FR-014-AC-60 | A multiplication with an unrelated Integer result reaching CG's defensive form check refuses `ResultTypeMismatch` and emits no symbol. A plain quantity-typed parameter remains `RequiresBound` in Contract IR's bounds-required profile and generates no CG oracle; accepting a `compound_unit` result does not relax that refusal. | Test (TC-024) |
| FR-014-AC-61 | A reader-admitted exact `filament.op.quantity.convert` from `1 N_m` to the `compound_unit` target `kg*m^2*s^-2` (FSpec TC-187 U25, first step) derives an `ir_confirmed` conversion claim, retains that exact target type node id, and generates an oracle. With the corresponding caller-supplied FSV `IdentifiedUnit`, execution completes as exact `1` in that compound unit; recording the owner-supplied unit through `UnitScope::form` lets the second admitted exact conversion complete as `1 J`. Both outcomes, admitted charges and consumed counters equal direct FSV execution under U25's stated limits; no target id or metadata is invented from checked shape. A plain Decimal or Integer scalar target reaching CG's private defensive seam still refuses `OperandFormsNotDerivable` with no oracle and leaves an independent admitted conversion claim generated; a reader-admitted `carried_quantity` target follows FR-014-AC-62..65. | Test |
| FR-014-AC-62 | For each reader-admitted `filament.op.quantity.convert` into `scalar_type`/`carried_quantity`, derivation and generation produce an `ir_confirmed` conversion oracle and a claim retaining the exact target structural node id, admitted target unit, bounded Int, Decimal or Rational carrier domain, Decimal scale interval when applicable, and carrier rounding. The selected operation mode equals the target node's rounding; `nearest-even` is derivable for a Decimal or Int carrier and a Rational carrier uses `exact`. The oracle passes FSV the corresponding owner-constructed target unit and `QuantityTarget::Carried`; it does not replace the target with `QuantityTarget::Exact`, infer an unbounded target, or let a caller-selected rounding override the admitted mode. A mismatched mode or malformed carrier is refused by the Contract IR reader, not repaired by CG; a hand-built mismatched private-seam node produces a typed derivation refusal and no oracle, leaving a valid sibling intact. This criterion starts after reader admission (Contract IR IR-1351; FSpec FR-322-AC-301/302/382 and `CQ-W01`–`CQ-W19`). | Test |
| FR-014-AC-63 | Executing generated carried-conversion oracles on reader-admitted packages returns the same completed FSV conversion value and target unit as direct `convert_quantity`, preserving the distinct carried result type and any loss record: exact Decimal `25 cm` gives coefficient 25 at scale two in `m`; exact Int `2 m` gives 2; nearest-even Decimal `1 in` gives coefficient 3 at scale two with FSV's nonzero `DecimalLoss`; nearest-even Int `25 cm` gives 0 with its loss; exact Rational `25 cm` gives 1/4 and `-3 m` gives -3 within the stated domain. No Decimal or Integer completion is coerced into an exact kernel `Quantity`; Rational's exact magnitude retains its bounded carrier identity. Values, units and loss are asserted against FSpec TC-187 U16/U29 and `CQ-E02`, `CQ-E13`, `CQ-E17`, `CQ-E18`, `CQ-E21` and `CQ-E22` by reference, without copying those vectors. `CQ-E13` follows the owner disposition of FR-014-AC-65. | Test |
| FR-014-AC-64 | For a reader-admitted carried conversion, generated and direct FSV execution agree in typed stopped outcome, cause, absence of value, charge prefix and counters: under `exact`, `1 in` into the bounded Decimal scale-two carrier or bounded Int carrier refuses `inexact_conversion` at `convert` before target-domain; `250 cm` into `Decimal[-2, 2; 0, 0; exact]` refuses `inexact_conversion` before the out-of-domain check even though its exact value is also outside the carrier bounds; exact on-grid values outside Decimal or Int bounds refuse the respective `decimal_out_of_domain` or `integer_out_of_domain` after target-domain and before result-retain; nearest-even `13/5 m` to bounded Int rounds before its out-of-domain refusal; Rational `1 in`, `8 m` and `-4 m` refuse `rational_out_of_domain` after target-domain and never `inexact_conversion`. The oracle does not synthesize, reclassify or charge for these refusals (FSpec FR-142-AC-28/29/31; `CQ-E07`–`CQ-E09`, `CQ-E12`, `CQ-E14`, `CQ-E16`, `CQ-E19`, `CQ-E23`–`CQ-E25`). `CQ-E07`, `CQ-E08`, `CQ-E12` and `CQ-E14` follow the owner dispositions of FR-014-AC-65. | Test |
| FR-014-AC-65 | For each reader-admitted carried target, the generated oracle's complete, refused or incomplete outcome, ordered admitted charges, denied next charge and all consumed counters equal direct FSV `convert_quantity` at the same limits. Work limit four still gives U16's `inexact_conversion` after its four admitted work units; work limit one makes U17's out-of-domain Decimal case and U29's out-of-domain Int case incomplete at `unit.target-domain`; the huge Decimal scale bound gives U18's `decimal_digits` incomplete at that charge without materializing a retained coefficient; Rational `8 m` at work limit one is incomplete at target-domain. An `IllTyped` result before charge retains zero charges and unchanged counters. This agreement uses FSpec `CQ-E08`, `CQ-E10`, `CQ-E11`, `CQ-E15`, `CQ-E26` and FR-142-AC-28/29/31 by reference; IR-1351 owns admission of the original FSL-emitted packages before source-to-generated agreement is asserted. Six FSpec dispositions are excepted at the locked owners (`filament-exact` `a6968d9`, `filament-semantic-value` `18f522b`), which check `scale_expansion` and `decimal_digits` while placing a decimal or integer carrier; generated and direct execution agree and each stops with a value limit of bound 0: `CQ-E07` and `CQ-E08` on `scale_expansion` needing 2 (FSpec refuses `inexact_conversion`), `CQ-E11` on `scale_expansion` needing 4294967295 (FSpec stops on `decimal_digits`), `CQ-E12` on `decimal_digits` needing 3 and `CQ-E14` needing 1 (FSpec refuses), and `CQ-E13` on `decimal_digits` needing 1 (FSpec completes). Every other vector keeps its FSpec disposition. | Test |
| FR-014-AC-66 | For a strict-reader-admitted `filament.op.quantity.convert`, CG accepts a referenced `scalar_type`/`carried_quantity` source operand permitted by the owner operation contract, including the genuine FSL-emitted TC-187 U01 form, and derives and generates an `ir_confirmed` oracle. Source carrier, unit and rounding and the admitted exact or carried target identity and domain remain intact; execution uses the existing owner conversion contract without replacing a carried source with an unbounded or exact carrier. | Test |
| FR-014-AC-67 | Known red (IR-1566, QSL-2173): FSL refuses the whole package carrying a Float64 `=` (`FloatEqualityScheduleNotEmitted`), so the corpus-driven tests of this criterion listed in `spec/tests.md` fail until FSL emits float equality; the criterion is unchanged. For strict-reader-admitted `filament.op.ieee.numeric_equal`, `filament.op.ieee.total_order` and `filament.op.ieee.bit_identical` nodes, CG accepts the genuine FSL-emitted `expression`/`call` semantic form with the catalogued `call` body operator, including numeric equality emitted from `a = b` and each `filament::value::ieee::*` intrinsic. Existing reader-admitted binary-semantic-form fixtures with that same catalogued call operator remain supported. Derivation and generation retain operand order, float width, Boolean result, operation identity, laws and mode, and dispatch the selected owner IEEE operation. | Test |
| FR-014-AC-68 | Known red (IR-1566, QSL-2173): FSL refuses the whole package carrying a Float64 `=` (`FloatEqualityScheduleNotEmitted`), so the corpus-driven tests of this criterion listed in `spec/tests.md` fail until FSL emits float equality; the criterion is unchanged. Acceptance of these carried operands and IEEE call forms preserves the existing strict-reader and CG boundaries. Unadmitted operation/body pairings and reader-invalid arity, types, identity, laws or mode remain reader refusals. Admitted shapes, arity, operand/result types, unitless quantity literals and unsupported semantic forms that CG previously refused retain typed refusal, no oracle and supported-sibling isolation. A same-lowering-shape descriptor identity, law or mode mismatch retains the existing FR-014-AC-12 and FR-038-AC-3 behavior: where generation was permitted, its operation remains `CallerDeclared` and unconfirmed rather than gaining `ir_confirmed` provenance. This extension admits neither arbitrary call forms nor arbitrary scalar families as quantity operands and introduces no new descriptor-mismatch generation policy. | Test |
| FR-014-AC-69 | Known red (IR-1566, QSL-2173): FSL refuses the whole package carrying a Float64 `=` (`FloatEqualityScheduleNotEmitted`), so the corpus-driven tests of this criterion listed in `spec/tests.md` fail until FSL emits float equality; the criterion is unchanged. Qualification of AC-66 and AC-67 emits genuine FSL source through the public facade, passes its unchanged emitted bytes through the strict Contract IR reader, derives descriptors and generates, compiles and executes the resulting native scalar oracles. Tests assert completed conversion values and units and IEEE true and false values, including signed-zero and NaN cases that distinguish numeric equality, total order and bit identity according to the owner contract. Generated and direct owner executions agree in complete, refused or incomplete outcome, ordered admitted charges and consumed counters at the same limits, including a denied charge. Each defect's genuine-source test fails on the preceding lowerer and passes after the fix; native execution claims neither proof nor FSL value-authority agreement. | Test |
| FR-014-AC-70 | Each generated lazy And, Or and Implies scalar oracle accepts its right operand as a function of the caller's mutable exact Meter. A reached right operand runs exactly once on that same meter after any admitted caller prefix and before the single parent boolean result-retention charge. A left-decided result skips the right operand and retains only the parent result. A right Refused or Incomplete outcome propagates unchanged without parent result retention; parent-retention denial preserves the complete owner Incomplete record. No replacement meter, charge subtraction, replay or duplicate charge occurs. Eager decided-operand oracles are unchanged. | Test (TC-024) |
| FR-014-AC-71 | A compiled generated crate exercises lazy And, Or and Implies with both left values, actual metered owner Boolean equality on the right, and a nonempty admitted caller-meter prefix. Compared with an independently sequenced owner reference, it checks values or complete typed stops, ordered admitted charges and every consumed counter at generous limits and every denied next-charge boundary, including right-evaluation denial and parent-retention denial. Skipped right closures have zero invocations and charges; reached closures have exactly one invocation. The controls fail for the old no-meter right signature, a fresh right meter, eager skipped evaluation or omitted parent retention. These controls qualify CG owner agreement, while IR-842 owns FSL source-backed agreement. | Test (TC-024) |
| FR-014-AC-72 | For genuine FSL-emitted `filament::value::ieee::sqrt` and `filament::value::ieee::fma` calls, passed unchanged through Contract IR's strict reader, over parameters of the identity's float width with a result `float_rounding` bound `r` (the application's result type `Float32[r]` or `Float64[r]`, or a narrowing to it) equal to `operation.mode`, `derive_exact_scalar_items` returns an item for `filament.op.ieee.float32.sqrt`, `filament.op.ieee.float64.sqrt`, `filament.op.ieee.float32.fma` and `filament.op.ieee.float64.fma`, accepting the `expression`/`call` semantic form with the catalogued `call` body operator, one argument for `sqrt` and three for `fma`. | Test (TC-024) |
| FR-014-AC-73 | Generation for each item derived under FR-014-AC-72 marks its operation `ir_confirmed` with the identity, laws and mode read from the node. | Test (TC-024) |
| FR-014-AC-74 | Each of the four identities of FR-014-AC-72 maps to a descriptor naming its operation and width, and that descriptor maps back to the same identity; a `sqrt` descriptor does not map to an `fma` identity or the reverse, and a width does not map to the other width. | Test (TC-024) |
| FR-014-AC-75 | The generated `sqrt` oracle returns the value and flags of the owner's `evaluate_ieee(IeeeOperation::SquareRoot(a), rounding, meter)`, and the generated `fma` oracle returns those of `evaluate_ieee(IeeeOperation::FusedMultiplyAdd(a, b, c), rounding, meter)` with `a`, `b` and `c` in argument order and one rounding of `a * b + c`, under the descriptor's rounding. | Test (TC-024) |
| FR-014-AC-76 | For the same operands and the same caller `Meter`, the generated `sqrt` and `fma` oracles return the owner's ordered admitted charges, consumed counters and typed stops unchanged, including at every next-charge denial boundary. | Test (TC-024) |
| FR-014-AC-77 | Calling a generated `sqrt` or `fma` oracle with an `IeeeValue` of the other float width stops as the generated oracle's own `OracleStop::OperandWidth` (the rendered `expect_width` check, FR-014-AC-9) before any charge and leaves every consumed counter unchanged. | Test (TC-024) |
| FR-014-AC-78 | Derivation of an admitted `sqrt` or `fma` node whose mode differs from its `float_rounding` bound's rounding returns `mode_not_derivable`, and derivation of one with a missing, repeated or unreadable `float_rounding` bound returns the same `MissingBound`, `AmbiguousBound` or `UnreadableBound` refusal IEEE `add` returns. | Test (TC-024) |
| FR-014-AC-79 | A descriptor for a `sqrt` or `fma` operation presented against a node of a different shape (wrong semantic form such as `add`'s `binary` node, wrong body operator, wrong operand count, a different float width or a non-float operand, or a wrong result type) is refused at CG's defensive seam as `FormMismatch`, `BodyMismatch`, `OperandTypeMismatch` or `ResultTypeMismatch`, with no oracle; the Contract IR strict reader refuses wrong arity, a cross-width or non-float operand and a wrong `fma` result family as `ill_typed` or `operator-ineligible` before CG receives the package, and that refusal is tested at the Contract IR boundary and not claimed by CG. | Test (TC-024) |
| FR-014-AC-80 | `filament.op.ieee.from_exact`, `filament.op.ieee.to_rational`, `filament.op.ieee.float32.negate` and `filament.op.ieee.float64.negate` keep the `OperationNotDerivable` refusal. | Test (TC-024) |
| FR-014-AC-81 | Implemented (IR-854). `filament.op.integer.rem` is derivable like `filament.op.integer.mod`, with one difference: it carries exactly one `integer_division` law selecting its `DivisionProfile` (read as for `div`). Derivation of an admitted `rem` node returns a remainder descriptor carrying that profile and the node's integer domain, and the generated oracle calls `rt::divide(rt::DivisionProfile::<profile>, rt::DivisionMember::Remainder, left, right, &domain, meter)`. A zero divisor is `Undefined(DivisionByZero)`; a remainder outside the domain is `Refused(DivisionOutOfDomain { member: Remainder })`. An unnarrowed plain Integer result with finite operand bounds infers `[0, max(B - 1, 0)]` (Euclidean) or `[-max(B - 1, 0), max(B - 1, 0)]` (truncating, floor), under AC-21's rules and refusals. A missing law or two laws refuse `LawNotDerivable` naming the identity. `rem` leaves the refused-identity list (`tc_024_the_refused_catalogue_identities_have_no_family` drops it), and the descriptor and identity round-trip covers the new descriptor. Over a grid that includes `-7 rem 2` (`-1` truncating, `1` floor, `1` Euclidean), `-7 rem -2` (`-1`, `-1`, `1`), `i64::MIN rem -1` (`0`) and a zero divisor, the generated oracle's outcomes equal direct filament-exact `divide(.., Remainder, ..)` evaluation. Mutants: rendering `rem` as `modulo`, or with `DivisionMember::Quotient`, fail the grid. The underivable-sibling fixtures that use `rem` today (TC-024's refused-identity list, TC-033's FR-022-AC-11 sibling) move to an identity that is still refused. | Test (TC-024) |
| FR-014-AC-82 | The `value_validity` requirement record FSL emits for an application (a `claim` node of form `value_validity` whose `application` binding is that node and whose `result_bound` names a bound) is a statement about the node and not a use of its value. Where only that record and the narrowing conversions consume `x + 1` over `x: Int[0, 9]` narrowed to `Int[0, 10]`, the item derives and generates with the narrow's bound. A record naming a bound the narrowing conversions do not narrow to, and every other claim (a `verification_claim`, an invariant or a guard) that references the node, is a use the narrow does not bound: the item is refused as `AmbiguousBound`. This is the scalar path's own reading of the record; the routed path's `ResultBoundMismatch` agreement check (FR-022-AC-26) applies to the record a routed item carries and is unchanged. | Test (TC-024) |

## Dependencies

- **Upstream**: Contract IR
  FR-036/FR-038 (CheckedPackage V2 lowering), Contract Runtime FR-007 (exact
  scalar operators), FSpec FR-142 (quantity unit algebra), FR-146 (quantity
  division obligations) and FR-196.
- **Shared CG comparison lowering**: [FR-008](../../strategy/functional/FR-008-bound-domain-strategy-admission.md)
  uses the same planned `lower_typed_integer_comparison` unit for its selected V2 strategy oracle;
  FR-008-AC-7 and AC-8 verify cross-path results and one CG lowering function.
- **FSL value authority**: no lane evidences agreement of these TC-187 vectors with the FSL value authority today. filament-integration IR-669 owns a Contract Runtime against FSL composition (Contract Runtime FR-007-AC-5, TC-022); generated-oracle against FSL agreement is owned by filament-integration IR-842, not by CG. FR-014-AC-47 keeps CG's own artifacts from claiming it.
- **FSL boundary constraint**: the FSL arch-lint T12-A allows CG only the `fsl-replay` facade and `fsl-package` (for `ObligationIdentity` and the other types that layer owns). `fsl-package` has no evaluator, and the `fsl-replay` facade exposes no evaluator that reports the outcome, admitted charges and consumed counters (with each single-charge denial) that FR-014-AC-37 compares. It has no quantity evaluator and none for integer comparisons or Boolean connectives as operators: `replay_operator_parity` covers integer add, subtract, multiply and negate and reports consumed counters, while `replay_value_parity` and `replay` run a whole non-Boolean function or Boolean predicate at its bindings (measured at the FSL revision Cargo.lock locks). That is why the Boolean and integer `eq`/`ne` corpus of FR-014-AC-37 has no FSL value-authority leg in CG: the leg is outside CG's boundary, owned by filament-integration IR-842, and not claimed by CG. IR-669 owns the Contract Runtime against FSL composition.
- **Downstream**: [TC-024](../matrix/TC-024-exact-scalar-oracles.md),
  [FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md).
