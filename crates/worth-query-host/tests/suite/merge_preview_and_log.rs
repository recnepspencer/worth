//! A merge preview names the rows the merge would land, disclosed to the
//! previewing principal and without landing anything; the commit log
//! pages a branch's history newest first and shows nothing to a principal
//! who may not read the branch.

use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, BranchProtection, ChangeKind, DisclosedField, Grant, GrantTarget, Home,
    Resolutions, Rights, Run, Session, Value, MAIN,
};

use super::fixture::{editor_home, grant, part, principal, Cad, Edit, Part, PartsAtX, SCOPE};

const MERGER: &[Ability] = &[
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Write,
    Ability::Merge,
];

/// A merger's session on `MAIN` with one part, and a feature branch the
/// merger changed: one part updated, one inserted.
fn feature() -> (Home<Cad>, Session<Cad>, Session<Cad>) {
    let (home, _) = editor_home();
    let merger = principal(&home, "merger", MERGER);
    let main = home.session(merger).unwrap();
    let (kept, _) = main
        .act::<Edit, _>(Run::Fresh, main.principal(), None, |w| {
            w.insert(part("kept", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let feature = main.branches().create("feature").unwrap();
    grant(
        &home,
        ("merger@feature", merger),
        MERGER,
        GrantTarget::Branch(feature),
    );
    let on_feature = home.session(merger).unwrap();
    on_feature.branches().switch(feature).unwrap();
    on_feature
        .act::<Edit, _>(Run::Fresh, on_feature.principal(), None, |w| {
            w.set(kept, Part::X, 9)?;
            w.insert(part("added", 2, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    (home, main, on_feature)
}

#[test]
fn a_merge_preview_names_the_rows_it_would_land_without_landing_them() {
    let (home, main, on_feature) = feature();
    let feature = on_feature.branch().unwrap();
    let head = main.pin().unwrap().commit();
    let branches = main.branches().list("").unwrap().len();
    let review = main
        .branches()
        .preview_merge(feature, &Resolutions::default())
        .unwrap();
    assert!(review.fast_forward());
    let landed = review.landed_of::<Part>().unwrap();
    let kinds: Vec<_> = landed.iter().map(|change| change.kind).collect();
    assert_eq!(kinds.len(), 2, "{landed:?}");
    assert!(kinds.contains(&ChangeKind::Inserted));
    let moved_x = 1 << (Part::X.index() + 1);
    assert!(kinds.contains(&ChangeKind::Updated {
        aspect_mask: moved_x
    }));
    assert_eq!(
        main.pin().unwrap().commit(),
        head,
        "the preview landed nothing"
    );
    assert_eq!(
        main.branches().list("").unwrap().len(),
        branches,
        "the preview made no branch"
    );
    // A principal who may merge but is denied the rows previews no row.
    let governance = home.governance();
    let blind = governance.register_principal(b"blind").unwrap();
    let merge = &[Ability::Read, Ability::Merge];
    grant(
        &home,
        ("blind@main", blind),
        merge,
        GrantTarget::Branch(MAIN),
    );
    grant(
        &home,
        ("blind@feature", blind),
        merge,
        GrantTarget::Branch(feature),
    );
    let rows = governance.grant_id(b"blind denied rows");
    let denied = Grant::deny(
        rows,
        blind,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    );
    governance.grant(&denied).unwrap();
    let blind = home.session(blind).unwrap();
    let review = blind
        .branches()
        .preview_merge(feature, &Resolutions::default())
        .unwrap();
    assert_eq!(
        review.landed(),
        Some(&[][..]),
        "hidden rows neither appear nor count"
    );
}

#[test]
fn a_three_way_preview_of_a_target_that_forbids_branching_writes_nothing() {
    let (home, main, on_feature) = feature();
    let feature = on_feature.branch().unwrap();
    let protection = BranchProtection::open().forbid_branch_from();
    home.governance().protect(MAIN, protection).unwrap();
    let insert = |name: &str| {
        let inserted = main.act::<Edit, _>(Run::Fresh, main.principal(), None, |w| {
            w.insert(part(name, 3, 3))
        });
        inserted.and_then(Acted::executed).unwrap().1.lsn()
    };
    let lsn = insert("main only");
    let media = home.media_counters();
    let review = main
        .branches()
        .preview_merge(feature, &Resolutions::default())
        .unwrap();
    assert!(!review.fast_forward() && !review.up_to_date());
    let landed = review.landed_of::<Part>().unwrap();
    assert_eq!(landed.len(), 2, "the update and the insert: {landed:?}");
    assert!(landed.iter().any(|row| row.kind == ChangeKind::Inserted));
    let spent = home.media_counters().since(&media);
    assert_eq!((spent.writes, spent.syncs()), (0, 0), "{spent:?}");
    assert_eq!(insert("after"), lsn + 1, "the preview took no LSN");
}

#[test]
fn a_preview_shows_each_landed_field_before_at_the_source_and_merged() {
    let (_home, main, on_feature) = feature();
    let feature = on_feature.branch().unwrap();
    let kept = main.pin().unwrap().query(PartsAtX { x: 1 }).unwrap().rows()[0].entity();
    let kept = EntityRef::<Part>::new(kept).unwrap();
    main.act::<Edit, _>(Run::Fresh, kept.id(), None, |w| w.set(kept, Part::Y, 4))
        .and_then(Acted::executed)
        .unwrap();
    let review = main
        .branches()
        .preview_merge(feature, &Resolutions::default())
        .unwrap();
    let values = review.landed_values().unwrap();
    let row = values
        .iter()
        .find(|row| (row.entity, row.row, row.field) == (kept.id(), "cad.part", "x"))
        .unwrap();
    let x = |side: &Option<DisclosedField>| side.as_ref()?.value().cloned();
    let int = |x| Some(Value::Int(x));
    assert_eq!(x(&row.before), int(1), "the target's own edit");
    assert_eq!(x(&row.source), int(9), "the source head");
    assert_eq!(x(&row.after), int(9), "both, merged");
    let y = values
        .iter()
        .any(|row| (row.entity, row.field) == (kept.id(), "y"));
    assert!(!y, "the target's own edit of y is no landing");
    let mut entities: Vec<_> = values.iter().map(|row| row.entity).collect();
    entities.dedup();
    assert_eq!(entities.len(), 2, "the update and the insert: {values:?}");
    assert_eq!(review.landed_edges(), Some(&[][..]), "no edge moved");
}

#[test]
fn an_up_to_date_preview_lands_no_rows() {
    let (_home, main, _) = feature();
    let review = main
        .branches()
        .preview_merge(MAIN, &Resolutions::default())
        .unwrap();
    assert!(review.up_to_date());
    assert_eq!(review.landed(), Some(&[][..]));
}

#[test]
fn the_commit_log_pages_newest_first_and_hides_an_unreadable_history() {
    let (home, editor) = editor_home();
    for i in 0..5 {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.summary(format!("step {i}"));
                w.insert(part(&format!("p{i}"), i, 1))
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    let mut summaries = Vec::new();
    let mut cursor = None;
    loop {
        let page = editor.commit_log(cursor, 2).unwrap();
        assert!(page.records().len() <= 2);
        summaries.extend(
            page.records()
                .iter()
                .map(|record| format!("{:?}", record.summary())),
        );
        match page.next() {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    let steps: Vec<_> = summaries.iter().filter(|s| s.contains("step")).collect();
    assert_eq!(steps.len(), 5);
    assert!(
        steps[0].contains("step 4") && steps[4].contains("step 0"),
        "{steps:?}"
    );
    let stranger = home.governance().register_principal(b"stranger").unwrap();
    let page = home
        .session(stranger)
        .unwrap()
        .commit_log(None, 10)
        .unwrap();
    assert!(page.records().is_empty() && page.next().is_none());
}
