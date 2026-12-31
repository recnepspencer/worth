//! Inspect a Workshop order before landing, including its settled line total.

use std::sync::Arc;
use worth_query_decl::{Ability, BoundedString, Principal, Rights, Timestamp};
use worth_query_host::{
    Acted, BranchId, Error, Grant, GrantTarget, Home, HomeId, RefusalKind, Run, Session, Side,
    SnapshotRead, MAIN,
};
use worth_query_open::{
    AuthenticatedEvent, CursorKey, FreshAuthIssuer, FreshAuthRequest, FreshAuthenticator,
    HomeConfig, ManualClock, OpenReport, RamDisk, RamMedia,
};
use worth_workshop::{
    line_key, line_ref, line_scope, order_key, order_ref, order_scope, workshop_home, AcceptPrice,
    DraftOrder, PoLine, PoLines, PurchaseOrder, Workshop,
};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct NoStepUp;
impl FreshAuthenticator for NoStepUp {
    type Credential = ();
    fn authenticate(&self, _: FreshAuthRequest<'_>, _: &()) -> Option<AuthenticatedEvent> {
        None
    }
}

pub(super) fn open(disk: &RamDisk) -> Test<(Home<Workshop>, OpenReport)> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([3; 16]), clock, CursorKey::new([7; 32]))
        .action_issuer::<AcceptPrice, _>(&FreshAuthIssuer::new(NoStepUp));
    Ok(workshop_home(RamMedia::new(disk), config).open()?)
}

pub(super) fn buyer(home: &Home<Workshop>, name: &str) -> Test<Session<Workshop>> {
    let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
    for (i, target) in [
        GrantTarget::Scope(order_scope()),
        GrantTarget::Scope(line_scope()),
        GrantTarget::Branch(MAIN),
    ]
    .into_iter()
    .enumerate()
    {
        let rights = Rights::of(&[
            Ability::Enter,
            Ability::Commit,
            Ability::Read,
            Ability::ReadSensitive,
            Ability::Write,
            Ability::Fork,
            Ability::Merge,
        ]);
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(format!("{name}-{i}").as_bytes()),
                who,
                rights,
                target,
            ))
        })?;
    }
    Ok(home.session(who)?)
}

pub(super) fn draft(actor: &Session<Workshop>) -> Test {
    let who = actor.principal();
    actor
        .act(Run::fresh(who, DraftOrder {}), |d, _| {
            d.in_scope(order_scope());
            let po = d.insert_keyed(
                &order_key(1),
                PurchaseOrder {
                    number: 1,
                    buyer: Principal::new(who),
                    supplier: BoundedString::new("Acme")?,
                    erp_status: 0,
                    shipment: 0,
                    shipment_seq: 0,
                    budget_cents: 500,
                    internal_note: BoundedString::new("stock")?,
                },
            )?;
            d.in_scope(line_scope());
            for line in [1, 2] {
                d.insert_keyed(
                    &line_key(1, line),
                    PoLine {
                        po,
                        number: 1,
                        line,
                        sku: BoundedString::new("washer")?,
                        quantity: 1,
                        unit_price_cents: 10,
                        approved_unit_price_cents: 10,
                        line_total_cents: 0,
                    },
                )?;
            }
            Ok(())
        })
        .and_then(Acted::executed)?;
    Ok(())
}

fn quantity(actor: &Session<Workshop>, branch: BranchId, line: u64, n: i64) -> Test {
    actor.branches().switch(branch)?;
    let row = line_ref(1, line);
    actor
        .act(Run::fresh(row, DraftOrder {}), |d, _| {
            d.set(row, PoLine::QUANTITY, n)
        })
        .and_then(Acted::executed)?;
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
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    let before = branches.list("")?;
    let head = actor.pin()?.commit();
    let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
    let memo = worth_query_ops::OpsHome::new(&home).memo_stats()?;
    use worth_query_host::{Conflict, ReviewTarget};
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
        Some(line_ref(1, 1))
    );
    assert!(res.with_candidate(|_| Ok(())).is_err());
    res.resolve(conflict, Side::Source)?;
    let summary = res.with_candidate(|preview| {
        let line = preview.row(line_ref(1, 1))?;
        Ok((
            line.quantity,
            line.line_total_cents,
            preview.query(PoLines)?.rows().len(),
        ))
    })?;
    assert_eq!(summary, (7, 70, 2));
    assert_eq!(actor.pin()?.row(line_ref(1, 1))?.quantity, 4);
    assert_eq!(branches.list("")?, before);
    assert_eq!(worth_query_ops::OpsHome::new(&home).memo_stats()?, memo);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).media_counters().writes,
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
    assert_eq!(actor.pin()?.row(line_ref(1, 1))?.line_total_cents, 40);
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
        use worth_query_host::ReviewTarget;
        use worth_query_ops::OpsConflictReviewExt;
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
        macro_rules! disclosed_rows {
            ($snapshot:expr) => {{
                let o = $snapshot.view(order_ref(1))?;
                let order = (
                    o.number,
                    o.buyer,
                    o.supplier,
                    o.erp_status,
                    o.shipment,
                    o.shipment_seq,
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
    let hidden = line_ref(1, 2);
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"private"),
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
    use worth_query_host::ReviewTarget;
    let branches = viewer.branches();
    let review = branches.review(ReviewTarget::Merge(source))?;
    assert!(review.conflicts().is_empty());
    let choices = review.clone_merge()?;
    let result = choices.with_candidate(|p| {
        let row = p.row(line_ref(1, 1))?;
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
