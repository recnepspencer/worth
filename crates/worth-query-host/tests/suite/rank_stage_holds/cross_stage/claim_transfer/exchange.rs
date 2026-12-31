use super::*;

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
pub(super) enum Wake {
    Edit,
    Raise,
    /// An explicit retirement of a sibling's name, seen once names settle.
    Name,
    /// A sibling's name whose row was omitted. It retires only when the pool
    /// closes, which leaves no round to write the transferred rows again.
    Omission,
}

pub(super) fn recursive_exchange(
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
