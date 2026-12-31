//! A gate decides a landing on the refs published in its frame: a merge
//! into main lands only with its release pin, tag and freeze, whichever way
//! the merge moves the ref, and a movement that publishes nothing shows the
//! gate nothing.

use worth_query_ops::OpsReadinessExt;
use worth_query_ops::OpsSessionBranchesExt;
mod references;

use worth_query_decl::lowering::{
    BranchGateDecl, BranchPolicyDecl, RefOrigin, WorthBranchPolicy, WorthGate,
};
use worth_query_decl::PublicationEdit;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, BranchProtection, EntityRef, Landing, RebacPolicy,
    RefMove, Scope, ScopeRows, Violation, WorthAction, WorthBranch, WorthEntity,
};
use worth_query_host::{
    Acted, BranchId, CommitId, Error, Home, RefTransaction, Run, Session, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::GateReadiness;
use PublicationEdit::{Pin, Share, Tag};
use RefOrigin::{BranchHead, LandedCommit};

use super::fixture::{config, principal, OWNER, SCOPE};

#[derive(WorthEntity)]
#[worth(name = "ship.item")]
pub struct Item {
    pub amount: i64,
    pub package: Option<worth_query_decl::BlobField<i64>>,
}

#[derive(WorthAction)]
#[worth(name = "ship.edit", writes(Item))]
pub struct ShipEdit {}

const ONE: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};
#[worth_query_host::action(
    name = "ship.authorize",
    subject = approved_item,
    writes(Item),
    branch_quorum = ONE
)]
pub fn authorize(
    d: &mut worth_query_host::Draft<'_, Ship, Authorize>,
    approved_item: EntityRef<Item>,
    item: EntityRef<Item>,
    amount: i64,
    package: Option<worth_query_decl::InlineBytes<128>>,
) -> Result<(), Error> {
    let _ = approved_item;
    if let Some(bytes) = package {
        let staged: worth_query_host::StagedBlobId =
            worth_value::decode_admitted(bytes.as_bytes(), worth_value::DecodeBudget::STORED)
                .map_err(|_| Error::release_unavailable())?;
        d.attach_blob(item, Item::PACKAGE, staged)?;
    }
    d.set(item, Item::AMOUNT, amount)
}
mod signed_subject;

const PIN: &str = "release/r1";
const SLOT: u32 = 7;

/// A merge lands with the whole release; any other movement publishes
/// nothing.
pub struct WholeRelease;

impl WorthGate for WholeRelease {
    const NAME: &'static str = "ship.whole_release";
    const REASONS: &'static [&'static str] = &["pin", "tag", "freeze", "published"];
    type Entity = Item;

    fn prepare_scope(_: &Landing) -> Scope<Item> {
        Scope::partition(SCOPE)
    }

    fn check(
        landing: &Landing,
        _: &Scope<Item>,
        rows: ScopeRows<'_, Item>,
    ) -> Result<(), Violation> {
        let refuse = |reason| Err(Violation::new("a release lands whole").with_reason(reason));
        let edits = &landing.edits;
        for row in rows.iter() {
            if row.get(Item::AMOUNT)? == 6
                && (landing.approved_action::<Authorize>() != Some(row.id().id())
                    || landing.now >= worth_query_decl::Timestamp::from_unix_micros(1_000_010)
                    || landing.actor.is_none()
                    || landing.movement != RefMove::Merge
                    || landing.approval_digest().is_none()
                    || edits.iter().count() != 3)
            {
                return refuse("published");
            }
        }
        if !matches!(landing.movement, RefMove::Merge | RefMove::FastForward) {
            return match edits.is_empty() {
                true => Ok(()),
                false => refuse("published"),
            };
        }
        let pinned = |edit: &PublicationEdit| {
            matches!(edit, Pin { name, origin: LandedCommit, protection }
                if name == PIN && protection.forbids_delete())
        };
        let tagged = |edit: &PublicationEdit| {
            matches!(
                edit,
                Tag {
                    slot: SLOT,
                    expected: None,
                    origin: LandedCommit
                }
            )
        };
        let frozen = |edit: &PublicationEdit| {
            matches!(edit, Share { branch, protection: Some(kept) }
                if *branch != landing.target && kept.forbids_direct_writes())
        };
        if !edits.iter().any(pinned) {
            return refuse("pin");
        }
        if !edits.iter().any(tagged) {
            return refuse("tag");
        }
        if !edits.iter().any(frozen) {
            return refuse("freeze");
        }
        Ok(())
    }
}

const WHOLE: BranchGateDecl = BranchGateDecl::of::<WholeRelease>();

pub struct Shipping;

impl ::worth_query_decl::__macro::WorthDeclaration for Shipping {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Shipping {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("ship.shipping", &[WHOLE], &[]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Shipping)]
pub struct Main;

#[derive(WorthBranch)]
#[worth(prefix = "release/", forbid_delete)]
pub struct Released;

#[worth_query_host::action(name = "ship.set_item_amount", writes(Item::AMOUNT))]
pub fn set_item_amount(
    d: &mut worth_query_host::Draft<'_, Ship, SetItemAmount>,
    row: worth_query_decl::EntityRef<Item>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Item::AMOUNT, value)
}

#[worth_query_host::action(name = "ship.act_world_on", writes(Item))]
pub fn act_world_on(
    d: &mut worth_query_host::Draft<'_, Ship, ActWorldOn>,
) -> Result<[worth_query_decl::EntityRef<Item>; 2], worth_query_host::Error> {
    Ok([
        d.insert(Item {
            amount: 1,
            package: None,
        })?,
        d.insert(Item {
            amount: 1,
            package: None,
        })?,
    ])
}

worth_program! {
    pub struct Ship;
    name: "ship",


    declare: [Shipping, Main, Released, Item, ShipEdit, Authorize, SetItemAmount, ActWorldOn],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn frozen() -> BranchProtection {
    BranchProtection::open().forbid_direct_writes()
}

fn set(session: &Session<Ship>, item: EntityRef<Item>, amount: i64) -> CommitId {
    session
        .act(Run::fresh(SetItemAmount {
            row: item,
            value: amount,
        }))
        .and_then(Acted::executed)
        .unwrap();
    session.pin().unwrap().commit()
}

struct World {
    _home: Home<Ship>,
    session: Session<Ship>,
    item: EntityRef<Item>,
    other: EntityRef<Item>,
    source: BranchId,
    head: CommitId,
}

/// Main with two items, and a branch changing one; main has moved on since
/// the fork when `diverged`, so merging commits rather than fast-forwards.
fn world(diverged: bool) -> World {
    let home = worth_query_open::HomeBuilder::<Ship>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    world_on(home, diverged)
}

fn world_on(home: Home<Ship>, diverged: bool) -> World {
    let who = principal(&home, "releaser", &[OWNER, &[Ability::Protect]].concat());
    let session = home.session(who).unwrap();
    let ([item, other], _) = session
        .act(Run::fresh(ActWorldOn {}))
        .and_then(Acted::executed)
        .unwrap();
    let source = session.branches().create("next").unwrap();
    if diverged {
        set(&session, other, 2);
    }
    session.branches().switch(source).unwrap();
    set(&session, item, 5);
    session.branches().switch(MAIN).unwrap();
    let head = session.pin().unwrap().commit();
    World {
        _home: home,
        session,
        item,
        other,
        source,
        head,
    }
}

impl World {
    fn refs(&self) -> RefTransaction<'_, Ship> {
        self.session.branches().ref_transaction().unwrap()
    }

    fn readiness(&self, refs: &RefTransaction<'_, Ship>) -> GateReadiness {
        let review = refs.review(self.source).unwrap();
        let gates = &review.readiness().unwrap().details().gates;
        assert_eq!(gates.len(), 1);
        gates[0].1
    }

    fn assert_untouched(&self) {
        let branches = self.session.branches();
        assert_eq!(self.session.pin().unwrap().commit(), self.head);
        assert!(branches.lookup(PIN).is_err());
        assert_eq!(branches.tag(MAIN, SLOT).unwrap(), None);
        assert_eq!(
            branches.protection(self.source).unwrap(),
            BranchProtection::open()
        );
    }
}

#[test]
fn a_merge_carrying_its_whole_release_lands_with_every_ref() {
    for diverged in [false, true] {
        let w = world(diverged);
        let whole = w
            .refs()
            .pin(PIN, LandedCommit)
            .tag(SLOT, None, LandedCommit)
            .protect(w.source, frozen());
        assert_eq!(w.readiness(&whole), GateReadiness::Pass);
        let landed = whole.merge(w.source, None, None).unwrap();
        let landed = landed.commit().unwrap();
        let branches = w.session.branches();
        assert_eq!(w.session.pin().unwrap().commit(), landed);
        assert_eq!(branches.tag(MAIN, SLOT).unwrap(), Some(landed));
        assert_eq!(branches.protection(w.source).unwrap(), frozen());
        let pin = branches.lookup(PIN).unwrap();
        branches.switch(pin).unwrap();
        assert_eq!(w.session.pin().unwrap().commit(), landed);
    }
}

#[test]
fn a_merge_short_of_one_release_edit_is_refused_and_moves_no_ref() {
    type Compose = for<'a> fn(RefTransaction<'a, Ship>, BranchId) -> RefTransaction<'a, Ship>;
    let short: [(&str, Compose); 6] = [
        ("pin", |refs, _| refs),
        ("pin", |refs, source| {
            refs.tag(SLOT, None, LandedCommit).protect(source, frozen())
        }),
        // The opening head is not the release.
        ("pin", |refs, source| {
            refs.pin(PIN, BranchHead)
                .tag(SLOT, None, LandedCommit)
                .protect(source, frozen())
        }),
        ("tag", |refs, source| {
            refs.pin(PIN, LandedCommit).protect(source, frozen())
        }),
        ("freeze", |refs, _| {
            refs.pin(PIN, LandedCommit).tag(SLOT, None, LandedCommit)
        }),
        // Protected against deletion alone, the source is not frozen.
        ("freeze", |refs, source| {
            refs.pin(PIN, LandedCommit)
                .tag(SLOT, None, LandedCommit)
                .protect(source, BranchProtection::open().forbid_delete())
        }),
    ];
    for diverged in [false, true] {
        let w = world(diverged);
        for (reason, compose) in short {
            let refs = compose(w.refs(), w.source);
            assert_eq!(w.readiness(&refs), GateReadiness::Fail, "{reason}");
            let refused: Error = refs.merge(w.source, None, None).unwrap_err();
            assert_eq!(
                refused.gate().map(|g| g.gate()),
                Some(WHOLE.id()),
                "{refused:?}"
            );
            assert_eq!(refused.spec().gate_reason, Some(reason));
            w.assert_untouched();
        }
    }
}

#[test]
fn a_movement_publishing_no_ref_shows_the_gate_no_edit() {
    let w = world(true);
    let commit = set(&w.session, w.item, 3);
    w.session.branches().revert_commit(commit).unwrap();
    w.session
        .history()
        .undo(&w.session.branch_head().unwrap())
        .unwrap();
    w.session
        .history()
        .redo(&w.session.branch_head().unwrap())
        .unwrap();
    w.session.branches().switch(w.source).unwrap();
    let picked = w.session.pin().unwrap().commit();
    w.session.branches().switch(MAIN).unwrap();
    let before = w.session.pin().unwrap().commit();
    w.session.branches().cherry_pick(picked).unwrap();
    assert_ne!(w.session.pin().unwrap().commit(), before);
}

#[test]
fn release_checks_every_datum_even_after_an_unrelated_commit() {
    use super::fixture::datums::{self};
    let home = datums::open(&RamDisk::new());
    let (s, drawing) = datums::drawing(&home);
    drawing.split(&s);
    drawing.unrelated(&s);
    let branches = s.branches();
    branches.switch(MAIN).unwrap();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(drawing.branch))
        .unwrap();
    assert_eq!(
        review.readiness().unwrap().details().gates[0].1,
        GateReadiness::Fail
    );
    let refused = branches
        .merge_branch(drawing.branch, None, None)
        .unwrap_err();
    assert_eq!(
        refused.spec().gate_reason,
        Some("broken_reference"),
        "{refused:?}"
    );
    assert_eq!(refused.spec().gate_subject, Some(drawing.datum.id()));
    branches.switch(drawing.branch).unwrap();
    datums::edit(
        &s,
        datums::RetargetDatumFace {
            datum: drawing.datum,
            face: drawing.left,
        },
    )
    .unwrap();
    branches.switch(MAIN).unwrap();
    branches.merge_branch(drawing.branch, None, None).unwrap();
    assert_eq!(drawing.state(&s), worth_query_decl::NameStanding::Live);
}
