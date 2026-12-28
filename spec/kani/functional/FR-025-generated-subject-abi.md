---
id: FR-025
title: "Bind each generated harness argument to its parameter, domain and Rust type"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: depends_on
  - target: ix://agent-ix/filament-specification/AD-016
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-013
    type: references
  - target: ix://agent-ix/filament-contract-codegen/ADR-004
    type: references
---
# FR-025: Bind each generated harness argument to its parameter, domain and Rust type

## Description

When the code generator emits an [FR-015](./FR-015-bounded-kani-obligations.md) harness, it shall
emit the harness's symbolic bindings by expanding the obligation identity's logical
`arguments`, which ascend by parameter identifier, according to each family's row below.
Each logical argument names its original parameter node id and declared domain. Each physical
binding has the Rust type and component role its row states, and reconstruction reaches the
complete-V1 oracle without loss. Boolean and bounded-integer arguments retain their existing
one-argument/one-binding order; the planned bounded-Rational row has two ordered bindings for
one logical argument.

The scalar V2 postcondition result is separate from the drawn arguments. A scalar postcondition
that calls user code needs the linked operation and receiver bindings from FSL.

The ascending order, the binding to a parameter node id and declared domain, and lossless widening
are what AD-016 arrow 5 and FSL ADR-013 O-25 decide. The Rust-type table, the by-reference state
argument and the frame disposition are
[ADR-004](../../decisions/ADR-004-generated-subject-abi-open-decisions.md)'s decisions. A family
gets a row in the table only when its witness decodes into the complete-V1 value type without loss.

## Inputs

- The obligation's argument bindings and their IR `bounded_domain` bounds (FR-015).
- The parameter node id of each argument in the admitted package.
- For a scalar V2 postcondition, the admitted operation anchor and its
  effective signature, including the optional result and ordered parameters (FSpec FR-341 and
  FR-342).

## Outputs

- A harness whose `kani::any()` calls equal its persisted physical binding order, obtained by
  row-specific expansion of the identity's ascending logical arguments.
- Argument bindings that each carry their parameter node id and declared domain.
- For a scalar V2 postcondition, a linked method call whose produced Rust result
  has the declared supported type and whose domain is checked after the call.

## Behavior

- The generator shall order an identity's logical `arguments` ascending by parameter identifier.
- When emitting an argument, the generator shall emit the row's ordered primitive calls in that
  argument's position: one call for Boolean or bounded integer; numerator then denominator for
  the planned bounded-Rational row. Its persisted physical schema has exactly that call order.
- Each argument binding shall name the node id of the parameter it binds and that parameter's
  declared domain.
- If a binding names no parameter of the selected function, or a parameter of that function has no
  binding, then the generator shall refuse the obligation with a typed reason and emit no harness.
- The generator shall bind each argument by the Rust type its family's row states:

  | Family | Symbolic argument type | Value the oracle reads |
  |---|---|---|
  | Boolean | `bool` | the same `bool` |
  | Bounded integer | `i64`, assumed inside its declared domain | `rt::Integer::from(i64)`, passed to the oracle by reference |
  | Bounded Rational (planned [FR-046](./FR-046-rational-function-predicate-harnesses.md) predicate slice and the FR-050 carried-quantity leaf only) | two `i64` calls: numerator then denominator, inside the original inclusive component domains and constrained by owner canonical roundtrip | one owner `Rational::new(Integer::from(n), Integer::from(d))` value for the original parameter |
  | Bounded Decimal (planned [FR-051](./FR-051-decimal-scalar-harnesses.md) scalar operations and the FR-050 carried-quantity leaf only) | two `i64` calls: coefficient then scale, the retained representation, constrained by owner `DecimalType::contains` over scales `0..=scale_max` (including the owner's result form, e.g. 50 in `Decimal[0,100;0,2]` as `(5000, 2)`, whose raw coefficient may exceed `[coefficient_min, coefficient_max]`); the lifted bound `max(\|lo\|,\|hi\|) x 10^(scale_max - scale_min)` must fit `i64`, else the item is `unsupported` | one owner `Decimal::new(Integer::from(c), s)` value for the original parameter |
  | Bounded IEEE float (planned [FR-053](./FR-053-float-scalar-harnesses.md) scalar operations only) | one `i64` call per operand, the bit pattern: `float32` constrained to `0..=0xFFFF_FFFF`, `float64` every `i64` reinterpreted as `u64`; no other constraint, so every NaN, zero, subnormal and infinity is reachable once | one owner `IeeeValue` per parameter, `binary32(bits as u32)` or `binary64(bits as u64)` |
  | Bounded Text (planned [FR-052](./FR-052-text-scalar-harnesses.md) scalar comparisons only) | `i64` calls: the byte length, then the payload bytes packed eight to a little-endian word for exactly C bytes (C the carrier capacity), length in `0..=C`, bytes at and after the length zero, prefix valid UTF-8, retained sequence admitted by the declared `TextType` through the carrier's loop-free length check; the payload-byte bound must not exceed C, else the item is `unsupported` | one owner `Text` per parameter, built by the carrier from that payload and its declared `TextType` |
  | Enum operand (planned [FR-049](./FR-049-enum-scalar-harnesses.md) comparison row only) | one `i64` call, assumed in `0..member_count` of the declaration | the owner checked member at that declared position |
  | Arity-0 union operand (planned FR-015-AC-154 `case` scrutinee row only) | one `i64` call, assumed in `0..member_count` of the union declaration | the member at that declared position |
  | Carried-quantity leaf (planned [FR-050](./FR-050-quantity-scalar-harnesses.md) scalar operations only, as the source of a `filament.op.quantity.convert` operand) | the carrier's physical bindings, in order: an `Int[..]` carrier one `i64` inside `[lo, hi]`; a `Decimal[..]` carrier the Decimal row's coefficient then scale, constrained as that row states (the raw coefficient may fall outside `[lo, hi]`; the lifted bound must fit `i64` and the scale `u32`); a `Rational[..]` carrier the Rational row's numerator then denominator, each inside its component range; the item is `unsupported` when an `Int[..]` endpoint, a Decimal lifted bound or scale, or a Rational component endpoint does not fit; the unit is fixed, never a binding | one owner carried quantity per leaf parameter, built through K-EXACT-quantity (IR-1443) and paired with its fixed source unit |

- If an argument's family has no row in that table, then the generator shall account the
  obligation `unsupported` with a typed reason naming the family and emit no harness.
- When a linked operation obligation reads state, the generator shall retain
  the prestate, construct a separate value of the linked Rust receiver type,
  and pass that receiver by `&mut self` to the linked method. The admitted model
  determines field coverage and draw order.
- The generator shall widen an `i64` argument into `rt::Integer` without narrowing, wrapping or
  saturating, including at `i64::MIN` and `i64::MAX`.
- If an argument's domain has no declared finite bound, then the generator shall emit no harness
  for the obligation, rather than narrowing the domain implicitly. That disposition is
  `requires-bound` at settlement ([FR-019](../../routed/functional/FR-019-capability-settlement.md)).
- If an obligation is a frame obligation, then the generator shall account it `unsupported` with a
  typed reason and emit no harness.

### Scalar V2 postcondition produced result

Before lowering a scalar V2 postcondition, CG SHALL resolve the admitted operation anchor's
context and operation name and read the complete effective signature with
`CheckedPackageV2::model_operations(context, 65_536)`. The fixed `65_536` work-unit provision
applies to each complete signature read; it is not a caller-supplied narrowing or proof bound.
CG SHALL select exactly the operation named by that anchor and pair FSpec FR-341's aggregate
binders in order: `self`, a `result` binder exactly when the signature declares a result, then
the signature's parameters in their declared order. An absent, ambiguous, unavailable or
work-exhausted signature, or a mismatched binder role, type or order, SHALL refuse the scalar
item with a typed reason and no harness. A refused `model_operations` read SHALL retain its
`CheckedOperationReadError` code, context, charged work and limit; no partial signature is used.

For a supported scalar result, the linked Rust method returns `bool` for a declared Boolean
result or a signed integer for a declared bounded Integer result whose inclusive endpoints fit
`i64`. The shared resolver determines the Rust width. A method with no declared result returns
`()`. A result with no available finite domain,
an Integer result whose endpoint lies outside `i64`, or a result family with no supported row
SHALL be accounted with a typed refusal and no scalar harness. These result types do not add a
logical `arguments` entry or a `kani::any()` draw: the `result` binder is the value produced by
the subject call, never an argument passed to that call.
The FR-015-AC-119 implication control declares a Boolean operation result and uses the `bool`
row; its subject result remains observable by an independent expectation assertion. It does
not use the no-result `()` row.

After the method call and before the clause assertion, the harness checks an Integer result's
admitted inclusive domain using `i128` before converting the value for the clause. The `bool`
return type enforces the declared Boolean domain. The clause receives the exact produced value.
When a native state-reading clause equates a Boolean result with a checked expression, the
harness evaluates that expression using the prestate, produced state and parameters it reads.
The result comparison consumes the method's return and the independently evaluated expectation.
FR-015's final cover follows the result-domain and clause assertions. The collection result path
retains its own ABI.

### Bounded-Rational grouping and lossless witness contract (planned IR-258)

For the FR-046 row, a logical Rational argument is one real admitted function parameter,
not two invented integer parameters. When emitting this argument, the generator SHALL persist
its original parameter/source identity, complete Rational domain and both physical bindings,
with distinct identifiers, primitive `i64` types, original component bounds and explicit
numerator/denominator roles and positions. Logical arguments retain ascending parameter-id
order; expansion within each Rational argument is numerator then denominator. Existing
Boolean and integer argument ordering, widths and values are unchanged.

When decoding this row, CG SHALL validate the physical schema and both original I64 playback
entries before reconstructing one semantic Rational per parameter, as specified in FR-046's
physical ABI and witness contract. A missing, repeated, foreign, role-swapped or domain-conflicting
component binding is a typed schema refusal with no replayed failure. A malformed entry or
noncanonical pair is refused without normalization into a replacement witness. Witness byte
limits apply to the retained transcript; value-count limits count the physical entries before
reconstruction, including both entries of every Rational argument. No semantic grouping hides
an entry from either limit.

When this row's complete generation, lossless decoding or public owner replay capability is
unavailable, CG SHALL account that item as typed `unsupported` with no harness. This planned
row is a required implementation contract, not evidence that these capabilities already exist.
The row adds no support for other Rational body shapes, unbounded domains or finite component
bounds outside signed-i64 capacity; missing bounds retain `requires-bound`.

### Composite leaf bindings (planned IR-806)

For a composite shadow, the drawn primitive leaves are arguments; the composite is not itself a
machine argument. This preserves AC-7 and FR-015 AC-70. When such a harness is emitted, the
generator shall persist each drawn leaf's original operand/parameter node identity, typed path,
declared leaf domain and primitive draw type, together with the owning composite declaration and
presence/member/slot controls needed to reconstruct it. Paths distinguish record fields, tuple
positions, union members, option presence/payload and collection element occurrences. Binding
order is original parameter node id then leaf path, matching actual symbolic calls. Literal
operands retain their original node/value and singleton domain and have no unconstrained draw.
No fabricated parameter binding stands in for a literal-only claim.

If a path names no declared leaf, repeats a draw position, omits a required drawn leaf or conflicts
with its original domain/type/presence control, then the generator shall refuse with a distinct
typed reason and emit no harness. Reconstruction and canonical admission are owned by
[FR-033](../../replay/functional/FR-033-composite-parity-replay-binding.md). This binding contract
adds no unsupported-family machine ABI or implicit integer narrowing.

### Shared proof program physical slots (IR-1451)

For a proof item prepared through the shared proof program, Codegen shall bind the original
sites to their selected physical representations. One indexed manifest shall fix the primitive
draw type, valid active values and activation condition at each position. Emission and playback
shall use these same positions. An inactive slot shall be zero or false and shall bypass its
active domain. An activation condition shall refer to an earlier slot in the same representation
and shall require that its controller is active. A finite material capacity shall be checked before
allocating slots. It shall apply only to finite executable coverage.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-025-AC-24 | The shared physical manifest records each slot's primitive type, active domain and activity in draw order. Playback refuses a missing or additional slot, the wrong primitive, an out-of-domain active value, a nonzero inactive value, or a controller outside the earlier slots of its representation. Finite sizing overflow and denied allocation refuse before any material or draw is published. | Test |
| FR-025-AC-1 | For every harness kind, emitted `kani::any()` bindings in source order equal the persisted physical schema obtained by row-specific expansion of the identity's logical `arguments`, which ascend by parameter identifier. Existing Boolean/integer one-binding expansion is unchanged; the planned Rational row expands each original parameter as numerator then denominator. | Test |
| FR-025-AC-2 | Every argument binding in a persisted identity names its original parameter node id and declared domain. Each planned Rational component also retains its role, position and own original bounds within that one parameter's complete Rational domain. | Test |
| FR-025-AC-3 | A Boolean argument is a `bool` that reaches the oracle unchanged, and a bounded-integer argument is an `i64` that reaches the oracle as `rt::Integer::from` of that value. The values `i64::MIN`, `-1`, `0`, `1` and `i64::MAX` each reach the oracle equal to their mathematical value. | Test (TC-036) |
| FR-025-AC-4 | An argument whose domain has no declared finite bound yields no harness and is never narrowed to a machine range. | Test (TC-036) |
| FR-025-AC-5 | A frame obligation is accounted `unsupported` with a typed reason and no harness. | Test (TC-036) |
| FR-025-AC-6 | A binding that names no parameter of the selected function, and a parameter of that function with no binding, are each refused at generation with a typed reason and no harness. | Test (TC-036) |
| FR-025-AC-7 | An argument with no applicable row (decimal outside the planned FR-051 row, IEEE outside the planned FR-053 row, text outside the planned FR-052 row, enum outside the planned FR-049 row, union outside the planned FR-015-AC-154 row, composite, collection, function, quantity outside the planned FR-050 row, or Rational outside the planned FR-046 row) is accounted `unsupported` with a typed reason naming its family/capability, and no harness is emitted. The planned Rational row does not authorize a harness without its lossless decoding and public replay prerequisites. | Test |
| FR-025-AC-8 | A harness over a linked state-reading operation retains the prestate, initializes the linked Rust receiver from that state, and calls the linked method with `&mut self`. The harness reads the produced values from that receiver after the call. | Test (TC-036) |
| FR-025-AC-9 | PARTIAL (IR-806 PR-2; refs `tc_048_every_supported_identity_records_node_path_kind_and_bounds_that_pass_the_binding_check`, `tc_048_a_missing_duplicate_unknown_or_conflicting_leaf_refuses_with_a_typed_reason`, `tc_048_the_generated_source_draws_the_identity_leaves_in_order_and_a_reordered_draw_refuses`, `tc_048_two_parameter_names_for_one_node_refuse_generation_with_no_harness`, `tc_048_generation_refuses_a_source_whose_draws_disagree_with_the_identity_in_call_order` (a crate-internal test in `src/kani/generate/shadow/tests.rs`), `tc_048_an_identity_with_two_literal_operands_draws_nothing_and_matches_only_a_source_that_draws_nothing`, `tc_048_literal_operands_keep_their_pinned_identity_and_are_never_drawn` and the installed-backend `tc_048_installed_kani_playback_of_a_falsified_mutant_decodes_and_rebuilds_both_operands`; union members are not built, because the shadow family refuses a union with `ShadowFamilyNotBuilt` and no union leaf is drawn). Every emitted composite shadow leaf binding retains its original parameter node, typed path, kind, declared and drawn bounds in symbolic call order; the identity records which parameter node or literal stands at each operand position, and each literal leaf's operand position, path, kind and pinned value. Option presence and optional-slot state are distinct leaf kinds, and a payload leaf is drawn only when its presence or state admits it. `check_leaf_bindings` derives the leaves a shape must have from the identity's own declaration closure and refuses a missing, duplicate, unknown, conflicting (kind, declared or drawn bound, pinned value) or out-of-order leaf with a typed reason (leaves of one parameter are contiguous), and `check_leaf_call_order` refuses a generated proof whose `kani::any` draws differ from the identity's leaves in name, order or primitive type, and a proof source that does not parse or lacks the proof function with its own typed reason; generation runs both and yields no harness on a refusal. Literal operands draw nothing and retain their pinned value. Public reconstruction (`reconstruct_composite_operands`) rebuilds both operands from a playback through these records (FR-033-AC-5). | Test |
| FR-025-AC-10 | PLANNED (IR-258). Every supported FR-046 Rational argument has exactly two ordered I64 physical bindings grouped to its one original parameter, complete domain and canonical value. Actual playback decodes losslessly with existing I64 width/comment checks and physical byte/value-count caps, then reconstructs and submits exactly one canonical owner Rational per parameter. Missing, duplicate, foreign, role-swapped or bound-conflicting schema, malformed entries, noncanonical pairs and over-limit witnesses refuse at their responsible typed boundary; no alternate normalized witness is replayed. Existing Boolean/integer controls remain unchanged. | Test |
| FR-025-AC-11 | Implemented (IR-948; refs `fsl_result_binder_is_an_oracle_input` and `fsl_result_oracle_reads_the_referenced_parameter_and_result` of tests/it/kani_obligations_state_frame.rs, and in src/kani/generate/clause/v2.rs `refused_complete_census_keeps_its_original_typed_work_record`, `every_unavailable_or_ambiguous_read_keeps_its_typed_record` and `binder_role_type_and_order_mismatches_refuse_before_harness_lowering`; the read uses the fixed 65_536 provision of `lower`, which takes no caller value). A scalar V2 postcondition's operation anchor selects one complete effective `model_operations(context, 65_536)` signature; its binders match `self`, optional `result`, then declared parameters in order. An unavailable, ambiguous, work-exhausted or mismatched read gives a typed refusal with no harness, retaining the read's code, context, work and limit when the read itself refuses. No caller value changes the fixed work provision or supplies a partial signature. | Test (TC-036) |
| FR-025-AC-12 | The linked scalar postcondition method returns `bool`, a signed integer for a bounded Integer with endpoints in signed `i64`, or `()` for an operation with no declared result. An unsupported or unavailable result domain gives a typed refusal. The harness obtains the result from the method call without a corresponding draw or argument entry. | Test (TC-036) |
| FR-025-AC-13 | After the linked method returns, the harness checks an Integer result's declared domain in `i128` and gives the clause the exact returned value. An out-of-domain result falsifies the domain assertion. A native state-reading clause that equates a Boolean result with an expression compares that return with the independent expectation after the state and parameter bindings are available. The healthy return satisfies the comparison and a changed return falsifies it. The cover follows the assertions. Earlier installed-Kani result controls are recorded in [IR-917 playback](../../../docs/qualification/ir917-kani-playback.md). | Test (TC-036) |
| FR-025-AC-14 | PLANNED (IR-1438). Every supported FR-049 enum operand has exactly one `i64` physical binding grouped to its original parameter, declaration, ordered member list and index bounds. Playback decodes with the existing I64 width/comment checks and caps, then maps an in-range index to the declaration's member; an out-of-range, missing, duplicate or foreign binding refuses with a typed reason and no replay. Existing Boolean/integer controls remain unchanged. | Test (TC-036) |
| FR-025-AC-15 | PLANNED (IR-1440). Every supported FR-051 decimal operand has exactly two ordered `i64` physical bindings (coefficient, scale) grouped to its original parameter, `decimal_range` domain and retained representation. Playback decodes with the existing I64 width/comment checks and entry and byte caps, validates the scale and `DecimalType::contains`, then submits one unnormalized `WitnessValue::Decimal` per parameter. Missing, duplicate, foreign, role-swapped or domain-conflicting schema, malformed entries and out-of-domain pairs refuse with a typed reason and no replay. Existing Boolean/integer controls remain unchanged. | Test (TC-036) |
| FR-025-AC-16 | PLANNED (IR-1441). Every supported FR-052 text operand has ordered `i64` physical bindings (the byte length, then the payload words) grouped to its original parameter, `text_bounds` domain and capacity C. Playback decodes with the existing I64 width/comment checks and entry and byte caps, validates the length, the zero padding, the UTF-8 prefix and the retained sequence's admission by the declared `TextType`, then submits one `WitnessValue::Text` per parameter. Missing, duplicate, foreign, role-swapped or domain-conflicting schema, malformed entries and out-of-domain payloads refuse with a typed reason and no replay. Existing Boolean/integer controls remain unchanged. | Test (TC-036) |
| FR-025-AC-17 | PLANNED (IR-1442). Every supported FR-053 float operand has exactly one `i64` physical binding (the bit pattern) grouped to its original parameter, width and any `float_rounding` pin. Playback decodes with the existing I64 width/comment checks and entry and byte caps, validates a `float32` value within `0..=0xFFFF_FFFF` and reinterprets a `float64` value as `u64` without a checked conversion, then submits one `WitnessValue::Float32(u32)` or `WitnessValue::Float64(u64)` with the exact bits per parameter, so a NaN keeps its sign and payload. Missing, duplicate, foreign, role-swapped or width-conflicting schema, malformed entries and an out-of-range `float32` value refuse with a typed reason and no replay. Existing Boolean/integer controls remain unchanged. | Test (TC-036) |
| FR-025-AC-18 | PLANNED (IR-1497, IR-1443). Every supported FR-050 carried-quantity leaf has the ordered `i64` physical bindings of its carrier (one for `Int[..]`, coefficient then scale for `Decimal[..]`, numerator then denominator for `Rational[..]`) grouped to its original parameter, carrier domain and fixed source unit; no binding is created for the converted operand. Playback decodes with the existing I64 width/comment checks and entry and byte caps, validates each component as its carrier's row states (`[lo, hi]` for `Int[..]`, the Decimal row's `DecimalType::contains` check, the Rational row's ranges and canonical form), then submits one owner carried quantity per leaf parameter. Missing, duplicate, foreign, role-swapped or domain-conflicting schema, malformed entries, components outside their carrier's row constraints refuse with a typed reason and no replay; an endpoint that does not fit is `unsupported` with no harness. Existing Boolean/integer controls remain unchanged. | Test (TC-036) |
| FR-025-AC-19 | PARTIAL: the exact linked i64 parameter, ordered member identity and typed B playback pass on an admitted nominal nullary union. The independent malformed-replay matrix remains open. Every supported arity-0 `union` operation parameter of a `filament.op.control.case` scrutinee (FR-015-AC-154) has exactly one `i64` physical binding grouped to its original parameter, declaration, ordered member list and index bounds `0..member_count`, and reaches the subject as that `i64` index. Playback decodes with the existing I64 width/comment checks and caps, then maps an in-range index to the declaration's member; an out-of-range, missing, duplicate or foreign binding refuses with a typed reason and no replay. Existing Boolean, integer and enum controls remain unchanged. Its persisted identity bytes and proof-source seal inputs remain unchanged for this nullary form. | Test (TC-036) |
| FR-025-AC-22 | A payload-bearing input union uses one fixed physical sequence expanded from FR-025-AC-1's logical arguments in ascending parameter-identifier order: for each union argument, one `i64` member index, then all payload slots by member declaration order and component order. Each slot's authenticated canonical schema binds its original parameter node/slot, union declaration, member and component ordinal/path, primitive type, and active domain. At generation/seal construction, the producer validates generated draw identifiers, primitive types and exact order against this schema and checks every slot's member arity/domain against the admitted `CheckedPackageV2`; argument groups are passed to a linked subject in signature order by resolving parameter-node identity, independently of physical draw order. All physical slots are drawn for every tag for the sealed decoder's exact-count contract. The active member's Boolean slots are assumed Boolean and its integer slots are assumed within that member's inclusive domain. Inactive Boolean slots are assumed `false` and inactive integer slots `0`; these inactive canonical constraints bypass inactive members' active-domain bounds. Playback has only an ordered vector of values, not per-draw names: the authenticated schema assigns each value to a slot by position. The decoder checks exact count, primitive representation at each position, tag range, selected active component domains and inactive canonical values, then reconstructs `WitnessValue::Union.components` in checked order. Those raw positional values can reveal missing/extra count, incompatible primitive type, invalid tag, active out-of-domain value or noncanonical inactive value and return a typed refusal with no replay. A same-type, same-domain value permutation is indistinguishable from different values at those positions and is interpreted positionally. Duplicate/foreign/reordered draw identifiers are producer/source-schema defects, detected before sealing by comparing generated source order with the authenticated canonical schema; they are not claimed detectable from raw playback. During replay, `has_valid_provenance` must authenticate the public identity, record and source against the private generation seal before the decoder trusts this schema; changed or detached layout metadata therefore fails closed before playback is interpreted. The producer creates no metadata-free payload identity: checked nonnullary arity requires a complete matching sealed layout. A legacy metadata-free group is accepted only on its old nullary path, whose producer admitted no payload cases; malformed, detached or contradictory new metadata fails closed. Payload metadata is omitted when empty, preserving byte-for-byte nullary group/record serialization, seal inputs and one-index playback. | Test (TC-036, replay) |
| FR-025-AC-23 | For a linked postcondition whose checked `result` binder has union type, the harness calls the selected subject once and cases over the exact returned Rust union value. It does not draw a replacement tag or payload for `result`; the independent clause expectation consumes that actual returned value in a separate binding. The link records and validates the result declaration and ordered payload layout against the selected operation signature. A missing or ambiguous result binding, wrong returned declaration/member/component, unsupported payload leaf or unavailable Rust union representation refuses with a typed reason and no harness. An out-of-domain returned component falsifies a generated domain assertion; a return mutant that changes a selected tag or payload is falsified by the clause comparison. | Test (TC-036) |

## Dependencies

- **Upstream**: [FR-015](./FR-015-bounded-kani-obligations.md), whose harnesses this ABI binds.
- **Downstream**: [FR-024](../../replay/functional/FR-024-counterexample-envelope-intake.md),
  [FR-016](../../replay/functional/FR-016-witness-native-replay.md),
  [TC-036](../matrix/TC-036-generated-subject-abi.md).
