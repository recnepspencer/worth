//! Two individually valid branches move distinct entries to one position.
use super::super::{config, entry, principal, Account, Entry, Link, Write};
use crate::suite::fixture::{grant, OWNER};
use worth_query_decl::{worth_program, Ability, BranchAuthorization, RebacPolicy, WorthProducer};
use worth_query_host::{Acted, GrantTarget, MergeReview, Run, MAIN};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthProducer)]
#[worth(name = "ledger.priority", subject = Entry, output = u64, rank = Entry::AMOUNT, owner = Entry::ACCOUNT)]
pub struct Priority;

worth_program! {
    pub struct ByAmount;
    name: "ledger.priority_order",
    entities: [Account, Entry],
    relations: [Link],
    actions: [Write],
    producers: [Priority],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn preview(can_read_owner: bool, tie: bool) -> MergeReview<ByAmount> {
    let home =
        worth_query_open::HomeBuilder::<ByAmount>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Entry::POSITION, 1, |rank| {
                worth_query_decl::Footprint::Keys(vec![rank])
            })
            .bind_producer::<Priority>(|r, _| Ok(r.earlier().subjects()?.len() as u64))
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "writer", OWNER);
    let writer = home.session(who).unwrap();
    let ((left, right), _) = writer
        .act(Run::fresh(who, Write {}), |d, _| {
            let account = d.insert(Account { number: 1 })?;
            Ok((
                d.insert(entry(account, 1, 1))?,
                d.insert(entry(account, 2, 2))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = writer.branches();
    let source = branches.create("proposed").unwrap();
    branches.switch(source).unwrap();
    writer
        .act(Run::fresh(who, Write {}), |d, _| {
            d.set(left, Entry::AMOUNT, 3)
        })
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
    writer
        .act(Run::fresh(who, Write {}), |d, _| {
            d.set(right, Entry::AMOUNT, if tie { 3 } else { 4 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let rights = [Ability::Read, Ability::Merge];
    let reader = if can_read_owner {
        principal(&home, "viewer", &rights)
    } else {
        let reader = home
            .govern(|tx| tx.set_principal(b"viewer", true))
            .unwrap()
            .0;
        grant(
            &home,
            ("viewer@main", reader),
            &rights,
            GrantTarget::Branch(MAIN),
        );
        reader
    };
    grant(
        &home,
        ("viewer@source", reader),
        &rights,
        GrantTarget::Branch(source),
    );
    let review = home
        .session(reader)
        .unwrap()
        .branches()
        .review(source)
        .unwrap();
    if tie {
        assert!(matches!(
            branches.review(source),
            Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("distinct_subject_ranks")
        ));
        assert!(matches!(
            branches.merge_branch(source, Some(review.digest()), None),
            Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("distinct_subject_ranks")
        ));
    }
    review
}

fn assert_same_preview(can_read_owner: bool) {
    let ordinary = preview(can_read_owner, false);
    let tied = preview(can_read_owner, true);
    // The plan digest seals distinct heads. Compare the disclosed answers.
    assert_eq!(ordinary.conflicts(), tied.conflicts());
    assert_eq!(ordinary.field_conflicts(), tied.field_conflicts());
    assert_eq!(ordinary.landed(), tied.landed());
    assert_eq!(ordinary.landed_values(), tied.landed_values());
    assert_eq!(ordinary.landed_edges(), tied.landed_edges());
    assert_eq!(ordinary.readiness(), tied.readiness());
    assert_eq!(ordinary.fast_forward(), tied.fast_forward());
    assert_eq!(ordinary.up_to_date(), tied.up_to_date());
}

#[test]
fn a_rank_tie_under_a_hidden_owner_does_not_change_the_preview() {
    assert_same_preview(false);
}

#[test]
fn a_tie_on_a_withheld_rank_field_does_not_change_the_preview() {
    assert_same_preview(true);
}
