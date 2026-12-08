use std::{num::NonZeroUsize, time::Duration};

use serde::Serialize;
use worth_query_decl::facade::{
    application_program::{
        ApplicationFeature, ApplicationFeatureDefinition, ApplicationFeatureInputLeaf,
        ApplicationFeatureSpec,
    },
    application_schema::{
        fragment::{column_member, RecordColumnMember, Registration},
        observed::{ObservedCapacityPolicy, ObservedCoalesce, WorthObservedChannel},
        ApplicationAbilityRef, ApplicationBodyRelationKey, ApplicationOperationDefinition,
        ApplicationSchemaDeclarationBuilder, ApplicationSchemaDeclarationDenial,
    },
    WorthQueryAction,
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationContributionContracts, WorthQueryApplicationContributionSetup,
        WorthQueryFeatureDefinition,
    },
    primary_graph::WorthQueryPrimaryGraphInstallationDenial,
    worth_query_application_program,
};

use super::inbound_notice::{notice_operation, NoticeSent, SendNoticeBinding, SendNoticeHandler};
use super::media::{AssetChanged, ChangeAssetBinding, ChangeAssetHandler};
use super::{observed_document::DocumentObserved, private_document::*, schema::*};

pub struct DocumentFeature;

impl ApplicationFeature<DocumentSchema> for DocumentFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "worth.http.court.feature.v1";
}

worth_query_application_program! {
    pub feature DocumentDefinition<DocumentSchema> for DocumentFeature => DocumentRuntime {
        query(ReadDocumentBinding) { definition: ReadDocumentQuery::definition(); };
        query(ReadRestrictedBinding) { definition: ReadRestrictedQuery::definition(); };
        query(ReadPrivateDocumentBinding) { definition: ReadPrivateDocumentQuery::definition(); };
        action set_document_secret(SetDocumentSecretBinding, SetDocumentSecretDelivery, SetDocumentSecretHandler) {};
        body_action(ChangeBinding, Changed) { operation: change_operation(); };
        action send_notice(SendNoticeBinding, NoticeSent, SendNoticeHandler) {
            operation: notice_operation();
        };
        body_action(PrivateRevisionBinding, PrivateRevisionSet) {
            operation: private_revision_operation();
        };
        body_action(SetGrantBinding, GrantSet) { operation: set_grant_operation(); };
        action change_asset(ChangeAssetBinding, AssetChanged, ChangeAssetHandler) {};
    }
}

#[derive(Clone, Debug, Serialize, WorthQueryAction)]
#[worth_query(
    schema = DocumentSchema, context = Author, namespace = NAMESPACE, member,
    input = PrivateRevisionInput, operation = PrivateRevisionOperation, binding = PrivateRevisionBinding,
    delivery = PrivateRevisionSet, program, body, principal_only, reads(Document),
)]
pub struct SetPrivateRevision {
    #[worth_query(scope = DocumentRow::COL.document)]
    pub document: u64,
    pub value: u64,
}

fn private_revision_operation(
) -> ApplicationOperationDefinition<DocumentSchema, PrivateRevisionOperation, SetPrivateRevision> {
    PrivateRevisionOperation::reference()
        .typed_body()
        .assign_input(
            DocumentRow::COL.private_revision,
            SetPrivateRevision::value_input(),
        )
        .finish_pure_definition()
        .unwrap()
}

#[derive(Clone, Debug, Serialize, WorthQueryAction)]
#[worth_query(
    schema = DocumentSchema, context = Author, namespace = NAMESPACE, member,
    input = SetGrantInput, operation = SetGrantOperation, binding = SetGrantBinding,
    delivery = GrantSet, program, body, principal_only,
    reads(Document, BranchWriter, AllowedWriter), links(AllowedWriter), unlinks(AllowedWriter),
)]
pub struct SetGrant {
    #[worth_query(scope = DocumentRow::COL.document)]
    pub document: u64,
    pub writer: u64,
    pub enabled: bool,
}

fn set_grant_operation(
) -> ApplicationOperationDefinition<DocumentSchema, SetGrantOperation, SetGrant> {
    SetGrantOperation::reference()
        .typed_body()
        .toggle_relation_from_input(
            AllowedWriter::reference(),
            BranchWriterRow::COL.writer_id,
            SetGrant::writer_input(),
            SetGrant::enabled_input(),
            ApplicationBodyRelationKey::new("document-allowed-writer"),
        )
        .finish_pure_definition()
        .unwrap()
}

pub struct DocumentStatus;

impl WorthObservedChannel<DocumentSchema> for DocumentStatus {
    type Key = u64;
    type Value = u64;
    type KeyField = <DocumentRow as RecordColumnMember<{ column_member("document") }>>::Selector;
    type Context = Author;
    type PublishAbility = Read;

    const WIRE_ID: &'static str = "document_status";
    const MAX_ENTRIES: NonZeroUsize = NonZeroUsize::new(2).unwrap();
    const STALE_AFTER: Duration = Duration::from_secs(30);
    const CAPACITY_POLICY: ObservedCapacityPolicy = ObservedCapacityPolicy::RejectNew;
    const COALESCE: ObservedCoalesce = ObservedCoalesce::LatestPerKey;

    fn context() -> Author {
        Author
    }

    fn key_field() -> Self::KeyField {
        DocumentRow::COL.document
    }

    fn publish_ability() -> ApplicationAbilityRef<DocumentSchema, Self::PublishAbility, Document> {
        Read::reference()
    }
}

pub struct ObservedDocuments;

impl ApplicationFeature<DocumentSchema> for ObservedDocuments {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "worth.http.court.observed-documents.v1";
}

impl ApplicationFeatureDefinition<DocumentSchema> for ObservedDocuments {
    type Outputs = <DocumentDefinition as ApplicationFeatureDefinition<DocumentSchema>>::Outputs;

    fn members(
        schema: ApplicationSchemaDeclarationBuilder<DocumentSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<DocumentSchema> {
        DocumentDefinition::declare_members(schema)
    }

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        let mut specs = DocumentDefinition::feature_specs();
        specs.push(ApplicationFeatureSpec::root::<DocumentSchema, Self>().finish());
        specs
    }
}

impl Registration<DocumentSchema> for ObservedDocuments {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<DocumentSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DocumentSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(Self::declare_members(schema))
    }
}

impl WorthQueryFeatureDefinition<DocumentSchema> for ObservedDocuments {
    type Configuration = DocumentRuntime;

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<DocumentSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        DocumentDefinition::contracts(contracts)
    }

    fn configure(
        runtime: DocumentRuntime,
        setup: &mut WorthQueryApplicationContributionSetup<'_, DocumentSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        DocumentDefinition::configure(runtime, setup)?;
        setup.observed_channel::<DocumentStatus>()?;
        setup.observed_channel::<DocumentObserved>()
    }
}
