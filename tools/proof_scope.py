#!/usr/bin/env python3
"""Derive which WORTH v2 proof tracks a change must run.

Usage:
  python3 tools/proof_scope.py --all                    # every track
  python3 tools/proof_scope.py --diff <base> [<head>]   # tracks a git diff touches
  python3 tools/proof_scope.py --paths <path>...        # tracks these paths touch
  python3 tools/proof_scope.py --check                  # only the self-check
  python3 tools/proof_scope.py --selftest               # plant drift; it must be refused
  ... [--summary <file>]                                # append a Markdown table

Prints GitHub step outputs on stdout:
  lean=<JSON list of project batches with HostSoundness mutant shard numbers>
  verus=all | <comma-separated kernels> | (empty: skip Verus)
  quint=<JSON list of jobs partitioning each selected track or part>

Proof selection follows proof inputs and settlement contracts:
- a Lean project (a `proofs/lean/**/lakefile.toml` directory) reads its
  own directory, composition source directories and `tools/lean/`. Changes to
  the merge review or its replay also select the merge_candidate contract.
  Changes to memo selection recording or replay select HostSoundness.
  Summary and tree rebuild inputs select relational reduction proofs,
  and the disclosure decision selects its composition;
  Answer history and its replay select durable_answers and the relational kernel;
- a Quint track reads only the files `QUINT_TRACKS` gives it and
  `tools/quint/`. Ranked cohort and split restoration changes also select
  their relational models and Verus kernel;
- a Verus kernel (`KERNELS` in `tools/verus/kernel_suite.py`) reads the
  directory of its root plus the module closure `tools/verus/run_verus.py`
  computes from that root, and `tools/verus/`. Deleted-row restoration
  also selects the relational kernel when its production projections change.
Rust conformance to the Lean and Quint models (vector and ITF trace replay)
is Rust tests, which run on every change.

Everything runs when this selector or the proof workflow changes, except
for strictly additive Quint registrations in a git diff. Those select the
entire affected track as well as anything selected by the other paths. A changed
file under `proofs/lean/` no project holds runs every Lean project; one under
`proofs/quint/` no track claims runs every Quint track.

The self-check runs before any selection and refuses drift: every `.qnt`
model and `.itf.json` trace under `proofs/quint/` belongs to exactly one
track, every `.lean` source under `proofs/lean/` to exactly one project,
every file a track names exists, every kernel root exists with a resolvable
module closure, and every `crates/worth-<name>` a proof names is a crate in
the tree. Split tracks must agree with their runners on the part list, and
the relational and store parts must cover each full-table call exactly once.
Concrete Quint modules and witness predicates must have CI runner rows.
Every proof must open with an `Assumptions & Code-Path Map` ledger, and every Rust
file and item a proof cites must exist (`tools/proof_ledger.py`), so a change
that moves or deletes modelled Rust must repair the proofs that name it.
"""

from __future__ import annotations

import argparse
import ast
import importlib.util
import json
import pathlib
import re
import subprocess
import sys
import tomllib

import proof_ledger

ROOT = pathlib.Path(__file__).resolve().parents[1]
CRATE_RE = re.compile(r"crates/(worth-[a-z0-9]+(?:-[a-z0-9]+)*)")

WORKFLOW_INPUTS = (".github/workflows/v2-proofs.yml", "tools/proof_scope.py")
LEAN_INPUTS = ("tools/lean/",)
LEAN_ROOT = "proofs/lean/"
FOLD_INPUTS = (
    "crates/worth-query-settle/src/kernel/fold.rs",
    "crates/worth-macros/src/fold.rs",
    "crates/worth-query-decl/src/fold.rs",
    "crates/worth-query-runtime/src/kernel/fold.rs",
    "crates/worth-query-host/src/memo/answers/fold.rs",
    "crates/worth-query-open/tests/suite/stockroom/costing.rs",
    "crates/worth-query-settle/src/produce/fold.rs",
    "crates/worth-query-settle/src/schema/fold.rs",
    "crates/worth-query-host/src/live/relation_fold.rs",
    "crates/worth-query-open/tests/suite/stockroom/kits.rs",
    "crates/worth-query-open/tests/suite/stockroom/kits/",
    "crates/worth-relational/src/schema/producer_reads/fold.rs",
    "crates/worth-value/src/summary/fold.rs",
    "crates/worth-relational/src/relation_fold.rs",
    "crates/worth-relational/src/kernel/relation_fold.rs",
    "crates/worth-relational/tests/suite/relation_fold.rs",
    "crates/worth-relational/tests/suite/relation_fold/",
)

ANSWER_LINE_INPUTS = (
    "crates/worth-authz/src/disclosure/engine.rs",
    "crates/worth-relational/src/view/release.rs",
    "crates/worth-relational/src/commit/seal.rs",
    "crates/worth-query-decl/src/decl/entity.rs",
    "crates/worth-query-settle/src/schema/entity.rs",
    "crates/worth-query-settle/src/schema/access.rs",
    "crates/worth-query-runtime/src/memo/previewed.rs",
    "crates/worth-macros/src/answer.rs",
    "crates/worth-query-decl/src/answer.rs",
    "crates/worth-query-host/src/memo/answers/answer.rs",
    "crates/worth-query-host/src/memo/answers/answer/",
    "crates/worth-query-host/src/write/answer.rs",
    "crates/worth-query-host/src/write/answer/",
    "crates/worth-query-open/tests/suite/appraisal.rs",
    "crates/worth-query-open/tests/suite/appraisal/",
    "crates/worth-relational/src/memo/stored.rs",
    "crates/worth-macros/src/action.rs",
    "crates/worth-macros/src/producer.rs",
    "crates/worth-query-decl/src/program/policy.rs",
    "crates/worth-relational/src/kernel/approved_case.rs",
    "crates/worth-relational/src/approval.rs",
    "crates/worth-relational/src/approval/",
    "crates/worth-relational/src/rows/codec/approval.rs",
    "crates/worth-relational/src/commit/governed.rs",
    "crates/worth-relational/src/commit/expect.rs",
    "crates/worth-home/src/approval.rs",
    "crates/worth-home/src/proposal.rs",
    "crates/worth-home/src/branch_action.rs",
    "crates/worth-query-decl/src/decl/action.rs",
    "crates/worth-query-open/src/builder.rs",
    "crates/worth-query-open/src/builder/registrations.rs",
    "crates/worth-query-open/src/builder/recovery.rs",
    "crates/worth-query-runtime/src/core/cases.rs",
    "crates/worth-query-host/src/home/mod.rs",
    "crates/worth-query-runtime/src/core/mod.rs",
    "crates/worth-query-host/src/session/signed.rs",
    "crates/worth-query-host/src/memo/answers/approved_case.rs",
    "crates/worth-query-host/src/session/approval.rs",
    "crates/worth-query-host/src/write/action.rs",
    "crates/worth-query-open/tests/suite/action_approvals.rs",
    "crates/worth-query-open/tests/suite/action_approvals/",
    "crates/worth-query-open/tests/suite/approved_case.rs",
    "crates/worth-query-open/tests/suite/approved_case/",
    "crates/worth-relational/src/view/witnessed.rs",
    "crates/worth-relational/src/rows/codec/witness.rs",
    "crates/worth-query-host/src/memo/answers/answer/standing.rs",
    "crates/worth-query-host/src/query/recording.rs",
    "crates/worth-relational/src/kernel/answer_line.rs",
    "crates/worth-relational/src/readings/answer_line.rs",
    "crates/worth-relational/src/readings/branch.rs",
    "crates/worth-relational/src/readings/recorded.rs",
    "crates/worth-relational/src/readings/recorded/",
    "crates/worth-relational/src/indexes/images.rs",
    "crates/worth-relational/src/view/history.rs",
    "crates/worth-relational/src/view/merge.rs",
    "crates/worth-relational/src/view/fields.rs",
    "crates/worth-home/src/memo.rs",
    "crates/worth-query-host/src/memo/answers/answer_line.rs",
    "crates/worth-query-runtime/src/core/recipe.rs",
    "crates/worth-query-runtime/src/core/recipe/",
    "crates/worth-query-host/src/memo/answers/disclosure.rs",
    "crates/worth-query-host/src/memo/answers/engine.rs",
    "crates/worth-query-host/src/memo/answers/engine/",
    "crates/worth-query-host/src/memo/answers/asking.rs",
    "crates/worth-query-host/src/memo/answers/dependencies.rs",
    "crates/worth-query-host/src/memo/answers/predicates.rs",
    "crates/worth-query-settle/src/schema/plans.rs",
    "crates/worth-query-host/src/memo/answers/predicates/",
    "crates/worth-query-open/tests/suite/answer_line.rs",
    "crates/worth-query-open/tests/suite/answer_line/",
)
CUTOFF_INPUTS = (
    "crates/worth-query-decl/src/decl/producer.rs",
    "crates/worth-query-decl/src/decl/producer/",
    "crates/worth-query-open/src/builder.rs",
    "crates/worth-query-open/src/builder/registrations.rs",
    "crates/worth-query-ops/src/compute.rs",
    "crates/worth-query-runtime/src/core/recipe.rs",
    "crates/worth-query-runtime/src/core/recipe/",
    "crates/worth-query-host/src/memo/answers/disclosure.rs",
    "crates/worth-query-host/src/memo/answers/engine.rs",
    "crates/worth-query-host/src/memo/answers/engine/",
    "crates/worth-query-host/src/memo/answers/asking.rs",
    "crates/worth-query-host/src/memo/answers/dependencies.rs",
    "crates/worth-query-runtime/src/memo/cached.rs",
    "crates/worth-relational/tests/suite/readings.rs",
    "crates/worth-query-runtime/src/kernel/child_cutoff.rs",
    "crates/worth-query-host/src/memo/answers/persisted.rs",
    "crates/worth-query-runtime/src/memo/stored.rs",
    "crates/worth-query-open/tests/suite/footprint_memo/asked.rs",
    "crates/worth-query-open/tests/suite/footprint_memo/asked/",
    "crates/worth-query-open/tests/suite/witnessed_rows/memos.rs",
    "crates/worth-relational/src/readings.rs",
    "crates/worth-relational/src/readings/",
    "crates/worth-relational/src/memo/stored.rs",
)
WATCH_RETRY_INPUTS = (
    "crates/worth-query-host/src/live/watch.rs",
    "crates/worth-query-runtime/src/kernel/display.rs",
    "crates/worth-query-open/tests/suite/host_quint_trace/recorded.rs",
)
LIVE_FOOTPRINT_INPUTS = (
    "crates/worth-query-settle/src/schema/entity.rs",
    "crates/worth-relational/src/view/footprint.rs",
    "crates/worth-relational/src/readings/recorded/",
    "crates/worth-home/src/live/footprint.rs",
    "crates/worth-home/src/live/range.rs",
    "crates/worth-home/src/live/registration.rs",
    "crates/worth-home/src/live/release.rs",
    "crates/worth-query-host/src/live/cursor.rs",
    "crates/worth-query-host/src/live/display.rs",
    "crates/worth-query-host/src/live/watch.rs",
    "crates/worth-home/tests/suite/formal_vectors.rs",
    "crates/worth-home/tests/suite/live_footprints.rs",
    "crates/worth-query-open/tests/suite/recorded_watch.rs",
)
DYNAMIC_READ_INPUTS = (
    "crates/worth-query-host/src/query/recording.rs",
    "crates/worth-relational/src/view/group.rs",
    "crates/worth-relational/src/view/witnessed.rs",
    "crates/worth-query-open/tests/suite/answer_line/current_answer.rs",
    "crates/worth-query-open/tests/suite/stockroom/reference_totals.rs",
)
MEMO_SELECTION_INPUTS = (
    "crates/worth-relational/src/selection.rs",
    "crates/worth-relational/src/readings/",
    "crates/worth-relational/src/memo/stored.rs",
    "crates/worth-query-host/src/memo/answers/",
    "crates/worth-query-runtime/src/memo/stored.rs",
    "crates/worth-query-open/tests/suite/footprint_memo/predicates.rs",
    "crates/worth-query-open/tests/suite/footprint_memo/discovered.rs",
    "crates/worth-query-open/tests/suite/footprint_memo/discovered/",
    "crates/worth-query-open/tests/suite/footprint_memo/selection.rs",
    "crates/worth-query-open/tests/suite/footprint_memo/selection/",
)
SIGNED_MERGE_INPUTS = (
    "crates/worth-query-host/src/session/signed.rs",
    "crates/worth-home/src/signed.rs",
    "crates/worth-home/src/refs.rs",
    "crates/worth-home/src/proposal.rs",
    "crates/worth-home/tests/suite/signed_merge.rs",
    "crates/worth-home/tests/suite/signed_merge/",
    "crates/worth-query-open/tests/suite/approved_publication/signed_merge.rs",
    "crates/worth-query-open/tests/suite/approved_publication/signed_merge/",
)
MERGE_REVIEW_INPUTS = (
    *SIGNED_MERGE_INPUTS,
    "crates/worth-home/src/commit_preview/publication.rs",
    "crates/worth-query-open/tests/suite/cad_review.rs",
    "crates/worth-query-host/src/session/preview.rs",
    "crates/worth-query-host/src/write/preview.rs",
    "crates/worth-query-runtime/src/core/pinned/comparison.rs",
    "crates/worth-query-open/tests/suite/preview_publish.rs",
    "crates/worth-query-host/src/session/review.rs",
    "crates/worth-query-host/src/session/review/",
    "crates/worth-query-host/src/session/conflict.rs",
    "crates/worth-query-host/src/session/landing.rs",
    "crates/worth-query-host/src/session/refs.rs",
    "crates/worth-query-host/src/session/merges.rs",
    "crates/worth-home/src/readiness.rs",
    "crates/worth-query-open/tests/suite/merge_review_drafts.rs",
    "crates/worth-query-open/tests/suite/merge_review_drafts/",
    "crates/worth-query-open/tests/suite/merge_review_rights.rs",
    "packages/worth-workshop/tests/suite/merge_candidates.rs",
)
REFERENCE_INPUTS = (
    "crates/worth-query-settle/src/schema/naming.rs",
    "crates/worth-query-settle/src/produce/names.rs",
    "crates/worth-relational/src/commit/emissions.rs",
    "crates/worth-relational/src/commit/emissions/",
    "crates/worth-relational/src/commit/settle.rs",
    "crates/worth-relational/src/commit/settle/",
    "crates/worth-relational/src/commit/stage.rs",
    "crates/worth-relational/src/commit/tx_graph.rs",
    "crates/worth-relational/src/constraints/cascade.rs",
    "crates/worth-relational/src/constraints/links.rs",
    "crates/worth-relational/src/constraints/withdrawal.rs",
    "crates/worth-relational/src/constraints/unique.rs",
    "crates/worth-relational/src/kernel/withdrawal.rs",
    "crates/worth-relational/src/derived/children.rs",
    "crates/worth-relational/src/rows/codec/emission.rs",
    "crates/worth-relational/src/schema/derived.rs",
    "crates/worth-relational/src/view/merge_question.rs",
    "crates/worth-relational/tests/suite/frozen_emissions.rs",
    "crates/worth-query-open/tests/suite/bank_world/linked_ledger.rs",
    "crates/worth-query-open/tests/suite/bank_world/linked_ledger/",
    "crates/worth-query-open/tests/suite/crash_recovery.rs",
    "crates/worth-query-open/tests/suite/keyed_outputs/",
    "crates/worth-query-open/tests/suite/merge_review_drafts/references.rs",
    "crates/worth-query-open/tests/suite/stock_ledger.rs",
    "crates/worth-query-open/tests/suite/stock_ledger/",
    "courts/cad-graph-court/tests/suite/reference_scaling.rs",
    "crates/worth-query-open/tests/suite/merge_review_drafts/references/",
    "proofs/quint/relational/ImportCorrespondence.qnt",
    "proofs/quint/relational/import_correspondence.itf.json",
    "proofs/quint/relational/ReferenceHistory.qnt",
    "proofs/quint/relational/reference_history.itf.json",
)
REFUSAL_INPUTS = (
    "crates/worth-query-settle/src/produce/refusal.rs",
    "crates/worth-macros/src/refusal.rs",
    "crates/worth-query-decl/src/refusal.rs",
    "crates/worth-query-decl/src/verdict.rs",
    "crates/worth-relational/src/kernel/refusal_verdict.rs",
)
COMPONENT_INPUTS = (
    "crates/worth-query-settle/src/produce/mod.rs",
    "crates/worth-relational/src/components.rs",
    "crates/worth-relational/src/kernel/components.rs",
    "crates/worth-relational/tests/suite/components.rs",
)
ZONE_TESTS = (
    "crates/worth-query-open/tests/suite/stockroom/zones.rs",
    "crates/worth-query-open/tests/suite/stockroom/zones/",
)
GROUP_INPUTS = ZONE_TESTS + (
    "crates/worth-query-settle/src/produce/output.rs",
    "crates/worth-relational/src/commit/emissions/groups/components.rs",
    "crates/worth-macros/src/group.rs",
    "crates/worth-query-decl/src/group.rs",
    "crates/worth-query-open/tests/suite/stockroom/waves/",
    "crates/worth-relational/src/commit/emissions/groups.rs",
    "crates/worth-relational/src/commit/settle/groups.rs",
    "crates/worth-relational/src/kernel/group_occupancy.rs",
    "crates/worth-relational/src/schema/occupancy.rs",
    "crates/worth-query-open/tests/suite/stockroom/waves.rs",
)
DELETED_RESTORE_INPUTS = (
    "crates/worth-home/src/deleted/restore.rs",
    "crates/worth-relational/src/git/holders.rs",
)
PRODUCER_POLICY_INPUTS = (
    "crates/worth-query-settle/src/produce/admission.rs",
    "crates/worth-query-settle/src/produce/output/observations.rs",
    "crates/worth-macros/src/reads.rs",
    "crates/worth-macros/src/producer.rs",
    "crates/worth-query-decl/src/decl/read.rs",
    "crates/worth-query-decl/src/decl/producer.rs",
    "crates/worth-query-decl/src/decl/producer/",
    "crates/worth-query-decl/src/program/storage.rs",
    "crates/worth-query-decl/src/program/storage/",
    "crates/worth-authz/src/disclosure/derived.rs",
    "crates/worth-authz/src/kernel/policy_fold.rs",
    "crates/worth-query-open/tests/suite/bank_world/holds.rs",
)
RANKED_COHORT_INPUTS = (
    "crates/worth-query-settle/src/produce/ranks.rs",
    "crates/worth-relational/src/commit/emissions/boundary.rs",
    "crates/worth-relational/src/commit/emissions/boundary/writers.rs",
    "crates/worth-relational/src/commit/emissions/cohort.rs",
    "crates/worth-relational/src/commit/emissions/handoff.rs",
    "crates/worth-relational/src/commit/settle/names.rs",
    "crates/worth-relational/src/kernel/cohort_close.rs",
    "proofs/quint/relational/RankedCohortClose.qnt",
)
SPLIT_INPUTS = (
    "crates/worth-relational/src/commit/emissions/import.rs",
    "crates/worth-relational/src/commit/emissions/landing.rs",
    "crates/worth-relational/src/commit/emissions/birth.rs",
    "crates/worth-relational/src/naming/gates.rs",
    "crates/worth-relational/src/commit/tx_naming.rs",
    "crates/worth-relational/src/commit/emissions.rs",
    "crates/worth-relational/src/commit/emissions/reservations.rs",
    "crates/worth-relational/src/commit/emissions/names.rs",
    "crates/worth-relational/src/commit/emissions/boundary.rs",
    "crates/worth-relational/src/commit/emissions/landing/frontier.rs",
    "crates/worth-relational/src/naming/ops.rs",
    "crates/worth-relational/src/commit/emissions/split.rs",
    "crates/worth-relational/src/commit/emissions/handoff.rs",
    "crates/worth-relational/src/commit/emissions/write.rs",
    "crates/worth-relational/src/kernel/name_batch.rs",
    "crates/worth-relational/src/kernel/split_lineage.rs",
    "proofs/quint/relational/SplitLineage.qnt",
)
SHARED_EVAL_INPUTS = (
    "crates/worth-query-settle/src/produce/shared.rs",
    "crates/worth-relational/src/schema/producer_reads/shared.rs",
    "crates/worth-query-open/tests/suite/shared_inputs.rs",
    "crates/worth-query-open/tests/suite/shared_inputs/",
)
REFERENCE_ADMISSION_INPUTS = (
    "crates/worth-query-decl/src/decl/group.rs",
    "crates/worth-query-decl/src/decl/producer.rs",
    "crates/worth-query-decl/src/decl/producer/",
    "crates/worth-query-decl/src/decl/read.rs",
    "crates/worth-query-decl/src/program/assembled.rs",
    "crates/worth-query-decl/src/program/references.rs",
    "crates/worth-query-host/src/write/draft/placement.rs",
    "crates/worth-query-host/src/write/record/operations.rs",
    "crates/worth-query-open/tests/suite/producer_dependencies/ranked/reference_admission.rs",
)
NATIVE_WRITE_INPUTS = (
    "crates/worth-macros/src/edits.rs",
    "crates/worth-macros/src/fields/authority.rs",
    "crates/worth-query-decl/src/decl/action.rs",
    "crates/worth-query-host/src/write/",
)

PLATFORM_RECORD_INPUTS = (
    "crates/worth-query-decl/src/decl/job.rs",
    "crates/worth-query-host/src/session/supply.rs",
    "crates/worth-query-host/src/write/answer.rs",
    "crates/worth-query-host/src/write/answer/",
    "crates/worth-query-host/src/write/rows.rs",
    "crates/worth-query-host/src/write/rows/",
    "crates/worth-jobs/src/host.rs",
    "crates/worth-query-decl/src/decl/record.rs",
    "crates/worth-query-settle/src/schema/record.rs",
    "crates/worth-query-host/src/write/record.rs",
    "crates/worth-query-host/src/write/record/",
    "crates/worth-jobs/src/record.rs",
    "crates/worth-jobs/src/admit.rs",
    "crates/worth-jobs/src/dispatch.rs",
)
WITNESSED_INPUTS = (
    "crates/worth-query-settle/src/produce/paths.rs",
    "crates/worth-query-settle/src/produce/paths/",
    "crates/worth-query-settle/src/produce/pairs.rs",
    "crates/worth-query-settle/src/produce/pairs/",
    "crates/worth-query-settle/src/produce/settled.rs",
    "crates/worth-query-settle/src/schema/coverage.rs",
)
SETTLEMENT_INPUTS = (
    "crates/worth-query-settle/src/",
    "crates/worth-query-runtime/src/core/mod.rs",
    "crates/worth-query-runtime/src/core/pinned.rs",
    "crates/worth-query-host/src/memo/answers/engine/run.rs",
    "crates/worth-query-ops/src/compute.rs",
    "crates/worth-query-host/src/write/ordered.rs",
    "crates/worth-query-ops/src/diagnostics.rs",
    "crates/worth-query-open/tests/suite/bound_rules/admission.rs",
    "crates/worth-query-open/tests/suite/footprint_memo/outer_reads.rs",
)
PRODUCER_READ_INPUTS = (
    "crates/worth-query-settle/src/schema/mod.rs",
    "crates/worth-query-settle/src/schema/fold.rs",
    "crates/worth-macros/src/pairs.rs",
    "crates/worth-macros/src/paths.rs",
    "crates/worth-query-settle/src/produce/",
    "crates/worth-query-decl/src/program/capabilities.rs",
    "crates/worth-macros/src/reads.rs",
)
REDUCTION_INPUTS = (
    "crates/worth-query-settle/src/schema/reduction.rs",
    "crates/worth-ptree/src/summary.rs",
    "crates/worth-ptree/src/node.rs",
    "crates/worth-ptree/src/rebalance.rs",
    "crates/worth-query-decl/src/summary.rs",
    "crates/worth-relational/src/schema/reduction.rs",
    "crates/worth-macros/src/reduction.rs",
    "crates/worth-query-decl/src/reduction.rs",
    "crates/worth-ptree/src/folded.rs",
    "crates/worth-value/src/summary.rs",
    "crates/worth-value/src/summary/exact_sum/",
    "crates/worth-macros/src/key.rs",
    "crates/worth-query-decl/src/key.rs",
    "crates/worth-query-decl/src/pending.rs",
    "crates/worth-relational/src/commit/tx_graph.rs",
    "crates/worth-relational/src/commit/emissions/links.rs",
    *COMPONENT_INPUTS,
)
REDUCED_DISCLOSURE_INPUTS = (
    "crates/worth-query-settle/src/schema/policy.rs",
    "crates/worth-value/src/summary/reduced.rs",
    "crates/worth-value/src/summary/exact_sum/",
    "crates/worth-relational/src/view/group.rs",
    "crates/worth-query-runtime/src/core/pinned/group.rs",
    "crates/worth-query-host/src/read/group.rs",
)
JOB_ADMISSION_INPUTS = (
    "crates/worth-jobs/src/",
    "crates/worth-relational/src/readings/effect_line.rs",
    "crates/worth-relational/src/kernel/job_admission.rs",
)
VERUS_INPUTS = ("tools/verus/",)
QUINT_INPUTS = ("tools/quint/",)
QUINT_ROOT = "proofs/quint/"

# Quint track -> the files it checks (a trailing `/` claims a whole directory).
# Matrix jobs cover whole tracks or the parts below, sharding long batches.
QUINT_TRACKS: dict[str, tuple[str, ...]] = {
    "async": (
        "proofs/quint/AsyncAndTemporalLifecycle.qnt",
        "proofs/quint/check_models.py",
        "proofs/quint/conformance/latest_job.itf.json",
        "proofs/quint/conformance/obligation_lifecycle.itf.json",
        "proofs/quint/conformance/serialized_rerun.itf.json",
        "proofs/quint/conformance/debounce_burst.itf.json",
    ),
    "rebac": (
        "proofs/quint/Rebac.qnt",
        "proofs/quint/conformance/rebac_closure.itf.json",
    ),
    "whole-system": (
        "proofs/quint/WholeSystemLifecycle.qnt",
        "proofs/quint/conformance/gesture_recovery.itf.json",
    ),
    "effect-ownership": (
        "proofs/quint/EffectOwnership.qnt",
        "proofs/quint/conformance/effect_ownership.itf.json",
    ),
    "restore-revocation": (
        "proofs/quint/RestoreRevocation.qnt",
        "proofs/quint/conformance/restore_revocation.itf.json",
    ),
    "pinned-page-reuse": (
        "proofs/quint/PinnedPageReuse.qnt",
        "proofs/quint/conformance/pinned_page_reuse.itf.json",
    ),
    "authority-expiry": (
        "proofs/quint/AuthorityExpiry.qnt",
        "proofs/quint/conformance/authority_expiry.itf.json",
    ),
    "sso-token-lifecycle": ("proofs/quint/sso/",),
    "jobs-external-admission": ("proofs/quint/jobs/",),
    "store": ("proofs/quint/store/",),
    "relational": (
        "proofs/quint/relational/",
        "proofs/quint/conformance/group_sum.itf.json",
        "proofs/quint/conformance/group_pin.itf.json",
        "proofs/quint/conformance/group_draft.itf.json",
        "proofs/quint/conformance/group_floor.itf.json",
        "proofs/quint/conformance/semantic_git.itf.json",
        "proofs/quint/conformance/workspace_undo.itf.json",
    ),
    "host": ("proofs/quint/host/",),
}

# The suite runners partition their tables by model. Each part is a
# `--part` of the track's own runner, whose `PARTS` must list the same parts
# in the same order (checked by `drift`), so no part is silently left out of CI.
QUINT_PARTS: dict[str, tuple[str, ...]] = {
    "store": ("quorum-directory", "recovery", "checkpoints-blobs-replica"),
    "relational": ("owner-binding", "git-undo", "group-publication", "group-reads", "publication-time", "ranked-cohort-close", "split-lineage", "import-correspondence"),
    "host": ("child-cutoff", "verify", "schedules", "fork-schedules", "mutants-reads", "mutants-writes"),
}
QUINT_RUNNERS: dict[str, str] = {
    "store": "proofs/quint/store/check_models.py",
    "relational": "proofs/quint/relational/check_models.py",
    "host": "proofs/quint/host/check_models.py",
}


def runner_parts(runner: pathlib.Path) -> tuple[str, ...] | None:
    """The literal `PARTS` tuple a split track's runner declares, read without running it."""
    for node in ast.parse(runner.read_text(encoding="utf-8")).body:
        if (isinstance(node, ast.Assign) and len(node.targets) == 1
                and isinstance(node.targets[0], ast.Name) and node.targets[0].id == "PARTS"):
            value = ast.literal_eval(node.value)
            return tuple(value) if isinstance(value, tuple) else None
    return None


def load_tool(name: str, relative: str):
    spec = importlib.util.spec_from_file_location(name, ROOT / relative)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# The external refusal boundary consumes reader-scoped disclosure decisions.
REFUSAL_COLLAPSE_INPUTS = (
    "crates/worth-query-runtime/src/error/external.rs",
    "crates/worth-query-runtime/src/error/spec.rs",
    "crates/worth-relational/src/commit/emissions/cohort.rs",
    "crates/worth-http/src/error.rs",
)
REFUSAL_RULING_INPUTS = (
    *REFUSAL_COLLAPSE_INPUTS,
    "crates/worth-query-runtime/src/error/inner.rs",
    "crates/worth-query-runtime/src/error/convert.rs",
    "crates/worth-query-runtime/tests/suite/refusal_rulings.rs",
)


def verus_kernel_roots() -> dict[str, str]:
    """Verus kernel -> its root file, read from the suite itself."""
    return {name: root for name, (root, _) in load_tool("kernel_suite", "tools/verus/kernel_suite.py").KERNELS.items()}


def verus_kernel_inputs() -> tuple[dict[str, list[str]], list[str]]:
    """(Verus kernel -> the paths it reads, closure errors).

    A kernel reads its root's directory and every file outside it that the
    module closure of `run_verus.py` reaches (the shared macro shim).
    """
    closure = load_tool("run_verus", "tools/verus/run_verus.py").collect_module_closure
    inputs: dict[str, list[str]] = {}
    errors: list[str] = []
    for name, root in verus_kernel_roots().items():
        target = ROOT / root
        if not target.is_file():
            errors.append(f"Verus kernel `{name}` root `{root}` is missing")
            continue
        files, problems = closure(target)
        errors += [f"Verus kernel `{name}`: {problem}" for problem in problems]
        directory = target.parent.relative_to(ROOT).as_posix() + "/"
        read = {path.relative_to(ROOT).as_posix() for path in files}
        inputs[name] = [directory] + sorted(path for path in read if not path.startswith(directory))
    return inputs, errors


def track_files(claims: tuple[str, ...]) -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for claim in claims:
        target = ROOT / claim
        files += (sorted(p for p in target.rglob("*") if p.is_file() and "__pycache__" not in p.parts)
                  if claim.endswith("/") else [target])
    return files


def named_crates(files: list[pathlib.Path]) -> set[str]:
    """Every `crates/worth-<name>/` the files mention."""
    found: set[str] = set()
    for path in files:
        found |= {f"crates/{name}/" for name in CRATE_RE.findall(path.read_text(encoding="utf-8"))}
    return found


def lean_sources() -> list[pathlib.Path]:
    return sorted(p for p in (ROOT / LEAN_ROOT).rglob("*")
                  if p.is_file() and ".lake" not in p.parts and p.suffix in {".lean", ".py", ".json", ".toml"})


def lean_projects() -> list[str]:
    """Every Lean project: a `lakefile.toml` directory, relative to `proofs/lean/`."""
    return sorted(p.parent.relative_to(ROOT / LEAN_ROOT).as_posix()
                  for p in (ROOT / LEAN_ROOT).rglob("lakefile.toml") if ".lake" not in p.parts)


def lean_owners(path: str, projects: list[str]) -> list[str]:
    """The Lean projects whose directory holds `path` (repository-relative)."""
    return [project for project in projects if path.startswith(f"{LEAN_ROOT}{project}/")]


def proof_texts() -> dict[str, str]:
    """Every Lean source and Quint model, by repository-relative path."""
    models = [path for claims in QUINT_TRACKS.values() for path in track_files(claims) if path.exists()]
    return {path.relative_to(ROOT).as_posix(): path.read_text(encoding="utf-8")
            for path in lean_sources() + models if path.suffix in (".lean", ".qnt")}


def composition_sources(project: str) -> list[pathlib.Path]:
    """Sibling libraries compiled in place, e.g. FrozenClass uses ClassOwnerProjection."""
    if not project.startswith("composition/"):
        return []
    root = ROOT / LEAN_ROOT / project
    libs = tomllib.loads((root / "lakefile.toml").read_text())["lean_lib"]
    return [(root / lib["srcDir"] / (lib["name"] + ".lean")).resolve()
            for lib in libs if "srcDir" in lib]


def quint_calls(workflow: str) -> list[list[str]]:
    """Read the actual workflow batches and the argument tables of invoked suites."""
    from quint import run_batch
    calls = []
    for body in re.findall(r"^ +python3 (?:-B )?tools/quint/run_batch\.py <<'EOF'\n(.*?)\n +EOF", workflow, re.M | re.S):
        calls.extend(run_batch.parse_calls(body))
    for track, path in {**QUINT_RUNNERS, "async": "proofs/quint/check_models.py"}.items():
        if re.search(rf"^ *(?:run: )?python3 (?:-B )?{re.escape(path)}\b", workflow, re.M):
            suite = load_tool(f"{track}_calls", path)
            calls.extend(suite.calls() if track == "async" else (row[3] for row in suite.rows()))
    return calls


def quint_coverage(models: dict[pathlib.Path, str], calls: list[list[str]]) -> list[str]:
    """Every concrete configuration runs, and every witness runs on its own model.

    A mutant is a configuration like production, with no naming convention.
    Require a row for every leaf module. Follow imports for witnesses because
    Host and Store instantiate their models in separate configuration files.
    """
    imports = {}
    witnesses = set()
    for path, source in models.items():
        code = re.sub(r"//[^\n]*|/\*.*?\*/", "", source, flags=re.S)
        modules = re.split(r"\bmodule\s+(\w+)\s*\{", code)
        for name, body in zip(modules[1::2], modules[2::2]):
            key = (path, name)
            imports[key] = set()
            for dep, origin in re.findall(
                    r'\bimport\s+(\w+)(?:\s*\(.*?\))?\s*(?:\.\*|as\s+\w+)(?:\s+from\s+"([^"]+)")?',
                    body, re.S):
                target = (path.parent / (origin + ".qnt")).resolve() if origin else path
                imports[key].add((target, dep))
            for prop in re.findall(r"\bval\s+(witness\w+)\b", body):
                witnesses.add((key, prop))

    missing = set(imports).difference(*imports.values())
    production = {(ROOT / row[1], row[2]) for row in calls if row[0] == "check"}
    for mode, spec, module, *args in calls:
        path = ROOT / spec
        if mode == "trace":
            module = args[args.index("--module") + 1] if "--module" in args else path.stem
        key = (path, module)
        if mode in ("check", "refute", "trace"):
            missing.discard(key)
        elif mode == "witness" and key in production:
            for owner in {key} | imports.get(key, set()):
                witnesses.discard((owner, args[0]))
    return ([f"{p.relative_to(ROOT)}: module {m} lacks a CI check, refute or trace row"
             for p, m in sorted(missing)] +
            [f"{p.relative_to(ROOT)}: {m}.{w} lacks a CI witness row"
             for (p, m), w in sorted(witnesses)])


def drift() -> list[str]:
    """Every way the tree has drifted from this selector's tables."""
    problems: list[str] = []
    for group, paths in globals().items():
        if group.endswith("_INPUTS"):
            for path in paths:
                target = ROOT / path
                if not (target.is_dir() if path.endswith("/") else target.is_file()):
                    problems.append(f"{group} names missing input `{path}`")
    claimed: dict[pathlib.Path, list[str]] = {}
    for track, claims in QUINT_TRACKS.items():
        for claim in claims:
            if not (ROOT / claim).exists():
                problems.append(f"Quint track `{track}` names missing `{claim}`")
        for path in track_files(claims):
            claimed.setdefault(path, []).append(track)
    traces = []
    for path in sorted((ROOT / QUINT_ROOT).rglob("*")):
        if path.name.endswith(".itf.json"):
            traces.append(path.relative_to(ROOT).as_posix())
        if path.suffix == ".qnt" or path.name.endswith(".itf.json"):
            owners = claimed.get(path, [])
            if len(owners) != 1:
                problems.append(f"`{path.relative_to(ROOT)}` belongs to {len(owners)} Quint tracks "
                                f"{owners}; add it to exactly one in QUINT_TRACKS")
    texts = proof_texts()
    models = {ROOT / p: text for p, text in texts.items() if p.endswith(".qnt")}
    problems += quint_coverage(models, quint_calls((ROOT / WORKFLOW_INPUTS[0]).read_text(encoding="utf-8")))
    # Directory ownership alone cannot catch an ITF fixture omitted from
    # the Store replay table. Each trace must also reach the runner once.
    store = load_tool("store_models", "proofs/quint/store/check_models.py")
    fixtures = sorted(path for path, owners in claimed.items()
                      if "store" in owners and path.name.endswith(".itf.json"))
    replays = sorted(pathlib.Path(args[2]) for mode, _, _, args, _, _ in store.rows()
                     if mode == "trace")
    if fixtures != replays:
        problems.append("Store Quint runner must replay each owned ITF fixture exactly once")
    for track, parts in QUINT_PARTS.items():
        if track not in QUINT_TRACKS:
            problems.append(f"QUINT_PARTS splits `{track}`, which is not a Quint track")
        runner = ROOT / QUINT_RUNNERS.get(track, "")
        if track not in QUINT_RUNNERS or not runner.is_file():
            problems.append(f"QUINT_PARTS splits `{track}`, but QUINT_RUNNERS names no runner for it")
        elif (declared := runner_parts(runner)) != parts:
            problems.append(f"QUINT_PARTS[`{track}`] is {parts}, but `{runner.relative_to(ROOT)}` "
                            f"declares PARTS = {declared}; CI must run every part the runner has")
        elif track in ("store", "relational"):
            # Build the same batches as --part without starting Quint or Apalache.
            suite = load_tool(f"{track}_parts", QUINT_RUNNERS[track])
            try:
                suite.partition(suite.rows())
            except ValueError as error:
                problems.append(f"Quint {track}: {error}")
    for track in QUINT_RUNNERS:
        if track not in QUINT_PARTS:
            problems.append(f"QUINT_RUNNERS names a runner for `{track}`, which QUINT_PARTS does not split")
    projects = lean_projects()
    if "SsoSoundness" not in projects:
        problems.append("missing Lean project for action step-up binding")
    if "merge_candidate" not in projects:
        problems.append("missing Lean project for merge review replay")
    if not projects:
        problems.append(f"no Lean project (`lakefile.toml`) under `{LEAN_ROOT}`")
    for path in lean_sources():
        relative = path.relative_to(ROOT).as_posix()
        if path.suffix == ".lean" and len(owners := lean_owners(relative, projects)) != 1:
            problems.append(f"`{relative}` belongs to {len(owners)} Lean projects {owners}; "
                            "every Lean source must sit in exactly one `lakefile.toml` directory")
    for project in projects:
        for source in composition_sources(project):
            if not source.is_file():
                problems.append(f"Lean composition `{project}` names missing source `{source}`")
    problems += verus_kernel_inputs()[1]
    proof_files = lean_sources() + [p for claims in QUINT_TRACKS.values() for p in track_files(claims)
                                    if p.exists()]
    for crate in sorted(named_crates(proof_files)):
        if not (ROOT / crate).is_dir():
            problems.append(f"a proof names `{crate}`, which is not a crate in the tree")
    return problems + proof_ledger.ledger_drift(texts, proof_ledger.Tree.read(ROOT), traces)


def touches(changed: list[str], prefixes: tuple[str, ...] | list[str] | set[str]) -> bool:
    return any(path == prefix or path.startswith(prefix) for path in changed for prefix in prefixes)


def select(changed: list[str] | None, registered: tuple[str, ...] = ()) -> tuple[list[str], list[str], list[str]]:
    """(Lean projects, Verus kernels, Quint tracks) whose inputs `changed` touches, or every one when None."""
    projects = lean_projects()
    kernels = verus_kernel_inputs()[0]
    if changed is None or touches(changed, WORKFLOW_INPUTS):
        return projects, list(kernels), list(QUINT_TRACKS)
    stray_lean = [path for path in changed if path.startswith(LEAN_ROOT) and not lean_owners(path, projects)]
    every_project = touches(changed, LEAN_INPUTS) or bool(stray_lean)
    lean = [project for project in projects
            if every_project or touches(changed, [f"{LEAN_ROOT}{project}/"])]
    if "relational" not in lean and touches(changed, REDUCTION_INPUTS):
        lean.append("relational")
    if ("composition/reduced_disclosure" not in lean
            and touches(changed, REDUCED_DISCLOSURE_INPUTS)):
        lean.append("composition/reduced_disclosure")
    if touches(changed, MEMO_SELECTION_INPUTS):
        for project in ("HostSoundness", "composition/durable_answers"):
            if project not in lean:
                lean.append(project)
    if touches(changed, COMPONENT_INPUTS + FOLD_INPUTS + ZONE_TESTS):
        if "composition/asked_answers" not in lean:
            lean.append("composition/asked_answers")
    if touches(changed, MERGE_REVIEW_INPUTS) and "merge_candidate" not in lean:
        lean.append("merge_candidate")
    if touches(changed, REFUSAL_INPUTS) and "composition/stopped_attempt" not in lean:
        lean.append("composition/stopped_attempt")
    policy = touches(changed, PRODUCER_POLICY_INPUTS)
    settlement = touches(changed, SETTLEMENT_INPUTS)
    producer_reads = touches(changed, PRODUCER_READ_INPUTS)
    for project, inputs in (
        ("SsoSoundness", (
            "crates/worth-authz/src/reauth/policy.rs",
            "crates/worth-relational/src/approval.rs",
            "crates/worth-query-runtime/src/core/cases.rs",
            "crates/worth-query-host/src/session/approval.rs",
            "crates/worth-query-host/src/write/action.rs",
            "crates/worth-query-host/src/write/act.rs",
            "crates/worth-query-host/src/write/preview.rs",
            "crates/worth-query-host/src/write/run.rs",
            "crates/worth-query-open/tests/suite/actions_and_producers.rs",
        )),
        ("composition/witnessed_settlement", WITNESSED_INPUTS),
        ("live_footprint", LIVE_FOOTPRINT_INPUTS),
        ("HostSoundness", DYNAMIC_READ_INPUTS + REFUSAL_RULING_INPUTS),
        ("relational", ("crates/worth-query-settle/src/schema/spatial.rs",)),
        ("composition/durable_answers", ("crates/worth-query-settle/src/kernel/frozen.rs",)),
    ):
        if project not in lean and touches(changed, inputs):
            lean.append(project)
    if settlement and "HostSoundness" not in lean:
        lean.append("HostSoundness")
    if (policy or producer_reads) and "composition/ordered_settlement" not in lean:
        lean.append("composition/ordered_settlement")
    # Compositions compile sibling libraries directly from their source trees.
    for project in projects:
        if project not in lean:
            sources = [source.parent.relative_to(ROOT).as_posix() + "/"
                       for source in composition_sources(project)]
            if touches(changed, sources):
                lean.append(project)
    references = touches(changed, REFERENCE_INPUTS)
    if references:
        lean.extend(p for p in ("relational", "composition/reference_cohort", "merge_candidate") if p not in lean)
    if touches(changed, FOLD_INPUTS):
        for project in ("relational", "composition/reduced_disclosure"):
            if project not in lean:
                lean.append(project)
    if touches(changed, ANSWER_LINE_INPUTS) and "composition/durable_answers" not in lean:
        lean.append("composition/durable_answers")
    lean.sort()
    confinement = touches(changed, (
        "crates/worth-relational/src/schema/producer_reads/",
        "crates/worth-relational/src/walks/derived.rs",
        "crates/worth-query-decl/src/program/uses.rs",
        "crates/worth-query-settle/src/produce/admission.rs",
    ))
    ranked = touches(changed, RANKED_COHORT_INPUTS)
    split = touches(changed, SPLIT_INPUTS)
    every_kernel = touches(changed, VERUS_INPUTS)
    verus = [name for name, read in kernels.items()
             if every_kernel or touches(changed, read) or ((ranked or split or references or confinement) and name == "relational")
             or (name == "query_decl" and touches(changed, REFERENCE_ADMISSION_INPUTS))
             or (policy and name == "authz")
             or (name == "query_settle" and (producer_reads or touches(changed, FOLD_INPUTS)))
             or (name == "query_host" and touches(changed, PLATFORM_RECORD_INPUTS + REFUSAL_COLLAPSE_INPUTS + NATIVE_WRITE_INPUTS))]
    if "query_host" not in verus and touches(changed, (
        "crates/worth-query-host/src/write/plan.rs",
        "crates/worth-query-host/src/write/act.rs",
        "crates/worth-query-host/src/write/preview.rs",
        "crates/worth-query-host/src/session/approval.rs",
        "crates/worth-query-host/src/session/signed.rs",
        "crates/worth-query-runtime/src/lib.rs",
    )):
        verus.append("query_host")
    retry = touches(changed, WATCH_RETRY_INPUTS)
    if "query_host" not in verus and (retry or touches(changed, FOLD_INPUTS)):
        verus.append("query_host")
    if "relational" not in verus and touches(changed, FOLD_INPUTS):
        verus.append("relational")
    if "exact_sum" not in verus and "crates/worth-value/src/summary.rs" in changed:
        verus.append("exact_sum")
    claimed = {p.relative_to(ROOT).as_posix() for claims in QUINT_TRACKS.values() for p in track_files(claims)}
    unclaimed = [path for path in changed if path.startswith(QUINT_ROOT) and path not in claimed]
    every_track = touches(changed, QUINT_INPUTS) or bool(unclaimed)
    signed = touches(changed, SIGNED_MERGE_INPUTS)
    quint = [track for track, claims in QUINT_TRACKS.items()
             if every_track or track in registered or touches(changed, claims)
             or ((ranked or signed) and track == "relational")
             or (references and track in ("host", "relational"))]
    if (settlement or retry) and "host" not in quint:
        quint.extend(["host verify", "host mutants-reads"])
    if touches(changed, REFUSAL_INPUTS + COMPONENT_INPUTS + ANSWER_LINE_INPUTS + SHARED_EVAL_INPUTS) and "relational" not in verus:
        verus.append("relational")
    if "relational" not in verus and touches(changed, DELETED_RESTORE_INPUTS + SPLIT_INPUTS):
        verus.append("relational")
    if touches(changed, GROUP_INPUTS):
        lean = sorted(set(lean) | {"relational", "composition/grouped_settlement"})
        if "relational" not in verus:
            verus.append("relational")
        if "relational" not in quint:
            quint.append("relational group-reads")
    if touches(changed, JOB_ADMISSION_INPUTS):
        if "job_admission" not in verus:
            verus.append("job_admission")
        if "AdmissionSoundness" not in lean:
            lean.append("AdmissionSoundness")
            lean.sort()
        if "jobs-external-admission" not in quint:
            quint.append("jobs-external-admission")
    if split and "relational" not in quint:
        quint.append("relational split-lineage")
    if touches(changed, CUTOFF_INPUTS):
        for project in ("HostSoundness", "composition/asked_answers"):
            if project not in lean:
                lean.append(project)
        if "query_host" not in verus:
            verus.append("query_host")
        if "host" not in quint:
            quint.append("host child-cutoff")
    return lean, verus, quint


def registrations_only(before: str, after: str) -> list[str] | None:
    """Return affected tracks only for literal additions with identical selector logic."""
    def split(source):
        tree = ast.parse(source)
        tables = {}
        for node in tree.body:
            if (isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name)
                    and node.target.id in ("QUINT_TRACKS", "QUINT_PARTS")):
                table = ast.literal_eval(node.value)
                if (not isinstance(node.value, ast.Dict) or len(table) != len(node.value.keys)
                        or node.target.id in tables):
                    raise ValueError
                tables[node.target.id] = table
                node.value = ast.Constant(None)
        return ast.dump(tree), tables

    try:
        old_logic, old = split(before)
        new_logic, new = split(after)
        if old_logic != new_logic or old.keys() != new.keys():
            return None
        affected = set()
        for name, table in new.items():
            if not old[name].keys() <= table.keys():
                return None
            for track, entries in table.items():
                previous = old[name].get(track, ())
                if not isinstance(entries, tuple) or entries[:len(previous)] != previous:
                    return None
                if entries != previous:
                    affected.add(track)
        return sorted(affected) or None
    except (SyntaxError, TypeError, ValueError):
        return None


def changed_between(base: str, head: str) -> list[str]:
    # --no-renames reports both sides of a rename, so a file leaving a track counts too.
    out = subprocess.run(["git", "diff", "--name-only", "--no-renames", base, head],
                         cwd=ROOT, check=True, capture_output=True, text=True).stdout
    return [line for line in out.splitlines() if line]


def select_diff(paths: list[str], base: str, head: str):
    selector = "tools/proof_scope.py"
    if selector in paths:
        versions = [subprocess.run(["git", "show", f"{rev}:{selector}"], cwd=ROOT,
                                   capture_output=True, text=True) for rev in (base, head)]
        if all(v.returncode == 0 for v in versions):
            tracks = registrations_only(*(v.stdout for v in versions))
            if tracks and all(t in QUINT_TRACKS for t in tracks):
                return select([p for p in paths if p != selector], tuple(tracks))
    return select(paths)


def lean_jobs(projects: list[str]) -> list[dict]:
    # Keep short projects together to amortize the 759 MB toolchain restore.
    # The three longest non-host projects each anchor a separate batch.
    anchors = ("store", "live_footprint", "relational")
    batches = [[p] if p in projects else [] for p in anchors]
    others = [p for p in lean_projects() if p not in anchors and p != "HostSoundness"]
    for i, project in enumerate(others):
        if project in projects:
            batches[i % len(batches)].append(project)
    jobs = [dict(batch=key, projects=",".join(batch), shard=1, shards=1)
            for key, batch in zip(anchors, batches) if batch]
    if "HostSoundness" in projects:
        jobs.extend(dict(batch="host", projects="HostSoundness", shard=i, shards=3) for i in range(1, 4))
    return jobs


# Distribute independent calls. The slowest safety checks get a runner
# without competing JVMs. The remaining rows are striped across the rest.
QUINT_SHARDS = {
    "store recovery": (3, "Recovers"),
    "store checkpoints-blobs-replica": (4, "Checkpoints"),
    "store quorum-directory": (2, ""),
    "relational git-undo": (4, "SemanticGit"),
    "relational group-publication": (2, ""),
    "relational publication-time": (2, ""),
    "host verify": (3, ""),
    "host mutants-reads": (3, ""),
    "host mutants-writes": (2, ""),
    "pinned-page-reuse": (3, ""),
    "jobs-external-admission": (2, ""),
    "effect-ownership": (2, ""),
    "restore-revocation": (2, ""),
}


def quint_jobs(tracks: list[str]) -> list[dict]:
    jobs = []
    for track in tracks:
        for part in QUINT_PARTS.get(track, ("",)):
            name = f"{track} {part}" if part else track
            count, solo = QUINT_SHARDS.get(name, (1, ""))
            for i in range(1, count + 1):
                jobs.append(dict(track=name, shard=i, shards=count, solo=solo))
    return jobs


def outputs(lean: list[str], verus: list[str], quint: list[str]) -> str:
    every_kernel = verus == list(verus_kernel_roots())
    return (f"lean={json.dumps(lean_jobs(lean))}\n"
            f"verus={'all' if every_kernel else ','.join(verus)}\n"
            f"quint={json.dumps(quint_jobs(quint))}\n")


def summary(changed: list[str] | None, lean: list[str], verus: list[str], quint: list[str]) -> str:
    basis = "every track (full sweep)" if changed is None else f"{len(changed)} changed path(s)"
    return ("### Proof scope\n\n"
            f"Derived from {basis}.\n\n| Track | Runs |\n|---|---|\n"
            f"| Lean | {', '.join(lean) if lean else 'skipped'} |\n"
            f"| Verus | {', '.join(verus) if verus else 'skipped'} |\n"
            f"| Quint | {', '.join(quint) if quint else 'skipped'} |\n")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    scope = parser.add_mutually_exclusive_group(required=True)
    scope.add_argument("--all", action="store_true")
    scope.add_argument("--diff", nargs="+", metavar="REV")
    scope.add_argument("--paths", nargs="+", metavar="PATH")
    scope.add_argument("--check", action="store_true")
    scope.add_argument("--selftest", action="store_true")
    parser.add_argument("--summary", type=pathlib.Path)
    options = parser.parse_args(argv[1:])
    if options.selftest:
        import proof_ledger_selftest
        return proof_ledger_selftest.run()

    problems = drift()
    for problem in problems:
        print(f"ERROR: proof scope drift: {problem}", file=sys.stderr)
    if problems:
        return 1
    if options.check:
        print("proof scope tables match the tree", file=sys.stderr)
        return 0

    if options.diff and len(options.diff) > 2:
        parser.error("--diff takes <base> [<head>]")
    if options.diff:
        base, head = options.diff[0], options.diff[1] if len(options.diff) > 1 else "HEAD"
        changed = changed_between(base, head)
        lean, verus, quint = select_diff(changed, base, head)
    else:
        changed = options.paths
        lean, verus, quint = select(changed)
    sys.stdout.write(outputs(lean, verus, quint))
    report = summary(changed, lean, verus, quint)
    sys.stderr.write(report)
    if options.summary:
        with options.summary.open("a", encoding="utf-8") as handle:
            handle.write(report)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
