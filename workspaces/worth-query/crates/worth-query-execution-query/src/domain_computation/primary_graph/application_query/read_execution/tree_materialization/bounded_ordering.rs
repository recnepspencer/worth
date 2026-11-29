//! Query admits ordering influence and translates typed boundaries.
use super::{projection_denial, WorthQueryApplicationReadExecutionDenial as Denial};
use crate::domain_computation::primary_graph::application_query::{
    disclosure::WorthQueryApplicationQueryGovernance, read_execution::native_query,
};
use worth_query_declaration::facade::application_query::{
    ApplicationQueryObservableInfluence, ApplicationQueryOrderingDirection,
};
use worth_query_installation::facade::{
    WorthQueryInstalledGraphOrdering, WorthQueryInstalledGraphReadContract,
};
use worth_relational::facade::runtime::{
    QueryCollectionOrdering, QueryOrderDirection, QueryOrderField,
};

pub(in crate::domain_computation::primary_graph::application_query::read_execution) struct AdmittedOrdering<
    'a,
> {
    terms: Vec<&'a WorthQueryInstalledGraphOrdering>,
    fields: Vec<QueryOrderField>,
}

impl<'a> AdmittedOrdering<'a> {
    pub fn new(
        contract: &'a WorthQueryInstalledGraphReadContract,
        governance: &WorthQueryApplicationQueryGovernance,
        subject: &'a str,
    ) -> Result<Self, Denial> {
        let mut terms = Vec::new();
        let mut fields = Vec::new();
        for term in contract
            .ordering()
            .iter()
            .filter(|term| term.collection_path() == subject)
        {
            governance
                .admit_internal_projection(
                    term.field(),
                    term.field_key(),
                    ApplicationQueryObservableInfluence::Ordering,
                )
                .ok_or_else(|| projection_denial(term.result_path()))?;
            terms.push(term);
            fields.push(QueryOrderField {
                field: native_query::field(
                    term.aspect_key(),
                    term.field_key(),
                    term.scalar_family(),
                    false,
                ),
                direction: match term.direction() {
                    ApplicationQueryOrderingDirection::Ascending => QueryOrderDirection::Ascending,
                    ApplicationQueryOrderingDirection::Descending => {
                        QueryOrderDirection::Descending
                    }
                },
            });
        }
        Ok(Self { terms, fields })
    }

    pub fn terms(&self) -> &[&WorthQueryInstalledGraphOrdering] {
        &self.terms
    }

    pub fn collection_ordering(&self) -> QueryCollectionOrdering<'_> {
        QueryCollectionOrdering {
            fields: &self.fields,
        }
    }
}
