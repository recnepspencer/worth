// The admission gate of `worth-http` and the drain and shutdown it drives:
// requests, live streams and upload staging leases are admitted only while
// the gate is Open; a drain flips it to Draining, sweeps every parked
// upload and ends every stream; shutdown closes it once nothing is held.
//
// Assumptions & Code-Path Map
//
// System guarantee: nothing is admitted after a drain begins, a parked
// upload never survives the drain's sweep, every home staging lease is
// held by exactly one upload the server still tracks (busy or parked), a
// drain returns only with no stream and no parked lease left, and the gate
// closes only when it holds nothing (`safety`). Each holder releases
// without admission, so drain and shutdown never wait on the gate.
//
// Assumptions:
//   A1 Admission succeeds only on an Open gate:
//      `HttpAdmissionGate::admit` (crates/worth-http/src/admission.rs),
//      mutant `AdmitsWhileDraining`.
//   A2 An upload is parked only while the gate is Open, checked under the
//      table lock that the sweep also takes; otherwise it is aborted:
//      `UploadTable::park` (crates/worth-http/src/blobs/upload.rs), mutant
//      `ParksAfterDrain`.
//   A3 The drain sweeps every parked upload, aborting its staging lease:
//      `UploadTable::abort_all` from `HttpServerHandle::drain`
//      (crates/worth-http/src/server/mod.rs), mutant `DrainKeepsParked`.
//   A4 The gate closes only when idle: `HttpAdmissionGate::close`, mutant
//      `ClosesWithHolders`.
//   A5 Environment: clients begin, resume, commit and abort uploads, open
//      and hang up streams, and send requests in any order; a draining
//      stream ends (`pump` in crates/worth-http/src/live.rs) at any later
//      step; at most three holders of each kind are explored.
//   Ghost state: `admittedAfterDrain`, `refusedWhileDraining`,
//   `abortedAtPark` and `abortedParked` record history only so the
//   invariants and witnesses can name it.
//   Reachability: `witnessCleanShutdown` (a drain that swept a parked
//   upload and refused a request, then a close) and `witnessAbortAtPark`
//   (an upload busy across the drain is aborted when it would park) are
//   witnessed by `run_quint.py witness`.
//
// Modeled Rust paths:
//   crates/worth-http/src/admission.rs: HttpAdmissionGate::{admit, drain,
//     close}, AdmissionPermit's Drop
//   crates/worth-http/src/blobs/upload.rs: UploadTable::{park, take,
//     abort_all}, Staged's Drop and commit
//   crates/worth-http/src/server/mod.rs: HttpServerHandle::{drain, shutdown}
//   crates/worth-http/src/router/dispatch.rs and router/uploads.rs: the
//     request and lease admissions of each route
//   crates/worth-http/src/live.rs: pump's drained branch
//
// Unmodeled Rust paths: HTTP/2 connection lifetimes, GOAWAY and
//   `HttpServerHandle::abort`; request bodies and handler work in flight
//   (a request is one admitted unit); download bodies, which hold their
//   request permit while streaming; TLS; webhook and action durability.
//
// Conformance: crates/worth-http/tests/suite/admission_trace.rs drives a
// live server over HTTP/2 through uploads, a stream, a drain, a refused
// request and a shutdown, observing the gate snapshot and the home's
// staging-lease census after each, and requires its ITF trace to equal
// conformance/http_admission.itf.json; `run_quint.py trace` replays that
// file through `HttpAdmissionTrace`, where each observed HTTP exchange is
// one composite transition built from the same pure steps.
module HttpAdmissionShutdown {
  const ADMIT_ONLY_OPEN: bool
  const PARK_CHECKS_PHASE: bool
  const DRAIN_SWEEPS_PARKED: bool
  const CLOSE_NEEDS_IDLE: bool

  pure val CAP = 3

  type S = {
    phase: str, requests: int, streams: int, busy: int, parked: int, staged: int,
    swept: bool, drained: bool,
    admittedAfterDrain: bool, refusedWhileDraining: bool, abortedAtPark: bool, abortedParked: int,
  }

  pure val opened: S = {
    phase: "Open", requests: 0, streams: 0, busy: 0, parked: 0, staged: 0,
    swept: false, drained: false,
    admittedAfterDrain: false, refusedWhileDraining: false, abortedAtPark: false, abortedParked: 0,
  }

  pure def idle(s: S): bool = s.requests == 0 and s.streams == 0 and s.busy == 0 and s.parked == 0

  // HttpAdmissionGate::admit.
  pure def admits(s: S): bool = s.phase == "Open" or (not(ADMIT_ONLY_OPEN) and s.phase == "Draining")
  pure def admitted(s: S): S = s.with("admittedAfterDrain", s.admittedAfterDrain or s.phase != "Open")
  pure def refused(s: S): S = s.with("refusedWhileDraining", s.refusedWhileDraining or s.phase == "Draining")

  pure def request(s: S): S = admitted(s).with("requests", s.requests + 1)
  pure def finish(s: S): S = s.with("requests", s.requests - 1)
  pure def openStream(s: S): S = admitted(s).with("streams", s.streams + 1)
  pure def endStream(s: S): S = s.with("streams", s.streams - 1)
  /// A begun upload holds a lease permit and a home staging lease.
  pure def beginUpload(s: S): S = admitted(s).with("busy", s.busy + 1).with("staged", s.staged + 1)
  /// UploadTable::park: parked while Open, otherwise aborted.
  pure def park(s: S): S =
    if (s.phase == "Open" or not(PARK_CHECKS_PHASE))
      s.with("busy", s.busy - 1).with("parked", s.parked + 1)
    else
      s.with("busy", s.busy - 1).with("staged", s.staged - 1).with("abortedAtPark", true)
  /// UploadTable::take: a resumed upload is busy again.
  pure def take(s: S): S = s.with("parked", s.parked - 1).with("busy", s.busy + 1)
  /// A busy upload commits or aborts: both release its lease.
  pure def settle(s: S): S = s.with("busy", s.busy - 1).with("staged", s.staged - 1)
  pure def flip(s: S): S = if (s.phase == "Open") s.with("phase", "Draining") else s
  /// UploadTable::abort_all, after the flip.
  pure def sweep(s: S): S =
    if (DRAIN_SWEEPS_PARKED)
      s.with("parked", 0).with("staged", s.staged - s.parked)
        .with("abortedParked", s.abortedParked + s.parked).with("swept", true)
    else s.with("swept", true)
  pure def close(s: S): S =
    if (s.phase == "Draining" and (idle(s) or not(CLOSE_NEEDS_IDLE))) s.with("phase", "Closed") else s

  // One HTTP exchange: admitted, `op` runs, the request ends; or refused.
  pure def exchange(s: S, event: str): S =
    if (not(admits(s))) refused(s)
    else if (event == "begin") finish(park(beginUpload(request(s))))
    else if (event == "stream") finish(openStream(request(s)))
    else if (event == "append") finish(park(take(request(s))))
    else if (event == "commit") finish(settle(take(request(s))))
    else finish(request(s))

  /// HttpServerHandle::drain: flip, sweep, then every stream ends.
  pure def drain(s: S): S =
    val swept = sweep(flip(s))
    swept.with("streams", 0).with("drained", true)

  /// One observed event of the conformance trace.
  pure def apply(s: S, event: str): S =
    if (event == "drain") drain(s)
    else if (event == "close") close(s)
    else exchange(s, event)

  var s: S

  action init = s' = opened

  action step = any {
    all { s.requests < CAP, if (admits(s)) s' = request(s) else s' = refused(s) },
    all { s.requests > 0, s' = finish(s) },
    all { s.streams < CAP, if (admits(s)) s' = openStream(s) else s' = refused(s) },
    all { s.streams > 0, s' = endStream(s) },
    all { s.busy + s.parked < CAP, admits(s), s' = beginUpload(s) },
    all { s.busy > 0, s' = park(s) },
    all { s.parked > 0, admits(s), s' = take(s) },
    all { s.busy > 0, s' = settle(s) },
    all { s.phase == "Open", s' = flip(s) },
    all { s.phase == "Draining", not(s.swept), s' = sweep(s) },
    all { s.swept, s.streams == 0, not(s.drained), s' = s.with("drained", true) },
    all { s.phase == "Draining", close(s).phase == "Closed", s' = close(s) },
    all { s.phase == "Closed", s' = s },
  }

  /// Nothing is admitted once the gate leaves Open.
  val noAdmissionAfterDrain = not(s.admittedAfterDrain)
  /// No parked upload outlives the drain's sweep.
  val sweptStaysEmpty = s.swept implies s.parked == 0
  /// Every home staging lease is an upload the server still tracks.
  val leasesConserved = s.staged == s.busy + s.parked and s.busy >= 0 and s.parked >= 0
  /// A returned drain left no stream and no parked lease.
  val drainReleased = s.drained implies (s.streams == 0 and s.parked == 0)
  /// The gate closes only when it holds nothing.
  val closedIsIdle = s.phase == "Closed" implies idle(s)
  val safety = noAdmissionAfterDrain and sweptStaysEmpty and leasesConserved and drainReleased
    and closedIsIdle

  /// Witness: closed after a drain that swept a parked upload and refused
  /// a request.
  val witnessCleanShutdown = s.phase == "Closed" and s.abortedParked > 0 and s.refusedWhileDraining
  /// Witness: an upload busy across the flip is aborted where it would park.
  val witnessAbortAtPark = s.abortedAtPark and s.phase == "Draining"
}

module Production {
  import HttpAdmissionShutdown(ADMIT_ONLY_OPEN = true, PARK_CHECKS_PHASE = true,
    DRAIN_SWEEPS_PARKED = true, CLOSE_NEEDS_IDLE = true).*
}

module AdmitsWhileDraining {
  import HttpAdmissionShutdown(ADMIT_ONLY_OPEN = false, PARK_CHECKS_PHASE = true,
    DRAIN_SWEEPS_PARKED = true, CLOSE_NEEDS_IDLE = true).*
}

module ParksAfterDrain {
  import HttpAdmissionShutdown(ADMIT_ONLY_OPEN = true, PARK_CHECKS_PHASE = false,
    DRAIN_SWEEPS_PARKED = true, CLOSE_NEEDS_IDLE = true).*
}

module DrainKeepsParked {
  import HttpAdmissionShutdown(ADMIT_ONLY_OPEN = true, PARK_CHECKS_PHASE = true,
    DRAIN_SWEEPS_PARKED = false, CLOSE_NEEDS_IDLE = true).*
}

module ClosesWithHolders {
  import HttpAdmissionShutdown(ADMIT_ONLY_OPEN = true, PARK_CHECKS_PHASE = true,
    DRAIN_SWEEPS_PARKED = true, CLOSE_NEEDS_IDLE = false).*
}

module HttpAdmissionTrace {
  import HttpAdmissionShutdown(ADMIT_ONLY_OPEN = true, PARK_CHECKS_PHASE = true,
    DRAIN_SWEEPS_PARKED = true, CLOSE_NEEDS_IDLE = true) as Model
  /// What production shows after each event: the gate snapshot (leases
  /// count busy and parked uploads) and the home's staging leases.
  type State = { event: str, phase: str, requests: int, streams: int, leases: int, staged: int }
  var trace: Model::S
  action start = trace' = Model::opened
  action init = start
  action step = trace' = trace
  action replay(o: State): bool = trace' = Model::apply(trace, o.event)
  def matches(o: State): bool = and {
    trace.phase == o.phase, trace.requests == o.requests, trace.streams == o.streams,
    trace.busy + trace.parked == o.leases, trace.staged == o.staged,
    trace.staged == trace.busy + trace.parked, not(trace.admittedAfterDrain),
    trace.swept implies trace.parked == 0,
  }
}
