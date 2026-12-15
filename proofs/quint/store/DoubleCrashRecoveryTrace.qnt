// Replays what the real store reported through the recovery model.
//
// `recovery.itf.json` and `deferred.itf.json` are the traces the worth-store suite records from
// `worth_store::Store` on a crashing `RamDisk`
// (crates/worth-store/tests/suite/formal_vectors.rs fails if the store's behaviour
// no longer produces it). Each state is one public operation and what it returned:
// a commit's stamp and the number of durable receipts so far, or a reopen's epoch
// and recovered record count.
//
// Assumptions & Code-Path Map
//
// System guarantee: the real store's commit stamps, durable receipt counts
// and reopen epochs are a run of `DoubleCrashRecovery` with the production
// parameters, satisfying `Safe` in every replayed state.
// Assumptions: a reopen is a power loss (`RamDisk::crash` keeps exactly the
// synced prefix) followed by the whole recovery sequence (`reopened`); a
// "strict" commit is an append, a full sync, manifest publication and a receipt (a
// `Durability::StrictFullSync` commit); a "memory" commit is an append only.
// Modeled Rust paths: crates/worth-store/src/store.rs (Store::open,
// Store::commit, Store::make_durable), crates/worth-store/src/recovery/mod.rs
// (reserve), crates/worth-store/src/manifest/reserve.rs (a clean image's
// reservation on its first write), crates/worth-store/src/recovery/scan.rs,
// crates/worth-store/src/wal/group_commit.rs,
// crates/worth-store/src/checkpoint.rs. The trace ends by damaging the penultimate
// fixed-size frame. Only memory records can be unwritten.
// Unmodeled Rust paths: crashes in the middle of recovery (covered by the
// model, not the recorded trace), torn frames, barrier tiers, checkpoint retirement
// (checkpoint.itf.json replays those through UnifiedCheckpointTrace).
module DoubleCrashRecoveryTrace {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "none").*
    from "./DoubleCrashRecovery"

  type Observation = { op: str, epoch: int, lsn: int, receipts: int,
    cut: int, covered: int, synced: int, readable: int, refused: bool }

  // A power loss and the whole recovery sequence.
  pure def reopened(st: State): State = served(reserved(settled(crashed(st, st.synced))))

  pure def strict(st: State): State = {
    val written = synced(appended(st))
    minted(published(written), length(written.log) - 1)
  }

  // The first write of a deferred reader runs the whole recovery sequence.
  pure def writer(st: State): State =
    if (st.phase == "reading") served(reserved(settled(st))) else st

  action start = s' = reopened(initial)

  action replay(o: Observation): bool =
    if (o.op == "read") all {
      clean(crashed(s, s.synced)), s' = deferred(crashed(s, s.synced))
    }
    else if (o.op == "seal") s' = checkpointed(s, length(s.log))
    else if (o.op == "memory") s' = appended(writer(s))
    else if (o.op == "strict" or o.op == "upgrade") s' = strict(writer(s))
    else if (o.op == "checkpoint") s' = checkpointed(s, 0)
    else if (o.op == "damage") all {
      length(s.log) >= 2, length(s.log) - 2 < s.covered,
      s' = refused(damaged(s, length(s.log) - 2))
    }
    else all { o.op == "reopen", s' = reopened(s) }

  def matches(o: Observation): bool = and {
    s.epoch == o.epoch,
    s.cut == o.cut,
    s.covered == o.covered,
    s.synced == o.synced,
    (if (s.damage < 0) s.synced else readable(s)) == o.readable,
    (s.phase == "refused") == o.refused,
    s.receipts.size() == o.receipts,
    if (o.op == "reopen" or o.op == "read") length(s.log) == o.lsn
    else s.log[length(s.log) - 1] == { epoch: o.epoch, lsn: o.lsn },
    Safe,
  }
}
