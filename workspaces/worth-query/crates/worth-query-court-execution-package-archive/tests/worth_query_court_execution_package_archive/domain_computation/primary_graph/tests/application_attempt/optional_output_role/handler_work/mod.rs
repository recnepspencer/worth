use crate::domain_computation::primary_graph::tests::application_attempt::optional_output_role::*;
use worth_query_execution::facade::domain_computation::WorthQueryMutationHandlerWork;
use worth_query_execution::facade::primary_graph::CommitPlan;

#[test]
fn handler_projection_work_survives_candidate_denials_and_domain_refusal() {
    {
        let world = installed_authorization_world(true, worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system());

        for plan in [
            OptionalOutputPlan::RequiredAndOptionalTwice,
            OptionalOutputPlan::OptionalOnly,
        ] {
            let (report, _) = { execute_report_with_key(&world, plan, "candidate-denial") };
            let WorthQueryMutationHandlerWork::Captured(work) = report.decision_work() else {
                panic!("the real installed handler must execute before candidate refusal");
            };
            assert!(work.handler_contacted());
            assert_eq!(work.projection_work().equality_lookups(), 1);
            assert_eq!(work.projection_work().index_candidates_examined(), 1);
            assert_eq!(work.projection_work().provider_work_units(), 2);
            assert!(
                report.into_outcome().is_err(),
                "the real candidate contract refuses {plan:?}"
            );
        }

        let (report, key) = {
            execute_report_with_key(
                &world,
                OptionalOutputPlan::RequiredAfterIndexedAbsence,
                "publish-membership",
            )
        };
        let WorthQueryMutationHandlerWork::Captured(work) = report.decision_work() else {
            panic!("the complete indexed decision executes");
        };
        assert_eq!(work.projection_work().equality_lookups(), 2);
        assert_eq!(work.projection_work().index_candidates_examined(), 1);
        assert_eq!(work.projection_work().provider_work_units(), 3);
        let Ok(HandlerResult::Completed(completed)) = report.into_outcome() else {
            panic!("the installed handler prepares the membership correction");
        };
        let (program, _) = completed.into_parts();
        assert!(matches!(
            world.application.compare_and_commit(
                program,
                CommitPlan::ordinary(key),
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            ),
            WorthQueryApplicationCommitOutcome::Committed(_)
        ));

        let (report, _) = {
            execute_report_for_input(
                &world,
                OptionalOutputInput {
                    status: "unrelated".to_owned(),
                    plan: OptionalOutputPlan::RequiredAfterIndexedAbsence,
                },
                "membership-exists",
            )
        };
        let WorthQueryMutationHandlerWork::Captured(work) = report.decision_work() else {
            panic!("the installed decision executes before refusing existing membership");
        };
        assert!(work.handler_contacted());
        assert_eq!(work.projection_work().equality_lookups(), 2);
        assert_eq!(work.projection_work().index_candidates_examined(), 2);
        assert_eq!(work.projection_work().provider_work_units(), 4);
        assert!(matches!(
            report.into_outcome(),
            Ok(HandlerResult::DomainDenied(_))
        ));
    }
}
