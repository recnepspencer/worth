//! What a workflow's definitions are, after a merge.
use super::*;
use worth_query_decl::facade::application_program::{
    ApplicationWorkflowDefinitionIdentity, ApplicationWorkflowDefinitionReadTarget,
};
use worth_relational::facade::identity::EntityId;

impl Lane {
    /// Publish another definition of the same workflow on `branch`.
    fn republish(&self, branch: Branch, key: u64) -> PublishedWorkflowDefinitionRef {
        let (definition, _) = super::super::definition::unsigned();
        let installed = self
            .home
            .runtime()
            .with_host_advancement(|phase| {
                self.home
                    .workflow_vocabulary::<GovernedDocumentWorkflow>()
                    .unwrap()
                    .workflow_spec_on(&phase, branch)
                    .unwrap()
            })
            .unwrap();
        let contract = installed.bind_definition(definition).unwrap();
        let predecessor = self.definition.held_on(branch);
        self.on(branch, |session| {
            let scope = session.fresh_scope();
            let outcome = session
                .request(&scope)
                .on_branch(branch)
                .mutate(authoring_intent())
                .without_source()
                .idempotency(&key)
                .prepare_workflow_publication(
                    contract,
                    WorkflowDefinitionExpectedPredecessor::Published(predecessor),
                )
                .unwrap()
                .execute();
            match outcome {
                WorkflowDefinitionPublicationOutcome::Published(done) => done.definition().clone(),
                other => panic!("the definition publishes: {other:?}"),
            }
        })
    }

    fn current_definition(&self, branch: Branch) -> EntityId {
        use document::workflow::governed_read::MetadataRead;
        let target = ApplicationWorkflowDefinitionReadTarget::<GovernedDocumentWorkflow>::new(
            ApplicationWorkflowDefinitionIdentity::new("reviewed-document").unwrap(),
        );
        self.on(branch, |session| {
            let snapshot = session.pin_snapshot().unwrap();
            let vocabulary = self
                .home
                .workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap();
            snapshot.with_request(|at| {
                let found = at
                    .discover_workflow_definition::<GovernedDocumentWorkflow, MetadataRead>(
                        vocabulary,
                        &target,
                        super::super::observation::input(),
                    )
                    .unwrap();
                match found.definition() {
                    WorthQueryWorkflowDefinitionDiscovery::Current(current) => current.entity_id(),
                    _ => panic!("the workflow has a current definition"),
                }
            })
        })
    }
}

#[test]
fn a_definition_published_on_one_branch_merges() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let published = lane.republish(eco, 5101).entity_id();
        let merged = lane.merged(lane.main(), eco);
        assert_eq!(
            workflow_changes(merged.changes()),
            [("reviewed-document".to_owned(), WorkflowChange::Redefined)]
        );
        let lane = lane.reopened();
        assert_eq!(lane.current_definition(lane.main()), published);
        lane.close();
    });
}

#[test]
fn a_definition_published_on_each_branch_conflicts() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        lane.republish(eco, 5201);
        lane.republish(lane.main(), 5202);
        let conflicts = [(lane.main(), eco), (eco, lane.main())];
        for (into, from) in conflicts {
            let conflict = lane.conflict(into, from);
            assert_eq!(conflict.kind(), ConflictKind::BothModified);
            assert_eq!(
                conflict.subject(),
                &ConflictSubject::Workflow {
                    workflow: "reviewed-document".to_owned(),
                    subject: None,
                }
            );
        }
        lane.close();
    });
}
