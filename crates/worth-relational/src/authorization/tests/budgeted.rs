use super::{allow_path, allow_plan, authorization_fixture, ENTITY_KIND};
use crate::authorization::{
    RelationalAuthorizationBudgetedObservationStop as Stop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationFreshness,
    RelationalAuthorizationSubjectReachPlan,
};
use crate::facade::history::BranchId;
use crate::tests::support::delete_relation_on_branch;

#[derive(Debug, Eq, PartialEq)]
enum Exhausted {
    Work,
    Preparation,
}

struct Budget {
    work: u64,
    bytes: u64,
    work_limit: u64,
    byte_limit: u64,
}
impl Budget {
    fn unlimited() -> Self {
        Self {
            work: 0,
            bytes: 0,
            work_limit: u64::MAX,
            byte_limit: u64::MAX,
        }
    }
}
impl RelationalAuthorizationObservationAdmission for Budget {
    type Stop = Exhausted;
    fn prepare(&mut self, work: u64, bytes: u64) -> Result<(), Exhausted> {
        let next_work = self.work.checked_add(work).ok_or(Exhausted::Work)?;
        let next_bytes = self
            .bytes
            .checked_add(bytes)
            .ok_or(Exhausted::Preparation)?;
        if next_work > self.work_limit {
            return Err(Exhausted::Work);
        }
        if next_bytes > self.byte_limit {
            return Err(Exhausted::Preparation);
        }
        self.work = next_work;
        self.bytes = next_bytes;
        Ok(())
    }
}

#[test]
fn budgeted_observer_matches_ordinary_authorization_and_held_old_root() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let ordinary = fixture
        .runtime
        .observe_authorization(
            allow_plan(snapshot.clone(), fixture.principal, fixture.scope),
            execution,
        )
        .unwrap();
    let observe = |snapshot, budget: &mut Budget| {
        fixture.runtime.observe_authorization_budgeted(
            allow_plan(snapshot, fixture.principal, fixture.scope),
            budget,
            execution,
        )
    };
    let bounded = observe(snapshot.clone(), &mut Budget::unlimited()).unwrap();
    assert_eq!(bounded.paths(), ordinary.paths());
    assert_eq!(bounded.counters(), ordinary.counters());
    assert!(bounded.paths()[0].matched());
    let revoked = delete_relation_on_branch(
        execution,
        &fixture.runtime,
        fixture.role_scope_relation,
        BranchId("main".to_string()),
    );
    let old = observe(snapshot, &mut Budget::unlimited()).unwrap();
    assert_eq!(old.paths(), ordinary.paths());
    assert_eq!(old.counters(), ordinary.counters());
    let current = observe(revoked.snapshot.clone(), &mut Budget::unlimited()).unwrap();
    assert!(!current.paths()[0].matched());
}

#[test]
fn budgeted_currentness_preserves_legacy_result_and_carried_refusal() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let evidence = fixture
        .runtime
        .observe_authorization(
            allow_plan(snapshot.clone(), fixture.principal, fixture.scope),
            execution,
        )
        .unwrap();
    let mut measured = Budget::unlimited();
    assert_eq!(
        fixture.runtime.compare_authorization_observation_budgeted(
            &evidence,
            &snapshot,
            &mut measured,
            execution
        ),
        Ok(RelationalAuthorizationObservationFreshness::Fresh)
    );
    assert_eq!(
        fixture
            .runtime
            .compare_authorization_observation(&evidence, snapshot.clone(), execution),
        RelationalAuthorizationObservationFreshness::Fresh
    );
    assert!(measured.work > 1 && measured.bytes > 0);
    // A repeat comparison against the same snapshot reuses the verdict.
    let mut repeated = Budget::unlimited();
    assert_eq!(
        fixture.runtime.compare_authorization_observation_budgeted(
            &evidence,
            &snapshot,
            &mut repeated,
            execution
        ),
        Ok(RelationalAuthorizationObservationFreshness::Fresh)
    );
    assert_eq!((repeated.work, repeated.bytes), (1, 0));
    // Evidence that has not compared against this snapshot pays the full
    // comparison and refuses when the budget falls short of it.
    let unremembered = || {
        fixture
            .runtime
            .observe_authorization(
                allow_plan(snapshot.clone(), fixture.principal, fixture.scope),
                execution,
            )
            .unwrap()
    };
    let mut late_work = Budget {
        work_limit: measured.work - 1,
        ..Budget::unlimited()
    };
    assert!(matches!(
        fixture.runtime.compare_authorization_observation_budgeted(
            &unremembered(),
            &snapshot,
            &mut late_work,
            execution,
        ),
        Err(Stop::Admission(Exhausted::Work))
    ));
    assert!(late_work.work > 0);
    let mut late_bytes = Budget {
        byte_limit: measured.bytes - 1,
        ..Budget::unlimited()
    };
    assert!(matches!(
        fixture.runtime.compare_authorization_observation_budgeted(
            &unremembered(),
            &snapshot,
            &mut late_bytes,
            execution,
        ),
        Err(Stop::Admission(Exhausted::Preparation))
    ));
    let revoked = delete_relation_on_branch(
        execution,
        &fixture.runtime,
        fixture.role_scope_relation,
        BranchId("main".to_string()),
    );
    assert_eq!(
        fixture.runtime.compare_authorization_observation_budgeted(
            &evidence,
            &revoked.snapshot,
            &mut Budget::unlimited(),
            execution,
        ),
        Ok(RelationalAuthorizationObservationFreshness::Stale)
    );
    assert_eq!(
        fixture.runtime.compare_authorization_observation(
            &evidence,
            revoked.snapshot.clone(),
            execution
        ),
        RelationalAuthorizationObservationFreshness::Stale
    );
}

#[test]
fn carried_stop_survives_initial_and_late_work_or_preparation_exhaustion() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let observe = |budget: &mut Budget| {
        fixture.runtime.observe_authorization_budgeted(
            allow_plan(snapshot.clone(), fixture.principal, fixture.scope),
            budget,
            execution,
        )
    };
    let mut measured = Budget::unlimited();
    assert!(observe(&mut measured).unwrap().paths()[0].matched());
    assert!(measured.work > 1 && measured.bytes > 0);
    let mut initial = Budget {
        work_limit: 0,
        ..Budget::unlimited()
    };
    assert!(matches!(
        observe(&mut initial),
        Err(Stop::Admission(Exhausted::Work))
    ));
    assert_eq!(initial.work, 0);
    let mut late = Budget {
        work_limit: measured.work - 1,
        ..Budget::unlimited()
    };
    assert!(matches!(
        observe(&mut late),
        Err(Stop::Admission(Exhausted::Work))
    ));
    assert!(late.work > 1);
    let mut bytes = Budget {
        byte_limit: measured.bytes - 1,
        ..Budget::unlimited()
    };
    assert!(matches!(
        observe(&mut bytes),
        Err(Stop::Admission(Exhausted::Preparation))
    ));
    assert!(bytes.bytes < measured.bytes);
    assert_eq!(
        fixture
            .runtime
            .visibility_authority()
            .snapshot()
            .expect("current snapshot fixture is admitted")
            .version_id(),
        snapshot.version_id()
    );
}

#[test]
fn reconstructed_projection_refuses_exact_borrow_without_policy_denial() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    use crate::runtime::RelationalBorrowedRecordReadDenial;
    let fixture = authorization_fixture(execution);
    let snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let reconstructed = fixture
        .runtime
        .read_truth()
        .try_project_historical_version(snapshot.version_id())
        .unwrap();
    let mut called = false;
    let result = reconstructed.read_exact_entity_state(execution, fixture.principal, |_, _| {
        called = true;
    });
    assert_eq!(
        result,
        Err(RelationalBorrowedRecordReadDenial::ExactBasisRequired)
    );
    assert!(!called);
    assert_eq!(
        reconstructed.read_exact_relation_metadata(execution, fixture.role_scope_relation),
        Err(RelationalBorrowedRecordReadDenial::ExactBasisRequired)
    );
}

/// Subject reach charges every read and allocation to the caller's budget:
/// the exact charge reproduces the unbudgeted answer, and one unit less stops
/// with the admission's own refusal instead of returning a partial set.
#[test]
fn budgeted_subject_reach_stops_closed_one_unit_below_its_charge() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = authorization_fixture(execution);
    let snapshot = fixture
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let plan = || {
        RelationalAuthorizationSubjectReachPlan::try_new(
            snapshot.clone(),
            fixture.principal,
            ENTITY_KIND,
            ENTITY_KIND,
            [allow_path()],
            [],
        )
        .unwrap()
    };
    let ordinary = fixture
        .runtime
        .observe_subject_reach(plan(), execution)
        .unwrap();
    assert!(ordinary.contains(fixture.scope));
    let mut unlimited = Budget::unlimited();
    fixture
        .runtime
        .observe_subject_reach_budgeted(plan(), &mut unlimited, execution)
        .unwrap();
    let charged = unlimited.work;
    let limited = |work_limit| Budget {
        work_limit,
        ..Budget::unlimited()
    };
    let exact = fixture
        .runtime
        .observe_subject_reach_budgeted(plan(), &mut limited(charged), execution)
        .unwrap();
    assert_eq!(exact.scopes(), ordinary.scopes());
    let short = fixture.runtime.observe_subject_reach_budgeted(
        plan(),
        &mut limited(charged - 1),
        execution,
    );
    assert!(matches!(short, Err(Stop::Admission(Exhausted::Work))));
}
