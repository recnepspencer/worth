//! A picker asks which tasks can precede its own cut.
use crate::suite::fixture::{config, grant, principal, OWNER, VIEWER};
use crate::suite::one_job::{runs, SaveOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, Footprint, RebacPolicy, ScopeKey,
    TopologicalRank, WorthAction, WorthBinaryValue, WorthProducer, WorthQuestion, WorthReach,
    WorthRelation, WorthSchema,
};
use worth_query_host::{
    Acted, Draft, Error, GrantTarget, Home, HomeBuilder, ProducerDefect, RamDisk, RamMedia, Run,
    Session, SnapshotRead, TraversalLimit,
};

#[derive(WorthSchema)]
#[worth(entity = "stock.wave")]
pub struct Wave {
    pub number: u64,
}

#[derive(WorthSchema)]
#[worth(entity="stock.task",disclosed_with=Wave)]
pub struct PickTask {
    pub wave: EntityRef<Wave>,
    pub rank: u64,
    #[worth(weak_ref = "the original task may have been cancelled")]
    pub start: Option<EntityRef<PickTask>>,
}

#[derive(WorthSchema)]
#[worth(relation="stock.member",from=PickTask,to=Wave)]
pub struct Member;
#[derive(WorthSchema)]
#[worth(relation="stock.authored",from=PickTask,to=PickTask,cross_context)]
pub struct AuthoredBefore;
#[derive(WorthSchema)]
#[worth(relation="stock.aisle",from=PickTask,to=PickTask)]
pub struct AisleBefore;

#[derive(WorthReach)]
#[worth(reach="stock.pick_order",over=PickTask,along(AuthoredBefore,AisleBefore),rows=4096,edges=16384)]
pub struct PickOrder;
#[derive(WorthReach)]
#[worth(reach="stock.short",over=PickTask,along(AuthoredBefore,AisleBefore),rows=39,edges=40)]
pub struct Short;
#[derive(WorthReach)]
#[worth(reach="stock.exact",over=PickTask,along(AuthoredBefore,AisleBefore),rows=40,edges=39)]
pub struct Exact;
#[derive(WorthReach)]
#[worth(reach="stock.shallow",over=PickTask,along(AuthoredBefore,AisleBefore),depth=1,rows=40,edges=40)]
pub struct Shallow;
#[derive(WorthReach)]
#[worth(reach="stock.one",over=PickTask,along(AuthoredBefore,AisleBefore),rows=2,edges=1)]
pub struct One;
#[derive(WorthReach)]
#[worth(reach="stock.authored_only",over=PickTask,along(AuthoredBefore),rows=40,edges=40)]
pub struct Authored;

#[derive(WorthReach)]
#[worth(reach = "stock.unlisted", over = PickTask, along(AuthoredBefore), rows = 2, edges = 1)]
pub struct Unlisted;

#[derive(WorthAction)]
#[worth(
    action = "stock.edit",
    writes(Wave, PickTask, Member, AuthoredBefore, AisleBefore)
)]
pub struct Edit {}
#[derive(worth_query_decl::WorthReads)]
#[worth(reaches(Unlisted, Short))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), producer="stock.ready", subject = PickTask, output=bool, rank=PickTask::RANK, owner=PickTask::WAVE, reads(PickTask::START), reaches(PickOrder, One))]
pub struct Ready;
/// Whether the first task comes before the second.
#[derive(WorthBinaryValue)]
#[worth(namespace = "stock.precedes")]
pub struct Precedes(Task, Task);
impl WorthQuestion for Precedes {}
#[derive(WorthProducer)]
#[worth(producer="stock.order_answer", evaluation=fresh, question=Precedes, output=bool, reads(PickTask::START), outgoing(AuthoredBefore, AisleBefore), reaches(PickOrder))]
pub struct Answer;

worth_program! {
    pub struct Stockroom;
    name:"stock.world", entities:[Wave,PickTask], relations:[Member,AuthoredBefore,AisleBefore],
    topological_ranks:[TopologicalRank::new(PickTask::RANK,&Member::RELATION,&[AuthoredBefore::RELATION,AisleBefore::RELATION])],
    reaches:[PickOrder,Short,Exact,Shallow,One,Authored],
    producers:[Ready,Answer], actions:[Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
type Task = EntityRef<PickTask>;
type Writer<'a> = Draft<'a, Stockroom, Edit>;

/// Everything but the implementation of [`Ready`].
fn builder(disk: &RamDisk) -> HomeBuilder<Stockroom> {
    Home::<Stockroom>::builder(RamMedia::new(disk), config())
        .footprint(PickTask::RANK, |rank| Footprint::Keys(vec![rank]))
        .recipe::<Answer>(|c, asked| Ok(c.reaches::<PickOrder>(asked.0, asked.1)?))
}

fn open(disk: &RamDisk) -> Home<Stockroom> {
    builder(disk)
        .produce::<Ready>(|reads, id| {
            let Some(start) = reads.field(id, PickTask::START)? else {
                return Ok(false);
            };
            Ok(reads.reaches::<PickOrder>(start, id)?)
        })
        .open()
        .unwrap()
        .0
}

fn edit<T>(s: &Session<Stockroom>, f: impl FnMut(&mut Writer<'_>) -> Result<T, Error>) -> T {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn tasks(w: &mut Writer<'_>, count: u64) -> Result<Vec<Task>, Error> {
    let wave = w.insert(Wave { number: 1 })?;
    (0..count)
        .map(|rank| {
            let id = w.insert(PickTask {
                wave,
                rank,
                start: None,
            })?;
            w.relate::<Member>(id, wave)?;
            Ok(id)
        })
        .collect()
}

fn world(n: u64) -> (Home<Stockroom>, Session<Stockroom>, Vec<Task>) {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    let ids = edit(&s, |w| tasks(w, n));
    (home, s, ids)
}

fn limit(answer: Result<bool, Error>, name: &str, expected: TraversalLimit) {
    assert!(
        matches!(answer, Err(Error::ReachIncomplete{reach,limit}) if limit==expected && reach==name),
        "{answer:?}"
    );
}

#[test]
fn exact_row_edge_and_depth_bounds_distinguish_closed_from_unfinished() {
    let (_home, s, v) = world(41);
    assert!(edit(&s, |w| {
        for pair in v[..40].windows(2) {
            w.relate::<AuthoredBefore>(pair[0], pair[1])?;
        }
        limit(
            w.reaches::<Short>(v[0], v[39]),
            "stock.short",
            TraversalLimit::Rows,
        );
        w.reaches::<Exact>(v[0], v[39])
    }));
    let p = s.pin().unwrap();
    assert!(p.reaches::<PickOrder>(v[0], v[0]).unwrap());
    assert!(p.reaches::<Exact>(v[0], v[39]).unwrap());
    assert!(!p.reaches::<Exact>(v[0], v[40]).unwrap());
    limit(
        p.reaches::<Short>(v[0], v[39]),
        "stock.short",
        TraversalLimit::Rows,
    );
    limit(
        p.reaches::<Shallow>(v[0], v[2]),
        "stock.shallow",
        TraversalLimit::Depth,
    );
    assert!(!p.reaches::<Shallow>(v[38], v[40]).unwrap());
    limit(
        p.reaches::<One>(v[0], v[2]),
        "stock.one",
        TraversalLimit::Edges,
    );
    assert!(p.reaches::<One>(v[0], v[1]).unwrap());
    assert!(!p.reaches::<One>(v[1], v[0]).unwrap());
}

#[test]
fn catching_an_undeclared_reach_cannot_publish_a_required_output() {
    let home = builder(&RamDisk::new())
        .produce::<Ready>(|reads, id| {
            let answer = reads.scoped::<Attempt>().reaches::<Unlisted>(id, id);
            assert!(answer.is_err());
            Ok(answer.unwrap_or(false))
        })
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    let result = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |w| tasks(w, 1))
        .and_then(Acted::executed);
    assert!(matches!(
        result,
        Err(Error::ProducerDefect {
            defect: ProducerDefect::Undeclared,
            ..
        })
    ));
}

#[test]
fn required_producer_cannot_publish_a_caught_refusal_at_the_ranked_cut() {
    let home = builder(&RamDisk::new())
        .produce::<Ready>(|reads, id| {
            let Some(start) = reads.field(id, PickTask::START)? else {
                return Ok(false);
            };
            Ok(reads.reaches::<One>(start, id).unwrap_or(false))
        })
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    let v = edit(&s, |w| tasks(w, 3));
    let result = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |w| {
            w.relate::<AuthoredBefore>(v[0], v[1])?;
            w.relate::<AisleBefore>(v[1], v[2])?;
            w.set(v[2], PickTask::START, Some(v[0]))
        })
        .and_then(Acted::executed);
    limit(result.map(|_| true), "stock.one", TraversalLimit::Edges);
    assert!(!s.pin().unwrap().reaches::<PickOrder>(v[0], v[2]).unwrap());
}

#[test]
fn shared_operand_stops_at_each_ranked_cut_and_empty_tails_wake_once() {
    let (home, s, v) = world(6);
    let (start, tail, cut, later, end) = (v[0], v[1], v[2], v[3], v[4]);
    edit(&s, |w| {
        w.relate::<AuthoredBefore>(start, tail)?;
        w.relate::<AisleBefore>(start, later)?;
        w.set(cut, PickTask::START, Some(start))?;
        w.set(end, PickTask::START, Some(start))
    });
    let executions = |id: Task| {
        home.diagnostics()
            .settlement_stats::<Ready>(Some(id.id()))
            .unwrap()
            .settlement
            .executions
    };
    let produced = |id| s.pin().unwrap().produced::<Ready>(id).unwrap().unwrap();
    let before = (executions(cut), executions(end));
    assert!(!produced(cut) && !produced(end));
    edit(&s, |w| w.relate::<AuthoredBefore>(later, end));
    assert_eq!((executions(cut), executions(end)), (before.0, before.1 + 1));
    assert!(!produced(cut) && produced(end));
    edit(&s, |w| w.relate::<AisleBefore>(tail, cut));
    assert!(produced(cut));
    assert_eq!(executions(cut), before.0 + 1);
    let p = s.pin().unwrap();
    assert!(p.reaches::<PickOrder>(start, cut).unwrap());
    assert!(!p.reaches::<Authored>(start, cut).unwrap());
}

#[test]
fn rank_excludes_only_settled_branches_and_target_stops_before_next_relation() {
    let (_home, s, v) = world(5);
    edit(&s, |w| {
        w.relate::<AuthoredBefore>(v[0], v[3])?;
        w.relate::<AisleBefore>(v[3], v[4])?;
        limit(
            w.reaches::<One>(v[0], v[2]),
            "stock.one",
            TraversalLimit::Edges,
        );
        Ok(())
    });
    assert!(!s.pin().unwrap().reaches::<One>(v[0], v[2]).unwrap());
    edit(&s, |w| {
        w.relate::<AisleBefore>(v[0], v[1])?;
        w.relate::<AuthoredBefore>(v[4], v[2])?;
        assert!(w.reaches::<PickOrder>(v[0], v[2])?);
        Ok(())
    });
    let p = s.pin().unwrap();
    assert!(p.reaches::<One>(v[0], v[3]).unwrap());
    assert!(p.reaches::<PickOrder>(v[0], v[2]).unwrap());
}

#[test]
fn hidden_bridge_spends_no_visible_row_or_edge_and_cannot_change_refusal() {
    for crowded in [false, true] {
        let (home, s, v) = world(4);
        let reader = home.session(principal(&home, "clerk", VIEWER)).unwrap();
        let private = ScopeKey::named("private");
        grant(
            &home,
            ("hidden", s.principal()),
            OWNER,
            GrantTarget::Scope(private),
        );
        let hidden = edit(&s, |w| {
            w.relate::<AisleBefore>(v[0], v[1])?;
            w.relate::<AisleBefore>(v[1], v[2])?;
            let hidden = tasks(w.in_scope(private), 3)?;
            if crowded {
                for &id in &hidden {
                    w.relate::<AuthoredBefore>(v[0], id)?;
                    w.relate::<AuthoredBefore>(id, v[3])?;
                }
            }
            Ok(hidden)
        });
        let p = reader.pin().unwrap();
        let stats = home.diagnostics();
        let (rows, edges) = stats.reach_visits();
        assert!(!p.reaches::<PickOrder>(hidden[0], hidden[0]).unwrap());
        assert!(!p.reaches::<PickOrder>(v[0], v[3]).unwrap());
        assert_eq!(stats.reach_visits(), (rows + 3, edges + 2));
        assert!(p.reaches::<One>(v[0], v[1]).unwrap());
        limit(
            p.reaches::<One>(v[0], v[2]),
            "stock.one",
            TraversalLimit::Edges,
        );
        assert_eq!(
            s.pin()
                .unwrap()
                .edge::<AuthoredBefore>(v[0], hidden[0])
                .unwrap(),
            crowded
        );
    }
}

#[test]
fn memo_records_empty_union_tails_and_ignores_unvisited_ranges_after_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "picker", OWNER);
    let s = home.session(who).unwrap();
    let v = edit(&s, |w| {
        let v = tasks(w, 5)?;
        w.relate::<AuthoredBefore>(v[0], v[1])?;
        Ok(v)
    });
    let ask = |home: &Home<Stockroom>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let ask = || home.save::<Answer>(&pin, Precedes(v[0], v[2])).unwrap();
        runs::<_, Answer, _>(home, &pin, ask)
    };
    assert_eq!(ask(&home), (false, 1));
    drop(s);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let s = home.session(who).unwrap();
    assert_eq!(ask(&home), (false, 0));
    // The reopened memo observed the target's rank, not its other fields.
    edit(&s, |w| w.set(v[2], PickTask::START, Some(v[0])));
    assert_eq!(ask(&home), (false, 0));
    edit(&s, |w| w.set(v[2], PickTask::RANK, 5));
    assert_eq!(ask(&home), (false, 1));
    let before = home.diagnostics().rank_reads();
    edit(&s, |w| w.relate::<AuthoredBefore>(v[3], v[4]));
    assert_eq!(home.diagnostics().rank_reads() - before, 2);
    assert_eq!(ask(&home), (false, 0));
    edit(&s, |w| w.relate::<AisleBefore>(v[1], v[2]));
    assert_eq!(ask(&home), (true, 1));
    assert_eq!(ask(&home), (true, 0));
}

mod scale {
    use super::*;
    #[test]
    fn edge_only_repair_reads_two_ranks_at_every_owner_size() {
        for size in [10, 500, 5000] {
            let (home, s, v) = world(size);
            edit(&s, |w| {
                for pair in v.windows(2) {
                    w.relate::<AuthoredBefore>(pair[0], pair[1])?;
                }
                Ok(())
            });
            let stats = home.diagnostics();
            let before = stats.rank_reads();
            edit(&s, |w| w.relate::<AisleBefore>(v[0], v[2]));
            assert_eq!(stats.rank_reads() - before, 2, "{size} tasks");
            let (rows, edges) = stats.reach_visits();
            assert!(s.pin().unwrap().reaches::<One>(v[0], v[1]).unwrap());
            assert_eq!(stats.reach_visits(), (rows + 2, edges + 1));
            let before = stats.rank_reads();
            edit(&s, |w| w.unrelate::<AisleBefore>(v[0], v[2]));
            assert_eq!(stats.rank_reads(), before);
            if size == 10 {
                edit(&s, |w| {
                    w.unrelate::<AuthoredBefore>(v[0], v[1])?;
                    w.relate::<AisleBefore>(v[1], v[0])
                });
                assert!(stats.rank_reads() - before >= size);
                let p = s.pin().unwrap();
                assert!(p.row(v[1]).unwrap().rank < p.row(v[0]).unwrap().rank);
            }
        }
    }
}
#[test]
fn assembly_rejects_a_reach_outside_the_installed_family() {
    use worth_query_decl::{ProgramDecl, WorthProgram};
    let parts = Stockroom::PARTS;
    const PARTIAL: &[TopologicalRank] = &[TopologicalRank::new(
        PickTask::RANK,
        &Member::RELATION,
        &[AuthoredBefore::RELATION],
    )];
    for invalid in [
        worth_query_decl::ProgramParts {
            topological_ranks: &[],
            ..parts
        },
        worth_query_decl::ProgramParts {
            topological_ranks: PARTIAL,
            ..parts
        },
    ] {
        assert!(matches!(
            ProgramDecl::assemble(Stockroom::NAME, 1, &invalid),
            Err(worth_query_decl::Error::InvalidDeclaration { .. })
        ));
    }
    ProgramDecl::of::<Stockroom>().unwrap();
}

#[test]
fn reach_vector_agrees_with_both_models() {
    use crate::suite::lean_vectors::{definition, numbers};
    let reach = include_str!("../../../../../proofs/lean/relational/Reach.lean");
    let ranked =
        include_str!("../../../../../proofs/lean/composition/ranked_reach/RankedReach.lean");
    let (_home, s, v) = world(4);
    edit(&s, |w| {
        for (id, rank) in v.iter().zip(numbers(definition(ranked, "hints"))) {
            w.set(*id, PickTask::RANK, rank)?;
        }
        let edges = numbers(definition(ranked, "mixed"));
        let index = |at: usize| v[edges[at] as usize];
        w.relate::<AuthoredBefore>(index(0), index(1))?;
        w.relate::<AisleBefore>(index(2), index(3))
    });
    let p = s.pin().unwrap();
    let yes = u64::from(p.reaches::<PickOrder>(v[0], v[2]).unwrap());
    let no = u64::from(p.reaches::<PickOrder>(v[0], v[3]).unwrap());
    let mut repaired: Vec<_> = v.iter().map(|id| p.row(*id).unwrap().rank).collect();
    repaired.extend([yes, no]);
    assert_eq!(repaired, numbers(definition(ranked, "settled_vector")));
    let truncated = match p.reaches::<Shallow>(v[0], v[2]) {
        Err(Error::ReachIncomplete {
            limit: TraversalLimit::Depth,
            ..
        }) => 2,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        numbers(definition(reach, "reach_vector")),
        [
            u64::from(p.reaches::<PickOrder>(v[0], v[0]).unwrap()),
            yes,
            no,
            truncated,
            u64::from(p.reaches::<One>(v[1], v[0]).unwrap())
        ]
    );
}

#[test]
fn seeded_link_and_unlink_sequence_agrees_with_transitive_closure() {
    let (_home, s, v) = world(8);
    let mut edges = [[false; 8]; 8];
    let mut seed = 571_u64;
    for _ in 0..400 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a = (seed >> 32) as usize % 7;
        let b = a + 1 + (seed >> 48) as usize % (7 - a);
        edit(&s, |w| match ((a + b).is_multiple_of(2), edges[a][b]) {
            (true, false) => w.relate::<AuthoredBefore>(v[a], v[b]),
            (false, false) => w.relate::<AisleBefore>(v[a], v[b]),
            (true, true) => w.unrelate::<AuthoredBefore>(v[a], v[b]),
            (false, true) => w.unrelate::<AisleBefore>(v[a], v[b]),
        });
        edges[a][b] = !edges[a][b];
        let mut paths = edges;
        for k in 0..8 {
            paths[k][k] = true;
            for i in 0..8 {
                for j in 0..8 {
                    paths[i][j] |= paths[i][k] && paths[k][j];
                }
            }
        }
        let pin = s.pin().unwrap();
        for (i, j) in [(a, b), (0, 7), (b, a)] {
            assert_eq!(pin.reaches::<PickOrder>(v[i], v[j]).unwrap(), paths[i][j]);
        }
    }
}

#[test]
fn a_reach_installed_for_other_callers_is_not_a_producer_input() {
    let home = builder(&RamDisk::new())
        .produce::<Ready>(|reads, id| {
            Ok(reads
                .scoped::<Attempt>()
                .reaches::<Short>(id, id)
                .unwrap_or(false))
        })
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    let before = s.pin().unwrap().commit();
    let result = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |w| tasks(w, 1))
        .and_then(Acted::executed);
    assert!(matches!(
        result,
        Err(Error::ProducerDefect {
            defect: ProducerDefect::Undeclared,
            ..
        })
    ));
    assert_eq!(before, s.pin().unwrap().commit());
}
