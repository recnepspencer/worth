use super::fixture::{part, principal, ram_home, Cad, Edit, Part, OWNER};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, BranchProtection, CommitId, Error, PurposeId, Run, Session, SnapshotRead,
    TransactionKind, MAIN,
};
use worth_relational::Error as Rel;

fn plate(maker: &Session<Cad>) -> (EntityRef<Part>, CommitId) {
    let (row, added) = maker
        .act::<Edit, _>(Run::Fresh, maker.principal(), None, |d| {
            d.insert(part("plate", 12, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    (row, added.commit().unwrap())
}

fn set(s: &Session<Cad>, row: EntityRef<Part>, x: i64) -> CommitId {
    s.act::<Edit, _>(Run::Fresh, row.id(), None, |d| d.set(row, Part::X, x))
        .and_then(Acted::executed)
        .unwrap()
        .1
        .commit()
        .unwrap()
}

#[test]
fn a_disjoint_writer_invalidates_the_inspected_clearance() {
    let home = ram_home();
    let maker = home.session(principal(&home, "maker", OWNER)).unwrap();
    let writer = home.session(principal(&home, "writer", OWNER)).unwrap();
    let ([width, position], _) = maker
        .act::<Edit, _>(Run::Fresh, maker.principal(), None, |d| {
            Ok([
                d.insert(part("width", 10, 0))?,
                d.insert(part("position", 30, 0))?,
            ])
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = maker.branches();
    let source = branches.create("move").unwrap();
    branches.switch(source).unwrap();
    let selected = set(&maker, position, 15);
    branches.switch(MAIN).unwrap();

    let (shown, clearance) = branches
        .review_cherry_pick(selected)
        .unwrap()
        .inspect(|preview| Ok(preview.view(position)?.x - preview.view(width)?.x))
        .unwrap();
    assert_eq!(clearance, 5);
    let written = set(&writer, width, 20);
    let result = branches.land_cherry_pick(shown);
    assert!(
        matches!(result, Err(Error::HeadMoved { branch: MAIN })),
        "{result:?}"
    );
    let target = writer.pin().unwrap();
    assert_eq!(target.commit(), written);
    assert_eq!(
        (
            target.view(width).unwrap().x,
            target.view(position).unwrap().x
        ),
        (20, 30)
    );
}

#[test]
fn dropping_or_declining_a_pick_leaves_no_writes_and_repeating_it_is_unchanged() {
    let home = ram_home();
    let maker = home.session(principal(&home, "maker", OWNER)).unwrap();
    let branches = maker.branches();
    let source = branches.create("new part").unwrap();
    branches.switch(source).unwrap();
    let (row, selected) = plate(&maker);
    branches.switch(MAIN).unwrap();
    let before = maker.expected_head().unwrap();
    let feed = home.diagnostics().subscribe_transactions().unwrap();
    let names = branches.list("").unwrap();
    let writes = home.media_counters().writes;
    let stage = || branches.review_cherry_pick(selected).unwrap();
    let inspect = || stage().inspect(|v| Ok(v.view(row)?.x)).unwrap();
    drop(stage());
    let (declined, value) = inspect();
    assert_eq!(value, 12);
    drop(declined);
    assert!(matches!(
        stage().inspect::<()>(|_| Err(Error::NoMergeContribution)),
        Err(Error::NoMergeContribution)
    ));
    assert_eq!(maker.expected_head().unwrap(), before);
    assert!(!maker.pin().unwrap().exists(row).unwrap());
    assert_eq!(branches.list("").unwrap(), names);
    assert!(feed.poll().unwrap().unwrap().is_empty());
    assert_eq!(home.media_counters().writes, writes);

    let landed = branches
        .land_cherry_pick(inspect().0)
        .unwrap()
        .commit()
        .unwrap();
    let info = maker.commit_info(landed).unwrap().unwrap();
    assert_eq!(info.kind(), TransactionKind::CherryPick);
    assert_eq!(info.parents(), &[before.head()]);
    assert_eq!(info.replayed_from(), Some(selected));
    assert_eq!(feed.poll().unwrap().unwrap().len(), 1);
    let repeated = branches.land_cherry_pick(inspect().0).unwrap();
    assert!(!repeated.changed());
    assert_eq!(repeated.lsn(), 0);
    assert_eq!(maker.pin().unwrap().commit(), landed);
    assert!(feed.poll().unwrap().unwrap().is_empty());
}

#[test]
fn a_pick_is_bound_to_its_reader_branch_and_source_protection() {
    let home = ram_home();
    let maker = home.session(principal(&home, "maker", OWNER)).unwrap();
    let other = home.session(principal(&home, "other", OWNER)).unwrap();
    let b = maker.branches();
    let source = b.create("parts").unwrap();
    b.switch(source).unwrap();
    let (_, selected) = plate(&maker);
    b.switch(MAIN).unwrap();
    let before = maker.expected_head().unwrap();
    let inspect = || {
        b.review_cherry_pick(selected)
            .unwrap()
            .inspect(|_| Ok(()))
            .unwrap()
            .0
    };
    let changed = |e: Error| {
        assert!(matches!(e, Error::Relational(r) if matches!(*r, Rel::MergePlanChanged)))
    };
    changed(other.branches().land_cherry_pick(inspect()).unwrap_err());
    let changed_purpose = home
        .session(maker.principal())
        .unwrap()
        .with_purpose(Some(PurposeId::new(17)));
    changed(
        changed_purpose
            .branches()
            .land_cherry_pick(inspect())
            .unwrap_err(),
    );
    let shown = inspect();
    b.switch(source).unwrap();
    changed(b.land_cherry_pick(shown).unwrap_err());
    b.switch(MAIN).unwrap();
    let held = b.review_cherry_pick(selected).unwrap();
    let shown = inspect();
    home.governance()
        .protect(source, BranchProtection::open().forbid_merge_as_source())
        .unwrap();
    changed(b.land_cherry_pick(shown).unwrap_err());
    assert!(matches!(
        held.inspect::<()>(|_| panic!("source lost protection clearance")),
        Err(Error::ReleaseUnavailable)
    ));
    assert!(matches!(
        b.review_cherry_pick(selected),
        Err(Error::Authz(_))
    ));
    assert_eq!(maker.expected_head().unwrap(), before);
}

#[test]
fn incomplete_disclosure_hides_clean_and_conflicting_picks_like_missing_commits() {
    let twin = |conflict| {
        let home = ram_home();
        let maker = home.session(principal(&home, "maker", OWNER)).unwrap();
        let limited = home
            .session(principal(
                &home,
                "limited",
                &[Ability::Read, Ability::Write],
            ))
            .unwrap();
        let (row, _) = plate(&maker);
        let b = maker.branches();
        let source = b.create("cost").unwrap();
        b.switch(source).unwrap();
        let cost = |amount| {
            maker
                .act::<Edit, _>(Run::Fresh, row.id(), None, |d| {
                    d.set(row, Part::COST, amount)
                })
                .and_then(Acted::executed)
                .unwrap()
                .1
                .commit()
                .unwrap()
        };
        let selected = cost(8);
        b.switch(MAIN).unwrap();
        if conflict {
            cost(14);
        }
        let before = maker.expected_head().unwrap();
        let result = b.review_cherry_pick(selected);
        if conflict {
            assert!(
                matches!(result, Err(Error::Relational(e)) if matches!(*e, Rel::MergeConflicts { .. }))
            );
        } else {
            drop(result.unwrap());
        }
        let unknown = |s: &Session<Cad>, id| {
            let e = s.branches().review_cherry_pick(id).err().unwrap();
            assert!(
                matches!(&e, Error::Relational(r) if matches!(**r, Rel::UnknownCommit(c) if c == id)),
                "{e:?}"
            );
            format!("{:?}", e.spec())
        };
        let missing = CommitId::from_bytes([0xee; 32]);
        let hidden = unknown(&limited, selected);
        assert_eq!(hidden, unknown(&limited, missing));
        assert_eq!(hidden, unknown(&maker, missing));
        assert_eq!(maker.expected_head().unwrap(), before);
        hidden
    };
    assert_eq!(twin(false), twin(true));
}
