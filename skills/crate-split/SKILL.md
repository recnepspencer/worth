---
name: crate-split
description: Plan, implement, or skeptically review Rust crate extractions and dependency-graph cuts across WORTH repositories. Enforce zero split-brain authority, zero pub-widening invariant bypasses, real transitive blast-radius payoff, bidirectional dependency and source-guard ratchets, and intact formal proof/mutant/test wiring.
---

# Crate Split & Blast-Radius Reduction

Every crate split must genuinely shrink compile/rebuild blast radius **without** duplicating authority, weakening Rust encapsulation, escaping source guards, or disconnecting proofs and tests. Passing unit tests proves behavioral compatibility on the happy path; it does **not** catch architectural drift.

---

## 1. Before Splitting — Earn the Crate

1. **Measure real payoff first:** Compute exact transitive dependency-graph deltas (`Cargo.lock` / `cargo metadata` packages, workspace members, and Rust `src` LOC) AND recent upstream churn (`git log --since="14 days ago"`). Payoff = `upstream churn × freed downstream LOC`. Never split a tiny low-churn module with a handful of dependents just to add another `.rlib` link hop.
2. **Prefer cutting an umbrella edge over creating a new crate** when downstream consumers only need symbols already owned by existing leaf crates (e.g., replacing `foo → worth-modeling` with direct leaf imports).
3. **Draw the seam around invariants, never through them:** A validated/admitted/certified type and the constructor/validator that establishes its invariant MUST move together. Never move a data struct into a `*-model` / `*-core` crate while leaving its admission door behind.

---

## 2. Six Mandatory Implementation & Skeptical Review Criteria

Both the implementer (before sealing) and the independent cross-provider High reviewer (on every R1+ review) MUST verify ALL SIX lenses explicitly:

### Lens 1 — Zero Split-Brain & Duplicated Authority
- **No copied constants, limits, tags, or helpers:** Every size cap (`16 MiB`), magic/version header, tolerance, error enum, or domain classification rule (e.g. `of_envelopes`, `ROOT_BITS`) has **one** authoritative owner. Never copy-paste it into the new crate while leaving a second copy in the old crate.
- **No twin DTOs + `From`/`Into` conversion glue:** Move the single authoritative type; do not invent a mirror struct and convert back and forth across the crate boundary (the only exception is a macro-generated persisted storage projection like `storage_for!`, which must stay exhaustive and mechanically checked).
- **Byte-identical wire, storage, and derivation authority:** Preserve `#[derive(Serialize)]` field order, enum discriminants, BCS tags, storage namespaces, and `worth_id::Derivation` domains verbatim — pin a compatibility regression test and update `cad/docs/bcs-usage.md` (or equivalent inventory) in the same PR.

### Lens 2 — Zero `pub`-Widening & Encapsulation Erosion
Rust has no `pub(workspace)` or friend-crate visibility, so splitting a crate creates strong pressure to flip private or `pub(crate)` items to `pub`. **Audit every visibility change in the diff:**
- **No forged-invariant doors:** Never widen a private or `pub(crate)` constructor, mutator, or `new_unchecked` path (e.g. `ResolvedPose::resolve`, `ValidatedGripStack::new`, `ProvedCell::whole`, solver state setters) to `pub` if external callers could construct an uncertified, unvalidated, or contradictory value. Keep certificate issuance private to the owner and return an opaque owner-produced result (or narrow capability/seam API).
- **No exposed private struct fields:** Do not make private fields with behavioral/solver meaning `pub` just to reach them from another crate; expose read-only accessors or owner-checked transition methods.
- **No newly public panic preconditions:** Check every formerly `pub(super)` / `pub(crate)` helper that indexed slices or assumed caller-enforced lengths (`active[i]`, `faces[idx]`). Couple parallel inputs in one struct or return checked `Option`/`Result` handles before making them `pub`.
- **No dead compatibility shims:** Retain `pub use new_crate as old_mod;` ONLY when live external callers actively require it; delete redundant wildcard facade re-exports (`pub use crate::old_mod::*;`) and unused dependencies in the same PR.

### Lens 3 — Real Transitive Payoff (Not Direct-Edge Theater)
- **Verify full transitive closure (`normal`, `build`, AND `dev`):** Removing a direct dependency achieves zero isolation if an alternate path (`A → B → Heavy`), a `[build-dependencies]` edge, a `[dev-dependencies]` edge (including testkits like `worth-geometry-testkit`), or Cargo feature unification pulls `Heavy` right back in.
- **Warm edit-to-test touch proof:** Measure and record warm edit-to-test wall time after touching a file in the new leaf crate, confirming **zero** rebuilds of the cut heavy upstream crate.

### Lens 4 — Bidirectional Boundary Ratchets & Full Source-Guard Migration
- **Lock BOTH directions in `scripts/check_dependency_boundaries.py` (or repo boundary guard):**
  1. Register the new leaf crate (and any `-courts` crate) in `PURE_OWNERS` / `IDENTITY_OWNERS` / `CAD_LADDER` / `build/{crates,courts,inline-tests}.toml` with a narrow allowlist banning the cut heavy crate.
  2. Guard **every newly decoupled consumer crate** against re-introducing the cut edge on **ALL direct edges (`normal`, `dev`, `build`, including renamed/optional/target-gated)** AND **all transitive `normal` + `build` edges** (use the unified normal+build+root-dev traversal — never `normal`-only `production_closure()`!).
  3. Add unit tests covering `None`, `"dev"`, `"build"`, renamed edges, and transitive adapters.
- **Migrate EVERY source-policy & trust guard — zero silent escapes:**
  - Grep `scripts/guard/rules.toml`, `scripts/check_worth_trust.py`, `scripts/check_studio_ui_kit.py`, and `scripts/math_catalog.py` for the **old crate name and path prefix** (`crates/worth-app-*`, `crates/worth-drafting/src`, `worth-fluid`, `worth-build*`, etc.).
  - Every rule that protected the moved code (`receipt-mint-authority`, `radical-recipe-owner`, `authored-angle-type`, drafting display/filesystem isolation, Studio UI kit scans, float/JSON/unsafe bans) MUST cover the new crate in the same PR. Prefer shared owner groups over brittle per-crate path lists.
  - Ensure `#![forbid(unsafe_code)]` (or workspace lint inheritance), `<= 400`-line file caps, zero raw kernel floats, zero `HashMap`/`HashSet`, and zero internal `serde_json`.

### Lens 5 — Zero Silent False-Greens in Proofs, Mutants & Tests
- **Grep ALL moved file paths and symbols** across `proofs/lean/`, `proofs/quint/`, `scripts/proof_bindings/`, `mutants/*.json`, `*_conformance.py`, `*_mutants.py`, and `build/courts.toml`.
- **Update AND actively run affected harnesses:**
  - Every conformance and mutant runner MUST assert that **`>= 1` test actually executed** (`cargo test -p old-crate -- moved_test` runs **0 tests and exits 0** — a silent false-green!).
  - Confirm every mutant search snippet matches **uniquely** (exactly 1 occurrence in the target file).
  - Run `proof_scope.py --check` AND `proof_scope.py --paths <new_file>` explicitly (macros like `storage_for!` can hide stale bindings from `--check`).
  - Verify Lean `Assumptions & Code-Path Map` headers name real production symbols (never `#[cfg(test)]` helpers).
- **Zero dropped or weakened tests:** Compare exact `#[test]` and assertion counts before vs. after. Ensure every moved test module is wired in `tests/it/main.rs` and routed in `build/courts.toml`, and never replace a cross-binary/parity test with a weaker in-process check or shared stale output path.

### Lens 6 — Clean Rust Seams & Cargo Alias Discipline
- **No orphan-rule contortions:** If splitting forces ugly newtype wrappers, trait duplication, or `dyn Trait` erasure solely to appease Rust's orphan rule, reconsider the seam.
- **No error degradation:** Preserve typed domain errors; never collapse them into `String` or `InternalDefect` at the new crate boundary.
- **No module cycles:** Avoid `use super::*;` in child modules re-exported by `lib.rs`; use explicit direct imports.
- **Temporary Cargo package aliases (`old = { package = "new" }`):** Permitted strictly to avoid merge conflicts with concurrent active lanes touching consumer `.rs` files, **provided** the dependency boundary checker resolves real package names (never trusting alias keys alone) and the alias is documented cleanly.

---

## 3. Reviewer Checklist (Mandatory on Every Crate-Split Review Round)

When reviewing any crate split PR (R1 or R2+), inspect and explicitly report on all six items:
1. **Visibility diff (`pub` audit):** Any `private`/`pub(crate)` → `pub` change justified, with zero forged-invariant doors or exposed unchecked indexing.
2. **Authority check:** Zero duplicated constants/DTOs/classification logic or dead shims.
3. **Live transitive payoff:** `Cargo.lock` / manifest check confirming the cut actually removed the target heavy crate across normal/build (and dev where claimed).
4. **Guards & ratchets:** Bidirectional `normal + build + root-dev` boundary rules + unit tests + `scripts/guard/rules.toml` / `check_worth_trust.py` / `check_studio_ui_kit.py` / `build/*.toml` updated.
5. **Proofs, mutants & tests:** Zero stale paths in `proofs/lean/`, `scripts/proof_bindings/`, `*_mutants*`, `*_conformance*`, or `build/courts.toml`; zero-test rejection intact; test/assertion counts preserved.
6. **Seam quality:** Acyclic modules, typed errors, `<= 400`-line files, `#![forbid(unsafe_code)]`, zero raw floats / `HashMap` / internal `serde_json`.
