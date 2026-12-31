# WORTH

WORTH is an application engine written in Rust. Storage, access control,
reactive computation, branching and merging, time, and external effects all
run in **one engine**: one persistent copy-on-write tree, one commit fence, and
one declarative program that describes every rule.

## The problem: infrastructure that stops at the row

In most complex applications, the infrastructure stops at the database row.
The storage layer does not know about permissions. Permissions do not know
about caches. Caches do not know about live subscriptions. Live subscriptions
do not know about undo, branching or external side effects.

So every product team builds the same scaffolding again: access checks, cache
invalidation, idempotency tables, audit logs, tree reparenting, and
merge-and-approval flows. Each gap between those layers is somewhere bugs and
data leaks get in. A check written in a controller is not repeated in the
cache. An undo does not cancel the webhook. A live feed shows a row that a
fresh read would hide.

## The WORTH approach: one substrate, compounding primitives

WORTH moves the whole application substrate into a single engine. Every
table, index, relation, grant, schedule, effect record and derived value lives
in one structural copy-on-write tree (`worth-ptree`). Every change passes
through one commit fence. Because these primitives share one core, each one
strengthens the others instead of working against them:

- **Declare it once, and every path enforces it.** You put field policies
  (`#[worth(sensitive)]`, `#[worth(capability = ..)]`, `SecretField<T>`),
  ownership edges, invariants and action write-sets on your Rust types. Reads,
  writes, diffs, live streams, folds, undo and three-way merges all enforce
  them. Tightening a field policy causes a compile error at every place that
  read the field whole.
- **Branches are cheap, so you can use them everywhere.** A branch is a
  pointer to an immutable root, so forking takes `O(1)` time and copies no
  data. The same mechanism gives you previews, undo and redo, workspace
  gestures, review branches, structural three-way merges and sandboxed
  environment forks, for any domain.
- **Derived state stays correct.** Each branch head's derived outputs live
  in one reactive graph (`worth-signal`) over that head's row tree.
  Producers, live queries and folds re-evaluate only what a commit touched,
  so a live view always agrees with what a fresh read at the same commit
  would return. Forking a branch forks this graph in `O(1)` time too.

### A concrete example: moving a row to a new parent

Moving a task to another project, a folder into another folder, or a line item
to another invoice usually takes hundreds of lines of hand-written code per
team. That code has to check that the user can see all three rows and write
both parents. It has to refuse cycles, keep unique keys unique under the new
parent, invalidate caches, update live views and the access-control closures,
and appear correctly in merge previews. Teams often miss one of these steps.

In WORTH, moving a row is one primitive, `draft.reparent(row, new_parent)`:

- **Authority:** the spine authorizes the write on the row, on the old parent
  and on the new parent. If the writer is refused any of the three, the move
  is refused. If the writer cannot see the old parent, the error is the same
  as for a missing row, so nothing about that parent leaks.
- **No cycles by construction:** an ownership cycle between entity types does
  not compile, so no row can become its own ancestor.
- **Invariants are checked on the new parent:** a move that breaks the new
  parent's invariant is refused as a whole.
- **Everything downstream updates in the same commit:** the owned key and the
  cascade follow the row, and live views and folds update.
- **Merges see the move as one change:** `branches.review(ReviewTarget::Merge(source))?` shows
  the old owner edge removed and the new one added.

```rust
use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, Counter};
use worth_query_decl::{EntityRef, RebacPolicy, WorthAction, WorthEntity, WorthQuery};
use worth_query_host::{Disclosed, Error, Pace, Run, Session, SnapshotRead};

#[derive(WorthEntity)]
#[worth(name = "pm.project")]
pub struct Project { pub name: BoundedString<64> }

#[derive(WorthEntity)]
#[worth(name = "pm.task", owned_by = Project, key = number)]
pub struct Task {
    pub number: u32,
    pub title: BoundedString<128>,
    #[worth(sensitive)]
    pub cost: i64,          // readers without ReadSensitive see `Withheld`
    pub edits: Counter,     // concurrent increments merge by summing
}

#[worth_query_host::action(name = "pm.move_task", subject = task, writes(Project, Task))]
pub fn move_task_action(
    draft: &mut Draft<'_, Planner, MoveTaskAction>,
    task: EntityRef<Task>,
    to: EntityRef<Project>,
) -> Result<(), Error> {
    draft.reparent(task, to)
}

#[derive(WorthQuery)]
#[worth(name = "pm.tasks", from = Task, ability = ReadSensitive, order_by(number))]
pub struct Tasks;

worth_program! {
    pub struct Planner;
    name: "pm.planner",
    declare: [Project, Task, MoveTaskAction, Tasks],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn move_task(s: &Session<Planner>, task: EntityRef<Task>, to: EntityRef<Project>) -> Result<(), Error> {
    // An installed action is authorized on its declared subject and both
    // parents, checked against every invariant, committed through the one fence.
    s.act(Run::fresh(MoveTaskAction { task, to }))?
        .executed()?;

    // The one read door: a pinned, disclosed snapshot.
    let pin = s.pin()?;
    let project: Project = pin.row(to)?;   // all fields open: read whole
    let view = pin.view(task)?;            // TaskView exposes cost as Disclosed<i64>
    if let Disclosed::Present(cost) = view.cost { /* this reader may see it */ }
    // The sensitive cost field rules out both pin.row(task) and pin.get_row(task).

    // The one live primitive: a query kept current, folded in O(k log N).
    let mut live = s.live(Tasks, Pace::immediate())?.with_fold(Task::COST);
    live.poll()?;
    let _total = live.folded();            // sum/count/min/max of what this reader sees
    Ok(())
}
```

Every symbol above is real and exported by the two consumer facades. This
exact program has been compiled and run against `master`. For an end-to-end
walkthrough that opens a home, registers principals, grants rights, branches
and merges, see [Build an application](docs/build-an-application.md).

## Built for AI agents and auditors

In a typical application, the business rules are spread across controllers,
ORM hooks, middleware, cache-invalidation code and ad-hoc permission checks.
That is fragile for humans, and dangerous for code an AI writes: one missed
check can leak data without any error. WORTH is built so that an agent can
both write the application and operate inside it.

**When an agent writes the code:**

- **One readable source of truth.** A single typed `worth_program!`
  declaration lists every entity, field policy (open, `sensitive`,
  `capability`, `SecretField`), ownership edge, action write-set, invariant,
  query ability and branch rule. An agent or a human auditor reads one place,
  not twenty.
- **The compiler and the spine are the guardrails.**
  - A whole-row read of a gated entity does not compile. Gated rows are read
    through `<Entity>View`, and only `AllOpen` entities can be read whole.
  - A write the action does not declare does not compile (`Writes<E>`).
  - An ownership cycle does not compile.
  - An invalid storage, governance or index declaration is refused by
    `ProgramDecl::assemble` before a home opens.
  - Invariants run inside the commit fence, not in application code, so
    generated code cannot forget to run them.
- **You can trace every change.** Every commit goes through one linearized
  fence and carries a structured `CommitMeta` record (actor, time, summary).
  Sessions read this history, disclosed, through `commit_log` and
  `commit_info`. Derived values can explain themselves with `why_changed`
  (in `worth-signal` and the relational history view). Keyed runs (`Run::with_request_key` with a `RunKey`) commit at most once and replay
  their receipt on retry. A twin-world certification kit (`certify` in
  `courts/dst-court`) checks mechanically that nothing a reader may not see
  changes what that reader observes.

**When an agent works inside a running application:**

- **Exploring is free and has no side effects.** Forking takes `O(1)` time and
  copies no data. Speculative branches (memory-only forks and unadopted
  gestures) refuse effectful actions outright, and environment forks start
  with an inert effect posture. One agent, or dozens in parallel, can fork
  live state, try multi-step plans, inspect the derived consequences, and
  throw away dead ends. None of this can send an email or start a payment.
- **Autonomy, with production still governed.** A winning branch lands
  through the same merge fence as any human change. `branches.review(ReviewTarget::Merge(source))?`
  returns a plan sealed by its digest. `review.commit(approval, proof)?`
  checks declared invariants, branch protection (`forbid_direct_writes`,
  `require_distinct_approver`) and approvals minted by the approver's own
  session. Agents get real autonomy, but no unchecked write access to
  production state.

## Verification

Correctness is checked at four independent layers. See
[architecture § Verification](docs/architecture.md#4-four-layer-verification):

| Layer | What runs | Where |
|---|---|---|
| Inline Verus kernels + mutants | 10 production kernels proved in place (codec, exact sum, ptree plan, exec, merge, signal, store, authz, relational, host); every body mutant must be refused | `tools/verus/kernel_suite.py` |
| Lean 4 theorems + mutants + Rust conformance vectors | authz, relational, store, signal, secret custody, host soundness, cross-crate composition; `sorry` and custom axioms refused | `proofs/lean/`, `tools/lean/run_lean.py` |
| Quint models + mutants + Rust ITF traces | session lifecycle, store recovery, ReBAC, async/temporal, semantic git, workspace undo, whole-system lifecycle | `proofs/quint/`, `tools/quint/` |
| Deterministic simulation + twin worlds | seeded, fault-injected matrices over the core's public APIs; `certify` judges fresh-view equivalence, zero-write reads and S8 non-interference | `courts/dst-court` |

## Workspace layout

The workspace is a single strictly acyclic Cargo DAG of 24 core packages.
`tools/v2_guard.py` and `tools/v2_guard_boundaries.py` enforce the dependency
edges and the banned tokens on every PR.

| Path | Package | Role | Prod LOC |
|---|---|---|---:|
| `crates/` | `worth-id` | Opaque handles: `EntityId`, `BranchId`, `CommitId`, `Stamp`, incarnation fences | 1.5k |
| | `worth-value` | One value model, schema descriptors, canonical codecs, secret custody, clocks | 6.3k |
| | `worth-expr` | Typed, metered, bitwise-deterministic expression language | 12.5k |
| | `worth-ptree` | The one persistent CoW B+tree: `O(1)` clone, summaries, paged `Resident`/`Cold` nodes | 4.0k |
| | `worth-exec` | Budgeted, cancellable work whose answer does not depend on the thread count | 3.5k |
| | `worth-merge` | Verus-proved three-way merge decisions and ancestry walks | 3.7k |
| | `worth-signal` | Pure, zero-I/O reactive graph: glitch-free settle, early cutoff, async nodes, `why_changed` | 12.9k |
| | `worth-store` | WAL with group commit, recovery epochs, unified checkpoint, paged cache, blobs, `Media` | 27.4k |
| | `worth-authz` | ReBAC authorization and S8 disclosure over a borrowed `FactReader` | 10.4k |
| | `worth-schema` | Aspect, relation, index, disclosure, naming, invariant and branch policy declarations | 2.6k |
| | `worth-relational` | Installed schemas, MVCC rows, commit validation, tracked producers, indexes, naming and read views | 84.6k |
| | `worth-home` | Home runtime, commit publication, recovery, subscriptions, effect dispatch and schedules | 23.7k |
| | `worth-macros` | Declaration derives and `worth_program!` | 6.5k |
| | `worth-query-decl` | **Consumer facade:** declarations as types | 18.0k |
| | `worth-query-settle` | Governed lowering, producer bindings and confined settlement | 8.8k |
| | `worth-query-runtime` | Internal shared core behind `host`, `open`, and `ops` (allowlisted callers only) | 8.5k |
| | `worth-query-host` | **Consumer facade:** `Home`, `Session`, the write/read/live doors, opaque 8-byte `Error` | 27.1k |
| | `worth-query-open` | **Composition & boot facade:** `HomeBuilder`, `PartBuilder`, `HomeConfig`, `IsolatedHome`, recovery | 1.4k |
| | `worth-query-ops` | **Operator facade:** `OpsHome`, `HomeWorkerBuilder`, backups, archives, effects, schedules, diagnostics, replicas | 2.9k |
| | `worth-http` | Typed HTTP, SSE, WebSocket and shared binary framing | 8.2k |
| | `worth-net` | Mutual TLS, binary live projections and the daemon | 3.3k |
| | `worth-devtools` | Governed inspector dock, transaction tap, effect provider checks, offline store inspection CLI | 5.3k |
| | `worth-sso` | Access tokens signed by ML-DSA-65 and Ed25519 together, the signing key ring and HTTP admission | 10.2k |
| | `worth-jobs` | External job leases and admission of signed results | 8.8k |
| `packages/` | `worth-review-pkg` | Userland change review built on `worth-query-decl` and `worth-query-host` alone (the firewall proof) | — |
| `courts/` | `dst-court`, `store-perf-court`, `signal-perf-court`, `cad-graph-court` | Deterministic simulation and allocation/perf gates, outside the core | — |
| `proofs/` | — | Lean 4 projects and Quint models with recorded ITF traces | — |
| `tools/` | — | `v2_guard*.py`, `query_host_surface.py`, `proof_scope.py`, Verus/Lean/Quint runners | — |
| `skills/` | — | Repository review and QA skills for agents | — |

**Application domain logic depends on `worth-query-decl` and `worth-query-host` only; entrypoints add `worth-query-open` to boot/recover homes and `worth-query-ops` for operator maintenance, workers, backups, and diagnostics.**

## Quick start

```bash
# Tier-1 tests and doc-tests (CI: .github/workflows/v2.yml)
cargo nextest run --workspace --exclude dst-court
cargo test --workspace --doc

# Release courts: allocation gates and deterministic simulation
cargo test --release -p signal-perf-court
cargo test --release -p dst-court                       # replay: WORTH_DST_SEED=<u64>

# Core shape guard: DAG, banned tokens, blast radius
python3 -B tools/v2_guard.py --blast-radius --table
python3 -B tools/v2_guard_selftest.py --check-anchors   # full self-test: drop the flag
python3 -B tools/proof_scope.py --check                 # proof tracks match the tree

# Formal verification (CI: .github/workflows/v2-proofs.yml)
python3 -B tools/verus/kernel_suite.py check            # needs VERUS_BIN
python3 -B tools/verus/kernel_suite.py mutants
python3 -B tools/lean/run_lean.py build proofs/lean/authz --manifest proofs/lean/authz/theorems.json
python3 -B proofs/lean/authz/mutants.py
python3 -B proofs/quint/host/check_models.py            # also: store/, relational/
python3 -B tools/proof_scope.py --diff origin/master    # which proof tracks a change needs
```

The toolchain is pinned to Rust 1.99.1 in `rust-toolchain.toml`.

## Documentation

| Read | For |
|---|---|
| [docs/architecture.md](docs/architecture.md) | The ten primitives, the crate DAG, the fail-closed front door, the verification story |
| [docs/build-an-application.md](docs/build-an-application.md) | Declaring a program and running it through the real host API |
| [AGENTS.md](AGENTS.md) | Hard laws, verification commands and review routing for contributors and agents |
| [REVIEW.md](REVIEW.md) · [CONTRIBUTING.md](CONTRIBUTING.md) | Review policy and contribution process |

## Status

WORTH v2 is under active construction on `master`. The crates are not yet
published to crates.io; depend on them by git or path. The facade APIs shown
here are current and covered by their crates' test suites.

## License

WORTH is **source available** under the [Business Source License 1.1](LICENSE).
Production use is free below US $10 million in combined annual revenue. Above
that, production use needs a commercial license. Each version converts to
Apache 2.0 no later than four years after its first public distribution. See
[COMMERCIAL-LICENSING.md](COMMERCIAL-LICENSING.md). Contributions require the
[Contributor License Agreement](CONTRIBUTOR-LICENSE-AGREEMENT.md).
