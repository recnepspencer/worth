//! A declared index is borrowed through EACH actual Native observation.
mod entity_hits;
mod scope_selection;

use super::{
    map_structural_error, ApplicationInvariantAdmissionAccess,
    WorthQueryApplicationInvariantContext, WorthQueryApplicationInvariantScopePlanner,
};
use crate::domain_computation::primary_graph::application_query::{
    managed_index::{
        index_fold::{
            AdmittedOrderedIndexFold, IndexRows, WorthQueryManagedIndexFold,
            WorthQueryManagedIndexRangeFold,
        },
        invariant_read::{self, ManagedSourceValue},
        WorthQueryManagedIndexInvariantDenial, WorthQueryManagedIndexProbeValue,
    },
    WorthQueryApplicationProjection,
};
use entity_hits::admit_hit;
use std::{marker::PhantomData, ops::RangeBounds};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_query::ApplicationManagedIndexMatchPosture as MatchPosture;
use worth_query_declaration::facade::{
    application_query::{ApplicationManagedIndexBinding, ApplicationQueryBinding},
    application_schema::{ApplicationSchema, ApplicationSchemaBindingIdentity},
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::{
    CustomInvariantExecutionContext, CustomInvariantReadBudget, CustomInvariantScopePlanner,
    ManagedIndexSourcePreparationDenial as Denial, ManagedIndexSourceProgram,
    ManagedIndexSourceRead, PreparedManagedIndexSourceRead, StructuralRelationView,
};

pub struct WorthQueryApplicationInvariantManagedIndexBinding<S, I> {
    pub(crate) binding_identity: ApplicationSchemaBindingIdentity,
    pub(crate) program: ManagedIndexSourceProgram,
    pub(crate) marker: PhantomData<fn() -> (S, I)>,
}
impl<S, I> Clone for WorthQueryApplicationInvariantManagedIndexBinding<S, I> {
    fn clone(&self) -> Self {
        Self {
            binding_identity: self.binding_identity.clone(),
            program: self.program.clone(),
            marker: PhantomData,
        }
    }
}

/// Owned preparation data, without a borrowed execution request or read grant.
pub struct WorthQueryPreparedInvariantManagedIndex<S, I> {
    binding: WorthQueryApplicationInvariantManagedIndexBinding<S, I>,
    native: PreparedManagedIndexSourceRead,
    selected_scope: bool,
}
impl<S, I> WorthQueryPreparedInvariantManagedIndex<S, I> {
    /// Identifies the selected scope. This identity carries no read grant.
    pub const fn scope_identity(&self) -> worth_relational::facade::identity::EntityId {
        self.native.scope()
    }
    /// The erased parts observed-row reads admit through Native.
    pub(crate) fn source(
        &self,
    ) -> (
        &ApplicationSchemaBindingIdentity,
        &ManagedIndexSourceProgram,
        &PreparedManagedIndexSourceRead,
    ) {
        (
            &self.binding.binding_identity,
            &self.binding.program,
            &self.native,
        )
    }
}

impl<'runtime, S: ApplicationSchema> WorthQueryApplicationInvariantScopePlanner<'_, 'runtime, S> {
    pub fn retain_managed_index<I: ApplicationManagedIndexBinding<S>>(
        &self,
        binding: &WorthQueryApplicationInvariantManagedIndexBinding<S, I>,
    ) -> Result<WorthQueryPreparedInvariantManagedIndex<S, I>, Denial> {
        self.retain_index(binding, None)
    }

    fn retain_index<I: ApplicationManagedIndexBinding<S>>(
        &self,
        binding: &WorthQueryApplicationInvariantManagedIndexBinding<S, I>,
        scope: Option<EntityId>,
    ) -> Result<WorthQueryPreparedInvariantManagedIndex<S, I>, Denial> {
        if self.binding_identity != binding.binding_identity {
            return Err(Denial::ForeignSource);
        }
        Ok(WorthQueryPreparedInvariantManagedIndex {
            binding: binding.clone(),
            native: self
                .lower
                .prepare_managed_index_source(&binding.program, scope)?,
            selected_scope: scope.is_some(),
        })
    }

    /// Open the invocation's managed index during scope preparation.
    pub fn managed_index<'loan, I: ApplicationManagedIndexBinding<S>>(
        &'loan self,
        prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
    ) -> Result<
        WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>,
        WorthQueryManagedIndexInvariantDenial,
    > {
        IndexObservation::Planning(self.lower)
            .open(
                &self.binding_identity,
                &self.admission,
                prepared,
                MatchPosture::Candidates,
            )
            .map_err(Into::into)
    }

    /// Open the same Source with its declared exact refinement.
    pub fn refined_managed_index<'loan, I: ApplicationManagedIndexBinding<S>>(
        &'loan self,
        prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
    ) -> Result<
        WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>,
        WorthQueryManagedIndexInvariantDenial,
    > {
        IndexObservation::Planning(self.lower)
            .open(
                &self.binding_identity,
                &self.admission,
                prepared,
                MatchPosture::Refined,
            )
            .map_err(Into::into)
    }
}

pub struct WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I> {
    observation: IndexObservation<'loan, 'runtime>,
    admission: &'loan ApplicationInvariantAdmissionAccess,
    prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
    match_posture: MatchPosture,
}

pub struct WorthQueryInvariantManagedIndexRead<'loan, 'runtime, S, I> {
    pair: WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>,
    posture: invariant_read::ReadPosture,
}

impl<'runtime, S: ApplicationSchema> WorthQueryApplicationInvariantContext<'_, 'runtime, S> {
    pub fn managed_index<'loan, I: ApplicationManagedIndexBinding<S>>(
        &'loan self,
        prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
    ) -> Result<WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>, Denial> {
        IndexObservation::Evaluation(self.lower).open(
            &self.binding_identity,
            &self.admission,
            prepared,
            MatchPosture::Candidates,
        )
    }

    /// Explicit exact-domain access; a missing executable contract refuses at read.
    pub fn refined_managed_index<'loan, I: ApplicationManagedIndexBinding<S>>(
        &'loan self,
        prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
    ) -> Result<WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>, Denial> {
        IndexObservation::Evaluation(self.lower).open(
            &self.binding_identity,
            &self.admission,
            prepared,
            MatchPosture::Refined,
        )
    }
}

#[derive(Clone, Copy)]
enum IndexObservation<'loan, 'runtime> {
    Planning(&'loan CustomInvariantScopePlanner<'runtime>),
    Evaluation(&'loan CustomInvariantExecutionContext<'runtime>),
}

impl<'loan, 'runtime> IndexObservation<'loan, 'runtime> {
    fn open<S, I>(
        self,
        identity: &ApplicationSchemaBindingIdentity,
        admission: &'loan ApplicationInvariantAdmissionAccess,
        prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
        match_posture: MatchPosture,
    ) -> Result<WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>, Denial> {
        if *identity != prepared.binding.binding_identity {
            return Err(Denial::ForeignSource);
        }
        self.consume(&prepared.native, |_, _| ())?;
        Ok(WorthQueryInvariantManagedIndexPair {
            observation: self,
            admission,
            prepared,
            match_posture,
        })
    }

    fn consume<R>(
        self,
        prepared: &PreparedManagedIndexSourceRead,
        consume: impl for<'a> FnOnce(ManagedIndexSourceRead<'a>, ExecutionRequest<'a, 'a>) -> R,
    ) -> Result<R, Denial> {
        match self {
            Self::Planning(planner) => planner.consume_managed_index_source(prepared, consume),
            Self::Evaluation(context) => context.consume_managed_index_source(prepared, consume),
        }
    }

    fn relations(self) -> StructuralRelationView<'runtime> {
        match self {
            Self::Planning(planner) => planner.relations(),
            Self::Evaluation(context) => context.relations(),
        }
    }

    fn proposal_affinity(self) -> Option<(u64, u64)> {
        match self {
            Self::Planning(planner) => planner.proposal_affinity(),
            Self::Evaluation(context) => context.proposal_affinity(),
        }
    }
}

impl<'loan, 'runtime, S, I> WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I> {
    pub fn committed(&self) -> WorthQueryInvariantManagedIndexRead<'loan, 'runtime, S, I> {
        self.read(invariant_read::ReadPosture::Committed)
    }

    pub fn proposed(&self) -> WorthQueryInvariantManagedIndexRead<'loan, 'runtime, S, I> {
        self.read(invariant_read::ReadPosture::Proposed)
    }

    fn read(
        &self,
        posture: invariant_read::ReadPosture,
    ) -> WorthQueryInvariantManagedIndexRead<'loan, 'runtime, S, I> {
        WorthQueryInvariantManagedIndexRead {
            pair: Self {
                observation: self.observation,
                admission: self.admission,
                prepared: self.prepared,
                match_posture: self.match_posture,
            },
            posture,
        }
    }
}
impl<S, I> WorthQueryInvariantManagedIndexRead<'_, '_, S, I>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    ManagedSourceValue<S, I>:
        WorthQueryApplicationProjection<S, <I::SourceBinding as ApplicationQueryBinding<S>>::Query>,
{
    /// Query in canonical Source slot order. Preparation admits the hit entities.
    /// For typed handles and projection values together, use `query_entities`.
    pub fn query(
        &self,
        probe: &WorthQueryManagedIndexProbeValue<S, I>,
    ) -> Result<Vec<ManagedSourceValue<S, I>>, WorthQueryManagedIndexInvariantDenial> {
        let check_hits = self.pair.prepared.selected_scope
            || matches!(self.pair.observation, IndexObservation::Planning(_));
        if check_hits {
            self.require_source_kind()?;
        }
        self.query_hits(probe, &mut |id, value, budget| {
            if check_hits {
                admit_hit(self.pair.admission, budget, id)?;
            }
            Ok(value)
        })
    }

    fn require_source_kind(&self) -> Result<(), WorthQueryManagedIndexInvariantDenial> {
        self.pair
            .observation
            .relations()
            .require_entity_kind(self.pair.prepared.binding.program.row_kind())
            .map_err(|cause| {
                WorthQueryManagedIndexInvariantDenial::Access(map_structural_error(
                    cause,
                    "managed index source entity",
                ))
            })
    }

    fn query_hits<Hit>(
        &self,
        probe: &WorthQueryManagedIndexProbeValue<S, I>,
        receive: &mut dyn FnMut(
            EntityId,
            ManagedSourceValue<S, I>,
            CustomInvariantReadBudget<'_>,
        ) -> Result<Hit, WorthQueryManagedIndexInvariantDenial>,
    ) -> Result<Vec<Hit>, WorthQueryManagedIndexInvariantDenial> {
        let prepared = self.pair.prepared;
        Ok(self
            .pair
            .observation
            .consume(&prepared.native, |source, execution| {
                invariant_read::query::<S, I, Hit>(
                    &execution,
                    &source,
                    &prepared.binding.program,
                    self.posture,
                    self.pair.match_posture,
                    probe,
                    receive,
                )
            })??)
    }
}

impl<S, I> WorthQueryInvariantManagedIndexRead<'_, '_, S, I>
where
    S: ApplicationSchema,
    I: WorthQueryManagedIndexFold<S>,
{
    /// Read the complete Source fold on this observation without scanning its rows.
    pub fn root_summary(
        &self,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryManagedIndexInvariantDenial> {
        self.fold(&IndexRows::all())
    }

    /// Fold the rows between two keys of the index's own order. A reversed
    /// range folds nothing. O(log N) expected.
    pub fn range_summary(
        &self,
        keys: impl RangeBounds<I::Key>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryManagedIndexInvariantDenial>
    where
        I: WorthQueryManagedIndexRangeFold<S>,
    {
        self.fold(&IndexRows::between(&keys))
    }

    fn fold(
        &self,
        rows: &IndexRows<'_, S, I>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryManagedIndexInvariantDenial> {
        self.pair
            .observation
            .consume(&self.pair.prepared.native, |source, execution| {
                invariant_read::fold::<S, I>(&execution, &source, self.posture, rows)
            })
            .map_err(WorthQueryManagedIndexInvariantDenial::from)?
    }
}
