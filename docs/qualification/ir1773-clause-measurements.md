# IR-1773 clause tractability measurements

Titan job `r44859` ran the exact Codegen revision
`6efc6b7b150fb8b1b176b8b2c2c811cc8ea9f0a9` with Exact kernel 7
(`b9f306dd`), Contract IR `2e652516` and FSL `c1624862`.
Codegen generator `0.1.2`, Kani `0.68.0`, CBMC `6.11.0` and CaDiCaL,
unwind 8. Each proof ran with its own 300-second absolute deadline and
a 16,000,000,000-byte ceiling. Each row was generated from the checked
clause on the native route. The compiled sources, harness records,
final lock files and full result receipts were retained for the run.

| Case | Authored invariant | Verdict | Proof wall | Process-group peak |
| --- | --- | --- | ---: | ---: |
| Relational healthy | `self.balance >= 0`, balance in `Int[0,100]` | Verified, one successful assertion and one satisfied cover | 2.472 s | 170,029,056 B |
| Relational mutant | `self.balance >= 1`, same domain | Falsified at the invariant assertion, witness `balance = 0` | 4.575 s | 165,515,264 B |
| Boolean healthy | `(self.audit implies self.audit) and (self.audit or not self.audit)`, both Boolean values | Verified, one successful assertion and one satisfied cover | 3.093 s | 177,811,456 B |
| Boolean mutant | `(self.audit implies self.audit) and (self.audit and not self.audit)`, same domain | Falsified at the invariant assertion with concrete playback | 5.417 s | 165,605,376 B |

Both falsified cases completed the witness phase. The measured wall
times exclude host admission and compilation of the Codegen test
binary. The ordinary installed proof launch includes compiling each
generated crate. These observations qualify the current tractability
corpus for the stated relational and compound Boolean shapes. A
full-width Decimal clause still needs its own current measurement.

| Case | Emitted harness SHA-256 |
| --- | --- |
| Relational healthy | `860a40edd6e036908ba21a685e9b73a41ede3cda0cdac8f6bfbca01165c3df7e` |
| Relational mutant | `0c08c1fecd75c6549bb09e1e2d1985c751893abb7800cfd37761cda6d077f68f` |
| Boolean healthy | `800a6a49645ae71696546603cab5ecb170ae7ac09864876d79753f0c9eccdb40` |
| Boolean mutant | `58aa4bb836cd9bc97636efbd0a58cd0869c112bb995749d683629478355182a7` |

All four generated bodies share the harness selector
`kob_v2_inv_0408366a6b::assert_invariant`. The two Boolean bodies
also have byte-identical legacy JSON harness records, SHA-256
`cf6c50eb0228105580f3df8ee62216f133ea1f890fb1bc3ddbdd60dd49f6838a`.
These measurements therefore bind the emitted source digest, original
case and actual invocation, along with the recorded selector. The
shared proof route needs the captured artifact binding before a result
can be reused.

## Replay of the retained witnesses

Titan `r44931` regenerated both mutant harnesses, checked the emitted
source bytes and digest and the recorded harness bytes, then passed the
retained `r44859` counterexamples to the native invariant replay path.
The relational case reproduced as an evaluated violation with
`balance = 0`. The Boolean case stopped at `current_audit` with
`kani_witness_width_mismatch`.

The installed trace carries the one-byte Boolean value `false`. The
legacy invariant replay adapter declares every drawn state field as
`KaniPrimitiveType::I64` and stores all playback entries as signed
integers. The shared replay needs the emitted field's admitted shape
to decode and settle that witness. The Boolean backend result remains
a measured falsification, with front-end qualification still open.

Run the ignored `ir1773_measures_relational_and_compound_boolean_clauses`
control through ix-build with a fresh `IR1773_EVIDENCE_DIR`. It records
the full receipt for each case.
Point `IR1773_EVIDENCE_DIR` at those receipts for the separate ignored
`ir1773_replays_retained_clause_witnesses` control. This control performs
native replay without launching Kani.

## IR-1526 fresh installed controls

Titan `r45559` ran all four cases on Codegen
`34b28ef4f05c818b537af842388d5b9a6ea77210` using Kani 0.68.0, CBMC
6.11.0, CaDiCaL and unwind 8. Each proof had a 300-second deadline and a
16,000,000,000-byte ceiling. Both healthy cases satisfied the named
reachability cover. The receipts retained the compiled source and final
lockfile digests, and all four emitted harness digests matched the table
above. The peak below is the highest sampled process-group RSS across
the recorded phases of that case.

| Case | Kani verdict | Proof wall | Sampled peak |
| --- | --- | ---: | ---: |
| Relational healthy | Verified | 4.855 s | 166,404,096 B |
| Relational mutant | Falsified, concrete playback captured | 7.070 s | 164,601,856 B |
| Boolean healthy | Verified | 4.448 s | 177,704,960 B |
| Boolean mutant | Falsified, concrete playback captured | 7.924 s | 173,297,664 B |

Titan `r45568` matched the regenerated mutant harnesses to the fresh
receipts and replayed the relational violation at `balance = 0`. The
Boolean witness stopped with `kani_witness_width_mismatch` at
`current_audit`. It contains the one-byte Boolean `false`, while the
invariant replay adapter binds state fields as `i64`. The Boolean mutant
has a measured Kani falsification and awaits native settlement. Shared
production admission still requires the IR-1778 identity join.
