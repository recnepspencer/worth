//! Site administrators register an operator record on a branch: the grant
//! subject a newly onboarded global account resolves to.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::application_schema::UnitApplicationValueBinding;
use worth_query_decl::facade::WorthQueryAction;
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget,
    WorthQueryOperationBodyDenial,
};

use super::schema::*;

/// Creates the operator record `operator` on `site`'s branch.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = QmsSchema, context = Qms, namespace = QMS, member,
    input = RegisterOperatorInput, operation = RegisterOperatorOp,
    binding = RegisterOperatorBinding, delivery = OperatorRegistered,
    result = UnitApplicationValueBinding,
    decision = WorthQueryInvariantMutationTarget<QmsSchema, Site>, program,
    access(
        read_entities: [Site];
        read_fields: [SiteRow::COL.site_id];
        writes: [OperatorRow::COL.operator_id];
        creates: [Operator];
    )
)]
pub struct RegisterOperator {
    #[worth_query(scope = SiteRow::COL.site_id)]
    pub site: String,
    pub subject: String,
    pub operator: u64,
}

pub struct RegisterOperatorHandler;
impl OperationHandler<QmsSchema, RegisterOperatorBinding> for RegisterOperatorHandler {
    fn decide(
        &self,
        input: &RegisterOperator,
        reader: &mut DecisionReader<'_, '_, '_, QmsSchema, RegisterOperatorBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<QmsSchema, Site>,
        HandlerFailure<WorthQueryOperationBodyDenial>,
    > {
        (|| {
            let site = reader.resolve_entity(SiteRow::COL.site_id, input.site.clone())?;
            reader.mutation_target(&site)
        })()
        .map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        input: &RegisterOperator,
        _: WorthQueryInvariantMutationTarget<QmsSchema, Site>,
        writer: &mut CandidateWriter<'_, QmsSchema, RegisterOperatorBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        (|| {
            let key = WorthQueryApplicationEntityKey::new(input.subject.clone())
                .map_err(HandlerExecutionDenial::new)?;
            let operator = writer.create_entity(Operator::reference(), key)?;
            writer.initialize_field(&operator, OperatorRow::COL.operator_id, input.operator)?;
            Ok::<_, HandlerExecutionDenial>(())
        })()
        .map_err(HandlerFailure::Execution)
    }
}
