#!/usr/bin/env python3
"""Check the relational Quint models, witness their scenarios, refute every
mutant and replay every recorded trace.

Usage: python3 proofs/quint/relational/check_models.py [--jobs N] [--groups-only | --part PART]

CI selects --part via QUINT_PARTS in tools/proof_scope.py, then distributes
the selected rows across runners. Tampered replays follow their trace.
Without either filter the full table runs in its original order.

Each model as built is simulated (`quint run`) and then verified by Apalache
up to its step bound; each mutant must be refuted (Apalache finds `Safe`
violated) within the same bound. The bound covers every counterexample the
mutants need. Apalache must reach each witness on the unmutated model.
Simulation also checks common scenarios. See GroupSum.md for aggregate coverage. The traces recorded
from a real home (`tests/suite/quint_traces.rs`) are replayed through the trace
modules. Rows run concurrently through `tools/quint/run_batch.py`
(`--jobs N`, default min(4, CPU count)), each `run_quint.py` call in its own
scratch directory with its own Apalache server, and print in the fixed order
below. Needs quint on PATH (or QUINT) and a JRE.
"""

from __future__ import annotations

import argparse
import tempfile
import json
import pathlib
import sys
from collections import Counter

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/quint"))
import run_batch  # noqa: E402  (the shared Quint scheduler, beside run_quint.py)

CONFORMANCE = HERE.parent / "conformance"
SIGNED = HERE / "SignedMerge.qnt"
GIT = HERE / "SemanticGitVerify.qnt"
EFFECTS = HERE / "Effects.qnt"
UNDO = HERE / "WorkspaceUndo.qnt"
RANKED = HERE / "RankedCohortClose.qnt"
RANKED_DEFECTS = {
    "CompareRankOnlyMutant": "NoPrematureContest",
    "SkipArrivalHolderWakeMutant": "NoPrematureContest",
    "SkipPostFinalCloseSweepMutant": "NoUnsweptDeparture",
    "JudgeProvisionalMutant": "NoPrematureContest",
    "DuplicateHolderMutant": "NoDuplicateHolder",
    "CircularHoldMutant": "DeadlockFreeTransfer",
    "EarlyExposureMutant": "NoUnboundExposure",
}
IMPORT = HERE / "ImportCorrespondence.qnt"
IMPORT_DEFECTS = {
    "PatchBaseFreshnessMutant": "CertifiedSyncPreserved",
    "OmitGestureHeadMutant": "NoSilentRebind",
    "DropAcceptedEmptyBaseCheckMutant": "NoSilentRebind",
    "EndpointOnlyEmptyBaseCheckMutant": "NoSilentRebind",
    "DropBasePreservationMutant": "NoSilentRebind",
    "FreshBridgeOnlyMutant": "CertifiedSyncPreserved",
    "DropEmptyBasePriorCheckMutant": "NoSilentRebind",
}
HISTORY = HERE / "ReferenceHistory.qnt"
REFERENCES = HERE / "ReferenceCohort.qnt"
OWNER = HERE / "InitialOwner.qnt"
SPLIT = HERE / "SplitLineage.qnt"
BINDING = HERE / "DeclarationBinding.qnt"
BOUND = "6"
SAMPLES, STEPS = "5000", "16"

# (model file, module, must hold)
RUNS: list[tuple[pathlib.Path, str, bool]] = [
    (OWNER, "Enrolled", True),
    (OWNER, "HalfEnrollment", False),
    (OWNER, "ReelectOwner", False),
    (OWNER, "RepeatBootstrap", False),
    (OWNER, "RestoreGrant", False),
    (OWNER, "ReactivateOwner", False),
    (BINDING, "BindsDeclarations", True),
    (BINDING, "SkipWal", False),
    (BINDING, "SkipTop", False),
    (BINDING, "IgnoreIndex", False),
    (BINDING, "IgnoreProgram", False),
    (BINDING, "IgnoreCount", False),
    (BINDING, "IgnoreOrder", False),
    (BINDING, "IgnoreOverlap", False),
    (BINDING, "AllowUnbound", False),
    (GIT, "ExpectedMoves", True),
    (GIT, "CommitOnlyMove", False),
    (GIT, "CompareBeforeLane", False),
    (GIT, "CompareOnlyFrom", False),
    (GIT, "ReviewedRevert", True),
    (GIT, "IgnoresReviewGeneration", False),
    (GIT, "SkipsDeliveryCheck", False),
    (GIT, "SemanticGit", True),
    (GIT, "ScopeMove", True),
    (GIT, "LeavesOldRows", False),
    (GIT, "IgnoresPlacement", False),
    (GIT, "RefusesLocalEdit", False),
    (GIT, "AdmitsStaleReads", False),
    (GIT, "IgnoresRewinds", False),
    (GIT, "MergesOverConflicts", False),
    (EFFECTS, "AdmittedEffects", True),
    (EFFECTS, "ExpiryResends", False),
    (EFFECTS, "SkipOrigin", False),
    (EFFECTS, "RenewTransfers", False),
    (UNDO, "Undoes", True),
    (UNDO, "UndoesPartOfAGroup", False),
    (UNDO, "UndoesSentEffects", False),
    (UNDO, "KeepsUndoneEffectsPending", False),
    (UNDO, "RedoLeavesEffectsCancelled", False),
]

# (model file, module, witness scenario)
WITNESSES: list[tuple[pathlib.Path, str, str]] = [
    (OWNER, "Enrolled", "witnessLostReply"),
    (OWNER, "Enrolled", "witnessReserved"),
    (OWNER, "Enrolled", "witnessRevoked"),
    (OWNER, "Enrolled", "witnessSuspended"),
    (BINDING, "BindsDeclarations", "witnessWal"),
    (BINDING, "BindsDeclarations", "witnessExtend"),
    (BINDING, "BindsDeclarations", "witnessBackfill"),
    (BINDING, "BindsDeclarations", "witnessProgram"),
    (BINDING, "BindsDeclarations", "witnessSwap"),
    (BINDING, "BindsDeclarations", "witnessSuffix"),
    (GIT, "ScopeMove", "witnessClusterRekey"),
    (GIT, "ScopeMove", "witnessLocalMerge"),
    (GIT, "ScopeMove", "witnessPlacementConflict"),
    (GIT, "ExpectedMoves", "witnessReturnedTarget"),
    (GIT, "ExpectedMoves", "witnessSourceChanged"),
    (GIT, "ExpectedMoves", "witnessUndo"),
    (GIT, "ExpectedMoves", "witnessRedo"),
    (GIT, "ReviewedRevert", "witnessResolvedAppend"),
    (GIT, "ReviewedRevert", "witnessCustodyRefusal"),
    (GIT, "ReviewedRevert", "witnessReturnedHeadRefusal"),
    (GIT, "SemanticGit", "witnessThreeWayMerge"),
    (GIT, "SemanticGit", "witnessMergeConflict"),
    (GIT, "SemanticGit", "witnessStaleCommitFenced"),
    (GIT, "SemanticGit", "witnessRewoundCommitFenced"),
    (EFFECTS, "AdmittedEffects", "witnessRetry"),
    (EFFECTS, "AdmittedEffects", "witnessLate"),
    (EFFECTS, "AdmittedEffects", "witnessHeld"),
    (EFFECTS, "AdmittedEffects", "witnessRenew"),
    (UNDO, "Undoes", "witnessRedoReenqueues"),
    (UNDO, "Undoes", "witnessSentEffectFencesUndo"),
]

TRACES: list[tuple[pathlib.Path, str, pathlib.Path]] = [
    (OWNER, "OwnerTrace", HERE / "initial_owner.itf.json"),
    (RANKED, "RankedCloseTrace", HERE / "ranked_cohort_close.itf.json"),
    (IMPORT, "ImportTrace", HERE / "import_correspondence.itf.json"),
    (IMPORT, "ImportTrace", HERE / "import_pick.itf.json"),
    (IMPORT, "ImportTrace", HERE / "import_restored_gesture.itf.json"),
    (IMPORT, "ImportTrace", HERE / "import_fresh_gesture.itf.json"),
    (HISTORY, "HistoryTrace", HERE / "reference_history.itf.json"),
    (REFERENCES, "ReferenceTrace", HERE / "reference_cohort.itf.json"),
    (BINDING, "DeclarationTrace", HERE / "declaration_binding.itf.json"),
    (GIT, "ScopeMoveTrace", HERE / "scope_move.itf.json"),
    (SIGNED, "SignedRecoveryTrace", HERE / "signed_recovery.itf.json"),
    (SIGNED, "SignedMergeTrace", HERE / "signed_merge.itf.json"),
    (GIT, "HistoryHeadsTrace", HERE / "history_heads.itf.json"),
    (GIT, "ReviewedRevertTrace", HERE / "reviewed_revert.itf.json"),
    (GIT, "SemanticGitTrace", CONFORMANCE / "semantic_git.itf.json"),
    (EFFECTS, "EffectsTrace", HERE / "effects.itf.json"),
    (UNDO, "WorkspaceUndoTrace", CONFORMANCE / "workspace_undo.itf.json"),
]


# (mode, module, property, run_quint.py arguments, verdict when passed, checker)
Row = tuple[str, str, str, list[str], str, str]


# Keep the protocol prerequisites and their production traces together.
GROUP_SUM = HERE / "GroupSum.qnt"
GROUP_PIN = HERE / "GroupPin.qnt"
GROUP_DRAFT = HERE / "GroupDraft.qnt"
GROUP_FLOOR = HERE / "GroupFloor.qnt"
GROUP_MODELS = (GROUP_FLOOR, GROUP_SUM, GROUP_PIN, GROUP_DRAFT)
REFINED = HERE / "Refined.qnt"
SCOPED = HERE / "Predecessor.qnt"
DAG = HERE / "FootprintDag.qnt"
DISCOVERY = HERE / "Discovery.qnt"
TIME = HERE / "PublicationTime.qnt"
COMPLETION = HERE / "CompletionFrontier.qnt"
BOUNDS = {RANKED: "8", SPLIT: "8", COMPLETION: "12", SCOPED: "4", DISCOVERY: "4", REFINED: "4", DAG: "3", TIME: "4", BINDING: "10", GROUP_SUM: "10", GROUP_DRAFT: "7", GROUP_FLOOR: "10"}
TRACES.extend([
    (COMPLETION, "CompletionTrace", HERE / "completion_frontier.itf.json"),
    (SPLIT, "SplitTrace", HERE / "split_lineage.itf.json"),
    (REFINED, "RefinedTrace", HERE / "refined.itf.json"),
    (DISCOVERY, "DiscoveryTrace", HERE / "discovery.itf.json"),
    (DISCOVERY, "RefusalTrace", HERE / "refusal.itf.json"),
    (SCOPED, "PredecessorTrace", HERE / "predecessor.itf.json"),
    (DAG, "FootprintTrace", HERE / "footprint_dag.itf.json"),
    (TIME, "PublicationTrace", HERE / "publication_time.itf.json"),
    (GROUP_FLOOR, "GroupFloorTrace", CONFORMANCE / "group_floor.itf.json"),
    (GROUP_DRAFT, "GroupDraftTrace", CONFORMANCE / "group_draft.itf.json"),
    (GROUP_SUM, "GroupSumTrace", CONFORMANCE / "group_sum.itf.json"),
    (GROUP_PIN, "GroupPinTrace", CONFORMANCE / "group_pin.itf.json"),
    (GROUP_PIN, "OccupancyTrace", HERE / "group_subject.itf.json"),
])
COMMON_GROUP_WITNESSES = {"witnessField", "witnessEdge", "witnessWal", "witnessWaiting", "witnessRollback", "witnessHidden"}
for model, clean, defects, scenarios in (
    (RANKED, "RankedClose", tuple(RANKED_DEFECTS), ("CrossRank", "SameRank", "Detach", "Contest", "MixedWave")),
    (IMPORT, "Correspondence", tuple(IMPORT_DEFECTS),
     ("Four", "Alternating", "Chain", "ForwardPick", "BackPick", "Withdrawal", "Keep",
      "KeptPartner", "InheritedWithdrawal", "FirstPick", "WithdrawnPick",
      "RestoredGesture", "FreshGesture")),
    (HISTORY, "History", ("WatchIdOnly", "IgnoreLife", "LoseEdge"),
     ("Transfer", "Withdrawal", "Recovery", "Release")),
    (REFERENCES, "References", ("EarlyReader", "DoubleClaim", "StopsSeal", "HiddenCharge"),
     ("Cyclic", "Stopped")),
    (SPLIT, "Restores", (),
     ("Handback", "RemoteReturn", "Ambiguous", "Replacement", "Wave", "WavePair", "WaveSingle", "WaveDrop", "WaveRename",
      "RivalDrop", "Borrow", "FinalRivals")),
    (SIGNED, "SignedMerge",
     ("ExecutesStaleVote", "LandsUnresolved", "DropsActionClause", "OmitsSourceFence", "PublishesSignFirst", "MovesTagLater",
      "ForgetsReceipt", "DoubleSpendsSharedProof", "AnswersLatestHead"),
     ("Unresolved", "StaleVoteRefused", "CrashBeforeReceipt", "CrashAfterReceipt", "ForcedCommit", "DivergentApproval", "ExpiredWhileQueued", "CrashAfterDurability",
      "RejectedCompetitor", "ReplayAfterTagMove")),
    (REFINED, "Refines",
     ("SkipCleanRank", "SkipStock", "LostStockRetraction", "SkipBarrier", "LooseStage", "Premature", "MissedEdge", "DropRetired", "Swallow", "UndoOld", "SkipLog", "StaleOpen"),
     ("Bridge", "Stock", "Shift", "Mixed", "Resize", "Rotate", "Parallel", "Retraction", "Vacated", "Discovery", "Invalid", "Undo", "Wal", "Open")),
    (DISCOVERY, "Discover", ("NoGuard", "LostEmpty", "StalePreview"), ("Reopen", "BackEdge")),
    (DISCOVERY, "DeferredRefusal", ("EarlyRefusal",), ("Hint", "Wait", "Miss")),
    (COMPLETION, "Completion", ("DirectOnly", "EarlyNames", "DropLast", "CountHidden"), ("Last", "Late", "Silent")),
    (SCOPED, "ScopedReads", ("BothArms", "WakeSibling", "LoseArrival", "LoseDeparture", "PermitBackEdge"),
     ("Overlap", "Retraction", "Return", "Refusal")),
    (DAG, "GrowingFrontier", ("LostBridge",), ("Growth", "Settled")),
    (DAG, "DirtyWaves", ("MissingOverlap", "UncheckedReader"), ("Concurrent", "Discovery")),
    (TIME, "Publication",
     ("SampleBeforeWait", "EncodeEarly", "WithholdAuthorized", "RetryWithheld", "ReusePermit"),
     ("LateLock", "ReadCrash", "CoveredCrash", "Executed", "Revoked", "LateDriver")),
    (GROUP_FLOOR, "FloorMoves",
     ("DestinationOnly", "AddParents", "Blind", "StampHistory", "SplitRoot"),
     ("Parents", "Resolution", "Adoption", "Departure", "History", "RecoveredZero")),
    (GROUP_DRAFT, "DraftReads",
     ("IgnoreEmpty", "CompareCandidate", "DropDeparture", "SkipHome"),
     ("TwoReads", "Negative", "Losing", "Rebase", "Progress")),
    (GROUP_SUM, "GroupPublication",
     ("LeavesDeparture", "KeepsPrice", "KeepsEqualPair", "EarlyRoot", "WalLeaks", "TrustsField",
      "TrustsEdge", "UsesParent", "DropsTail", "TornRoot"),
     ("Swap", "Merge", "Field", "Edge", "Recovery", "Wal", "Waiting", "Abort", "Rollback")),
    (GROUP_PIN, "ManagedGroups", ("OnlyArrival", "LeakTicket", "RestartSwap", "ReuseEmpty", "EarlyWriter", "EarlyDonor"),
     ("Swap", "Move", "Retire", "Reentry", "Writer", "Donor")),
    (GROUP_PIN, "GroupReads",
     ("RetroactivePin", "AllowsABA", "CheckCountOnly", "CheckNewestOnly", "OldPlacement", "ProbeHidden",
      "LatestValue", "MissesGeneration", "MissesRevocation", "SelectedOnly"),
     ("Empty", "Retained", "Second", "Tip", "ABA", "Replacement", "OlderDeletion", "Scope",
      "Hidden", "Race", "Revoked", "MovedOut")),
):
    RUNS.append((model, clean, True))
    RUNS.extend((model, mutant, False) for mutant in defects)
    WITNESSES.extend((model, clean, f"witness{name}") for name in scenarios)


PARTS = ("owner-binding", "git-undo", "group-publication", "group-reads", "publication-time", "ranked-cohort-close", "split-lineage", "import-correspondence")
PART_MODELS = {
    "owner-binding": (OWNER, BINDING, EFFECTS, REFERENCES, HISTORY),
    "git-undo": (GIT, SIGNED, UNDO),
    "group-publication": (GROUP_SUM, GROUP_DRAFT, GROUP_FLOOR),
    "group-reads": (GROUP_PIN,),
    "publication-time": (COMPLETION, TIME, DAG, REFINED, DISCOVERY, SCOPED),
    "ranked-cohort-close": (RANKED,),
    "split-lineage": (SPLIT,),
    "import-correspondence": (IMPORT,),
}


def report(row: Row, outcome: run_batch.Outcome) -> bool:
    mode, module, prop, _, verdict, checker = row
    print(f"| {mode} | {module} | `{prop}` | {verdict if outcome.passed else 'FAILED'} | {checker} |", flush=True)
    if not outcome.passed:
        print(outcome.output[-4000:], file=sys.stderr)
    return outcome.passed


def rows(groups_only: bool = False) -> list[Row]:
    def limits(spec, module):
        if spec == IMPORT:
            return "5000", "10", "10"
        if spec in (REFERENCES, HISTORY):
            return "5000", "32", "12"
        if spec == SIGNED or module in {"ReviewedRevert", "IgnoresReviewGeneration", "SkipsDeliveryCheck"}:
            return "10000", "24", "12"
        return SAMPLES, STEPS, BOUNDS.get(spec, BOUND)

    table: list[Row] = []
    for spec, module, holds in RUNS:
        if groups_only and spec not in GROUP_MODELS:
            continue
        samples, steps, bound = limits(spec, module)
        both = f"quint run {samples} samples x {steps} steps"
        if holds:
            args = ["check", str(spec), module, "Safe", "--samples", samples, "--steps", steps, "--verify", bound]
            table.append(("check", module, "Safe", args, "holds", f"{both}; Apalache {bound} steps"))
        else:
            prop = RANKED_DEFECTS[module] if spec == RANKED else "Safe"
            if spec == IMPORT:
                prop = IMPORT_DEFECTS[module]
            if spec == HISTORY:
                prop = "ColdEqualsSealed" if module == "LoseEdge" else "NoSilentRebind"
            args = ["refute", str(spec), module, prop, "--verify", bound]
            table.append(("refute", module, prop, args, "refuted", f"Apalache {bound} steps"))
    if not groups_only:
        for mutant, prop in (("RemoteSiblingTieBreak", "NoIdentityTheft"),
                             ("RemoteSiblingVeto", "ExactRestoration"),
                             ("SkipReplacementGuard", "ReplacementStartsFresh"),
                             ("IndependentSideResolve", "NoCrossParentMix"),
                             ("ReuseLiveSide", "NoLiveAliasing"),
                             ("IgnoreDepartingLocalSiblingMutant", "WaveInvariance"),
                             ("IgnoreDepartingLocalSiblingMutant", "WavePairInvariance"),
                             ("EagerWaveReviveMutant", "NoLiveNameOnErasedRow"),
                             ("EagerWaveReviveMutant", "WaveRenameInvariance"),
                             ("RefuseTentativeRival", "RivalDrop"),
                             ("WipeOnUnrelatedBorrow", "BorrowPreservesSplit")):
            args = ["refute", str(SPLIT), mutant, prop, "--verify", BOUNDS[SPLIT]]
            table.append(("refute", mutant, prop, args, "refuted", f"Apalache {BOUNDS[SPLIT]} steps"))
    # Check both failure directions independently. A safety counterexample
    # alone cannot establish rejection of a lawful disjoint rebase.
    for mutant, prop in (("CompareCandidate", "PublishedReadsHold"),
                         ("CompareCandidate", "Progress"),
                         ("SkipHome", "NoEffectsFromRefusedAttempt")):
        args = ["refute", str(GROUP_DRAFT), mutant, prop, "--verify", "7"]
        table.append(("refute", mutant, prop, args, "refuted", "Apalache 7 steps"))
    for spec, module, scenario in WITNESSES:
        if groups_only and spec not in GROUP_MODELS:
            continue
        samples, steps, bound = limits(spec, module)
        both = f"quint run {samples} samples x {steps} steps"
        # Rare ordered histories need deterministic reachability, independent of seed.
        simulate = spec != SPLIT and (spec not in GROUP_MODELS or scenario in COMMON_GROUP_WITNESSES)
        args = ["witness", str(spec), module, scenario, "--samples", samples if simulate else "0",
                "--steps", steps, "--verify", bound]
        checker = f"Apalache {bound} steps"
        table.append(("witness", module, scenario, args, "reached", f"{both}; {checker}" if simulate else checker))
    for spec, module, trace in TRACES:
        if groups_only and spec not in GROUP_MODELS:
            continue
        args = ["trace", str(spec), str(trace), "--module", module]
        table.append(("trace", module, f"matches on {trace.name}", args, "replayed",
                      "quint test (TypeScript), 1 sample"))
    return table


def partition(table: list[Row]) -> dict[str, list[Row]]:
    """Check the exact calls CI will dispatch, including their arguments and bounds."""
    if tuple(PART_MODELS) != PARTS:
        raise ValueError("PART_MODELS must name each relational PARTS entry once, in order")
    parts = {part: [row for row in table if pathlib.Path(row[3][1]) in models]
             for part, models in PART_MODELS.items()}
    full = Counter(tuple(row[3]) for row in table)
    assigned = Counter(tuple(row[3]) for rows in parts.values() for row in rows)
    for call in full | assigned:
        if full[call] != 1 or assigned[call] != 1:
            raise ValueError(f"{' '.join(call)}: expected exactly one occurrence per full run "
                             f"and across parts, found {full[call]} in full table and {assigned[call]} across parts")
    for part, selected in parts.items():
        if not selected:
            raise ValueError(f"empty relational part: {part}")
    return parts


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--jobs", type=int, default=run_batch.default_jobs())
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--signed-only", action="store_true", help="only signed merge and its trace")
    selection.add_argument("--groups-only", action="store_true", help="only the group protocols")
    selection.add_argument("--draft-only", action="store_true", help="only the draft group protocol")
    selection.add_argument("--part", choices=PARTS, help="run only this part of the table")
    options = parser.parse_args(argv[1:])
    jobs = options.jobs
    table = rows()
    try:
        parts = partition(table)
    except ValueError as error:
        parser.error(str(error))
    if options.part:
        table = parts[options.part]
    elif options.signed_only:
        table = [row for row in table if row[3][1] == str(SIGNED)]
    elif options.draft_only:
        table = [row for row in table if row[3][1] == str(GROUP_DRAFT)]
    elif options.groups_only:
        table = rows(groups_only=True)
    table = run_batch.ci_shard(table, lambda row: row[3])
    print("| Mode | Module | Property | Result | Checker (samples, steps) |\n|---|---|---|---|---|")
    outcomes = run_batch.outcomes([row[3] for row in table], max(1, jobs))
    passed = [report(row, outcome) for row, outcome in zip(table, outcomes)]
    if not all(passed):
        return 1
    # Remove the retraction wave in the separating edit, then independently
    # substitute the stale writer's contribution in the vacated-box probe.
    mutations = {
        "OccupancyTrace": [(2, "life", "2"), (3, "a", "1"), (4, "rows", "1")],
        "RankedCloseTrace": [(1, "holders", "2"), (3, "position", "1"), (6, "bookmarks", "1")],
        "SplitTrace": [(8, "refusal", "0"), (9, "c", "1"), (10, "a", "2"),
                       (21, "b", "2"), (26, "a", "0"), (30, "a", "1"), (37, "c", "0"),
                       (43, "liveTwo", "1"), (48, "x", "0"), (48, "y", "2"),
                       (53, "c", "0"), (58, "o1", "0"), (63, "a", "0"),
                       (68, "z0", "0"), (73, "refusal", "0")],
        "DeclarationTrace": [(22, "rows", "2"), (24, "rows", "-1")],
        "CompletionTrace": [(3, "seen", "1"), (2, "runs", "2")],
        "DiscoveryTrace": [(3, "answer", "4"), (4, "runs", "1")],
        "RefusalTrace": [(1, "answer", "0"), (2, "writerRuns", "1"), (3, "readerRuns", "1")],
        "FootprintTrace": [(1, "last", "7"), (1, "attempts", "7")],
        "SignedRecoveryTrace": [(1, "receipt", "1"), (2, "signed", "7"), (3, "receipt", "0")],
        "SignedMergeTrace": [(2,"votes","1"), (5,"sibling","4"), (7,"commit","2"), (7,"tag","0")],
        "ReviewedRevertTrace": [(2, "sibling", "8"), (10, "head", "3")],
        "import_correspondence.itf.json": [(6, "main", "3"), (9, "refused", False)],
        "import_pick.itf.json": [(3, "refused", True)],
        "import_restored_gesture.itf.json": [(4, "third", "0"), (7, "refused", False)],
        "import_fresh_gesture.itf.json": [(5, "refused", True)],
        "HistoryTrace": [(1, "refused", False), (2,"same",False), (4,"linked",False)],
        "HistoryHeadsTrace": [(3, "dstGen", "0"), (5, "dst", "0")],
        "PredecessorTrace": [(1, "result", "9"), (2, "ran", "1"), (3, "result", "6"), (5, "refused", "0")],
        "RefinedTrace": [(2, "waves", "2"), (10, "result", "3"), (11, "waves", "2"), (12, "result", "3"), (13, "waves", "4"), (14, "result", "2")],
    }
    for row in table:
        key = pathlib.Path(row[3][2]).name if row[1] == "ImportTrace" else row[1]
        for index, field, value in mutations.get(key, []):
            args = row[3].copy()
            observation = json.loads(pathlib.Path(args[2]).read_text())
            if isinstance(value, bool):
                observation["states"][index][field] = value
            else:
                observation["states"][index][field]["#bigint"] = value
            with tempfile.TemporaryDirectory() as scratch:
                trace = pathlib.Path(scratch) / "tampered.itf.json"
                trace.write_text(json.dumps(observation))
                args[2] = str(trace)
                negative = next(run_batch.outcomes([args], 1))
                if negative.passed or "Tests failed" not in negative.output:
                    print(negative.output, file=sys.stderr)
                    return 1
                print(f"Rejected tampered {row[1]} {field}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
