use super::private_document::ReadSecret;
use super::program::{DocumentContribution, Documents};
use serde::{Deserialize, Serialize};
use worth_http::facade::{HttpActionRoute, HttpQueryRoute};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    worth_query_ability, worth_query_identity, worth_query_identity_namespace,
    worth_query_native_scalar_bindings, worth_query_policy, worth_query_structured_value_binding,
    WorthQuery, WorthQueryAction, WorthQueryRecord, WorthQueryRelation, WorthQueryRow,
    WorthQuerySchema,
};
use worth_query_host::facade::{
    primary_graph::WorthQueryOperationBodyDenial, worth_query_principal_registry,
};

pub(super) const NAMESPACE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth.http.court.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.http.court",
    name = "documents",
    members(DocumentContribution),
    global_fragments(DirectoryRecords, accounts::RegistryMembers, Access)
)]
pub struct DocumentSchema;

worth_query_native_scalar_bindings!(pub Codecs);

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, truth = Global, bindings = Codecs, members(Writer, Directory))]
pub struct DirectoryRecords;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(WriterFacts),
    reference(DocumentSchema, DirectoryRecords)
)]
pub struct Writer;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(DirectoryFacts),
    reference(DocumentSchema, DirectoryRecords)
)]
pub struct Directory;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = WriterFacts, fragment = DirectoryRecords, entity = Writer)]
pub struct WriterRow {
    #[worth_query(equality, unique, read_only)]
    pub writer_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = DirectoryFacts, fragment = DirectoryRecords, entity = Directory)]
pub struct DirectoryRow {
    #[worth_query(equality, unique, read_only)]
    pub directory_id: String,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(NAMESPACE, denial)
});

worth_query_principal_registry! {
    pub mod accounts for DocumentSchema {
        context: GlobalAuthor {
            idempotency: u64 = worth_query_identity!(NAMESPACE, idempotency),
            denial: BodyDenial,
        },
        principal: Writer => WriterRow::COL.writer_id,
        directory: Directory => DirectoryRow::COL.directory_id,
        onboarding: ManageWriters,
    }
}

pub struct Author;

impl ApplicationBindingContext<DocumentSchema> for Author {
    type PrincipalBinding = Self;
    type Mapping = accounts::PrincipalAccount;
    type Principal = BranchWriter;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = BodyDenial;
    const IDEMPOTENCY_IDENTITY: &'static str = worth_query_identity!(NAMESPACE, idempotency);

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DocumentSchema,
        Self,
        accounts::PrincipalAccount,
        BranchWriter,
        u64,
        U64ApplicationValueBinding,
    > {
        accounts::Registry::reference()
            .branch_subject("WriterGrants", BranchWriterRow::COL.writer_id)
    }
}

impl Registration<DocumentSchema> for Author {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DocumentSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DocumentSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder.principal_binding(Self::principal_binding()))
    }
}

worth_query_ability!(pub ManageWriters scoped_to Directory, in DocumentSchema);
worth_query_policy!(pub WriterPolicy in DocumentSchema);

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, truth = Global, members(WriterAccess))]
pub struct Access;

pub struct WriterAccess;
impl Registration<DocumentSchema> for WriterAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DocumentSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DocumentSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder
            .ability(ManageWriters::reference())
            .policy(WriterPolicy::reference())
            .ability_policy(
                ManageWriters::reference(),
                WriterPolicy::reference(),
                [
                    ApplicationAuthorizationPathBuilder::from_principal(Writer::reference())
                        .forward(accounts::PrincipalDirectory::reference())
                        .allow(Directory::reference()),
                ],
            ))
    }
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, bindings = Codecs, members(Document, BranchWriter))]
pub struct Records;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(BranchWriterFacts), reference(DocumentSchema, Records))]
pub struct BranchWriter;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = BranchWriterFacts, fragment = Records, entity = BranchWriter)]
pub struct BranchWriterRow {
    #[worth_query(equality, unique, read_only)]
    pub writer_id: u64,
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(DocumentFacts),
    relations(AllowedWriter),
    reference(DocumentSchema, Records)
)]
pub struct Document;

#[derive(WorthQueryRelation)]
#[worth_query(from = Document, to = BranchWriter, reference(DocumentSchema, Records))]
pub struct AllowedWriter;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = DocumentFacts, fragment = Records, entity = Document)]
pub struct DocumentRow {
    #[worth_query(equality, unique, read_only)]
    pub document: u64,
    pub revision: u64,
    pub private_revision: u64,
    #[worth_query(secret, kms_scope = "documents.token", read_secret_ability = ReadSecret)]
    pub token: Option<SecretField<String>>,
    #[worth_query(optional_record)]
    pub asset: Option<worth_query_decl::facade::blobs::BlobField>,
}

worth_query_ability!(pub Read scoped_to Document, in DocumentSchema);
worth_query_policy!(pub DocumentPolicy in DocumentSchema);

pub struct RestrictedAccess;
impl Registration<DocumentSchema> for RestrictedAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DocumentSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DocumentSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder
            .ability(Read::reference())
            .policy(DocumentPolicy::reference())
            .ability_policy(
                Read::reference(),
                DocumentPolicy::reference(),
                [
                    ApplicationAuthorizationPathBuilder::from_principal(BranchWriter::reference())
                        .reverse(AllowedWriter::reference())
                        .allow(Document::reference()),
                ],
            ))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = DocumentSchema, context = Author, namespace = NAMESPACE, member,
    input = ChangeInput, operation = ChangeOperation, binding = ChangeBinding,
    delivery = Changed, program, body, principal_only, reads(Document),
)]
pub struct ChangeDocument {
    #[worth_query(scope = DocumentRow::COL.document)]
    pub document: u64,
    pub revision: u64,
}
impl HttpActionRoute<ChangeDocument> for Documents {}

pub fn change_operation(
) -> ApplicationOperationDefinition<DocumentSchema, ChangeOperation, ChangeDocument> {
    ChangeOperation::reference()
        .typed_body()
        .assign_input(DocumentRow::COL.revision, ChangeDocument::revision_input())
        .finish_pure_definition()
        .unwrap()
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, WorthQueryRow)]
#[worth_query(schema = DocumentSchema, root = Document, namespace = NAMESPACE, member)]
pub struct DocumentView {
    #[worth_query(field = DocumentRow::COL.revision)]
    pub revision: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQuery)]
#[worth_query(schema = DocumentSchema, context = Author, namespace = NAMESPACE, member,
    result = DocumentView, public = true, root = Document,
    scope = DocumentRow::COL.document, cardinality = ExactlyOne, limits = 1, live = whole_result)]
pub struct ReadDocument {
    #[worth_query(scope)]
    pub document: u64,
}
impl HttpQueryRoute<ReadDocument> for Documents {}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQuery)]
#[worth_query(schema = DocumentSchema, context = Author, namespace = NAMESPACE, member,
    result = DocumentView, root = Document,
    scope = DocumentRow::COL.document, cardinality = ExactlyOne, limits = 1, live = whole_result,
    ability = Read::reference())]
pub struct ReadRestricted {
    #[worth_query(scope)]
    pub document: u64,
}
impl HttpQueryRoute<ReadRestricted> for Documents {}
