// Assumptions & Code-Path Map
// System guarantee (Safe, the conjunction of six invariants): no ended,
// expired or replayed credential yields a standing session.
// - NoDoubleAuthCodeSpend: an authorization code begins one session at most.
// - ReuseRevokesEntireFamily: once a used refresh token of a family comes
//   back, the family is revoked and stands nowhere, so none of its tokens
//   rotates or admits; and the revocation epoch counts every ending.
// - RevokedSessionNeverReused: a family ended by reuse, a replayed code, a
//   sign-out, a sign-out everywhere or its subject's deactivation never
//   stands, admits or rotates again.
// - DeactivatedPrincipalRejectedEverywhere: no session of a deactivated
//   subject stands in the ledger every reader shares, and none admits.
// - RestoreNeverResurrectsRevokedFamily: a restore that applies later
//   revocations stands no family ended when it ran, and its revocation
//   epoch is never below the home's.
// - ExpiredNeverServes: from its expiry on, no family admits or rotates
//   and no code begins a session.
// Families, codes and subjects are small sets; a refresh token is the
// family and generation it was minted for, and `MOST` bounds the
// generations a run presents (a bound of the model, not of production).
// Time moves in ticks: a family's refresh lifetime is `TTL` ticks and a
// code's `CODE_TTL`; the trace's tick is 30 seconds.
//
// Assumptions, each after the mutant that drops it:
// - StaleRefreshKeepsFamily: a used or earlier token of a family ends the
//   whole family before it is refused.
//   `rotate_refresh` in crates/worth-sso/src/identity/sessions.rs
// - ForgetsSpentCodes: an exchange spends the code's nonce, and a code
//   whose nonce is spent is a replay.
//   `exchange_code` in crates/worth-sso/src/identity/codes.rs
// - IgnoresSignOuts: a family ends when its subject signs out everywhere
//   after it began, though its record does not say so.
//   `ended` in crates/worth-sso/src/identity/ledger.rs
// - DeactivatesOnly: deactivating a subject also signs it out everywhere.
//   `deactivate_subject` in crates/worth-sso/src/identity/subjects.rs
// - RestoresRecordsOnly: a restored family is read against every nonce the
//   restore re-applied, not only the point's.
//   `is_family_standing` in crates/worth-sso/src/identity/restored.rs
// - RotatesExpired: a family's refresh token rotates only before its
//   expiry, the expiry itself refused.
//   `rotate_refresh` in crates/worth-sso/src/identity/sessions.rs
// Environment: records are home records and a spent nonce is spent for
// good; neither forks nor rewinds with undo, checkout or reopen, and a
// restore with `LaterAuthority::Apply` re-applies every nonce spent after
// its point (RestoreRevocation.qnt, MissesSpends). A counter's hint record
// is written with its step's nonce, so a count is its spent steps. Each
// call commits whole or not at all, and the revocation view is told of an
// ending by the call that made it.
//
// Modeled Rust paths:
// - crates/worth-sso/src/identity/sessions.rs: issue_session, begin,
//   rotate_refresh, logout, logout_everywhere, revocation_epoch,
//   is_family_active;
// - crates/worth-sso/src/identity/codes.rs: issue_code, exchange_code;
// - crates/worth-sso/src/identity/ledger.rs: ended, end_action, Chain;
// - crates/worth-sso/src/identity/subjects.rs: deactivate_subject,
//   require_active;
// - crates/worth-sso/src/identity/revocation.rs: RevocationView;
// - crates/worth-sso/src/identity/restored.rs: RestoredIdentity.
// crates/worth-sso/tests/suite/token_lifecycle_trace.rs records
// token_lifecycle.itf.json from a real identity home, its archive and a
// restored child; TokenLifecycleTrace replays it.
//
// Unmodeled Rust paths, each with the suite that tests it:
// - audiences, and access tokens' signatures and lifetimes:
//   crates/worth-sso/tests/suite/refresh.rs,
//   crates/worth-sso/tests/suite/auth_codes.rs and
//   crates/worth-sso/tests/suite/admission.rs;
// - signing keys and their retirement:
//   crates/worth-sso/tests/suite/rotation.rs and
//   crates/worth-sso/tests/suite/restore.rs;
// - the revocation view's bounded memory and the front door's streams:
//   crates/worth-sso/tests/suite/sign_out.rs;
// - concurrent rotations, which the home serializes by rerunning an
//   attempt whose reads changed: eight race in
//   crates/worth-sso/tests/suite/refresh.rs.
//
// Rust witnesses:
//   crates/worth-sso/tests/suite/token_lifecycle_trace.rs::a_real_identity_home_follows_the_token_lifecycle_model
//   crates/worth-sso/tests/suite/refresh.rs::an_access_token_admits_until_the_microsecond_it_expires
//   crates/worth-sso/tests/suite/refresh.rs::racing_rotations_of_one_token_rotate_it_at_most_once_and_end_its_family
//   crates/worth-sso/tests/suite/auth_codes.rs::a_code_begins_the_session_it_was_issued_for
//   crates/worth-sso/tests/suite/admission.rs::a_token_for_another_audience_is_refused_though_it_verifies_there
//   crates/worth-sso/tests/suite/admission.rs::a_token_serves_requests_and_its_stream_until_the_tick_before_it_expires
//   crates/worth-sso/tests/suite/rotation.rs::a_rotated_out_key_verifies_until_it_is_retired_and_signs_nothing_more
//   crates/worth-sso/tests/suite/restore.rs::a_restore_applying_later_revocations_keeps_every_family_that_ended_after_its_point
//   crates/worth-sso/tests/suite/sign_out.rs::ending_one_login_closes_its_stream_and_leaves_the_other_device_signed_in
//   crates/worth-sso/tests/suite/federation.rs::a_tampered_rolled_back_or_stale_delta_is_refused_and_refreshes_nothing
//   crates/worth-sso/tests/suite/federation.rs::a_delegated_workload_token_ends_with_its_users_sign_out_but_its_own_does_not
//   crates/worth-sso/tests/suite/federation.rs::admission_fails_closed_at_the_instant_the_cache_goes_stale
//   crates/worth-sso/tests/suite/federation_trace.rs::a_real_identity_home_and_app_home_follow_the_revocation_federation_model
//   crates/worth-sso/tests/suite/workload_mtls.rs::a_service_workload_follows_the_signed_watermark_over_pq_mtls
module TokenLifecycle {
  // "none", or the one production rule this instance breaks.
  const defect: str
  const FAMILIES: Set[int]
  const CODES: Set[int]
  const SUBJECTS: Set[int]
  const MOST: int
  const TTL: int
  const CODE_TTL: int

  type Family = {
    begun: bool, subject: int, generation: int, revoked: bool, logout: int, until: int,
  }
  // `family` is the one the code's exchange began, 0 for none.
  type Code = { issued: bool, subject: int, family: int, expires: int }
  type Records = { families: int -> Family, codes: int -> Code }
  type Nonces = {
    refresh: Set[(int, int)], codes: Set[int], ended: Set[int], logouts: int -> int, epoch: int,
  }
  type St = {
    records: Records, nonces: Nonces, active: int -> bool, clock: int,
    // The archive's point, once cut.
    cut: bool, point: Records, pointNonces: Nonces,
    // The last restored child: the families standing in it, its epoch, and
    // the families ended and the epoch the home had when it ran.
    born: bool, child: Set[int], childEpoch: int, endedAtRestore: Set[int], epochAtRestore: int,
    // The last call and what it answered.
    op: str, family: int, code: int, subject: int, gen: int, outcome: str,
    // Ghost: sessions each code began, families a used token came back to,
    // families anything ended, whether an ended one rotated, and whether an
    // expired family rotated or an expired code began one.
    begunBy: int -> int, reused: Set[int], killed: Set[int], revived: bool, servedExpired: bool,
  }

  pure val unbegun: Family = {
    begun: false, subject: 0, generation: 0, revoked: false, logout: 0, until: 0,
  }
  pure val unissued: Code = { issued: false, subject: 0, family: 0, expires: 0 }
  pure val blank: Records = { families: FAMILIES.mapBy(_ => unbegun), codes: CODES.mapBy(_ => unissued) }
  pure val unspent: Nonces = {
    refresh: Set(), codes: Set(), ended: Set(), logouts: SUBJECTS.mapBy(_ => 0), epoch: 0,
  }
  pure val opened: St = {
    records: blank, nonces: unspent, active: SUBJECTS.mapBy(_ => true), clock: 0,
    cut: false, point: blank, pointNonces: unspent,
    born: false, child: Set(), childEpoch: 0, endedAtRestore: Set(), epochAtRestore: 0,
    op: "open", family: 0, code: 0, subject: 0, gen: 0, outcome: "ok",
    begunBy: CODES.mapBy(_ => 0), reused: Set(), killed: Set(), revived: false, servedExpired: false,
  }

  // `ended`: by its record, by its nonce, or by a later sign-out everywhere.
  pure def endedIn(r: Records, n: Nonces, f: int): bool = {
    val fam = r.families.get(f)
    or {
      fam.revoked,
      n.ended.contains(f),
      if (fam.begun and defect != "ignores-signouts") n.logouts.get(fam.subject) > fam.logout
      else false,
    }
  }
  // A family the ledger every reader shares still stands.
  pure def stands(r: Records, n: Nonces, f: int): bool = r.families.get(f).begun and not(endedIn(r, n, f))
  // `RevocationView::is_active`: standing, unexpired, and its subject active.
  pure def admits(w: St, f: int): bool = {
    val fam = w.records.families.get(f)
    and {
      stands(w.records, w.nonces, f),
      w.clock < fam.until,
      if (fam.begun) w.active.get(fam.subject) else false,
    }
  }
  pure def familiesOf(w: St, subject: int): Set[int] = FAMILIES.filter(f =>
    w.records.families.get(f).begun and w.records.families.get(f).subject == subject)

  pure def did(w: St, op: str, family: int, code: int, subject: int, gen: int, outcome: str): St =
    { ...w, op: op, family: family, code: code, subject: subject, gen: gen, outcome: outcome }
  pure def putFamily(w: St, f: int, fam: Family): St =
    { ...w, records: { ...w.records, families: w.records.families.set(f, fam) } }
  // `end`: the record says so, the nonce is spent, the epoch steps.
  pure def ending(w: St, f: int): St = {
    val marked = putFamily(w, f, { ...w.records.families.get(f), revoked: true })
    { ...marked, nonces: { ...w.nonces, ended: w.nonces.ended.union(Set(f)), epoch: w.nonces.epoch + 1 } }
  }
  // `logout_everywhere`: one step of the subject's sign-outs and one of the epoch.
  pure def signingOut(w: St, subject: int): St = { ...w,
    nonces: { ...w.nonces, logouts: w.nonces.logouts.set(subject, w.nonces.logouts.get(subject) + 1),
      epoch: w.nonces.epoch + 1 },
    killed: w.killed.union(familiesOf(w, subject)),
  }
  // `begin`: family `f` of `subject`, at the subject's sign-out count.
  pure def begin(w: St, f: int, subject: int): St = putFamily(w, f,
    { begun: true, subject: subject, generation: 0, revoked: false, logout: w.nonces.logouts.get(subject),
      until: w.clock + TTL })

  pure def signedIn(w: St, f: int, subject: int): St =
    if (not(w.active.get(subject))) did(w, "signIn", 0, 0, subject, 0, "suspended")
    else did(begin(w, f, subject), "signIn", f, 0, subject, 0, "ok")

  pure def rotated(w: St, f: int, g: int): St = {
    val fam = w.records.families.get(f)
    if (endedIn(w.records, w.nonces, f)) did(w, "rotate", f, 0, 0, g, "revoked")
    else if (g != fam.generation or w.nonces.refresh.contains((f, g))) {
      val caught = { ...w, reused: w.reused.union(Set(f)), killed: w.killed.union(Set(f)) }
      did(if (defect == "stale-no-revoke") caught else ending(caught, f), "rotate", f, 0, 0, g, "reuse")
    }
    else if (not(w.active.get(fam.subject))) did(w, "rotate", f, 0, 0, g, "suspended")
    else if (w.clock >= fam.until and defect != "rotates-expired") did(w, "rotate", f, 0, 0, g, "expired")
    else {
      val stepped = putFamily(w, f, { ...fam, generation: fam.generation + 1 })
      did({ ...stepped, nonces: { ...w.nonces, refresh: w.nonces.refresh.union(Set((f, g))) },
        revived: w.revived or w.killed.contains(f), servedExpired: w.servedExpired or w.clock >= fam.until },
        "rotate", f, 0, 0, g, "ok")
    }
  }

  pure def loggedOut(w: St, f: int): St = {
    val marked = { ...w, killed: w.killed.union(Set(f)) }
    did(if (endedIn(w.records, w.nonces, f)) marked else ending(marked, f), "logout", f, 0, 0, 0, "ok")
  }

  pure def signedOutEverywhere(w: St, subject: int): St =
    did(signingOut(w, subject), "everywhere", 0, 0, subject, 0, "ok")

  pure def deactivated(w: St, subject: int): St = {
    val off = { ...w, active: w.active.set(subject, false) }
    val after = if (defect == "deactivates-only") { ...off, killed: off.killed.union(familiesOf(off, subject)) }
      else signingOut(off, subject)
    did(after, "deactivate", 0, 0, subject, 0, "ok")
  }

  pure def codeIssued(w: St, c: int, subject: int): St =
    if (not(w.active.get(subject))) did(w, "issue", 0, c, subject, 0, "suspended")
    else did({ ...w, records: { ...w.records,
      codes: w.records.codes.set(c, { issued: true, subject: subject, family: 0, expires: w.clock + CODE_TTL }) } },
      "issue", 0, c, subject, 0, "ok")

  // `exchange_code`: a spent code is a replay, and ends the session it began.
  pure def exchanged(w: St, c: int, f: int): St = {
    val grant = w.records.codes.get(c)
    if (defect != "forgets-spent" and w.nonces.codes.contains(c)) {
      val begun = grant.family
      val marked = if (begun == 0) w else { ...w, killed: w.killed.union(Set(begun)) }
      val after = if (begun != 0 and not(endedIn(w.records, w.nonces, begun))) ending(marked, begun) else marked
      did(after, "exchange", 0, c, 0, 0, "reuse")
    }
    else if (w.clock >= grant.expires) did(w, "exchange", 0, c, 0, 0, "expired")
    else if (not(w.active.get(grant.subject))) did(w, "exchange", 0, c, 0, 0, "suspended")
    else {
      val begun = begin(w, f, grant.subject)
      did({ ...begun,
        records: { ...begun.records, codes: begun.records.codes.set(c, { ...grant, family: f }) },
        nonces: { ...begun.nonces, codes: begun.nonces.codes.union(Set(c)) },
        begunBy: w.begunBy.set(c, w.begunBy.get(c) + 1) }, "exchange", f, c, 0, 0, "ok")
    }
  }

  pure def advanced(w: St): St = did({ ...w, clock: w.clock + 1 }, "advance", 0, 0, 0, 0, "ok")

  pure def cutAt(w: St): St = did({ ...w, cut: true, point: w.records, pointNonces: w.nonces },
    "cut", 0, 0, 0, 0, "ok")

  // A restore of the point with `LaterAuthority::Apply`, read by `RestoredIdentity`.
  pure def restoredFrom(w: St): St = {
    val n = if (defect == "restores-records-only") w.pointNonces else w.nonces
    did({ ...w, born: true, child: FAMILIES.filter(f => stands(w.point, n, f)), childEpoch: n.epoch,
      endedAtRestore: w.killed, epochAtRestore: w.nonces.epoch }, "restore", 0, 0, 0, 0, "ok")
  }

  pure def noDoubleAuthCodeSpend(w: St): bool = CODES.forall(c => w.begunBy.get(c) <= 1)
  pure def reuseRevokesEntireFamily(w: St): bool = and {
    w.reused.forall(f => w.records.families.get(f).revoked and not(stands(w.records, w.nonces, f))),
    w.nonces.epoch == w.nonces.ended.size() + SUBJECTS.fold(0, (sum, x) => sum + w.nonces.logouts.get(x)),
  }
  pure def revokedSessionNeverReused(w: St): bool =
    not(w.revived) and w.killed.forall(f => not(stands(w.records, w.nonces, f)) and not(admits(w, f)))
  pure def deactivatedPrincipalRejectedEverywhere(w: St): bool = SUBJECTS.forall(subject =>
    not(w.active.get(subject)) implies familiesOf(w, subject).forall(f =>
      not(stands(w.records, w.nonces, f)) and not(admits(w, f))))
  pure def restoreNeverResurrectsRevokedFamily(w: St): bool = w.born implies and {
    w.child.intersect(w.endedAtRestore) == Set(),
    w.childEpoch >= w.epochAtRestore,
  }
  pure def expiredNeverServes(w: St): bool = not(w.servedExpired) and
    FAMILIES.forall(f => w.clock >= w.records.families.get(f).until implies not(admits(w, f)))
  pure def safe(w: St): bool = and {
    noDoubleAuthCodeSpend(w), reuseRevokesEntireFamily(w), revokedSessionNeverReused(w),
    deactivatedPrincipalRejectedEverywhere(w), restoreNeverResurrectsRevokedFamily(w),
    expiredNeverServes(w),
  }

  var s: St

  action init = s' = opened
  action step = {
    nondet f = FAMILIES.oneOf()
    nondet c = CODES.oneOf()
    nondet subject = SUBJECTS.oneOf()
    nondet g = 0.to(MOST).oneOf()
    val fam = s.records.families.get(f)
    any {
      all { not(fam.begun), s' = signedIn(s, f, subject) },
      all { fam.begun, g <= fam.generation, s' = rotated(s, f, g) },
      all { fam.begun, s' = loggedOut(s, f) },
      s' = signedOutEverywhere(s, subject),
      all { s.active.get(subject), s' = deactivated(s, subject) },
      all { not(s.records.codes.get(c).issued), s' = codeIssued(s, c, subject) },
      all { s.records.codes.get(c).issued, not(fam.begun), s' = exchanged(s, c, f) },
      s' = advanced(s),
      s' = cutAt(s),
      all { s.cut, s' = restoredFrom(s) },
    }
  }

  val NoDoubleAuthCodeSpend = noDoubleAuthCodeSpend(s)
  val ReuseRevokesEntireFamily = reuseRevokesEntireFamily(s)
  val RevokedSessionNeverReused = revokedSessionNeverReused(s)
  val DeactivatedPrincipalRejectedEverywhere = deactivatedPrincipalRejectedEverywhere(s)
  val RestoreNeverResurrectsRevokedFamily = restoreNeverResurrectsRevokedFamily(s)
  val ExpiredNeverServes = expiredNeverServes(s)
  val Safe = safe(s)

  // An earlier token of a family that rotated comes back, and ends it.
  val witnessReuseKillsFamily = and {
    s.op == "rotate", s.outcome == "reuse", s.family != 0,
    s.gen < s.records.families.get(s.family).generation,
    not(stands(s.records, s.nonces, s.family)),
  }
  // One device signs out; the same subject's other device stays signed in.
  val witnessSingleLogoutKeepsSiblingDevice = and {
    s.op == "logout", s.family != 0, not(admits(s, s.family)),
    FAMILIES.exists(f => and {
      f != s.family, admits(s, f),
      s.records.families.get(f).subject == s.records.families.get(s.family).subject,
    }),
  }
  // A family standing at the point ended after it, and stays ended in the
  // child, while another stands there.
  val witnessRestorePreservesRevocation = and {
    s.op == "restore", s.child != Set(),
    FAMILIES.exists(f => stands(s.point, s.pointNonces, f) and not(s.child.contains(f))),
  }
}

// Two families, one code and two subjects; a family lasts two ticks and a
// code one.
module Lifecycle {
  import TokenLifecycle(defect="none", FAMILIES=1.to(2), CODES=Set(1), SUBJECTS=1.to(2), MOST=2, TTL=2, CODE_TTL=1).*
}

module StaleRefreshKeepsFamily {
  import TokenLifecycle(defect="stale-no-revoke", FAMILIES=1.to(2), CODES=Set(1), SUBJECTS=1.to(2), MOST=2, TTL=2, CODE_TTL=1).*
}
module ForgetsSpentCodes {
  import TokenLifecycle(defect="forgets-spent", FAMILIES=1.to(2), CODES=Set(1), SUBJECTS=1.to(2), MOST=2, TTL=2, CODE_TTL=1).*
}
module IgnoresSignOuts {
  import TokenLifecycle(defect="ignores-signouts", FAMILIES=1.to(2), CODES=Set(1), SUBJECTS=1.to(2), MOST=2, TTL=2, CODE_TTL=1).*
}
module DeactivatesOnly {
  import TokenLifecycle(defect="deactivates-only", FAMILIES=1.to(2), CODES=Set(1), SUBJECTS=1.to(2), MOST=2, TTL=2, CODE_TTL=1).*
}
module RotatesExpired {
  import TokenLifecycle(defect="rotates-expired", FAMILIES=1.to(2), CODES=Set(1), SUBJECTS=1.to(2), MOST=2, TTL=2, CODE_TTL=1).*
}
module RestoresRecordsOnly {
  import TokenLifecycle(defect="restores-records-only", FAMILIES=1.to(2), CODES=Set(1), SUBJECTS=1.to(2), MOST=2, TTL=2, CODE_TTL=1).*
}

// Replays the trace a real identity home recorded through
// `crates/worth-sso/tests/suite/token_lifecycle_trace.rs`.
module TokenLifecycleTrace {
  import TokenLifecycle(defect="none", FAMILIES=1.to(6), CODES=1.to(3), SUBJECTS=1.to(2), MOST=3, TTL=2, CODE_TTL=2) as Model

  // `op` to `gen` are the call and its arguments: families and codes are
  // numbered from 1 as the home began or issued them, and a family the
  // call did not begin is 0. `active` holds the families
  // `is_family_active` admits; `standing` those the restored child stands.
  type State = {
    op: str, family: int, code: int, subject: int, gen: int, outcome: str,
    active: Set[int], epoch: int, born: bool, standing: Set[int], childEpoch: int,
  }
  var model: Model::St
  var trace: State

  pure def observe(w: Model::St, o: State): State = { ...o,
    outcome: w.outcome, active: Model::FAMILIES.filter(f => Model::admits(w, f)), epoch: w.nonces.epoch,
    born: w.born, standing: w.child, childEpoch: w.childEpoch,
  }
  pure val opening: State = { op: "open", family: 0, code: 0, subject: 0, gen: 0, outcome: "ok",
    active: Set(), epoch: 0, born: false, standing: Set(), childEpoch: 0 }
  action start = all { model' = Model::opened, trace' = observe(Model::opened, opening) }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val after = if (o.op == "signIn") Model::signedIn(model, o.family, o.subject)
      else if (o.op == "rotate") Model::rotated(model, o.family, o.gen)
      else if (o.op == "logout") Model::loggedOut(model, o.family)
      else if (o.op == "everywhere") Model::signedOutEverywhere(model, o.subject)
      else if (o.op == "deactivate") Model::deactivated(model, o.subject)
      else if (o.op == "issue") Model::codeIssued(model, o.code, o.subject)
      else if (o.op == "exchange") Model::exchanged(model, o.code, o.family)
      else if (o.op == "advance") Model::advanced(model)
      else if (o.op == "cut") Model::cutAt(model)
      else Model::restoredFrom(model)
    all { model' = after, trace' = observe(after, o) }
  }
  def matches(o: State): bool = trace == o and Model::safe(model)
}

// Assumptions & Code-Path Map: the revocation bus
// System guarantee (FederatedSafe, the conjunction of three invariants): an
// App Home following its identity home's signed watermark admits no
// revoked session once it could have heard of the revocation.
// - FailClosedOnStaleness: from `MAX_STALENESS` ticks after a family
//   ended on, no App Home admits it, however the network partitions,
//   delays, reorders, repeats or drops the deltas between them.
// - RevocationNeverForgotten: a family a delta the App Home applied named
//   revoked is never admitted there again.
// - AtomicEpochInstall: a committed epoch holds the revocations of every
//   page signed for it, each of them delivered.
// A delta is the identity home's epoch, the families its window holds,
// and when it was signed; signatures are not modeled (both halves of a
// pinned key sign each one: crates/worth-sso/tests/suite/federation.rs).
// Every family begins at tick 0 with an access token living `TTL` ticks;
// a refresh issues a later token, and an ended family is refreshed no
// more. The trace's tick is 10 seconds, `TTL` 30 and `MAX_STALENESS` 20.
//
// Assumptions, each after the mutant that drops it:
// - IgnoresStaleness: an App Home admits only while its newest verified
//   delta was issued less than `MAX_STALENESS` ago, the bound refused.
//   `FederatedRevocationCache::admit` and `stands` in
//   crates/worth-sso/src/federation/cache.rs
// - StampsArrival: a delta counts as issued when it was signed, not when
//   it arrived, so a delayed delta buys no freshness.
//   `FederatedRevocationCache::apply` in crates/worth-sso/src/federation/cache.rs
// - AcceptsRollback: a delta replaces the cache only with a higher epoch.
//   `FederatedRevocationCache::apply` in crates/worth-sso/src/federation/cache.rs
// - PrunesEarly: each expiring revocation entry keeps an ended family until
//   every access token it issued has expired.
//   `end_all_action` / `end_all_gov` in crates/worth-sso/src/identity/ledger.rs and `publish_in` in
//   crates/worth-sso/src/identity/watermark.rs
// - PartialEpochInstall: a multi-page epoch commits only once every page of
//   it arrived. `FederatedRevocationCache::apply_page` in
//   crates/worth-sso/src/federation/cache.rs
// Environment: each revocation entry expires at the end of its token
// lifetime (`after(now, family.ttl).min(family.refresh_expires_at)`), and the
// trace publishes within the ending's tick. The identity home and App Home
// clocks agree; `apply` clamps a future issue time to its own clock.
//
// Modeled Rust paths:
// - crates/worth-sso/src/identity/watermark.rs: publish_watermark, publish_in;
// - crates/worth-sso/src/identity/ledger.rs: end_all_action, end_all_gov, sign_out_action, sign_out_gov;
// - crates/worth-sso/src/federation/cache.rs: FederatedRevocationCache::
//   apply, apply_page, admit, health, fresh_until;
// - crates/worth-sso/src/identity/sessions.rs: rotate_refresh, logout.
// crates/worth-sso/tests/suite/federation_trace.rs records
// revocation_federation.itf.json from a real identity home and an App
// Home's cache and authenticator; RevocationFederationTrace replays it.
//
// Unmodeled Rust paths, each with the suite that tests it:
// - sign-out and deactivation cutoffs, delegations and key retirement in
//   a delta: crates/worth-sso/tests/suite/federation.rs;
// - the worth-net stream and its PQ-mTLS admission:
//   crates/worth-sso/tests/suite/workload_mtls.rs;
// - the front door's 401 and stream close at the staleness instant:
//   crates/worth-sso/tests/suite/federation.rs and courts/dst-court.
module RevocationFederation {
  // "none", or the one production rule this instance breaks.
  const defect: str
  const FAMILIES: Set[int]
  const TTL: int
  const MAX_STALENESS: int

  type Delta = { epoch: int, page: int, pageCount: int, revoked: Set[int], issuedAt: int }
  // AppHomeCache: the newest delta epoch it committed atomically, plus any
  // in-progress multi-page epoch staged until every page 0..pendingCount-1 arrives.
  type Cache = {
    has: bool, epoch: int, revoked: Set[int], verifiedAt: int,
    pendingEpoch: int, pendingCount: int, pendingPages: Set[int],
    pendingRevoked: Set[int], pendingIssuedAt: int,
  }
  type St = {
    clock: int,
    // The identity home: its last epoch, its ended families and when each
    // ended, and when each family's newest access token expires.
    epoch: int, ended: Set[int], endedAt: int -> int, until: int -> int,
    // NetworkPartition: every delta page signed, which the network may deliver
    // late, out of order, twice or never, and nothing while partitioned.
    sent: Set[Delta], partitioned: bool,
    cache: Cache,
    // The last call and what it answered; `epoch` of a delta it named.
    op: str, family: int, named: int, outcome: str,
    // Ghost: every family a delta the cache applied named revoked, and every
    // delta page actually delivered to the cache.
    learned: Set[int], delivered: Set[Delta],
  }

  pure val opened: St = {
    clock: 0, epoch: 0, ended: Set(), endedAt: FAMILIES.mapBy(_ => 0), until: FAMILIES.mapBy(_ => TTL),
    sent: Set(), partitioned: false,
    cache: {
      has: false, epoch: 0, revoked: Set(), verifiedAt: 0,
      pendingEpoch: 0, pendingCount: 0, pendingPages: Set(), pendingRevoked: Set(), pendingIssuedAt: 0,
    },
    op: "open", family: 0, named: 0, outcome: "ok", learned: Set(), delivered: Set(),
  }

  pure def fresh(w: St): bool = w.cache.has and w.clock < w.cache.verifiedAt + MAX_STALENESS
  // `admit`: fresh (unless the defect ignores it), not revoked, unexpired.
  pure def admits(w: St, f: int): bool = and {
    w.cache.has,
    defect == "ignores-staleness" or fresh(w),
    not(w.cache.revoked.contains(f)),
    w.clock < w.until.get(f),
  }
  // Expiring `RevocationEntry` keeps an ended family until its tokens expire.
  pure def kept(w: St, f: int): bool =
    if (defect == "prunes-early") w.clock + 1 < w.endedAt.get(f) + TTL
    else w.clock < w.endedAt.get(f) + TTL

  pure def did(w: St, op: str, family: int, named: int, outcome: str): St =
    { ...w, op: op, family: family, named: named, outcome: outcome }

  pure def refreshed(w: St, f: int): St =
    if (w.ended.contains(f)) did(w, "refresh", f, 0, "revoked")
    else did({ ...w, until: w.until.set(f, w.clock + TTL) }, "refresh", f, 0, "ok")

  pure def endedFamily(w: St, f: int): St =
    if (w.ended.contains(f)) did(w, "end", f, 0, "ok")
    else did({ ...w, ended: w.ended.union(Set(f)), endedAt: w.endedAt.set(f, w.clock) }, "end", f, 0, "ok")

  pure def publishedPaged(w: St, pageCount: int): St = {
    val active = w.ended.filter(f => kept(w, f))
    val ep = w.epoch + 1
    val pages = 0.to(pageCount - 1).map(p => {
      epoch: ep, page: p, pageCount: pageCount,
      revoked: active.filter(f => f % pageCount == p), issuedAt: w.clock,
    })
    did({ ...w, epoch: ep, sent: w.sent.union(pages) }, "publish", 0, ep, "ok")
  }
  pure def published(w: St): St = publishedPaged(w, 1)

  // `apply_page`: single-page epochs commit immediately (preserving any newer
  // in-progress multi-page assembly); multi-page epochs commit atomically only
  // once every page 0..pageCount-1 has arrived.
  pure def delivered(w: St, d: Delta): St = {
    val newer = if (defect == "accepts-rollback") d.epoch != w.cache.epoch else d.epoch > w.cache.epoch
    if (not(newer) or d.pageCount <= 0 or d.page < 0 or d.page >= d.pageCount or w.clock >= d.issuedAt + MAX_STALENESS)
      did(w, "deliver", 0, d.epoch, "refused")
    else {
      val at = if (defect == "stamps-arrival") w.clock
        else if (d.issuedAt < w.clock) d.issuedAt else w.clock
      if (d.pageCount == 1) {
        val keepPending = w.cache.pendingEpoch > d.epoch
        val nextCache = if (keepPending) {
          ...w.cache, has: true, epoch: d.epoch, revoked: d.revoked, verifiedAt: at,
        } else {
          has: true, epoch: d.epoch, revoked: d.revoked, verifiedAt: at,
          pendingEpoch: 0, pendingCount: 0, pendingPages: Set(), pendingRevoked: Set(), pendingIssuedAt: 0,
        }
        did({ ...w, cache: nextCache, learned: w.learned.union(d.revoked),
          delivered: w.delivered.union(Set(d)) }, "deliver", 0, d.epoch, "ok")
      } else if (defect == "partial-epoch-install") {
        val nextCache = {
          has: true, epoch: d.epoch, revoked: d.revoked, verifiedAt: at,
          pendingEpoch: 0, pendingCount: 0, pendingPages: Set(), pendingRevoked: Set(), pendingIssuedAt: 0,
        }
        did({ ...w, cache: nextCache, learned: w.learned.union(d.revoked),
          delivered: w.delivered.union(Set(d)) }, "deliver", 0, d.epoch, "ok")
      } else {
        val reset = w.cache.pendingEpoch < d.epoch
        val basePages = if (reset) Set() else w.cache.pendingPages
        val baseRevoked = if (reset) Set() else w.cache.pendingRevoked
        val baseCount = if (reset) d.pageCount else w.cache.pendingCount
        val baseIssued = if (reset) d.issuedAt else w.cache.pendingIssuedAt
        val baseEpoch = if (reset) d.epoch else w.cache.pendingEpoch
        if (baseEpoch != d.epoch or baseCount != d.pageCount or baseIssued != d.issuedAt)
          did(w, "deliver", 0, d.epoch, "refused")
        else {
          val nextPages = basePages.union(Set(d.page))
          val nextRevoked = baseRevoked.union(d.revoked)
          if (nextPages.size() == d.pageCount) {
            val nextCache = {
              has: true, epoch: d.epoch, revoked: nextRevoked, verifiedAt: at,
              pendingEpoch: 0, pendingCount: 0, pendingPages: Set(), pendingRevoked: Set(), pendingIssuedAt: 0,
            }
            did({ ...w, cache: nextCache, learned: w.learned.union(nextRevoked),
              delivered: w.delivered.union(Set(d)) }, "deliver", 0, d.epoch, "ok")
          } else {
            val nextCache = {
              ...w.cache, pendingEpoch: d.epoch, pendingCount: d.pageCount,
              pendingPages: nextPages, pendingRevoked: nextRevoked, pendingIssuedAt: d.issuedAt,
            }
            did({ ...w, cache: nextCache,
              delivered: w.delivered.union(Set(d)) }, "deliver", 0, d.epoch, "pending")
          }
        }
      }
    }
  }

  pure def advanced(w: St): St = did({ ...w, clock: w.clock + 1 }, "advance", 0, 0, "ok")
  pure def partition(w: St): St = did({ ...w, partitioned: true }, "partition", 0, 0, "ok")
  pure def heal(w: St): St = did({ ...w, partitioned: false }, "heal", 0, 0, "ok")

  pure def failClosedOnStaleness(w: St): bool = FAMILIES.forall(f =>
    (w.ended.contains(f) and w.clock >= w.endedAt.get(f) + MAX_STALENESS) implies not(admits(w, f)))
  pure def revocationNeverForgotten(w: St): bool = w.learned.forall(f => not(admits(w, f)))
  // Completeness derived independently from delivered pages: whenever the cache
  // has committed an epoch, every signed page of that epoch must have been
  // delivered and the installed revocation set must equal their union.
  pure def atomicEpochInstall(w: St): bool =
    w.cache.has implies {
      val epochPages = w.sent.filter(d => d.epoch == w.cache.epoch)
      and {
        epochPages != Set(),
        epochPages.forall(d => w.delivered.contains(d)),
        w.cache.revoked == epochPages.fold(Set(), (acc, d) => acc.union(d.revoked)),
      }
    }
  pure def federatedSafe(w: St): bool =
    failClosedOnStaleness(w) and revocationNeverForgotten(w) and atomicEpochInstall(w)

  var s: St

  action init = s' = opened
  action step = {
    nondet f = FAMILIES.oneOf()
    any {
      s' = refreshed(s, f),
      s' = endedFamily(s, f),
      s' = published(s),
      s' = publishedPaged(s, 2),
      all { not(s.partitioned), s.sent != Set(), nondet d = s.sent.oneOf() s' = delivered(s, d) },
      s' = advanced(s),
      all { not(s.partitioned), s' = partition(s) },
      all { s.partitioned, s' = heal(s) },
    }
  }

  val FailClosedOnStaleness = failClosedOnStaleness(s)
  val RevocationNeverForgotten = revocationNeverForgotten(s)
  val AtomicEpochInstall = atomicEpochInstall(s)
  val FederatedSafe = federatedSafe(s)

  // Cut off from its identity home, an App Home that had followed it
  // refuses a token that was never revoked and has not expired.
  val witnessPartitionFailsClosed = and {
    s.partitioned, s.cache.has, not(fresh(s)),
    FAMILIES.exists(f => not(s.ended.contains(f)) and s.clock < s.until.get(f) and not(admits(s, f))),
  }
  // A delta ends one family at the App Home while another still serves.
  val witnessRevocationReachesAppHome = and {
    s.op == "deliver", s.outcome == "ok",
    FAMILIES.exists(f => s.ended.contains(f) and s.clock < s.until.get(f) and not(admits(s, f))),
    FAMILIES.exists(f => admits(s, f)),
  }
}

// Two families; a token lives three ticks and a cache two.
module Federation {
  import RevocationFederation(defect="none", FAMILIES=1.to(2), TTL=3, MAX_STALENESS=2).*
}
module IgnoresStaleness {
  import RevocationFederation(defect="ignores-staleness", FAMILIES=1.to(2), TTL=3, MAX_STALENESS=2).*
}
module StampsArrival {
  import RevocationFederation(defect="stamps-arrival", FAMILIES=1.to(2), TTL=3, MAX_STALENESS=2).*
}
module AcceptsRollback {
  import RevocationFederation(defect="accepts-rollback", FAMILIES=1.to(2), TTL=3, MAX_STALENESS=2).*
}
module PrunesEarly {
  import RevocationFederation(defect="prunes-early", FAMILIES=1.to(2), TTL=3, MAX_STALENESS=2).*
}
module PartialEpochInstall {
  import RevocationFederation(defect="partial-epoch-install", FAMILIES=1.to(2), TTL=3, MAX_STALENESS=2).*
}

// Replays the trace a real identity home and App Home recorded through
// `crates/worth-sso/tests/suite/federation_trace.rs`.
module RevocationFederationTrace {
  import RevocationFederation(defect="none", FAMILIES=1.to(2), TTL=3, MAX_STALENESS=2) as Model

  // `op`, `family` and `named` are the call and its arguments: families
  // are numbered from 1 as they signed in, `named` is the epoch a publish
  // signed or a delivery carried; a delivery's `family` is its page. `admitted` holds the families whose
  // newest access token the App Home's authenticator admits; `epoch`,
  // `pending` (staged page count of an incomplete multi-page epoch) and
  // `stale` are the cache's health.
  type State = {
    op: str, family: int, named: int, outcome: str, admitted: Set[int], epoch: int,
    pending: int, stale: bool,
  }
  var model: Model::St
  var trace: State

  pure def observe(w: Model::St, o: State): State = { ...o,
    outcome: w.outcome, admitted: Model::FAMILIES.filter(f => Model::admits(w, f)),
    epoch: w.cache.epoch, pending: w.cache.pendingPages.size(), stale: not(Model::fresh(w)),
  }
  pure val opening: State = {
    op: "open", family: 0, named: 0, outcome: "ok", admitted: Set(), epoch: 0, pending: 0, stale: true,
  }
  action start = all { model' = Model::opened, trace' = observe(Model::opened, opening) }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val after = if (o.op == "refresh") Model::refreshed(model, o.family)
      else if (o.op == "end") Model::endedFamily(model, o.family)
      else if (o.op == "publish") Model::published(model)
      else if (o.op == "publishPaged") Model::publishedPaged(model, 2)
      else if (o.op == "deliver") Model::delivered(model, model.sent.filter(d => d.epoch == o.named and d.page == o.family).getOnlyElement())
      else if (o.op == "advance") Model::advanced(model)
      else if (o.op == "partition") Model::partition(model)
      else Model::heal(model)
    all { o.op != "deliver" or not(model.partitioned), model' = after, trace' = observe(after, o) }
  }
  def matches(o: State): bool = trace == o and Model::federatedSafe(model)
}
