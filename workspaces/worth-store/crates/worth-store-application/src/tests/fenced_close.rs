use super::lifecycle::open;
use crate::facade::ApplicationHomeCloseOutcome;
use std::sync::Arc;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_store::physical_runtime::{PhysicalReadProtectionDenial, ShutdownFenceDenial};

#[test]
fn application_home_closes_and_immediately_reopens_with_a_retained_store_handle() {
    let directory = tempfile::tempdir().unwrap();
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let home = open(directory.path(), &execution);
    let identity = home.home_identity();
    let incarnation = home.incarnation();
    let physical = Arc::clone(&home.context.serving);
    super::native_schema::commit(home.relational().runtime(), &execution, "before close");
    let committed = super::native_schema::artifacts(&execution, home.relational().runtime());

    let closed = home.close(&execution);
    match &closed {
        ApplicationHomeCloseOutcome::Closed { .. } => {}
        ApplicationHomeCloseOutcome::CloseRefused { reason, .. } => {
            panic!("the retained physical handle does not prevent clean close: {reason:?}");
        }
    }
    let reopened = open(directory.path(), &execution);
    assert_eq!(reopened.home_identity(), identity);
    assert_eq!(reopened.incarnation(), incarnation.successor().unwrap());
    assert_eq!(
        super::native_schema::artifacts(&execution, reopened.relational().runtime()),
        committed,
    );
    assert!(matches!(
        physical.records(),
        Err(PhysicalReadProtectionDenial::Shutdown(
            ShutdownFenceDenial::AlreadyShutDown
        ))
    ));
    assert!(matches!(
        reopened.close(&execution),
        ApplicationHomeCloseOutcome::Closed { .. }
    ));
    drop((closed, physical));
}
