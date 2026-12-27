# IR-1773 Decimal and Boolean ordered-set admission

Titan `r44891` compiled and ran both exact admission controls at Codegen
`9d7f64ad7315568f92dd404303bcd2b637cddb8e`, with FSL `c1624862` and
Contract IR `2e652516`. Both controls stopped before the installed
backend. These are admission findings. The observed scope peak of
3,961,458,688 bytes includes compilation of the Codegen test binary.

Both producer defects are fixed in FSL `862cf3529322`. The FSL tests
emit both source fixtures and admit the packages through the strict IR
reader. Titan `r44957` passed all 32 focused tests, including both
regressions. The Codegen qualification controls still need the shared
FSL pin and installed route. [FSL #6891](https://github.com/agent-ix/filament-spec-language/pull/6891)

## Boolean ordered set

The original selected predicate is
`exists(flag in deref(input).flags: flag != false)`. The model declares
`flags` as a required Boolean field with ordered, unique multiplicity
`2..2`. The emitted `collection_bounds` body retains both integer
bindings. Its structural path includes the text `min/2/max` and omits
the second `2`.

At the pinned FSL revision, `retains_bound_text` in
`fsl-semantics-check/src/check/lowering.rs` retains repeated bound text
for `integer_range` and `decimal_range`.
The `collection_bounds` form uses the text-deduplicating walk. Contract
IR's `MemberType::node_id_in` builds a structural path containing both
limit positions, including two occurrences of `2`. The selected member
projection therefore refuses with `IllTyped/OperatorIneligible` at
`/semantic_graph/nodes/17/body/result_type`.

The FSL fix retains both bound texts in the `collection_bounds`
structural ID. The original installed healthy and duplicate-witness
controls remain required on the new route, with the Boolean element
type and ordered uniqueness preserved.
The captured package SHA-256 is
`65acb2b217014d29ead8eacb85b33f0734e69c865193d03976408258362887a0`.

## Full-width Decimal multiplication

The source uses the complete signed i128 coefficient interval at scale
zero with exact placement. It selects a Boolean value claim about the
product of two operands in that domain.

In `r44880` the original `let` form passed source and strict package
admission. Codegen stopped on `filament.op.control.let` with
`V2ClauseControlNotSupported(LetValueNotNativeScalar)`. The shared
lowerer needs the actual admitted Decimal carrier through the local
binding.

In the equivalent inline form, the checked equality refers directly
to the `filament.op.decimal.mul` application. The emitted term contains
no conversion application. The corresponding equality-decision row
retains a left-side `conversion_target` equal to its `source_type`.
The writer in `fsl-package-write/src/emit.rs` includes that target
from the authored operand plan even when the effective argument
is directly the product.
Contract IR derives the expected conversion from the actual argument
term and refuses with `InvalidPackage/InvalidValue` at
`/checked_term_data/equality_decisions/0/left/conversion_target`.
The FSL fix derives the sidecar from the effective emitted conversion.
Measuring backend cost still requires the shared Decimal lowering.
The captured package SHA-256 is
`bc2b5598dd70abc29939ad09ee3fd93f591921dd2831a249ac0141fb755e6480`.

The retained qualification test uses the admitted `let` form. Set
`IR1773_FULL_WIDTH_DECIMAL` when selecting that ignored test. The
archived `r44891` fixture contains the inline source for reproducing its
separate admission defect. The admission tests retain the original
source and package bytes in `IR1773_ADMISSION_EVIDENCE_DIR` when
admission refuses. The ordered-set test also retains the original domain
document.

Titan `r45533` confirmed the `let` refusal on Codegen
`34b28ef4f05c818b537af842388d5b9a6ea77210`. FSL source compilation and
strict package admission passed. Checked generation refused the `product`
binding with `V2ClauseControlNotSupported(LetValueNotNativeScalar)`.
The fixture emitted no harness and launched no Kani process, so it yielded
no proof verdict or resource measurement.

The IR-1526 row for `filament.op.decimal.mul` on the full signed i128
coefficient interval at scale zero and exact placement remains unqualified.
That row is blocked by production representation and lowering in IR-1451.
[IR-1526 row disposition](https://linear.app/agent-ix/issue/IR-1526#comment-5e1ca458)
