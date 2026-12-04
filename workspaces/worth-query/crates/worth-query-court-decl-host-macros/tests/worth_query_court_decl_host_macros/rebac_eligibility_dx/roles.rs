//! Site administrators grant document roles and revoke any assignment: the
//! relationship edges every policy path reads.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::application_schema::UnitApplicationValueBinding;
use worth_query_decl::facade::WorthQueryAction;
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget,
    WorthQueryOperationBodyDenial,
};

use super::schema::*;

type Denial = WorthQueryOperationBodyDenial;

/// Grants `operator` an active `role` assignment on `document`.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = QmsSchema, context = Qms, namespace = QMS, member,
    input = AssignDocumentRoleInput, operation = AssignDocumentRoleOp,
    binding = AssignDocumentRoleBinding, delivery = DocumentRoleAssigned,
    result = UnitApplicationValueBinding, decision = AssignDecision, program,
    access(
        read_entities: [Site, Operator, Document];
        read_fields: [SiteRow::COL.site_id, OperatorRow::COL.operator_id,
            DocumentRow::COL.document_id];
        writes: [AssignmentRow::COL.assignment_id, AssignmentRow::COL.role,
            AssignmentRow::COL.active];
        creates: [Assignment];
        links: [Holds, Covers];
    )
)]
pub struct AssignDocumentRole {
    #[worth_query(scope = SiteRow::COL.site_id)]
    pub site: String,
    pub assignment: String,
    pub operator: u64,
    pub role: String,
    pub document: String,
}

pub struct AssignDecision {
    operator: WorthQueryInvariantMutationTarget<QmsSchema, Operator>,
    document: WorthQueryInvariantMutationTarget<QmsSchema, Document>,
}

pub struct AssignRoleHandler;
impl OperationHandler<QmsSchema, AssignDocumentRoleBinding> for AssignRoleHandler {
    fn decide(
        &self,
        input: &AssignDocumentRole,
        reader: &mut DecisionReader<'_, '_, '_, QmsSchema, AssignDocumentRoleBinding>,
    ) -> Result<AssignDecision, HandlerFailure<Denial>> {
        (|| {
            let operator = reader.resolve_entity(OperatorRow::COL.operator_id, input.operator)?;
            let document =
                reader.resolve_entity(DocumentRow::COL.document_id, input.document.clone())?;
            Ok::<_, HandlerExecutionDenial>(AssignDecision {
                operator: reader.mutation_target(&operator)?,
                document: reader.mutation_target(&document)?,
            })
        })()
        .map_err(|cause| HandlerFailure::Execution(cause.into()))
    }

    fn build_candidate(
        &self,
        input: &AssignDocumentRole,
        decision: AssignDecision,
        writer: &mut CandidateWriter<'_, QmsSchema, AssignDocumentRoleBinding>,
    ) -> Result<(), HandlerFailure<Denial>> {
        (|| {
            let operator = writer.projected_entity(&decision.operator)?;
            let document = writer.projected_entity(&decision.document)?;
            let key = WorthQueryApplicationEntityKey::new(input.assignment.clone())
                .map_err(HandlerExecutionDenial::new)?;
            let assignment = writer.create_entity(Assignment::reference(), key)?;
            let id = &input.assignment;
            writer.initialize_field(&assignment, AssignmentRow::COL.assignment_id, id.clone())?;
            writer.initialize_field(&assignment, AssignmentRow::COL.role, input.role.clone())?;
            writer.initialize_field(&assignment, AssignmentRow::COL.active, true)?;
            writer.link(
                Holds::reference(),
                format!("holds-{id}"),
                &operator,
                &assignment,
            )?;
            writer.link(
                Covers::reference(),
                format!("covers-{id}"),
                &assignment,
                &document,
            )?;
            Ok::<_, HandlerExecutionDenial>(())
        })()
        .map_err(|cause| HandlerFailure::Execution(cause.into()))
    }
}

/// Deactivates one assignment immediately.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = QmsSchema, context = Qms, namespace = QMS, member,
    input = RevokeAssignmentInput, operation = RevokeAssignmentOp,
    binding = RevokeAssignmentBinding, delivery = AssignmentRevoked,
    result = UnitApplicationValueBinding,
    decision = WorthQueryInvariantMutationTarget<QmsSchema, Assignment>, program,
    access(
        read_entities: [Site, Assignment];
        read_fields: [SiteRow::COL.site_id, AssignmentRow::COL.assignment_id,
            AssignmentRow::COL.active];
        writes: [AssignmentRow::COL.active];
    )
)]
pub struct RevokeAssignment {
    #[worth_query(scope = SiteRow::COL.site_id)]
    pub site: String,
    pub assignment: String,
}

pub struct RevokeAssignmentHandler;
impl OperationHandler<QmsSchema, RevokeAssignmentBinding> for RevokeAssignmentHandler {
    fn decide(
        &self,
        input: &RevokeAssignment,
        reader: &mut DecisionReader<'_, '_, '_, QmsSchema, RevokeAssignmentBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<QmsSchema, Assignment>, HandlerFailure<Denial>>
    {
        (|| {
            let assignment = reader
                .resolve_entity(AssignmentRow::COL.assignment_id, input.assignment.clone())?;
            reader.field(&assignment, AssignmentRow::COL.active)?;
            reader.mutation_target(&assignment)
        })()
        .map_err(|cause| HandlerFailure::Execution(cause.into()))
    }

    fn build_candidate(
        &self,
        _: &RevokeAssignment,
        assignment: WorthQueryInvariantMutationTarget<QmsSchema, Assignment>,
        writer: &mut CandidateWriter<'_, QmsSchema, RevokeAssignmentBinding>,
    ) -> Result<(), HandlerFailure<Denial>> {
        (|| {
            let assignment = writer.projected_entity(&assignment)?;
            writer.write_field(&assignment, AssignmentRow::COL.active, false)?;
            Ok::<_, HandlerExecutionDenial>(())
        })()
        .map_err(|cause| HandlerFailure::Execution(cause.into()))
    }
}

/// Publishes a new document on `site`.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = QmsSchema, context = Qms, namespace = QMS, member,
    input = PublishDocumentInput, operation = PublishDocumentOp,
    binding = PublishDocumentBinding, delivery = DocumentPublished,
    result = UnitApplicationValueBinding,
    decision = WorthQueryInvariantMutationTarget<QmsSchema, Site>, program,
    access(
        read_entities: [Site];
        read_fields: [SiteRow::COL.site_id];
        writes: [DocumentRow::COL.document_id, DocumentRow::COL.approved];
        creates: [Document];
        links: [Publishes];
    )
)]
pub struct PublishDocument {
    #[worth_query(scope = SiteRow::COL.site_id)]
    pub site: String,
    pub document: String,
}

pub struct PublishDocumentHandler;
impl OperationHandler<QmsSchema, PublishDocumentBinding> for PublishDocumentHandler {
    fn decide(
        &self,
        input: &PublishDocument,
        reader: &mut DecisionReader<'_, '_, '_, QmsSchema, PublishDocumentBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<QmsSchema, Site>, HandlerFailure<Denial>> {
        (|| {
            let site = reader.resolve_entity(SiteRow::COL.site_id, input.site.clone())?;
            reader.mutation_target(&site)
        })()
        .map_err(|cause| HandlerFailure::Execution(cause.into()))
    }

    fn build_candidate(
        &self,
        input: &PublishDocument,
        site: WorthQueryInvariantMutationTarget<QmsSchema, Site>,
        writer: &mut CandidateWriter<'_, QmsSchema, PublishDocumentBinding>,
    ) -> Result<(), HandlerFailure<Denial>> {
        (|| {
            let site = writer.projected_entity(&site)?;
            let key = WorthQueryApplicationEntityKey::new(input.document.clone())
                .map_err(HandlerExecutionDenial::new)?;
            let document = writer.create_entity(Document::reference(), key)?;
            let id = input.document.clone();
            writer.initialize_field(&document, DocumentRow::COL.document_id, id.clone())?;
            writer.initialize_field(&document, DocumentRow::COL.approved, false)?;
            writer.link(
                Publishes::reference(),
                format!("publishes-{id}"),
                &site,
                &document,
            )?;
            Ok::<_, HandlerExecutionDenial>(())
        })()
        .map_err(|cause| HandlerFailure::Execution(cause.into()))
    }
}
