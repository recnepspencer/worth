use super::*;

/// Rank 1 first repeats rank 0's split of `q`. Rank 0's raise then runs it
/// again with a split of `p`. The sides look alike, so a holder kept from
/// the first request would carry the wrong parent.
#[test]
fn a_rewritten_request_does_not_keep_the_holders_of_its_first_parent() {
    let watch = Arc::new(OnceLock::new());
    let watched = watch.clone();
    let runs = Arc::new(Mutex::new(Vec::new()));
    let seen = runs.clone();
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                let step = r.read_field(id, Member::BIAS)?;
                let plan = match (r.read_field(id, Member::POSITION)?, step) {
                    (0, 0) => "q:3=old p:4=new",
                    (0, 1 | 2) => "k:1<q#1 n:2<q#2 p:4=new",
                    (1, 3) => {
                        let frame = r.read_field(id, Member::FRAME)?;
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
            .bind_row_producer::<Raise>(move |r, id, rows| {
                // Editing the pegs subscribes this raise to `p`. After that only
                // the layout's own change wakes it.
                if r.read_field(id, Member::PEGS)?.as_str() == "watch"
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
    s.act(Run::fresh(Edit {
        op: ClaimEditOp::SetPegs {
            member: members[0],
            pegs: text("watch"),
        },
    }))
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
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |_| Footprint::Keys(vec![0]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                let step = r.read_field(id, Member::BIAS)?;
                let plan = match (r.read_field(id, Member::POSITION)?, step) {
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
            .bind_row_producer::<Raise>(|_, _, _| Ok(0))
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
