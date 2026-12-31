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
            let stage = Stage::open((ranks, together), plans, move |[_, arrival, _], who| {
                last.map(|plan| if who == arrival { plan } else { "" })
            });
            let before = stage.settle();
            stage.advance(3);
            let after = stage.standing();
            assert_eq!(after.len(), children + 1);
            for (id, name) in &after {
                assert!(before.iter().all(|(prior, old)| prior != id && old != name));
            }
            let mut expected: Vec<_> = after[..children].iter().map(|(id, _)| id.id()).collect();
            expected.sort();
            let pin = stage.session.pin().unwrap();
            let parents = roots.split_whitespace().count();
            for (_, name) in &before[before.len() - parents..] {
                let live = pin.resolve_name(*name, NameSelection::AllDescendants);
                let mut live = match live.unwrap() {
                    ResolvedName::Exact(id) => vec![id],
                    ResolvedName::Plural(ids) => ids,
                    other @ (ResolvedName::Retired { .. } | ResolvedName::Ambiguous { .. }) => {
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
fn relocate((roots, children): (&'static str, &'static str), reborn: &'static str, apart: bool) {
    for ranks in RANKS {
        for together in [false, true] {
            let plans = [roots, children, reborn];
            let stage = Stage::open((ranks, together), plans, move |[_, arrival, other], who| {
                let keeper = if apart { other } else { arrival };
                [(arrival, children), (keeper, reborn)].map(
                    |(at, plan)| {
                        if at == who {
                            plan
                        } else {
                            ""
                        }
                    },
                )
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
        let home = worth_query_open::HomeBuilder::<Mounting>::new(
            RamMedia::new(&RamDisk::new()),
            config(),
        )
        .bind_footprint(Member::POSITION, 1, move |rank| {
            Footprint::Keys(vec![if together { rank } else { 0 }])
        })
        .bind_row_producer::<Mount>(move |r, id, rows| {
            let step = r.read_field(id, Member::BIAS)?;
            let who = r.read_field(id, Member::POSITION)?;
            for plan in plans(step, who) {
                lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
            }
            Ok(step)
        })
        .open()
        .unwrap()
        .0;
        let who = principal(&home, "rigger", OWNER);
        let session = home.session(who).unwrap();
        let ((frame, members), _) = session
            .act(Run::fresh(who, Edit {}), |d, _| {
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
            .act(Run::fresh(self.who, Edit {}), |d, _| {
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
            .act(Run::fresh(self.who, Brace {}), |d, _| {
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
