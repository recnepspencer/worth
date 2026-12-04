//! One exact Native aggregate acquisition and its original projection work debit.
use super::WorthQueryApplicationInvariantProjectionReader;
use crate::domain_computation::primary_graph::{
    aggregate_observation::{AggregateObservation, AggregateQuery, AggregateSelection},
    application_attempt::WorthQueryApplicationAdjacencyDirection as Direction,
};
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial as Denial;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenialKind as Kind;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::runtime::{
    PinnedAggregateReadDenial, PinnedAggregateReadDenialKind, RelationalAdjacencyDirection,
    RelationalPinnedReadAdmissionDenial,
};
impl<Schema: ApplicationSchema> WorthQueryApplicationInvariantProjectionReader<'_, Schema> {
    pub(crate) fn read_aggregate_identity(
        &mut self,
        entity_kind: worth_relational::facade::identity::KindId,
        selection: AggregateSelection,
        member: worth_relational::facade::identity::EntityId,
        subject: &str,
        allocation: Option<
            &std::sync::Arc<
                crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation,
            >,
        >,
    ) -> Result<std::sync::Arc<AggregateObservation>, Denial> {
        let pin = self
            .native
            .pin_recorded(self.snapshot, self.execution)
            .map_err(|denial| match denial {
                RelationalPinnedReadAdmissionDenial::Request(stop) => self.walk_stop(stop, subject),
                _ => Denial::new(Kind::EndpointUnavailable, subject),
            })?;
        let result = AggregateObservation::read_projected(
            &pin,
            self.native.origin(self.snapshot),
            self.execution,
            AggregateQuery {
                allocation,
                subject,
                entity_kind,
                selection,
                member,
                maximum_work: self.work_budget.remaining().map(|n| n as u64),
                control: None,
            },
        );
        self.record_aggregate_footprint(result.as_ref().ok());
        self.finish_aggregate_read(result, selection, subject)
    }

    /// What an aggregate consulted, or everything when it kept no witness.
    ///
    /// Complexity: O(consulted records and lists).
    fn record_aggregate_footprint(&self, aggregate: Option<&std::sync::Arc<AggregateObservation>>) {
        let Some(recorder) = self.native.footprint() else {
            return;
        };
        let Some(witness) = aggregate.and_then(|read| read.native().touched_witness()) else {
            recorder.untracked();
            return;
        };
        for &(entity, _) in &witness.touched_entities {
            recorder.entity(entity);
        }
        for &(anchor, direction, revision) in &witness.touched_adjacencies {
            let direction = match direction {
                RelationalAdjacencyDirection::Outgoing => Direction::Outgoing,
                RelationalAdjacencyDirection::Incoming => Direction::Incoming,
            };
            recorder.adjacency(anchor, revision.relation_kind, direction);
        }
    }

    pub(crate) fn read_member_aggregate_identity(
        &mut self,
        pin: &worth_relational::facade::runtime::RelationalPinnedRead<()>,
        member_kind: worth_relational::facade::identity::KindId,
        definition: worth_foundational::facade::AggregateDefinitionIdentity,
        member: worth_relational::facade::schema::NativeMemberKey,
        subject: &str,
        allocation: &std::sync::Arc<
            crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation,
        >,
    ) -> Result<
        std::sync::Arc<AggregateObservation<worth_relational::facade::schema::NativeMemberKey>>,
        Denial,
    > {
        let result = AggregateObservation::read_member_projected(
            pin,
            self.native.origin(self.snapshot),
            self.execution,
            subject,
            member_kind,
            definition,
            member,
            self.work_budget.remaining().map(|n| n as u64),
            Some(allocation),
            None,
        );
        self.finish_aggregate_read(
            result,
            AggregateSelection::ComponentDefinition(definition),
            subject,
        )
    }

    pub(crate) fn admit_aggregate_entities<Member>(
        &mut self,
        aggregate: &AggregateObservation<Member>,
        context: &mut worth_execution::MapKernelContext<'_, '_>,
        subject: &str,
    ) -> Result<(), Denial> {
        let witness = aggregate
            .native()
            .touched_witness()
            .ok_or_else(|| Denial::new(Kind::InvalidComponent, subject))?;
        self.realized_scope
            .admit_entities(
                witness.touched_entities.iter().map(|&(entity, _)| entity),
                self.execution,
                context,
            )
            .map_err(|cause| self.walk_stop(cause, subject))
    }

    fn finish_aggregate_read<Member>(
        &mut self,
        result: Result<std::sync::Arc<AggregateObservation<Member>>, PinnedAggregateReadDenial>,
        selection: AggregateSelection,
        subject: &str,
    ) -> Result<std::sync::Arc<AggregateObservation<Member>>, Denial> {
        let (work, reads) = match &result {
            Ok(value) => (value.native().work_units(), value.native().reads()),
            Err(denial) => (denial.work, denial.reads),
        };
        self.work
            .record_adjacencies(reads.source.adjacency_lists, reads.source.relation_records);
        self.work.record_endpoints(reads.source.entity_records);
        if let Err(PinnedAggregateReadDenial {
            kind: PinnedAggregateReadDenialKind::Read(cause),
            ..
        }) = &result
        {
            self.native_read_stop.get_or_insert(*cause);
        }
        // Private identity acquisitions count toward the original allowance.
        if !usize::try_from(work).is_ok_and(|work| self.work_budget.consume(work)) {
            self.work_budget.mark_exceeded();
            return Err(Denial::new(Kind::WorkBudgetExceeded, subject));
        }
        result.map_err(|denial| self.aggregate_denial(denial, selection, subject))
    }

    fn aggregate_denial(
        &mut self,
        denial: PinnedAggregateReadDenial,
        selection: AggregateSelection,
        subject: &str,
    ) -> Denial {
        use PinnedAggregateReadDenialKind as Native;
        let kind = match denial.kind {
            Native::Read(cause) => return self.walk_stop(cause, subject),
            Native::NotAggregateRelation => {
                if selection.orbit_relation().is_some() {
                    Kind::NotOrbitRelation
                } else {
                    Kind::AggregateDefinitionUnavailable
                }
            }
            Native::DefinitionUnavailable => Kind::AggregateDefinitionUnavailable,
            Native::PublicationRequired => Kind::AggregatePublicationRequired,
            Native::MemberUnavailable | Native::WrongMemberKind => Kind::EndpointUnavailable,
            Native::WorkLimitExceeded => {
                self.work_budget.mark_exceeded();
                Kind::WorkBudgetExceeded
            }
            _ => {
                if selection.orbit_relation().is_some() {
                    Kind::InvalidOrbit
                } else {
                    Kind::InvalidComponent
                }
            }
        };
        Denial::new(kind, subject)
    }
}
