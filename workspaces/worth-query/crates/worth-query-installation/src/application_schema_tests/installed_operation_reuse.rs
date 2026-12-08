//! An installed record retains one plan per declared operation slot.
use super::*;
use crate::facade::{
    WorthQueryApplicationOperationInstallationDenialKind, WorthQueryInstalledApplicationOperation,
    WorthQueryInstalledApplicationSchema,
};

type Genuine =
    WorthQueryInstalledApplicationOperation<TestSchema, TestOperation<TestSchema>, TestInput>;

/// Copies the genuine operation's name and input under another Rust type.
struct SameNameImpostor;

impl ApplicationOperationMarkerIdentity<TestSchema> for SameNameImpostor {
    type InputBinding = TestInputBinding;
    const IDENTIFIER: &'static str = "TestOperation";
}

fn genuine(schema: &WorthQueryInstalledApplicationSchema<TestSchema>) -> Genuine {
    schema
        .installed_operation(ApplicationOperationRef::from_declaration())
        .unwrap()
}

#[test]
fn a_rebound_schema_reuses_the_plan_owned_by_its_record() {
    let index = installed_index();
    let schema = index
        .bind_application_schema(TestSchema::declaration().unwrap())
        .unwrap();
    let first = genuine(&schema);
    let rebound = index
        .bind_application_schema(TestSchema::declaration().unwrap())
        .unwrap();
    assert!(std::ptr::eq(
        genuine(&rebound).contracts(),
        first.contracts()
    ));
}

/// Replays `vectorTrace` of `InstalledOperationReuse.lean`: genuine, genuine,
/// impostor, impostor, genuine -> installed, reused, refused, refused, reused.
#[test]
fn installed_operation_reuse_reproduces_the_lean_model_vectors() {
    let schema = installed_index()
        .bind_application_schema(TestSchema::declaration().unwrap())
        .unwrap();
    let installed = genuine(&schema);
    assert!(std::ptr::eq(
        installed.contracts(),
        genuine(&schema).contracts()
    ));
    for _ in 0..2 {
        let refusal = schema
            .installed_operation(ApplicationOperationRef::<
                TestSchema,
                SameNameImpostor,
                TestInput,
            >::from_declaration())
            .err()
            .expect("a same-name impostor type never reuses the genuine installation");
        assert_eq!(
            refusal.kind(),
            WorthQueryApplicationOperationInstallationDenialKind::OperationMeaningChanged
        );
    }
    assert!(std::ptr::eq(
        installed.contracts(),
        genuine(&schema).contracts()
    ));
}
