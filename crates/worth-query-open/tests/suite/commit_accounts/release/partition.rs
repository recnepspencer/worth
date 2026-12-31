//! The losing hit contributes to a whole partition's BM25 score.
use super::super::super::{
    bookmark_races::race_clock,
    fixture::{config_at, grant, principal, text, Folder, EDITOR, VIEWER},
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, RebacPolicy, Rights, ScopeKey,
    WorthAction, WorthEntity, WorthMultikeyIndex, WorthRelation,
};
use worth_query_host::{Acted, Grant, GrantTarget, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "search.doc")]
pub struct Doc {
    pub body: BoundedString<32>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "search.filed", from = Doc, to = Folder, cross_context)]
pub struct Filed;

#[derive(WorthMultikeyIndex)]
#[worth(name = "search.body", on = Doc, bm25(body))]
pub struct Body;

#[derive(WorthAction)]
#[worth(name = "search.edit", writes(Doc, Folder, Filed))]
pub struct Edit {}

worth_program! {
    pub struct Search;
    name: "search.core",
    entities: [Doc, Folder],
    relations: [Filed],
    indexes: [Body],
    actions: [Edit],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(Filed::RELATION.kind())
    ),
}

#[test]
fn a_newly_hidden_match_outside_the_limit_cannot_influence_the_returned_score() {
    let clock = race_clock();
    let home = worth_query_open::HomeBuilder::<Search>::new(
        RamMedia::new(&RamDisk::new()),
        config_at(clock.clone()),
    )
    .open()
    .unwrap()
    .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let elsewhere = ScopeKey::__from_raw_storage(1);
    grant(
        &home,
        ("folders", editor.principal()),
        EDITOR,
        GrantTarget::Scope(elsewhere),
    );
    let ((a, b, folder), _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            let a = w.insert(Doc { body: text("gear") })?;
            let b = w.insert(Doc {
                body: text("gear shaft bolt"),
            })?;
            w.in_scope(elsewhere);
            let folder = w.insert(Folder {
                label: text("denied"),
            })?;
            Ok((a, b, folder))
        })
        .and_then(Acted::executed)
        .unwrap();
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"deny folder"),
            reader.principal(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(folder.id()),
        ))
    })
    .unwrap();
    let pin = reader.pin().unwrap();
    let score = || {
        let hits = pin.search::<Body>(&["gear"], 1).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].row().entity(), a.id());
        hits[0].score()
    };
    assert!(pin.exists(b).unwrap());
    let both = score();
    clock.arm(1, move || {
        editor
            .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
                w.relate::<Filed>(b, folder)
            })
            .and_then(Acted::executed)
            .unwrap();
    });
    let raced = score();
    assert!(clock.ran());
    assert!(!pin.exists(b).unwrap());
    let only_a = score();
    assert_ne!(both, only_a);
    assert_eq!(raced, only_a);
}
