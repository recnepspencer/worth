use super::super::{
    add, program, ProviderState, SpatialProgram, Studio3D, WorthQueryAdmissionClock,
};
use super::*;
use std::sync::Arc;
use worth_query_host::{
    facade::{
        primary_graph::{
            CustomInvariantFailurePhase, InvariantViolationFields, WorthQueryApplicationUncommitted,
        },
        WorthQueryDirectoryOpenDenial, WorthQuerySessionRunDenial,
    },
    Home,
};
use worth_relational::facade::runtime::CustomInvariantFailureCause;

#[test]
fn another_rules_managed_index_is_outside_declared_access() {
    assert_refused(
        Read::UndeclaredIndex,
        CustomInvariantFailurePhase::Preparation,
        WorthQueryInvariantAccessDenialKind::OutsideDeclaredAccess,
    );
}

#[test]
fn indexed_source_kind_must_be_declared_readable() {
    let _probe = probe_case(Read::UndeclaredSourceKind);
    let clock = WorthQueryAdmissionClock::system();
    let config = program::configured(seeds(10), &Arc::<ProviderState>::default(), &clock);
    let Err(denial) = Home::<SpatialProgram>::open_memory(config) else {
        panic!("a managed Source with an undeclared row kind installed");
    };
    assert!(
        matches!(
            denial,
            WorthQueryDirectoryOpenDenial::SchemaDeclaration(
                ApplicationSchemaDeclarationDenial::UnsupportedInvariantSource { ref invariant, ref index }
            ) if invariant == IndexedScope::IDENTIFIER && index == EdgeBounds::NAME
        ),
        "{denial:?}"
    );
}

#[test]
fn evaluation_refuses_a_matching_row_outside_its_prepared_scope() {
    assert_refused(
        Read::Unprepared,
        CustomInvariantFailurePhase::Execution,
        WorthQueryInvariantAccessDenialKind::OutsidePreparedScope,
    );
}

fn assert_refused(
    read: Read,
    expected_phase: CustomInvariantFailurePhase,
    expected_kind: WorthQueryInvariantAccessDenialKind,
) {
    let studio = Studio3D::new(seeds(10));
    let session = studio.session();
    let _probe = probe_case(read);
    if matches!(read, Read::UndeclaredIndex) {
        PROBE.with_borrow_mut(|probe| probe.read = Some(Read::StoreIndex));
        session.run(add(3, [-20.0; 3], [-19.0; 3], None)).unwrap();
        PROBE.with_borrow_mut(|probe| probe.read = Some(read));
    }
    let revision = || {
        session
            .branches()
            .observe(session.branch())
            .unwrap()
            .revision()
    };
    let before = revision();
    let result = session.run(add(2, [-10.0; 3], [-9.0; 3], None));
    let Err(WorthQuerySessionRunDenial::Uncommitted(uncommitted)) = result else {
        panic!("expected a commit denial: {result:?}");
    };
    let WorthQueryApplicationUncommitted::Denied(denial) = *uncommitted else {
        panic!("expected a commit denial: {uncommitted:?}");
    };
    assert!(
        matches!(
            denial.custom_invariant_denial(),
            Some(InvariantViolationFields::CustomInvariantFailure { cause: Some(cause), phase, .. })
                if *phase == expected_phase
                    && matches!(cause.as_ref(), CustomInvariantFailureCause::Access(access) if access.kind() == expected_kind)
        ),
        "{denial:?}"
    );
    assert_eq!(before, revision());
}
