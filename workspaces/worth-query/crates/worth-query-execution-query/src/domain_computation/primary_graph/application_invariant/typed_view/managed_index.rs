//! A declared index is borrowed through EACH actual Native observation.
use super::{WorthQueryApplicationInvariantContext, WorthQueryApplicationInvariantScopePlanner};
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
use std::{marker::PhantomData, ops::RangeBounds};
use worth_query_declaration::facade::application_query::ApplicationManagedIndexMatchPosture as MatchPosture;
use worth_query_declaration::facade::{
    application_query::{ApplicationManagedIndexBinding, ApplicationQueryBinding},
    application_schema::{ApplicationSchema, ApplicationSchemaBindingIdentity},
};
use worth_relational::facade::runtime::{
    ManagedIndexSourcePreparationDenial as Denial, ManagedIndexSourceProgram,
    PreparedManagedIndexSourceRead,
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
}
impl<S, I> WorthQueryPreparedInvariantManagedIndex<S, I> {
    /// Describes the Native-discovered invocation. This identity admits no read.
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

impl<S: ApplicationSchema> WorthQueryApplicationInvariantScopePlanner<'_, '_, S> {
    pub fn retain_managed_index<I: ApplicationManagedIndexBinding<S>>(
        &self,
        binding: &WorthQueryApplicationInvariantManagedIndexBinding<S, I>,
    ) -> Result<WorthQueryPreparedInvariantManagedIndex<S, I>, Denial> {
        if self.binding_identity != binding.binding_identity {
            return Err(Denial::ForeignSource);
        }
        Ok(WorthQueryPreparedInvariantManagedIndex {
            binding: binding.clone(),
            native: self.lower.prepare_managed_index_source(&binding.program)?,
        })
    }
}

pub struct WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I> {
    context: &'loan worth_relational::facade::runtime::CustomInvariantExecutionContext<'runtime>,
    prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
    match_posture: MatchPosture,
}
pub struct WorthQueryInvariantManagedIndexRead<'loan, 'runtime, S, I> {
    pair: WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>,
    posture: invariant_read::ReadPosture,
}
impl<'borrow, 'runtime, S: ApplicationSchema>
    WorthQueryApplicationInvariantContext<'borrow, 'runtime, S>
{
    pub fn managed_index<'loan, I: ApplicationManagedIndexBinding<S>>(
        &'loan self,
        prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
    ) -> Result<WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>, Denial> {
        self.managed_index_with_posture(prepared, MatchPosture::Candidates)
    }
    /// Explicit exact-domain access; a missing executable contract refuses at read.
    pub fn refined_managed_index<'loan, I: ApplicationManagedIndexBinding<S>>(
        &'loan self,
        prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
    ) -> Result<WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>, Denial> {
        self.managed_index_with_posture(prepared, MatchPosture::Refined)
    }
    fn managed_index_with_posture<'loan, I: ApplicationManagedIndexBinding<S>>(
        &'loan self,
        prepared: &'loan WorthQueryPreparedInvariantManagedIndex<S, I>,
        match_posture: MatchPosture,
    ) -> Result<WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I>, Denial> {
        if self.binding_identity != prepared.binding.binding_identity {
            return Err(Denial::ForeignSource);
        }
        // This validates the actual receiving observation before any caller can
        // inspect the pair; each later query independently reborrows it again.
        self.lower.read_managed_index_source(&prepared.native)?;
        Ok(WorthQueryInvariantManagedIndexPair {
            context: self.lower,
            prepared,
            match_posture,
        })
    }
}
impl<'loan, 'runtime, S, I> WorthQueryInvariantManagedIndexPair<'loan, 'runtime, S, I> {
    pub fn committed(&self) -> WorthQueryInvariantManagedIndexRead<'loan, 'runtime, S, I> {
        WorthQueryInvariantManagedIndexRead {
            pair: Self {
                context: self.context,
                prepared: self.prepared,
                match_posture: self.match_posture,
            },
            posture: invariant_read::ReadPosture::Committed,
        }
    }
    pub fn proposed(&self) -> WorthQueryInvariantManagedIndexRead<'loan, 'runtime, S, I> {
        WorthQueryInvariantManagedIndexRead {
            pair: Self {
                context: self.context,
                prepared: self.prepared,
                match_posture: self.match_posture,
            },
            posture: invariant_read::ReadPosture::Proposed,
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
    pub fn query(
        &self,
        probe: &WorthQueryManagedIndexProbeValue<S, I>,
    ) -> Result<Vec<ManagedSourceValue<S, I>>, WorthQueryManagedIndexInvariantDenial> {
        self.pair
            .context
            .consume_managed_index_source(&self.pair.prepared.native, |source, execution| {
                invariant_read::query::<S, I>(
                    &execution,
                    &source,
                    &self.pair.prepared.binding.program,
                    self.posture,
                    self.pair.match_posture,
                    probe,
                )
            })
            .map_err(WorthQueryManagedIndexInvariantDenial::Native)?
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
            .context
            .consume_managed_index_source(&self.pair.prepared.native, |source, execution| {
                invariant_read::fold::<S, I>(&execution, &source, self.posture, rows)
            })
            .map_err(WorthQueryManagedIndexInvariantDenial::Native)?
    }
}
