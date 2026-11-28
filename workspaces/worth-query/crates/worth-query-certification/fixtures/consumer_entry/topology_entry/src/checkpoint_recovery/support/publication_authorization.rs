use super::*;
use worth_query_host::facade::{
    application_entry::{
        WorthQueryApplicationOutputDemandDenial, WorthQueryApplicationProgramOutputProgress,
        WorthQueryRequiredOutputPreparationDenial,
    },
    primary_graph::WorthQueryOutputDemandDenialKind,
};

#[test]
fn body_editor_without_publisher_ability_cannot_publish_required_output() {
    let _guard = checkpoint_recovery_test_guard();
    let application =
        install_on_clock_with_principal(authentication::WorthQueryAdmissionClock::system(), 2);
    let (scope, principal) = authenticate(&application);
    let request = application.request(&principal, &scope);
    let mut output = request
        .advanced()
        .start_program_outputs::<CheckpointProgram, CheckpointRoot>(
            &application,
            PlanarOutputDemand::new("anchor-a"),
            Default::default(),
        )
        .unwrap();
    let denial = (0..256)
        .find_map(|_| match output.advance(&application, &request) {
            Err(denial) => Some(denial),
            Ok(
                WorthQueryApplicationProgramOutputProgress::Pending
                | WorthQueryApplicationProgramOutputProgress::Progressed,
            ) => None,
            Ok(WorthQueryApplicationProgramOutputProgress::Settled(_)) => {
                panic!("the editor cannot publish the required final output")
            }
        })
        .expect("the publication must decide");
    let WorthQueryRequiredOutputPreparationDenial::Demand(
        WorthQueryApplicationOutputDemandDenial::Demand(denial),
    ) = denial
    else {
        panic!("expected the final producer's authorization denial: {denial:?}")
    };
    assert_eq!(
        denial.subject(),
        "worth.query.certification.planar-final-output-producer.v2"
    );
    assert!(matches!(
        denial.kind(),
        WorthQueryOutputDemandDenialKind::RequestAuthorization(_)
    ));
}
