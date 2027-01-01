#!/usr/bin/env python3
"""Check the host session Quint model, witness its scenarios, refute every
mutant and replay every recorded trace.

Usage: python3 proofs/quint/host/check_models.py [--jobs N] [--part PART]

`HostSessionLifecycle.qnt` checks the session lifecycle and an independent
projection of a single Watch delivery window. Each module under `configs/`
instantiates one of those models, either as built
(`Production*`) or with one planted defect. Session configs use `FOCUS`
to narrow the environment to the affected family. Every module sits in its
own file because Quint serialises the whole compile unit for each Apalache
call. Narrowing keeps each Apalache call small. `Production` (every operation
offered) is simulated against `safety`, the conjunction of the four
invariants. Each `Production<Family>` config is simulated and then verified
by Apalache to every run of `VERIFY[family]` steps. Each mutant must be
refuted (Apalache finds its target invariant violated) within
`REFUTE[family]` steps of the family it is planted in, which covers its
shortest counterexample. The aggregate family is verified to 4 steps (5 take
Apalache about half an hour) although its mutant needs 5 (open, begin,
revoke, end and refresh); its 24-step simulation covers the longer runs. Each
witness scenario must be reached on an unmutated config by simulation, so no
invariant holds vacuously. Then the ITF traces the worth-query-host suite
records from a real home (`tests/suite/host_quint_trace.rs`) are replayed
through `HostSessionTrace.qnt` or `WatchDeliveryTrace.qnt`. Rows run concurrently through
`tools/quint/run_batch.py` (`--jobs N`, default min(4, CPU count)). Each
`run_quint.py` call runs in its own scratch directory with its own Apalache
server, and rows print in the fixed order below. Needs quint on PATH (or
QUINT) and a JRE. Apalache checks each invariant once per step over every
transition (`--invariants-after`), which checks the same states as checking it
after each transition apart, in far fewer solver calls.

`--part` runs one part of the table, for CI to run the parts as parallel jobs
(`QUINT_PARTS` in tools/proof_scope.py) with every bound unchanged: `verify`
(the as-built configs but schedules, the witnesses and the trace replays),
`schedules` (the schedule family's config: its 5-step verification, the
longest single Apalache call, and its witness), `fork-schedules` (operator
posture, publication interleavings and Rust replay), `mutants-reads` (the memo, watch, delivery and aggregate mutants) and
`mutants-writes` (the keyed-run, effect and schedule mutants).
"""

from __future__ import annotations

import argparse
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/quint"))
import run_batch  # noqa: E402  (the shared Quint scheduler, beside run_quint.py)

CONFIGS = HERE / "configs"
TRACE = HERE / "HostSessionTrace.qnt"
SAMPLES, STEPS = "20000", "24"
NO_STALE = "NoStaleRevocationAcrossAllHostSurfaces"
TWINS = "PairedTwinWorldS8"
HONEST = "HonestWatermarkedIdempotency"
SCHEDULES = "ScheduleNonJammingAndDefinerIsolation"

# Apalache step bounds per operation family (the FOCUS of its configs): every
# run of VERIFY steps on the as-built config, and REFUTE steps for its mutants.
VERIFY = {"Retry": "5", "Recorded": "7", "Readings": "5", "Delivery": "6", "Memo": "5", "Watch": "4", "Aggregate": "4", "Keyed": "5", "Effects": "5", "Schedules": "5"}
REFUTE = {"Retry": "2", "Recorded": "3", "Readings": "5", "Delivery": "4", "Memo": "5", "Watch": "4", "Aggregate": "5", "Keyed": "5", "Effects": "5", "Schedules": "5"}

# (as-built config, family), each simulated and then verified against `safety`.
PRODUCTION: list[tuple[str, str | None]] = [
    ('ProductionReadings', 'Readings'),
    ("Production", None),
    ("ProductionMemo", "Memo"),
    ("ProductionWatch", "Watch"),
    ("ProductionDelivery", "Delivery"),
    ("ProductionRecorded", "Recorded"),
    ("ProductionRetry", "Retry"),
    ("ProductionAggregate", "Aggregate"),
    ("ProductionKeyed", "Keyed"),
    ("ProductionEffects", "Effects"),
    ("ProductionSchedules", "Schedules"),
]

# (mutant config, invariant it must break, family)
MUTANTS: list[tuple[str, str, str]] = [
    ('WaitBeforeChecking', 'NoWaitCycle', 'Readings'),
    ('KeepDeadLeader', 'NoLostWaiter', 'Readings'),
    ('CollideWithSave', 'OneLeader', 'Readings'),
    ('ReverseSaveOrder', 'SavedOnce', 'Readings'),
    ('KeepEvictedNode', 'ValueHasNode', 'Readings'),
    ('UnchargedChild', 'EntriesWithinBudget', 'Readings'),
    ("GlobalPostureEpochLeak", TWINS, "Memo"),
    ("WindowExpiryUntracked", NO_STALE, "Memo"),
    ("IndeterminateSkipsPostureAdvance", NO_STALE, "Memo"),
    ("RelationMoveSkipsWatchOrPin", NO_STALE, "Aggregate"),
    ("ChargeRawRetry", "HiddenRetryS8", "Retry"),
    ("ReleaseAfterRevoke", "NoRevokedFrame", "Recorded"),
    ("RefusalLeavesOffer", "SettlesRefusal", "Recorded"),
    ("WatchLeavesTail", "safety", "Delivery"),
    ("WatchDirectInterrupt", "safety", "Delivery"),
    ("WatchRestoresAuthority", "safety", "Delivery"),
    ("WatchPreRevocationReadyCache", NO_STALE, "Watch"),
    ("WatchHoldsPostureMove", NO_STALE, "Watch"),
    ("AggregateViewBeforePosture", NO_STALE, "Aggregate"),
    ("RetiredWindowedKeyReexecutes", HONEST, "Keyed"),
    ("UnboundedKeyRetired", HONEST, "Keyed"),
    ("KeyedEffectsUnprunedResurrection", HONEST, "Keyed"),
    ("StillUncertainRedispatches", HONEST, "Effects"),
    ("InertClaim", HONEST, "Effects"),
    ("ScheduleOwnerGlobalOverwrite", SCHEDULES, "Schedules"),
    ("ScheduleHandlerFailureJamsBranch", SCHEDULES, "Schedules"),
]

# (unmutated config, witness scenario): each family's scenarios on the config
# Apalache verifies, so no verified config holds vacuously.
WITNESSES: list[tuple[str, str]] = [
    ('ProductionReadings', 'witnessWait'),
    ('ProductionReadings', 'witnessUnwind'),
    ('ProductionReadings', 'witnessRefusal'),
    ('ProductionReadings', 'witnessBatch'),
    ('ProductionReadings', 'witnessDrop'),
    ('ProductionReadings', 'witnessFull'),
    ("Production", "witnessNormalCommit"),
    ("ProductionMemo", "witnessRevocationReDecidesMemo"),
    ("ProductionAggregate", "witnessRefileHidesPinned"),
    ("ProductionMemo", "witnessIndeterminateWithheld"),
    ("ProductionMemo", "witnessIndeterminateRecovery"),
    ("ProductionKeyed", "witnessRetiredKeyUnknown"),
    ("ProductionKeyed", "witnessUnboundedSurvives"),
    ("ProductionRetry", "witnessHiddenSwitch"),
    ("ProductionRetry", "witnessYield"),
    ("ProductionRecorded", "witnessWithdrawal"),
    ("ProductionRecorded", "witnessRecovery"),
    ("ProductionRecorded", "witnessSuppression"),
    ("ProductionDelivery", "witnessOverflowRearm"),
    ("ProductionDelivery", "witnessRunningRaise"),
    ("ProductionDelivery", "witnessClosedWake"),
    ("ProductionWatch", "witnessDebounceDelivery"),
    ("ProductionWatch", "witnessLeadingThrottleDelivery"),
    ("ProductionWatch", "witnessTrailingThrottleDelivery"),
    ("ProductionWatch", "witnessThrottleHolds"),
    ("ProductionSchedules", "witnessRefusedFiringSpares"),
    ("ProductionEffects", "witnessStillUncertainKept"),
    ("ProductionEffects", "witnessInertClaimRefused"),
    ("Production", "witnessBobDiverges"),
]

TRACES = [HERE / "readings.itf.json", HERE / "drive_session.itf.json", HERE / "ops_session.itf.json"]

# (mode, module, property, run_quint.py arguments, verdict when passed, checker)
Row = tuple[str, str, str, list[str], str, str]

PARTS = ("child-cutoff", "verify", "schedules", "fork-schedules", "mutants-reads", "mutants-writes")
READS = {"Retry", "Recorded", "Readings", "Delivery", "Memo", "Watch", "Aggregate"}


def part_of(row: Row) -> str:
    mode, module = row[0], row[1]
    if module.startswith(("ChildCutoff", "Cutoff")):
        return "child-cutoff"
    if module == "StaleRelease":
        return "mutants-reads"
    if module in ("ForkSchedules", "SkipPostureFence", "StandingRelease", "ChangedOnly"):
        return "fork-schedules"
    if mode == "refute":
        family = next(f for m, _, f in MUTANTS if m == module)
        return "mutants-reads" if family in READS else "mutants-writes"
    return "schedules" if module == "ProductionSchedules" else "verify"


def report(row: Row, outcome: run_batch.Outcome) -> bool:
    mode, module, prop, _, verdict, checker = row
    print(f"| {mode} | {module} | `{prop}` | {verdict if outcome.passed else 'FAILED'} | {checker} |", flush=True)
    if not outcome.passed:
        print(outcome.output[-4000:], file=sys.stderr)
    return outcome.passed


def replica_rows() -> list[Row]:
    model = "ReplicaRead"
    spec = str(HERE / f"{model}.qnt")
    invariant = "ReleaseRequiresCurrentReader"
    table: list[Row] = []
    for mode, prop, result in [("check", invariant, "holds"), ("witness", "witnessRevocation", "reached")]:
        # The witness needs a successful read followed by revocation during a second read.
        samples = "50000" if mode == "witness" else "2000"
        args = [mode, spec, model, prop, "--samples", samples, "--steps", "10", "--verify", "8"]
        table.append((mode, model, prop, args, result, f"quint run {samples} x 10, Apalache 8 steps"))
    for mutant in ['StaleRelease']:
        args = ["refute", spec, mutant, invariant, "--verify", "8"]
        table.append(("refute", mutant, invariant, args, "refuted", "Apalache 8 steps"))
    trace = model + "Trace"
    args = ["trace", spec, str(HERE / "replica.itf.json"), "--module", trace]
    table.append(("trace", trace, "replica.itf.json", args, "replayed", "quint test"))
    return table


def rows() -> list[Row]:
    simulated = f"quint run {SAMPLES} samples x {STEPS} steps"
    table: list[Row] = []
    for module, family in PRODUCTION:
        args = ["check", str(CONFIGS / f"{module}.qnt"), module, "safety", "--samples", SAMPLES, "--steps", STEPS]
        checker = simulated
        if family:
            args += ["--verify", VERIFY[family], "--invariants-after"]
            checker += f"; Apalache {VERIFY[family]} steps"
        table.append(("check", module, "safety", args, "holds", checker))
    for module, invariant, family in MUTANTS:
        args = ["refute", str(CONFIGS / f"{module}.qnt"), module, invariant, "--verify", REFUTE[family],
                "--invariants-after"]
        table.append(("refute", module, invariant, args, "refuted", f"Apalache {REFUTE[family]} steps"))
    for module, scenario in WITNESSES:
        args = ["witness", str(CONFIGS / f"{module}.qnt"), module, scenario, "--samples", SAMPLES, "--steps", STEPS]
        table.append(("witness", module, scenario, args, "reached", simulated))
    for trace in TRACES:
        if trace.name == "readings.itf.json":
            args = ["trace", str(HERE / "ReadingFlights.qnt"), str(trace), "--module", "ReadingTrace"]
            table.append(("trace", "ReadingTrace", trace.name, args, "replayed", "quint test"))
            continue
        args = ["trace", str(TRACE), str(trace)]
        table.append(("trace", "HostSessionTrace", f"matches on {trace.name}", args, "replayed",
                      "quint test (TypeScript), 1 sample"))
    recorded = ["trace", str(HERE / "RecordedTrace.qnt"), str(HERE / "recorded.itf.json")]
    table.append(("trace", "RecordedTrace", "recorded.itf.json", recorded, "replayed", "quint test"))
    retry = ["trace", str(HERE / "WatchRetryTrace.qnt"), str(HERE / "watch_retry.itf.json")]
    table.append(("trace", "WatchRetryTrace", "watch_retry.itf.json", retry, "replayed", "quint test"))
    delivery = ["trace", str(HERE / "WatchDeliveryTrace.qnt"), str(HERE / "delivery.itf.json")]
    table.append(("trace", "WatchDeliveryTrace", "delivery.itf.json", delivery, "replayed",
                  "quint test (TypeScript), 1 sample"))
    fork = str(HERE / "ForkSchedules.qnt")
    sim = ["--samples", SAMPLES, "--steps", STEPS]
    table.extend([
        ("witness", "ForkSchedules", "witnessPausedWithDueWork",
         ["witness", fork, "ForkSchedules", "witnessPausedWithDueWork", *sim, "--verify", "4"],
         "reached", simulated + "; Apalache 4 steps"),
        ("check", "ForkSchedules", "PausedIsInert",
         ["check", fork, "ForkSchedules", "PausedIsInert", *sim, "--verify", "7", "--invariants-after"],
         "holds", simulated + "; Apalache 7 steps"),
        ("refute", "SkipPostureFence", "PausedIsInert",
         ["refute", fork, "SkipPostureFence", "PausedIsInert", "--verify", "5", "--invariants-after"],
         "refuted", "Apalache 5 steps"),
        ("trace", "ForkSchedules", "fork_schedules.itf.json",
         ["trace", fork, str(HERE / "fork_schedules.itf.json")],
         "replayed", "quint test (TypeScript), 1 sample"),
    ])
    references = str(HERE / "StandingRelease.qnt")
    table.extend([
        ("check", "StandingRelease", "NoMissedGate",
         ["check", references, "StandingRelease", "NoMissedGate", *sim, "--verify", "7", "--invariants-after"],
         "holds", simulated + "; Apalache 7 steps"),
        ("witness", "StandingRelease", "witnessColdRefusal",
         ["witness", references, "StandingRelease", "witnessColdRefusal", *sim], "reached", simulated),
        ("refute", "ChangedOnly", "NoMissedGate",
         ["refute", references, "ChangedOnly", "NoMissedGate", "--verify", "5", "--invariants-after"],
         "refuted", "Apalache 5 steps"),
        ("trace", "StandingRelease", "standing_release.itf.json",
         ["trace", references, str(HERE / "standing_release.itf.json")],
         "replayed", "quint test (TypeScript), 1 sample"),
    ])
    return table + replica_rows() + cutoff_rows()


def cutoff_rows() -> list[Row]:
    model = "ChildCutoff"
    spec = str(HERE / "ChildCutoff.qnt")
    sim = ["--samples", "5000", "--steps", "16"]
    table = [("check", model, "safety",
              ["check", spec, model, "safety", *sim, "--verify", "7", "--invariants-after"],
              "holds", "quint run 5000 x 16, Apalache 7 steps")]
    for scenario in ("Cut", "Revoke", "Saved", "Stop", "Cycle", "Eviction"):
        prop = "witness" + scenario
        args = ["witness", spec, model, prop, *sim]
        table.append(("witness", model, prop, args, "reached", "quint run 5000 x 16"))
    for mutant, prop, bound in [
        ("CutoffStale", "NoStaleRelease", "7"), ("CutoffRevoked", "NoRevokedRelease", "4"),
        ("CutoffOrphan", "NoOrphanParent", "3"), ("CutoffStop", "StoppedLeavesNothing", "3"),
        ("CutoffWait", "NoWaitCycle", "2"),
    ]:
        args = ["refute", spec, mutant, prop, "--verify", bound, "--invariants-after"]
        table.append(("refute", mutant, prop, args, "refuted", f"Apalache {bound} steps"))
    trace = HERE / "child_cutoff.itf.json"
    args = ["trace", spec, str(trace), "--module", "CutoffTrace"]
    table.append(("trace", "CutoffTrace", trace.name, args, "replayed", "quint test"))
    return table


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--replica", action="store_true")
    parser.add_argument("--jobs", type=int, default=run_batch.default_jobs())
    parser.add_argument("--part", choices=PARTS, help="run only this part of the table")
    options = parser.parse_args(argv[1:])
    jobs = options.jobs
    selected = replica_rows() if options.replica else rows()
    table = [row for row in selected if options.part in (None, part_of(row))]
    table = run_batch.ci_shard(table, lambda row: row[3])
    print("| Mode | Module | Property | Result | Checker (samples, steps) |\n|---|---|---|---|---|")
    outcomes = run_batch.outcomes([row[3] for row in table], max(1, jobs))
    passed = [report(row, outcome) for row, outcome in zip(table, outcomes)]
    return 0 if all(passed) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
