use super::*;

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
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |_| Footprint::Keys(vec![0]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                let step = r.read_field(id, Member::BIAS)?;
                let plan = match (r.read_field(id, Member::POSITION)?, step) {
                    (1, 0) => roots,
                    (1, 1 | 2) | (0, 3) => children,
                    _ => "",
                };
                lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
                Ok(step)
            })
            .bind_row_producer::<Raise>(move |r, id, rows| {
                if r.read_field(id, Member::POSITION)? == 2
                    && r.read_field(id, Member::BIAS)? == 2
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
    s.act(Run::fresh(Edit {
        op: ClaimEditOp::RelateTether { frame, peg: raised },
    }))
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
    let home =
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Member::POSITION, 1, |_| Footprint::Keys(vec![0]))
            .bind_row_producer::<Layout>(move |r, id, rows| {
                let step = r.read_field(id, Member::BIAS)?;
                let plan = match (r.read_field(id, Member::POSITION)?, step) {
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
            .bind_row_producer::<Raise>(|_, _, _| Ok(0))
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
