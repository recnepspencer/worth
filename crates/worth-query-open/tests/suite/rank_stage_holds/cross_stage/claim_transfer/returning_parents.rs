use super::*;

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
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                let step = r.read_field(id, Member::BIAS)?;
                let who = r.read_field(id, Member::POSITION)?;
                let mut raised = || -> Result<bool, ProducerStop> {
                    Ok(r.earlier()
                        .read_field(*watched.get().unwrap(), Peg::LENGTH)?
                        == 4)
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
            .bind_row_producer::<Raise>(|r, id, rows| {
                // Only rank 0's raise reads the step. The edit wakes no other, so
                // the supplier is the pool's last writer.
                if r.read_field(id, Member::POSITION)? == 0 {
                    rows.put(
                        PlanKey::word("p"),
                        NewPeg {
                            key: text("p"),
                            length: 2 + r.read_field(id, Member::BIAS)?,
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
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |_| Footprint::Keys(vec![0]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                let step = r.read_field(id, Member::BIAS)?;
                let who = r.read_field(id, Member::POSITION)?;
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
            .bind_row_producer::<Raise>(|_, _, _| Ok(0))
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
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |_| Footprint::Keys(vec![0]))
            .bind_row_producer::<Layout>(|_, _, rows| {
                let key = PlanKey::number(1);
                let row = rows.put(key, NewStud { position: 1 })?;
                rows.name(row, NamePlan::renewable_birth::<AssemblyNames>(&key))?;
                Ok(0)
            })
            .bind_row_producer::<Raise>(|_, _, _| Ok(0))
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let before = s.pin().unwrap().commit();
    let result = s
        .act(Run::fresh(who, Edit {}), |d, _| {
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
            result.as_ref().map_err(worth_query_runtime::error_inner),
            Err(worth_query_runtime::ErrorInner::ProducerDefect {
                producer,
                defect: ProducerDefect::InvalidEmission,
                ..
            }) if *producer == Layout::PRODUCER.name()
        ),
        "{result:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before);
}

#[test]
fn replacing_a_transferred_split_releases_the_parent_of_another_split() {
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_row_producer::<Layout>(|r, id, rows| {
                let step = r.read_field(id, Member::BIAS)?;
                let plan = match (r.read_field(id, Member::POSITION)?, step) {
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
            .bind_row_producer::<Raise>(|_, _, _| Ok(0))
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
