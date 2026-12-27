# W01 installed proof fixtures

This bundle supplies authored inputs for IR-1784 and expected outcomes for the
installed runner in IR-598. The design is FSpec ADR-005 at
`a40aadd025b6cd14fcf8d9b0776fa9d22f91a3fe`, sections 8.3 and 11.

`matrix.tsv` has one row per published shape and rule pair, in ADR order.
The first two columns are the stable shape and rule IDs. The next three
columns name the Kani, Verus, and Lean routes. The final column preserves the
obligation and its exclusions. Together the rows account for 1,326 distinct
shape, rule, and tool keys. Route names describe what to exercise. They do
not record qualification or override the exclusions in the obligation.

The native proof inputs select one original source and the Rust fixture in
this bundle. The runner builds each strict checked package from its source
through the installed CLI. Both routes use the same expected cases. No
checked package or installed-tool outcome is committed as an input oracle.

To form the package request, copy the corresponding `native-prove/1`
request, replace its `request.program` with `request.package.directory`,
and retain the model declarations, ordered items, tool choices, options and
clock. The path is relative to the copied request. The witness rows in
`manifest.json` are representative discriminating inputs for their named
controls. An installed solver can choose a different witness if the same
failure is independently observed on replay.

`role-calls.tsv` enumerates Pending entries by balance, amount, then audit.
`ring-transitions.tsv` enumerates head, abstract contents, then operation.
The two tables record the expected result and post-state of each original
call. They use `A` and `B` for false and true in the ring. Each named mutation
in the manifest replaces exactly one piece of the ordinary Rust body in a
separate fixture crate. The host observer checks the changed body against
the authored witness and confirms a difference from the healthy body.

The matrix IDs follow the rule ordering in ADR-005 section 6 and the
W01 inventory. The two-run relation is R13 in that ordering. Section 11
labels that walk R14.

The brake walk selects `Safe` as an event-position temporal property over the
derived `model-steps` clock. The property covers positions 0 through 3 and
the Kani search is limited to three transitions. The expected healthy
disposition is `BoundReached`.
`DecodeMatches` is a separate operation postcondition for decoder and stale
input controls.

These inputs use the binding syntax and event-position monitor described
in ADR-005. The released 0.4.2 parser already accepts both model units and
refuses the rule units at the proposed binding syntax. The host-oracle tests
exercise ordinary Rust only. Installed proof execution and source/package
result parity depend on the W01 provider and checked admission changes.
