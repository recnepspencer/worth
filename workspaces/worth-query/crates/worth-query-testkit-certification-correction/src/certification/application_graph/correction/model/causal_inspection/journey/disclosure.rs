//! The borrowed type must name the performed source's original disclosure.
use super::*;
use worth_query_host::facade::declaration::{
    application_operation::{
        ApplicationSourceDisclosureBinding, ApplicationSourceDisclosureParameterDenial,
    },
    application_query::ApplicationQueryParameterSet,
};

struct UnrelatedDisclosure;

impl ApplicationSourceDisclosureBinding<NumericSchema> for UnrelatedDisclosure {
    const IDENTITY: &'static str = "numeric-correction.unrelated-disclosure.v1";
    type Source = super::super::super::edit::EditBinding;
    type Disclosure = query::Binding;

    fn disclosure_parameters(
        original: &Edit,
    ) -> Result<
        ApplicationQueryParameterSet<query::Query>,
        ApplicationSourceDisclosureParameterDenial,
    > {
        super::super::SourceDisclosure::disclosure_parameters(original)
    }
}

pub(super) fn requires_original_association(
    application: &host::OutputHost,
    principal: &WorthQueryAuthenticatedExternalPrincipal<NumericSchema>,
    scope: &WorthQueryRequestScope,
    before: &WorthQueryApplicationQueryObservation,
    after: &WorthQueryApplicationQueryObservation,
    receipt: &WorthQueryApplicationCommitReceipt,
) {
    let request = application.runtime().request(principal, scope);
    let denial = request
        .inspect::<query::Binding>(after)
        .why_changed(before)
        .caused_by(receipt, &UnrelatedDisclosure)
        .reference_only()
        .execute_governed(
            access(application, principal, scope),
            access(application, principal, scope),
        )
        .err()
        .expect("fresh admission cannot substitute a different source disclosure");
    assert_eq!(
        denial.producer_connection_refusal(),
        Some(WorthQueryProducerConnectionDenial::SourceDisclosureMismatch)
    );
}
