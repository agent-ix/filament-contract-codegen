# IR-1773 machine agreement baseline

Codegen `47652cb2` binds Exact `b9f306dd` and the
`e0ce4ffc` checked-operation catalog. The existing generator has a
machine expression for these 18 catalog operations. The table below
records the source of each existing obligation. Fresh installed
agreement and the production links belong to the validated shared
`AgreementRow`.

The renderer is `crates/core/src/core/machine.rs`.
`proofs/agreement/build.rs` emits the selectors, assertions and covers
from the old proof table and the helpers in `proofs/agreement/src/lib.rs`.
The helpers fix the integer bound at 128 bits, the other Exact value
bounds at 64 and workspace storage at 16 MiB. For the arithmetic rows,
a completed result must equal the
machine value inside the drawn result interval. Outside that interval
the reference must return `IntegerOutOfDomain`. Each arm is covered.
The Boolean result rows cover both truth values. The installed driver
uses the legacy 600-second limit and checks regular Kani output. That
driver's receipts require fresh runs through the 300-second shared
route for current qualification.

| Checked catalog identity | Subject of the existing source fixture | Reference called by the fixture | Selector | Explicit mutant in this baseline |
| --- | --- | --- | --- | --- |
| `filament.op.integer.add` | i128 operands, representable sum, arbitrary inclusive result interval | Admitted native non-division Add | `add` | `bad_add` |
| `filament.op.integer.sub` | i128 operands, representable difference, arbitrary inclusive result interval | Admitted native non-division Subtract | `sub` | Pending |
| `filament.op.integer.negate` | i128 operand above MIN, arbitrary inclusive result interval | Admitted native non-division Negate | `negate` | Pending |
| `filament.op.integer.mul` | Signed i64 operands, signed i64 product, arbitrary inclusive result interval | `evaluate_native_integer_multiply_i64` | `mul` | Pending |
| `filament.op.integer.lt` | All signed i128 pairs, Boolean result | Native integer ordering / Less | `lt` | `bad_lt` |
| `filament.op.integer.le` | All signed i128 pairs, Boolean result | Native integer ordering / LessOrEqual | `le` | Pending |
| `filament.op.integer.gt` | All signed i128 pairs, Boolean result | Native integer ordering / Greater | `gt` | Pending |
| `filament.op.integer.ge` | All signed i128 pairs, Boolean result | Native integer ordering / GreaterOrEqual | `ge` | Pending |
| `filament.op.integer.eq` | All signed i128 pairs, Boolean result | Native integer equality | `eq` | Pending |
| `filament.op.integer.ne` | All signed i128 pairs, Boolean result | Negated native integer equality | `ne` | Pending |
| `filament.op.numeric.convert` | i128 identity, both signed extremes | `Integer::from` before and after the machine expression | `convert` | `bad_convert` |
| `filament.op.numeric.narrow` | i128 value and arbitrary inclusive target interval | Exact addition of zero with checked result placement | `narrow` | `bad_narrow` |
| `filament.op.boolean.eq` | Two completed Boolean operands, Boolean result | Native Boolean equality | `boolean_eq` | Pending |
| `filament.op.boolean.ne` | Two completed Boolean operands, Boolean result | Negated native Boolean equality | `boolean_ne` | Pending |
| `filament.op.boolean.and` | Two completed Boolean operands, Boolean result | `evaluate_boolean` / And | `boolean_and` | `boolean_bad_and` |
| `filament.op.boolean.or` | Two completed Boolean operands, Boolean result | `evaluate_boolean` / Or | `boolean_or` | Pending |
| `filament.op.boolean.not` | One completed Boolean operand, Boolean result | `evaluate_boolean` / Not | `boolean_not` | Pending |
| `filament.op.boolean.implies` | Two completed Boolean operands, Boolean result | `evaluate_boolean` / Implies | `boolean_implies` | Pending |

These selectors have no separate catalog law or mode key. The signed
division law rows are separate, and the current corpus retains the
distinct FR-057 source and replay controls. A primitive selector is
linked to the owner entry, its incoming domains and storage semantics,
and its complete continuation before it can authorize an encoding.
The current signed product fixture restricts the product to i64.
Production widening, sign extension, narrow result membership and
overflow of the narrow carrier need their composed evidence.

## Production links

The baseline pins Eval `9b908674` and FSL `c1624862`. The Eval paths
below are relative to `crates/filament-eval/src`. The Exact bridge
source is `src/kani_integer_bridge.rs` at `b9f306dd`, with assumptions
and scopes in `docs/integer-agreement.md`. These are source links to
specific obligations. A qualifying row also needs matching verdicts,
covers and negative controls.

| Catalog operations | Evaluated production path | Composition needed for agreement |
| --- | --- | --- |
| `integer.add`, `integer.sub`, `integer.negate` | `interp/integer.rs` calls `evaluate_integer_arithmetic` with the checked node's result interval and execution bounds and builder. | Exact's `add`, `subtract` and `negate` bridge subjects draw signed i64 operands. Compose with the machine fixture only inside that ingress domain, with result placement and caller stops preserved. |
| `integer.mul` | The same Eval path supplies `IntegerArithmetic::Multiply`. | Exact's `multiply` bridge checks both calls around a shared abstract primitive and checks the native capacity branch. Its concrete production primitive proof and the composed ingress and continuation evidence remain required. |
| `integer.lt`, `integer.le`, `integer.gt`, `integer.ge` | `interp/integer.rs` calls Exact `order_numbers` on integer operands. | Exact's `ordering` bridge draws signed i64 operands. The separate `inline_compare` obligation covers all signed i128 pairs but only the inline comparison subroutine. The wider machine fixture needs a matching public-evaluator bridge before it can authorize wider ingress. |
| `integer.eq`, `integer.ne`, `boolean.eq`, `boolean.ne` | `interp/integer.rs` calls the checked equality decision with the active type scope, bounds and builder. | Exact's scalar equality bridge subjects compare real planned equality with native equality after scalar admission. The integer draw is signed i64. Preserve the checked relation, operand plan, semantic result and live stops. |
| `boolean.and`, `boolean.or`, `boolean.implies`, `boolean.not` | `interp/control.rs` calls `evaluate_boolean` when the required operands complete. `and`, `or` and `implies` can return after the left operand. | Compose the completed-value fixture with operand evaluation order, short-circuit behavior and typed stops. Include a skipped right operand with a detectable stop. |
| `numeric.convert` | FSL package projection constructs `ConvertScalar`; `interp/numeric.rs::convert_scalar` selects the checked conversion and enforces the target. | The machine fixture covers integer identity. Bind the identity subdomain and checked target membership. Representation, scale, rounding and unit changes require their own applicable definitions and evidence. |
| `numeric.narrow` | FSL package projection constructs `Coerce`; `interp/control.rs` calls `exec.add` with zero and the selected interval. `exec.rs` calls `evaluate_integer_arithmetic`. | The machine fixture uses the same arithmetic definition. Bind the actual checked target and caller bounds and compare the exact refusal payload as well as the completed value. |

The Exact bridges use permitting accounting and explicit subroutine
assumptions where recorded. Their composition needs a production owner
and retained execution evidence for live resource, cancellation and
provenance behavior. The `composite_eq_step` fixture checks composition
of completed Boolean results. Whole record or tuple admission also
requires checked declarations, full field coverage and the actual
owner equality outcome.

The [pinned catalog crosswalk](https://linear.app/agent-ix/issue/IR-1773#comment-f01bb222)
contains all 198 operation identities, their law and mode fields and
the applicable selector where one of these baseline rows exists.
