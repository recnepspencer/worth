//! An application home bound to a co-hosted identity home learns every
//! standing change it missed while it was closed: binding suspends a user
//! deactivated meanwhile, discarding its pending approvals as `Inactive`,
//! lifts the provider's suspension of one reactivated, and changes nothing
//! when bound again, after a warm or a cold reopen alike.
use super::{
    cohosted_approvals::{signer, App, Edit, Part},
    fixture::{subject, Idp, Test},
    passkey_device::ORIGIN,
};
use std::num::NonZeroU8;
use worth_query_decl::EntityId;
use worth_query_host::{ApprovalDiscard, Home, HomeId, PrincipalStatus, Run, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_sso::{
    FederatedSubject, IdentityHome, RelyingParty, ScimUserWrite, SsoStepUpAuthenticator,
};

pub(super) const APP: HomeId = HomeId::from_bytes([7; 16]);
pub(super) const ALICE: &[u8] = b"idp:okta:sub:alice";

pub(super) fn alice() -> Test<FederatedSubject> {
    Ok(FederatedSubject::from_principal_key(ALICE).ok_or("a subject")?)
}

pub(super) fn set_active(idp: &IdentityHome, active: bool) -> Test {
    let write = ScimUserWrite::Update {
        user_name: None,
        active: Some(active),
    };
    Ok(idp.apply_scim_user(&alice()?, &write)?)
}

/// Opens the application home on `disk`, closed first if it was open.
pub(super) fn open(disk: &RamDisk, clock: &std::sync::Arc<ManualClock>) -> Test<Home<App>> {
    let config = HomeConfig::new(APP, clock.clone(), CursorKey::new([17; 32]));
    Ok(
        worth_query_open::HomeBuilder::<App>::new(RamMedia::new(disk), config)
            .open()?
            .0,
    )
}

/// A fresh step-up verifier of `idp`, bound to `app`.
pub(super) fn bind(idp: &IdentityHome, app: &Home<App>) -> Test<SsoStepUpAuthenticator> {
    let verifier = idp.step_up_authenticator(RelyingParty::new(ORIGIN)?, true);
    verifier.bind(app)?;
    Ok(verifier)
}

/// Provisions Alice, opens a proposal on the application home that only
/// her team's vote lands, and has her vote for it.
pub(super) fn proposal_alice_approved(idp: &IdentityHome, app: &Home<App>) -> Test {
    let create = ScimUserWrite::Create {
        user_name: "alice".into(),
        active: None,
    };
    idp.apply_scim_user(&alice()?, &create)?;
    proposal_approved_by(app, ALICE)
}

/// Opens a proposal on the application home that only the team of the
/// principal `reviewer` names lands, and has that principal vote for it.
pub(super) fn proposal_approved_by(app: &Home<App>, reviewer: &[u8]) -> Test {
    let (lander, author, reviewer) = (
        signer(app, b"lander")?,
        signer(app, b"author")?,
        signer(app, reviewer)?,
    );
    let quality = app.govern(|tx| tx.set_principal(b"quality", true))?.0;
    app.govern(|tx| tx.set_member(reviewer.principal(), quality, true))?;
    app.govern(|tx| tx.set_approval_group(MAIN, quality, Some(NonZeroU8::MIN)))?;
    let source = author.branches().create("proposal")?;
    author.branches().switch(source)?;
    let principal = author.principal();
    (author.act(Run::fresh(principal, Edit {}), |d, _| {
        d.insert(Part { size: 5 })
    }))?
    .executed()?;
    let plan = lander
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))?;
    reviewer.branches().approve(plan.proposal()?)?;
    assert_eq!(review(app)?, (true, vec![]), "the reviewer's vote lands it");
    Ok(())
}

/// Alice's standing in `app`, as its own governance answers.
pub(super) fn standing(app: &Home<App>) -> Test<PrincipalStatus> {
    Ok(worth_query_ops::OpsHome::new(app)
        .governance()
        .find_principal(ALICE)?
        .1)
}

/// Whether the proposal's quorum is met, and why each vote is discarded.
pub(super) fn review(app: &Home<App>) -> Test<(bool, Vec<ApprovalDiscard>)> {
    let lander = worth_query_ops::OpsHome::new(app)
        .governance()
        .find_principal(b"lander")?
        .0;
    let lander = app.session(lander)?;
    let source = lander.branches().lookup("proposal")?;
    use worth_query_ops::OpsReadinessExt;
    let preview = lander
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))?;
    let rule = preview
        .readiness()?
        .details()
        .approvals
        .first()
        .ok_or("one rule")?
        .1
        .clone();
    Ok((
        rule.met(),
        rule.discarded.into_iter().map(|(_, why)| why).collect(),
    ))
}

pub(super) const INACTIVE: (bool, &[ApprovalDiscard]) = (false, &[ApprovalDiscard::Inactive]);

pub(super) fn assert_review(app: &Home<App>, (met, discarded): (bool, &[ApprovalDiscard])) -> Test {
    assert_eq!(review(app)?, (met, discarded.to_vec()));
    Ok(())
}

#[test]
fn binding_after_a_deactivation_missed_while_closed_suspends_and_discards() -> Test {
    let idp = Idp::new()?;
    let disk = RamDisk::new();
    let app = open(&disk, &idp.clock)?;
    let verifier = bind(&idp.idp, &app)?;
    proposal_alice_approved(&idp.idp, &app)?;
    drop((verifier, app));

    set_active(&idp.idp, false)?;
    let app = open(&disk, &idp.clock)?;
    assert_eq!(standing(&app)?, PrincipalStatus::Active, "not yet told");
    let verifier = bind(&idp.idp, &app)?;
    assert_eq!(standing(&app)?, PrincipalStatus::Suspended);
    assert_review(&app, INACTIVE)?;
    let source = app.session(
        worth_query_ops::OpsHome::new(&app)
            .governance()
            .find_principal(b"lander")?
            .0,
    )?;
    let proposal = source.branches().lookup("proposal")?;
    assert!(source
        .branches()
        .merge_branch(proposal, None, None)
        .is_err());

    // Bound again, on the same open home: nothing moves.
    bind(&idp.idp, &app)?;
    assert_eq!(standing(&app)?, PrincipalStatus::Suspended);
    assert_review(&app, INACTIVE)?;
    drop(verifier);
    Ok(())
}

#[test]
fn binding_after_a_reactivation_missed_while_closed_lifts_the_suspension() -> Test {
    let idp = Idp::new()?;
    let disk = RamDisk::new();
    let app = open(&disk, &idp.clock)?;
    let verifier = bind(&idp.idp, &app)?;
    proposal_alice_approved(&idp.idp, &app)?;
    set_active(&idp.idp, false)?;
    assert_eq!(standing(&app)?, PrincipalStatus::Suspended, "told live");
    drop((verifier, app));

    set_active(&idp.idp, true)?;
    let app = open(&disk, &idp.clock)?;
    assert_eq!(standing(&app)?, PrincipalStatus::Suspended, "not yet told");
    let _verifier = bind(&idp.idp, &app)?;
    assert_eq!(standing(&app)?, PrincipalStatus::Active);
    assert_review(&app, (true, &[]))?;
    Ok(())
}

#[test]
fn a_cold_reopen_of_both_homes_still_catches_up_and_a_local_suspension_stays() -> Test {
    let idp = Idp::new()?;
    let disk = RamDisk::new();
    let app = open(&disk, &idp.clock)?;
    let verifier = bind(&idp.idp, &app)?;
    proposal_alice_approved(&idp.idp, &app)?;
    let local = app.govern(|tx| tx.set_principal(b"local", true))?.0;
    drop((verifier, app));

    idp.idp.apply_scim_user(&alice()?, &ScimUserWrite::Delete)?;
    let idp = idp.reopen()?;
    let app = open(&disk, &idp.clock)?;
    let verifier = bind(&idp.idp, &app)?;
    assert_eq!(standing(&app)?, PrincipalStatus::Suspended);
    assert_review(&app, INACTIVE)?;
    drop((verifier, app));

    // A principal the identity home never set the standing of keeps the
    // standing the application gave it.
    let idp = idp.reopen()?;
    let app = open(&disk, &idp.clock)?;
    worth_query_ops::OpsHome::new(&app)
        .governance()
        .deactivate_principal(local)?;
    let _verifier = bind(&idp.idp, &app)?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&app)
            .governance()
            .principal_status(local)?,
        PrincipalStatus::Suspended
    );
    assert_eq!(standing(&app)?, PrincipalStatus::Suspended);
    Ok(())
}

#[test]
fn a_subject_deactivated_directly_is_suspended_live_and_on_a_later_bind() -> Test {
    let idp = Idp::new()?;
    let disk = RamDisk::new();
    let app = open(&disk, &idp.clock)?;
    let register = |n| -> Test<EntityId> {
        idp.idp.register_subject(subject(n))?;
        Ok(app
            .govern(|tx| tx.set_principal(&subject(n).principal_key(), true))?
            .0)
    };
    let (first, second) = (register(1)?, register(2)?);
    let status = |app: &Home<App>, who| {
        worth_query_ops::OpsHome::new(app)
            .governance()
            .principal_status(who)
    };
    let verifier = bind(&idp.idp, &app)?;
    idp.idp.deactivate_subject(subject(1))?;
    assert_eq!(
        status(&app, first)?,
        PrincipalStatus::Suspended,
        "told live"
    );
    drop((verifier, app));

    idp.idp.deactivate_subject(subject(2))?;
    let app = open(&disk, &idp.clock)?;
    assert_eq!(
        status(&app, second)?,
        PrincipalStatus::Active,
        "not yet told"
    );
    let _verifier = bind(&idp.idp, &app)?;
    assert_eq!(status(&app, first)?, PrincipalStatus::Suspended);
    assert_eq!(status(&app, second)?, PrincipalStatus::Suspended);
    Ok(())
}
