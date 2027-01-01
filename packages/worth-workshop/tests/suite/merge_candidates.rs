//! Inspect a Workshop order before landing, including its settled line total.

use std::sync::Arc;
use worth::open::{
    AuthenticatedEvent, CursorKey, FreshAuthIssuer, FreshAuthRequest, FreshAuthenticator,
    HomeConfig, ManualClock, OpenReport, RamDisk, RamMedia,
};
use worth::prelude::*;
use worth_workshop::{
    workshop_home, AcceptPrice, DraftLine, DraftOrder, PoLine, PoLines, PurchaseOrder, Sku,
    Workshop,
};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub(super) struct AcceptAll;
impl FreshAuthenticator for AcceptAll {
    type Credential = u64;
    fn authenticate(&self, _req: FreshAuthRequest<'_>, cred: &u64) -> Option<AuthenticatedEvent> {
        Some(AuthenticatedEvent::new(
            *cred,
            Timestamp::from_unix_micros(1),
        ))
    }
}

pub(super) fn open_with_issuer(
    disk: &RamDisk,
) -> Test<(Home<Workshop>, Arc<FreshAuthIssuer<AcceptAll>>, OpenReport)> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let issuer = Arc::new(FreshAuthIssuer::new(AcceptAll));
    let config = HomeConfig::new(HomeId::from_bytes([3; 16]), clock, CursorKey::new([7; 32]))
        .action_issuer::<AcceptPrice, _>(&issuer);
    let (home, report) = workshop_home(RamMedia::new(disk), config).open()?;
    Ok((home, issuer, report))
}

pub(super) fn open(disk: &RamDisk) -> Test<(Home<Workshop>, OpenReport)> {
    let (home, _, report) = open_with_issuer(disk)?;
    Ok((home, report))
}

pub(super) fn buyer(home: &Home<Workshop>, name: &str) -> Test<Session<Workshop>> {
    #[role(
        name = "workshop.merger",
        main(Enter, Commit, Read, ReadSensitive, Write, Fork, Merge),
        PurchaseOrder(Enter, Commit, Read, ReadSensitive, Write, Fork, Merge),
        PoLine(Enter, Commit, Read, ReadSensitive, Write, Fork, Merge)
    )]
    struct Merger;
    let who = home.enroll(name, Merger)?;
    Ok(home.session(who)?)
}

pub(super) fn draft(actor: &Session<Workshop>) -> Test {
    actor.execute_checked(
        &actor.plan(DraftOrder {
            number: 1,
            supplier: Label::new("Acme")?,
            budget_cents: 500,
            internal_note: Label::new("stock")?,
            lines: BoundedVec::new(vec![
                DraftLine {
                    line: 1,
                    sku: Sku::new("washer")?,
                    quantity: 1,
                    unit_price_cents: 10,
                },
                DraftLine {
                    line: 2,
                    sku: Sku::new("washer")?,
                    quantity: 1,
                    unit_price_cents: 10,
                },
            ])?,
        })?,
        None,
        |_| Ok::<(), worth_workshop::Error>(()),
    )?;
    Ok(())
}

fn quantity(actor: &Session<Workshop>, branch: BranchId, line: u64, n: i64) -> Test {
    actor.branches().switch(branch)?;
    let row = PoLine::at((1, line))?;
    actor.act(PoLine::edit(row).quantity(n))?;
    actor.branches().switch(MAIN)?;
    Ok(())
}

#[test]
fn settled_inspection_creates_no_branch_wal_or_memo_even_after_crash() -> Test {
    let disk = RamDisk::new();
    let (home, _) = open(&disk)?;
    let actor = buyer(&home, "buyer")?;
    let who = actor.principal();
    draft(&actor)?;
    let branches = actor.branches();
    let source = branches.create("supplier")?;
    quantity(&actor, source, 1, 7)?;
    quantity(&actor, MAIN, 1, 4)?;
    worth::ops::OpsHome::new(&home).checkpoint()?;
    let before = branches.list("")?;
    let head = actor.pin()?.commit();
    let writes = worth::ops::OpsHome::new(&home).media_counters().writes;
    let memo = worth::ops::OpsHome::new(&home).memo_stats()?;
    use worth::prelude::{Conflict, ReviewTarget};
    let review = branches.review(ReviewTarget::Merge(source))?;
    let mut res = review.clone_merge()?;
    let [conflict] = review.conflicts() else {
        return Err("one quantity conflict".into());
    };
    let Conflict::Field { field_id, .. } = *conflict else {
        return Err("expected field conflict".into());
    };
    assert_eq!(field_id, PoLine::QUANTITY.id());
    assert_eq!(conflict.matches_field(PurchaseOrder::NUMBER), None);
    assert_eq!(conflict.matches_field(PoLine::UNIT_PRICE_CENTS), None);
    assert_eq!(
        conflict.matches_field(PoLine::QUANTITY),
        Some(PoLine::at((1, 1))?)
    );
    assert!(res.with_candidate(|_| Ok(())).is_err());
    res.resolve(conflict, Side::Source)?;
    let line1 = PoLine::at((1, 1))?;
    let summary = res.with_candidate(|preview| {
        let line = preview.row(line1)?;
        Ok((
            line.quantity,
            line.line_total_cents,
            preview.query(PoLines)?.rows().len(),
        ))
    })?;
    assert_eq!(summary, (7, 70, 2));
    assert_eq!(actor.pin()?.row(line1)?.quantity, 4);
    assert_eq!(branches.list("")?, before);
    assert_eq!(worth::ops::OpsHome::new(&home).memo_stats()?, memo);
    assert_eq!(
        worth::ops::OpsHome::new(&home).media_counters().writes,
        writes
    );
    drop((actor, home));
    disk.crash();
    let (home, report) = open(&disk)?;
    assert!(report.from_checkpoint);
    assert_eq!(report.replayed, 0);
    let actor = home.session(who)?;
    assert_eq!(actor.branches().list("")?, before);
    assert_eq!(actor.pin()?.commit(), head);
    assert_eq!(actor.pin()?.row(line1)?.line_total_cents, 40);
    Ok(())
}

// Read the kernel-checked Workshop vector in path order, then the two twins.
fn vectors() -> Test<Vec<i64>> {
    let model = include_str!("../../../../proofs/lean/merge_candidate/MergeCandidate.lean");
    let numbers = model
        .lines()
        .find_map(|l| l.strip_prefix("def vectors : List Nat := ["))
        .and_then(|s| s.strip_suffix(']'))
        .ok_or("missing Workshop vector")?;
    Ok(numbers
        .split(", ")
        .map(str::parse)
        .collect::<Result<_, _>>()?)
}

#[test]
fn candidate_equals_landed_disclosure_on_all_three_paths() -> Test {
    let mut observed = Vec::new();
    for (moved, current, target, expected) in [
        (false, false, 1, 7),
        (true, true, 4, 4),
        (true, false, 4, 7),
    ] {
        let (home, _) = open(&RamDisk::new())?;
        let actor = buyer(&home, "buyer")?;
        draft(&actor)?;
        let branches = actor.branches();
        let source = branches.create("supplier")?;
        if !current {
            quantity(&actor, source, 1, 7)?;
        }
        if moved {
            quantity(&actor, MAIN, 1, target)?;
        }
        use worth::ops::OpsConflictReviewExt;
        use worth::prelude::ReviewTarget;
        let review = branches.review(ReviewTarget::Merge(source))?;
        // The Workshop settles answers, whose witnesses are judged by the
        // commit that lands them: even an unmoved target gets a merge commit.
        assert_eq!(
            (review.fast_forward(), review.up_to_date()),
            (false, current)
        );
        let mut res = review.clone_merge()?;
        for c in review.conflicts() {
            res.resolve(c, Side::Source)?;
        }
        let order1 = PurchaseOrder::at(1)?;
        macro_rules! disclosed_rows {
            ($snapshot:expr) => {{
                let o = $snapshot.view(order1)?;
                let order = (
                    o.number,
                    o.buyer,
                    o.supplier,
                    o.erp_status,
                    o.shipment,
                    o.budget_cents,
                    o.internal_note,
                );
                let lines = $snapshot
                    .query(PoLines)?
                    .rows()
                    .iter()
                    .map(|r| {
                        let l: PoLine = r.decode()?;
                        Ok((
                            l.po,
                            l.number,
                            l.line,
                            l.sku,
                            l.quantity,
                            l.unit_price_cents,
                            l.approved_unit_price_cents,
                            l.line_total_cents,
                        ))
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                (order, lines)
            }};
        }
        let candidate = res.with_candidate(|p| Ok(disclosed_rows!(p)))?;
        let first = candidate.1.first().ok_or("missing first line")?;
        assert_eq!((first.4, first.7), (expected, expected * 10));
        observed.extend([first.4, first.7]);
        branches.ref_transaction()?.land(res.clone_merge()?, None)?;
        let pin = actor.pin()?;
        assert_eq!(candidate, disclosed_rows!(pin));
    }
    assert_eq!(vectors()?.get(..6), Some(observed.as_slice()));
    Ok(())
}

fn disclosed(hidden_conflict: bool) -> Test<(i64, i64, bool, usize)> {
    let (home, _) = open(&RamDisk::new())?;
    let owner = buyer(&home, "owner")?;
    let viewer = buyer(&home, "viewer")?;
    draft(&owner)?;
    let hidden = PoLine::at((1, 2))?;
    let line1 = PoLine::at((1, 1))?;
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            grant_named(b"private"),
            viewer.principal(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(hidden.id()),
        ))
    })?;
    let source = owner.branches().create("supplier")?;
    quantity(&owner, source, 1, 7)?;
    if hidden_conflict {
        quantity(&owner, source, 2, 30)?;
    }
    quantity(&owner, MAIN, 2, if hidden_conflict { 20 } else { 10 })?;
    use worth::prelude::ReviewTarget;
    let branches = viewer.branches();
    let review = branches.review(ReviewTarget::Merge(source))?;
    assert!(review.conflicts().is_empty());
    let choices = review.clone_merge()?;
    let result = choices.with_candidate(|p| {
        let row = p.row(line1)?;
        Ok((
            row.quantity,
            row.line_total_cents,
            p.exists(hidden)?,
            p.query(PoLines)?.rows().len(),
        ))
    })?;
    if hidden_conflict {
        assert_eq!(
            owner
                .branches()
                .review(ReviewTarget::Merge(source))?
                .conflicts()
                .len(),
            1
        );
        assert!(branches
            .ref_transaction()?
            .land(choices.clone_merge()?, None)
            .is_err());
        assert_eq!(owner.pin()?.row(hidden)?.quantity, 20);
    }
    Ok(result)
}

#[test]
fn hidden_dispute_neither_blocks_inspection_nor_changes_disclosed_reads() -> Test {
    let clear = disclosed(false)?;
    assert_eq!(clear, (7, 70, false, 1));
    let hidden = disclosed(true)?;
    assert_eq!(hidden, clear);
    let observed = [clear.0, clear.1, hidden.0, hidden.1];
    assert_eq!(vectors()?.get(6..), Some(observed.as_slice()));
    Ok(())
}

mod authority;

#[test]
fn order_page_prices_sparse_lines_in_number_order() -> Test {
    let (home, _) = open(&RamDisk::new())?;
    let actor = buyer(&home, "buyer")?;
    let line = |line, quantity| -> Test<DraftLine> {
        Ok(DraftLine {
            line,
            sku: Sku::new("bolt")?,
            quantity,
            unit_price_cents: 35,
        })
    };
    actor.act(DraftOrder {
        number: 7,
        supplier: Label::new("Acme")?,
        budget_cents: 500,
        internal_note: Label::new("stock")?,
        lines: BoundedVec::new(vec![line(9, 2)?, line(2, 3)?])?,
    })?;
    let page = actor.pin()?.read(worth_workshop::OrderPage {
        order: PurchaseOrder::at(7)?,
    })?;
    assert_eq!(
        page.lines
            .iter()
            .map(|l| (l.line, l.line_total_cents))
            .collect::<Vec<_>>(),
        [(2, 105), (9, 70)]
    );
    assert_eq!(page.total_cents, Whole::Known(175));
    Ok(())
}
