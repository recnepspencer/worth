//! Registering a deactivated subject again reactivates it everywhere the
//! identity home's word reaches: every bound application lifts the
//! suspension at once, counting its votes again, and one closed meanwhile
//! lifts it when bound. A principal the application suspended itself
//! stays suspended, whatever the identity home says. A suspension left by a
//! deactivation that failed at another application, landing nothing at the
//! identity home, is lifted by the next registration once bound.
use super::{
    cohosted_approvals::App,
    fixture::{subject, Idp, Test},
    standing_batches::{open as open_on, CutOff},
    standing_catch_up::{assert_review, bind, open, proposal_approved_by, INACTIVE},
};
use worth_query_host::{Home, PrincipalStatus};
use worth_query_open::RamDisk;

#[test]
fn registering_a_deactivated_subject_lifts_its_suspension_in_a_bound_application_at_once() -> Test {
    let idp = Idp::new()?;
    let app = open(&RamDisk::new(), &idp.clock)?;
    let _verifier = bind(&idp.idp, &app)?;
    let key = subject(1).principal_key();
    idp.idp.register_subject(subject(1))?;
    proposal_approved_by(&app, &key)?;
    let status = || {
        Test::Ok(
            worth_query_ops::OpsHome::new(&app)
                .governance()
                .find_principal(&key)?
                .1,
        )
    };

    idp.idp.deactivate_subject(subject(1))?;
    assert_eq!(status()?, PrincipalStatus::Suspended);
    assert_review(&app, INACTIVE)?;
    idp.idp.register_subject(subject(1))?;
    assert_eq!(status()?, PrincipalStatus::Active, "lifted at once");
    assert_review(&app, (true, &[]))?;
    Ok(())
}

#[test]
fn a_reregistration_missed_while_closed_is_learned_when_bound() -> Test {
    let idp = Idp::new()?;
    let disk = RamDisk::new();
    let app = open(&disk, &idp.clock)?;
    let verifier = bind(&idp.idp, &app)?;
    let key = subject(1).principal_key();
    idp.idp.register_subject(subject(1))?;
    proposal_approved_by(&app, &key)?;
    idp.idp.deactivate_subject(subject(1))?;
    drop((verifier, app));

    idp.idp.register_subject(subject(1))?;
    let app = open(&disk, &idp.clock)?;
    let status = || {
        Test::Ok(
            worth_query_ops::OpsHome::new(&app)
                .governance()
                .find_principal(&key)?
                .1,
        )
    };
    assert_eq!(status()?, PrincipalStatus::Suspended, "not yet told");
    let _verifier = bind(&idp.idp, &app)?;
    assert_eq!(status()?, PrincipalStatus::Active);
    assert_review(&app, (true, &[]))?;
    Ok(())
}

#[test]
fn a_local_suspension_outlasts_the_identity_homes_reactivation_live_and_on_a_bind() -> Test {
    let idp = Idp::new()?;
    let disk = RamDisk::new();
    let app = open(&disk, &idp.clock)?;
    let verifier = bind(&idp.idp, &app)?;
    let key = subject(1).principal_key();
    idp.idp.register_subject(subject(1))?;
    let member = app.govern(|tx| tx.set_principal(&key, true))?.0;
    worth_query_ops::OpsHome::new(&app)
        .governance()
        .deactivate_principal(member)?;
    let status = |app: &Home<App>| {
        worth_query_ops::OpsHome::new(app)
            .governance()
            .principal_status(member)
    };

    idp.idp.deactivate_subject(subject(1))?;
    idp.idp.register_subject(subject(1))?;
    assert_eq!(status(&app)?, PrincipalStatus::Suspended, "live");
    drop((verifier, app));

    idp.idp.deactivate_subject(subject(1))?;
    idp.idp.register_subject(subject(1))?;
    let app = open(&disk, &idp.clock)?;
    let _verifier = bind(&idp.idp, &app)?;
    assert_eq!(status(&app)?, PrincipalStatus::Suspended, "bound again");
    Ok(())
}

#[test]
fn a_suspension_left_by_a_deactivation_failing_at_another_application_is_lifted_on_a_bind() -> Test
{
    let idp = Idp::new()?;
    let (disk, cut_off) = (RamDisk::new(), CutOff::new());
    let first = open(&disk, &idp.clock)?;
    let second = open_on(&RamDisk::new(), &cut_off)?;
    let key = subject(1).principal_key();
    let member = first.govern(|tx| tx.set_principal(&key, true))?.0;
    second.govern(|tx| tx.set_principal(&key, true))?;
    let verifiers = (bind(&idp.idp, &first)?, bind(&idp.idp, &second)?);
    let status = |app: &Home<App>| {
        worth_query_ops::OpsHome::new(app)
            .governance()
            .principal_status(member)
    };

    cut_off.cut_after(0);
    assert!(idp.idp.deactivate_subject(subject(1)).is_err());
    assert_eq!(
        status(&first)?,
        PrincipalStatus::Suspended,
        "its veto landed"
    );
    let unknown = worth_query_ops::OpsHome::new(&idp.home)
        .governance()
        .find_principal(&key)?
        .1;
    assert_eq!(
        unknown,
        PrincipalStatus::Unknown,
        "the identity home kept nothing"
    );
    drop((verifiers, first));

    idp.idp.register_subject(subject(1))?;
    let first = open(&disk, &idp.clock)?;
    assert_eq!(status(&first)?, PrincipalStatus::Suspended, "not yet told");
    let _verifier = bind(&idp.idp, &first)?;
    assert_eq!(status(&first)?, PrincipalStatus::Active);
    Ok(())
}
