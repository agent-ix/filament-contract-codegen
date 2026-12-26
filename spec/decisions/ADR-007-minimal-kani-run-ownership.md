---
id: ADR-007
title: "Minimal Kani run ownership: process group and wall-clock timeout"
type: ADR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/ADR-005
    type: supersedes
  - target: ix://agent-ix/filament-contract-codegen/FR-017
    type: relates_to
  - target: ix://agent-ix/filament-contract-codegen/FR-028
    type: relates_to
---
# ADR-007: Minimal Kani run ownership: process group and wall-clock timeout

## Status

Superseded for Kani memory handling by IR-1661 and IR-1660, recorded in
[FR-028](../kani/functional/FR-028-bounded-proof-ceilings.md): Codegen enforces a product-wide
16 GiB process-group ceiling, reports a memory stop as incomplete, and refuses before launch when
the host cannot enforce the ceiling. The process-group and wall-clock decisions below remain.

Accepted (owner decision, IR-639). Supersedes
[ADR-005](./ADR-005-original-guardian-gate-ownership.md), which stays as the record of the earlier
design. The source behaviors this decision removes are PLANNED changes owned by the code slice
IR-1510, not delivered by this record.

## Context

IR-639 asked for a caller-death supervisor: a guardian that keeps the Kani backend owned when the
original caller dies. ADR-005 recorded that the original guardian-gate design could not establish a
safe descriptor owner or a finite kernel bound, and listed eight options, none chosen. The
requirement it fed (the former FR-034 and its test case TC-049, about one hundred criteria) described
a PID-namespace guardian, a gate protocol, unnamed kernel report storage and a stored-certificate
history. The merged runner already carries part of that machinery: `src/kani/run/namespace.rs`
(bubblewrap `--unshare-user --unshare-pid`, init pidfd owner), a procfs resident-memory sampler in
`src/kani/run/memory.rs` and the `MemoryMechanismUnavailable` refusal. That path works only on Linux
with bubblewrap, user namespaces, procfs `children` files and pidfd, and a host policy such as
AppArmor can deny it.

Earlier qualification runs bounded memory outside the runner under `systemd-run`; the product-level
ceiling is now owned by Codegen so every public Kani execution path applies one rule.

## Decision

The runner is minimal and sandbox-free.

ADR-007's former no-runner-memory-cap decision governed the Kani execution launcher
only. It did not govern the separate bounded SMT `ProcessLimits` runner under
[FR-045](../routed/functional/FR-045-hyper-smt-induction-map.md), which may
enforce an optional caller-selected `memory_bytes` ceiling for each solver
invocation; when absent, that runner imposes no memory ceiling. Kani behavior
was unchanged under this decision.

1. CG starts Kani as the leader of its own process group, keeps the wall-clock timeout, and on
   timeout, output overflow or normal exit kills that process group, signalling it before the
   launcher is reaped so that the unreaped launcher still reserves the group id. The kill reaches
   the processes in that group. This is the behavior [FR-017](../kani/functional/FR-017-kani-execution-evidence.md)
   already states (the launcher group kill, `kani_output_over_limit`, no survivors).
2. CG enforces the smaller of each identity's memory ceiling and the product-wide maximum in FR-028-AC-21
   on the Kani process group, kills the group when it exceeds that ceiling and reports the run as
   inconclusive with `MemoryExhausted`.
3. A host that cannot enforce this ceiling refuses before launching Kani.
4. The process-group and wall-clock path works on macOS as on Linux, with no Linux-only
   dependency (no bubblewrap, namespace, procfs or pidfd).
5. The former FR-034 and TC-049 are retired. The criteria that remain real requirements already live
   in FR-017 and FR-028 and stay; new criteria for the minimal design are FR-017-AC-65 to
   FR-017-AC-68 and FR-028-AC-25. The IR-1661/IR-1660 decision supersedes this ADR's memory rule.

Two costs are accepted. First, caller death is not guarded: a caller killed with SIGKILL after the
launch leaves its Kani process group running, and any bound on that orphan is the caller's
environment's (a single run has no Kani-side time bound, and a batch's `--harness-timeout` is per
member). Second, a descendant that calls `setsid` or `setpgid` leaves the process group and survives
the group kill; nothing in Kani's process tree does so today.

## Options not taken

| Option | Why not |
| --- | --- |
| Guardian process or binary outside the backend group (IR-639 as ticketed; ADR-005 options 2 to 4) | A second trusted process, an authenticated control channel and an audited unsafe owner for a guarantee a verification tool does not owe. |
| PID/user namespace with bubblewrap (the merged path) | Linux-only, needs host permission for user namespaces, does not run on macOS, and host policy such as AppArmor can deny the namespaces it needs. |
| cgroup watchdog | A product-wide process-group monitor enforces the one ceiling and refuses when the host cannot monitor memory. |
| Orphan time bound (a deadline after which orphaned backends are reaped by a helper) | Needs a surviving owner, which is the guardian again. |
| Narrow the guarantee only (ADR-005 option 8) | Kept as the direction, but not enough alone: the namespace path and its refusal would remain. |

## Consequences

- FR-034, TC-049 and their matrix rows are removed; ADR-005's mentions of them are history.
- FR-017-AC-19 returns to the launch-unique named report file in the target directory, which is the
  current code, and loses the unnamed `/proc/self/fd/N` storage that only the guardian design needed.
  FR-017-AC-54 to FR-017-AC-56 (diagnostics of the namespace owner) are retired with the namespace
  owner.
- FR-028-AC-3 and the process-runner memory stop return under the IR-1661 product ceiling;
  an over-limit stop is `Inconclusive(MemoryExhausted)` and a host without memory observation
  refuses before launch.
- The runner no longer binds a prepared source tree read-only for the backend: it has no sandbox,
  so a read-only mount is the caller's environment's. The staged-snapshot comparison in `scalar.rs`
  (before and after the run) remains the guard that a run left the tree unchanged.
- IR-1510 removed the earlier namespace, bubblewrap and procfs ownership design. IR-1661 restores
  runner-owned group memory sampling and the `MemoryExhausted` outcome; FR-028-AC-25 remains for
  externally imposed OOM kills that leave a report. IR-639, IR-652 and IR-655 remain the superseded
  guardian design.
