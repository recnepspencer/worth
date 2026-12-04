// proof-mirror: crates/worth-relational-publication/src/authority/commit/preparation/input_residency.rs:71-90 sha256:75201057940db6817a6b721f5652b9639f925a9eb0f2d4926ff85cc6282dc533
// proof-mirror: crates/worth-relational-durability/src/storage/residency/region_load/layered/page_edit.rs:98-105 sha256:25fa23aad448065848b0a7c2e994e3a9fa4a1c3c834d9fa50f158e3e3358611a
// proof-mirror: crates/worth-relational-storage/src/storage/residency/region_image/history_incidence.rs:69-121 sha256:ce69906334930a22490fe5d399b8d9be95e58017a32ee638abd54ab51c555e15
// proof-mirror: crates/worth-relational-durability/src/storage/residency/region_load/layered/chunk_recipe.rs:103-109 sha256:91fffa6743368eb2b8cab5cf6bc4d29d7b663bd9642f0efcd83a6f972cc6ff20
// proof-mirror: crates/worth-relational-branch/src/visibility/materialization/read_records/projection/residency.rs:19-57 sha256:fcd0df4285e09452b7db7e1da85aeebe05b1d1ae2aa2c7ad342b0f87e262d482

use vstd::prelude::*;

verus! {

struct Relation {
    source: int,
    target: int,
    label: int,
}

spec fn incident(row: Option<Relation>, incoming: bool, entity: int) -> bool {
    match row {
        Some(relation) => if incoming { relation.target == entity } else { relation.source == entity },
        None => false,
    }
}

spec fn replace(rows: Map<int, Relation>, key: int, row: Option<Relation>) -> Map<int, Relation> {
    match row {
        Some(relation) => rows.insert(key, relation),
        None => rows.remove(key),
    }
}

spec fn lookup(rows: Map<int, Relation>, key: int) -> Option<Relation> {
    if rows.contains_key(key) { Some(rows[key]) } else { None }
}

spec fn scan(rows: Map<int, Relation>) -> ISet<(bool, int, int)> {
    ISet::new(|coordinate: (bool, int, int)|
        incident(lookup(rows, coordinate.2), coordinate.0, coordinate.1))
}

spec fn reseal(
    buckets: ISet<(bool, int, int)>,
    before: Map<int, Relation>,
    key: int,
    row: Option<Relation>,
) -> ISet<(bool, int, int)> {
    ISet::new(|coordinate: (bool, int, int)|
        if coordinate.2 == key &&
            (incident(lookup(before, key), coordinate.0, coordinate.1) ||
                incident(row, coordinate.0, coordinate.1))
        {
            incident(row, coordinate.0, coordinate.1)
        } else {
            buckets.contains(coordinate)
        })
}

proof fn replace_lookup(
    before: Map<int, Relation>, edited: int, row: Option<Relation>, query: int,
)
    ensures lookup(replace(before, edited, row), query) ==
        (if query == edited { row } else { lookup(before, query) }),
{
    match row {
        Some(_) => {},
        None => {},
    }
}

proof fn resealed_pages_match_hydrated(
    before: Map<int, Relation>,
    buckets: ISet<(bool, int, int)>,
    edited: int,
    row: Option<Relation>,
)
    requires buckets =~= scan(before),
    ensures reseal(buckets, before, edited, row) =~= scan(replace(before, edited, row)),
{
    assert forall|coordinate: (bool, int, int)|
        #[trigger] reseal(buckets, before, edited, row).contains(coordinate) ==
        scan(replace(before, edited, row)).contains(coordinate) by {
        replace_lookup(before, edited, row, coordinate.2);
        assert(buckets.contains(coordinate) == scan(before).contains(coordinate));
    }
}

spec fn keep_outgoing_on_delete(
    buckets: ISet<(bool, int, int)>,
    before: Map<int, Relation>,
    key: int,
) -> ISet<(bool, int, int)> {
    ISet::new(|coordinate: (bool, int, int)|
        if coordinate.0 {
            reseal(buckets, before, key, None).contains(coordinate)
        } else {
            buckets.contains(coordinate)
        })
}

proof fn retirement_mutant_stale_outgoing()
{
    let before = Map::<int, Relation>::empty().insert(6, Relation { source: 3, target: 14, label: 8 });
    let coordinate = (false, 3int, 6int);
    replace_lookup(before, 6, None, 6);
    assert(keep_outgoing_on_delete(scan(before), before, 6).contains(coordinate));
    assert(!scan(replace(before, 6, None)).contains(coordinate));
}

} // verus!
