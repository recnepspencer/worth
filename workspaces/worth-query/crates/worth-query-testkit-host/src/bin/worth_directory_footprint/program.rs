use super::{mutations::*, schema::*, search::*};
use std::{num::NonZeroU64, path::Path, time::Duration};
use worth_query_decl::facade::{
    application_schema::{
        fragment::{entity, Registration},
        *,
    },
    authentication::*,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
        branches::BranchAuthorization, domain::WorthQueryInstalledApplicationSchema,
        eligibility::WorthQueryEligibilityQuestion, primary_graph::*,
        worth_query_application_program, WorthQueryApplicationHomeCheckpointLimits,
        WorthQueryHomeConfig, DEFAULT_HOST_EXECUTION_WORK_CEILING,
    },
    Home, InstallableProgram,
};

worth_query_decl::facade::worth_query_authentication_method!(DocumentMethod);
worth_query_decl::facade::worth_query_authentication_audience!(DocumentAudience);
worth_query_decl::facade::worth_query_principal_issuer!(DocumentIssuer);

pub struct DocumentOwnerAuthorization;
impl OperationRequiresAbility<IngestDocumentsOp> for DocumentOwnerAuthorization {}
impl OperationRequiresAbility<EditDocumentsOp> for DocumentOwnerAuthorization {}

impl Registration<DocumentSchema> for DocumentOwnerAuthorization {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<DocumentSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DocumentSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let owner: ApplicationEntityRef<DocumentSchema, Owner> = entity(Records, Owner);
        let path = ApplicationAuthorizationPathBuilder::from_principal(owner);
        let policy = ApplicationPolicyRef::<DocumentSchema, Self>::from_schema_identifier(
            "FixtureOwnerPolicy",
        );
        let ability = owner_ability();
        Ok(schema
            .policy(policy)
            .ability(ability)
            .ability_policy(ability, policy, [path.allow(owner)])
            .operation_requires_ability(IngestDocumentsOp::reference(), ability)
            .operation_requires_ability(EditDocumentsOp::reference(), ability))
    }
}

fn owner_ability() -> ApplicationAbilityRef<DocumentSchema, DocumentOwnerAuthorization, Owner> {
    ApplicationAbilityRef::from_schema_identifiers("RunFixtureOperations", "Owner")
}

worth_query_application_program! {
    pub program DocumentProgram for DocumentSchema {
        identity: "directory-footprint.program.v1",
        contribution: DocumentContribution {
            identity: "directory-footprint.contribution.v1",
            members: [Records, OwnerBinding, DocumentOwnerAuthorization],
        },
        feature: DocumentFeature => DocumentDefinition / DocumentRuntime {
            identity: "directory-footprint.feature.v1",
            managed_index(Trigrams) { provider: TrigramProvider::new(BodyTrigrams); };
            managed_index(Terms) { provider: TermProvider::new(BodyTerms); };
            query(ReadCollectionBinding) { definition: ReadCollectionQuery::definition(); };
            query(FindTrigramBinding) { definition: FindTrigramQuery::definition(); };
            query(FindTermBinding) { definition: FindTermQuery::definition(); };
            action ingest(IngestDocumentsBinding, IngestDocumentsDelivery, DocumentWriter) {};
            action edit(EditDocumentsBinding, EditDocumentsDelivery, DocumentWriter) {};
        }
    }
}

impl InstallableProgram for DocumentProgram {
    type Schema = DocumentSchema;

    fn branch_authorization() -> Option<BranchAuthorization<DocumentSchema>> {
        let owner =
            || WorthQueryEligibilityQuestion::new(Author, owner_ability(), OwnerRow::COL.id, 1_u64);
        Some(
            BranchAuthorization::reading(owner())
                .creating(owner())
                .merging(owner())
                .deleting(owner()),
        )
    }
}

fn owner_identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(DocumentIssuer, "owner").unwrap()
}

pub(super) fn local_owner() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        owner_identity(),
        DocumentAudience,
        DocumentMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}

pub(super) fn open(
    path: &Path,
    clock: &WorthQueryAdmissionClock,
    close_checkpoint_only: bool,
) -> Home<DocumentProgram> {
    let runtime = DocumentRuntime::builder()
        .ingest(DocumentWriter)
        .edit(DocumentWriter)
        .build()
        .expect("install the document workload");
    let build = ApplicationBuildIdentity::parse("d708db94-f322-4f45-877a-cb657bbeafa9").unwrap();
    let config = WorthQueryHomeConfig::new(build, (runtime,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    let config = if close_checkpoint_only {
        let trigger = NonZeroU64::new(512 << 20).unwrap();
        let limits = WorthQueryApplicationHomeCheckpointLimits::new(NonZeroU64::MAX, trigger)
            .with_wal_bytes(trigger);
        config.with_checkpoint_limits(limits.with_maintenance_allowance(
            NonZeroU64::new(DEFAULT_HOST_EXECUTION_WORK_CEILING).unwrap(),
            limits.maintenance_memory_bytes(),
        ))
    } else {
        config
    };
    Home::open_directory(path, config).unwrap_or_else(|denial| {
        let mut chain = format!("{denial:?}");
        let mut source = std::error::Error::source(&denial);
        while let Some(cause) = source {
            chain.push_str(&format!(" <- {cause:?}"));
            source = cause.source();
        }
        panic!("document Home opens: {chain}")
    })
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<DocumentSchema>,
    installed: &WorthQueryInstalledApplicationSchema<DocumentSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed
            .principal_binding(OwnerBinding::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
        1_u64,
        owner_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Collection::reference(),
            WorthQueryApplicationEntityKey::new(COLLECTION).unwrap(),
        )
        .field(CollectionRow::COL.name, COLLECTION.to_owned()),
    )
}
