// proof-mirror: crates/worth-relational-publication/src/authority/commit/preparation/input_residency.rs:71-90 sha256:75201057940db6817a6b721f5652b9639f925a9eb0f2d4926ff85cc6282dc533
// proof-mirror: crates/worth-relational-durability/src/storage/residency/region_load/layered/page_edit.rs:98-105 sha256:25fa23aad448065848b0a7c2e994e3a9fa4a1c3c834d9fa50f158e3e3358611a
// proof-mirror: crates/worth-relational-storage/src/storage/residency/region_image/history_incidence.rs:69-121 sha256:ce69906334930a22490fe5d399b8d9be95e58017a32ee638abd54ab51c555e15
// proof-mirror: crates/worth-relational-durability/src/storage/residency/region_load/layered/chunk_recipe.rs:103-109 sha256:91fffa6743368eb2b8cab5cf6bc4d29d7b663bd9642f0efcd83a6f972cc6ff20
// proof-mirror: crates/worth-relational-branch/src/visibility/materialization/read_records/projection/residency.rs:19-57 sha256:fcd0df4285e09452b7db7e1da85aeebe05b1d1ae2aa2c7ad342b0f87e262d482

module SparseRelationPages {
  const KEEP_OUTGOING_ON_DELETE: bool

  type Edge = { source: int, target: int, label: int }
  type State = {
    operation: str,
    relation: int,
    source: int,
    target: int,
    input: int,
    row: int,
    outgoing: bool,
    incoming: bool,
  }

  var rows: int -> Edge
  var outgoing: Set[(int, int)]
  var incoming: Set[(int, int)]
  var sealedRows: int -> Edge
  var sealedOutgoing: Set[(int, int)]
  var sealedIncoming: Set[(int, int)]

  action init = all {
    rows' = Map(),
    outgoing' = Set(),
    incoming' = Set(),
    sealedRows' = Map(),
    sealedOutgoing' = Set(),
    sealedIncoming' = Set(),
  }

  action seal(updated: int -> Edge, out: Set[(int, int)], inc: Set[(int, int)]): bool = all {
    rows' = updated,
    outgoing' = out,
    incoming' = inc,
    sealedRows' = updated,
    sealedOutgoing' = out,
    sealedIncoming' = inc,
  }

  action insert(id: int, source: int, target: int, label: int): bool = all {
    not(rows.keys().contains(id)),
    seal(rows.put(id, { source: source, target: target, label: label }),
      outgoing.union(Set((source, id))), incoming.union(Set((target, id)))),
  }

  action update(id: int, label: int): bool = all {
    rows.keys().contains(id),
    seal(rows.put(id, rows.get(id).with("label", label)), outgoing, incoming),
  }

  action delete(id: int): bool = all {
    rows.keys().contains(id),
    seal(rows.keys().exclude(Set(id)).mapBy(key => rows.get(key)),
      if (KEEP_OUTGOING_ON_DELETE) outgoing
      else outgoing.exclude(Set((rows.get(id).source, id))),
      incoming.exclude(Set((rows.get(id).target, id)))),
  }

  action reopen = all {
    rows' = sealedRows,
    outgoing' = sealedOutgoing,
    incoming' = sealedIncoming,
    sealedRows' = sealedRows,
    sealedOutgoing' = sealedOutgoing,
    sealedIncoming' = sealedIncoming,
  }

  def ExactIncidence = all {
    outgoing == rows.keys().map(id => (rows.get(id).source, id)),
    incoming == rows.keys().map(id => (rows.get(id).target, id)),
  }

  action step = {
    nondet id = Set(0, 1).oneOf()
    nondet source = Set(3, 4).oneOf()
    nondet target = Set(33, 34).oneOf()
    nondet label = Set(8, 9).oneOf()
    any {
      insert(id, source, target, label),
      update(id, label),
      delete(id),
      reopen,
    }
  }

  action advance(s: State): bool = {
    if (s.operation == "insert") insert(s.relation, s.source, s.target, s.input)
    else if (s.operation == "update") update(s.relation, s.input)
    else if (s.operation == "delete") delete(s.relation)
    else all { s.operation == "reopen", reopen }
  }

  def agrees(s: State): bool = all {
    ExactIncidence,
    (if (rows.keys().contains(s.relation)) rows.get(s.relation).label else -1) == s.row,
    outgoing.contains((s.source, s.relation)) == s.outgoing,
    incoming.contains((s.target, s.relation)) == s.incoming,
  }
}
