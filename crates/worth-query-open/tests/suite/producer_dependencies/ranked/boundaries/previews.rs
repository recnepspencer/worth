//! Two individually valid branches move distinct entries to one position.
use super::super::{config, principal, Account, Entry, LedgerOp, Link, Write};
use crate::suite::fixture::{grant, OWNER};
use worth_query_decl::{worth_program, Ability, BranchAuthorization, RebacPolicy, WorthProducer};
use worth_query_host::{Acted, ConflictReview, EdgeChange, GrantTarget, RowChange, Run, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

#[derive(WorthProducer)]
#[worth(name = "ledger.priority", subject = Entry, output = u64, rank = Entry::AMOUNT, owner = Entry::ACCOUNT)]
pub struct Priority;

worth_program! {
    pub struct ByAmount;
    name: "ledger.priority_order",




    declare: [Account, Entry, Priority, Write, Link],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn preview(
    can_read_owner: bool,
    tie: bool,
) -> (ConflictReview<ByAmount>, Vec<RowChange>, Vec<EdgeChange>) {
    let home =
        worth_query_open::HomeBuilder::<ByAmount>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Entry::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_producer::<Priority>(|r, _| Ok(r.earlier().subjects()?.len() as u64))
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "writer", OWNER);
    let writer = home.session(who).unwrap();
    let (out, _) = writer
        .act(Run::fresh(Write {
            ops: worth_query_decl::BoundedVec::new(vec![
                LedgerOp::InsertAccount { number: 1 },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 1,
                    amount: 1,
                    carry_last: false,
                },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 2,
                    amount: 2,
                    carry_last: false,
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (left, right) = (out.entries[0], out.entries[1]);
    let branches = writer.branches();
    let source = branches.create("proposed").unwrap();
    branches.switch(source).unwrap();
    writer
        .act(Run::fresh(Write::one(LedgerOp::SetAmount {
            entry: left,
            amount: 3,
        })))
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
    writer
        .act(Run::fresh(Write::one(LedgerOp::SetAmount {
            entry: right,
            amount: if tie { 3 } else { 4 },
        })))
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
    let reader_session = home.session(reader).unwrap();
    let before_pin = reader_session.pin().unwrap();
    let review = reader_session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let (rows, edges) = review
        .with_candidate(|p| Ok((p.diff_from(&before_pin)?, p.edge_diff_from(&before_pin)?)))
        .unwrap();
    if tie {
        assert!(matches!(
            branches.review(worth_query_host::ReviewTarget::Merge(source)),
            Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("distinct_subject_ranks")
        ));
        assert!(matches!(
            branches.merge_branch(source, Some(review.digest().unwrap()), None),
            Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("distinct_subject_ranks")
        ));
    }
    (review, rows, edges)
}

fn assert_same_preview(can_read_owner: bool) {
    let (ordinary, ordinary_rows, ordinary_edges) = preview(can_read_owner, false);
    let (tied, tied_rows, tied_edges) = preview(can_read_owner, true);
    // The plan digest seals distinct heads. Compare the disclosed answers.
    assert_eq!(ordinary.conflicts(), tied.conflicts());
    assert_eq!(ordinary_rows, tied_rows);
    assert_eq!(ordinary_edges, tied_edges);
    assert_eq!(
        ordinary.readiness().unwrap().is_ready(),
        tied.readiness().unwrap().is_ready()
    );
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
