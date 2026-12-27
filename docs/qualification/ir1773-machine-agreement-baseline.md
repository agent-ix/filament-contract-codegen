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

The source for `convert` checks integer identity only. It cannot
authorize operations that change representation, scale, rounding or
units. The `narrow` placement fixture uses exact addition of zero and
requires the checked conversion definition before the row can be reused
for a source conversion. The `composite_eq_step` receipt checks
composition of completed Boolean results. Whole record or tuple
admission also requires checked declarations, full field coverage and
the actual owner equality outcome.

The [pinned catalog crosswalk](https://linear.app/agent-ix/issue/IR-1773#comment-f01bb222)
contains all 198 operation identities, their law and mode fields and
the applicable selector where one of these baseline rows exists.
