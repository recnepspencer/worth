---
name: formal-verification
description: Use when writing, changing or reviewing a WORTH formal model or proof (Lean 4 under proofs/lean, Quint under proofs/quint, Verus kernels), its conformance traces or vectors, or the CI that checks them. Ensures each claim is checked by a kernel, is not vacuous, is killed by mutants and is tied to the production Rust paths it describes.
---

# Formal Verification

A proof certifies a model; only its ties to production make it evidence
about WORTH. Every formal artefact therefore carries five things: a
kernel-checked claim, evidence the claim is not vacuous, mutants proving the
claim notices realistic defects, a conformance link to the real Rust, and an
honest map of what it covers and what it does not. Missing any one of them is
a gap to close, not a style nit.

## The five obligations

1. **Kernel-checked, axiom-clean.** The checker, not a regex, decides.
   - Lean: `python3 tools/lean/run_lean.py build <project> --manifest
     <project>/theorems.json`. `build` always sweeps every declaration of
     every module in the project with `Lean.collectAxioms` and refuses
     `sorryAx`, any axiom outside `{propext, Classical.choice, Quot.sound}`
     (plus an explicit manifest allowlist, never `sorryAx`), any `axiom`
     declared in the project, and a project with zero theorems. The textual
     scan is only a fast pre-filter: `sorryAx` written directly, or a custom
     axiom, passes the scan and is caught by the kernel sweep.
   - The manifest pins each top-level theorem 1-to-1: its `type` is parsed as
     one Lean term and must be `isDefEq` to the kernel's type, so a weakened
     statement fails even when it still proves. Pin the system guarantees and
     the conformance-vector theorems, not helper lemmas.
   - Verus: `python3 tools/verus/kernel_suite.py check` verifies every kernel
     with its exact verified count; a count change is a reviewed change.
   - Quint: `run_quint.py check` simulates (`quint run`) and, with
     `--verify N`, Apalache-checks every run of at most N steps. State the
     bound; Apalache bounds are evidence only up to N.
2. **Not vacuous.** An invariant that holds because the interesting states
   are unreachable proves nothing.
   - Quint: every model has `val witness<Scenario>` state predicates for the
     scenarios its invariants are about, checked by
     `run_quint.py witness <Model.qnt> <module> <witnessName> [--samples N]
     [--steps N] [--verify N]` on the unmutated module. `witness` uses
     Quint's native `--observation`: simulation must reach the predicate and,
     with `--verify N`, so must Apalache; never reaching it exits non-zero
     with `NOT WITNESSED`. Use `--samples 0 --verify N` only for scenarios too
     deep for random simulation. Ghost state (`last`, `revoked`, `swept`, a
     crash counter) is acceptable to make a scenario expressible; say so in
     the header.
   - Lean: a hypothesis is load-bearing only if a theorem shows dropping it
     fails (`unreported_write_is_missed`, `early_exit_needs_the_guard`), and
     a quantified claim needs a concrete reachable instance
     (`trace_is_reachable`, conformance vectors proved by `decide`).
3. **Killed mutants.** Each assumption the guarantee depends on gets a
   mutant that negates it, realistically (a dropped guard, a swapped order, a
   missing field in a framing, an off-by-one cutoff):
   - Lean: `<project>/mutants.py` copies the project to a temporary
     directory, applies one textual mutation whose production text occurs
     exactly once, and requires `lake build` to fail with Lean errors.
   - Quint: a mutant module with the rule's constant flipped, which
     `run_quint.py refute <Model.qnt> <Mutant> <invariant> --verify N` must
     see violated within N steps (the bound must cover the counterexample).
   - Verus: `python3 tools/verus/kernel_suite.py mutants`.
   A surviving mutant means the proof does not cover that rule; fix the
   model or the theorem, never the mutant list.
4. **Conformance to the real Rust.** A model nobody compares with production
   drifts silently.
   - Lean: a conformance vector defined in the Lean file, proved by
     `decide`, and parsed by a Rust suite test from the same file
     (`include_str!`) that runs production and compares.
   - Quint: an ITF trace recorded by a Rust suite test from the real crate
     (`tests/suite/quint_traces.rs` or `formal_vectors.rs`), compared byte
     for byte with the committed file (`assert_eq!(produced, committed)`;
     `WORTH_BLESS_TRACES=1` rewrites it after an intended change), and
     replayed by `run_quint.py trace <Model.qnt> <trace.itf.json> --module
     <Trace>`. The trace module has `start`, `replay(o)` and `matches(o)`;
     `matches` compares every observed field and re-checks the invariant. An
     observation the model cannot explain fails the replay; check that a
     tampered copy of the trace is rejected.
   - Observe production through public APIs and media state only. Where a
     model choice is environment non-determinism (a WAL roll, a crash
     point), the trace may resolve it from the observation; say so.
5. **Assumptions & Code-Path Map header.** Every Lean and Quint spec opens
   with a block titled `Assumptions & Code-Path Map` listing:
   - **System guarantee**: the top-level property, by theorem or invariant
     name.
   - **Assumptions**: each mapped to the exact Rust symbol and file that
     enforces it, the mutant that negates it, a reachability lemma or
     witness, or an explicit environment assumption.
   - **Modeled Rust paths**: exact files and functions.
   - **Unmodeled Rust paths**: the adjacent production paths outside the
     model, so reviewers and `courts/dst-court` know the boundary.
   Keep header text free of code fragments that `mutants.py` anchors on or
   Rust conformance tests parse (`def <name> `).

## WORTH enforcement

- CI (`.github/workflows/v2-proofs.yml`) fails if any directory under
  `proofs/lean` with a `lakefile.toml` lacks `theorems.json` or `mutants.py`,
  and builds every selected project with its manifest and runs its
  `mutants.py`.
- Quint suites (`proofs/quint/store/check_models.py`,
  `proofs/quint/relational/check_models.py` and the workflow steps) run
  `check`, `witness`, `refute` and `trace` for every model and report, per
  row, the mode, module, property, result, checker, sample count and step
  bound. Report exact numbers; never call a simulation an exhaustive check.
- Proof CI scope is derived by `tools/proof_scope.py` from each proof's real
  inputs. A Lean project (a `lakefile.toml` directory) runs when its own
  directory or `tools/lean/` changes, and a Quint track when its
  `QUINT_TRACKS` files or `tools/quint/` change: neither reads Rust, so a
  Rust-only change runs neither. Rust conformance to them (ITF trace and
  vector replay) is Tier-1 `nextest` tests, which run on every change. A
  Verus kernel runs when its root's directory, a file in `run_verus.py`'s
  module closure of that root, or `tools/verus/` changes. A change to selector logic or
  `v2-proofs.yml` runs everything. Git diffs that only append Quint
  registrations in the selector run the affected tracks plus all other
  triggers. Pull requests and master pushes
  run their diff's selection; the nightly schedule and manual dispatch run
  everything, and `Proof gate` is the one required check. The selector's
  self-check (`--check`) fails unless every `.qnt` model and `.itf.json`
  trace joins exactly one track in `QUINT_TRACKS`, every `.lean` source sits
  in exactly one Lean project, and every kernel's `mod` declarations
  resolve. Each Quint track gets one or more matrix jobs. Its independent
  `run_quint.py` calls run concurrently through
  `tools/quint/run_batch.py` (every `run_quint.py` call isolates its scratch
  directory and Apalache server port). Verus kernels and mutants run
  concurrently (`kernel_suite.py --jobs`), and `--kernels` narrows a run.
- Keep Apalache bounds within CI budget (aim for under 90 s per call on
  Linux CI). When a deeper bound is too slow, keep the bound, witness the
  deep scenario by simulation, and record the measured timing in the
  workflow comment.
- Toolchains are pinned: Lean by each project's `lean-toolchain`, Quint by
  `QUINT_VERSION`, Verus by `VERUS_VERSION`. Apalache runs on a JRE found
  through `JAVA_HOME`.
- Rust trace tests obey the repository laws: suite files use no
  `*_for_test` doors, and reach production only through
  its public API.

## Review checklist

- Does every guarantee in the header have a kernel-checked theorem or a
  checked invariant, with its bound stated?
- Is there a witness or reachability lemma for every scenario the guarantee
  is about, run on the unmutated model?
- Does every listed assumption have a mutant, and does every mutant die?
- Is there a conformance vector or trace recorded from the real Rust, and
  does a tampered copy fail the replay?
- Are the modeled and unmodeled Rust paths accurate for the current code?
