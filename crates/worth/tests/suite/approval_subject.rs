use crate::{Item, NewItem, Orders};
use std::sync::Arc;
use worth::open::{CursorKey, HomeBuilder, HomeConfig};
use worth::platform::{ApprovalFreshness, ApprovalSubject};
use worth::prelude::*;
use worth::testing::{ManualClock, RamDisk, RamMedia};

#[role(
    name = "orders.merger",
    main(Enter, Commit, Read, Write, Merge, Fork),
    Item(Read, Write, Merge)
)]
pub struct Merger;

#[test]
fn subject_seals_the_reviewed_heads_and_freshness_independently_of_terms(
) -> Result<(), Box<dyn std::error::Error>> {
    let config = HomeConfig::new(
        HomeId::from_bytes([5; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))),
        CursorKey::new([7; 32]),
    );
    let (home, _) = HomeBuilder::<Orders>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    let who = home.enroll("author", Merger)?;
    let main = home.session(who)?;
    let item = main.act(Item::insert(NewItem {
        number: 7,
        quantity: 1,
    }))?;
    let source = home.session(who)?;
    let branch = source.branches().create("design")?;
    source.branches().switch(branch)?;
    source.act(Item::edit(item).quantity(2))?;
    let target_head = main.branch_head()?.head();
    let source_head = source.branch_head()?.head();
    let exact = main.branches().ref_transaction()?.review(branch)?;
    let mut terms = BranchIntent::default();
    terms.extra.require_fresh_auth = true;
    let governed = main
        .branches()
        .governed(terms, None)
        .ref_transaction()?
        .review(branch)?;
    let pinned = main
        .branches()
        .governed(
            BranchIntent {
                source_pinned: true,
                ..Default::default()
            },
            None,
        )
        .ref_transaction()?
        .review(branch)?;

    let subject = |freshness| ApprovalSubject::BranchSource {
        target: MAIN,
        source: branch,
        source_head,
        freshness,
    };
    let expected = subject(ApprovalFreshness::ExactHeads { target_head });
    let proposal = exact.proposal()?;
    assert_eq!(proposal.subject(), expected);
    assert_eq!(governed.proposal()?.subject(), expected);
    assert_ne!(governed.proposal()?.digest(), proposal.digest());
    assert_eq!(
        pinned.proposal()?.subject(),
        subject(ApprovalFreshness::SourcePinned)
    );
    assert_ne!(pinned.proposal()?.subject(), proposal.subject());

    source.act(Item::edit(item).quantity(3))?;
    assert_ne!(source.branch_head()?.head(), source_head);
    assert_eq!(proposal.subject(), expected);
    Ok(())
}
