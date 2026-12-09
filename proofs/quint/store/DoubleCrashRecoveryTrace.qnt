// Replays what the real store reported through the recovery model.
//
// `recovery.itf.json` is the trace the worth-store suite records from
// `worth_store::Store` on a crashing `RamDisk` (tests/suite/formal_vectors.rs
// fails if the store's behaviour no longer produces it). Each state is one
// public operation and what it returned: a commit's stamp and the number of
// durable receipts so far, or a reopen's epoch and recovered record count.
//
// Assumptions & Code-Path Map
//
// System guarantee: the real store's commit stamps, durable receipt counts
// and reopen epochs are a run of `DoubleCrashRecovery` with the production
// parameters, satisfying `Safe` in every replayed state.
// Assumptions: a reopen is a power loss (`RamDisk::crash` keeps exactly the
// synced prefix) followed by the whole recovery sequence (`reopened`); a
// "strict" commit is an append, a full sync and a receipt (a
// `Durability::StrictFullSync` commit); a "memory" commit is an append only.
// Modeled Rust paths: crates/worth-store/src/store.rs (Store::open,
// Store::commit), recovery/mod.rs (recover), wal/group_commit.rs.
// Unmodeled Rust paths: crashes in the middle of recovery (covered by the
// model, not the recorded trace), torn frames, barrier tiers, checkpoints
// (checkpoint.itf.json replays those through UnifiedCheckpointTrace).
module DoubleCrashRecoveryTrace {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, MINT_AFTER_SYNC = true).*
    from "./DoubleCrashRecovery"

  type Observation = { op: str, epoch: int, lsn: int, receipts: int }

  // A power loss and the whole recovery sequence.
  pure def reopened(st: State): State = served(reserved(settled(crashed(st, st.synced))))

  pure def strict(st: State): State = {
    val written = synced(appended(st))
    minted(written, length(written.log) - 1)
  }

  action start = s' = reopened(initial)

  action replay(o: Observation): bool =
    if (o.op == "memory") s' = appended(s)
    else if (o.op == "strict") s' = strict(s)
    else s' = reopened(s)

  def matches(o: Observation): bool = and {
    s.epoch == o.epoch,
    s.receipts.size() == o.receipts,
    if (o.op == "reopen") length(s.log) == o.lsn
    else s.log[length(s.log) - 1] == { epoch: o.epoch, lsn: o.lsn },
    Safe,
  }
}
