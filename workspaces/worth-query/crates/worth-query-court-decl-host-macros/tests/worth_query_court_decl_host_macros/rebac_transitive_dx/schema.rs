//! Schema for end-to-end transitive ReBAC, non-vacuous `throughAll`, `ne_actor`,
//! mid-chain `SubjectReachCache` invalidation, pinned snapshot, and multi-branch
//! isolation courts.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_ability, worth_query_identity, worth_query_identity_namespace,
    worth_query_native_scalar_bindings, worth_query_policy, worth_query_principal_binding,
    worth_query_structured_value_binding, WorthQueryAction, WorthQueryRecord, WorthQueryRelation,
    WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget as Target, WorthQueryOperationBodyDenial,
};

pub const TRANSITIVE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("rebac.transitive.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.rebac.transitive.dx",
    name = "rebac_transitive_dx",
    members(super::program::TransitiveContribution)
)]
pub struct TransitiveSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "rebac_transitive_dx",
    bindings = Codecs,
    members(User, Mapping, Folder, Clearance, Document)
)]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

worth_query_ability!(pub ReadViaFolder scoped_to Document, in TransitiveSchema);
worth_query_ability!(pub ReadStrictSub scoped_to Document, in TransitiveSchema);
worth_query_ability!(pub ReadCleared scoped_to Document, in TransitiveSchema);
worth_query_ability!(pub ReadUnlessBlocked scoped_to Document, in TransitiveSchema);
worth_query_ability!(pub ReadUnlessUncertain scoped_to Document, in TransitiveSchema);
worth_query_policy!(pub BlockedPolicy in TransitiveSchema);
worth_query_policy!(pub UncertainPolicy in TransitiveSchema);
worth_query_ability!(pub AdminGraph scoped_to Folder, in TransitiveSchema);

worth_query_policy!(pub FolderPolicy in TransitiveSchema);
worth_query_policy!(pub StrictSubPolicy in TransitiveSchema);
worth_query_policy!(pub ClearancePolicy in TransitiveSchema);
worth_query_policy!(pub AdminPolicy in TransitiveSchema);

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(UserFacts),
    relations(MemberOf, HoldsClearance),
    reference(TransitiveSchema, Records)
)]
pub struct User;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingUser),
    reference(TransitiveSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(FolderFacts),
    relations(Subfolder, FolderDoc),
    reference(TransitiveSchema, Records)
)]
pub struct Folder;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ClearanceFacts),
    relations(DocRequires),
    reference(TransitiveSchema, Records)
)]
pub struct Clearance;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(DocumentFacts), reference(TransitiveSchema, Records))]
pub struct Document;

#[derive(WorthQueryRelation)]
#[worth_query(to = User, from = Mapping, reference(TransitiveSchema, Records))]
pub struct MappingUser;

#[derive(WorthQueryRelation)]
#[worth_query(to = Folder, from = User, reference(TransitiveSchema, Records))]
pub struct MemberOf;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Folder, from = Folder, reference(TransitiveSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Subfolder;

#[derive(WorthQueryRelation)]
#[worth_query(to = Document, from = Folder, reference(TransitiveSchema, Records))]
pub struct FolderDoc;

#[derive(WorthQueryRelation)]
#[worth_query(to = Clearance, from = User, reference(TransitiveSchema, Records))]
pub struct HoldsClearance;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Document, from = Clearance, reference(TransitiveSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct DocRequires;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = UserFacts, fragment = Records, entity = User, legacy_aliases)]
pub struct UserRow {
    #[worth_query(equality, read_only)]
    pub user_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping, legacy_aliases)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = FolderFacts, fragment = Records, entity = Folder, legacy_aliases)]
pub struct FolderRow {
    #[worth_query(equality, unique, read_only)]
    pub folder_id: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ClearanceFacts, fragment = Records, entity = Clearance, legacy_aliases)]
pub struct ClearanceRow {
    #[worth_query(equality, unique, read_only)]
    pub clearance_id: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = DocumentFacts, fragment = Records, entity = Document, legacy_aliases)]
pub struct DocumentRow {
    #[worth_query(equality, unique, read_only)]
    pub doc_id: String,
    #[worth_query(equality)]
    pub author_id: u64,
    pub note: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(TRANSITIVE, denial)
});

worth_query_principal_binding! {
    pub UserBinding in TransitiveSchema, mapping Mapping => User {
        identity: MappingFacts::external_identity(),
        status: MappingFacts::mapping_status(),
        target: MappingUser,
        principal: UserId = UserFacts::user_id(),
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(TRANSITIVE, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum GraphEdit {
    UnlinkSubfolder { from: String, to: String },
    AddRequirement { clearance: String, doc: String },
    TouchNote { doc: String, note: u64 },
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = TransitiveSchema, context = Desktop, namespace = TRANSITIVE, member,
    input = EditGraphInput, operation = EditGraphOp, binding = EditGraphBinding,
    delivery = GraphEdited, result = UnitApplicationValueBinding,
    decision = EditDecision, program, authorize(AdminGraph),
    access(
        read_entities: [Folder, Clearance, Document];
        read_relations: [Subfolder];
        read_fields: [FolderFacts::folder_id(), ClearanceFacts::clearance_id(),
            DocumentFacts::doc_id(), DocumentFacts::note()];
        writes: [DocumentFacts::note()];
        links: [DocRequires];
        unlinks: [Subfolder];
    )
)]
pub struct EditGraph {
    #[worth_query(scope = FolderId)]
    pub admin_folder: String,
    pub edit: GraphEdit,
}

impl OperationWrites<EditGraphOp> for Note {}

pub enum EditDecision {
    Unlink {
        from: Target<TransitiveSchema, Folder>,
        to: Target<TransitiveSchema, Folder>,
    },
    AddReq {
        clearance: Target<TransitiveSchema, Clearance>,
        doc: Target<TransitiveSchema, Document>,
    },
    Note {
        doc: Target<TransitiveSchema, Document>,
        note: u64,
    },
}

pub struct EditGraphHandler;

fn exec_err(
    cause: impl std::error::Error + Send + Sync + 'static,
) -> HandlerFailure<WorthQueryOperationBodyDenial> {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

impl OperationHandler<TransitiveSchema, EditGraphBinding> for EditGraphHandler {
    fn decide(
        &self,
        input: &EditGraph,
        reader: &mut DecisionReader<'_, '_, '_, TransitiveSchema, EditGraphBinding>,
    ) -> Result<EditDecision, HandlerFailure<WorthQueryOperationBodyDenial>> {
        match &input.edit {
            GraphEdit::UnlinkSubfolder { from, to } => {
                let from_e = reader
                    .resolve_entity(FolderFacts::folder_id(), from.clone())
                    .map_err(exec_err)?;
                reader
                    .relations_from(Subfolder::reference(), &from_e)
                    .map_err(exec_err)?;
                let to_e = reader
                    .resolve_entity(FolderFacts::folder_id(), to.clone())
                    .map_err(exec_err)?;
                Ok(EditDecision::Unlink {
                    from: reader.mutation_target(&from_e).map_err(exec_err)?,
                    to: reader.mutation_target(&to_e).map_err(exec_err)?,
                })
            }
            GraphEdit::AddRequirement { clearance, doc } => {
                let c = reader
                    .resolve_entity(ClearanceFacts::clearance_id(), clearance.clone())
                    .map_err(exec_err)?;
                let d = reader
                    .resolve_entity(DocumentFacts::doc_id(), doc.clone())
                    .map_err(exec_err)?;
                Ok(EditDecision::AddReq {
                    clearance: reader.mutation_target(&c).map_err(exec_err)?,
                    doc: reader.mutation_target(&d).map_err(exec_err)?,
                })
            }
            GraphEdit::TouchNote { doc, note } => {
                let d = reader
                    .resolve_entity(DocumentFacts::doc_id(), doc.clone())
                    .map_err(exec_err)?;
                reader.field(&d, DocumentFacts::note()).map_err(exec_err)?;
                Ok(EditDecision::Note {
                    doc: reader.mutation_target(&d).map_err(exec_err)?,
                    note: *note,
                })
            }
        }
    }

    fn build_candidate(
        &self,
        input: &EditGraph,
        decision: EditDecision,
        writer: &mut CandidateWriter<'_, TransitiveSchema, EditGraphBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        match decision {
            EditDecision::Unlink { from, to } => {
                let f = writer.projected_entity(&from).map_err(exec_err)?;
                let t = writer.projected_entity(&to).map_err(exec_err)?;
                writer
                    .unlink(Subfolder::reference(), &f, &t)
                    .map_err(exec_err)
            }
            EditDecision::AddReq { clearance, doc } => {
                let c = writer.projected_entity(&clearance).map_err(exec_err)?;
                let d = writer.projected_entity(&doc).map_err(exec_err)?;
                let key = match &input.edit {
                    GraphEdit::AddRequirement { clearance, doc } => {
                        format!("req-{clearance}-{doc}")
                    }
                    _ => unreachable!(),
                };
                writer
                    .link(DocRequires::reference(), key, &c, &d)
                    .map_err(exec_err)
            }
            EditDecision::Note { doc, note } => {
                let d = writer.projected_entity(&doc).map_err(exec_err)?;
                writer
                    .write_field(&d, DocumentFacts::note(), note)
                    .map_err(exec_err)
            }
        }
    }
}
