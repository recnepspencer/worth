use std::sync::Arc;

use serde::{Deserialize, Serialize};
use worth_net::facade::{ProjectionLeaseSigner, ProjectionRoute, ProjectionRoutePolicy};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    worth_query_ability, worth_query_identity_namespace, worth_query_policy, WorthQuery,
    WorthQueryAction, WorthQueryRow,
};
use worth_query_host::facade::{
    eligibility::WorthQueryEligibilityQuestion,
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
        WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
    },
};

use super::{program::Documents, schema::*};

const NAMESPACE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth.net.secret.court.v1");

worth_query_ability!(pub ReadSecret scoped_to Document, in DocumentSchema);
worth_query_policy!(pub SecretPolicy in DocumentSchema);

pub struct SecretAccess;
impl Registration<DocumentSchema> for SecretAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DocumentSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DocumentSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let document = Document::reference();
        let writer = ApplicationAuthorizationPathBuilder::from_principal(BranchWriter::reference())
            .where_equal(
                BranchWriterRow::COL.writer_id,
                ApplicationEncodedScalarValue::try_new(1).unwrap(),
            )
            .unwrap()
            .reverse(AllowedWriter::reference())
            .allow(document);
        Ok(builder
            .ability(ReadSecret::reference())
            .policy(SecretPolicy::reference())
            .ability_policy(ReadSecret::reference(), SecretPolicy::reference(), [writer]))
    }
}

#[derive(Clone, Debug, Serialize, WorthQueryRow)]
#[worth_query(schema = DocumentSchema, root = Document, namespace = NAMESPACE, member)]
pub struct PrivateDocumentView {
    #[worth_query(field = DocumentRow::COL.document)]
    pub document: u64,
    #[worth_query(field = DocumentRow::COL.token)]
    pub token: Option<SecretField<String>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQuery)]
#[worth_query(schema = DocumentSchema, context = Author, namespace = NAMESPACE, member,
    result = PrivateDocumentView, ability = Read::reference(), root = Document,
    scope = DocumentRow::COL.document, cardinality = ExactlyOne, limits = 1, live = whole_result)]
pub struct ReadPrivateDocument {
    #[worth_query(scope)]
    pub document: u64,
}

#[derive(Clone, Debug, Serialize, WorthQueryAction)]
#[worth_query(schema = DocumentSchema, context = Author, namespace = NAMESPACE, member, program,
    principal_only, decision = DocumentTarget,
    access(read_fields: [DocumentRow::COL.document, DocumentRow::COL.token]; write_records: [DocumentRow];))]
pub struct SetDocumentSecret {
    #[worth_query(scope = DocumentRow::COL.document)]
    pub document: u64,
    pub token: SecretInput<String>,
}

pub type DocumentTarget = WorthQueryInvariantMutationTarget<DocumentSchema, Document>;
type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

#[derive(Default)]
pub struct SetDocumentSecretHandler;

impl OperationHandler<DocumentSchema, SetDocumentSecretBinding> for SetDocumentSecretHandler {
    fn decide(
        &self,
        input: &SetDocumentSecret,
        reader: &mut DecisionReader<'_, '_, '_, DocumentSchema, SetDocumentSecretBinding>,
    ) -> Result<DocumentTarget, Failure> {
        let target = reader.resolve_entity(DocumentRow::COL.document, input.document)?;
        Ok(reader.write_target(&target)?)
    }

    fn build_candidate(
        &self,
        input: &SetDocumentSecret,
        target: DocumentTarget,
        writer: &mut CandidateWriter<'_, DocumentSchema, SetDocumentSecretBinding>,
    ) -> Result<(), Failure> {
        let target = writer
            .projected_entity(&target)
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .write_secret_field(&target, DocumentRow::WRITABLE_COLS.token, &input.token)
            .map_err(|cause| HandlerExecutionDenial::new(cause).into())
    }
}

pub(crate) fn secret_route(
    mut policy: ProjectionRoutePolicy,
    signer: Arc<ProjectionLeaseSigner>,
) -> ProjectionRoute<Documents, ReadPrivateDocument, ReadDocument, PrivateDocumentView> {
    policy.allow_authorized_secret_reveal = true;
    ProjectionRoute::new(
        ReadDocument { document: 1 },
        policy,
        signer,
        |row: &PrivateDocumentView| row.document.to_string(),
    )
    .with_secret_field(
        |row| {
            WorthQueryEligibilityQuestion::new(
                Author,
                Read::reference(),
                DocumentRow::COL.document,
                row.document,
            )
        },
        DocumentRow::COL.token,
        |row| (row.document, row.token.as_ref()),
    )
}
