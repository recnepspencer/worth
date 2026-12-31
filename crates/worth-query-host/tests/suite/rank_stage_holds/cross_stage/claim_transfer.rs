//! A current layout can still relinquish its stud when an earlier raise
//! publishes into its empty probe. Neither rank 1 input is edited.
use super::quint_traces::Observation;
use super::*;
use worth_query_decl::EntityId;
use worth_query_host::{Error, ProducerDefect, Session, SnapshotRead};

#[derive(WorthSchema)]
#[worth(entity="assembly.stud",disclosed_with=Frame,via=frame,emitted_key=PlanKey)]
pub struct Stud {
    pub frame: EntityRef<Frame>,
    pub position: u64,
}

#[derive(WorthQuery)]
#[worth(query="assembly.studs",from=Stud,public,order_by(position))]
pub struct Studs;

#[derive(WorthProducer)]
#[worth(producer="assembly.layout", subject = Member, output=u64, names(AssemblyNames), emits(Stud,Bears), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{AFTER, BIAS, FRAME, HOST, PLAN, POSITION}, Stud::FRAME), reads_earlier(Peg::LENGTH), probes_earlier(Lengths))]
pub struct Layout;

/// The studs a member's layout currently emits.
#[derive(WorthSchema)]
#[worth(relation = "assembly.bears", from = Member, to = Stud)]
pub struct Bears;

#[derive(WorthProducer)]
#[worth(producer="assembly.raise", subject = Member, output=u64, emits(Peg), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{BIAS, PEGS, POSITION}, Stud::POSITION, Peg::FRAME))]
pub struct Raise;

/// An authored tie to a derived peg. It outlives edits only with the peg.
#[derive(WorthSchema)]
#[worth(relation = "assembly.tether", from = Frame, to = Peg, on_delete = detach)]
pub struct Tether;

#[derive(WorthAction)]
#[worth(action = "assembly.edit", writes(Frame, Member, Tether))]
pub struct Edit {}

#[derive(WorthNamingScheme)]
#[worth(scheme="assembly.stud_names", entity=Stud, role=Role, split(Side=Side))]
pub struct AssemblyNames;

worth_program! {
    pub struct Assembly;
    name:"assembly.frame",
    entities:[Frame,Member,Stud,Peg],
    relations:[Tether,Bears],
    indexes:[Lengths],
    actions:[Edit],
    producers:[Layout,Raise],
    queries:[Studs,Pegs],
    naming:[AssemblyNames],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Every order of an origin, an arrival and another sibling.
const RANKS: [[u64; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

#[test]
fn an_earlier_raise_can_wake_the_later_holder_to_release_its_key() {
    move_peg(4);
}

#[test]
fn a_contest_is_final_only_after_the_earlier_raise_misses_the_probe() {
    move_peg(5);
}

pub(super) fn move_peg(length: u64) -> Observation {
    let trace = Arc::new(Mutex::new(Vec::new()));
    let layouts = trace.clone();
    let raises = trace.clone();
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Layout>(move |r, id, rows| {
            let position = r.field(id, Member::POSITION)?;
            let claims = if position == 0 {
                r.field(id, Member::BIAS)? != 3
            } else {
                let frame = r.field(id, Member::FRAME)?;
                !has_peg(r, frame, 4)?
            };
            layouts.lock().unwrap().push(("layout", position));
            if claims {
                rows.put(PlanKey::word("s"), NewStud { position })?;
            }
            Ok(position)
        })
        .produce_rows::<Raise>(move |r, id, rows| {
            if r.field(id, Member::POSITION)? == 0 {
                let length = r.field(id, Member::BIAS)?;
                raises.lock().unwrap().push(("raise", length));
                rows.put(
                    PlanKey::word("p"),
                    NewPeg {
                        key: text("p"),
                        length,
                    },
                )?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (first, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            let member = |position| Member {
                frame,
                position,
                plan: text(""),
                pegs: text(""),
                host: None,
                after: None,
                bias: 3,
            };
            let first = d.insert(member(0))?;
            d.insert(member(1))?;
            Ok(first)
        })
        .and_then(Acted::executed)
        .unwrap();
    let standing = || {
        let pin = s.pin().unwrap();
        let studs = pin.query(Studs).unwrap();
        let pegs = pin.query(Pegs).unwrap();
        assert_eq!((studs.rows().len(), pegs.rows().len()), (1, 1));
        (
            pin.get(studs.rows()[0].id().unwrap())
                .unwrap()
                .unwrap()
                .position,
            pin.get(pegs.rows()[0].id().unwrap())
                .unwrap()
                .unwrap()
                .length,
        )
    };
    assert_eq!(standing(), (1, 3));
    let head = s.pin().unwrap().commit();
    trace.lock().unwrap().clear();
    let result = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(first, Member::BIAS, length)
        })
        .and_then(Acted::executed);
    // Discovery can repeat a callback. Check the stage transitions,
    // including the raise before a real refusal.
    let mut events = trace.lock().unwrap();
    events.dedup();
    let contested = matches!(result, Err(Error::ContestedKey { .. }));
    if length == 4 {
        result.unwrap();
        assert_eq!(standing(), (0, 4));
        assert_eq!(*events, [("layout", 0), ("raise", 4), ("layout", 1)]);
    } else {
        assert!(
            matches!(result,Err(Error::ContestedKey{row:"assembly.stud",subject}) if subject == first.id())
        );
        assert_eq!(s.pin().unwrap().commit(), head);
        assert_eq!(standing(), (1, 3));
        assert_eq!(*events, [("layout", 0), ("raise", 5)]);
    }
    let pin = s.pin().unwrap();
    let studs = pin.query(Studs).unwrap();
    let stud = pin.get(studs.rows()[0].id().unwrap()).unwrap().unwrap();
    Observation {
        callbacks: events.iter().map(|&(name, _)| name).collect(),
        contested,
        changed: pin.commit() != head,
        holders: studs.rows().len(),
        position: stud.position,
        notes: 0,
        bookmarks: 0,
        bound: stud.frame == pin.get(first).unwrap().unwrap().frame,
    }
}

#[test]
fn a_later_rank_can_refill_an_earlier_ranks_split_parent() {
    ranked_refill(false);
}

#[test]
fn a_later_rank_can_refill_the_old_key_of_a_moved_birth() {
    ranked_refill(true);
}

fn ranked_refill(move_birth: bool) {
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Layout>(move |r, id, rows| {
            let rank = r.field(id, Member::POSITION)?;
            let step = r.field(id, Member::BIAS)?;
            let parent = PlanKey::word("parent");
            match (rank, step) {
                (0, 0) => {
                    let row = rows.put(parent, NewStud { position: 0 })?;
                    rows.name(row, NamePlan::birth::<AssemblyNames>(&parent))?;
                }
                (0, 1) if move_birth => {
                    let row = rows.put(PlanKey::word("moved"), NewStud { position: 1 })?;
                    rows.name(row, NamePlan::birth::<AssemblyNames>(&parent))?;
                }
                (0, 1) => {
                    for (index, key) in [(1, "left"), (2, "right")] {
                        let row = rows.put(PlanKey::word(key), NewStud { position: index })?;
                        rows.name(
                            row,
                            NamePlan::split::<AssemblyNames, _>(parent, Role::Side, Side { index }),
                        )?;
                    }
                }
                (1, 1) => {
                    rows.put(parent, NewStud { position: 0 })?;
                }
                _ => {}
            }
            Ok(step)
        })
        .produce_rows::<Raise>(|_, _, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (members, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            let member = |position| Member {
                frame,
                position,
                plan: text(""),
                pegs: text(""),
                host: None,
                after: None,
                bias: 0,
            };
            Ok([d.insert(member(0))?, d.insert(member(1))?])
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = s.pin().unwrap();
    let parent = before.query(Studs).unwrap().rows()[0].id().unwrap();
    let name = before.name_of(parent.id()).unwrap().unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        for member in members {
            d.set(member, Member::BIAS, 1)?;
        }
        Ok(())
    })
    .and_then(Acted::executed)
    .unwrap();
    let after = s.pin().unwrap();
    let studs = after.query(Studs).unwrap();
    assert_eq!(studs.rows().len(), if move_birth { 2 } else { 3 });
    for (i, row) in studs.rows().iter().enumerate() {
        let id = row.id().unwrap();
        assert_ne!(id, parent);
        let held = after.name_of(id.id()).unwrap();
        assert_eq!(held.is_some(), i != 0);
        if move_birth && i == 1 {
            assert_eq!(held, Some(name));
        }
    }
}

// The producer reads only its subject. The shared footprint serializes
// the two ranks, so the first name plan must outlive its publication wave.
mod separate_waves {
    use super::super::ranked_targets::{Edit, Member};
    use super::*;

    #[derive(WorthProducer)]
    #[worth(producer="assembly.mount", subject = Member, output=u64, emits(Stud), rank=Member::POSITION, owner=Member::FRAME, reads(Member::{BIAS, POSITION}))]
    pub struct Mount;

    /// An authored tie to a derived stud. It outlives edits only with it.
    #[derive(WorthSchema)]
    #[worth(relation = "assembly.stay", from = Frame, to = Stud, on_delete = detach)]
    pub struct Stay;

    #[derive(WorthAction)]
    #[worth(action = "assembly.brace", writes(Stay))]
    pub struct Brace {}

    worth_program! {
        pub struct Mounting;
        name:"assembly.mounting",
        entities:[Frame,Member,Stud],
        relations:[Stay],
        actions:[Edit,Brace],
        producers:[Mount],
        queries:[Studs],
        naming:[AssemblyNames],
        authorization:BranchAuthorization::all_from(RebacPolicy::new()),
    }

    mod lineage {
        use super::*;

        #[derive(Clone, Copy)]
        enum Order {
            Earlier,
            Later,
            Together,
            LoanBeforeSupplier,
            ReleaseBeforeSupplier,
        }
        use Order::{Earlier, Later, LoanBeforeSupplier, ReleaseBeforeSupplier, Together};

        const SPLIT: &str = "k:1<q#1 n:2<q#2";
        const MERGE: &str = "k:1<a+b";

        #[test]
        fn earlier_split_cannot_borrow_unrelated_sides() {
            exchange(Earlier, "q:3=old", SPLIT, "p:4=new", "k:1<p#1 n:2<p#2");
        }

        #[test]
        fn later_split_cannot_take_unrelated_sides() {
            exchange(Later, "q:3=old", SPLIT, "p:4=new", "k:1<p#1 n:2<p#2");
        }

        #[test]
        fn a_third_subject_supplies_the_new_split_parent() {
            exchange(Together, "q:3=old", SPLIT, "p:4=new", "k:1<p#1 n:2<p#2");
        }

        #[test]
        fn a_reused_split_parent_key_still_consumes_the_new_life() {
            exchange(Together, "q:3=old", SPLIT, "q:4=new", SPLIT);
        }

        #[test]
        fn earlier_merge_cannot_borrow_an_unrelated_merge() {
            exchange(Earlier, "a:3=a b:4=b", MERGE, "c:5=c d:6=d", "k:1<c+d");
        }

        #[test]
        fn later_merge_cannot_take_an_unrelated_merge() {
            exchange(Later, "a:3=a b:4=b", MERGE, "c:5=c d:6=d", "k:1<c+d");
        }

        #[test]
        fn a_third_subject_supplies_the_new_merge_parents() {
            exchange(Together, "a:3=a b:4=b", MERGE, "c:5=c d:6=d", "k:1<c+d");
        }

        #[test]
        fn reused_merge_keys_still_consume_the_new_lives() {
            exchange(Together, "a:3=a b:4=b", MERGE, "a:5=c b:6=d", MERGE);
        }

        #[test]
        fn split_loan_waits_for_the_last_rank_to_release_the_parent() {
            exchange(LoanBeforeSupplier, "q:3=old", SPLIT, "q:4=new", SPLIT);
        }

        #[test]
        fn released_sides_wait_for_the_last_rank_to_release_the_parent() {
            exchange(ReleaseBeforeSupplier, "q:3=old", SPLIT, "q:4=new", SPLIT);
        }

        #[test]
        fn merge_loan_waits_for_the_last_rank_to_release_the_parents() {
            exchange(
                LoanBeforeSupplier,
                "a:3=a b:4=b",
                MERGE,
                "a:5=c b:6=d",
                MERGE,
            );
        }

        #[test]
        fn released_merge_waits_for_the_last_rank_to_release_the_parents() {
            exchange(
                ReleaseBeforeSupplier,
                "a:3=a b:4=b",
                MERGE,
                "a:5=c b:6=d",
                MERGE,
            );
        }

        #[test]
        fn split_sides_do_not_supply_a_missing_parent() {
            exchange(Together, "q:3=old", SPLIT, "", "k:1<p#1 n:2<p#2");
        }

        #[test]
        fn equal_merge_arity_does_not_supply_a_missing_parent() {
            exchange(Together, "a:3=a b:4=b", MERGE, "", "k:1<a+d");
        }

        #[test]
        fn a_sibling_can_continue_the_same_settled_split_and_merge() {
            for order in [Earlier, Later, Together] {
                exchange(order, "q:3=old", SPLIT, "", SPLIT);
                exchange(order, "a:3=a b:4=b", MERGE, "", MERGE);
            }
        }

        // Disjoint footprints let all three subjects publish in one wave.
        // Overlapping footprints force the two rank directions separately.
        fn exchange(
            order: Order,
            roots: &'static str,
            old: &'static str,
            parents: &'static str,
            incoming: &'static str,
        ) {
            let (arrival, original, supplier) = match order {
                Earlier => (0, 1, 0),
                Later => (1, 0, 1),
                Together | LoanBeforeSupplier => (0, 1, 2),
                ReleaseBeforeSupplier => (1, 0, 2),
            };
            let disk = RamDisk::new();
            let home = Home::<Mounting>::builder(RamMedia::new(&disk), config())
                .footprint(Member::POSITION, move |rank| {
                    Footprint::Keys(vec![match order {
                        Earlier | Later | LoanBeforeSupplier | ReleaseBeforeSupplier => 0,
                        Together => rank,
                    }])
                })
                .produce_rows::<Mount>(move |r, id, rows| {
                    let step = r.field(id, Member::BIAS)?;
                    let plan = match (r.field(id, Member::POSITION)?, step) {
                        (who, 0) if who == original => roots,
                        (who, 1) if who == original => old,
                        (who, 1) if who == supplier => parents,
                        (who, 2) if who == arrival => incoming,
                        _ => "",
                    };
                    lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
                    Ok(step)
                })
                .open()
                .unwrap()
                .0;
            let who = principal(&home, "rigger", OWNER);
            let s = home.session(who).unwrap();
            let (members, _) = s
                .act::<Edit, _>(Run::Fresh, who, None, |d| {
                    let frame = d.insert(Frame { revision: 0 })?;
                    let mut members = Vec::new();
                    for position in 0..=2 {
                        members.push(d.insert(Member {
                            frame,
                            position,
                            bias: 0,
                        })?);
                    }
                    Ok(members)
                })
                .and_then(Acted::executed)
                .unwrap();
            let advance = |step| {
                s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                    for &id in &members {
                        d.set(id, Member::BIAS, step)?;
                    }
                    Ok(())
                })
                .and_then(Acted::executed)
            };
            advance(1).unwrap();
            let before = s.pin().unwrap();
            let mut previous = Vec::new();
            let mut inputs = Vec::new();
            for row in before.query(Studs).unwrap().rows() {
                let id = row.id().unwrap();
                let name = before.name_of(id.id()).unwrap().unwrap();
                if before.row(id).unwrap().position <= 2 {
                    previous.push((id.id(), name));
                } else {
                    inputs.push(name);
                }
            }
            assert_eq!(inputs.len(), parents.split_whitespace().count());
            assert_eq!(previous.len(), old.split_whitespace().count());
            let outcome = advance(2);
            if parents.is_empty() && old != incoming {
                assert_eq!(outcome.unwrap_err().spec().code, "REL_NAMING");
                assert_eq!(
                    s.pin().unwrap().query(Studs).unwrap().rows().len(),
                    previous.len()
                );
                return;
            }
            outcome.unwrap();
            let after = s.pin().unwrap();
            let mut result = Vec::new();
            for row in after.query(Studs).unwrap().rows() {
                let id = row.id().unwrap().id();
                result.push((id, after.name_of(id).unwrap().unwrap()));
            }
            assert_eq!(result.len(), previous.len());
            if inputs.is_empty() {
                assert_eq!(result, previous);
                return;
            }
            let mut expected: Vec<_> = result.iter().map(|(id, _)| *id).collect();
            expected.sort();
            for parent in inputs {
                let mut descendants = match after
                    .resolve_name(parent, NameSelection::AllDescendants)
                    .unwrap()
                {
                    ResolvedName::Exact(id) => vec![id],
                    ResolvedName::Plural(ids) => ids,
                    other @ (ResolvedName::Retired { .. } | ResolvedName::Ambiguous { .. }) => {
                        panic!("missing successors for {parent:?}: {other:?}")
                    }
                };
                descendants.sort();
                assert_eq!(descendants, expected);
            }
            for (id, name) in result {
                assert!(previous
                    .iter()
                    .all(|&(prior, old)| prior != id && old != name));
            }
        }
    }

    /// A parent's key lives again beside the rows an earlier life supplied.
    mod reborn_parents {
        use super::*;

        const SPLIT: (&str, &str) = ("q:3=old", "k:1<q#1 n:2<q#2");
        const MERGE: (&str, &str) = ("a:3=a b:4=b", "k:1<a+b");

        #[test]
        fn a_split_moves_to_a_sibling_with_its_parent() {
            relocate(SPLIT, "q:3=new", false);
        }

        #[test]
        fn a_merge_moves_to_a_sibling_with_its_parents() {
            relocate(MERGE, "a:3=c b:4=d", false);
        }

        #[test]
        fn a_split_and_its_parent_move_to_different_siblings() {
            relocate(SPLIT, "q:3=new", true);
        }

        #[test]
        fn a_merge_and_its_parents_move_to_different_siblings() {
            relocate(MERGE, "a:3=c b:4=d", true);
        }

        #[test]
        fn a_split_moves_to_a_sibling_with_its_renewable_parent() {
            relocate(("q:3~q", SPLIT.1), "q:3~q", false);
        }

        #[test]
        fn a_merge_moves_to_a_sibling_with_its_renewable_parents() {
            relocate(("a:3~a b:4~b", MERGE.1), "a:3~a b:4~b", false);
        }

        #[test]
        fn a_split_and_its_renewable_parent_move_to_different_siblings() {
            relocate(("q:3~q", SPLIT.1), "q:3~q", true);
        }

        #[test]
        fn a_merge_and_its_renewable_parents_move_to_different_siblings() {
            relocate(("a:3~a b:4~b", MERGE.1), "a:3~a b:4~b", true);
        }

        // The merge must be written again for the parent that left, so it
        // consumes both and the other starts another life.
        #[test]
        fn a_moved_merge_that_loses_one_renewable_parent_consumes_the_other() {
            rewrite(["a:3~a b:4~b", MERGE.1], ["a:3~a", MERGE.1], 1);
        }

        #[test]
        fn a_cascading_split_reserves_a_renewable_parent_for_the_downstream_merge() {
            let stage = Stage::scripted(true, |step, who| {
                let plan = match (step, who) {
                    (0, 0) => "c:5=old r:6~r",
                    (1, 0) => "g:1<c+r p:3=first",
                    (2, 0) => "g:1<c+r c:5<p#1 e:8<p#2",
                    (3, 0) => "g:1<c+r c:5<p#1 e:8<p#2 p:3=second r:6~r",
                    (4, 1) => "g:1<c+r c:5<p#1 e:8<p#2 r:6~r",
                    _ => "",
                };
                [plan, ""]
            });
            for step in 1..=3 {
                stage.advance(step);
            }
            let before = stage.standing();
            stage.advance(4);
            let after = stage.standing();
            assert_eq!(after.len(), 4);
            assert_eq!(before.len(), 5);
            let pin = stage.session.pin().unwrap();
            // Both c and r feed the fresh g. The new birth at r stands alone.
            for (_, name) in &before[2..4] {
                assert_eq!(
                    pin.resolve_name(*name, NameSelection::AllDescendants)
                        .unwrap(),
                    ResolvedName::Exact(after[0].0.id())
                );
            }
            let ResolvedName::Plural(mut sides) = pin
                .resolve_name(before[1].1, NameSelection::AllDescendants)
                .unwrap()
            else {
                panic!("the reborn p must supply both sides");
            };
            let mut expected = [after[1].0.id(), after[3].0.id()];
            expected.sort();
            sides.sort();
            assert_eq!(sides, expected);
        }

        // The two keys form a cycle. Each merge consumes the prior life
        // of the other key, plus its own second parent.
        #[test]
        fn a_merge_cycle_replaces_each_transferred_holder_once() {
            let stage = Stage::scripted(true, |step, who| {
                let plan = match (step, who) {
                    (0, 1) => "a:1=old b:2=other p:3=first r:6~r",
                    (1, 0) => "a:1<b+p b:2<a+r",
                    (2, 0) => "a:1<b+p b:2<a+r p:3=second r:6~r",
                    (3, 1) => "a:1<b+p b:2<a+r r:6~r",
                    _ => "",
                };
                [plan, ""]
            });
            stage.advance(1);
            stage.advance(2);
            let before = stage.standing();
            stage.advance(3);
            let after = stage.standing();
            assert_eq!(after.len(), 3);
            assert_eq!(before.len(), 4);
            let pin = stage.session.pin().unwrap();
            for (parent, child) in [(1, 0), (2, 0), (0, 1), (3, 1)] {
                assert_eq!(
                    pin.resolve_name(before[parent].1, NameSelection::AllDescendants)
                        .unwrap(),
                    ResolvedName::Exact(after[child].0.id())
                );
            }
        }

        // The added side needs the parent, which then supplies every side.
        #[test]
        fn a_moved_split_that_gains_a_side_consumes_its_renewable_parent() {
            rewrite(["q:3~q", SPLIT.1], ["q:3~q", "k:1<q#1 n:2<q#2 x:0<q#3"], 3);
        }

        /// The arrival lists `last`. Its first `children` rows descend from
        /// every reborn parent, and none of the earlier rows or names stays.
        fn rewrite([roots, first]: [&'static str; 2], last: [&'static str; 2], children: usize) {
            for ranks in RANKS {
                for together in [false, true] {
                    let plans = [roots, first, roots];
                    let stage =
                        Stage::open((ranks, together), plans, move |[_, arrival, _], who| {
                            last.map(|plan| if who == arrival { plan } else { "" })
                        });
                    let before = stage.settle();
                    stage.advance(3);
                    let after = stage.standing();
                    assert_eq!(after.len(), children + 1);
                    for (id, name) in &after {
                        assert!(before.iter().all(|(prior, old)| prior != id && old != name));
                    }
                    let mut expected: Vec<_> =
                        after[..children].iter().map(|(id, _)| id.id()).collect();
                    expected.sort();
                    let pin = stage.session.pin().unwrap();
                    let parents = roots.split_whitespace().count();
                    for (_, name) in &before[before.len() - parents..] {
                        let live = pin.resolve_name(*name, NameSelection::AllDescendants);
                        let mut live = match live.unwrap() {
                            ResolvedName::Exact(id) => vec![id],
                            ResolvedName::Plural(ids) => ids,
                            other @ (ResolvedName::Retired { .. }
                            | ResolvedName::Ambiguous { .. }) => {
                                panic!("{name:?} lost its successors: {other:?}")
                            }
                        };
                        live.sort();
                        assert_eq!(live, expected);
                    }
                }
            }
        }

        /// The last step moves everything the origin lists to a sibling, or
        /// the reborn parents to another one if they go `apart`. No row
        /// leaves, so in every rank order each keeps its identity, name and tie.
        fn relocate(
            (roots, children): (&'static str, &'static str),
            reborn: &'static str,
            apart: bool,
        ) {
            for ranks in RANKS {
                for together in [false, true] {
                    let plans = [roots, children, reborn];
                    let stage =
                        Stage::open((ranks, together), plans, move |[_, arrival, other], who| {
                            let keeper = if apart { other } else { arrival };
                            [(arrival, children), (keeper, reborn)].map(|(at, plan)| {
                                if at == who {
                                    plan
                                } else {
                                    ""
                                }
                            })
                        });
                    let before = stage.settle();
                    stage.advance(3);
                    let case = format!("{reborn} at {ranks:?}, together {together}");
                    assert_eq!(stage.standing(), before, "{case}");
                    let pin = stage.session.pin().unwrap();
                    let ties = pin.neighbors::<Stay>(stage.frame, 8).unwrap();
                    let mut ties: Vec<_> = ties.rows().map(|row| row.id().unwrap()).collect();
                    ties.sort();
                    let mut held: Vec<_> = before.iter().map(|&(id, _)| id).collect();
                    held.sort();
                    assert_eq!(ties, held, "{case}");
                }
            }
        }

        struct Stage {
            _home: Home<Mounting>,
            session: Session<Mounting>,
            who: EntityId,
            frame: EntityRef<Frame>,
            members: Vec<EntityRef<Member>>,
        }

        impl Stage {
            /// The origin turns `roots` into `children`, then lists `reborn`
            /// beside them. Step 3 lists what `last` gives each rank.
            fn open(
                (ranks, together): ([u64; 3], bool),
                [roots, children, reborn]: [&'static str; 3],
                last: impl Fn([u64; 3], u64) -> [&'static str; 2] + Send + Sync + 'static,
            ) -> Self {
                Self::scripted(together, move |step, who| match step {
                    0 if who == ranks[0] => [roots, ""],
                    1 if who == ranks[0] => [children, ""],
                    2 if who == ranks[0] => [children, reborn],
                    3 => last(ranks, who),
                    _ => ["", ""],
                })
            }

            fn scripted(
                together: bool,
                plans: impl Fn(u64, u64) -> [&'static str; 2] + Send + Sync + 'static,
            ) -> Self {
                let home = Home::<Mounting>::builder(RamMedia::new(&RamDisk::new()), config())
                    .footprint(Member::POSITION, move |rank| {
                        Footprint::Keys(vec![if together { rank } else { 0 }])
                    })
                    .produce_rows::<Mount>(move |r, id, rows| {
                        let step = r.field(id, Member::BIAS)?;
                        let who = r.field(id, Member::POSITION)?;
                        for plan in plans(step, who) {
                            lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud {
                                position,
                            })?;
                        }
                        Ok(step)
                    })
                    .open()
                    .unwrap()
                    .0;
                let who = principal(&home, "rigger", OWNER);
                let session = home.session(who).unwrap();
                let ((frame, members), _) = session
                    .act::<Edit, _>(Run::Fresh, who, None, |d| {
                        let frame = d.insert(Frame { revision: 0 })?;
                        let mut members = Vec::new();
                        for position in 0..3 {
                            members.push(d.insert(Member {
                                frame,
                                position,
                                bias: 0,
                            })?);
                        }
                        Ok((frame, members))
                    })
                    .and_then(Acted::executed)
                    .unwrap();
                Self {
                    _home: home,
                    session,
                    who,
                    frame,
                    members,
                }
            }

            fn advance(&self, step: u64) {
                (self.session)
                    .act::<Edit, _>(Run::Fresh, self.who, None, |d| {
                        for &id in &self.members {
                            d.set(id, Member::BIAS, step)?;
                        }
                        Ok(())
                    })
                    .and_then(Acted::executed)
                    .unwrap_or_else(|e| panic!("step {step} failed with {} {e:?}", e.spec().code));
            }

            /// Every stud in position order, with its name.
            fn standing(&self) -> Vec<(EntityRef<Stud>, EntityName)> {
                let pin = self.session.pin().unwrap();
                let rows = pin.query(Studs).unwrap();
                let studs = rows.rows().iter().map(|row| {
                    let id = row.id().unwrap();
                    (id, pin.name_of(id.id()).unwrap().unwrap())
                });
                studs.collect()
            }

            /// Runs the origin's steps and ties the frame to every stud.
            fn settle(&self) -> Vec<(EntityRef<Stud>, EntityName)> {
                self.advance(1);
                self.advance(2);
                let studs = self.standing();
                (self.session)
                    .act::<Brace, _>(Run::Fresh, self.who, None, |d| {
                        for &(stud, _) in &studs {
                            d.relate::<Stay>(self.frame, stud)?;
                        }
                        Ok(())
                    })
                    .and_then(Acted::executed)
                    .unwrap();
                studs
            }
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Refill {
        Move,
        Renew,
        Replace,
        Continue,
        Duplicate,
        Unnamed,
    }

    #[test]
    fn an_authored_birth_moves_across_ranked_waves_without_losing_its_name() {
        for holder in [0, 1] {
            refill(holder, Refill::Move);
        }
    }

    #[test]
    fn a_renewable_birth_moves_across_ranked_waves_without_losing_its_name() {
        for holder in [0, 1] {
            refill(holder, Refill::Renew);
        }
    }

    #[test]
    fn a_different_birth_at_the_same_key_gets_a_fresh_holder() {
        for holder in [0, 1] {
            refill(holder, Refill::Replace);
        }
    }

    #[test]
    fn an_unnamed_refill_cannot_inherit_a_live_name() {
        for holder in [0, 1] {
            refill(holder, Refill::Unnamed);
        }
    }

    #[test]
    fn continuing_the_same_birth_keeps_the_holder_across_ranks() {
        for holder in [0, 1] {
            refill(holder, Refill::Continue);
        }
    }

    #[test]
    fn two_keys_cannot_claim_the_same_birth_across_ranks() {
        for holder in [0, 1] {
            refill(holder, Refill::Duplicate);
        }
    }

    // The middle rank asks to retire the holder in place. The earlier
    // move already needs that name, even though the last rank has not
    // released the old key yet.
    #[test]
    fn an_earlier_move_reserves_the_live_lender_until_its_rank_runs() {
        refill(2, Refill::Move);
    }

    #[test]
    fn an_earlier_renewal_reserves_the_live_lender_until_its_rank_runs() {
        refill(2, Refill::Renew);
    }

    fn refill(holder: u64, change: Refill) {
        let moves = matches!(change, Refill::Move | Refill::Renew | Refill::Duplicate);
        let home = Home::<Mounting>::builder(RamMedia::new(&RamDisk::new()), config())
            .footprint(Member::POSITION, |_| Footprint::Keys(vec![0]))
            .produce_rows::<Mount>(move |r, id, rows| {
                let rank = r.field(id, Member::POSITION)?;
                let step = r.field(id, Member::BIAS)?;
                let mover = if holder == 2 { 0 } else { holder };
                if (rank == holder && step == 0) || (rank == mover && step == 1 && moves) {
                    let position = step + 1;
                    let row = rows.put(PlanKey::number(position), NewStud { position })?;
                    let occurrence = PlanKey::word("mount");
                    let plan = if change == Refill::Renew {
                        NamePlan::renewable_birth::<AssemblyNames>(&occurrence)
                    } else {
                        NamePlan::birth::<AssemblyNames>(&occurrence)
                    };
                    rows.name(row, plan)?;
                } else if rank != holder && step == 1 {
                    let row = rows.put(PlanKey::number(1), NewStud { position: 1 })?;
                    if holder == 2 {
                        rows.name(row, NamePlan::retire())?;
                        return Ok(step);
                    }
                    let birth = match change {
                        Refill::Replace => "other",
                        Refill::Continue | Refill::Duplicate => "mount",
                        Refill::Move | Refill::Renew | Refill::Unnamed => return Ok(step),
                    };
                    rows.name(row, NamePlan::birth::<AssemblyNames>(&PlanKey::word(birth)))?;
                }
                Ok(step)
            })
            .open()
            .unwrap()
            .0;
        let who = principal(&home, "rigger", OWNER);
        let s = home.session(who).unwrap();
        let (members, _) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let frame = d.insert(Frame { revision: 0 })?;
                let member = |position| Member {
                    frame,
                    position,
                    bias: 0,
                };
                let mut members = vec![d.insert(member(0))?, d.insert(member(1))?];
                if holder == 2 {
                    members.push(d.insert(member(2))?);
                }
                Ok(members)
            })
            .and_then(Acted::executed)
            .unwrap();
        let before = s.pin().unwrap();
        let old = before.query(Studs).unwrap().rows()[0].id().unwrap();
        let name = before.name_of(old.id()).unwrap().unwrap();
        let result = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                for &member in &members {
                    d.set(member, Member::BIAS, 1)?;
                }
                Ok(())
            })
            .and_then(Acted::executed);
        let after = s.pin().unwrap();
        if change == Refill::Duplicate {
            assert_eq!(result.unwrap_err().spec().code, "REL_DUPLICATE_BIRTH");
            assert_eq!(after.commit(), before.commit());
            return;
        }
        result.unwrap();
        let studs = after.query(Studs).unwrap();
        assert_eq!(studs.rows().len(), if moves { 2 } else { 1 });
        let arrival = studs.rows()[0].id().unwrap();
        let current = after.name_of(arrival.id()).unwrap();
        if change == Refill::Continue {
            assert_eq!(arrival, old);
            assert_eq!(current, Some(name));
            return;
        }
        assert_ne!(arrival, old);
        assert_eq!(current.is_some(), change == Refill::Replace);
        assert_ne!(current, Some(name));
        if moves {
            let moved = studs.rows()[1].id().unwrap();
            assert_eq!(moved == old, change == Refill::Renew);
            assert_eq!(after.name_of(moved.id()).unwrap(), Some(name));
        } else {
            assert!(matches!(
                after.resolve_name(name, NameSelection::Exact).unwrap(),
                ResolvedName::Retired { .. }
            ));
        }
    }
}

#[test]
fn recursive_cuts_wait_for_a_later_split_parent() {
    recursive_exchange(Wake::Edit, "q:3=old", "k:1<q#1 n:2<q#2", "q:4=new");
}

#[test]
fn recursive_cuts_wait_for_later_merge_parents() {
    recursive_exchange(Wake::Edit, "a:3=a b:4=b", "k:1<a+b", "a:5=c b:6=d");
}

#[test]
fn recursive_cuts_wait_for_a_supplier_woken_by_an_earlier_raise() {
    recursive_exchange(Wake::Raise, "q:3=old", "k:1<q#1 n:2<q#2", "q:4=new");
    recursive_exchange(Wake::Raise, "a:3=a b:4=b", "k:1<a+b", "a:5=c b:6=d");
}

#[test]
fn recursive_cuts_wait_for_a_supplier_woken_by_a_settling_name() {
    recursive_exchange(Wake::Name, "q:3=old", "k:1<q#1 n:2<q#2", "q:4=new");
    recursive_exchange(Wake::Name, "a:3=a b:4=b", "k:1<a+b", "a:5=c b:6=d");
}

#[test]
fn a_parent_released_after_the_pool_closed_refuses_the_transfer() {
    recursive_exchange(Wake::Omission, "q:3=old", "k:1<q#1 n:2<q#2", "q:4=new");
    recursive_exchange(Wake::Omission, "a:3=a b:4=b", "k:1<a+b", "a:5=c b:6=d");
}

#[test]
fn recursive_cuts_keep_a_siblings_holders_when_no_parent_leaves() {
    for wake in [Wake::Edit, Wake::Raise, Wake::Name, Wake::Omission] {
        recursive_exchange(wake, "q:3=old", "k:1<q#1 n:2<q#2", "");
        recursive_exchange(wake, "a:3=a b:4=b", "k:1<a+b", "");
    }
}

/// One frame's members at the given ranks, all at step 0.
fn crew<const N: usize>(
    s: &Session<Assembly>,
    who: EntityId,
) -> (EntityRef<Frame>, [EntityRef<Member>; N]) {
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        let frame = d.insert(Frame { revision: 0 })?;
        let mut members = Vec::new();
        for position in (0..).take(N) {
            members.push(d.insert(Member {
                frame,
                position,
                plan: text(""),
                pegs: text(""),
                host: None,
                after: None,
                bias: 0,
            })?);
        }
        Ok((frame, members.try_into().unwrap()))
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}

fn advance(s: &Session<Assembly>, who: EntityId, members: &[EntityRef<Member>], step: u64) {
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        for &member in members {
            d.set(member, Member::BIAS, step)?;
        }
        Ok(())
    })
    .and_then(Acted::executed)
    .unwrap();
}

/// The stud at each position, with its name.
fn standing(s: &Session<Assembly>) -> BTreeMap<u64, (EntityRef<Stud>, EntityName)> {
    let pin = s.pin().unwrap();
    let rows = pin.query(Studs).unwrap();
    let studs = rows.rows().iter().map(|row| {
        let id = row.id().unwrap();
        let name = pin.name_of(id.id()).unwrap().unwrap();
        (pin.row(id).unwrap().position, (id, name))
    });
    studs.collect()
}

/// Rank 1 first repeats rank 0's split of `q`. Rank 0's raise then runs it
/// again with a split of `p`. The sides look alike, so a holder kept from
/// the first request would carry the wrong parent.
#[test]
fn a_rewritten_request_does_not_keep_the_holders_of_its_first_parent() {
    let watch = Arc::new(OnceLock::new());
    let watched = watch.clone();
    let runs = Arc::new(Mutex::new(Vec::new()));
    let seen = runs.clone();
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Layout>(move |r, id, rows| {
            let step = r.field(id, Member::BIAS)?;
            let plan = match (r.field(id, Member::POSITION)?, step) {
                (0, 0) => "q:3=old p:4=new",
                (0, 1 | 2) => "k:1<q#1 n:2<q#2 p:4=new",
                (1, 3) => {
                    let frame = r.field(id, Member::FRAME)?;
                    let raised = has_peg(r, frame, 4)?;
                    seen.lock().unwrap().push(raised);
                    if raised {
                        "k:1<p#1 n:2<p#2"
                    } else {
                        "k:1<q#1 n:2<q#2"
                    }
                }
                _ => "",
            };
            lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
            Ok(step)
        })
        .produce_rows::<Raise>(move |r, id, rows| {
            // Editing the pegs subscribes this raise to `p`. After that only
            // the layout's own change wakes it.
            if r.field(id, Member::PEGS)?.as_str() == "watch"
                && let Some(&stud) = watched.get()
                && !r.exists(stud)?
            {
                rows.put(
                    PlanKey::word("p"),
                    NewPeg {
                        key: text("p"),
                        length: 4,
                    },
                )?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (_, members) = crew::<2>(&s, who);
    advance(&s, who, &members, 1);
    let before = standing(&s);
    watch.set(before[&4].0).unwrap();
    // Subscribe the raise to `p`.
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(members[0], Member::PEGS, text("watch"))
    })
    .and_then(Acted::executed)
    .unwrap();
    advance(&s, who, &members, 3);
    let attempts = runs.lock().unwrap();
    assert_eq!(
        (attempts.first(), attempts.last()),
        (Some(&false), Some(&true))
    );
    let after = standing(&s);
    assert_eq!(after.len(), 2);
    assert_ne!(after[&1], before[&1]);
    assert_ne!(after[&2], before[&2]);
    match (s.pin().unwrap())
        .resolve_name(before[&4].1, NameSelection::AllDescendants)
        .unwrap()
    {
        ResolvedName::Plural(mut live) => {
            live.sort();
            let mut sides = [after[&1].0.id(), after[&2].0.id()];
            sides.sort();
            assert_eq!(live, sides);
        }
        other @ (ResolvedName::Exact(_)
        | ResolvedName::Retired { .. }
        | ResolvedName::Ambiguous { .. }) => panic!("{other:?}"),
    }
}

/// Rank 0's set also merges `c` and `d`, so it is still pending when rank 2
/// releases them together with a new `q`. Rank 3 keeps the pool open there.
#[test]
fn a_pending_set_keeps_its_transfer_until_the_last_rank_has_run() {
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |_| Footprint::Keys(vec![0]))
        .produce_rows::<Layout>(move |r, id, rows| {
            let step = r.field(id, Member::BIAS)?;
            let plan = match (r.field(id, Member::POSITION)?, step) {
                (1, 0) => "q:3=old",
                (1, 1) => "k:1<q#1 n:2<q#2",
                (2, 1) => "q:4=new c:5=c d:6=d",
                (0, 2) => "k:1<q#1 n:2<q#2 m:7<c+d",
                (3, 2) => "z:9=z",
                _ => "",
            };
            lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
            Ok(step)
        })
        .produce_rows::<Raise>(|_, _, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (_, members) = crew::<4>(&s, who);
    advance(&s, who, &members, 1);
    let before = standing(&s);
    advance(&s, who, &members, 2);
    let after = standing(&s);
    assert_eq!(after.keys().copied().collect::<Vec<_>>(), [1, 2, 7, 9]);
    assert_ne!(after[&1], before[&1]);
    assert_ne!(after[&2], before[&2]);
    let pin = s.pin().unwrap();
    let live = |at| pin.resolve_name(before[&at].1, NameSelection::AllDescendants);
    for at in [5, 6] {
        assert_eq!(live(at).unwrap(), ResolvedName::Exact(after[&7].0.id()));
    }
    let ResolvedName::Plural(mut sides) = live(4).unwrap() else {
        panic!("new parent lost its successors");
    };
    sides.sort();
    let mut expected = [after[&1].0.id(), after[&2].0.id()];
    expected.sort();
    assert_eq!(sides, expected);
}

/// What makes the last rank drop the parents it supplies.
#[derive(Clone, Copy, PartialEq)]
enum Wake {
    Edit,
    Raise,
    /// An explicit retirement of a sibling's name, seen once names settle.
    Name,
    /// A sibling's name whose row was omitted. It retires only when the pool
    /// closes, which leaves no round to write the transferred rows again.
    Omission,
}

fn recursive_exchange(
    wake: Wake,
    roots: &'static str,
    children: &'static str,
    parents: &'static str,
) {
    let watch = Arc::new(Mutex::new(None));
    let watched = watch.clone();
    let named = matches!(wake, Wake::Name | Wake::Omission);
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |_| Footprint::Keys(vec![0]))
        .produce_rows::<Layout>(move |r, id, rows| {
            let step = r.field(id, Member::BIAS)?;
            let plan = match (r.field(id, Member::POSITION)?, step) {
                (1, 0) => roots,
                (1, 1) | (0, 2) => children,
                (2, 1) if wake == Wake::Raise => {
                    let frame = r.field(id, Member::FRAME)?;
                    if has_peg(r, frame, 4)? {
                        ""
                    } else {
                        parents
                    }
                }
                (2, 1) => parents,
                (2, 3) => match *watched.lock().unwrap() {
                    Some(name) if !retired::<AssemblyNames, _>(r, name)? => parents,
                    _ => "",
                },
                _ => "",
            };
            for slot in
                lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?
            {
                rows.link::<Bears>(id.into(), slot.into())?;
            }
            let beacon = match (r.field(id, Member::POSITION)?, step) {
                (1, 0 | 1) if named => "z:9=z",
                (1, 2) if wake == Wake::Name => "z:9!",
                _ => "",
            };
            lay::<_, AssemblyNames, Stud>(rows, beacon, |_, position| NewStud { position })?;
            Ok(step)
        })
        .produce_rows::<Raise>(move |r, id, rows| {
            if wake == Wake::Raise
                && r.field(id, Member::POSITION)? == 1
                && r.field(id, Member::BIAS)? == 2
            {
                rows.put(
                    PlanKey::word("p"),
                    NewPeg {
                        key: text("p"),
                        length: 4,
                    },
                )?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (_, members) = crew::<3>(&s, who);
    let advance = |step| {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            // With an indirect wake, no edit schedules the supplier at
            // step 2. Only its probe or the name it watches can.
            for (rank, member) in members.into_iter().enumerate() {
                if wake != Wake::Edit && rank == 2 && step == 2 {
                    continue;
                }
                d.set(member, Member::BIAS, step)?;
            }
            Ok(())
        })
        .and_then(Acted::executed)
    };
    advance(1).unwrap();
    if named {
        let settled = s.pin().unwrap();
        let beacon = settled.query(Studs).unwrap().rows().last().unwrap().id();
        *watch.lock().unwrap() = settled.name_of(beacon.unwrap().id()).unwrap();
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(members[2], Member::BIAS, 3)
        })
        .and_then(Acted::executed)
        .unwrap();
    }
    let before = s.pin().unwrap();
    let mut inputs = Vec::new();
    let mut prior = Vec::new();
    for row in before.query(Studs).unwrap().rows() {
        let id = row.id().unwrap();
        let position = before.row(id).unwrap().position;
        if position == 9 {
            continue;
        }
        if position > 2 {
            inputs.push(before.name_of(id.id()).unwrap().unwrap());
        }
        prior.push(id.id());
    }
    assert_eq!(inputs.len(), parents.split_whitespace().count());
    let outcome = advance(2);
    if wake == Wake::Omission && !inputs.is_empty() {
        assert_eq!(outcome.unwrap_err().spec().code, "REL_NAMING");
        assert_eq!(s.pin().unwrap().commit(), before.commit());
        return;
    }
    outcome.unwrap();
    let after = s.pin().unwrap();
    let mut ids: Vec<_> = after
        .query(Studs)
        .unwrap()
        .rows()
        .iter()
        .map(|row| row.id().unwrap())
        .filter(|&id| after.row(id).unwrap().position != 9)
        .map(|id| id.id())
        .collect();
    assert_eq!(ids.len(), children.split_whitespace().count());
    ids.sort();
    let mut borne: Vec<_> = after
        .neighbors::<Bears>(members[0], 4)
        .unwrap()
        .rows()
        .map(|row| row.id().unwrap().id())
        .collect();
    borne.sort();
    assert_eq!(borne, ids);
    if inputs.is_empty() {
        prior.sort();
        assert_eq!(ids, prior);
        return;
    }
    assert!(ids.iter().all(|id| !prior.contains(id)));
    for name in inputs {
        match after
            .resolve_name(name, NameSelection::AllDescendants)
            .unwrap()
        {
            ResolvedName::Exact(id) => assert_eq!(ids, [id]),
            ResolvedName::Plural(mut live) => {
                live.sort();
                assert_eq!(ids, live);
            }
            ResolvedName::Retired { .. } | ResolvedName::Ambiguous { .. } => {
                panic!("new parent lost its successors")
            }
        }
    }
}

#[test]
fn a_later_reader_keeps_its_linked_row_when_a_split_moves_to_an_earlier_rank() {
    moved_under_a_reader("q:3=old", "k:1<q#1 n:2<q#2");
}

#[test]
fn a_later_reader_keeps_its_linked_row_when_a_merge_moves_to_an_earlier_rank() {
    moved_under_a_reader("a:3=a b:4=b", "k:1<a+b");
}

/// Rank 2 raises a peg only while the first stud exists. Moving the studs
/// from rank 1 to rank 0 keeps their identity, so the peg must keep its own.
fn moved_under_a_reader(roots: &'static str, children: &'static str) {
    let watch = Arc::new(OnceLock::new());
    let watched = watch.clone();
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |_| Footprint::Keys(vec![0]))
        .produce_rows::<Layout>(move |r, id, rows| {
            let step = r.field(id, Member::BIAS)?;
            let plan = match (r.field(id, Member::POSITION)?, step) {
                (1, 0) => roots,
                (1, 1 | 2) | (0, 3) => children,
                _ => "",
            };
            lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
            Ok(step)
        })
        .produce_rows::<Raise>(move |r, id, rows| {
            if r.field(id, Member::POSITION)? == 2
                && r.field(id, Member::BIAS)? == 2
                && r.exists(*watched.get().unwrap())?
            {
                rows.put(
                    PlanKey::word("p"),
                    NewPeg {
                        key: text("p"),
                        length: 4,
                    },
                )?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (frame, members) = crew::<3>(&s, who);
    // The reader stays at step 2, so only the watched stud can wake it.
    let studs = || {
        let pin = s.pin().unwrap();
        let rows = pin.query(Studs).unwrap();
        rows.rows()
            .iter()
            .map(|row| row.id().unwrap())
            .collect::<Vec<_>>()
    };
    advance(&s, who, &members[1..2], 1);
    let held = studs();
    assert_eq!(held.len(), children.split_whitespace().count());
    watch.set(held[0]).unwrap();
    advance(&s, who, &members[2..], 2);
    let peg = || {
        let pin = s.pin().unwrap();
        let rows = pin.query(Pegs).unwrap();
        assert_eq!(rows.rows().len(), 1);
        rows.rows()[0].id().unwrap()
    };
    let raised = peg();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.relate::<Tether>(frame, raised))
        .and_then(Acted::executed)
        .unwrap();
    advance(&s, who, &members[..2], 3);
    assert_eq!(studs(), held);
    assert_eq!(peg(), raised);
    let links: Vec<_> = s
        .pin()
        .unwrap()
        .neighbors::<Tether>(frame, 2)
        .unwrap()
        .rows()
        .map(|row| row.id().unwrap())
        .collect();
    assert_eq!(links, [raised]);
}

const SIDES: &str = "k:1<q#1 n:2<q#2";

#[test]
fn a_replaced_split_leaves_a_split_of_another_parent_in_place() {
    replaced_beside(
        ["", ""],
        "q:5=old r:6=kept",
        ("k:1<q#1 n:2<q#2", "x:3<r#1 y:4<r#2"),
        "q:7=new",
    );
}

#[test]
fn a_replaced_split_leaves_a_transferred_merge_in_place() {
    replaced_beside(
        ["", ""],
        "q:5=old a:6=a b:8=b",
        (SIDES, "m:3<a+b"),
        "q:7=new",
    );
}

#[test]
fn a_replaced_merge_leaves_a_transferred_split_in_place() {
    replaced_beside(
        ["", ""],
        "a:5=a b:6=b r:8=kept",
        ("m:1<a+b", "x:3<r#1 y:4<r#2"),
        "a:7=c b:10=d",
    );
}

#[test]
fn a_replaced_split_leaves_a_restored_birth_in_place() {
    replaced_beside(["", "w:3=w"], "q:5=old", (SIDES, "w:3=w"), "q:7=new");
}

#[test]
fn a_replaced_split_leaves_a_revived_split_in_place() {
    let kept = "x:3<g#1 y:4<g#2";
    replaced_beside(["g:6=g", kept], "q:5=old", (SIDES, kept), "q:7=new");
}

/// Rank 0 takes over `moved` and `kept` in one set while rank 2 drops
/// `parents`, which only `moved` names. Rank 0 emits `history` first, so
/// `kept` can also be rows of its own that had retired.
fn replaced_beside(
    history: [&'static str; 2],
    roots: &'static str,
    (moved, kept): (&'static str, &'static str),
    parents: &'static str,
) {
    let retired = !history[1].is_empty();
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |_| Footprint::Keys(vec![0]))
        .produce_rows::<Layout>(move |r, id, rows| {
            let step = r.field(id, Member::BIAS)?;
            let plan = match (r.field(id, Member::POSITION)?, step) {
                (0, 0) => history[0],
                (0, 1) => history[1],
                (0, 3) => &format!("{moved} {kept}"),
                (1, 1) => roots,
                (1, 2) if retired => moved,
                (1, 2) => &format!("{moved} {kept}"),
                (2, 2) => parents,
                _ => "",
            };
            for slot in
                lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?
            {
                rows.link::<Bears>(id.into(), slot.into())?;
            }
            Ok(step)
        })
        .produce_rows::<Raise>(|_, _, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (_, members) = crew::<3>(&s, who);
    advance(&s, who, &members, 1);
    let mut before = standing(&s);
    advance(&s, who, &members, 2);
    before.append(&mut standing(&s));
    advance(&s, who, &members, 3);
    let after = standing(&s);
    let positions = |plan: &str| -> Vec<u64> {
        let rows = plan.split_whitespace();
        let digits = rows.map(|row| row[2..].split(['=', '<']).next().unwrap());
        digits.map(|at| at.parse().unwrap()).collect()
    };
    let (moved, kept) = (positions(moved), positions(kept));
    let mut all = [moved.clone(), kept.clone()].concat();
    all.sort();
    assert_eq!(after.keys().copied().collect::<Vec<_>>(), all);
    for at in kept {
        assert_eq!(after[&at], before[&at]);
    }
    let mut fresh = Vec::new();
    for at in moved {
        assert_ne!(after[&at].0, before[&at].0);
        assert_ne!(after[&at].1, before[&at].1);
        fresh.push(after[&at].0.id());
    }
    fresh.sort();
    let pin = s.pin().unwrap();
    for at in positions(parents) {
        let live = pin.resolve_name(before[&at].1, NameSelection::AllDescendants);
        let mut live = match live.unwrap() {
            ResolvedName::Exact(id) => vec![id],
            ResolvedName::Plural(ids) => ids,
            other @ (ResolvedName::Retired { .. } | ResolvedName::Ambiguous { .. }) => {
                panic!("new parent lost its successors: {other:?}")
            }
        };
        live.sort();
        assert_eq!(live, fresh);
    }
    let borne = pin.neighbors::<Bears>(members[0], 8).unwrap();
    let mut borne: Vec<_> = borne.rows().map(|row| row.id().unwrap()).collect();
    borne.sort();
    let mut held: Vec<_> = after.values().map(|&(id, _)| id).collect();
    held.sort();
    assert_eq!(borne, held);
}

#[test]
fn a_transfer_keeps_its_holders_when_a_later_rank_returns_the_parent() {
    returning_parents(1, false);
}

#[test]
fn a_transfer_keeps_its_holders_when_an_earlier_rank_returns_the_parent() {
    returning_parents(2, false);
}

#[test]
fn a_transfer_requested_after_its_parent_returned_keeps_its_holders() {
    returning_parents(1, true);
    returning_parents(2, true);
}

fn returning_parents(arrival: u64, follows: bool) {
    returning(arrival, follows, ["q:3=old", SIDES, "q:4=new"]);
    let merge = ["a:3=a b:5=b", "k:1<a+b", "a:4=c b:6=d"];
    returning(arrival, follows, merge);
}

/// The supplier drops `parents` until rank 0 lengthens its peg in the same
/// commit, then lists them again. The arrival takes over rank 3's `children`
/// at once or, if it `follows`, only when it sees that length too.
fn returning(arrival: u64, follows: bool, [roots, children, parents]: [&'static str; 3]) {
    let supplier = 3 - arrival;
    let runs = Arc::new(Mutex::new(Vec::new()));
    let seen = runs.clone();
    let watch = Arc::new(OnceLock::new());
    let watched = watch.clone();
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Layout>(move |r, id, rows| {
            let step = r.field(id, Member::BIAS)?;
            let who = r.field(id, Member::POSITION)?;
            let mut raised = || -> Result<bool, ProducerStop> {
                Ok(r.earlier().field(*watched.get().unwrap(), Peg::LENGTH)? == 4)
            };
            let plan = match (who, step) {
                (3, 0) => roots,
                (3, 1) => children,
                (who, 1) if who == supplier => parents,
                (who, 2) if who == supplier => {
                    let raised = raised()?;
                    seen.lock().unwrap().push(raised);
                    if raised {
                        parents
                    } else {
                        ""
                    }
                }
                (who, 2) if who == arrival && (!follows || raised()?) => children,
                _ => "",
            };
            lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
            Ok(step)
        })
        .produce_rows::<Raise>(|r, id, rows| {
            // Only rank 0's raise reads the step. The edit wakes no other, so
            // the supplier is the pool's last writer.
            if r.field(id, Member::POSITION)? == 0 {
                rows.put(
                    PlanKey::word("p"),
                    NewPeg {
                        key: text("p"),
                        length: 2 + r.field(id, Member::BIAS)?,
                    },
                )?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (_, members) = crew::<4>(&s, who);
    advance(&s, who, &members, 1);
    let before = standing(&s);
    let pin = s.pin().unwrap();
    let pegs = pin.query(Pegs).unwrap();
    watch.set(pegs.rows()[0].id().unwrap()).unwrap();
    advance(&s, who, &members, 2);
    let runs = runs.lock().unwrap();
    assert_eq!((runs.first(), runs.last()), (Some(&false), Some(&true)));
    assert_eq!(standing(&s), before);
}

#[test]
fn recursive_cuts_keep_a_split_or_merge_that_moves_with_its_reborn_parents() {
    for ranks in RANKS {
        moved_with_parents(ranks, ["q:3=old", SIDES, "q:4=new"]);
        moved_with_parents(ranks, ["a:3=a b:5=b", "k:1<a+b", "a:4=c b:6=d"]);
    }
}

/// `origin` lists the reborn parents beside the `children` of their earlier
/// lives. The children then move to `arrival` and the parents to `other`,
/// and the last step brings them all back.
fn moved_with_parents(
    [origin, arrival, other]: [u64; 3],
    [roots, children, reborn]: [&'static str; 3],
) {
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |_| Footprint::Keys(vec![0]))
        .produce_rows::<Layout>(move |r, id, rows| {
            let step = r.field(id, Member::BIAS)?;
            let who = r.field(id, Member::POSITION)?;
            let plan = match step {
                0 if who == origin => roots,
                1 if who == origin => children,
                2 | 4 if who == origin => &format!("{reborn} {children}"),
                3 if who == arrival => children,
                3 if who == other => reborn,
                _ => "",
            };
            lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
            Ok(step)
        })
        .produce_rows::<Raise>(|_, _, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (_, members) = crew::<3>(&s, who);
    advance(&s, who, &members, 1);
    advance(&s, who, &members, 2);
    let before = standing(&s);
    for step in [3, 4] {
        advance(&s, who, &members, step);
        assert_eq!(standing(&s), before);
    }
}

#[test]
fn recursive_ranks_cannot_renew_before_the_pool_closes() {
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |_| Footprint::Keys(vec![0]))
        .produce_rows::<Layout>(|_, _, rows| {
            let key = PlanKey::number(1);
            let row = rows.put(key, NewStud { position: 1 })?;
            rows.name(row, NamePlan::renewable_birth::<AssemblyNames>(&key))?;
            Ok(0)
        })
        .produce_rows::<Raise>(|_, _, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let before = s.pin().unwrap().commit();
    let result = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            d.insert(Member {
                frame,
                position: 0,
                plan: text(""),
                pegs: text(""),
                host: None,
                after: None,
                bias: 0,
            })
        })
        .and_then(Acted::executed);
    // Only a disclosed terminal birth may renew while the pool is open.
    assert!(
        matches!(
            result,
            Err(Error::ProducerDefect {
                producer,
                defect: ProducerDefect::InvalidEmission,
                ..
            }) if producer == Layout::PRODUCER.name()
        ),
        "{result:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before);
}

#[test]
fn replacing_a_transferred_split_releases_the_parent_of_another_split() {
    let home = Home::<Assembly>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Layout>(|r, id, rows| {
            let step = r.field(id, Member::BIAS)?;
            let plan = match (r.field(id, Member::POSITION)?, step) {
                (0, 0) => "p:5=old q:6=first",
                (0, 1) => "x:1<p#1 y:2<p#2 q:6=first",
                (0, 2) => "x:1 y:2 p:3<q#1 r:4<q#2",
                (1, 4) => "x:1<p#1 y:2<p#2 p:3<q#1 r:4<q#2",
                (0, 3) => "x:1 y:2 p:3 r:4 q:7=new",
                _ => "",
            };
            lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
            Ok(step)
        })
        .produce_rows::<Raise>(|_, _, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (_, members) = crew::<2>(&s, who);
    for step in 1..=3 {
        advance(&s, who, &members, step);
    }
    let before = standing(&s);
    advance(&s, who, &members, 4);
    let after = standing(&s);
    assert_eq!(after.len(), 4);
    let pin = s.pin().unwrap();
    for (parent, children) in [(7, [3, 4]), (3, [1, 2])] {
        let mut expected = children.map(|at| {
            assert_ne!(before[&at].0, after[&at].0);
            after[&at].0.id()
        });
        let ResolvedName::Plural(mut live) = pin
            .resolve_name(before[&parent].1, NameSelection::AllDescendants)
            .unwrap()
        else {
            panic!("released parent lost its split")
        };
        expected.sort();
        live.sort();
        assert_eq!(live, expected);
    }
}
