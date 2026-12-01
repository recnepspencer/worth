//! What a document's workflow is run through.
use super::*;
use document::retention_entry::{ReviewedSetRetentionIntent, SetRetentionIntent};
use document::schema::SetRetentionInput;
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;

impl Lane {
    pub(super) fn enroll(&self, branch: Branch, key: u64) -> Enrolled {
        let definition = self.definition.held_on(branch);
        let (instance, original) = self.on(branch, |session| {
            session_requests::start(&self.home, session, definition, key)
        });
        Enrolled { instance, original }
    }

    pub(super) fn propose(&self, enrolled: &Enrolled, key: u64) -> PublishedWorkflowProposalRef {
        let instance = enrolled.instance.clone();
        self.on(instance.branch(), |session| {
            session_requests::propose(&self.home, session, instance, &self.target, key)
        })
    }

    /// Settle and accept the assessment the instance waits for.
    pub(super) fn assess(&self, enrolled: &Enrolled, key: u64) {
        let instance = || enrolled.instance.clone();
        let evidence = assessment::settle(&self.home, instance(), key);
        let accepted = assessment::accept(&self.home, instance(), &evidence, key + 1);
        assert!(
            matches!(accepted, WorkflowProgressOutcome::Completed(_)),
            "{accepted:?}"
        );
    }

    pub(super) fn advance(&self, enrolled: &Enrolled, key: u64) -> WorkflowProgressOutcome {
        let instance = enrolled.instance.clone();
        self.on(instance.branch(), |session| {
            session_requests::advance(&self.home, session, instance, key)
        })
    }

    /// Run a step that waits for nothing. Its outcome holds the Home open, so it is
    /// not kept.
    pub(super) fn completes(&self, enrolled: &Enrolled, key: u64) {
        let ran = self.advance(enrolled, key);
        assert!(
            matches!(ran, WorkflowProgressOutcome::Completed(_)),
            "{ran:?}"
        );
    }

    /// Run an enrolled document as far as its approval, which the reviewer gives.
    pub(super) fn approve(&self, enrolled: &Enrolled, key: u64) {
        let decided = self.decide(enrolled, WorkflowApprovalDecision::Approve, key);
        assert!(
            matches!(decided, WorkflowProgressOutcome::Completed(_)),
            "{decided:?}"
        );
    }

    /// Run an enrolled document as far as its approval, and decide it.
    pub(super) fn decide(
        &self,
        enrolled: &Enrolled,
        decision: WorkflowApprovalDecision,
        key: u64,
    ) -> WorkflowProgressOutcome {
        let proposal = self.propose(enrolled, key);
        self.assess(enrolled, key + 10);
        self.assess(enrolled, key + 20);
        self.completes(enrolled, key + 30);
        let required = match self.advance(enrolled, key + 31) {
            WorkflowProgressOutcome::AwaitingApproval(required) => required,
            other => panic!("the workflow waits for its approval: {other:?}"),
        };
        let (_, reviewer) = principals(&self.home);
        session_requests::decide(
            &self.home,
            (&self.home.session(&reviewer), &self.authentication),
            enrolled.instance.clone(),
            (&required, &proposal),
            decision,
            key + 32,
        )
    }

    /// Whether the approval an operation waits for authorizes it. The operation
    /// was proposed, with its input, under `proposed`.
    pub(super) fn authorizes(&self, enrolled: &Enrolled, key: u64, proposed: u64) -> bool {
        let required = self.awaited_operation(enrolled, key);
        let runtime = self.home.primary_graph();
        let scope = request_scope();
        let principal = authenticate_operator(runtime.installed_schema(), &scope);
        runtime
            .request(&principal, &scope)
            .on_branch(enrolled.instance.branch())
            .mutate(approved_retention())
            .without_source()
            .idempotency(&(proposed + 1))
            .for_workflow_operation(
                self.home
                    .workflow_vocabulary::<GovernedDocumentWorkflow>()
                    .unwrap(),
                &required,
            )
            .is_ok()
    }

    /// Run the approved operation. Whether it committed, or its approval was found
    /// to authorize it no more.
    pub(super) fn performs(&self, enrolled: &Enrolled, key: u64, proposed: u64) -> bool {
        let required = self.awaited_operation(enrolled, key);
        let runtime = self.home.primary_graph();
        let scope = request_scope();
        let principal = authenticate_operator(runtime.installed_schema(), &scope);
        let outcome = runtime
            .request(&principal, &scope)
            .on_branch(enrolled.instance.branch())
            .mutate(approved_retention())
            .without_source()
            .idempotency(&(proposed + 1))
            .for_workflow_operation(
                self.home
                    .workflow_vocabulary::<GovernedDocumentWorkflow>()
                    .unwrap(),
                &required,
            )
            .unwrap()
            .advanced()
            .execute_in_program(
                self.home.runtime(),
                ExecutionAllocationPolicy::SystemAllocation,
            );
        match outcome {
            Ok(WorthQueryApplicationMutationOutcome::Committed { .. }) => true,
            Err(WorthQueryApplicationRequestMutationDenial::WorkflowTransitionCurrentness(
                denial,
            )) => {
                let kind = worth_query_host::facade::primary_graph::WorthQueryApplicationAttemptDenialKind::WorkflowApprovalAuthorityDenied;
                assert_eq!(denial.kind(), kind);
                false
            }
            other => panic!("the operation commits or is refused: {other:?}"),
        }
    }

    pub(super) fn awaited_operation(
        &self,
        enrolled: &Enrolled,
        key: u64,
    ) -> RequiredWorkflowOperation {
        match self.advance(enrolled, key) {
            WorkflowProgressOutcome::AwaitingOperation(required) => required,
            other => panic!("the workflow waits for its operation: {other:?}"),
        }
    }

    /// End an instance on the branch it runs on.
    pub(super) fn cancel(&self, enrolled: &Enrolled, key: u64) {
        let instance = enrolled.instance.clone();
        let cancelled = self.on(instance.branch(), |session| {
            let scope = session.fresh_scope();
            session
                .request(&scope)
                .on_branch(instance.branch())
                .mutate(WorkflowInstanceStartIntent {
                    input: WorkflowInstanceStartInput {
                        document_identity: DOCUMENT_IDENTITY.to_owned(),
                    },
                })
                .without_source()
                .idempotency(&key)
                .prepare_workflow_instance_cancellation(
                    self.home
                        .workflow_vocabulary::<GovernedDocumentWorkflow>()
                        .unwrap(),
                    instance.clone(),
                )
                .unwrap()
                .execute()
        });
        assert!(
            matches!(cancelled, WorkflowInstanceCancellationOutcome::Cancelled(_)),
            "{cancelled:?}"
        );
    }

    /// Continue `branch`'s copy of an instance that runs elsewhere.
    pub(super) fn continue_copy(&self, branch: Branch, enrolled: &Enrolled, key: u64) -> Enrolled {
        let definition = self.definition.held_on(branch);
        self.on(branch, |session| {
            let scope = session.fresh_scope();
            let prepared = session
                .request(&scope)
                .on_branch(branch)
                .mutate(WorkflowInstanceStartIntent {
                    input: WorkflowInstanceStartInput {
                        document_identity: DOCUMENT_IDENTITY.to_owned(),
                    },
                })
                .without_source()
                .idempotency(&key)
                .prepare_workflow_fork_continuation(
                    self.home
                        .workflow_vocabulary::<GovernedDocumentWorkflow>()
                        .unwrap(),
                    enrolled.instance.clone(),
                    definition,
                    "propose",
                )
                .unwrap();
            let original = prepared.discovery_intent();
            match prepared.execute() {
                WorkflowInstanceStartOutcome::Started(done) => Enrolled {
                    instance: done.instance().clone(),
                    original,
                },
                other => panic!("the copy continues: {other:?}"),
            }
        })
    }

    /// The instance as `branch` runs it.
    pub(super) fn running_on(&self, branch: Branch, enrolled: &Enrolled) -> Enrolled {
        Enrolled {
            instance: self.frontier(branch, &enrolled.original).instance(),
            original: enrolled.original.clone(),
        }
    }

    /// Change what the assessments read.
    pub(super) fn set_retention(&self, branch: Branch, retention_days: u64, key: u64) {
        let outcome = self.on(branch, |session| {
            let scope = session.fresh_scope();
            session
                .request(&scope)
                .on_branch(branch)
                .advanced()
                .mutate(SetRetentionIntent {
                    input: SetRetentionInput {
                        identity: DOCUMENT_IDENTITY.to_owned(),
                        retention_days,
                    },
                })
                .without_source()
                .idempotency(&key)
                .execute_in_program(
                    self.home.runtime(),
                    ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
        });
        assert!(
            matches!(
                outcome,
                WorthQueryApplicationMutationOutcome::Committed { .. }
            ),
            "{outcome:?}"
        );
    }
}

/// What the document's workflow proposes and approves.
fn approved_retention() -> ReviewedSetRetentionIntent {
    ReviewedSetRetentionIntent {
        input: SetRetentionInput {
            identity: DOCUMENT_IDENTITY.to_owned(),
            retention_days: 8,
        },
    }
}
