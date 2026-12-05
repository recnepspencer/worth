//! Runtime qualification of an applied query source onto an `OutputSourceAddress`.

use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;

use super::{
    QualifiedOutputSource, WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
    WorthQueryProducerOutputFamily,
};
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding;
use crate::domain_computation::primary_graph::application_contribution::producer::source_qualification::OutputSourceAddress;
use crate::domain_computation::primary_graph::output_family_identity::OutputFamilyIdentity;

pub fn qualify<Schema, Family>(
    source: &crate::domain_computation::primary_graph::WorthQueryObservedSource<
        <Family::Source as worth_query_declaration::facade::application_query::ApplicationQueryBinding<Schema>>::Query,
    >,
    entry: &super::registry::InstalledProducerProvider<Schema>,
    selected: &super::WorthQuerySelectedApplicationProducer,
    read_closure: std::sync::Arc<
        crate::domain_computation::primary_graph::application_query::SourceQueryReadClosure,
    >,
) -> Result<QualifiedOutputSource, WorthQueryOutputDemandDenial>
where
    Schema: ApplicationSchema,
    Family: WorthQueryProducerOutputFamily<Schema>,
{
    if !read_closure.admits_source(source)
        || !source.has_complete_output_dependencies()
        || entry.declaration.output_family_type
            != crate::equality_type_id::EqualityTypeId::of::<Family>()
        || entry.declaration.source_type
            != crate::equality_type_id::EqualityTypeId::of::<Family::Source>()
    {
        return Err(WorthQueryOutputDemandDenial::new(
            WorthQueryOutputDemandDenialKind::IncompleteDependencyCoverage,
            Family::IDENTITY,
        ));
    }
    let crate::domain_computation::primary_graph::application_query::WorthQueryApplicationBasisSelectionIdentity::Product(observation) = &source.selection()
    else {
        return Err(WorthQueryOutputDemandDenial::new(
            WorthQueryOutputDemandDenialKind::ForeignSource,
            Family::IDENTITY,
        ));
    };
    Ok(QualifiedOutputSource::from_parts(
        OutputSourceAddress::from_parts(
            source.runtime_authority(),
            source.schema_binding().clone(),
            observation.lifecycle_incarnation(),
            WorthQueryOperationScopeEntityBinding::from_entity(source.source_root()),
            OutputFamilyIdentity::declared(Family::IDENTITY),
            source.partition_identity(),
        ),
        source.idempotency_identity(),
        observation.reference_generation().get(),
        selected.applicability.lifecycle(),
        read_closure
            as std::sync::Arc<
                dyn worth_query_execution_lineage::facade::ports::SourceReadClosurePort,
            >,
    ))
}

mod coordination;
