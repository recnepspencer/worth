//! Admission of fresh bindings before their clone, sort and canonical preparation.
use super::*;
use crate::application_query::parameter_canonical_basis::{
    prepare_parameter_basis_admitted, ParameterBasisPreparationStop,
};

#[derive(Debug)]
pub enum WorthQueryParameterPreparationStop<Stop> {
    Admission(Stop),
    Preparation {
        cause: Stop,
        quote: worth_foundational::facade::CanonicalBasisPreparationQuote,
    },
    Parameters(WorthQueryApplicationQueryParameterDenial),
    AccountingOverflow,
}

pub fn admit_application_query_parameters_admitted<
    Schema,
    Query,
    Parameters,
    QueryResult,
    Scope,
    Stop,
>(
    query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
    parameters: ApplicationQueryParameterSet<Query>,
    mut admit: impl FnMut(usize, usize) -> Result<(), Stop>,
) -> Result<WorthQueryAdmittedApplicationQueryParameters, WorthQueryParameterPreparationStop<Stop>>
{
    use WorthQueryParameterPreparationStop::{AccountingOverflow, Admission, Parameters};
    admit(2, 0).map_err(Admission)?;
    let values = parameters.bindings();
    let slots = values
        .len()
        .checked_mul(std::mem::size_of::<(Cow<'static, str>, AspectValue)>())
        .ok_or(AccountingOverflow)?;
    admit(values.len(), slots).map_err(Admission)?;
    for binding in values {
        let name = binding.name();
        let value = binding.value();
        admit(2, 0).map_err(Admission)?;
        let work = name
            .len()
            .checked_add(value.semantic_byte_width())
            .ok_or(AccountingOverflow)?;
        admit(work, value.owned_allocation_capacity_bytes()).map_err(Admission)?;
    }
    // Unstable sort needs no scratch; a unique, validated parameter name has
    // exactly the same ordinary ordering. Charge a conservative quadratic
    // comparison bound, including variable names, before sorting.
    admit(query.parameters().len(), 0).map_err(Admission)?;
    let width = values
        .iter()
        .map(|binding| binding.name().len())
        .chain(
            query
                .parameters()
                .iter()
                .map(|parameter| parameter.name().len()),
        )
        .chain(std::iter::once(query.name().len()))
        .max()
        .unwrap_or(0);
    let comparisons = values
        .len()
        .checked_mul(values.len())
        .and_then(|n| n.checked_add(1))
        .and_then(|n| n.checked_mul(width.checked_add(1)?))
        .ok_or(AccountingOverflow)?;
    let lookup = query
        .parameters()
        .len()
        .checked_mul(values.len().checked_add(1).ok_or(AccountingOverflow)?)
        .and_then(|n| n.checked_mul(width.checked_add(1)?))
        .ok_or(AccountingOverflow)?;
    admit(
        comparisons
            .checked_add(lookup)
            .and_then(|work| work.checked_add(width.checked_mul(2)?))
            .ok_or(AccountingOverflow)?,
        width.checked_mul(2).ok_or(AccountingOverflow)?,
    )
    .map_err(Admission)?;
    let mut bindings: Vec<_> = values
        .iter()
        .map(|binding| (Cow::Borrowed(binding.name()), binding.value().clone()))
        .collect();
    bindings.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
    validate_parameter_layout(query, &bindings).map_err(Parameters)?;
    let canonical = prepare_parameter_basis_admitted(
        &bindings,
        query.canonical_work_policy().parameters(),
        &mut admit,
    )
    .map_err(|stop| match stop {
        ParameterBasisPreparationStop::Admission(stop) => Admission(stop),
        ParameterBasisPreparationStop::Preparation { cause, quote } => {
            WorthQueryParameterPreparationStop::Preparation { cause, quote }
        }
        ParameterBasisPreparationStop::Derivation(stop) => {
            Parameters(canonical_work_denial(query.name(), stop))
        }
        ParameterBasisPreparationStop::AccountingOverflow => AccountingOverflow,
        ParameterBasisPreparationStop::UnsupportedSortImplementation(cause) => {
            Parameters(WorthQueryApplicationQueryParameterDenial::new(
                WorthQueryApplicationQueryParameterDenialKind::UnsupportedSortImplementation(cause),
                query.name(),
            ))
        }
    })?;
    Ok(WorthQueryAdmittedApplicationQueryParameters {
        canonical,
        bindings,
        budget: query.canonical_work_policy().parameters(),
    })
}

crate::query_denial_report!(impl [Stop: std::error::Error + Send + Sync + 'static] WorthQueryParameterPreparationStop<Stop>, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::Admission(..) => description!(
            "query.admission.parameter_preparation.admission",
            InvalidInput,
            "Parameter preparation: admission.",
        ),
        Self::Preparation { .. } => description!(
            "query.admission.parameter_preparation.preparation",
            InvalidInput,
            "Parameter preparation: preparation.",
        ),
        Self::Parameters(cause) => description!(
            "query.admission.parameter_preparation.parameters",
            from cause,
            "Parameter preparation: parameters.",
        ),
        Self::AccountingOverflow => description!(
            "query.admission.parameter_preparation.accounting_overflow",
            Exhausted,
            "Parameter preparation: accounting overflow.",
        ),
    }
});

impl<Stop: std::error::Error + Send + Sync + 'static> std::error::Error
    for WorthQueryParameterPreparationStop<Stop>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Admission(cause) => Some(cause),
            Self::Preparation { cause, .. } => Some(cause),
            Self::Parameters(cause) => Some(cause),
            Self::AccountingOverflow => None,
        }
    }
}
