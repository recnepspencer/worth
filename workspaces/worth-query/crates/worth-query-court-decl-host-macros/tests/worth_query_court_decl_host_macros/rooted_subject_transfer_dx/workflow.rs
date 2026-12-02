//! Workflow definition and driver for enrolling, transferring, looking up,
//! and cancelling dossiers across Memory and cold Directory reopen.
use std::path::Path;
use std::sync::Arc;

use worth_query_decl::facade::application_program::*;
use worth_query_host::facade::application_discovery::{
    WorthQueryWorkflowIndexRead, WorthQueryWorkflowInstanceRead,
    WorthQueryWorkflowObservedState as State, WorthQueryWorkflowReadExtent,
};
use worth_query_host::facade::application_entry::*;
use worth_query_host::facade::domain::{
    WorthQueryApplicationWorkflowResourceCeiling, WorthQueryApplicationWorkflowSpecInstallation,
    WorthQueryInstalledApplicationWorkflowSpec,
};
use worth_query_host::facade::runtime::time::ControlledTime;

use super::controls::{
    DefinitionRead, DossierSubject, ProposeBinding, PublishIntent, PublishOp, SiteControl,
    StartCapability, StartIntent, StartOp, SubjectRead,
};
use super::enroll::{CreatedDossier, EnrollDossier, EnrollDossierBinding};
use super::grants::PublishCapability;
use super::program::{self, Caller, TransferHome};
use super::schema::TransferSchema;
use super::signing::{self, SigningOwner};
use super::transfer::TransferDossierSite;
use super::BWI;

pub struct TransferWorkflow;
impl ApplicationWorkflowSpec for TransferWorkflow {
    type Schema = TransferSchema;
    const IDENTITY: ApplicationWorkflowSpecIdentity =
        ApplicationWorkflowSpecIdentity::new("rooted-subject-transfer.dx.workflow.v1");

    fn observation_policy() -> ApplicationWorkflowObservationPolicy {
        ApplicationWorkflowObservationPolicy::governed(
            ApplicationWorkflowReadRule::subject::<Self, SubjectRead>(),
            ApplicationWorkflowReadRule::definition::<Self, DefinitionRead>(),
            None,
            ApplicationWorkflowAuditPolicy::NotApplicable,
        )
    }

    fn actor_policy() -> ApplicationWorkflowActorPolicy {
        ApplicationWorkflowActorPolicy::not_applicable()
    }
}

pub const LINEAGE: &str = "dossier-review";

fn components() -> ApplicationWorkflowComponentLimits {
    ApplicationWorkflowComponentLimits::new(8, 2, 32, 64, 64).unwrap()
}

fn resources() -> WorthQueryApplicationWorkflowResourceCeiling {
    WorthQueryApplicationWorkflowResourceCeiling::new(
        16,
        32,
        2,
        components(),
        32 * 1024,
        16,
        64,
        128 * 1024,
    )
    .expect("workflow ceilings are nonzero")
}

fn vocabulary(
    home: &TransferHome,
) -> WorthQueryInstalledApplicationWorkflowSpec<TransferSchema, TransferWorkflow> {
    WorthQueryApplicationWorkflowSpecInstallation::begin(
        home.runtime().installed_schema(),
        home.runtime().installed_program(),
        resources(),
    )
    .operation::<ProposeBinding>()
    .expect("propose slot installs")
    .birth_operation::<EnrollDossierBinding, CreatedDossier>()
    .expect("birth creator installs")
    .authoring_capability::<PublishCapability, PublishOp, SiteControl>()
    .expect("publish capability installs")
    .instance_start_capability::<StartCapability, StartOp, DossierSubject>()
    .expect("start capability installs")
    .advance_capability::<super::controls::AdvanceCapability, super::controls::AdvanceOp, DossierSubject>()
    .expect("advance capability installs")
    .finish()
    .expect("workflow vocabulary is valid")
}

fn definition() -> ValidatedWorkflowDefinition<TransferWorkflow> {
    use ApplicationWorkflowControlOutcome as Outcome;
    let limits = ApplicationWorkflowDefinitionLimits::new(8, 16, 2, components(), 32 * 1024)
        .expect("definition limits are nonzero");
    let mut graph =
        ApplicationWorkflowDefinitionBuilder::<TransferWorkflow>::new(LINEAGE, limits).unwrap();
    let propose = graph
        .operation_binding::<ProposeBinding>("propose")
        .unwrap();
    let done = graph.terminal("done").unwrap();
    graph
        .start(&propose)
        .control(&propose, Outcome::Completed, &done);
    graph
        .finish()
        .unwrap()
        .validate()
        .expect("definition validates")
}

pub fn open_home(
    clock: Arc<ControlledTime>,
    directory: Option<&Path>,
) -> (TransferHome, SigningOwner) {
    let home = program::open(clock, directory);
    let installed = vocabulary(&home);
    let signing = signing::install(home.runtime().installed_schema());
    let home = home
        .retain_workflow_spec(installed, signing.signing_owner())
        .unwrap_or_else(|refused| panic!("workflow binding: {:?}", refused.denial()));
    (home, signing)
}

pub fn publish(home: &TransferHome, caller: &Caller, key: u64) -> PublishedWorkflowDefinitionRef {
    let runtime = home.primary_graph();
    let installed = home
        .runtime()
        .with_host_advancement(|phase| {
            home.workflow_vocabulary::<TransferWorkflow>()
                .unwrap()
                .workflow_spec_on(&phase, runtime.current_world())
                .unwrap()
        })
        .unwrap();
    let contract = installed.bind_definition(definition()).unwrap();
    let outcome = runtime
        .request(&caller.principal, &caller.scope)
        .mutate(PublishIntent(SiteControl {
            site: BWI.to_owned(),
        }))
        .without_source()
        .idempotency(&key)
        .prepare_workflow_publication(contract, WorkflowDefinitionExpectedPredecessor::Absent)
        .unwrap_or_else(|denial| panic!("publication prepares: {denial:?}"))
        .execute();
    match outcome {
        WorkflowDefinitionPublicationOutcome::Published(done) => done.definition().clone(),
        other => panic!("definition publication: {other:?}"),
    }
}

pub fn enroll(
    home: &TransferHome,
    definition: &PublishedWorkflowDefinitionRef,
    caller: &Caller,
    site: &str,
    dossier: &str,
    key: u64,
) -> PublishedWorkflowInstanceRef {
    home.session(&caller.principal)
        .workflows()
        .enroll_birth::<TransferWorkflow, CreatedDossier, _>(
            definition.clone(),
            EnrollDossier {
                site: site.to_owned(),
                dossier: dossier.to_owned(),
            },
            &key,
        )
        .unwrap_or_else(|denial| panic!("enroll {dossier} at {site}: {denial:?}"))
        .into_parts()
        .0
}

pub fn transfer(home: &TransferHome, caller: &Caller, dossier: &str, target_site: &str, key: u64) {
    home.session(&caller.principal)
        .run_with_key(
            TransferDossierSite {
                dossier: dossier.to_owned(),
                target_site: target_site.to_owned(),
            },
            &key,
        )
        .unwrap_or_else(|denial| panic!("transfer {dossier} -> {target_site}: {denial:?}"));
}

pub fn lookup(
    home: &TransferHome,
    caller: &Caller,
    site: &str,
    dossier: &str,
) -> Result<Vec<(State, Option<PublishedWorkflowInstanceRef>)>, WorthQueryWorkflowObservationDenial>
{
    let read = home
        .primary_graph()
        .request(&caller.principal, &caller.scope);
    let basis = read
        .retain_current_read()
        .expect("current read basis is available");
    let target = ApplicationWorkflowDefinitionReadTarget::<TransferWorkflow>::new(
        ApplicationWorkflowDefinitionIdentity::new(LINEAGE).unwrap(),
    );
    let page = read
        .at(&basis)
        .read_workflow_instances::<TransferWorkflow, SubjectRead>(
            home.workflow_vocabulary::<TransferWorkflow>().unwrap(),
            &target,
            DossierSubject {
                site: site.to_owned(),
                dossier: dossier.to_owned(),
            },
            WorthQueryWorkflowReadExtent::Subject,
            4,
            WorthQueryWorkflowIndexRead::PublishedOnly,
            None,
        )?;
    Ok(page
        .entries()
        .iter()
        .map(|entry| match entry {
            WorthQueryWorkflowInstanceRead::Live {
                instance,
                observation,
            } => (observation.state(), Some(instance.clone())),
            WorthQueryWorkflowInstanceRead::Historical { observation, .. } => {
                (observation.state(), None)
            }
            WorthQueryWorkflowInstanceRead::Missing { .. } => panic!("unexpected missing row"),
        })
        .collect())
}

pub fn cancel(
    home: &TransferHome,
    caller: &Caller,
    site: &str,
    dossier: &str,
    instance: &PublishedWorkflowInstanceRef,
    key: u64,
) -> Result<WorkflowInstanceCancellationOutcome, WorthQueryWorkflowInstancePreparationDenial> {
    home.primary_graph()
        .request(&caller.principal, &caller.scope)
        .mutate(StartIntent(DossierSubject {
            site: site.to_owned(),
            dossier: dossier.to_owned(),
        }))
        .without_source()
        .idempotency(&key)
        .prepare_workflow_instance_cancellation(
            home.workflow_vocabulary::<TransferWorkflow>().unwrap(),
            instance.clone(),
        )
        .map(|prepared| prepared.execute())
}
