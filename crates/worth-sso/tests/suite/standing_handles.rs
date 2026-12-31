//! Every handle opened on one identity home shares the applications bound
//! to it: a standing change made through any handle reaches an application
//! bound through another at once, suspending it there with its pending
//! approvals discarded, and lifting the suspension again on reactivation.
//! Revoking a workload reaches them the same way. The identity home is
//! never one of them.
use super::{
    fixture::{subject, Idp, Test},
    passkey_device::ORIGIN,
    standing_catch_up::{
        assert_review, bind, open, proposal_alice_approved, set_active, standing, INACTIVE,
    },
    workloads::{spec, workload_key, WORKER},
};
use worth_query_host::PrincipalStatus;
use worth_query_open::RamDisk;
use worth_sso::{Error, IdentityHome, RelyingParty};

/// A second handle on `idp`'s home, as another part of the process opens it.
fn second_handle(idp: &Idp) -> Test<IdentityHome> {
    Ok(IdentityHome::open(
        idp.home.clone(),
        idp.custody.key_custody(),
    )?)
}

#[test]
fn a_scim_deactivation_through_another_handle_suspends_an_application_bound_through_this_one(
) -> Test {
    let idp = Idp::new()?;
    let app = open(&RamDisk::new(), &idp.clock)?;
    let _verifier = bind(&idp.idp, &app)?;
    proposal_alice_approved(&idp.idp, &app)?;
    let other = second_handle(&idp)?;

    set_active(&other, false)?;
    assert_eq!(standing(&app)?, PrincipalStatus::Suspended, "told at once");
    assert_review(&app, INACTIVE)?;

    set_active(&other, true)?;
    assert_eq!(standing(&app)?, PrincipalStatus::Active, "lifted at once");
    assert_review(&app, (true, &[]))?;
    Ok(())
}

#[test]
fn a_subject_deactivated_and_registered_through_another_handle_moves_an_application_bound_here(
) -> Test {
    let idp = Idp::new()?;
    let app = open(&RamDisk::new(), &idp.clock)?;
    let key = subject(1).principal_key();
    idp.idp.register_subject(subject(1))?;
    let member = app.govern(|tx| tx.set_principal(&key, true))?.0;
    let other = second_handle(&idp)?;
    // Bound through the second handle, changed through the first.
    let _verifier = bind(&other, &app)?;
    let status = || {
        worth_query_ops::OpsHome::new(&app)
            .governance()
            .principal_status(member)
    };

    idp.idp.deactivate_subject(subject(1))?;
    assert_eq!(status()?, PrincipalStatus::Suspended);
    idp.idp.register_subject(subject(1))?;
    assert_eq!(status()?, PrincipalStatus::Active);
    Ok(())
}

#[test]
fn a_revoked_workload_is_suspended_in_every_bound_application_and_in_one_bound_later() -> Test {
    let idp = Idp::new()?;
    let key = workload_key()?.verifying_key().clone();
    let made = idp.idp.register_workload(spec(WORKER, key)?)?;
    let (live, later) = (RamDisk::new(), RamDisk::new());
    let app = open(&live, &idp.clock)?;
    let worker = app
        .govern(|tx| tx.set_principal(&made.principal_key, true))?
        .0;
    let _verifier = bind(&second_handle(&idp)?, &app)?;

    idp.idp.revoke_workload(WORKER)?;
    let status = worth_query_ops::OpsHome::new(&app)
        .governance()
        .principal_status(worker)?;
    assert_eq!(status, PrincipalStatus::Suspended, "told at once");

    let app = open(&later, &idp.clock)?;
    let worker = app
        .govern(|tx| tx.set_principal(&made.principal_key, true))?
        .0;
    let _verifier = bind(&idp.idp, &app)?;
    let status = worth_query_ops::OpsHome::new(&app)
        .governance()
        .principal_status(worker)?;
    assert_eq!(status, PrincipalStatus::Suspended, "caught up when bound");
    Ok(())
}

#[test]
fn binding_the_identity_home_as_its_own_application_is_refused_and_binds_nothing() -> Test {
    let idp = Idp::new()?;
    idp.idp.register_subject(subject(1))?;
    idp.idp.deactivate_subject(subject(1))?;
    let verifier = idp
        .idp
        .step_up_authenticator(RelyingParty::new(ORIGIN)?, true);
    let other = second_handle(&idp)?.step_up_authenticator(RelyingParty::new(ORIGIN)?, true);
    let bound = || {
        worth_query_ops::OpsHome::new(&idp.home)
            .lock_standing_bindings()
            .map(|apps| apps.len())
    };
    for refused in [verifier.bind(&idp.home), other.bind(&idp.home.clone())] {
        assert!(matches!(refused, Err(Error::BindingRefused)), "{refused:?}");
    }
    assert_eq!(bound().ok(), Some(0), "nothing registered");
    idp.idp.register_subject(subject(1))?;
    let key = subject(1).principal_key();
    let (_, now) = worth_query_ops::OpsHome::new(&idp.home)
        .governance()
        .find_principal(&key)?;
    assert_eq!(
        now,
        PrincipalStatus::Active,
        "no catch-up vetoed it at home"
    );

    let app = open(&RamDisk::new(), &idp.clock)?;
    verifier.bind(&app)?;
    assert_eq!(bound().ok(), Some(1), "the refusal left it unbound");
    Ok(())
}
