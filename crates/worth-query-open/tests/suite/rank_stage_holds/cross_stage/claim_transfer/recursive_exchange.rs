use super::*;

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
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |_| Footprint::Keys(vec![0]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                let step = r.read_field(id, Member::BIAS)?;
                let plan = match (r.read_field(id, Member::POSITION)?, step) {
                    (1, 0) => roots,
                    (1, 1) | (0, 2) => children,
                    (2, 1) if wake == Wake::Raise => {
                        let frame = r.read_field(id, Member::FRAME)?;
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
                let beacon = match (r.read_field(id, Member::POSITION)?, step) {
                    (1, 0 | 1) if named => "z:9=z",
                    (1, 2) if wake == Wake::Name => "z:9!",
                    _ => "",
                };
                lay::<_, AssemblyNames, Stud>(rows, beacon, |_, position| NewStud { position })?;
                Ok(step)
            })
            .bind_row_producer::<Raise>(move |r, id, rows| {
                if wake == Wake::Raise
                    && r.read_field(id, Member::POSITION)? == 1
                    && r.read_field(id, Member::BIAS)? == 2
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
        s.act(Run::fresh(who, Edit {}), |d, _| {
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
        s.act(Run::fresh(who, Edit {}), |d, _| {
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
