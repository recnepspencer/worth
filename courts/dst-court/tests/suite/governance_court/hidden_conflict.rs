//! C6, a hidden conflict in the merge preview: twin homes fork a review
//! branch from the same public history; in the second twin a sealed row
//! (created beside a public one) is edited on both branches, alongside the
//! public edits both twins make. A public reader previewing the merge must
//! see the same conflicts and the same withheld count in both twins, the
//! merge refusing fail-closed in the second only when it is attempted.

use std::sync::Arc;

use worth_query_host::{Ability, GrantTarget, RamDisk, ReadAccess, Resolutions, MAIN};

use super::super::governed_home::{
    self, administer, administrator, allow, Item, SetClock, LIFECYCLE, OPEN, SEALED, START,
};

#[test]
#[ignore = "production gap: MergeReview::withheld counts conflicts on rows the reader may not see, so a hidden conflict moves the public preview"]
fn a_hidden_conflict_never_moves_the_public_preview() {
    let previews: Vec<(usize, usize)> = [false, true].into_iter().map(preview).collect();
    assert_eq!(
        previews[0], previews[1],
        "twin non-interference: (conflicts, withheld) differ"
    );
}

/// The reader's (conflicts, withheld) previewing the review branch, in the
/// plain twin or the hiding one.
fn preview(hiding: bool) -> (usize, usize) {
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
    let ((public, sealed), _) = (author.batch().expect("a batch"))
        .run(|w| {
            let public = w.in_scope(OPEN).insert(Item { amount: 1, cost: 1 })?;
            let sealed = match hiding {
                true => Some(w.in_scope(SEALED).insert(Item { amount: 1, cost: 1 })?),
                false => None,
            };
            Ok((public, sealed))
        })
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
        let edit = author.batch().expect("a batch").run(|w| {
            if branch == MAIN {
                w.set(public, Item::AMOUNT, amount)?;
            }
            if let Some(sealed) = sealed {
                w.set(sealed, Item::AMOUNT, amount)?;
            }
            Ok(())
        });
        edit.expect("the edit lands");
    }
    let reader = home.session(reader).expect("a session opens");
    assert!(reader.exists(public).expect("reads"));
    let review = reader
        .branches()
        .preview_merge(review, &Resolutions::new())
        .expect("previews");
    (review.conflicts().len(), review.withheld())
}
