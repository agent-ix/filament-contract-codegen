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

To form the package request, first compile the original program and models
with `native-compile/1` and emit a checked handoff directory. Copy the
corresponding `native-prove/1` request in the same directory, replace its
`request.program` with `request.package.directory`, and retain its model
selections and ordered items with their tool choices and options. Use any
clock configuration at compilation, since the package carries its clock
bindings. The witness rows in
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
the Kani search is limited to three transitions. FR-331 maps a healthy
`BoundReached` to `inconclusive` with cause `bound-reached` and depth 3.
The threshold and validity mutations expect a replayed `Falsified` product
disposition and the corresponding `refuted` result.
`DecodeMatches` is a separate operation postcondition for decoder and stale
input controls.

These inputs use the binding syntax described in ADR-005. Release 0.4.2
stops when checking the collection fields in the model units and refuses
the proposed binding syntax in the rule units. It can compile the isolated
brake temporal property. Its source proof request refuses Kani registration,
and the checked handoff proof request refuses the temporal package form.
The host-oracle tests exercise the Rust bodies. Installed proof execution
and source/package result parity depend on checked admission and the
linked proof provider.
