//! A merge can emit a proposal that neither parent has ever indexed.
use super::fixture::{config, principal, Ordinal, OWNER};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, BranchProtection, EntityRef, RebacPolicy, SpatialBox,
    WorthEntity, WorthIndex, WorthProducer, WorthReads,
};
use worth_query_host::{Acted, Run, MAIN};
use worth_query_open::{ProducerReads, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "example.definition")]
pub struct Definition {
    pub active: bool,
}

#[derive(WorthEntity)]
#[worth(name="example.contribution", disclosed_with=Definition)]
pub struct Contribution {
    pub definition: EntityRef<Definition>,
    pub left: bool,
}

#[derive(WorthEntity)]
#[worth(name="example.proposal", disclosed_with=Definition, via=definition, local_key=Ordinal)]
pub struct Proposal {
    pub definition: EntityRef<Definition>,
    pub posting: i64,
    pub group: u64,
    pub area: SpatialBox<2>,
    pub tags: std::collections::BTreeSet<i64>,
}

#[derive(WorthIndex)]
#[worth(name="example.intervals", on=Proposal, interval(posting,posting))]
pub struct Intervals;
#[derive(WorthIndex)]
#[worth(name="example.starts", on=Proposal, ordered(posting,group))]
pub struct Starts;
#[derive(WorthIndex)]
#[worth(name="example.areas", on=Proposal, spatial(group; area))]
pub struct Areas;
#[derive(WorthIndex)]
#[worth(name="example.positions", on=Proposal, ordered(posting))]
pub struct Positions;
#[derive(WorthIndex)]
#[worth(name="example.tags", on=Proposal, each(tags))]
pub struct Tags;

#[derive(WorthProducer)]
#[worth(name="example.scatter", subject=Contribution, output=bool,
        reads(Contribution::{DEFINITION, LEFT}, Definition::ACTIVE), emits(Proposal))]
pub struct Scatter;
/// How a proposal finds the proposals that share its bucket.
#[derive(WorthReads)]
#[worth(reads(Proposal::{AREA, DEFINITION, POSTING}),
        probes(Intervals, Starts, Areas, Positions, Tags))]
pub struct Peers;
#[derive(WorthProducer)]
#[worth(name="example.shared", subject=Proposal, output=bool, reads(Proposal::POSTING), includes(Peers))]
pub struct Shared;
#[derive(WorthProducer)]
#[worth(name="example.agreement", subject=Proposal, output=bool, includes(Peers), uses(Shared))]
pub struct Agreement;
#[worth_query_host::action(name = "example.contribute", writes(Contribution, Definition))]
pub fn contribute(
    d: &mut worth_query_host::Draft<'_, Buckets, Contribute>,
    definition: EntityRef<Definition>,
    left: bool,
) -> Result<EntityRef<Contribution>, worth_query_host::Error> {
    if left {
        d.set(definition, Definition::ACTIVE, true)?;
    }
    d.insert(Contribution { definition, left })
}

// Its footprint enables preview filtering even though this table is empty.
#[derive(WorthEntity)]
#[worth(name="example.other", disclosed_with=Definition)]
pub struct Other {
    pub definition: EntityRef<Definition>,
    pub rank: u64,
}
#[derive(WorthProducer)]
#[worth(name="example.extra", subject=Other, output=u64, reads(Other::RANK),
        rank=Other::RANK, owner=Other::DEFINITION)]
pub struct Extra;

#[worth_query_host::action(name = "buckets.insert_definition", writes(Definition))]
pub fn insert_definition(
    d: &mut worth_query_host::Draft<'_, Buckets, InsertDefinition>,
    scope: Option<u64>,
    active: bool,
) -> Result<worth_query_decl::EntityRef<Definition>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Definition { active }),
        None => d.insert(Definition { active }),
    }
}

worth_program! {
    pub struct Buckets;
    name:"buckets",



    declare: [Intervals,Starts,Areas,Positions,Tags, Other,Contribution,Definition,Proposal, Extra,Scatter,Shared,Agreement, Contribute, InsertDefinition],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Copy)]
enum Probe {
    Interval,
    Ordered,
    Spatial,
    Position,
    Tag,
}

fn review(probe: Probe) {
    let peers = move |r: &mut ProducerReads<'_, Peers>, id: EntityRef<Proposal>| {
        let owner = r.read_field(id, Proposal::DEFINITION)?;
        let posting = r.read_field(id, Proposal::POSTING)?;
        match probe {
            Probe::Interval => r.probe::<Intervals>(owner, posting),
            Probe::Ordered => {
                r.probe::<Starts>(owner, worth_query_host::OrderedProbe::pred((posting, 2)))
            }
            Probe::Position => {
                r.probe::<Positions>(owner, worth_query_host::OrderedProbe::pred(posting + 1))
            }
            Probe::Tag => r.probe::<Tags>(owner, worth_query_host::SetProbe::Exact(posting)),
            Probe::Spatial => {
                let area = r.read_field(id, Proposal::AREA)?;
                r.probe::<Areas>(owner, (1u64, area))
            }
        }
    };
    let calls = Arc::new(Mutex::new(Vec::new()));
    let runs = calls.clone();
    let disk = RamDisk::new();
    let home = worth_query_open::HomeBuilder::<Buckets>::new(RamMedia::new(&disk), config())
        .bind_footprint(Other::RANK, 1, |rank| {
            worth_query_decl::lowering::Footprint::Keys(vec![rank])
        })
        .bind_producer::<Extra>(|r, id| Ok(r.read_field(id, Other::RANK)?))
        .bind_row_producer::<Scatter>(|r, id, rows| {
            let left = r.read_field(id, Contribution::LEFT)?;
            let def = r.read_field(id, Contribution::DEFINITION)?;
            // The right proposal moves from 9 to 7 only when both edits meet.
            let posting = if left || r.read_field(def, Definition::ACTIVE)? {
                7
            } else {
                9
            };
            // The left contribution also owns a disjoint bucket at 11.
            for p in std::iter::once(posting).chain(left.then_some(11)) {
                let x = f64::from(p);
                let area = SpatialBox::new([x, 0.0], [x + 0.25, 1.0]).unwrap();
                let posting = i64::from(p);
                rows.put(
                    Ordinal(posting),
                    NewProposal {
                        posting,
                        group: 1,
                        tags: [posting].into(),
                        area,
                    },
                )?;
            }
            Ok(true)
        })
        .bind_producer::<Shared>(move |r, id| {
            let shared = peers(&mut r.scoped(), id)?.len() > 1;
            let posting = r.read_field(id, Proposal::POSTING)?;
            runs.lock().unwrap().push((posting, shared));
            Ok(shared)
        })
        .bind_producer::<Agreement>(move |r, id| {
            let members = peers(&mut r.scoped(), id)?;
            for &peer in &members {
                assert_eq!(
                    r.output::<Shared>(peer)?,
                    Some(members.len() > 1),
                    "all members must agree on the current bucket"
                );
            }
            Ok(true)
        })
        .open()
        .unwrap()
        .0;
    let actor = home.session(principal(&home, "author", OWNER)).unwrap();
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(MAIN, BranchProtection::open())
        .unwrap();
    let (definition, _) = actor
        .act(Run::fresh(InsertDefinition {
            scope: None,
            active: false,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let source = actor.branches().create("other").unwrap();
    for (branch, left) in [(MAIN, true), (source, false)] {
        actor.branches().switch(branch).unwrap();
        actor
            .act(Run::fresh(Contribute { definition, left }))
            .and_then(Acted::executed)
            .unwrap();
    }
    actor.branches().switch(MAIN).unwrap();
    assert!(calls.lock().unwrap().contains(&(11, false)));
    calls.lock().unwrap().clear();
    let plan = actor
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert!(plan.conflicts().is_empty());
    let calls = calls.lock().unwrap();
    assert!(calls.contains(&(7, true)), "the merge must see both peers");
    assert!(
        !calls.iter().any(|&(p, _)| p == 11),
        "an unchanged bucket must reuse its answer"
    );
}

#[test]
fn new_interval_peer_invalidates_an_existing_reader_during_merge_review() {
    review(Probe::Interval);
}

#[test]
fn new_ordered_tie_invalidates_an_existing_reader_during_merge_review() {
    review(Probe::Ordered);
}

#[test]
fn new_spatial_overlap_invalidates_an_existing_reader_during_merge_review() {
    review(Probe::Spatial);
}

#[test]
fn direct_ordered_keys_track_new_ties_during_merge_review() {
    review(Probe::Position);
}

#[test]
fn multikey_postings_track_new_peers_during_merge_review() {
    review(Probe::Tag);
}
