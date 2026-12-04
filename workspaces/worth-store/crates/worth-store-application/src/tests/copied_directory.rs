use super::{lifecycle, native_schema, program};
use crate::{
    ApplicationHomeCloseOutcome, ApplicationHomeOpenRefusal, ApplicationHomePhysicalRefusalKind,
    ApplicationHomePhysicalStage,
};
use std::path::Path;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};

#[test]
fn copied_directory_refuses_while_renaming_the_original_preserves_history() {
    let directory = tempfile::tempdir().unwrap();
    let original = directory.path().join("original");
    let copied = directory.path().join("copy");
    let renamed = directory.path().join("renamed");
    std::fs::create_dir(&original).unwrap();
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);

    let home = lifecycle::open(&original, &execution);
    native_schema::commit(home.relational().runtime(), &execution, "before-copy");
    let before = native_schema::artifacts(&execution, home.relational().runtime());
    assert_eq!(before.len(), 1);
    assert!(matches!(
        home.close(&execution),
        ApplicationHomeCloseOutcome::Closed { .. }
    ));
    copy_directory(&original, &copied);

    let refused = crate::recover_home(program::request(&copied), &execution)
        .err()
        .expect("a distinct physical directory must refuse");
    let ApplicationHomeOpenRefusal::Physical(refusal) = refused else {
        panic!("expected the Store refusal, got {refused:?}");
    };
    assert_eq!(
        refusal.kind(),
        ApplicationHomePhysicalRefusalKind::RelocatedStoreRoot
    );
    assert_eq!(
        refusal.stage(),
        ApplicationHomePhysicalStage::RecoveryAdmission
    );
    assert_eq!(refusal.recovery_effects(), Some(0));

    std::fs::rename(&original, &renamed).unwrap();
    let home = lifecycle::open(&renamed, &execution);
    assert_eq!(
        native_schema::artifacts(&execution, home.relational().runtime()),
        before
    );
    native_schema::commit(home.relational().runtime(), &execution, "after-rename");
    let after = native_schema::artifacts(&execution, home.relational().runtime());
    assert_eq!(after.len(), 2);
    assert_eq!(&after[..1], before.as_slice());
    assert!(matches!(
        home.close(&execution),
        ApplicationHomeCloseOutcome::Closed { .. }
    ));
}

fn copy_directory(source: &Path, target: &Path) {
    std::fs::create_dir(target).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let destination = target.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_directory(&entry.path(), &destination);
        } else {
            std::fs::copy(entry.path(), destination).unwrap();
        }
    }
}
