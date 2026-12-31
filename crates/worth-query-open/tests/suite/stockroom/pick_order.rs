//! A picker asks which tasks can precede its own cut.
use crate::suite::fixture::{config, grant, principal, OWNER, VIEWER};
use crate::suite::one_job::{runs, SaveOnce};
use worth_query_decl::lowering::{Footprint, TopologicalRank, WorthRelation};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey, WorthBinaryValue,
    WorthEntity, WorthProducer, WorthReach,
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
    #[worth(rank(group = Member, along(AuthoredBefore, AisleBefore)))]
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

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.pick_order_op")]
#[repr(u8)]
pub enum PickOrderOp {
    SeedTasks {
        count: u64,
    } = 1,
    RelateAuthored {
        from: Task,
        to: Task,
    } = 2,
    RelateAisle {
        from: Task,
        to: Task,
    } = 3,
    UnrelateAuthored {
        from: Task,
        to: Task,
    } = 4,
    UnrelateAisle {
        from: Task,
        to: Task,
    } = 5,
    SetStart {
        task: Task,
        start: Option<Task>,
    } = 6,
    SetRank {
        task: Task,
        rank: u64,
    } = 7,
    ChainAuthored {
        tasks: Vec<Task>,
    } = 8,
    AssertShortRowsAndExact {
        from: Task,
        to: Task,
    } = 9,
    AssertOneEdges {
        from: Task,
        to: Task,
    } = 10,
    AssertPickOrder {
        from: Task,
        to: Task,
    } = 11,
    AddHiddenBridges {
        scope_name: worth_query_decl::BoundedString<64>,
        from: Task,
        to: Task,
        count: u64,
        crowded: bool,
    } = 12,
}

pub type Edit = EditStock;
#[worth_query_host::action(
    name = "stock.edit",
    writes(Wave, PickTask, Member, AuthoredBefore, AisleBefore)
)]
pub fn edit_stock(
    w: &mut Draft<'_, Stockroom, Edit>,
    ops: worth_query_decl::BoundedVec<PickOrderOp, 4096>,
) -> Result<Vec<Task>, Error> {
    let mut out = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            PickOrderOp::SeedTasks { count } => out.extend(tasks(w, count)?),
            PickOrderOp::RelateAuthored { from, to } => w.relate::<AuthoredBefore>(from, to)?,
            PickOrderOp::RelateAisle { from, to } => w.relate::<AisleBefore>(from, to)?,
            PickOrderOp::UnrelateAuthored { from, to } => w.unrelate::<AuthoredBefore>(from, to)?,
            PickOrderOp::UnrelateAisle { from, to } => w.unrelate::<AisleBefore>(from, to)?,
            PickOrderOp::SetStart { task, start } => w.set(task, PickTask::START, start)?,
            PickOrderOp::SetRank { task, rank } => w.set(task, PickTask::RANK, rank)?,
            PickOrderOp::ChainAuthored { tasks } => {
                for pair in tasks.windows(2) {
                    w.relate::<AuthoredBefore>(pair[0], pair[1])?;
                }
            }
            PickOrderOp::AssertShortRowsAndExact { from, to } => {
                limit(
                    w.reaches::<Short>(from, to),
                    "stock.short",
                    TraversalLimit::Rows,
                );
                assert!(w.reaches::<Exact>(from, to)?);
            }
            PickOrderOp::AssertOneEdges { from, to } => {
                limit(
                    w.reaches::<One>(from, to),
                    "stock.one",
                    TraversalLimit::Edges,
                );
            }
            PickOrderOp::AssertPickOrder { from, to } => {
                assert!(w.reaches::<PickOrder>(from, to)?);
            }
            PickOrderOp::AddHiddenBridges {
                scope_name,
                from,
                to,
                count,
                crowded,
            } => {
                let hidden = tasks(w.in_scope(ScopeKey::named(scope_name.as_str())), count)?;
                if crowded {
                    for &id in &hidden {
                        w.relate::<AuthoredBefore>(from, id)?;
                        w.relate::<AuthoredBefore>(id, to)?;
                    }
                }
                out.extend(hidden);
            }
        }
    }
    Ok(out)
}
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
#[worth(name="stock.order_answer", question=Precedes, output=bool, reads(PickTask::START), outgoing(AuthoredBefore, AisleBefore), reaches(PickOrder), memo = none)]
pub struct Answer;

worth_program! {
    pub struct Stockroom;
    name:"stock.world",
    declare: [PickOrder,Short,Exact,Shallow,One,Authored, Wave,PickTask, Ready, Edit, Answer, Member,AuthoredBefore,AisleBefore],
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

fn edit(s: &Session<Stockroom>, ops: Vec<PickOrderOp>) -> Vec<Task> {
    s.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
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
    let ids = edit(&s, vec![PickOrderOp::SeedTasks { count: n }]);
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
    edit(
        &s,
        vec![
            PickOrderOp::ChainAuthored {
                tasks: v[..40].to_vec(),
            },
            PickOrderOp::AssertShortRowsAndExact {
                from: v[0],
                to: v[39],
            },
        ],
    );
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
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![PickOrderOp::SeedTasks { count: 1 }])
                .unwrap(),
        }))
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
    let v = edit(&s, vec![PickOrderOp::SeedTasks { count: 3 }]);
    let result = s
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![
                PickOrderOp::RelateAuthored {
                    from: v[0],
                    to: v[1],
                },
                PickOrderOp::RelateAisle {
                    from: v[1],
                    to: v[2],
                },
                PickOrderOp::SetStart {
                    task: v[2],
                    start: Some(v[0]),
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed);
    limit(result.map(|_| true), "stock.one", TraversalLimit::Edges);
    assert!(!s.pin().unwrap().reaches::<PickOrder>(v[0], v[2]).unwrap());
}

#[test]
fn shared_operand_stops_at_each_ranked_cut_and_empty_tails_wake_once() {
    let (home, s, v) = world(6);
    let (start, tail, cut, later, end) = (v[0], v[1], v[2], v[3], v[4]);
    edit(
        &s,
        vec![
            PickOrderOp::RelateAuthored {
                from: start,
                to: tail,
            },
            PickOrderOp::RelateAisle {
                from: start,
                to: later,
            },
            PickOrderOp::SetStart {
                task: cut,
                start: Some(start),
            },
            PickOrderOp::SetStart {
                task: end,
                start: Some(start),
            },
        ],
    );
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
    edit(
        &s,
        vec![PickOrderOp::RelateAuthored {
            from: later,
            to: end,
        }],
    );
    assert_eq!((executions(cut), executions(end)), (before.0, before.1 + 1));
    assert!(!produced(cut) && produced(end));
    edit(
        &s,
        vec![PickOrderOp::RelateAisle {
            from: tail,
            to: cut,
        }],
    );
    assert!(produced(cut));
    assert_eq!(executions(cut), before.0 + 1);
    let p = s.pin().unwrap();
    assert!(p.reaches::<PickOrder>(start, cut).unwrap());
    assert!(!p.reaches::<Authored>(start, cut).unwrap());
}

#[test]
fn rank_excludes_only_settled_branches_and_target_stops_before_next_relation() {
    let (_home, s, v) = world(5);
    edit(
        &s,
        vec![
            PickOrderOp::RelateAuthored {
                from: v[0],
                to: v[3],
            },
            PickOrderOp::RelateAisle {
                from: v[3],
                to: v[4],
            },
            PickOrderOp::AssertOneEdges {
                from: v[0],
                to: v[2],
            },
        ],
    );
    assert!(!s.pin().unwrap().reaches::<One>(v[0], v[2]).unwrap());
    edit(
        &s,
        vec![
            PickOrderOp::RelateAisle {
                from: v[0],
                to: v[1],
            },
            PickOrderOp::RelateAuthored {
                from: v[4],
                to: v[2],
            },
            PickOrderOp::AssertPickOrder {
                from: v[0],
                to: v[2],
            },
        ],
    );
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
            edit(&s, vec![PickOrderOp::ChainAuthored { tasks: v.clone() }]);
            let stats = worth_query_ops::OpsHome::new(&home).diagnostics();
            let before = stats.rank_reads();
            edit(
                &s,
                vec![PickOrderOp::RelateAisle {
                    from: v[0],
                    to: v[2],
                }],
            );
            assert_eq!(stats.rank_reads() - before, 2, "{size} tasks");
            let (rows, edges) = stats.reach_visits();
            assert!(s.pin().unwrap().reaches::<One>(v[0], v[1]).unwrap());
            assert_eq!(stats.reach_visits(), (rows + 2, edges + 1));
            let before = stats.rank_reads();
            edit(
                &s,
                vec![PickOrderOp::UnrelateAisle {
                    from: v[0],
                    to: v[2],
                }],
            );
            assert_eq!(stats.rank_reads(), before);
            if size == 10 {
                edit(
                    &s,
                    vec![
                        PickOrderOp::UnrelateAuthored {
                            from: v[0],
                            to: v[1],
                        },
                        PickOrderOp::RelateAisle {
                            from: v[1],
                            to: v[0],
                        },
                    ],
                );
                assert!(stats.rank_reads() - before >= size);
                let p = s.pin().unwrap();
                assert!(p.row(v[1]).unwrap().rank < p.row(v[0]).unwrap().rank);
            }
        }
    }
}

mod reach;
