---
id: TC-039
title: "Verify bounded proof ceilings, their inconclusive reasons and the proof subject"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-028
    type: verifies
---
# TC-039: Verify bounded proof ceilings, their inconclusive reasons and the proof subject

## Description

Verify that every harness identity records its ceilings, that a run exceeding its wall-clock ceiling settles
inconclusive with the timed-out reason and a run exceeding Codegen's 16 GiB cap settles as
`Inconclusive(MemoryExhausted)` (steps 23 to 27), that evidence records the bounds and ceilings used, that every
identity, refusal and evidence names its family, and that the proof subject and a narrowed bound are
recorded as FR-028 states. Verify the shadow contract (steps 11 to 22): a shadow's independence from
the code it stands for, its refinement obligation and the class and strength of its run, the
abstractions it owes evidence for, its refused shapes, the memory ceiling and the seeded mutants it
must catch.

## Test Procedure

1. Generate one harness at two memory ceilings and at two wall-clock ceilings.
2. Run a harness whose run cannot finish inside a small wall-clock ceiling.
3. Run the process-runner child-overrun control under the enforced memory ceiling (step 25).
4. Read the evidence of a verified run and of each run above.
5. Read the family named in a harness identity, a generation refusal and an execution evidence.
6. Generate a family with no supplied shadow.
7. Generate a family with a supplied shadow.
8. Narrow one argument inside its declared domain.
9. Narrow one argument outside its declared domain.
10. Run a batch of N harnesses sharing one wall-clock budget T with a report in which one member's
    entry reads Failure, no checks, exit status `timeout` beside finished members; a stand-in that
    is still running at N times T; a budget whose product overflows; and a T above 4294967295
    seconds whose product with N fits, and a `Duration::MAX` request, reading each launch's
    arguments and outer bound.

### The shadow contract (partly implemented, IR-264 PR2; composite family IR-264 PR3)

Steps 11 to 22 use a stand-in family, not composite equality: a two-leaf shadow (two bounded
integers compared for equality) with a stand-in production subject that the test can mutate, so
that the machinery of FR-028-AC-13 to FR-028-AC-24 is asserted without the composite family's
generator. The composite family's own run is TC-025 steps 29 to 36.

11. Parse the source of the stand-in shadow harness and read its imports, stubs and assumptions;
    generate it again with a mutated generator that imports a runtime type, one that emits a
    `kani::stub`, and one that assumes the two drawn values are equal.
12. Read the result's refinement obligation: the production subject's symbol, the shadow, the
    bounded domain, the abstraction function and the comparison's observables; locate the
    abstraction function's module and the imports of the shadow, the expectation and the harness
    (only `core`, `alloc`, `std` and `kani`).
13. Run the refinement over the stand-in subject unmutated, over one that charges one extra
    `equality.pair`, over one that refuses a legal pair, over one that returns the other
    verdict, and over one whose environment refuses to construct a value the shadow draws, reading
    each case outcome.
14. Run the refinement over a domain of exactly the effective case cap (a request cap above 2^20 acts as 2^20, so a domain between 2^20 and the request cap is sampled), one case larger, and one whose case
    count overflows `u128`, twice each with equal inputs and one run with another seed, reading the
    class, the case count, the cases run, the seed, that a sampled run executed the boundary cases
    (one leaf at a time, plus all-lower and all-upper, not a cross product) and exactly the
    request's sample size of seeded cases, and that the same seed repeats them.
15. Read the proof strength of a verified `production` harness; of a verified `bounded_shadow`
    harness with an exhaustive refinement, a sampled one, none and one stopped at a ceiling; and of
    a verified shadow harness beside a refinement disagreement.
16. Read the identity's abstractions, unexercised behaviours and shared helpers with their
    `value_bearing` or `order_only` marks; generate a shadow holding an abstraction no evidence
    discharges; mutate each `value_bearing` shared helper (a bound, a presence) and run the shadow
    harness, the refinement and the family's independent check together; permute an `order_only`
    helper and read that no check is required to fail.
17. Request a refinement domain narrower than the shadow's drawn domain on one argument.
18. Request items whose shape is unbounded, has no shadow, or exceeds the size budget, beside a
    supported item.
19. SUPERSEDED by steps 23 to 26 (ADR-007). It drove a runner-side memory mechanism (a resident-
    memory observer, a limit-only mechanism, a platform with none and a batch killed by the
    runner), which the minimal design removes.
20. Run the seeded mutants of the stand-in: a shadow that always answers `true`, a production
    subject that never compares one leaf, a mutated `value_bearing` shared helper that the
    production subject reads independently, and one it reads through the same helper.
21. Read the evidence of a shadow run and of a refinement run for the Kani, Rust and solver
    versions, the unwind bound and the option vector of each phase the run launched; for a
    falsified run read both the proof vector and the witness vector bound to one harness
    identity, and for a verified run only the proof vector.
22. Run the refinement with a stand-in subject that outruns its wall-clock ceiling and one that
    exceeds its memory ceiling; read the refinement evidence (class, cases, seed, ceilings,
    mechanism, outcome, versions) beside the shadow run's.

### The product-wide memory cap (IR-1661)

23. Run a launcher stand-in whose report states the harness entry with exit status `out_of_memory`
    and a stand-in killed by SIGKILL that writes no report. Read the existing report-based outcomes.
24. Historical peak-source conversion control: run a launcher stand-in that exits with a verified
    report through `PeakMemorySource` injected with a source named `test_peak_source` returning
    123456789 bytes, then one returning 1048576 KiB; read the normalized source and peak. This
    checks unit conversion only, not active Codegen memory-scope enforcement.
25. Exercise an exact-cap successful launch and a real child-overrun control in the process runner.
    Confirm the launch-time cap and `memory.oom.group=1`; the kernel kills the child and its parent,
    which would otherwise write a success marker and exit zero. The runner classifies the signal as
    memory exhaustion only from systemd `Result=oom-kill` or an observed positive scope counter;
    peak RSS remains optional evidence. Separately start the public proof
    entry with a launcher that writes a successful report and inject the observed memory stop after
    launch. Check a request below 16 GiB and one above it: the applied ceilings are respectively
    the exact identity value and exactly 16 GiB. In each public-path case, require descendant
    teardown, `Inconclusive(MemoryExhausted)`, and no report-derived checks or verdict.
26. Make the host memory preflight unavailable and call a proof entry with a launcher that records
    every invocation. Require a typed refusal and no version or proof invocation. Then run separate
    launchers with only Kani mismatched and only CBMC mismatched; each is refused with the observed
    pair and no proof launch marker.
27. Run the exact Kani/CBMC pair from `tools/kani-toolchain.mk` through the normal proof entry. Require
    the proof-launch marker and evidence with that exact pair. Check identity ceilings below and
    above 16 GiB: applied values equal `min(identity ceiling, 16 GiB)`.
28. Through the product version-selection and final-confirmation path, query the installed Kani
    launcher twice. Require both observations to parse the two-line launcher shape `Kani Rust
    Verifier <listed Kani release> (cargo plugin)` followed by `CBMC <listed CBMC release>`, where
    the listed releases come from `tools/kani-toolchain.mk`, and require both observations to match
    that pair.

## Expected Results

1. Each ceiling change changes the identity (FR-028-AC-1).
2. The run is stopped and is `inconclusive` with the timed-out reason naming the ceiling, never
   verified or falsified (FR-028-AC-2).
3. See step 25: the host launch-time memory group stops the process group and descendants; Codegen
   classifies an evidenced group OOM as `Inconclusive(MemoryExhausted)`, never as `TimedOut`,
   `Failed` or a proof verdict. Peak RSS is included when available, and a successful report already
   present at stop supplies no partial evidence.
4. Each evidence records every argument's bounds and both ceilings (FR-028-AC-4).
5. Each names the family (FR-028-AC-5).
6. The harness records proof subject `production` (FR-028-AC-6).
7. The result holds a `bounded_shadow` harness together with its refinement obligation
   (FR-028-AC-7).
8. The identity and the evidence record the declared domain, the narrowed bound and that the
   harness covers only the narrowed bound (FR-028-AC-8).
9. The obligation is refused with a typed reason and no harness (FR-028-AC-9).
10. The timed-out member is `inconclusive` timed-out naming T and the finished members keep their
    results; the second batch is killed, refused as timed out and no member is classified; the
    third never elapses and does not panic; each oversized T launches without `--harness-timeout`
    and the batch runs, its outer bound elapsing at N times T where the product fits and never where
    it does not (FR-028-AC-12).
11. The unmutated shadow source has no runtime path, no stub and no assumption beyond the domain
    bounds, and each mutated generator fails the check it breaks (FR-028-AC-13).
12. The obligation names the subject, shadow, domain, abstraction function and comparison; the
    abstraction function's module is imported by neither the shadow, the expectation nor the
    harness (FR-028-AC-14); the shadow source names no crate but `core`, `alloc`, `std` and `kani`
    (FR-028-AC-13).
13. The unmutated subject agrees on every case; the extra charge, the refused legal pair, the
    other verdict and the construction refusal are each a recorded disagreement carrying the case and both results, none
    skipped (FR-028-AC-15).
14. The domain of exactly the cap is `exhaustive` with every case run; the larger and the
    overflowing domains are `sampled` with the boundary cases plus exactly the sample size of
    seeded cases, the seed and the cases run recorded, and equal inputs run equal cases
    (FR-028-AC-16).
15. The proof strengths read as FR-028-AC-17 states, and no `bounded_shadow` result reads
    `production_proved`.
16. The identity lists each abstraction with its evidence, each unexercised behaviour and each
    shared helper with its mark; the undischarged abstraction is refused naming it with no
    harness; each `value_bearing` helper's mutation fails the shadow harness, the refinement or
    the independent check, and an `order_only` permutation is exempt (FR-028-AC-18).
17. The narrower refinement domain is refused naming the argument, with no harness (FR-028-AC-19).
18. Each of the three shapes is refused with its disposition and reason, none emits a harness or a
    `production` fallback, and the supported item settles as it does alone (FR-028-AC-20).
19. SUPERSEDED by steps 23 to 26 (ADR-007); nothing to read.
20. The always-true shadow is `Falsified`, the never-comparing subject settles `refinement_failed`,
    the independently read helper mutant settles `refinement_failed` and the same-helper mutant is
    caught by the independent check; the unmutated stand-in verifies and agrees (FR-028-AC-22).
21. Each evidence records the versions, the unwind bound and the complete option vector of the run
    that produced it, and for a two-phase run of both phases (FR-028-AC-23, FR-017-AC-63).
22. Each stopped refinement is stopped at its ceiling, records it, and yields
    `shadow_proved_refinement_inconclusive`; the refinement evidence is recorded beside the shadow
    run's (FR-028-AC-24).

23. The run with the `out_of_memory` report is `FailedWithoutCounterexample` with `failureCause`
    `out_of_memory`, and its terminal value is `Incomplete(ResourceExhausted)`; it is not `TimedOut`
    and not a verdict. The SIGKILLed run with no report is `NoVerdict` with terminal value `Failed`,
    not `Incomplete(ResourceExhausted)` (FR-028-AC-25, FR-029-AC-34). The classification half passes
    on main as of this specification. Step 24 is retained as historical peak-unit conversion only;
    step 25 verifies current real-scope enforcement and the public injected-stop settlement path.
24. Historical conversion: with the first source, the evidence records exactly 123456789 bytes and the name
    `test_peak_source`; with the KiB source it records exactly 1073741824 bytes (a mutant that stores
    1048576 fails); with the source returning nothing it records no peak (the member is absent or
    null, not zero), and the run is not refused and classifies as it otherwise would. A peak taken
    from the launcher process's own resident size, an estimate, or a zero fails this step
    (historical adapter behavior; this does not verify active AC-21 enforcement).
25. The process-runner controls confirm exact-cap success and whole-group OOM behavior: a child
    allocation overrun kills the child and its parent before the parent can write its success
    marker. The signal is classified as memory exhausted only with systemd `oom-kill` or a positive
    observed OOM counter; RSS peak evidence remains optional. In the public-path injected-stop
    control, the applied ceiling and typed incomplete settlement are recorded, descendants are
    torn down, and the success report contributes no checks or verdict.
26. If host capability preflight cannot create an enforceable memory scope, the run is refused as
    `MemoryEnforcementUnavailable` before the proof invocation marker or version-probe marker is
    written. Separately, if the proof launcher has spawned but the requested scope cannot be
    confirmed, or a signal has neither systemd `oom-kill` nor a readable positive OOM counter, the
    process runner tears down the scope and returns `MemoryObservationFailed`. Where a signal ended
    the launcher and the teardown was confirmed, Kani records `Inconclusive(NoVerdict)` and a
    refinement records an end by signal (FR-028-AC-24, FR-028-AC-25); a report the launcher exported
    before the signal still classifies the Kani run (FR-028-AC-25). Every other case Kani refuses
    as `MemoryEnforcementFailed`, persists no report checks and publishes no verdict. If the
    teardown cannot be confirmed, the typed refusal retains the cleanup uncertainty.
    Missing optional RSS evidence alone is recorded as absent and does not imply host-capability
    refusal. Version mismatches yield `ToolVersionMismatch` and leave the proof marker absent.
27. Successful evidence records the Kani/CBMC pair from `tools/kani-toolchain.mk` and the exact
    applied ceiling selected by `min(identity ceiling, 16 GiB)`.
28. Both product-route probes accept the two-line launcher shape and match the Kani/CBMC pair from
    `tools/kani-toolchain.mk`; absent, duplicate or malformed component lines are rejected.

## Status

Partially implemented. Steps 1 to 4 (FR-028-AC-1 to FR-028-AC-4) have required request ceilings
on the generated contract, scalar and state-frame identities. The runner reads those identity
ceilings, and its evidence records them together with each symbolic argument's bounds. The V1
bundle proof graph and the canonical corpus identity also record required ceilings; this does not
claim execution coverage for the bundle and corpus tests that invoke Kani directly.

The focused tests backing the ceiling slice are:

- `changing_either_request_ceiling_changes_the_generated_proof_identity`
- `routed_scalar_identity_records_both_required_ceilings`
- `both_state_obligation_identities_change_with_either_required_ceiling`
- `bundle_proof_record_requires_and_records_each_request_ceiling`
- `either_ceiling_changes_the_canonical_corpus_identity`
- `identity_ceilings_govern_execution_and_successful_evidence_records_observed_memory`
- `zero_wall_ceiling_cannot_accept_an_already_exited_launcher`
- `expired_dispatch_deadline_starts_no_helper`
- `child_memory_overage_is_inconclusive_and_kills_the_entire_backend_tree`
- `batch_memory_overage_refuses_every_member_without_classifying_a_partial_report`
- `unequal_identity_memory_ceilings_run_in_separate_backend_processes`
- `unavailable_tree_memory_observation_refuses_before_spawn`
- `available_observer_does_not_invent_a_peak_before_observing_a_tree`
- `resident_memory_of_a_reused_pid_is_excluded_from_the_backend_sample`
- `released_address_space_is_observed_before_zombie_status_but_missing_rss_is_refused`
- `installed_kani_version_is_selected_and_confirmed_through_the_product_route` (ignored installed-Kani probe, steps 27 to 28)
- `released_leader_mm_uses_live_worker_rss_or_refuses_observation`
- `missing_task_ancestry_refuses_a_zombie_leader_with_live_workers`
- `unavailable_children_observation_refuses_and_only_disappeared_tasks_are_skipped`
- `startup_cap_refuses_without_claiming_the_identity_wall_ceiling_elapsed`
- `unranged_state_draws_record_the_full_i64_domain`
- `gated_startup_abort_kills_init_before_gate_eof_and_never_dispatches_backend`
- `completed_monitor_cleanup_kills_an_orphan_and_its_fork_after_the_last_sample`
- `observation_failure_after_spawn_refuses_a_valid_report_and_stops_the_run`

Step 10 (FR-028-AC-12, the batch wall-clock rule) remains implemented (IR-277), backed by the
`tc_043_*` batch tests listed in TC-043. Batching now also requires equal identity memory and
wall-clock ceilings.

Historical process-tree work for the former FR-028-AC-21 used a Linux PID-namespace owner and a
procfs RSS observer. ADR-007 withdrew that design and IR-1510 deleted it and its fixtures. The
current FR-028-AC-21 is Codegen-owned launch-time host memory containment, specified in steps 25 to
27 above; the historical tests named earlier do not verify the current policy. The identity-ceiling
and expired-deadline fixtures above remain applicable.

Steps 5 to 9 remain planned: the ceiling slice supplies no family or proof-subject field on the
other identities.

Steps 11 to 18, 20 and 22 are implemented over the stand-in family (IR-264 PR2), in
`src/kani/generate/shadow/tests.rs` (generator side), `tests/it/shadow_refinement.rs` (native refinement) and `tests/it/shadow_kani.rs` (installed backend, in the Kani lane): the shadow generator and its parsed-source check
(`tc_039_the_shadow_source_has_no_runtime_path_no_stub_and_no_assumption_beyond_its_domain`), the
obligation (`tc_039_the_obligation_names_its_parts_and_the_abstraction_module_is_imported_by_none`),
the native refinement over a mutable stand-in subject
(`tc_039_each_production_divergence_is_a_recorded_disagreement_never_skipped`), the case plan
(`tc_039_a_refinement_domain_is_exhaustive_up_to_the_cap_and_sampled_beyond_it`, `tc_039_planning_is_bounded_whatever_the_case_cap`,
`tc_039_a_native_sampled_run_records_class_count_cases_and_seed`), the strengths
(`tc_039_proof_strength_follows_the_subject_and_the_refinement_run`), the identity and its helpers
(`tc_039_the_identity_lists_what_the_shadow_abstracts_and_an_undischarged_one_is_refused`,
`tc_039_a_value_bearing_helper_mutant_fails_a_check_and_an_order_only_permutation_none`), the
domain and shape refusals (`tc_039_a_refinement_domain_narrower_than_the_drawn_domain_is_refused`,
`tc_039_unsupported_shapes_are_refused_without_a_harness_or_a_production_fallback`), the
installed-backend shadow runs (`tc_039_installed_kani_verifies_the_shadow_and_falsifies_its_mutant_in_two_phases`)
the never-comparing subject (`tc_039_a_subject_that_never_compares_one_leaf_settles_refinement_failed`) and the refinement at a ceiling, ended by a signal or cancelled
(`tc_039_a_refinement_at_a_ceiling_or_ended_by_a_signal_is_inconclusive_with_its_evidence`,
`tc_039_a_cancelled_refinement_is_a_typed_refusal_not_an_inconclusive_strength`).
The installed-backend test is `#[ignore]`d under the `kani lane:` convention and runs through `make kani-gate` (filter `shadow_kani`), not plain `cargo test`. It took about 2 s of wall time with a cgroup `memory.peak` of 187,551,744 B
(one cgroup, swap 0, the three proofs and the test binary together).

The Boolean and option or optional-slot boundary values of step 14 (FR-028-AC-16) are implemented with the composite family (IR-264 PR3): the composite shadow encodes a Boolean and a presence as the range 0 to 1 and a slot state as 0 to 2, so `plan_refinement`'s boundary rule draws every state of each, asserted over a sampled plan by `tc_025_a_sampled_plan_draws_every_boolean_presence_and_slot_state` (`tests/it/composite_shadow_native.rs`).

The composite family (IR-264 PR3) implements steps 11, 12, 13, 14, 15, 16, 17 (FR-028-AC-18: the closure-reader mutants and the member-order permutation), 20 and 22 for the composite
shadow: the source check over the composite source and its seven spliced faults
(`tc_039_the_composite_shadow_source_has_no_runtime_path_no_stub_and_no_assumption_beyond_its_domain`),
the construction refusals and the composite observables
(`tc_025_each_production_mutant_disagrees_with_the_shadow_for_the_reason_it_claims`,
`tc_025_each_corpus_refinement_agrees_exhaustively_and_a_smaller_cap_samples`), the refusal table
(`tc_025_each_unsupported_shape_settles_with_its_reason_and_no_harness` and, from checked packages,
`tc_025_a_sequence_a_set_a_bag_an_ordered_set_and_a_quantity_settle_each_with_its_reason_from_a_checked_package`,
whose `reference` row is partial) and the mutant set (`tc_025_installed_kani_falsifies_each_shadow_mutant_by_the_check_it_claims`
in the Kani lane, with the native and closure-reader mutants above). Its verdicts are in TC-025.

Still partial (planner to assign, except that the terminal value is IR-806): step 21 has the per-phase vectors, the solver name
and, from IR-264 PR5, the Kani and CBMC versions in the run's evidence, but not the Rust compiler version; and the strength is not yet a member of the terminal value (FR-028-AC-17).
