//! Authority held through a relation edge: a doc the reader sees because
//! it is filed in the folder the reader is granted. Refiling the doc as
//! the answer is released withdraws what the answer read while every
//! grant stands, so only the evidence the answer recorded can refuse it.

use std::sync::Arc;

use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{Acted, GrantTarget, Home, Pace, Run, Session, MAIN};

use super::super::bookmark_races::{race_clock, RaceClock};
use super::super::fixture::{config_at, grant, Doc, Docs, Drive, DriveEdit, Folder, Held};
use super::super::posture_isolation::{drive_on, refile};
use super::{at_release, unavailable};

type Drawn = (
    Home<Drive>,
    Session<Drive>,
    Session<Drive>,
    (EntityRef<Folder>, EntityRef<Folder>, EntityRef<Doc>),
);

/// The drive on `clock`: its editor, and a reader seeing the doc only
/// through the folder it is filed in.
fn drawn(clock: &Arc<RaceClock>) -> Drawn {
    drive_on(config_at(clock.clone()))
}

/// Moves the doc out of the reader's folder on main.
fn refiled((home, editor, _, (first, second, doc)): &Drawn) -> Box<dyn FnOnce() + Send> {
    let (home, editor, filed) = (home.clone(), editor.principal(), (*first, *second));
    let doc = *doc;
    Box::new(move || refile(&home.session(editor).unwrap(), doc, filed))
}

#[test]
fn a_merge_review_unfiled_at_release_is_withheld() {
    let world = |clock: &Arc<RaceClock>| {
        let drawn = drawn(clock);
        let (home, editor, reader, (_, _, doc)) = &drawn;
        let feature = editor.branches().create("feature").unwrap();
        editor.branches().switch(feature).unwrap();
        editor
            .act(Run::fresh(editor.principal(), DriveEdit {}), |w, _| {
                w.set(*doc, Doc::SIZE, 9)
            })
            .and_then(Acted::executed)
            .unwrap();
        editor.branches().switch(MAIN).unwrap();
        let reader_id = reader.principal();
        grant(
            home,
            ("reader merges", reader_id),
            &[Ability::Merge],
            GrantTarget::Branch(MAIN),
        );
        grant(
            home,
            ("reader enters", reader_id),
            &[Ability::Enter],
            GrantTarget::Branch(feature),
        );
        (drawn, feature)
    };
    let review = |((_, _, reader, (_, _, doc)), feature): &(Drawn, _)| {
        use worth_query_ops::OpsReadExt;
        let before = reader.pin()?;
        let review = reader
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(*feature))?;
        let landed = review.with_candidate(|p| p.diff_from(&before))?;
        Ok(landed.iter().any(|row| row.entity == doc.id()))
    };
    assert!(
        review(&world(&race_clock())).unwrap(),
        "the doc's edit is shown"
    );
    unavailable(at_release(world, |(drawn, _)| refiled(drawn), review));
}

#[test]
fn a_live_page_unfiled_at_release_is_never_delivered() {
    let poll = |(_, _, reader, _): &Drawn| {
        let mut page = Held::new(reader.live(Docs, Pace::immediate())?);
        page.try_poll()?;
        Ok(page.rows().len())
    };
    assert_eq!(poll(&drawn(&race_clock())).unwrap(), 1, "the doc is shown");
    let raced = at_release(drawn, refiled, poll);
    assert!(matches!(raced, Ok(0)), "{raced:?}");
}
