use super::*;

#[derive(Clone, Copy)]
pub struct ExternalMapping;
impl Entity for ExternalMapping {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "ExternalMapping";
    type Aspects = (ExternalIdentity,);
    type Relations = (MappingTarget,);
}
impl ExternalMapping {
    pub fn reference<Schema: BodySchemaBinding>() -> ApplicationEntityRef<Schema, Self> {
        entity(BodyModel, Self)
    }
}
#[derive(Clone, Copy)]
pub struct Principal;
impl Entity for Principal {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Principal";
    type Aspects = (PrincipalFacts,);
    type Relations = ();
}
impl Principal {
    pub fn reference<Schema: BodySchemaBinding>() -> ApplicationEntityRef<Schema, Self> {
        entity(BodyModel, Self)
    }
}
#[derive(Clone, Copy)]
pub struct Document;
impl Entity for Document {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Document";
    type Aspects = (
        DocumentFacts,
        Option<DocumentDraftFacts>,
        Option<crate::facade::certification::application_graph::operation_body::native_scalars::records::DocumentScheduleFacts>,
    );
    type Relations = (DocumentMembers, DocumentTenant, OwnedRows);
}
impl Document {
    pub fn reference<Schema: BodySchemaBinding>() -> ApplicationEntityRef<Schema, Self> {
        entity(BodyModel, Self)
    }
}
#[derive(Clone, Copy)]
pub struct Audit;
impl Entity for Audit {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Audit";
    type Aspects = (AuditFacts, Option<AuditActorFacts>);
    type Relations = (CurrentSelection, AlternateSelection);
}
impl Audit {
    pub fn reference<Schema: BodySchemaBinding>() -> ApplicationEntityRef<Schema, Self> {
        entity(BodyModel, Self)
    }
}
#[derive(Clone, Copy)]
pub struct Snapshot;
impl Entity for Snapshot {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Snapshot";
    type Aspects = (SnapshotFacts,);
    type Relations = ();
}
impl Snapshot {
    pub fn reference<Schema: BodySchemaBinding>() -> ApplicationEntityRef<Schema, Self> {
        entity(BodyModel, Self)
    }
}
#[derive(Clone, Copy)]
pub struct Tenant;
impl Entity for Tenant {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Tenant";
    type Aspects = (TenantFacts,);
    type Relations = (TenantDocuments,);
}
impl Tenant {
    pub fn reference<Schema: BodySchemaBinding>() -> ApplicationEntityRef<Schema, Self> {
        entity(BodyModel, Self)
    }
}
