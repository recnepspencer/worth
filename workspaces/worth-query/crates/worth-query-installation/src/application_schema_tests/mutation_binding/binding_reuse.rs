//! One installed schema reuses each mutation binding it has already validated;
//! a same-identity impostor type and a rebound schema take the full validation.
//! The court replays `bindingVector` of `specs/lean/warm_scope_and_binding_reuse`:
//! genuine, genuine, principal impostor, handler impostor, rebound genuine.
use super::contract_checks::installed_mutation_index;
use super::*;
use crate::facade::WorthQueryApplicationOperationInstallationDenialKind as DenialKind;

#[test]
fn a_validated_mutation_binding_is_reused_without_masking_an_impostor() {
    let index = installed_mutation_index();
    let schema = index
        .bind_application_schema(MutationSchema::declaration().unwrap())
        .unwrap();
    let first = schema
        .installed_mutation_binding::<MutationBinding>()
        .unwrap();
    let again = schema
        .installed_mutation_binding::<MutationBinding>()
        .unwrap();
    assert!(
        std::ptr::eq(first.principal_binding(), again.principal_binding()),
        "a repeated lookup reuses the validated binding"
    );
    // Same identity and principal types as the genuine binding, other meaning.
    assert_eq!(
        schema
            .installed_mutation_binding::<ChangedPrincipalMutationBinding>()
            .err()
            .unwrap()
            .kind(),
        DenialKind::MutationBindingPrincipalMeaningChanged
    );
    assert_eq!(
        schema
            .installed_mutation_binding::<ChangedHandlerBinding>()
            .err()
            .unwrap()
            .kind(),
        DenialKind::MutationBindingHandlerMeaningChanged
    );
    let rebound = index
        .bind_application_schema(MutationSchema::declaration().unwrap())
        .unwrap();
    let rebound_binding = rebound
        .installed_mutation_binding::<MutationBinding>()
        .unwrap();
    assert!(!std::ptr::eq(
        rebound_binding.principal_binding(),
        first.principal_binding()
    ));
}
