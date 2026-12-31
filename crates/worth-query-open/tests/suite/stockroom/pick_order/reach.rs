use super::*;
use worth_query_ops::OpsReadExt;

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
        let hidden = edit(
            &s,
            vec![
                PickOrderOp::RelateAisle {
                    from: v[0],
                    to: v[1],
                },
                PickOrderOp::RelateAisle {
                    from: v[1],
                    to: v[2],
                },
                PickOrderOp::AddHiddenBridges {
                    scope_name: worth_query_decl::BoundedString::new("private").unwrap(),
                    from: v[0],
                    to: v[3],
                    count: 3,
                    crowded,
                },
            ],
        );
        let p = reader.pin().unwrap();
        let stats = worth_query_ops::OpsHome::new(&home).diagnostics();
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
    let v = edit(&s, vec![PickOrderOp::SeedTasks { count: 5 }]);
    edit(
        &s,
        vec![PickOrderOp::RelateAuthored {
            from: v[0],
            to: v[1],
        }],
    );
    let ask = |home: &Home<Stockroom>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let ask = || home.save::<Answer>(&pin, Precedes(v[0], v[2])).unwrap();
        runs::<_, Answer, _>(home, &pin, ask)
    };
    assert_eq!(ask(&home), (false, 1));
    drop(s);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let s = home.session(who).unwrap();
    assert_eq!(ask(&home), (false, 0));
    // The reopened memo observed the target's rank, not its other fields.
    edit(
        &s,
        vec![PickOrderOp::SetStart {
            task: v[2],
            start: Some(v[0]),
        }],
    );
    assert_eq!(ask(&home), (false, 0));
    edit(
        &s,
        vec![PickOrderOp::SetRank {
            task: v[2],
            rank: 5,
        }],
    );
    assert_eq!(ask(&home), (false, 1));
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .rank_reads();
    edit(
        &s,
        vec![PickOrderOp::RelateAuthored {
            from: v[3],
            to: v[4],
        }],
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .rank_reads()
            - before,
        2
    );
    assert_eq!(ask(&home), (false, 0));
    edit(
        &s,
        vec![PickOrderOp::RelateAisle {
            from: v[1],
            to: v[2],
        }],
    );
    assert_eq!(ask(&home), (true, 1));
    assert_eq!(ask(&home), (true, 0));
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
        worth_query_decl::lowering::ProgramParts {
            topological_ranks: &[],
            ..parts
        },
        worth_query_decl::lowering::ProgramParts {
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
    let reach = include_str!("../../../../../../proofs/lean/relational/Reach.lean");
    let ranked =
        include_str!("../../../../../../proofs/lean/composition/ranked_reach/RankedReach.lean");
    let (_home, s, v) = world(4);
    let mut ops: Vec<PickOrderOp> = v
        .iter()
        .zip(numbers(definition(ranked, "hints")))
        .map(|(&task, rank)| PickOrderOp::SetRank { task, rank })
        .collect();
    let edges = numbers(definition(ranked, "mixed"));
    let index = |at: usize| v[edges[at] as usize];
    ops.push(PickOrderOp::RelateAuthored {
        from: index(0),
        to: index(1),
    });
    ops.push(PickOrderOp::RelateAisle {
        from: index(2),
        to: index(3),
    });
    edit(&s, ops);
    let p = s.pin().unwrap();
    let yes = u64::from(p.reaches::<PickOrder>(v[0], v[2]).unwrap());
    let no = u64::from(p.reaches::<PickOrder>(v[0], v[3]).unwrap());
    let mut repaired: Vec<_> = v.iter().map(|id| p.row(*id).unwrap().rank).collect();
    repaired.extend([yes, no]);
    assert_eq!(repaired, numbers(definition(ranked, "settled_vector")));
    let truncated = match p
        .reaches::<Shallow>(v[0], v[2])
        .map_err(worth_query_runtime::error_into_inner)
    {
        Err(worth_query_runtime::ErrorInner::ReachIncomplete {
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
        let op = match ((a + b).is_multiple_of(2), edges[a][b]) {
            (true, false) => PickOrderOp::RelateAuthored {
                from: v[a],
                to: v[b],
            },
            (false, false) => PickOrderOp::RelateAisle {
                from: v[a],
                to: v[b],
            },
            (true, true) => PickOrderOp::UnrelateAuthored {
                from: v[a],
                to: v[b],
            },
            (false, true) => PickOrderOp::UnrelateAisle {
                from: v[a],
                to: v[b],
            },
        };
        edit(&s, vec![op]);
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
        .bind_producer::<Ready>(|reads, id| {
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
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![PickOrderOp::SeedTasks { count: 1 }])
                .unwrap(),
        }))
        .and_then(Acted::executed);
    assert!(matches!(
        result,
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
    assert_eq!(before, s.pin().unwrap().commit());
}
