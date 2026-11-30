//! Optional domain exactness over one genuine candidate row and the same probe.
use super::{
    WorthQueryManagedIndexControl as Control, WorthQueryManagedIndexProbeValue as Probe,
    WorthQueryManagedIndexProvider as Provider, WorthQueryManagedIndexProviderStop as Stop,
    WorthQueryManagedIndexSourceRow as Row,
};
use worth_query_declaration::facade::{
    application_query::{ApplicationManagedIndexBinding, ApplicationManagedIndexRefinement},
    application_schema::ApplicationSchema,
};

/// Exact row-local meaning, separately versioned from conservative candidate mechanics.
/// Every callback uses only the supplied Source projection, probe and controlled work.
/// The provider must qualify exact acceptance implies its candidate membership.
pub trait WorthQueryManagedIndexRefinementProvider<S, I>: Provider<S, I>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    const REFINEMENT_IDENTITY: &'static str;
    const REFINEMENT_VERSION: u32;
    /// Required even when the complete candidate set is empty.
    fn validate_refinement_probe(
        &self,
        probe: &Probe<S, I>,
        control: &Control<'_>,
    ) -> Result<(), Stop<Self::Denial>>;
    fn refine_source(
        &self,
        row: Row<'_, S, I>,
        probe: &Probe<S, I>,
        control: &Control<'_>,
    ) -> Result<bool, Stop<Self::Denial>>;
}

/// Exact row-local meaning supplied as a function beside a stock provider.
/// It reads only its row and probe; the index's `REFINEMENT` versions it.
pub type WorthQueryManagedIndexRowRefinement<S, I, D> =
    fn(Row<'_, S, I>, &Probe<S, I>, &Control<'_>) -> Result<bool, Stop<D>>;

pub struct RefinementCallbacks<S, I, P>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: Provider<S, I>,
{
    pub(crate) meaning: ApplicationManagedIndexRefinement,
    evaluation: Evaluation<S, I, P>,
}
enum Evaluation<S, I, P>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: Provider<S, I>,
{
    Provider {
        validate: fn(&P, &Probe<S, I>, &Control<'_>) -> Result<(), Stop<P::Denial>>,
        evaluate:
            fn(&P, Row<'_, S, I>, &Probe<S, I>, &Control<'_>) -> Result<bool, Stop<P::Denial>>,
    },
    Row(WorthQueryManagedIndexRowRefinement<S, I, P::Denial>),
}
impl<S, I, P> Copy for RefinementCallbacks<S, I, P>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: Provider<S, I>,
{
}
impl<S, I, P> Clone for RefinementCallbacks<S, I, P>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: Provider<S, I>,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl<S, I, P> Copy for Evaluation<S, I, P>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: Provider<S, I>,
{
}
impl<S, I, P> Clone for Evaluation<S, I, P>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: Provider<S, I>,
{
    fn clone(&self) -> Self {
        *self
    }
}
impl<S, I, P> RefinementCallbacks<S, I, P>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: Provider<S, I>,
{
    pub fn provided() -> Self
    where
        P: WorthQueryManagedIndexRefinementProvider<S, I>,
    {
        Self {
            meaning: ApplicationManagedIndexRefinement::row_local(
                P::REFINEMENT_IDENTITY,
                P::REFINEMENT_VERSION,
            ),
            evaluation: Evaluation::Provider {
                validate: P::validate_refinement_probe,
                evaluate: P::refine_source,
            },
        }
    }

    /// `None` when the index declares no refinement meaning to version the row function.
    pub fn row(refine: WorthQueryManagedIndexRowRefinement<S, I, P::Denial>) -> Option<Self> {
        I::REFINEMENT.map(|meaning| Self {
            meaning,
            evaluation: Evaluation::Row(refine),
        })
    }

    /// The provider validated the probe itself before any candidate was read.
    pub(crate) fn validate(
        &self,
        provider: &P,
        probe: &Probe<S, I>,
        control: &Control<'_>,
    ) -> Result<(), Stop<P::Denial>> {
        match self.evaluation {
            Evaluation::Provider { validate, .. } => validate(provider, probe, control),
            Evaluation::Row(_) => Ok(()),
        }
    }

    pub(crate) fn evaluate(
        &self,
        provider: &P,
        row: Row<'_, S, I>,
        probe: &Probe<S, I>,
        control: &Control<'_>,
    ) -> Result<bool, Stop<P::Denial>> {
        match self.evaluation {
            Evaluation::Provider { evaluate, .. } => evaluate(provider, row, probe, control),
            Evaluation::Row(refine) => refine(row, probe, control),
        }
    }
}
