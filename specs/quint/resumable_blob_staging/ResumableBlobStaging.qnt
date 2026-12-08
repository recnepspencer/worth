// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/blobs/resumable/mod.rs:190-231 sha256:7c815ae0cd0e4a54c7fd588b588a871865cb13b35d4b691601a9ddb1c874fc95
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/blobs/resumable/mod.rs:317-335 sha256:d0b5d110907459cc57bbc90264283b3dbc4212658df923e6dc85cb75b2caacb8
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/blobs/resumable/manifest.rs:105-125 sha256:120d8f408f8683ca39034a506e5f5f3ae78c0fc4163180a7070dd235d5d8bd31
module ResumableBlobStaging {
  const TRUST_FOREIGN: bool
  const ADVANCE_WITHOUT_SEGMENT: bool

  // Physical stores contain the selected prefix and possibly one extra
  // segment. The manifest alone chooses which prefix HEAD reports.
  type State = {
    phase: str,
    tick: int,
    owner: int,
    worker: int,
    settledBy: int,
    count: int,
    media: Set[int],
  }

  var s: State
  val principals = Set(1, 2)

  action init = s' = {
    phase: "missing", tick: 0, owner: 0, worker: 0,
    settledBy: 0, count: 0, media: Set(),
  }

  action create(actor) = all {
    s.phase == "missing",
    s' = { ...s, phase: "ready", tick: 0, owner: actor, settledBy: 0 },
  }

  action claim(actor, token, offset) = all {
    s.phase == "ready", s.worker == 0, s.tick < 2, s.count < 3,
    token, actor == s.owner or TRUST_FOREIGN, offset == s.count,
    s' = { ...s, worker: actor },
  }

  action persist = all {
    s.worker != 0,
    s' = { ...s, media: s.media.union(Set(s.count)) },
  }

  action selectOffset = all {
    s.worker != 0,
    ADVANCE_WITHOUT_SEGMENT or s.media.contains(s.count),
    s' = { ...s, count: s.count + 1, settledBy: s.worker, worker: 0 },
  }

  // Restart releases only live exclusivity. Both the selected offset and
  // a just-published segment survive, independently of the HTTP response.
  action disconnect = s' = { ...s, worker: 0 }

  action beginDeletion(actor, token) = all {
    s.phase == "ready", s.worker == 0,
    s.tick >= 2 or (actor == s.owner and token),
    s' = { ...s, phase: "deleting" },
  }

  action deleteSegment(index) = all {
    s.phase == "deleting", s.media.contains(index),
    s' = { ...s, media: s.media.exclude(Set(index)) },
  }

  action removeManifest = all {
    s.phase == "deleting", s.media.size() == 0,
    s' = { ...s, phase: "missing", count: 0, owner: 0, settledBy: 0 },
  }

  action step = {
    nondet actor = principals.oneOf()
    nondet token = Set(true, false).oneOf()
    nondet offset = Set(0, 1, 2, 3).oneOf()
    any {
      create(actor), claim(actor, token, offset), persist, selectOffset, disconnect,
      beginDeletion(actor, token), deleteSegment(offset), removeManifest,
      all { s.tick < 2, s' = { ...s, tick: s.tick + 1 } },
    }
  }

  val Custody = s.settledBy == 0 or s.settledBy == s.owner
  val DurableOffset = s.phase != "ready" or
    Set(0, 1, 2).forall(index => index >= s.count or s.media.contains(index))
  val CleanRemoval = s.phase != "missing" or s.media.size() == 0
  val UnselectedSegmentAfterDisconnect =
    s.phase == "ready" and s.worker == 0 and s.count == 0 and s.media.contains(0)
  val Safety = Custody and DurableOffset and CleanRemoval
}

module ResumableBlobStagingChecked {
  import ResumableBlobStaging(TRUST_FOREIGN = false, ADVANCE_WITHOUT_SEGMENT = false).*
}

module ForeignAppend {
  import ResumableBlobStaging(TRUST_FOREIGN = true, ADVANCE_WITHOUT_SEGMENT = false).*
}

module OffsetBeforeMedia {
  import ResumableBlobStaging(TRUST_FOREIGN = false, ADVANCE_WITHOUT_SEGMENT = true).*
}
