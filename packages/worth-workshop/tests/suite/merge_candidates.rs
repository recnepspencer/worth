//! Inspect a Workshop order before landing, including its settled line total.

use std::sync::Arc;
use worth_query_decl::{Ability, BoundedString, Principal, Rights, Timestamp};
use worth_query_host::{
    Acted, AuthenticatedEvent, BranchId, CursorKey, Error, FreshAuthIssuer, FreshAuthRequest,
    FreshAuthenticator, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock, OpenReport,
    RamDisk, RamMedia, RefusalKind, Run, Session, Side, SnapshotRead, MAIN,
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
        .act::<DraftOrder, _>(Run::Fresh, who, None, |d| {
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
        .act::<DraftOrder, _>(Run::Fresh, row.id(), None, |d| {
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
    home.checkpoint()?;
    let before = branches.list("")?;
    let head = actor.pin()?.commit();
    let writes = home.media_counters().writes;
    let memo = home.memo_stats()?;
    let review = branches.review(source)?;
    let mut res = review.clone();
    let [conflict] = review.field_conflicts() else {
        return Err("one quantity conflict".into());
    };
    assert_eq!(conflict.field_id(), PoLine::QUANTITY.id());
    assert_eq!(conflict.is(PurchaseOrder::NUMBER), None);
    assert_eq!(conflict.is(PoLine::UNIT_PRICE_CENTS), None);
    assert_eq!(conflict.is(PoLine::QUANTITY), Some(line_ref(1, 1)));
    assert!(res.with_candidate(|_| Ok(())).is_err());
    res.choose(conflict, Side::Source)?;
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
    assert_eq!(home.memo_stats()?, memo);
    assert_eq!(home.media_counters().writes, writes);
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
        let review = branches.review(source)?;
        // The Workshop settles answers, whose witnesses are judged by the
        // commit that lands them: even an unmoved target gets a merge commit.
        assert_eq!(
            (review.fast_forward(), review.up_to_date()),
            (false, current)
        );
        let mut res = review.clone();
        for c in review.field_conflicts() {
            res.choose(c, Side::Source)?;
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
        branches.ref_transaction()?.land(res.clone(), None)?;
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
    let branches = viewer.branches();
    let review = branches.review(source)?;
    assert!(review.conflicts().is_empty());
    let choices = review.clone();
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
        assert_eq!(owner.branches().review(source)?.conflicts().len(), 1);
        assert!(branches
            .ref_transaction()?
            .land(choices.clone(), None)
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

fn stale<T>(answer: Result<T, Error>) {
    assert!(matches!(answer, Err(ref e) if e.kind() == RefusalKind::Stale));
}

#[test]
fn only_the_issuing_review_actor_and_exact_heads_can_use_choices() -> Test {
    let (home, _) = open(&RamDisk::new())?;
    let actor = buyer(&home, "buyer")?;
    let peer = buyer(&home, "peer")?;
    draft(&actor)?;
    let b = actor.branches();
    let source = b.create("supplier")?;
    quantity(&actor, source, 1, 7)?;
    quantity(&actor, MAIN, 1, 4)?;
    let review = b.review(source)?;
    let mut res = review.clone();
    let [field] = review.field_conflicts() else {
        return Err("one conflict".into());
    };
    stale(res.choose_edge(review.conflicts().first().ok_or("missing")?, Side::Target));
    res.choose(field, Side::Source)?;
    let digest = res.clone().refresh()?.0.digest();
    let mut other = b.review(source)?;
    stale(other.choose(field, Side::Target));
    let foreign = peer.branches();
    stale(foreign.save_merge_review_choices(&res));
    stale(foreign.ref_transaction()?.land(res.clone(), None));
    let tagged = b
        .ref_transaction()?
        .tag(1, None, worth_query_decl::RefOrigin::LandedCommit);
    stale(tagged.land(res.clone(), None));
    let saved = b.save_merge_review_choices(&res)?;
    stale(saved.chosen(field));
    let resumed = b.resume_merge_review(source)?.ok_or("missing draft")?;
    for current in [&saved, &resumed] {
        let [question] = current.field_conflicts() else {
            return Err("one saved question".into());
        };
        assert_eq!(current.chosen(question)?, Some(Side::Source));
        assert_eq!(current.digest(), digest);
    }
    assert!(foreign.resume_merge_review(source)?.is_none());
    let changed = actor.branches().governed(
        worth_query_host::BranchIntent {
            payload: Some(worth_query_host::IntentDigest::new([9; 32])),
            ..Default::default()
        },
        None,
    );
    stale(changed.resume_merge_review(source));
    quantity(&actor, MAIN, 2, 5)?;
    stale(res.with_candidate(|_| Ok(())));
    stale(b.save_merge_review_choices(&res));
    stale(b.resume_merge_review(source));
    stale(b.ref_transaction()?.land(res.clone(), None));
    Ok(())
}

#[test]
fn revocation_during_inspection_withholds_the_answer() -> Test {
    let (home, _) = open(&RamDisk::new())?;
    let actor = buyer(&home, "buyer")?;
    draft(&actor)?;
    let source = actor.branches().create("supplier")?;
    quantity(&actor, source, 1, 7)?;
    let review = actor.branches().review(source)?;
    let result = review.with_candidate(|p| {
        let line = p.row(line_ref(1, 1))?;
        home.govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"withdraw"),
                actor.principal(),
                Rights::of(&[Ability::Read]),
                GrantTarget::Scope(line_scope()),
            ))
        })?;
        Ok(line.quantity)
    });
    assert!(matches!(result, Err(Error::ReleaseUnavailable)));
    Ok(())
}

#[test]
fn price_review_with_moving_target() -> Test {
    use worth_query_host::LandingOutcome;
    for reverse in [false, true] {
        let (home, _) = open(&RamDisk::new())?;
        let reviewer = buyer(&home, "buyer")?;
        draft(&reviewer)?;
        let branches = reviewer.branches();
        let fork = branches.create("proposal")?;
        let (target, proposal) = if reverse { (fork, MAIN) } else { (MAIN, fork) };
        let line = line_ref(1, 1);
        let price = |branch, cents| -> Test {
            branches.switch(branch)?;
            reviewer
                .act::<DraftOrder, _>(Run::Fresh, line.id(), None, |d| {
                    d.set(line, PoLine::UNIT_PRICE_CENTS, cents)?;
                    d.set(line, PoLine::APPROVED_UNIT_PRICE_CENTS, cents)
                })
                .and_then(Acted::executed)?;
            Ok(())
        };
        price(proposal, 12)?;
        price(target, 14)?;
        let mut review = branches.review(proposal)?;
        let conflicts = review.field_conflicts().to_vec();
        assert_eq!(conflicts.len(), 2);
        for conflict in conflicts {
            review.choose(&conflict, Side::Target)?;
        }
        assert_eq!(
            review.with_candidate(|p| Ok(p.row(line)?.unit_price_cents))?,
            14
        );
        price(target, 15)?;
        let moved = reviewer.pin()?.commit();
        let LandingOutcome::NotReady {
            review: mut next,
            reopened,
        } = branches.land(review, None)?
        else {
            return Err("a stale review moved the target".into());
        };
        assert_eq!(reviewer.pin()?.commit(), moved);
        assert_eq!(reopened.fields.len(), 2);
        for conflict in reopened.fields {
            assert_eq!(next.chosen(&conflict)?, None);
            next.choose(&conflict, Side::Source)?;
        }
        assert!(matches!(
            branches.land(next, None)?,
            LandingOutcome::Landed { .. }
        ));
        let row = reviewer.pin()?.row(line)?;
        assert_eq!((row.unit_price_cents, row.line_total_cents), (12, 12));
    }
    Ok(())
}
