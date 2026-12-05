//! Return the World-issued observation carried by a fresh mutation.
use super::automatic::AutoMutationMode;
use super::*;
use crate::session::WorthQuerySessionSnapshot;

pub(in crate::session) type MutationResult<Schema, Intent> =
    <<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<
        Schema,
    >>::Result;
pub(in crate::session) type MutationDenial<Schema, Intent> =
    <<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<
        Schema,
    >>::Denial;
type RunAndPin<'call, 'home, Schema, Program, Intent> = Result<
    (
        WorthQuerySessionCommit<MutationResult<Schema, Intent>>,
        WorthQuerySessionSnapshot<'call, 'home, Schema, Program>,
    ),
    WorthQuerySessionRunAndPinDenial<
        MutationDenial<Schema, Intent>,
        MutationResult<Schema, Intent>,
    >,
>;

/// Outcome of a mutation that could not return its requested snapshot.
#[derive(Debug)]
pub enum WorthQuerySessionRunAndPinDenial<Denial, Value> {
    /// The installed Home has no atomic durable pin admission.
    DurablePinUnavailable,
    Mutation(WorthQuerySessionRunDenial<Denial>),
    /// Publication succeeded and the caller owns its original receipt.
    CommittedWithoutPin(WorthQuerySessionCommit<Value>),
}

impl<'home, Schema, Program> WorthQueryHostSession<'home, Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Commit an ordinary action and hold its exact successor revision.
    ///
    /// The returned snapshot keeps the committed revision as the branch
    /// advances. A Directory Home acquires its durable frontier in the
    /// mutation's required WAL member.
    pub fn run_and_pin<Intent>(
        &self,
        intent: Intent,
    ) -> RunAndPin<'_, 'home, Schema, Program, Intent>
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding:
            ApplicationMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        use WorthQueryApplicationRetainedMutationOutcome as Retained;
        use WorthQuerySessionRunAndPinDenial as Denial;
        let Some(home) = self.home.home() else {
            return Err(Denial::DurablePinUnavailable);
        };
        let publish = || {
            self.observe_mutation::<Intent::Binding, _>(
                crate::application_home::diagnostics::TransactionKind::Action,
                crate::session::write_refusal::retained,
                |session| session.advance_auto_intent(intent, AutoMutationMode::Pin),
            )
        };
        let (outcome, frontier) = match home.storage().durable_retention() {
            Some(retention) => {
                let (outcome, frontier) = retention
                    .with_required_mutation_pin(publish)
                    .map_err(|_| Denial::DurablePinUnavailable)?;
                (outcome, frontier.ok().flatten())
            }
            None => (publish(), None),
        };
        match outcome {
            Ok(Retained::Committed {
                receipt,
                result,
                retained,
            }) => {
                let commit = WorthQuerySessionCommit { receipt, result };
                if home.is_directory() && frontier.is_none() {
                    return Err(Denial::CommittedWithoutPin(commit));
                }
                Ok((
                    commit,
                    WorthQuerySessionSnapshot {
                        session: self,
                        observation: retained,
                        pinned_serving_head: true,
                        frontier,
                    },
                ))
            }
            other => {
                // An acknowledged Store member may still be awaiting World
                // settlement. Its durable lease stays available to recovery.
                if let Some(frontier) = frontier {
                    frontier.into_catalog_pin();
                }
                match other {
                    Ok(Retained::Other(outcome)) => match map_mutation_outcome(outcome) {
                        Ok(commit) => Err(Denial::CommittedWithoutPin(commit)),
                        Err(cause) => Err(Denial::Mutation(cause)),
                    },
                    Err(cause) => Err(Denial::Mutation(cause)),
                    Ok(Retained::Committed { .. }) => unreachable!("handled fresh publication"),
                }
            }
        }
    }
}
