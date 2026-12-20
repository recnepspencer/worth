# Governed test cost

The source census covers the root workspace, including courts and packages.
In checkouts with separate Query, Bank or Store manifests, `--all` also
reports each of those workspaces. Timings, CPU parallelism and setup
frequency are telemetry and never decide whether a test passes.

Qualification inherits the checkout's pinned compiler and committed Cargo
profiles/configuration. It refuses external profile, incremental, compiler,
toolchain and Rust flag overrides before discovery or execution, including
direct census commands, wrapper commands and standalone prebuilds. Build
identity and cache/parallelism settings retain their existing owners. Explicit
IR instrumentation remains a separate measurement, not landing qualification.
The Query full gate owns a nonincremental Cargo invocation to avoid rustc
incremental-state crashes during qualification. Its unit graph and compiler
capture record that resolved mode; ordinary builds keep the checkout defaults.
Historical captures with the earlier debug/cold-probe overrides remain honest
records of those inputs; they are not clean qualification of a newer checkout.

`source_roots.py` resolves Cargo-declared and automatic target sources for both
source enforcement and LLVM ownership. It includes binary unit tests under
`src/bin/*.rs` and `src/bin/*/main.rs`, honors each automatic-target flag and
edition, and refuses missing or ambiguous declared sources. Small fixture
probes compare discovery with real `cargo metadata`; no compilation is needed.

`source_documents.py` keeps selected test text and enclosing lexical context
together. Imported command names and executable constants remain resolvable
without counting unrelated production calls. Named helpers referenced by test
code, including associated and trait-default methods, enter a conservative
same-target source closure. Literal `include!`
sources retain their real paths; selected unresolved includes refuse the census.

Store's independent products carry the native build's observed workspace
features. The prebuilder compares shared library feature/profile/output
identities even when Cargo reports them fresh; cached duplicate graphs cannot
escape this guard. Standalone Store prebuilding requires `--native-build` with
the native capture directory. Existing executable manifests retain their schema.

```text
python scripts/test_cost/census.py --all --check-sources
python scripts/test_cost/run_lane.py --workspace store
python scripts/test_cost/llvm_measure.py --workspace store --cargo-profile ci-test
python scripts/ci/root_gate.py
python scripts/ci/query_gate.py --list
python -m unittest discover -s scripts/test_cost -p test_*.py
```

`run_lane.py` executes every nonignored partition by default, including ordinary
cost cases and doctests. It never runs scheduled scale cases or ignored tests.
An explicit `--all --output PATH` source census writes one report under each
workspace subdirectory of PATH. Filtered runs prove only their selected subset. A complete nextest inventory is
not evidence that those tests executed: `executed-coverage.json` separately
compares terminal observations with the requested identities.

## Complete root qualification

Run `python3 scripts/ci/query_gate.py root-landing` (equivalently
`python3 scripts/ci/root_gate.py`) from the repository checkout. This supported
entry selects every nonignored root category and doctest, builds compiler and
proof prerequisites once outside court processes, and supplies
`WORTH_PREBUILT_COMPILER_OUTCOMES` and `WORTH_PREBUILT_PROOF` before executing
selected compiler/proof courts. Query uses `query-landing` with the same owner.

Raw `cargo test`/`cargo nextest run` without the outer prebuild is not full
qualification: compiler/proof courts deliberately refuse missing receipts.
Do not interpret those refusals as product failures, skip those courts or run
Cargo inside a court. Use the supported entry above. Focused run_lane selection
also derives the required prerequisites from the actual selected test identities.

The foreign-schema consumer court uses its real consumer workspace check
session, including all three successful counterparts, prepared by the outer
runner; the court itself only reads attributed receipts.

## Compiler diagnostics and recording

Native builds and compiler prebuilds inherit the same committed rustflags.
`--verbose` is declared once in `.cargo/config.toml`: full concrete types keep
compiler diagnostics independent of random `.long-type-*` output filenames.
The prebuilder adds no presentation flags and does not suppress dead-code
warnings. Changing this shared configuration invalidates existing compiler
caches once; the unit-input drift and duplicate-graph checks remain enabled.

Review stale diagnostics with the owning recorder, using the actual receipt
channel supplied by the outer prebuilder:

```text
cargo run -p worth-testkit-compiler --example record_denials -- path/to/fixture.rs
cargo run -p worth-testkit-compiler --example record_denials -- --write path/to/fixture.rs
```

The default is a JSON comparison only. `--sources-from PATH` accepts an explicit
JSON list. Recording uses the court's attribution, environment validation and
existing complete-diagnostic masks; it refuses a compiled or unobserved source.
The writer refuses warning-bearing output: remove incidental lint causes from
the fixture before recording. Before writing, establish that the current denial reaches the protected action.
A stale import or argument error is not evidence of the intended private field,
phase or ownership boundary. Repair that fixture and demonstrate a killing
mutation before accepting its new snapshot.

## Ownership and enforcement

Fresh Cargo artifacts are retained as `reused_artifacts` for compiler-input validation. They do not consume a compilation allowance. Native and prebuild uses of a shared unit must agree even when both are cache hits; the retained invocation unit plan identifies the command flags and configuration behind a drift refusal.

Input fingerprints follow Cargo's unit scope: trailing `cargo rustc` arguments belong to its selected roots, and incremental mode is carried by each unit's resolved profile. The complete invocation contract is still checked before execution. An incremental override without resolved profile evidence refuses rather than discarding an unknown input.

The snapshot warning court scans every tracked `.stderr`. `snapshot_warning_residuals.json` names the four unchanged UI residuals filed as #117. Unlisted warnings fail; a listed file that disappears or becomes warning-free also fails, requiring its residual entry to be removed. The manifest does not filter discovery or compiler diagnostics.

`snapshot_warning_policy.json` pins the reviewed residual set and names its open filed issues without a network dependency. A new tag or path cannot acquire admission by being added only to the live manifest. Fixing debt requires removing its stale live entry and updating the reviewed policy; closing the final residual also removes that issue from the open list.

Lint-allowance qualification is a separate refusal probe. Adding `-A unreachable_code -A unused_imports` only to compiler prebuilds changes shared compiler inputs: receipt courts must still pass, but the raw gate is expected to exit 1 for `unplanned-compiler-input-drift` (and `duplicate-graph` if the changed unit compiles again). Record those categories and the raw exit explicitly, SHA-restore the prebuilder, then run the ordinary supported gate with unchanged flags. A passing receipt court alone is not a green qualification, and this probe never widens the #112 ratchet.

* `source_scan.py` and `ratchet.source_violations` refuse Cargo, cargo_metadata
  and trybuild calls in tests, courts and testkits. This check belongs here
  pending the coordinator's replacement boundary checker; this task does not
  modify `tools/boundary-check`.
* `CargoRunner` captures compiler JSON, command, revision, dirty status, start,
  end and exit code. Immutable retained copies live in `target/lane-evidence`.
  Metadata reuse prevents nextest execution from rebuilding the graph.
  Direct Cargo commands supplied to `census.py` use this same planned runner;
  non-Cargo wrappers retain their parent capture and registered nested captures.
  Known aliases of one capture are counted once, while distinct invocations
  remain separate even when their contents match. Historical markerless logs
  use only their leading command header for outcome interpretation; missing
  declarations cannot turn cached artifact observations into verified budgets.
* `budgets.json` declares build profiles and per-lane compiler-unit budgets.
  Cargo's unit graph declares each required package/target, physical compilation
  platform, check/codegen output, profile and transitive dependency-feature
  graph before execution. Native host/target consumers can share a physically
  identical linked unit; usage breadth is telemetry, not a second allowance.
  The maximum remains one. Identical units in another directory still collide;
  changed flags do not mint units. Command, environment, configuration, manifest
  and lockfile guards refuse drift. Artifact hashes remain observations only.
  `RUSTC_BOOTSTRAP=1` is scoped to Cargo's non-compiling `--unit-graph`
  subprocess; the real pinned compiler invocation never receives that override.
  Failed targets emit errors without successful artifacts. Their exact declared
  package/target/source proves one failed attempt per Cargo invocation, regardless
  of the number of error diagnostics. The budget combines those attempts with
  fresh artifact compilations; the artifact census remains unchanged. Ambiguous
  failed-unit attribution refuses. Cached warnings and diagnostics printed by a
  running court do not establish new compiler attempts.
  An unsuccessful build without an attributable failed unit is an explicit
  unknown outcome, including a compiler process crash that emits no diagnostic
  JSON. It cannot pass as measured zero work. A successful `build-finished`
  closes compilation before a test/run runtime exit; failed non-compiling
  unit-graph declarations remain preflight failures, not compiler attempts.
* The runner builds process helpers as independent executable targets. Tests
  read typed prebuilt manifests and refuse missing or malformed observations.
  They never silently build a fallback.
* `compile_batch.py` runs actual fail fixtures together with
  `cargo check --workspace --bins --keep-going`, or the explicitly declared
  codegen `cargo build` stage, once per required graph and stage.
  Separate generated packages preserve each declared direct-dependency audience;
  an unrelated fixture cannot make a forbidden dependency available. It copies
  the owning workspace lockfile, checks dependency lock consistency and
  attributes diagnostics through real compiler spans. A dependency error or
  an unattempted fixture cannot satisfy a denial.
* Store's production fixture graph rejects certification and test features.
  `certification_authority_is_absent_in_the_production_environment` is an
  unconditional court test reading that independent production observation.
  Certification-enabled court dependencies cannot supply this evidence.
* Supported programs formerly passed to trybuild are ordinary executing court
  tests. Their bodies remain compiled by their owning court. Duplicate textual
  copies of root Proof supported fixtures have one source owner; crash sweep
  continuations are never deduplicated.
* `llvm_measure.py` measures the complete workspace feature graph with one
  `cargo test --workspace --all-targets --no-run` invocation. Measurement-only
  compiler flags emit IR and retain linking; no test body executes. Exact Cargo
  source, target, profile, features and hashed artifact filenames identify each
  IR file. `cargo llvm-lines --files` attributes generic instances without more
  compiler sessions. IR size is a compile-cost proxy, not elapsed build time.
* CPU accounting includes child processes. Generated slot reservations use
  measured CPU/wall ratios; missing CPU accounting stays unmeasured. Existing
  reservations remain until measurements exist. Committed sparse reservations
  retain provenance in `slots/<workspace>`. Hashed sample archives preserve
  measurements in fresh checkouts without historical `target` files. Bounded
  schema-2 catalog trees retain every immutable sample and source header without
  growing index files. Nextest reservations use the actual pool clamp; standalone
  executables retain CPU observations without a nextest reservation. Partial
  runs retain earlier samples and use the maximum successful observation.
  Explicit claim resolutions change pending notes independently of CPU timing.
* `coverage.py` proves structural selection; `complete_coverage.py` adds
  rustdoc-owned identities; `executed_coverage.py` rejects missing, repeated,
  unknown, failed or actually executed ignored cases. Harness-free programs
  execute their independently built main exactly once.
* Store's bounded sweep pool drains every case, joins every worker and reports
  failures in input order. Independent cases receive worker-local mutable
  state. Shared-state loops remain judgement work.
* Store setup recording lives in a closed-court testkit. Fingerprints include
  the complete recorded builder inputs. Disabled observation changes no builder
  behaviour; uninstrumented builders remain unmeasured.

## Requirement-to-test map

| Requirement | Executable evidence owner |
|---|---|
| Build artifacts and duplicate causes | `test_logs.py`, `test_ratchet.py`, `test_cargo_capture.py` |
| Nested compiler-call source boundary | `test_source_scan.py`, `test_rust_calls.py`, `test_workspace.py` |
| LLVM totals and helper attribution | `test_llvm_measure.py`, `test_llvm_artifacts.py`, `test_llvm_bulk.py`, `llvm_probe.py`, `test_logs.py` |
| CPU/slots and generated policy | `test_account.py`, `test_account_windows.py`, `test_telemetry.py`, `test_measured_slots.py`, `test_policy_catalog.py`, `test_slot_policy_catalog.py`, `test_reservations.py` |
| Repeated construction observations | `test_telemetry.py` |
| Sleep, timeout and polling census | `test_source_scan.py` |
| Exact nonignored selection and execution | `test_coverage.py`, `test_complete_coverage.py`, `test_executed_coverage.py`, `test_doc_contracts.py` |
| Full attempt history and selective repair provenance | `test_capture_report.py`, `test_verification_lineage.py`, `test_evidence_index.py` |
| Independent prebuilt executables | `test_store_prebuild.py`, `test_standalone.py`, `test_prebuild.py` |
| Real batched compiler fates and lockfile | `test_compile_batch.py`, `test_compiler_prebuild.py`, `compiler_probe.py` |
| Isolated declared dependency audiences in one batch | `test_compiler_audiences.py`, `test_fixture_graph.py` |
| Production certification absence | `test_compiler_prebuild.py`; `worth-testkit-compiler` production-denial tests; Store production-absence court |
| Clean supported-program migration | `test_pass_cutover.py`, `test_supported_programs.py` |
| Exhaustive independent sweep rewriting | `test_sweep_cutover.py`; Store sweep pool court tests |
| Store court selectors and categories | `test_store_plan.py`; `store-test-runner` plan tests |

## Evidence limits

Historical Landing 1 logs do not retain compiler-artifact JSON, per-process CPU
or construction fingerprints. Such cells are unknown, not zero. The historical
source census identifies its source revision separately from the earlier lane
timings. New build-only coverage is explicitly distinct from runtime coverage.

Serial workspace testing may be removed from a landing set only after its full
nonignored coverage, including harness-free programs and doctests, is proved
and the selected partitions have execution evidence. The TLC script lane keeps
its separate claim.

Known-cost validation preserves counterevidence. A named sequential oracle with
no matching whole-pool rule is reported with every searched rule; it cannot be
claimed to reserve the pool merely because an input description says so.
`verification_lineage.py` retains each failed attempt and every rerun separately.
A composed repair history is never presented as one green execution.

The declared-audience decision retires import-only dependency minimization from
commit `522c480f3d`. Its `unused_testkit_is_not_a_compiler_fixture_dependency`
assertion and the relocated-fixture expectation described the wrong graph:
negative imports and rustc's asserted suggestions depend on names available to
the original caller, including unreferenced declarations. Their replacements
assert the complete producer audience, exclude unrelated court dependencies,
and preserve target conditions. Every compiler fixture and diagnostic claim is
retained.

## Resource policy denial fixture composition

The former `resource_policy_proof_artifacts_cannot_be_deserialized` bundle
contained 21 `DeserializeOwned` denials and exceeded the 400-line snapshot cap
after the actual compiler's Serde suggestion update. Its bundle identity is
retired solely for this responsibility split; no type claim or diagnostic is
retired. `resource_policy_descriptor_artifacts_cannot_be_deserialized` retains
the original first 11 assertions for descriptors, validated declarations,
compatibility and lowered policy artifacts. The decision counterpart retains
the last 10 assertions for decision plans and revalidation proofs. The original
court test calls both fixtures, preserving all 21 assertions and all 21 complete
E0277 blocks. Golden changes rebase only fixture filenames, source coordinates
and source snippet gutters; error codes, labels, trait requirements and example
lists are unchanged from the current original snapshot. The separate nullable
optional codegen-stage fixture and its proof-gap ruling are unchanged.

The decision to preserve the original Root caller pattern grammar retires
`recursive_or_character_class_globs_require_explicit_expansion`, introduced in
commit `7910247d6d`. That reader test wrongly required refusal of valid caller
patterns such as `[a-f]*.rs`, `[g-r]*.rs` and `[s-z]*.rs`, which already existed
at base `1c4b93bb9a`. Standard `glob` pattern support and malformed-pattern
refusal tests replace that incorrect claim. No fixture membership, compiler
denial or named implementor assertion is removed or narrowed by this decision.


The batched Root production graph enables `serde_json/raw_value`. Thirteen
existing denial snapshots therefore name `RawValue` in the compiler's first
eight example implementors instead of the former eighth tuple example. These
snapshots now assert the actual complete examples; no named implementor is
masked by the renderer. Every target type, missing trait, error code, source
span, bound and denial claim remains checked. The old example order described
separate pre-batch dependency graphs and is retired by this required batching
cutover; it was not the target type's serialization authority claim.

Compiler proof stages are declared in `compiler_stages.json` before batching.
Unlisted fixtures use metadata checking; an explicitly listed codegen fixture
uses a normal `cargo build --workspace --bins --keep-going` batch with its
original direct dependency audience and production feature audit. Stages enter
the environment recipe identity and receipts. No stage is inferred from an
artifact hash, a compiler failure, or the old snapshot's text. The Root
`nullable_optional.rs` claim requires code generation: its generic inline const
is evaluated during instantiation. A successful check cannot satisfy its
denial; the existing reader still requires the exact attributed E0080 snapshot.
The coordinator's proof-stage ruling authorizes this stage split. No product,
fixture, expected diagnostic, court identity or test membership is changed.

For codegen E0080 diagnostics rustc can emit the fixture callsite in a separate
`the above error was encountered while instantiating` note. The reader binds
that note to its immediately preceding error group, requires the exact fixture
span for every group, and still compares all rendered diagnostics. An unrelated
note, a note preceding an error, or a foreign callsite cannot supply attribution.
Check-stage outcomes cannot use this codegen-specific route.

Lane evidence may live outside the checkout with `--out` (or run_lane `--output`). Telemetry retention keeps its resolved locator; the history owner stores repository-relative names for internal captures and absolute names for external captures. The build ratchet still runs before qualification succeeds.
