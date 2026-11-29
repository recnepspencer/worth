//! Fund retained producer work on a fresh Session after interruption.
use super::*;

#[test]
fn a_cancelled_request_can_resume_the_original_managed_demand() {
    let directory = worth_query_testkit_document_retention::facade::directory_home::unique_directory(
        "session-demand",
    );
    let selections = Selections::default();
    let home = world::open_directory(directory, 1, selections.clone(), false);
    let (scope, principal, cancellation) = world::authenticate_cancellable(&home);
    let mut demand = home
        .request(&principal, &scope)
        .demand(parent::Demand("root".into()))
        .start_in_program::<Program, FullTree>(&home)
        .unwrap()
        .into_continuation();
    let session = home.home().session(&principal);
    cancellation.cancel();
    let stopped = session.clone().with_cancellation(cancellation.token());
    assert!(matches!(
        stopped.compute().advance_demand(&mut demand),
        Err(WorthQueryApplicationOutputDemandDenial::Demand(ref cause))
            if matches!(cause.kind(), WorthQueryOutputDemandDenialKind::ExecutionRequest(_)
                | WorthQueryOutputDemandDenialKind::Cancelled)
    ));
    assert!(selections.lock().unwrap().is_empty());

    let settled = (0..16)
        .find_map(|_| match session.compute().advance_demand(&mut demand).unwrap() {
            WorthQueryApplicationOutputDemandProgress::Settled(settled) => Some(settled),
            WorthQueryApplicationOutputDemandProgress::Progressed
            | WorthQueryApplicationOutputDemandProgress::Pending => None,
        })
        .expect("the original demand settles with fresh funding");
    assert_eq!(settled.producer_contacts_in_this_demand(), 1);
    let rows = session.query(Read("root.0".into())).unwrap();
    assert_eq!(rows[0].generated_by, "root");
    demand.close();
}
