//! The cold comparison of operation meanings remembers an exact backing.
use super::*;
use crate::application_operation::ConfirmedOperationMeanings;
use crate::facade::{
    WorthQueryInstalledApplicationOperation, WorthQueryInstalledApplicationSchema,
};
use worth_query_declaration::facade::application_schema::ApplicationSchemaMember;

type Genuine =
    WorthQueryInstalledApplicationOperation<TestSchema, TestOperation<TestSchema>, TestInput>;

fn genuine(schema: &WorthQueryInstalledApplicationSchema<TestSchema>) -> Genuine {
    schema
        .installed_operation(ApplicationOperationRef::from_declaration())
        .unwrap()
}

/// Replays `vectorTrace` of `ConfirmedOperationMeanings.lean`. Each step is
/// (answer, whether the record confirms that backing afterwards):
/// genuine on its own record -> (true, yes), again -> (true, yes);
/// genuine on a record that does not declare it -> (false, no), again ->
/// (false, no);
/// an equivalent backing from a different catalog -> (true, yes) and the first backing
/// loses the slot; the first backing again -> (true, yes).
#[test]
fn confirmed_operation_meanings_reproduce_the_lean_model_vectors() {
    let index = installed_index();
    let first = genuine(
        &index
            .bind_application_schema(TestSchema::declaration().unwrap())
            .unwrap(),
    );
    let equivalent = genuine(
        &installed_index()
            .bind_application_schema(TestSchema::declaration().unwrap())
            .unwrap(),
    );
    assert!(!std::ptr::eq(first.contracts(), equivalent.contracts()));
    let own_declaration = TestSchema::declaration().unwrap();
    let own = (
        own_declaration.erased().members(),
        ConfirmedOperationMeanings::default(),
    );
    let undeclared: (&[ApplicationSchemaMember], _) = (&[], ConfirmedOperationMeanings::default());
    let step =
        |operation: &Genuine,
         (members, confirmed): &(&[ApplicationSchemaMember], ConfirmedOperationMeanings)| {
            let answer = operation.meaning_matches_in(members, confirmed);
            (answer, confirmed.confirms(operation))
        };

    assert_eq!(step(&first, &own), (true, true));
    assert_eq!(step(&first, &own), (true, true));
    assert_eq!(step(&first, &undeclared), (false, false));
    assert_eq!(step(&first, &undeclared), (false, false));
    assert_eq!(step(&equivalent, &own), (true, true));
    assert!(!own.1.confirms(&first));
    assert_eq!(step(&first, &own), (true, true));
    assert!(!own.1.confirms(&equivalent));
}
