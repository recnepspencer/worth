//! C6, a hidden conflict in the merge preview: twin homes fork a review
//! branch from the same public history; in the second twin a sealed row
//! (created beside a public one) is edited on both branches, alongside the
//! public edits both twins make. A public reader previewing the merge must
//! see the same conflicts and the same landing in both twins, the merge
//! refusing fail-closed in the second only when it is attempted.

use std::sync::Arc;

use worth_query_host::{Ability, Acted, GrantTarget, RamDisk, Resolutions, Run, MAIN};

use super::super::governed_home::{
    self, administer, administrator, allow, Edit, Item, SetClock, LIFECYCLE, OPEN, SEALED, START,
};

#[test]
fn a_hidden_conflict_never_moves_the_public_preview() {
    let previews: Vec<(usize, String)> = [false, true].into_iter().map(preview).collect();
    assert_eq!(
        previews[0], previews[1],
        "twin non-interference: (conflicts, landed) differ"
    );
}

/// The reader's (conflicts, landed) previewing the review branch, in the
/// plain twin or the hiding one.
fn preview(hiding: bool) -> (usize, String) {
    let clock = Arc::new(SetClock::at(START));
    let home = governed_home::open(&RamDisk::new(), &clock);
    let admin = administrator(&home, MAIN);
    let reader = governed_home::register(&home, "reader");
    allow(
        &home,
        "reader open",
        reader,
        &[Ability::Read],
        GrantTarget::Scope(OPEN),
    );
    allow(
        &home,
        "reader main",
        reader,
        LIFECYCLE,
        GrantTarget::Branch(MAIN),
    );
    let author = home.session(admin).expect("a session opens");
    let ((public, sealed), _) = author
        .act::<Edit, _>(Run::Fresh, author.principal(), None, |w| {
            let public = w.in_scope(OPEN).insert(Item { amount: 1, cost: 1 })?;
            let sealed = match hiding {
                true => Some(w.in_scope(SEALED).insert(Item { amount: 1, cost: 1 })?),
                false => None,
            };
            Ok((public, sealed))
        })
        .and_then(Acted::executed)
        .expect("the history lands");
    let review = author.branches().create("review").expect("forks");
    administer(&home, admin, review);
    allow(
        &home,
        "reader review",
        reader,
        &[Ability::Enter],
        GrantTarget::Branch(review),
    );
    for (branch, amount) in [(MAIN, 2), (review, 3)] {
        author.branches().switch(branch).expect("switches");
        let edit = author
            .act::<Edit, _>(Run::Fresh, author.principal(), None, |w| {
                if branch == MAIN {
                    w.set(public, Item::AMOUNT, amount)?;
                }
                if let Some(sealed) = sealed {
                    w.set(sealed, Item::AMOUNT, amount)?;
                }
                Ok(())
            })
            .and_then(Acted::executed);
        edit.expect("the edit lands");
    }
    let reader = home.session(reader).expect("a session opens");
    assert!(reader.pin().expect("pins").exists(public).expect("reads"));
    let review = reader
        .branches()
        .preview_merge(review, &Resolutions::new())
        .expect("previews");
    let landed = (
        review.landed(),
        review.landed_values(),
        review.landed_edges(),
    );
    (review.conflicts().len(), format!("{landed:?}"))
}
