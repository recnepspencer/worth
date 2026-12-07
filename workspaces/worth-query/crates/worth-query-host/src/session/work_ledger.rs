//! `session.with_work_ledger()`: count evaluations and graph reads per call.
//!
//! A ledger holds counts and declared identities. It has no effect on answers,
//! commits or execution limits.
use std::{fmt, marker::PhantomData, sync::Arc};

use serde::Serialize;
pub use worth_execution::ReadWork;
use worth_execution::{
    staged_work_identity, WorkLedgerEvent as Event, WorkLedgerSink, WorkLedgerSnapshot,
};
use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        BranchedMutationBinding, NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_query::ApplicationManagedIndexBinding,
    application_schema::{
        fragment::RecordSelection, ApplicationInvariantMarkerIdentity, ApplicationSchema,
    },
    conditional::WorthQueryConditionalNodeMarker,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryApplicationProducerBinding,
    primary_graph::{WorthQueryReadingMeta, WorthQuerySessionReading},
};

use super::{
    WorthQueryAutoIdempotencyKey, WorthQueryHostSession, WorthQueryReadDenial,
    WorthQuerySessionCommit, WorthQuerySessionRunDenial,
};

/// The evaluations and logical graph reads a recorded call performed.
pub struct OperationWorkLedger<Schema> {
    snapshot: WorkLedgerSnapshot,
    schema: PhantomData<fn() -> Schema>,
}

impl<Schema> fmt::Debug for OperationWorkLedger<Schema> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.snapshot.fmt(formatter)
    }
}

impl<Schema: ApplicationSchema> OperationWorkLedger<Schema> {
    /// Logical graph reads performed by this call and its nested execution.
    pub const fn read_work(&self) -> ReadWork {
        self.snapshot.read_work()
    }

    /// Evaluations of one declared invariant.
    pub fn invariant_evals<Rule>(&self) -> u64
    where
        Rule: ApplicationInvariantMarkerIdentity<Schema>,
    {
        self.snapshot
            .count(Event::InvariantEvaluated, Rule::IDENTIFIER)
    }

    /// Runs of one producer's handler.
    pub fn producer_evals<Producer>(&self) -> u64
    where
        Producer: WorthQueryApplicationProducerBinding<Schema>,
    {
        self.snapshot
            .count(Event::ProducerEvaluated, Producer::IDENTITY)
    }

    /// Times one producer's unchanged input kept its output without a run.
    pub fn producer_early_cutoffs<Producer>(&self) -> u64
    where
        Producer: WorthQueryApplicationProducerBinding<Schema>,
    {
        self.snapshot
            .count(Event::ProducerCutOff, Producer::IDENTITY)
    }

    /// Computations of one reading.
    pub fn reading_computes<R: WorthQueryReadingMeta<Schema>>(&self) -> u64 {
        self.snapshot.count(Event::ReadingComputed, R::IDENTITY)
    }

    /// Answers of one reading returned from its memo.
    pub fn reading_cache_hits<R: WorthQueryReadingMeta<Schema>>(&self) -> u64 {
        self.snapshot.count(Event::ReadingCacheHit, R::IDENTITY)
    }

    /// Nodes recomputed on the compared branch of an installed Signal reading.
    pub fn signal_branch_recomputed<R: WorthQueryReadingMeta<Schema>>(&self) -> u64 {
        self.snapshot
            .count(Event::SignalBranchNodeRecomputed, R::IDENTITY)
    }

    /// Nodes sharing their evaluated artifacts with the comparison target.
    pub fn signal_branch_shared<R: WorthQueryReadingMeta<Schema>>(&self) -> u64 {
        self.snapshot
            .count(Event::SignalBranchNodeShared, R::IDENTITY)
    }

    /// Incremental updates of one managed index.
    pub fn managed_index_updates<Index>(&self) -> u64
    where
        Index: ApplicationManagedIndexBinding<Schema>,
    {
        self.snapshot.count(Event::ManagedIndexUpdated, Index::NAME)
    }

    /// Authorization paths evaluated against a snapshot, initial checks and
    /// currentness re-checks alike.
    pub fn authorization_paths_evaluated(&self) -> u64 {
        self.authorization(Event::AuthorizationPathEvaluated)
    }

    /// Adjacency edges authorization evaluations inspected. A point check is
    /// bounded by its path, not by what the principal can reach.
    pub fn authorization_edges_inspected(&self) -> u64 {
        self.authorization(Event::AuthorizationEdgeInspected)
    }

    /// Authorization currentness verdicts reused because the snapshot had
    /// already been compared.
    pub fn authorization_verdicts_reused(&self) -> u64 {
        self.authorization(Event::AuthorizationVerdictReused)
    }

    /// Maintained reachability-closure entries authorization reads looked
    /// up: each entry of a range read and each probed pair.
    pub fn authorization_index_entries_read(&self) -> u64 {
        self.authorization(Event::AuthorizationIndexEntryRead)
    }

    /// Authorization steps that named a reachability closure over budget at
    /// the read and walked their relation live instead. Nonzero means a
    /// closure's declared `max_depth` or `max_pairs` is too small for its
    /// graph; `HomeDiagnostics::reachability_closures` names it.
    pub fn authorization_index_fallbacks(&self) -> u64 {
        self.authorization(Event::AuthorizationIndexFallback)
    }

    fn authorization(&self, event: Event) -> u64 {
        self.snapshot
            .entries()
            .filter(|(recorded, _, _)| *recorded == event)
            .map(|(_, _, count)| count)
            .sum()
    }

    /// Computations of the Signal node declared at `Node`'s location.
    pub fn signal_node_evals<Node: WorthQueryConditionalNodeMarker<Schema>>(&self) -> u64 {
        let location = Node::node_location();
        let identity = staged_work_identity(location.stage_identity(), location.node_identity());
        self.snapshot.count(Event::SignalNodeEvaluated, &identity)
    }
}

/// A session whose every call also returns its [`OperationWorkLedger`].
///
/// Obtained from [`WorthQueryHostSession::with_work_ledger`].
pub struct SessionWorkLedger<'home, Schema: ApplicationSchema, Program> {
    session: WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    /// This session, counting the work each call causes.
    pub fn with_work_ledger(&self) -> SessionWorkLedger<'home, Schema, Program> {
        SessionWorkLedger {
            session: self.clone(),
        }
    }
}

impl<'home, Schema: ApplicationSchema, Program> SessionWorkLedger<'home, Schema, Program> {
    /// Counts everything `calls` causes through the session it is lent,
    /// refused calls included.
    ///
    /// Open a pin with `session.snapshot(..)` inside `calls` to record pinned
    /// reads or queries. Owned sessions can lend this API via `with_session`.
    pub fn record<Output>(
        &self,
        calls: impl FnOnce(&WorthQueryHostSession<'home, Schema, Program>) -> Output,
    ) -> (Output, OperationWorkLedger<Schema>) {
        let sink = Arc::new(WorkLedgerSink::default());
        let mut session = self.session.clone();
        session.settings.work_ledger = Some(Arc::clone(&sink));
        let output = calls(&session);
        drop(session);
        let snapshot = Arc::try_unwrap(sink)
            .map_or_else(|shared| shared.snapshot(), WorkLedgerSink::into_snapshot);
        let ledger = OperationWorkLedger {
            snapshot,
            schema: PhantomData,
        };
        (output, ledger)
    }

    /// [`WorthQueryHostSession::read`] with its ledger.
    pub fn read<R>(
        &self,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
    ) -> Result<(Arc<R::Value>, OperationWorkLedger<Schema>), WorthQueryReadDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        let (value, ledger) = self.record(|session| session.read::<R>(root, parameters));
        Ok((value?, ledger))
    }
}

type Committed<S, B> = WorthQuerySessionCommit<<B as ApplicationMutationBinding<S>>::Result>;
type RunDenial<S, B> = WorthQuerySessionRunDenial<<B as ApplicationMutationBinding<S>>::Denial>;

impl<Schema, Program> SessionWorkLedger<'_, Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// [`WorthQueryHostSession::run`] with its ledger.
    pub fn run<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        (
            Committed<Schema, Intent::Binding>,
            OperationWorkLedger<Schema>,
        ),
        RunDenial<Schema, Intent::Binding>,
    >
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding:
            BranchedMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let (commit, ledger) = self.record(|session| session.run(intent));
        Ok((commit?, ledger))
    }
}
