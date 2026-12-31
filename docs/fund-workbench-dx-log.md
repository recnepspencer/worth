# Fund Workbench developer notes

These observations cover building the Phase 2 program and driving it as a
Phase 3 consumer. Paths start at the repository root. The examples use only
the public declaration, host, HTTP, jobs and SSO facades. Source references
identify where a diagnostic, rule or example could change.

## A. Fix before CAD GU Specs 5–10

### Blocking S8 discrepancy on newly emitted public lots

The two external roles agree byte for byte when the public lots already
exist and hidden positions, fees, spreads, deadlines and jobs change.
The opposite order fails. The active regression at
`packages/fund-workbench/tests/suite/s8_external_counterparty_twins.rs:264`
creates the public trade **after** a sensitive edit. Reproduce it with
`cargo test -p fund-workbench --test suite a_private_fee_or_alpha_change`.

| Previous private write | Public lot slot seen by both broker and vendor |
|---|---|
| Alpha 350 cents and LP fee 30 bps, twice | 605474267694133979 |
| Only the fee changes to 175 bps | 4206318958927939261 |
| Only alpha changes to −9,500 cents | 1979783421285263614 |

Both fields read as withheld. The public Trade ID, desk, ticket and amount
agree. The subsequent `Positions` result exposes a different holder ID.
This violates the requested byte equality. The experiment does not show
that a reader can recover a specific fee from an ID.

The relevant platform path is
`crates/worth-relational/src/commit/emissions/write.rs:247`. Ranked
allocation at `crates/worth-relational/src/commit/tx.rs:227` includes
`distinction()`, which includes the full parent head at line 172.
Investigate an identity input independent of private parent contents at
this owner. Preserve uniqueness across independent births, forks, undo
and replay. Keep both orderings under test. No consumer ID rewriting,
suppression, ignored test or change to the platform is included here.

### Diagnostics and discoverability

| Priority | What happened on first use | Smallest useful change |
|---|---|---|
| 1 | A ranked Trade and an emitted PositionLot nested under Desk under Fund compiled. Opening Home reported “emitted rows require exclusive producer ownership” even with one writer. The writer's outermost class and the emitted row's immediate owner differed. | Split the owner mismatch from the other refusals at `crates/worth-relational/src/schema/emissions.rs:64` and `:79`. Name the producer, emitted table, actual root and required owner in the schema diagnostic. Show the separate account root used at `packages/fund-workbench/src/settlement.rs:47`. |
| 2 | The app guard recommends a link, owner or justified weak reference for three managed fields. The answer and family derives reject that weak annotation. The findings are `packages/fund-workbench/src/close.rs:108` and `packages/fund-workbench/src/var.rs:93` and `:102`. | Teach `tools/worth_app_guard/rules/unclassed_ref.py:33` to recognize the answer subject and family owner positions from `crates/worth-macros/src/schema.rs:24` and `:380`. Keep checking other references on those rows. Add positive and negative controls. No ratchet was added. |
| 3 | A field-only memo ceiling on the mark caused `OutsideFootprint` when reading DeskNav. The recipe already declared the reduction. Phase 2's full portfolio fold and reduction also produced `ForeignView` during preview. The worked preview today reads the settled blotter. | Explain the interaction between explicit reductions and a field ceiling at `crates/worth-query-host/src/read/memo/fields.rs:92`. Include the attempted source in the refusal at `crates/worth-query-host/src/read/memo/confined.rs:185`. Add a nested fold and reduction example to the preview contract at `crates/worth-query-host/src/session/preview.rs:29` and verify which reads it admits. Phase 3 tested blotter adoption only. |
| 4 | Structural admission happens in stages. Repeating `structural` on Desk fails at expansion. A verdict payload or refusal outside the profile surfaces only at Home open. Making the settlement account structural reached the period's weak run through the signoff recipe. A structural job mandate containing a blob field failed at compile time. | Cross-link the root-only diagnostic at `crates/worth-macros/src/schema.rs:82` to the transitive checks in `crates/worth-query-decl/src/program/structural.rs:39` and `:148`. Show the path through a check output, refusal, weak reference and blob in a small example. Keep settlement accounts ordinary and the directory structural. |
| 5 | Remote work was hard to assemble from the APIs. The worker gets pushed a signed assignment. It fetches input, renews, uploads packs and posts a family completion. The two facades both export `InlineBytes`. A missing destination protection surfaced as HTTP 503 during staged completion. | At `crates/worth-jobs/src/serve.rs:37` link the assignment to the routes at `crates/worth-jobs/src/http.rs:268`, packing at `crates/worth-jobs/src/family_custody.rs:86` and the protected intake example at `packages/fund-workbench/tests/suite/external.rs:182`. Call out the owned buffer at `crates/worth-query-host/src/lib.rs:231` versus the const-generic field at `crates/worth-query-decl/src/lib.rs:115`. Put the protection prerequisite in operator docs and keep worker refusals coarse. |
| 6 | A reviewed action with declared input accepted a bare key at compile time and failed at execution. It was easy to miss that closure inputs belong in the request digest. | Put the non-empty request example from `packages/fund-workbench/src/close.rs:263` next to `crates/worth-query-host/src/session/mod.rs:291`. Link `RunKey::with_request` and the bare-key refusal at `crates/worth-query-host/src/write/keyed.rs:69`. The session itself constructs the keyed run at line 93. |
| 7 | The app guard's positional package invocation fails in argument parsing, before any scan. | Show the two named arguments in the error at `tools/worth_app_guard/check.py:46`. The working invocation is `python3 -B tools/worth_app_guard/check.py --root packages/fund-workbench --manifest packages/fund-workbench/worth_app_guard.json`. |
| 8 | The Phase 2 ownership scan treated use of reviewed actions and keyed runs in a consumer as a second owner. Four errors reproduced on the old scanner. | Already corrected for these public calls in `tools/v2_guard_ownership.py:106`. Keep the qualified and imported controls at `tools/v2_guard_ownership_cases.py:51`. Run `python3 -B tools/v2_guard_selftest.py --ownership` when editing that rule. |

## B. Acceptable / by design

### Ownership, geometry and identity

- The directory and each settlement account have different disclosure
  boundaries. The account's link to a class child cannot generally request
  target ability. Class members share authority with their owner. The
  scoped hedge uses the named-pick exception at
  `crates/worth-query-decl/src/program/governance.rs:123`.
- A single SwapLeg table cannot have two writers. Pay and receive tables
  have separate writers and each targets its opposite. One settlement can
  publish a cycle without either producer reading an unfinished row.
- Rank and its partition relation are separate declarations. A draft
  exposes reach directly. The tracked edit view supplies the bounded
  neighbor reads needed to rebook. Check both directions before moving a
  trade. Class membership is immutable, so rebooking deletes and inserts in
  one draft and carries a split as two fills.
- A ticket number alone gave `DuplicateBirth` when a reinstated fill was
  rebooked. The authored trade is the renewable occurrence at
  `packages/fund-workbench/src/settlement.rs:326`. A named reference names
  the scheme. A split leaves two candidates and requires a choice. After
  consolidation there is a single live descendant for both the original
  name and a chosen child's name. The two stored picks stay unchanged.
  The merged row has a new name. A rebooking across desks still needs a
  new choice.

### Questions, approval and time

- Read the full rate and round once after netting. A one-micro change can
  move a large desk by a dollar. The FX band compares the resulting USD
  cents. A small unchanged mark costs one band callback and zero callbacks
  at either parent. Yen must net to a whole yen before conversion.
- An accepted display can carry a deadline through nested questions and a
  cold memo hit. The display offers once at equality. The consumer decides
  how to present the expired price. Revising a deadline creates new
  evidence. The old plan stays stale after renewal.
- An answer row is settled. A bound link from the period to the run failed
  validation. The period records a justified weak reference and actions
  call `Draft::rely_on` at `crates/worth-query-host/src/write/answer.rs:289`.
  An untyped `AnswerRef` identifies a published recipe line. Supplied job
  and person rows use typed entity references. Eviction costs recomputation,
  while a committed excursion retires evidence even after an inverse commit.
  Local undo moves back to the prior current revision.
- Signoff uses the head that the risk officer actually accepted. Controllers
  approve a case with a deadline. One vote yields `AUTHZ_QUORUM_UNMET`.
  Two votes can still encounter the reference gate. Its public spec names
  `broken_reference` and the hedge. Editing a broken reference has a
  different refusal. A close freezes period notes through class membership.
  January's 500 fills were booked to the other account on the same branch.
  They do not touch the December mandate. The test checks the original
  two votes and zero discards through `approval_readiness`, then lands the
  original plan. This is not a same-account monthly filter.

### Worker custody, recovery and measurement

- The host pushes a length-prefixed assignment on a private pipe. There is
  no HTTP poll route. Each successful heartbeat replaces the lease. The
  worker talks only to loopback. Local and remote family submissions share
  packed admission. The WORTH binary payload already transports each
  slice, so a second frame codec was unnecessary.
- Import `worth_jobs::ReadPin` for `pin.part` at
  `crates/worth-jobs/src/family_custody/read.rs:27`. The one-object check
  measures the difference in `HomeStorage::blob_reads` around one read.
  That counter includes maintenance. Public work comparisons use the
  caller's own work, span and charged bytes instead of global counters.
- Reopening with a different signing key would reject a valid old signature
  for the wrong reason. The crash journey holds an actual completion after
  upload, drops the store and all handles, reloads the same cursor key and
  reopens the same signing envelope. The recovery epoch fences the old
  lease at `crates/worth-jobs/src/host.rs:69`. The Home worker supplies
  the next wake and reissues the attempt. A second cold open reads the
  packed answer and book with zero callbacks for the five settlement
  producers and the VaR question measured.
- Job status belongs to the requester. The two outside readers see
  `UnknownJob` for internal work. Each can receive its own agency workload
  and sees HTTP 409 on a late completion. Replaying that exact body through
  the public family route yields `JobEnded`. The HTTP response reveals no
  reason for retirement. Branch notices may prompt an offer, but a hidden
  change contributes no disclosed row, edge or earlier deadline.
