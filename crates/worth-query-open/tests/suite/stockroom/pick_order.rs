//! A picker asks which tasks can precede its own cut.
use crate::suite::fixture::{config, grant, principal, OWNER, VIEWER};
use crate::suite::one_job::{runs, SaveOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, Footprint, RebacPolicy, ScopeKey,
    TopologicalRank, WorthAction, WorthBinaryValue, WorthEntity, WorthProducer, WorthReach,
    WorthRelation,
};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Home, Run, Session, SnapshotRead};
use worth_query_open::{HomeBuilder, RamDisk, RamMedia};
use worth_query_ops::OpsDraftAdvancedExt;
use worth_query_ops::OpsReadExt;
use worth_query_ops::TraversalLimit;

#[derive(WorthEntity)]
#[worth(name = "stock.wave")]
pub struct Wave {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name="stock.task",disclosed_with=Wave)]
pub struct PickTask {
    pub wave: EntityRef<Wave>,
    pub rank: u64,
    #[worth(weak_ref = "the original task may have been cancelled")]
    pub start: Option<EntityRef<PickTask>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.member",from=PickTask,to=Wave)]
pub struct Member;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.authored",from=PickTask,to=PickTask,cross_context)]
pub struct AuthoredBefore;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.aisle",from=PickTask,to=PickTask)]
pub struct AisleBefore;

#[derive(WorthReach)]
#[worth(name="stock.pick_order",over=PickTask,along(AuthoredBefore,AisleBefore),rows=4096,edges=16384)]
pub struct PickOrder;
#[derive(WorthReach)]
#[worth(name="stock.short",over=PickTask,along(AuthoredBefore,AisleBefore),rows=39,edges=40)]
pub struct Short;
#[derive(WorthReach)]
#[worth(name="stock.exact",over=PickTask,along(AuthoredBefore,AisleBefore),rows=40,edges=39)]
pub struct Exact;
#[derive(WorthReach)]
#[worth(name="stock.shallow",over=PickTask,along(AuthoredBefore,AisleBefore),depth=1,rows=40,edges=40)]
pub struct Shallow;
#[derive(WorthReach)]
#[worth(name="stock.one",over=PickTask,along(AuthoredBefore,AisleBefore),rows=2,edges=1)]
pub struct One;
#[derive(WorthReach)]
#[worth(name="stock.authored_only",over=PickTask,along(AuthoredBefore),rows=40,edges=40)]
pub struct Authored;

#[derive(WorthReach)]
#[worth(name = "stock.unlisted", over = PickTask, along(AuthoredBefore), rows = 2, edges = 1)]
pub struct Unlisted;

#[derive(WorthAction)]
#[worth(
    name = "stock.edit",
    writes(Wave, PickTask, Member, AuthoredBefore, AisleBefore)
)]
pub struct Edit {}
#[derive(worth_query_decl::WorthReads)]
#[worth(reaches(Unlisted, Short))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), name="stock.ready", subject = PickTask, output=bool, rank=PickTask::RANK, owner=PickTask::WAVE, reads(PickTask::START), reaches(PickOrder, One))]
pub struct Ready;
/// Whether the first task comes before the second.
#[derive(WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "stock.precedes")]
pub struct Precedes(Task, Task);

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="stock.order_answer", question=Precedes, output=bool, reads(PickTask::START), outgoing(AuthoredBefore, AisleBefore), reaches(PickOrder))]
pub struct Answer;

worth_program! {
    pub struct Stockroom;
    name:"stock.world", entities:[Wave,PickTask], relations:[Member,AuthoredBefore,AisleBefore],
    topological_ranks:[TopologicalRank::new(PickTask::RANK,&Member::RELATION,&[AuthoredBefore::RELATION,AisleBefore::RELATION])],
    reaches:[PickOrder,Short,Exact,Shallow,One,Authored],
    producers: [Ready], recipes: [Answer], actions:[Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
type Task = EntityRef<PickTask>;
type Writer<'a> = Draft<'a, Stockroom, Edit>;

/// Everything but the implementation of [`Ready`].
fn builder(disk: &RamDisk) -> HomeBuilder<Stockroom> {
    worth_query_open::HomeBuilder::<Stockroom>::new(RamMedia::new(disk), config())
        .bind_footprint(PickTask::RANK, 1, |rank| Footprint::Keys(vec![rank]))
        .bind_recipe::<Answer>(|c, asked| Ok(c.reaches::<PickOrder>(asked.0, asked.1)?))
}

fn open(disk: &RamDisk) -> Home<Stockroom> {
    builder(disk)
        .bind_producer::<Ready>(|reads, id| {
            let Some(start) = reads.read_field(id, PickTask::START)? else {
                return Ok(false);
            };
            Ok(reads.reaches::<PickOrder>(start, id)?)
        })
        .open()
        .unwrap()
        .0
}

fn edit<T>(s: &Session<Stockroom>, mut f: impl FnMut(&mut Writer<'_>) -> Result<T, Error>) -> T {
    s.act(Run::fresh(s.principal(), Edit {}), |draft, _| f(draft))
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
        matches!(answer.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::ReachIncomplete{reach,limit}) if *limit==expected && *reach==name),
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
        .bind_producer::<Ready>(|reads, id| {
            let answer = reads.scoped::<Attempt>().reaches::<Unlisted>(id, id);
            assert!(answer.is_err());
            Ok(answer.unwrap_or(false))
        })
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    let result = s
        .act(Run::fresh(s.principal(), Edit {}), |w, _| tasks(w, 1))
        .and_then(Acted::executed);
    assert!(matches!(
        result,
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
}

#[test]
fn required_producer_cannot_publish_a_caught_refusal_at_the_ranked_cut() {
    let home = builder(&RamDisk::new())
        .bind_producer::<Ready>(|reads, id| {
            let Some(start) = reads.read_field(id, PickTask::START)? else {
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
        .act(Run::fresh(s.principal(), Edit {}), |w, _| {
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
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .settlement_stats::<Ready>(Some(id.id()))
            .unwrap()
            .settlement
            .executions
    };
    let produced = |id| s.pin().unwrap().output::<Ready>(id).unwrap().unwrap();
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
            let stats = worth_query_ops::OpsHome::new(&home).diagnostics();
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

mod reach;
