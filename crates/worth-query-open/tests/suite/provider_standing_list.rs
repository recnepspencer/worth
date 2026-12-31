//! The list of applications a provider's home publishes standing to never
//! holds that home itself, whichever handle binds it, and forgets an
//! application once it closes.
use worth_query_host::{Error, PrincipalStatus};

use super::fixture::ram_home;

#[test]
fn a_home_refuses_its_own_binding_into_the_list_it_publishes_to() -> Result<(), Error> {
    let provider = ram_home();
    let other_handle = provider.clone();
    let mut bound = worth_query_ops::OpsHome::new(&provider).lock_standing_bindings()?;
    assert!(!bound.register(worth_query_ops::OpsHome::new(&provider).standing_binding()));
    assert!(!bound.register(worth_query_ops::OpsHome::new(&other_handle).standing_binding()));
    assert!(bound.is_empty(), "nothing registered");
    Ok(())
}

#[test]
fn the_list_publishes_to_an_application_until_it_closes() -> Result<(), Error> {
    let (provider, app) = (ram_home(), ram_home());
    let member = app.govern(|tx| tx.set_principal(b"alice", true))?.0;
    let mut bound = worth_query_ops::OpsHome::new(&provider).lock_standing_bindings()?;
    assert!(bound.register(worth_query_ops::OpsHome::new(&app).standing_binding()));
    bound.publish(b"alice", false)?;
    let status = worth_query_ops::OpsHome::new(&app)
        .governance()
        .principal_status(member)?;
    assert_eq!(status, PrincipalStatus::Suspended);
    drop(app);
    bound.publish(b"alice", true)?;
    assert!(bound.is_empty(), "a closed application is forgotten");
    Ok(())
}
