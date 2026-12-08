//! An installed global operation builds a typed record mutation.
use super::registry::RegistryChange;
use super::{GlobalQueryApplication, GlobalQueryDenial};
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationScopeBinding,
        ApplicationMutationScopeResolution,
    },
    application_schema::{
        fragment::{Fragment, Global, RecordSelection},
        ApplicationEncodedScalarValue, ApplicationEntityRef, ApplicationOperationRef,
        ApplicationSchema, ApplicationSchemaAuthoringDenial, CreatableBy, OperationCreates,
        OperationDeletes, TypedMutationIntent, TypedMutationIntentBuilder,
    },
};
use worth_runtime_world::facade::{ExpectedSubstrateRev, SubstrateSeq, SubstrateWritePosture};

pub(super) type FieldOf<S, B> =
    <<B as ApplicationMutationBinding<S>>::ScopeBinding as ApplicationMutationScopeBinding<S>>::Field;
pub(super) type Intent<S, B> = TypedMutationIntent<
    S,
    <B as ApplicationMutationBinding<S>>::Operation,
    <B as ApplicationMutationBinding<S>>::Input,
>;
type IntentBuilder<S, B> = TypedMutationIntentBuilder<
    S,
    <B as ApplicationMutationBinding<S>>::Operation,
    <B as ApplicationMutationBinding<S>>::Input,
>;

/// A mutation bound to its installed global operation.
pub struct GlobalAction<S: ApplicationSchema, B: ApplicationMutationBinding<S>> {
    edits: Intent<S, B>,
    scope: B::ScopeBinding,
    mutation: GlobalMutation,
}

enum GlobalMutation {
    Record {
        entity: &'static str,
        creation_key: Option<String>,
    },
    Registry(RegistryChange),
}

impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> GlobalAction<S, B> {
    pub(super) fn registry(
        edits: Intent<S, B>,
        scope: B::ScopeBinding,
        change: RegistryChange,
    ) -> Self {
        Self {
            edits,
            scope,
            mutation: GlobalMutation::Registry(change),
        }
    }
}

pub struct GlobalActionBuilder<S: ApplicationSchema, B: ApplicationMutationBinding<S>, E> {
    edits: IntentBuilder<S, B>,
    scope: B::ScopeBinding,
    entity: ApplicationEntityRef<S, E>,
    creation_key: Option<String>,
}

/// The sequence assigned to a committed global action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GlobalCommitReceipt {
    sequence: SubstrateSeq,
    principal_sequence: SubstrateSeq,
}

impl GlobalCommitReceipt {
    pub const fn sequence(&self) -> SubstrateSeq {
        self.sequence
    }

    /// The global revision that supplied the committing principal and grants.
    pub const fn principal_sequence(&self) -> SubstrateSeq {
        self.principal_sequence
    }
}

impl<S, B, E> GlobalActionBuilder<S, B, E>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
{
    /// Deletes the admitted scope record. Refused with
    /// `StillReferencedByBranches(n)` while `n` live branches reference the
    /// key it holds for an installed cross-branch projection.
    pub fn delete(mut self) -> Self
    where
        E: OperationDeletes<B::Operation>,
    {
        self.edits = self.edits.delete(self.entity);
        self
    }

    /// Creates the selected record under the operation's scope.
    pub fn create(mut self, client_key: impl Into<String>) -> Self
    where
        E: OperationCreates<B::Operation> + CreatableBy<B::Operation>,
    {
        self.edits = self.edits.create(self.entity);
        self.creation_key = Some(client_key.into());
        self
    }

    pub fn set<F>(mut self, field: F, value: ApplicationEncodedScalarValue<F::Binding>) -> Self
    where
        F: RecordSelection<Entity = E>,
        F::Fragment: Fragment<Truth = Global>,
    {
        self.edits = self.edits.set(field, value);
        self
    }

    pub fn build(self) -> Result<GlobalAction<S, B>, ApplicationSchemaAuthoringDenial> {
        Ok(GlobalAction {
            edits: self.edits.build()?,
            scope: self.scope,
            mutation: GlobalMutation::Record {
                entity: self.entity.name(),
                creation_key: self.creation_key,
            },
        })
    }
}

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    pub fn action<B, E>(
        &self,
        entity: ApplicationEntityRef<S, E>,
        input: B::Input,
        scope: B::ScopeBinding,
    ) -> GlobalActionBuilder<S, B, E>
    where
        B: ApplicationMutationBinding<S>,
        <FieldOf<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        let operation = ApplicationOperationRef::<S, B::Operation, B::Input>::from_declaration();
        GlobalActionBuilder {
            edits: self.installation.schema.operation(operation).input(input),
            scope,
            entity,
            creation_key: None,
        }
    }

    /// Run only a global operation under the current global protection.
    pub fn run<B>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        posture: SubstrateWritePosture,
        expected: Option<ExpectedSubstrateRev>,
        action: GlobalAction<S, B>,
    ) -> Result<GlobalCommitReceipt, GlobalQueryDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::ScopeBinding: ApplicationMutationScopeResolution<S, B::PrincipalIdentity>,
        <FieldOf<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        use GlobalQueryDenial as Denial;
        // Declared before the write so a pinned key is released only after
        // the global publication lock: pins never wait while it is held.
        let mut pins = Vec::new();
        let write = self.world.admit_write(posture).map_err(Denial::from)?;
        if action.edits.binding() != Some(&self.installation.schema.binding_identity()) {
            return Err(Denial::ForeignOperation);
        }
        self.require_direct_operation::<B>()?;
        let selected = write.read();
        let authorization =
            self.authorize::<B>(request, selected, selected, principal, &[], action.scope)?;
        if let Some(expected) = expected {
            write
                .require_revision(expected)
                .map_err(Denial::Substrate)?;
        }
        let batch = match action.mutation {
            GlobalMutation::Record {
                entity,
                creation_key,
            } => {
                if !action.edits.deletes().is_empty() {
                    self.pin_custody(request, selected, entity, &authorization.scope, &mut pins)?;
                }
                self.stage(action.edits, entity, creation_key, authorization.scope)?
            }
            GlobalMutation::Registry(change) => self.stage_registry::<B>(
                request,
                selected,
                action.edits.operation(),
                authorization.scope,
                change,
            )?,
        };
        let commit = write
            .commit(request, batch, request.allocation_policy())
            .map_err(Denial::from)?;
        let sequence = commit.sequence();
        // The global revision is visible even if releasing its snapshot fails.
        // Wake Home readers after the funded advancement has left publication.
        crate::domain_computation::execution_runtime::product_world::commit_pulse::note_publication(
        );
        commit
            .release()
            .map_err(|cause| Denial::CommittedSnapshotRelease { sequence, cause })?;
        drop(pins);
        Ok(GlobalCommitReceipt {
            sequence,
            principal_sequence: authorization.principal_sequence,
        })
    }

    fn require_direct_operation<B: ApplicationMutationBinding<S>>(
        &self,
    ) -> Result<(), GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        let installed = self
            .installation
            .schema
            .installed_mutation_binding::<B>()
            .map_err(Denial::OperationBinding)?;
        let operation = installed.operation();
        let contracts = operation.contracts();
        let description = self
            .installation
            .schema
            .installed_mutation_binding_descriptor(B::IDENTITY)
            .ok_or(Denial::ForeignOperation)?;
        if B::WORKFLOW_POSTURE.requires_program()
            || description.source_query_identifier().is_some()
            || contracts.authorization().requires_capability()
            || operation
                .execution_posture()
                .requires_delegation_activation()
            || operation
                .execution_posture()
                .requires_capability_revocation()
            || operation.body().is_some()
            || !contracts.mutation_preconditions().is_empty()
            || contracts
                .invariant_execution()
                .requirements()
                .iter()
                .any(|requirement| requirement.application_invariant().is_some())
            || contracts.external_effect().is_declared()
            || contracts.emissions().is_declared()
            || contracts.aftermath().is_some()
        {
            return Err(Denial::UnsupportedOperation);
        }
        Ok(())
    }
}
