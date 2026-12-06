use std::{path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_program::*,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity_namespace, worth_query_operation, WorthQueryAction, WorthQueryFeature,
    WorthQueryProgram, WorthQueryReading,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::*, application_contribution::*,
        application_installation::ApplicationBuildIdentity, primary_graph::*,
        WorthQueryDirectoryOpenDenial, WorthQueryHomeCloseOptions, WorthQueryHomeConfig,
    },
    Home, InstallableProgram, Session,
};

use super::schema::*;

worth_query_decl::facade::worth_query_principal_issuer!(CourtIssuer);
worth_query_decl::facade::worth_query_authentication_method!(CourtMethod);
worth_query_decl::facade::worth_query_authentication_audience!(CourtAudience);

const NAMESPACE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth.query.court.directory-custody.v1");
pub const ENTRY: u64 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = Schema, context = Context, namespace = NAMESPACE, member,
    input = PutInput, operation = PutOperation, binding = PutBinding,
    delivery = PutCompleted, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Entry>, program, principal_only,
    access(
        read_entities: [Entry];
        read_fields: [EntryRow::COL.id, EntryRow::COL.payload];
        writes_records: [EntryFacts];
    )
)]
pub struct Put {
    #[worth_query(scope = EntryRow::COL.id)]
    pub id: u64,
    pub bytes: Vec<u8>,
}

pub struct PutHandler;
type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

impl OperationHandler<Schema, PutBinding> for PutHandler {
    fn decide(
        &self,
        input: &Put,
        reader: &mut DecisionReader<'_, '_, '_, Schema, PutBinding>,
    ) -> Result<ObservedTarget<Entry>, Failure> {
        let mut view = reader.fragment(Records).map_err(execution)?;
        let entry = view
            .resolve(EntryRow::COL.id.checked().map_err(execution)?, input.id)
            .map_err(execution)?;
        view.read_content(&entry, content_field(EntryRow::COL.payload, Bytes))
            .map_err(execution)?;
        view.target(&entry).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &Put,
        target: ObservedTarget<Entry>,
        writer: &mut CandidateWriter<'_, Schema, PutBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let entry = view.target(&target).map_err(execution)?;
        let payload = view
            .attach_content(
                &entry,
                content_field(EntryRow::COL.payload, Bytes),
                &input.bytes,
            )
            .map_err(execution)?;
        let row = EntryRow {
            id: input.id,
            payload: Some(payload),
        };
        view.write(&entry, EntryFacts, &row, &mut |_, _| Ok(()))
            .map_err(execution)
    }
}

worth_query_operation!(
    pub ReadBytesRead for Schema, input UnitApplicationValueBinding;
    access {
        read_entities: [Entry];
        read_fields: [EntryRow::COL.id, EntryRow::COL.payload];
    }
);

impl ApplicationOperationAuthorization<Schema> for ReadBytesRead {
    type Mode = PrincipalOnly;
}

#[derive(WorthQueryReading)]
#[worth_query(
    schema = Schema, identity = "worth.query.court.directory-custody.read.v1", scope = Entry,
    root = EntryRow::COL.id, context = Context, stopped = String,
    operation = ReadBytesRead
)]
pub struct ReadBytes;

impl WorthQueryReading<Schema> for ReadBytes {
    type Observation = Vec<u8>;
    type Value = Vec<u8>;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, Schema, ReadBytesRead>,
        entry: &WorthQueryInvariantEntityIdentity<Schema, Entry>,
        (): &(),
    ) -> Result<Self::Value, String> {
        reader
            .content(entry, content_field(EntryRow::COL.payload, Bytes))
            .map_err(|cause| cause.to_string())?
            .map(|frame| frame.payload().to_vec())
            .ok_or_else(|| "entry has no payload".to_owned())
    }

    fn compute(
        &self,
        bytes: Self::Observation,
        _: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Self::Value, WorthQueryManagedComputationDenial<String>> {
        Ok(bytes)
    }
}

#[derive(WorthQueryFeature)]
#[worth_query(schema = Schema, identity = "worth.query.court.directory-custody.feature.v1", actions((PutBinding, PutCompleted)))]
pub struct Feature;

pub struct Contracts;

impl Registration<Schema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(Feature::declare_members(schema)
            .declared_operation::<PutOperation>(
                PutOperation::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<PutBinding>()
            .declared_operation::<ReadBytesRead>(
                ReadBytesRead::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_requires_principal(ReadBytesRead::reference()))
    }
}

pub struct Contribution;

impl ApplicationSchemaContribution<Schema> for Contribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new(
            "worth.query.court.directory-custody.contribution.v1",
        );
    type Members = (Records, PrincipalBinding, Contracts);
}

impl WorthQueryApplicationContribution<Schema> for Contribution {
    type Configuration = ();

    fn contracts(
        _: &mut WorthQueryApplicationContributionContracts<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }

    fn configure(
        (): (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<PutBinding, _>(PutHandler)?;
        setup.reading(ReadBytesRead::reference(), ReadBytes)
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = Schema, identity = "worth.query.court.directory-custody.program.v1",
    contributions = (Contribution,), features = Feature, rules = ApplicationRuleLeaf,
)]
pub struct Program;

impl InstallableProgram for Program {
    type Schema = Schema;
}

pub struct Directory {
    pub home: Home<Program>,
}

impl Directory {
    pub fn open(
        path: &Path,
        initialize: bool,
    ) -> Result<Self, WorthQueryDirectoryOpenDenial<Schema, Program>> {
        let clock = WorthQueryAdmissionClock::system();
        let build =
            ApplicationBuildIdentity::parse("d5502c80-2a41-461b-9f22-5a772b61c896").unwrap();
        let config = WorthQueryHomeConfig::new(build, ((),))
            .with_clock(clock.clone())
            .with_initial_state(move |_, graph, installed| {
                assert!(initialize, "an existing Directory must not initialize");
                let binding = installed
                    .principal_binding(PrincipalBinding::reference())
                    .unwrap();
                graph.bind_principal(
                    &binding,
                    WorthQueryApplicationPrincipalKey::new("principal").unwrap(),
                    1_u64,
                    identity(),
                    WorthQueryPrincipalMappingStatus::Enabled,
                )?;
                graph.bind_entity(
                    WorthQueryApplicationEntitySeed::new(
                        Entry::reference(),
                        WorthQueryApplicationEntityKey::new("entry").unwrap(),
                    )
                    .field(EntryRow::COL.id, ENTRY),
                )
            });
        Home::open_directory(path, config).map(|home| Self { home })
    }

    pub fn session(&self) -> Session<'_, Program> {
        let principal = WorthQueryLocalProcessPrincipal::new(
            identity(),
            CourtAudience,
            CourtMethod,
            Duration::from_secs(600),
        )
        .unwrap();
        self.home
            .local_session(principal, self.home.clock())
            .unwrap()
    }

    pub fn close(self) {
        self.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
    }
}

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(CourtIssuer, "principal").unwrap()
}
