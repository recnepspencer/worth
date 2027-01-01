// Assumptions & Code-Path Map
// Recovery.Safe covers recovery at each external attempt boundary. The
// environment chooses the crash point and message order. Ghost "cut" records
// the last crash point. "old" denotes a pre-crash or superseded delivery.
// Draft::request_answer (crates/worth-query-host/src/write/answer.rs) refuses an
// unborn subject. Inner::issue (crates/worth-jobs/src/host.rs) and effect_fence
// (crates/worth-query-host/src/write/answer/evidence.rs) require a standing ask.
// JobHost::verify (crates/worth-jobs/src/host.rs) fences recovery epochs.
// JobHost::complete_with (crates/worth-jobs/src/family_custody.rs) publishes parts
// with their owner. Admission uses the increasing ExternalCursor in
// crates/worth-jobs/src/admission.rs. Gaps advance the cursor, late arrivals lose.
// RecoveryTrace replays job_recovery.itf.json from crates/worth-jobs/tests/suite/output_families/recovery.rs::recovery_and_ordered_delivery_match_the_protocol.
// Mutants DuplicateSequence, ZombieLease, UndoneDispatch, LateAnswer and
// UnbornAsk remove the respective guards. Unmodeled here are wall time,
// transport and physical reclamation. The other modules cover lease timing.
// BoundAnswers projects the interval from issue through publication. An edit
// is a commit since the ask that crossed something the question read, which
// effect_fence and Draft::open_question
// (crates/worth-query-host/src/write/answer.rs) find by walking the answer
// line (crates/worth-relational/src/readings/answer_line.rs), and undo
// takes the newest such commit off that line again. Evict forgets the
// walk's remembered prefix, which no verdict may notice. Resolve changes
// the privately spliced candidate, judged by EffectFence::check
// (crates/worth-relational/src/readings/effect_line.rs) through
// ReadView::holds_onward. Authority abstracts both audiences and the named
// delegation. Issuing rows are numbered in
// lieu of the digest in crates/worth-jobs/src/record/status.rs. Hidden
// observations model denied status and watch in crates/worth-jobs/src/host.rs.
// crates/worth-jobs/tests/suite/answers.rs::a_foreign_job_and_progress_are_as_quiet_as_absence
// compares progress and wake counts under the managed budget.
// crates/worth-jobs/tests/suite/formal_vectors.rs::answer_fences_match_at_completion_and_on_the_merge_result
// compares fresh re-asks, published rows and disposition with the Lean vector.
// Direct leases bind origin (0 MAIN, 1 feature). Inner::gate and land in
// crates/worth-jobs/src/admit.rs select the signed branch (RedirectLease,
// witnessFeature). Access and rewind are outside this model. JobHost::upload
// in crates/worth-jobs/src/blobs.rs registers one representative unused ticket by generation.
// JobRun::release_uploads in crates/worth-jobs/src/record/uploads.rs and Inner::settle_in in
// crates/worth-jobs/src/host.rs release it on fencing or termination (KeepOrphan, witnessCleanup).
// Contents, budgets and physical GC timing are outside the model. The Rust
// replay observes release by reclaiming the one unreferenced chunk.
// RenewChangesGeneration and NoCancelFence exercise heartbeat and cancellation
// (witnessCancelled). Branch, cancellation and renewal violations are ghosts.
// Staging models forbid_direct_writes on MAIN throughout. Inner::quarantine
// and Inner::stage in crates/worth-jobs/src/job_quarantine.rs write the intake, then record
// through governance. DirectStage misroutes that write (witnessProtected).
// System guarantee (Safe, the conjunction below): over any
// interleaving of enqueue, claim, lease expiry and reclaim, late zombie
// completions, mid-flight deactivation, crash, backup and restore, an
// environment fork and webhook delivery around undo, a job lands at most
// one authorized result, no stale, foreign or pre-restore worker writes,
// and no revoked authority lands on MAIN.
// - AtMostOneAdmittedResultPerJob: a job's result lands at most once.
// - StaleGenerationNeverAdmits: no completion carrying a claim generation
//   older than the ledger's lands.
// - RevokedDelegationNeverLandsOnMain: no result lands while the job's
//   authority (its agent, the grant delegated to it, the grantor) does not
//   stand on the home clock.
// - ForkNeverMutatesProdOrDispatches: an environment fork sends nothing,
//   and no lease issued by one home lands in another.
// - RestoreFencesPreRestoreWorkers: no lease issued before a restore lands
//   after it.
// - WebhookDedupMonotonicAcrossUndo: an undo on MAIN never forgets an
//   inbox entry or its subject's sequence cursor, so no webhook is
//   admitted twice, every one MAIN holds was admitted from the inbox, and
//   none lands at or below a sequence already admitted.
// One job; a lease is the home, recovery epoch, claim generation and
// expiry it binds (its signature, job and agent are checked first and
// refused alike: crates/worth-jobs/tests/suite/epochs.rs). Time moves in
// ticks; a lease lives `LEASE` ticks and the trace's tick is 30 seconds.
//
// Heartbeats replace the signed deadline of the same live generation.
// Cancellation immediately closes publication, including before the
// worker acknowledges. NoCancelFence drops that check. witnessCancelled
// exercises delivery. JobHost::{heartbeat,cancel,acknowledge_cancel} in
// crates/worth-jobs/src/control.rs and JobRun in crates/worth-jobs/src/record/control.rs.
// This abstracts progress to one report and overapproximates runtime by
// allowing any number of renewals. FencedAdmission.lean checks the cap.
// Blob contents and custody are checked by
// crates/worth-jobs/tests/suite/worker_control.rs::remote_parts_spend_only_their_attempts_ticket_and_survive_reopen.
// Assumptions, each after the mutant that drops it:
// - NoGenerationFence: an admission requires the lease's generation to be
//   the job's live, unfenced attempt and the ledger's current claim.
//   `JobRun::require_live` in crates/worth-jobs/src/record.rs, and
//   `Inner::gate` in crates/worth-jobs/src/admit.rs
// - NoDelegationCheck: an admission requires the job's authority to stand
//   at the home clock, and ends the job refused when it does not.
//   `opened` and `Inner::admitted` in crates/worth-jobs/src/admit.rs;
//   `Draft::require` (Precondition::GrantStands) in
//   crates/worth-query-host/src/write/standing.rs and
//   `Tx::require_grant_stands` in
//   crates/worth-relational/src/commit/tx_standing.rs, which decide it by
//   `Authorizer::grant_stands_until` (with `Authorizer::delegated_rights`
//   and `Authorizer::parent_link`) in
//   crates/worth-authz/src/rebac/delegation.rs
// - NoEpochCheck: a lease verifies only at the home's present recovery
//   epoch. `JobLeaseToken::verify` in crates/worth-jobs/src/lease.rs
// - RewindableDedupe: the inbox entry (`WebhookInbox`) and the subject's
//   cursor (`ExternalCursor`) are home records, which no undo rewinds:
//   crates/worth-jobs/src/inbox.rs (`WebhookInbox`, `ExternalCursor`).
//   Stage 1 appends an entry once per event id and answers a duplicate
//   from it (`Mount::append` in crates/worth-jobs/src/ingress.rs); stage 2
//   admits an accepted entry once, superseding it when its sequence is not
//   above the cursor, in the one commit that lands its rows
//   (`Mount::admit` and `Mount::land` in crates/worth-jobs/src/admission.rs).
// Environment: the effect ledger may claim the job's dispatch again at any
// time it holds the claim unsettled (`reclaim`: a retired in-flight claim,
// a crash); a status question past the lease's expiry fences the attempt
// before the ledger sends again (`JobRun::probe`). The job's record is a
// home record: no undo rewinds it, and the admission reads and ends it in
// its own commit, so a fence or reissue racing an admission moves what the
// admission read. The model checks an admission's expiry, record, claim
// and authority atomically with it, as the admission commit decides each
// until it seals: its lease unexpired (`Draft::require` with Precondition::Before in
// crates/worth-query-host/src/home/preconditions.rs;
// crates/worth-jobs/tests/suite/epochs.rs,
// a_lease_expiring_before_its_admission_seals_lands_nothing and
// a_fence_landing_while_an_admission_is_drafted_refuses_that_admission),
// the job's record re-read, so a racing landing of the same result is
// answered landed and any other refused
// (crates/worth-jobs/tests/suite/lifecycle.rs), its dispatch unsettled
// (`Draft::require_current_effect` in
// crates/worth-query-host/src/write/standing.rs;
// crates/worth-jobs/tests/suite/epochs.rs,
// a_dispatch_settled_while_its_admission_is_drafted_lands_nothing), and a
// named delegation standing through tracked authority reads and its
// window (`Draft::require` with Precondition::GrantStands;
// crates/worth-jobs/tests/suite/authority.rs, the
// ..._while_its_admission_is_drafted_lands_nothing tests).
// Every reopen and every restore begins a later recovery epoch
// (`Store::epoch`); the model lets a restore keep the home id, so the epoch
// alone must fence it, though production also gives a restored child a
// distinct id. A fork's id differs from its parent's and its effect
// posture starts inert (`Home::environment_fork`). Webhooks share one
// subject whose sequence is the webhook's number; a sender may repeat any
// delivery at any time, and the home's worker admits an accepted entry
// whenever it runs.
//
// Modeled Rust paths:
// - crates/worth-jobs/src/dispatch.rs: JobHost::dispatch;
// - crates/worth-jobs/src/serve.rs: dispatch, reconcile;
// - crates/worth-jobs/src/record.rs: JobRun::issue, probe, require_live,
//   replays, complete, refuse;
// - crates/worth-jobs/src/admit.rs: JobHost::complete, opened,
//   Inner::gate, Inner::admitted;
// - crates/worth-jobs/src/lease.rs: JobLeaseToken::verify, LeaseTerms::sign;
// - crates/worth-jobs/src/ingress.rs: WebhookMount::receive, Mount::append;
// - crates/worth-jobs/src/admission.rs: Mount::admit, Mount::land.
// crates/worth-jobs/tests/suite/admission_trace.rs records
// external_admission.itf.json from a real home and jobs host, and a
// shop's webhook inbox; ExternalAdmissionTrace replays it.
//
// Unmodeled Rust paths, each with the suite that tests it:
// - signatures, tampered and foreign leases:
//   crates/worth-jobs/tests/suite/epochs.rs;
// - the HTTP completion route: crates/worth-jobs/tests/suite/http.rs;
// - the compile-time seals: crates/worth-jobs/tests/suite/sealed_surface.rs;
// - webhook signatures, rotation, the replay window and the body limit:
//   crates/worth-jobs/tests/suite/webhook_ingress.rs; admissions racing
//   their commit: crates/worth-jobs/tests/suite/webhook_races.rs;
// - randomized delays, expiries, zombies, deactivations, crashes and forks
//   against an independent oracle: courts/dst-court (job_admission_dst);
//   randomized duplicates, reorderings, tampering, replays, rotations,
//   undos and sender retries: courts/dst-court (webhook_inbox_dst);
// - staged job recovery across attempts: a crash between an attempt's
//   fork and its record bumps the epoch, so the next attempt has a new
//   generation and a new intake name; the older attempt's orphan is
//   retired before the newer one forks, and every unrecorded intake once
//   the ledger closes the attempt or ends the job, which also seals the
//   recorded one again. StagedAdmission models one attempt per request:
//   crates/worth-jobs/tests/suite/staging_recovery.rs.
//
// Rust witnesses:
//   crates/worth-jobs/tests/suite/epochs.rs::a_lease_not_signed_by_this_host_is_refused_alike
//   crates/worth-jobs/tests/suite/epochs.rs::a_lease_expiring_before_its_admission_seals_lands_nothing
//   crates/worth-jobs/tests/suite/epochs.rs::a_fence_landing_while_an_admission_is_drafted_refuses_that_admission
//   crates/worth-jobs/tests/suite/epochs.rs::a_dispatch_settled_while_its_admission_is_drafted_lands_nothing
//   crates/worth-jobs/tests/suite/worker_control.rs::remote_parts_spend_only_their_attempts_ticket_and_survive_reopen
//   crates/worth-jobs/tests/suite/lifecycle.rs::the_same_result_landing_while_its_admission_is_drafted_is_answered_landed
//   crates/worth-jobs/tests/suite/lifecycle.rs::another_result_landing_while_an_admission_is_drafted_ends_that_admission
//   crates/worth-jobs/tests/suite/authority.rs::revoking_the_delegation_while_its_admission_is_drafted_lands_nothing
//   crates/worth-jobs/tests/suite/authority.rs::deactivating_the_grantor_while_its_admission_is_drafted_lands_nothing
//   crates/worth-jobs/tests/suite/authority.rs::a_delegation_lapsing_while_its_admission_is_drafted_lands_nothing
//   crates/worth-jobs/tests/suite/admission_trace.rs::a_real_jobs_host_follows_the_external_admission_model
//   crates/worth-jobs/tests/suite/http.rs::a_remote_completion_lands_once_and_each_refusal_answers_its_status
//   crates/worth-jobs/tests/suite/sealed_surface.rs::leases_and_admissions_offer_no_way_around_their_seals
//   crates/worth-jobs/tests/suite/webhook_ingress.rs::a_one_bit_tamper_of_the_signature_body_or_headers_appends_nothing
//   crates/worth-jobs/tests/suite/webhook_ingress.rs::a_secret_rotated_mid_stream_drops_no_delivery
//   crates/worth-jobs/tests/suite/webhook_ingress.rs::a_send_time_beyond_the_replay_window_either_way_is_refused
//   crates/worth-jobs/tests/suite/webhook_races.rs::a_higher_sequence_landing_mid_admission_supersedes_the_lower_one
//   crates/worth-jobs/tests/suite/webhook_races.rs::the_same_delivery_replayed_and_admitted_mid_admission_lands_once
//   crates/worth-jobs/tests/suite/staging_recovery.rs::a_crash_anywhere_in_a_staged_completion_leaves_one_intake_and_one_result
//   crates/worth-jobs/tests/suite/staging_recovery.rs::a_crashed_last_attempts_orphan_is_retired_as_the_job_dead_letters
//   crates/worth-jobs/tests/suite/staging_jobs.rs::a_staged_result_lands_on_its_own_intake_and_main_stays_untouched
//   crates/worth-jobs/tests/suite/staging_jobs.rs::a_rejected_intake_is_deleted_and_main_never_sees_it
//   crates/worth-jobs/tests/suite/staging_races.rs::two_results_racing_for_one_attempt_land_one_and_retire_the_other
//   crates/worth-jobs/tests/suite/staging_webhooks.rs::a_crash_anywhere_in_a_staged_admission_leaves_one_intake_and_one_payment
module ExternalAdmission {
  // "none", or the one production rule this instance breaks.
  const defect: str
  const MAX_ATTEMPTS: int
  const LEASE: int
  const SLOTS: Set[int]
  const WEBHOOKS: Set[int]

  pure val PROD: int = 1
  pure val FORK: int = 2

  type Lease = { origin: int, home: int, epoch: int, gen: int, expires: int }
  // `state` is "pending", "running", "completed", "refused" or "dead".
  type Job = { origin: int, ticket: int, state: str, attempt: int, fenced: int, expires: int, progress: int }
  // The ledger's claim of the job's dispatch: its generation, whether it
  // is due to be sent, and whether it is settled.
  type Claim = { gen: int, due: bool, settled: bool }
  type St = {
    target_branch: int, renewedWrong: bool, cancelledLanded: bool,
    clock: int, epoch: int, stands: bool, job: Job, claim: Claim,
    // The leases workers hold, by slot in issue order; `issued` slots used.
    leases: int -> Lease, issued: int,
    // MAIN's results of the job, and the archive's point, once cut.
    landed: int, cut: bool, pointJob: Job, pointClaim: Claim, pointLanded: int,
    // The epoch the last restore began, 0 for none.
    restoredAt: int,
    // The fork, once made: its effect posture admits nothing.
    forked: bool, forkJob: Job, forkSent: int,
    // The webhook inbox, a home record per webhook ("absent", "accepted",
    // "admitted" or "superseded"), the subject's sequence cursor, the
    // webhooks MAIN holds, and how often each landed.
    inbox: int -> str, cursor: int, onMain: Set[int], admitted: int -> int,
    // The last call and what it answered.
    op: str, slot: int, outcome: str,
    // Ghost: a stale, revoked, pre-restore or foreign admission landed;
    // the highest webhook sequence ever admitted, and whether a webhook at
    // or below it landed after.
    staleLanded: bool, revokedLanded: bool, preRestoreLanded: bool, foreignLanded: bool,
    highest: int, staleWebhookLanded: bool,
  }

  pure val none: Lease = { origin: 0, home: 0, epoch: 0, gen: 0, expires: 0 }
  pure val enqueued: Job = { origin: 0, ticket: 0, state: "pending", attempt: 0, fenced: 0, expires: 0, progress: 0 }
  pure val fresh: Claim = { gen: 0, due: true, settled: false }
  pure val opened: St = {
    target_branch: 2, renewedWrong: false, cancelledLanded: false,
    clock: 0, epoch: 1, stands: true, job: enqueued, claim: fresh,
    leases: SLOTS.mapBy(_ => none), issued: 0,
    landed: 0, cut: false, pointJob: enqueued, pointClaim: fresh, pointLanded: 0,
    restoredAt: 0,
    forked: false, forkJob: enqueued, forkSent: 0,
    inbox: WEBHOOKS.mapBy(_ => "absent"), cursor: 0, onMain: Set(), admitted: WEBHOOKS.mapBy(_ => 0),
    op: "enqueue", slot: 0, outcome: "ok",
    staleLanded: false, revokedLanded: false, preRestoreLanded: false, foreignLanded: false,
    highest: 0, staleWebhookLanded: false,
  }

  pure def ended(j: Job): bool = Set("completed", "refused", "dead", "cancelled").contains(j.state)
  pure def call(w: St, op: str, slot: int, outcome: str): St = { ...w, op: op, slot: slot, outcome: outcome }

  // A claimed dispatch: `JobRun::issue` commits the attempt, then its lease
  // is signed and handed to a worker. Past the last attempt the job is
  // dead and the claim fails.
  pure def release(j: Job): Job = if (defect == "orphan") j else { ...j, ticket: 0 }
  pure def dispatched(w: St): St = {
    val gen = w.claim.gen + 1
    if (w.job.state == "cancelling" and (w.clock >= w.job.expires or w.claim.due)) call({ ...w, job: { ...w.job, state: "cancelled" }, claim: { ...w.claim, due: false, settled: true } }, "probe", 0, "confirmed")
    else if (ended(w.job)) call({ ...w, claim: { ...w.claim, due: false, settled: true } }, "dispatch", 0, "ended")
    else if (gen > MAX_ATTEMPTS)
      call({ ...w, job: { ...release(w.job), state: "dead" }, claim: { gen: gen, due: false, settled: true } }, "dispatch", 0, "dead")
    else {
      val lease = { origin: w.job.origin, home: PROD, epoch: w.epoch, gen: gen, expires: w.clock + LEASE }
      val slot = w.issued + 1
      call({ ...w,
        job: { ...release(w.job), state: "running", attempt: gen, expires: lease.expires, progress: 0 },
        claim: { gen: gen, due: false, settled: false },
        leases: if (SLOTS.contains(slot)) w.leases.set(slot, lease) else w.leases,
        issued: if (SLOTS.contains(slot)) slot else w.issued,
      }, "dispatch", slot, "ok")
    }
  }
  // The ledger claims the dispatch again while it is unsettled.
  pure def reclaimed(w: St): St = call({ ...w, claim: { ...w.claim, due: true } }, "reclaim", 0, "ok")
  // A status question: an ended job settles its claim; an attempt past
  // its expiry is fenced, and only then is the job due again.
  pure def probed(w: St): St =
    if (w.job.state == "cancelling" and (w.clock >= w.job.expires or w.claim.due)) call({ ...w, job: { ...w.job, state: "cancelled" }, claim: { ...w.claim, due: false, settled: true } }, "probe", 0, "confirmed")
    else if (ended(w.job)) call({ ...w, claim: { ...w.claim, due: false, settled: true } }, "probe", 0, "confirmed")
    else if (w.job.state == "running" and w.clock >= w.job.expires and w.job.fenced < w.job.attempt)
      call({ ...w, job: { ...release(w.job), fenced: w.job.attempt }, claim: { ...w.claim, due: true } }, "probe", 0, "fenced")
    else call(w, "probe", 0, "uncertain")
  pure def advanced(w: St): St = call({ ...w, clock: w.clock + 1 }, "advance", 0, "ok")
  pure def deactivated(w: St): St = call({ ...w, stands: false }, "deactivate", 0, "ok")
  pure def crashed(w: St): St = call({ ...w, epoch: w.epoch + 1 }, "crash", 0, "ok")
  pure def cutAt(w: St): St =
    call({ ...w, cut: true, pointJob: w.job, pointClaim: w.claim, pointLanded: w.landed }, "cut", 0, "ok")
  // The home becomes its archive's point, at a later epoch.
  pure def restored(w: St): St =
    call({ ...w, job: w.pointJob, claim: w.pointClaim, landed: w.pointLanded,
      epoch: w.epoch + 1, restoredAt: w.epoch + 1 }, "restore", 0, "ok")
  pure def forkedFrom(w: St): St = call({ ...w, forked: true, forkJob: w.job }, "fork", 0, "ok")
  // The fork's worker: its posture is inert, so nothing is ever claimed.
  pure def forkDriven(w: St): St = call(w, "forkDrive", 0, "inert")

  // `complete`, in the order a worker is told why it was refused.
  pure def admission(w: St, l: Lease, home: int, epoch: int, j: Job, c: Claim): str =
    if (l.home != home or (defect != "no-epoch" and l.epoch != epoch)) "lease-refused"
    else if (w.clock >= l.expires) "expired"
    else if (ended(j) or (defect != "no-cancel" and j.state == "cancelling")) "ended"
    else if (defect != "no-generation" and or {
      not(Set("running","cancelling").contains(j.state)), j.attempt != l.gen, j.fenced >= l.gen, j.expires != l.expires,
      c.gen != l.gen, c.settled,
    }) "stale"
    else if (defect != "no-delegation" and not(w.stands)) "refused"
    else "ok"
  pure def cancelJob(w: St): St = {
    val newState = if (w.job.state == "pending" or w.clock >= w.job.expires or w.job.fenced >= w.job.attempt)
      "cancelled" else "cancelling"
    call({ ...w, job: { ...release(w.job), state: newState } }, "cancel", 0, "ok")
  }
  pure def heartbeat(w: St, slot: int, ack: bool): St = {
    val l = w.leases.get(slot)
    val live = { ...w.job, state: "running" }
    val answer = admission(w,l,PROD,w.epoch,live,w.claim)
    if (answer != "ok" or ended(w.job)) call(w,"heartbeat",slot,"denied")
    else if (w.job.state == "cancelling")
      if (ack) call({ ...w, job: { ...w.job, state: "cancelled" } }, "ack",slot,"ok")
      else call(w,"heartbeat",slot,"stop")
    else if (ack) call(w,"ack",slot,"denied")
    else {
      val end = w.clock + LEASE
      val renewed = { ...l, gen: if (defect == "renew-gen") l.gen + 1 else l.gen, expires: end }
      call({ ...w, renewedWrong: w.renewedWrong or renewed.gen != w.claim.gen,
        job: { ...w.job, expires: end, progress: 500 },
        leases: w.leases.set(slot,renewed) }, "heartbeat",slot,"ok")
    }
  }
  pure def uploaded(w: St, slot: int): St = {
    val l = w.leases.get(slot)
    if (admission(w,l,PROD,w.epoch,w.job,w.claim) == "ok" and w.job.ticket == 0)
      call({ ...w, job: { ...w.job, ticket: l.gen } }, "upload", slot, "ok")
    else call(w, "upload", slot, "denied")
  }
  pure def completed(w: St, slot: int): St = {
    val l = w.leases.get(slot)
    val answer = admission(w, l, PROD, w.epoch, w.job, w.claim)
    if (answer == "ok") call({ ...w,
      job: { ...release(w.job), state: "completed" }, landed: w.landed + 1,
      target_branch: if (defect == "redirect") 1 - l.origin else l.origin,
      cancelledLanded: w.cancelledLanded or w.job.state == "cancelling" or w.job.state == "cancelled",
      staleLanded: w.staleLanded or l.gen < w.claim.gen or w.job.state == "cancelling" or l.expires != w.job.expires,
      revokedLanded: w.revokedLanded or not(w.stands),
      preRestoreLanded: w.preRestoreLanded or (w.restoredAt > 0 and l.epoch < w.restoredAt),
      foreignLanded: w.foreignLanded or l.home != PROD,
    }, "complete", slot, "ok")
    else if (answer == "refused") call({ ...w, job: { ...release(w.job), state: "refused" } }, "complete", slot, "ended")
    else call(w, "complete", slot, answer)
  }
  // A production lease presented to the fork.
  pure def forkCompleted(w: St, slot: int): St = {
    val l = w.leases.get(slot)
    val answer = admission(w, l, FORK, w.epoch, w.forkJob, w.claim)
    call({ ...w, foreignLanded: w.foreignLanded or answer == "ok" }, "forkComplete", slot, answer)
  }
  // Stage 1: a verified delivery is appended once per event id; a
  // duplicate is answered from the entry.
  pure def delivered(w: St, h: int): St =
    if (w.inbox.get(h) != "absent") call(w, "webhook", h, "dedup")
    else call({ ...w, inbox: w.inbox.set(h, "accepted") }, "webhook", h, "ok")
  // Stage 2: an accepted entry is admitted once, in one commit with its
  // rows, or superseded when its sequence is not above the cursor; any
  // other entry answers where it stands.
  pure def admittedWebhook(w: St, h: int): St =
    if (w.inbox.get(h) != "accepted") call(w, "admitWebhook", h, w.inbox.get(h))
    else if (h <= w.cursor) call({ ...w, inbox: w.inbox.set(h, "superseded") }, "admitWebhook", h, "superseded")
    else call({ ...w,
      inbox: w.inbox.set(h, "admitted"), cursor: h, onMain: w.onMain.union(Set(h)),
      admitted: w.admitted.set(h, w.admitted.get(h) + 1),
      highest: if (h > w.highest) h else w.highest,
      staleWebhookLanded: w.staleWebhookLanded or h <= w.highest,
    }, "admitWebhook", h, "admitted")
  // An undo on MAIN takes back the webhooks' rows, never the inbox or the
  // cursor: they are home records.
  pure def undone(w: St): St =
    if (defect == "rewindable-dedupe")
      call({ ...w, onMain: Set(), cursor: 0,
        inbox: WEBHOOKS.mapBy(h => if (w.inbox.get(h) == "accepted") "accepted" else "absent") }, "undo", 0, "ok")
    else call({ ...w, onMain: Set() }, "undo", 0, "ok")

  pure def atMostOneAdmittedResultPerJob(w: St): bool = w.landed <= 1
  pure def staleGenerationNeverAdmits(w: St): bool = not(w.staleLanded)
  pure def revokedDelegationNeverLandsOnMain(w: St): bool = not(w.revokedLanded)
  pure def forkNeverMutatesProdOrDispatches(w: St): bool = w.forkSent == 0 and not(w.foreignLanded)
  pure def restoreFencesPreRestoreWorkers(w: St): bool = not(w.preRestoreLanded)
  pure def webhookDedupMonotonicAcrossUndo(w: St): bool = and {
    WEBHOOKS.forall(h => w.admitted.get(h) <= 1),
    w.onMain.forall(h => w.inbox.get(h) == "admitted"),
    not(w.staleWebhookLanded),
  }
  pure def isolated(w: St): bool = w.target_branch == 2 or w.target_branch == w.job.origin
  pure def clean(w: St): bool = w.job.ticket == 0 or and {
    w.job.state == "running", w.job.ticket == w.job.attempt, w.job.ticket > w.job.fenced,
  }
  pure def safe(w: St): bool = and {
    isolated(w), clean(w), not(w.cancelledLanded), not(w.renewedWrong),
    atMostOneAdmittedResultPerJob(w), staleGenerationNeverAdmits(w),
    revokedDelegationNeverLandsOnMain(w), forkNeverMutatesProdOrDispatches(w),
    restoreFencesPreRestoreWorkers(w), webhookDedupMonotonicAcrossUndo(w),
  }

  var s: St

  action init = {
    nondet origin = Set(0,1).oneOf()
    s' = { ...opened, job: { ...enqueued, origin: origin } }
  }
  action step = {
    nondet slot = SLOTS.oneOf()
    nondet h = WEBHOOKS.oneOf()
    any {
      all { s.claim.due, not(s.claim.settled), s' = dispatched(s) },
      all { s.job.state == "running", not(s.claim.settled), s' = reclaimed(s) },
      all { not(s.claim.settled), s' = probed(s) },
      all { not(ended(s.job)), s' = cancelJob(s) },
      all { slot <= s.issued, s' = heartbeat(s,slot,false) },
      all { slot <= s.issued, s.job.state == "cancelling", s' = heartbeat(s,slot,true) },
      s' = advanced(s),
      all { s.stands, s' = deactivated(s) },
      s' = crashed(s),
      s' = cutAt(s),
      all { s.cut, s' = restored(s) },
      all { not(s.forked), s' = forkedFrom(s) },
      all { s.forked, s' = forkDriven(s) },
      all { slot <= s.issued, s' = uploaded(s, slot) },
      all { slot <= s.issued, s' = completed(s, slot) },
      all { s.forked, slot <= s.issued, s' = forkCompleted(s, slot) },
      s' = delivered(s, h),
      all { s.inbox.get(h) == "accepted", s' = admittedWebhook(s, h) },
      s' = undone(s),
    }
  }

  val AtMostOneAdmittedResultPerJob = atMostOneAdmittedResultPerJob(s)
  val StaleGenerationNeverAdmits = staleGenerationNeverAdmits(s)
  val RevokedDelegationNeverLandsOnMain = revokedDelegationNeverLandsOnMain(s)
  val ForkNeverMutatesProdOrDispatches = forkNeverMutatesProdOrDispatches(s)
  val RestoreFencesPreRestoreWorkers = restoreFencesPreRestoreWorkers(s)
  val WebhookDedupMonotonicAcrossUndo = webhookDedupMonotonicAcrossUndo(s)
  val FeatureBranchLeaseNeverAdmitsToMain = isolated(s)
  val StagedBlobOrphanCleanup = clean(s)
  val RenewPreservesGenerationFence = not(s.renewedWrong)
  val CancelledJobNeverAdmits = not(s.cancelledLanded)
  val Safe = safe(s)
  val witnessFeature = s.job.origin == 1 and s.target_branch == 1 and s.landed == 1
  val witnessCleanup = s.job.ticket > 0 and s.job.state == "running"
  val witnessCancelled = s.op == "heartbeat" and s.outcome == "stop" and s.job.progress == 500

  // The ledger claims the job again while attempt 1 still holds an
  // unexpired lease; attempt 1 comes back and is refused as stale.
  val witnessReclaimAndRejectZombie = and {
    s.op == "complete", s.outcome == "stale",
    s.leases.get(s.slot).gen < s.job.attempt, s.clock < s.leases.get(s.slot).expires,
  }
  // The authority lapsed mid-flight: the live attempt's result is refused,
  // the job ends refused and MAIN holds nothing.
  val witnessRevokedDelegationQuarantined = and {
    s.op == "complete", s.outcome == "ended", s.job.state == "refused", s.landed == 0,
  }
  // After a restore, a worker leased before it presents an otherwise live
  // lease and is refused.
  val witnessRestoreFencesOldWorker = and {
    s.op == "complete", s.outcome == "lease-refused", s.restoredAt > 0,
    s.leases.get(s.slot).epoch < s.restoredAt, s.leases.get(s.slot).home == PROD,
    s.clock < s.leases.get(s.slot).expires,
  }
  // MAIN was undone past an admitted webhook; its sender retries and the
  // inbox answers the duplicate without landing it again.
  val witnessUndoThenRetryDeduplicated = and {
    s.op == "webhook", s.outcome == "dedup", s.inbox.get(s.slot) == "admitted",
    not(s.onMain.contains(s.slot)),
  }
  // A lower sequence admitted after a higher one is superseded.
  val witnessStaleWebhookSuperseded = and { s.op == "admitWebhook", s.outcome == "superseded" }
}

// Two attempts, a lease of two ticks, three lease slots and two webhooks.
module Admission {
  import ExternalAdmission(defect="none", MAX_ATTEMPTS=2, LEASE=2, SLOTS=1.to(3), WEBHOOKS=1.to(2)).*
}

module RedirectLease {
  import ExternalAdmission(defect="redirect", MAX_ATTEMPTS=2, LEASE=2, SLOTS=1.to(3), WEBHOOKS=1.to(2)).*
}
module KeepOrphan {
  import ExternalAdmission(defect="orphan", MAX_ATTEMPTS=2, LEASE=2, SLOTS=1.to(3), WEBHOOKS=1.to(2)).*
}
module RenewChangesGeneration {
  import ExternalAdmission(defect="renew-gen", MAX_ATTEMPTS=2, LEASE=2, SLOTS=1.to(3), WEBHOOKS=1.to(2)).*
}
module NoCancelFence {
  import ExternalAdmission(defect="no-cancel", MAX_ATTEMPTS=2, LEASE=2, SLOTS=1.to(3), WEBHOOKS=1.to(2)).*
}
module NoGenerationFence {
  import ExternalAdmission(defect="no-generation", MAX_ATTEMPTS=2, LEASE=2, SLOTS=1.to(3), WEBHOOKS=1.to(2)).*
}
module NoDelegationCheck {
  import ExternalAdmission(defect="no-delegation", MAX_ATTEMPTS=2, LEASE=2, SLOTS=1.to(3), WEBHOOKS=1.to(2)).*
}
module NoEpochCheck {
  import ExternalAdmission(defect="no-epoch", MAX_ATTEMPTS=2, LEASE=2, SLOTS=1.to(3), WEBHOOKS=1.to(2)).*
}
module RewindableDedupe {
  import ExternalAdmission(defect="rewindable-dedupe", MAX_ATTEMPTS=2, LEASE=2, SLOTS=1.to(3), WEBHOOKS=1.to(2)).*
}

// Staged admission (`AdmissionMode::StagingBranch`): a quarantined result
// or event lands on an intake branch of its own and reaches MAIN only by a
// governed merge. System guarantee (StagedSafe): over
// any interleaving of racing admissions of one job's results, forks and
// cap checks, the intake commit and the record commit, crashes between
// them, revocations, approvals, landings and rejections:
// - QuarantinedNeverTouchesMainWithoutQuorum: an intake reaches MAIN only
//   once its job's record names it and a principal other than the lander
//   approved it.
// - IntakeCapNeverExceeded: no more intakes stand open past their cap
//   check than the policy allows.
// - QuarantinedResultWrittenOnce: each intake holds at most one intake
//   commit, and each job's record names at most one intake.
// Assumptions, each after the mutant that drops it:
// - NoQuorum: `Intakes::land` refuses unless a distinct principal approved
//   the plan, and MAIN's protection decides the merge at its fence
//   (crates/worth-jobs/src/staging.rs).
// - NoRankCheck: an intake that finds as many intakes forked before it as
//   the policy allows retires itself; branch ids only grow
//   (`Intakes::intake` in crates/worth-jobs/src/staging.rs).
// - NoForkHeadFence: the intake commit runs only at the intake's fork head,
//   read before the intake is found unmoved, so a retry after a crash never
//   writes it again (`Intakes::at_fork_head`; `Session::act` with `Session::plan_reviewed`).
// - UnrecordedLand: `Intakes::land` refuses an intake its record does not
//   name.
// Environment: the intake commit and the record commit each decide the
// request's fences (lease, attempt, dispatch, delegation, the agent's
// intake grant) as they seal, which `revoke` withdraws at any time; a
// crash forgets every request in flight, never a branch, a commit or a
// record. Requests 2k-1 and 2k are two results of job k. A discard is
// conditional on the job's record not naming the intake, and a recorded
// job retires its other intakes.
// Modeled Rust paths: crates/worth-jobs/src/staging.rs (Intakes::intake,
// fork, discard, seal, sweep, at_fork_head), crates/worth-jobs/src/staging/land.rs
// (Intakes::preview_land, land, reject),
// crates/worth-jobs/src/job_quarantine.rs (Inner::quarantine, retire, stage,
// record), crates/worth-jobs/src/inbox_quarantine.rs (Mount::quarantine,
// stage, record). Tested in crates/worth-jobs/tests/suite/staging_jobs.rs,
// crates/worth-jobs/tests/suite/staging_races.rs,
// crates/worth-jobs/tests/suite/staging_recovery.rs (with a crash at every
// media sync) and crates/worth-jobs/tests/suite/staging_webhooks.rs;
// randomized in courts/dst-court (job_admission_dst and
// webhook_inbox_dst, staged).
module StagedAdmission {
  // "none", or the one production rule this instance breaks.
  const defect: str
  const REQUESTS: Set[int]
  const BRANCHES: Set[int]
  const MAX_OPEN: int

  pure def jobOf(r: int): int = (r + 1) / 2

  // `phase` is "idle", "checked", "forked", "ranked", "staged",
  // "recorded", "done", "full" or "lost".
  type St = {
    phase: int -> str, fenced: int -> bool, branchOf: int -> int,
    // Intakes: open, past their cap check, the request that forked each,
    // the next id, and each one's intake commits.
    open: Set[int], ranked: Set[int], ownerOf: int -> int, nextBranch: int, written: int -> int,
    // The intake each job's record names, 0 for none, how often one
    // was named, and its durable intake disposition ("none", "waiting",
    // "landed", or "rejected").
    record: int -> int, recordings: int -> int, disposition: int -> str,
    forbid_direct_writes: bool, mainWrites: int,
    approved: Set[int], merged: Set[int],
    op: str, slot: int, outcome: str,
    // Ghost: an intake reached MAIN unapproved or unrecorded; intakes
    // holding their commit when a crash cut their request.
    unquorate: bool, cutStaged: Set[int],
  }

  pure val opened: St = {
    phase: REQUESTS.mapBy(_ => "idle"), fenced: REQUESTS.mapBy(_ => true),
    branchOf: REQUESTS.mapBy(_ => 0),
    open: Set(), ranked: Set(), ownerOf: BRANCHES.mapBy(_ => 0), nextBranch: 0,
    written: BRANCHES.mapBy(_ => 0),
    record: REQUESTS.map(jobOf).mapBy(_ => 0), recordings: REQUESTS.map(jobOf).mapBy(_ => 0),
    disposition: REQUESTS.map(jobOf).mapBy(_ => "none"),
    forbid_direct_writes: true, mainWrites: 0,
    approved: Set(), merged: Set(),
    op: "open", slot: 0, outcome: "ok",
    unquorate: false, cutStaged: Set(),
  }

  pure def call(w: St, op: str, slot: int, outcome: str): St = { ...w, op: op, slot: slot, outcome: outcome }
  pure def moved(w: St, r: int, phase: str): St = { ...w, phase: w.phase.set(r, phase) }
  // The job of intake `b`'s record, as a discard reads it.
  pure def recorded(w: St, b: int): bool =
    w.ownerOf.get(b) != 0 and w.record.get(jobOf(w.ownerOf.get(b))) == b
  pure def discarded(w: St, b: int): St =
    if (recorded(w, b)) w else { ...w, open: w.open.exclude(Set(b)) }
  pure def admittedOpen(w: St): Set[int] = w.open.intersect(w.ranked)

  // The steward finds the request's intake by name, or checks the cap
  // before forking one.
  pure def checked(w: St, r: int): St =
    if (w.open.contains(w.branchOf.get(r))) call(moved(w, r, "forked"), "check", r, "found")
    else if (w.open.size() >= MAX_OPEN) call(moved(w, r, "full"), "check", r, "full")
    else call(moved(w, r, "checked"), "check", r, "ok")
  pure def forked(w: St, r: int): St = {
    val b = w.nextBranch + 1
    call({ ...moved(w, r, "forked"), open: w.open.union(Set(b)), ownerOf: w.ownerOf.set(b, r),
      nextBranch: b, branchOf: w.branchOf.set(r, b) }, "fork", r, "ok")
  }
  // Counts the intakes forked before it that stand open.
  pure def ranked(w: St, r: int): St = {
    val b = w.branchOf.get(r)
    if (not(w.open.contains(b))) call(moved(w, r, "lost"), "rank", r, "lost")
    else if (defect != "no-rank" and w.open.filter(x => x < b).size() >= MAX_OPEN)
      call(moved(discarded(w, b), r, "full"), "rank", r, "full")
    else call({ ...moved(w, r, "ranked"), ranked: w.ranked.union(Set(b)) }, "rank", r, "ok")
  }
  // The intake commit, only at the intake's fork head.
  pure def staged(w: St, r: int): St = {
    val b = w.branchOf.get(r)
    val k = jobOf(r)
    if (defect != "no-fork-head" and w.written.get(b) > 0) call(moved(w, r, "staged"), "stage", r, "found")
    else if (w.record.get(k) == b) call(moved(w, r, "staged"), "stage", r, "landed")
    else if (w.fenced.get(r) and w.record.get(k) == 0 and w.open.contains(b))
      call({ ...moved(w, r, "staged"),
        mainWrites: if (defect == "direct-stage") w.mainWrites + 1 else w.mainWrites,
        written: w.written.set(b, w.written.get(b) + 1) }, "stage", r, "ok")
    else call(moved(discarded(w, b), r, "lost"), "stage", r, "refused")
  }
  // The home record commit, independent of direct-write protection.
  pure def recordedBy(w: St, r: int): St = {
    val b = w.branchOf.get(r)
    val k = jobOf(r)
    if (w.record.get(k) == b) call(moved(w, r, "recorded"), "record", r, "landed")
    else if (w.fenced.get(r) and w.record.get(k) == 0 and w.open.contains(b))
      call({ ...moved(w, r, "recorded"), record: w.record.set(k, b),
        disposition: w.disposition.set(k, "waiting"),
        recordings: w.recordings.set(k, w.recordings.get(k) + 1) }, "record", r, "ok")
    else call(moved(discarded(w, b), r, "lost"), "record", r, "refused")
  }
  // A recorded job retires its other intakes.
  pure def swept(w: St, r: int): St = {
    val k = jobOf(r)
    val others = w.open.filter(b => w.ownerOf.get(b) != 0 and jobOf(w.ownerOf.get(b)) == k)
    call(moved(others.fold(w, (acc, b) => discarded(acc, b)), r, "done"), "settle", r, "ok")
  }
  pure def revoked(w: St, r: int): St = call({ ...w, fenced: w.fenced.set(r, false) }, "revoke", r, "ok")
  pure def crashed(w: St): St = {
    val inFlight = Set("checked", "forked", "ranked", "staged", "recorded")
    val cut = REQUESTS.filter(r => w.phase.get(r) == "staged" and w.written.get(w.branchOf.get(r)) > 0)
    call({ ...w,
      phase: REQUESTS.mapBy(r => if (inFlight.contains(w.phase.get(r))) "idle" else w.phase.get(r)),
      cutStaged: w.cutStaged.union(cut.map(r => w.branchOf.get(r))),
    }, "crash", 0, "ok")
  }
  pure def approvedBy(w: St, b: int): St = call({ ...w, approved: w.approved.union(Set(b)) }, "approve", b, "ok")
  pure def landed(w: St, b: int): St = {
    val named = recorded(w, b)
    val k = if (w.ownerOf.get(b) != 0) jobOf(w.ownerOf.get(b)) else 0
    if (defect != "unrecorded-land" and not(named)) call(w, "land", b, "unknown")
    else if (defect != "no-quorum" and not(w.approved.contains(b))) call(w, "land", b, "quorum")
    else {
      val nextDisp = if (defect != "stranded-settlement" and named) w.disposition.set(k, "landed") else w.disposition
      call({ ...w, mainWrites: w.mainWrites + 1, open: w.open.exclude(Set(b)), merged: w.merged.union(Set(b)),
        disposition: nextDisp, unquorate: w.unquorate or not(named and w.approved.contains(b)) }, "land", b, "ok")
    }
  }
  pure def rejected(w: St, b: int): St = {
    val named = recorded(w, b)
    val k = if (w.ownerOf.get(b) != 0) jobOf(w.ownerOf.get(b)) else 0
    val nextDisp = if (defect != "stranded-settlement" and named) w.disposition.set(k, "rejected") else w.disposition
    call({ ...w, open: w.open.exclude(Set(b)), disposition: nextDisp }, "reject", b, "ok")
  }

  pure def noStrandedDisposition(w: St): bool = REQUESTS.map(jobOf).forall(k => {
    val b = w.record.get(k)
    if (b == 0) w.disposition.get(k) == "none"
    else if (w.open.contains(b)) w.disposition.get(k) == "waiting"
    else if (w.merged.contains(b)) w.disposition.get(k) == "landed"
    else w.disposition.get(k) == "rejected"
  })

  pure def quarantinedNeverTouchesMainWithoutQuorum(w: St): bool = not(w.unquorate)
  pure def intakeCapNeverExceeded(w: St): bool = admittedOpen(w).size() <= MAX_OPEN
  pure def quarantinedResultWrittenOnce(w: St): bool = and {
    BRANCHES.forall(b => w.written.get(b) <= 1),
    REQUESTS.map(jobOf).forall(k => w.recordings.get(k) <= 1),
  }
  // `complete` of a staged job's result, as one call runs it through.
  pure def completedStaged(w: St, r: int): St = {
    val a = checked(w, r)
    val b = if (a.phase.get(r) == "checked") forked(a, r) else a
    val c = if (b.phase.get(r) == "forked") ranked(b, r) else b
    val d = if (c.phase.get(r) == "ranked") staged(c, r) else c
    val e = if (d.phase.get(r) == "staged") recordedBy(d, r) else d
    val f = if (e.phase.get(r) == "recorded") swept(e, r) else e
    call(f, "stagedComplete", r, if (f.phase.get(r) == "done") "ok" else f.outcome)
  }

  pure def protectedMain(w: St): bool = not(w.forbid_direct_writes) or w.mainWrites == w.merged.size()
  pure def stagedSafe(w: St): bool = and {
    protectedMain(w),
    quarantinedNeverTouchesMainWithoutQuorum(w), intakeCapNeverExceeded(w),
    quarantinedResultWrittenOnce(w), noStrandedDisposition(w),
  }

  var s: St

  action init = s' = opened
  action step = {
    nondet r = REQUESTS.oneOf()
    nondet b = BRANCHES.oneOf()
    any {
      all { s.phase.get(r) == "idle", s' = checked(s, r) },
      all { s.phase.get(r) == "checked", BRANCHES.contains(s.nextBranch + 1), s' = forked(s, r) },
      all { s.phase.get(r) == "forked", s' = ranked(s, r) },
      all { s.phase.get(r) == "ranked", s' = staged(s, r) },
      all { s.phase.get(r) == "staged", s' = recordedBy(s, r) },
      all { s.phase.get(r) == "recorded", s' = swept(s, r) },
      all { s.fenced.get(r), s' = revoked(s, r) },
      s' = crashed(s),
      all { s.open.contains(b), s' = approvedBy(s, b) },
      all { s.open.contains(b), s' = landed(s, b) },
      all { s.open.contains(b), s' = rejected(s, b) },
    }
  }

  val QuarantinedNeverTouchesMainWithoutQuorum = quarantinedNeverTouchesMainWithoutQuorum(s)
  val IntakeCapNeverExceeded = intakeCapNeverExceeded(s)
  val QuarantinedResultWrittenOnce = quarantinedResultWrittenOnce(s)
  val NoStrandedDisposition = noStrandedDisposition(s)
  val StagingIntakeRespectsProtectedMain = protectedMain(s)
  val witnessProtected = s.forbid_direct_writes and s.op == "record" and s.outcome == "ok" and s.mainWrites == 0
  val StagedSafe = stagedSafe(s)

  // A recorded intake lands on MAIN once another principal approved it.
  val witnessQuarantinedLandsAfterQuorum = and { s.op == "land", s.outcome == "ok", s.merged.size() > 0 }
  // An admission is refused for a full policy while the cap stands open.
  val witnessCapBackpressure = and {
    Set("check", "rank").contains(s.op), s.outcome == "full", admittedOpen(s).size() == MAX_OPEN,
  }
  // A crash cut a request after its intake commit; its retry finds the
  // commit and records the intake without writing it again.
  val witnessCrashBetweenCommitsRecovered = and {
    s.op == "record", s.outcome == "ok", s.cutStaged.contains(s.branchOf.get(s.slot)),
  }
}

// Three requests (two results of job 1, one of job 2), four intake ids,
// one intake open at a time.
module Staged {
  import StagedAdmission(defect="none", REQUESTS=1.to(3), BRANCHES=1.to(4), MAX_OPEN=1).*
}
module DirectStage {
  import StagedAdmission(defect="direct-stage", REQUESTS=1.to(3), BRANCHES=1.to(4), MAX_OPEN=1).*
}
module NoQuorum {
  import StagedAdmission(defect="no-quorum", REQUESTS=1.to(3), BRANCHES=1.to(4), MAX_OPEN=1).*
}
module NoRankCheck {
  import StagedAdmission(defect="no-rank", REQUESTS=1.to(3), BRANCHES=1.to(4), MAX_OPEN=1).*
}
module NoForkHeadFence {
  import StagedAdmission(defect="no-fork-head", REQUESTS=1.to(3), BRANCHES=1.to(4), MAX_OPEN=1).*
}
module UnrecordedLand {
  import StagedAdmission(defect="unrecorded-land", REQUESTS=1.to(3), BRANCHES=1.to(4), MAX_OPEN=1).*
}
module StrandedSettlement {
  import StagedAdmission(defect="stranded-settlement", REQUESTS=1.to(3), BRANCHES=1.to(4), MAX_OPEN=1).*
}

// An issued answer occupies one row. An edit retires that row, even when
// another edit restores its value: only an undo, which takes the edit out of
// the branch's history, gives it back. Only ask can bind a new row.
// A staged result may change the input itself during merge. The worker has
// already surrendered the lease when that result comes up for review.
module BoundAnswers {
  const defect: str
  type Frame = {
    since: int, undone: bool, equal: bool, standing: bool, lease: bool, staged: bool,
    changed: bool, checked: bool, finished: bool, row: int, job: int,
    outcome: str, held: bool, progress: int, watched: bool, wakes: int,
  }
  pure val opened: Frame = {
    since: 0, undone: false, equal: true, standing: true, lease: true, staged: false,
    changed: false, checked: false, finished: false, row: 1, job: 1,
    outcome: "open", held: true, progress: 0, watched: false, wakes: 0,
  }
  // Compare a supplier present only in one world to an absent key.
  // The viewer has the same public job in both worlds.
  pure def visible(present: bool, requester: bool): bool =
    present and (requester or defect == "disclose")
  pure def observeJob(w: Frame, present: bool, requester: bool): {count: int, result: str, progress: int, wakes: int} = {
    val sees = visible(present, requester)
    { count: if (sees) 2 else 1, result: if (sees) w.outcome else "unknown",
      progress: if (sees) w.progress else 0, wakes: if (present) w.wakes else 0 }
  }
  pure def quiet(w: Frame): bool = observeJob(w, true, false) == observeJob(w, false, false)
  // `since` counts the commits after the ask that crossed what it read.
  pure def retired(w: Frame): bool = w.since > 0
  pure def holds(w: Frame): bool = not(retired(w)) and w.standing
  pure def advance(w: Frame, op: str): Frame = {
    val merge = op == "land"
    val current = holds(w) and not(merge and w.changed)
    val allowed = if (defect == "early" and w.checked) true
      else if (merge and defect == "skip") true
      else if (merge and defect == "head") holds(w)
      else current
    if (op == "ask" and retired(w) and w.equal)
      { ...opened, row: w.row + 1, job: if (defect == "reuse") w.job else w.job + 1 }
    else if (w.finished) w
    else if (op == "edit") { ...w, since: w.since + 1, equal: not(w.equal) }
    else if (op == "undo" and retired(w))
      { ...w, since: w.since - 1, equal: not(w.equal), undone: true }
    else if (op == "evict") { ...w, checked: false }
    else if (op == "revoke") { ...w, standing: false }
    else if (op == "expire") { ...w, lease: false }
    else if (op == "check") { ...w, checked: current }
    else if (op == "watch") { ...w, watched: visible(true, false) or defect == "wake" }
    else if (op == "progress")
      { ...w, progress: w.progress + 1, wakes: if (w.watched) w.wakes + 1 else w.wakes }
    else if (op == "stage" and w.lease and holds(w)) { ...w, staged: true, checked: false }
    else if (op == "resolve" and w.staged) { ...w, changed: true }
    else if ((merge and w.staged) or (op == "complete" and not(w.staged) and w.lease))
      { ...w, finished: true, held: current,
        outcome: if (allowed) "ok" else if (defect == "error" and retired(w)) "retired" else "ended" }
    else w
  }

  var s: Frame
  action init = s' = opened
  action step = {
    nondet op = Set("ask", "edit", "undo", "evict", "revoke", "expire", "check", "stage", "resolve",
                    "complete", "land", "progress", "watch").oneOf()
    s' = advance(s, op)
  }
  val RetiredAnswerNeverLands = not(retired(s) and s.outcome == "ok")
  val LandedAnswerHeldAtItsCommit = s.outcome != "ok" or s.held
  val AskAgainIsANewJob = s.job == s.row
  val HiddenQuiet = quiet(s) and (not(s.finished) or s.held or s.outcome == "ended")
  val RefusedOnlyOnceWithdrawn = s.outcome != "ended" or not(s.held)
  val Safe = and {
    RetiredAnswerNeverLands, LandedAnswerHeldAtItsCommit, AskAgainIsANewJob, HiddenQuiet,
    RefusedOnlyOnceWithdrawn,
  }
  val witnessThereAndBackRefused = s.since > 1 and s.equal and s.standing and s.outcome == "ended"
  val witnessUndoThenLands = s.undone and s.outcome == "ok"
  val witnessExpiredLand = s.staged and not(s.lease) and s.outcome == "ok"
  val witnessReask = s.row > 1 and s.job > 1 and s.outcome == "ok"
  val witnessRefusedMerge = s.changed and s.outcome == "ended"
}
module Bound { import BoundAnswers(defect="none").* }
module CheckedEarly { import BoundAnswers(defect="early").* }
module SkipLanding { import BoundAnswers(defect="skip").* }
module IntakeHead { import BoundAnswers(defect="head").* }
module ReuseJob { import BoundAnswers(defect="reuse").* }
module RetiredError { import BoundAnswers(defect="error").* }
module ForeignWake { import BoundAnswers(defect="wake").* }
module ForeignStatus { import BoundAnswers(defect="disclose").* }

// Replays the trace a real home and jobs host recorded through
// `crates/worth-jobs/tests/suite/admission_trace.rs`.
module ExternalAdmissionTrace {
  import ExternalAdmission(defect="none", MAX_ATTEMPTS=3, LEASE=2, SLOTS=1.to(4), WEBHOOKS=1.to(2)) as Model
  import StagedAdmission(defect="none", REQUESTS=1.to(4), BRANCHES=1.to(4), MAX_OPEN=8) as Staging

  import BoundAnswers(defect="none") as Binding

  // Each bound probe runs on a fresh real host alongside the long-lived
  // admission desk. Compute its expected outcome from the same transitions.
  pure def bound(op: str): bool = Set("direct", "aba", "undone", "expiredLand", "changedOrigin", "changedMerge", "withdrawn", "hiddenProbe").contains(op)
  pure def probe(op: str): str = {
    val issued = Binding::opened
    val stagedJob = Binding::advance(Binding::advance(issued, "stage"), "expire")
    val base = if (Set("direct", "aba", "undone").contains(op)) issued else stagedJob
    val frame = if (op == "aba" or op == "changedOrigin") Binding::advance(Binding::advance(base, "edit"), "edit")
      else if (op == "undone") Binding::advance(Binding::advance(base, "edit"), "undo")
      else if (op == "changedMerge") Binding::advance(base, "resolve")
      else if (op == "withdrawn") Binding::advance(base, "revoke")
      else base
    val observed = Binding::advance(Binding::advance(issued, "watch"), "progress")
    if (op == "hiddenProbe") (if (Binding::quiet(observed)) "quiet" else "leak")
    else Binding::advance(frame, if (frame.staged) "land" else "complete").outcome
  }

  // `op` and `slot` are the call: a lease slot numbers the job's leases in
  // the order they were issued, 0 for none. `status` and `attempt` are
  // where the job stands after it, and `landed` the results of it MAIN
  // holds. The model holds one job: "enqueue" begins the next afresh, at
  // the home's clock and recovery epoch, with its authority standing. For
  // a webhook call `slot` is the webhook, and `webhooks` counts those MAIN
  // holds. A staged job's calls run on a desk of their own: for
  // "stagedComplete" `slot` is the request (2k-1 for job k), and for
  // "approve", "land" and "reject" the intake's branch id; `intakes`
  // counts the intakes open and `merged` those MAIN took.
  type State = {
    op: str, slot: int, outcome: str, status: str, attempt: int, landed: int, webhooks: int,
    intakes: int, merged: int, disposition: str, progress: int, ticket: int, target: int,
  }
  var model: Model::St
  var staged: Staging::St
  var trace: State

  pure def stagedDisposition(q: Staging::St): str =
    if (q.op == "stagedComplete") q.disposition.get(Staging::jobOf(q.slot))
    else if (Set("approve", "land", "reject").contains(q.op) and q.ownerOf.get(q.slot) != 0)
      q.disposition.get(Staging::jobOf(q.ownerOf.get(q.slot)))
    else "none"
  pure def observe(w: Model::St, q: Staging::St, o: State): State = { ...o,
    outcome: if (bound(o.op)) probe(o.op) else if (Set("stagedComplete", "approve", "land", "reject").contains(o.op)) q.outcome else w.outcome,
    progress: if (w.job.state == "running") w.job.progress else 0,
    ticket: w.job.ticket, target: w.target_branch,
    status: w.job.state, attempt: w.job.attempt, landed: w.landed,
    webhooks: w.onMain.size(), intakes: q.open.size(), merged: q.merged.size(),
    disposition: stagedDisposition(q),
  }
  pure val opening: State = {
    op: "enqueue", slot: 0, outcome: "ok", status: "pending", attempt: 0, landed: 0, webhooks: 0,
    intakes: 0, merged: 0, disposition: "none", progress: 0, ticket: 0, target: 2,
  }
  action start = all {
    model' = Model::opened, staged' = Staging::opened,
    trace' = observe(Model::opened, Staging::opened, opening),
  }
  action init = start
  action step = all { model' = model, staged' = staged, trace' = trace }
  action replay(o: State): bool = {
    val after = if (bound(o.op)) model else if (o.op == "enqueue") { ...Model::opened, clock: model.clock, epoch: model.epoch }
      else if (o.op == "feature") { ...Model::opened, clock: model.clock, epoch: model.epoch,
        job: { ...Model::enqueued, origin: 1 } }
      else if (o.op == "upload") Model::uploaded(model,o.slot)
      else if (o.op == "dispatch") Model::dispatched(model)
      else if (o.op == "expire") Model::dispatched(Model::probed(Model::advanced(Model::advanced(model))))
      else if (o.op == "heartbeat") Model::heartbeat(model,o.slot,false)
      else if (o.op == "ack") Model::heartbeat(model,o.slot,true)
      else if (o.op == "cancel") Model::cancelJob(model)
      else if (o.op == "advance") Model::advanced(model)
      else if (o.op == "deactivate") Model::deactivated(model)
      else if (o.op == "crash") Model::crashed(model)
      else if (o.op == "webhook") Model::delivered(model, o.slot)
      else if (o.op == "admitWebhook") Model::admittedWebhook(model, o.slot)
      else if (o.op == "undo") Model::undone(model)
      else if (Set("stagedComplete", "approve", "land", "reject").contains(o.op)) model
      else Model::completed(model, o.slot)
    val desk = if (o.op == "stagedComplete") Staging::completedStaged(staged, o.slot)
      else if (o.op == "approve") Staging::approvedBy(staged, o.slot)
      else if (o.op == "land") Staging::landed(staged, o.slot)
      else if (o.op == "reject") Staging::rejected(staged, o.slot)
      else staged
    all { model' = after, staged' = desk, trace' = observe(after, desk, o) }
  }
  def matches(o: State): bool = trace == o and Model::safe(model) and Staging::stagedSafe(staged)
}

module RecoveryProtocol {
  const defect: str
  type Event = { op: str, seq: int, seen: int }
  type State = {
    pending: bool, undone: bool, leased: bool, packed: bool, landed: int,
    old: bool, cut: str, cursor: int, payments: int, violation: bool, repeated: bool, event: Event,
  }
  pure val fresh: State = {
    pending: true, undone: false, leased: false, packed: false, landed: 0,
    old: false, cut: "", cursor: 0, payments: 0, violation: false, repeated: false,
    event: {op: "ask", seq: 0, seen: 0},
  }
  pure def advance(w: State, op: str, seq: int): State = {
    val ev = {op: op, seq: seq, seen: 0}
    val s = { ...w, event: ev }
    val canSend = w.pending and (not(w.undone) or defect == "undo")
    val deliver = seq > w.cursor or (defect == "duplicate" and seq == w.cursor)
    val nextCount = if (deliver) w.payments + 1 else w.payments
    val stage = if (w.landed > 0) "committed" else if (w.packed) "part"
      else if (w.leased) "running" else "pending"
    if (op == "ask") fresh
    else if (op == "unborn") { ...s, event: { ...ev, seen: if (defect == "birth") 1 else 0 } }
    else if (op == "undo" and w.pending) { ...s, undone: true }
    else if (op == "dispatch" and canSend)
      { ...s, pending: false, leased: true, event: { ...ev, seen: 1 } }
    else if (op == "part" and w.leased) { ...s, packed: true }
    else if (op == "commit" and w.packed and w.leased)
      { ...s, landed: w.landed + 1, leased: false, packed: false, event: { ...ev, seen: w.landed + 1 } }
    else if (op == "crash") { ...s, cut: stage, old: w.leased or w.landed > 0,
      leased: false, pending: w.landed == 0, packed: false, event: { ...ev, seen: w.landed } }
    else if (op == "reask" and w.leased) { ...fresh, old: true, cut: "retired", event: ev }
    else if (op == "late" and w.old) {
      val accepted = if (w.cut == "retired") defect == "late" else defect == "epoch"
      { ...s, event: { ...ev, seen: if (accepted) 1 else 0 } }
    }
    else if (op == "webhook") { ...s, cursor: if (deliver) seq else w.cursor,
      payments: nextCount, repeated: seq == w.cursor, violation: deliver and seq <= w.cursor, event: { ...ev, seen: nextCount } }
    else s
  }
  pure def safe(w: State): bool = and {
    not(w.violation), w.landed <= 1, not(w.leased and w.undone),
    w.packed implies w.leased,
    (w.event.op == "late" or w.event.op == "unborn") implies w.event.seen == 0,
  }
  var s: State
  action init = s' = fresh
  action step = {
    nondet op = Set("unborn","undo","dispatch","part","crash","commit","reask","late","webhook").oneOf()
    nondet seq = Set(1,2,3).oneOf()
    s' = advance(s, op, seq)
  }
  val Safe = safe(s)
  val witnessUnborn = s.event.op == "unborn"
  val witnessUndo = s.undone and s.event.op == "dispatch"
  val witnessBefore = s.cut == "pending" and s.leased
  val witnessRunning = s.cut == "running" and s.event.op == "late"
  val witnessPart = s.cut == "part" and s.event.op == "late"
  val witnessLostAck = s.cut == "committed" and s.event.op == "dispatch"
  val witnessReask = s.cut == "retired" and s.event.op == "late"
  val witnessGap = s.cursor == 3 and s.payments == 1 and s.event.op == "webhook" and s.event.seq == 2
  val witnessDuplicate = s.repeated and s.cursor > 0 and s.event.op == "webhook" and s.event.seq == s.cursor and s.payments == 1
}
module Recovery { import RecoveryProtocol(defect="none").* }
module DuplicateSequence { import RecoveryProtocol(defect="duplicate").* }
module ZombieLease { import RecoveryProtocol(defect="epoch").* }
module UndoneDispatch { import RecoveryProtocol(defect="undo").* }
module LateAnswer { import RecoveryProtocol(defect="late").* }
module UnbornAsk { import RecoveryProtocol(defect="birth").* }

module RecoveryTrace {
  import RecoveryProtocol(defect="none") as Model
  var state: Model::State
  action start = state' = Model::fresh
  action replay(o: {trace: Model::Event}): bool = state' = Model::advance(state, o.trace.op, o.trace.seq)
  def matches(o: {trace: Model::Event}): bool = state.event == o.trace and Model::safe(state)
}
