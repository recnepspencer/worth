//! The Query publication boundary separates request stops from ordinary refusals.
use worth_runtime_world::facade::{
    NoEffectCompositePublication, RuntimeWorldSettledRelationalAdoptionDenial,
};
#[derive(Debug)]
pub enum WorthQueryProductPublicationDenial<Refusal> {
    ClockMismatch,
    Stopped(worth_execution::WorkCeilingDenial),
    Refused(Refusal),
}
#[derive(Debug)]
pub enum WorthQueryProductPublicationOutcome<
    Performed = worth_runtime_world::facade::PerformedCompositePublication,
    Unpublished = worth_runtime_world::facade::ProductUnpublishedOwnerEffects,
> {
    Performed(Performed),
    ProductUnpublished(Unpublished),
}
impl WorthQueryProductPublicationDenial<NoEffectCompositePublication> {
    pub(super) fn publication(no_effect: NoEffectCompositePublication) -> Self {
        match crate::domain_computation::primary_graph::publication_request_denial::publication(
            no_effect.cause(),
        ) {
            Err(stop) => Self::Stopped(stop),
            Ok(_) => Self::Refused(no_effect),
        }
    }
}
impl WorthQueryProductPublicationDenial<RuntimeWorldSettledRelationalAdoptionDenial> {
    pub(super) fn adoption(denial: RuntimeWorldSettledRelationalAdoptionDenial) -> Self {
        match &denial {
            RuntimeWorldSettledRelationalAdoptionDenial::Publication(no_effect) => {
                match crate::domain_computation::primary_graph::publication_request_denial::publication(no_effect.cause()) {
                    Err(stop) => Self::Stopped(stop),
                    Ok(_) => Self::Refused(denial),
                }
            }
            RuntimeWorldSettledRelationalAdoptionDenial::Recovery(_) => Self::Refused(denial),
        }
    }
}

worth_query_admission::query_denial_report!(impl [Refusal: std::fmt::Debug + Send + Sync + 'static] WorthQueryProductPublicationDenial<Refusal>, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ClockMismatch => description!(
            "query.runtime.product_publication.clock_mismatch",
            Conflict,
            "Product publication: clock mismatch.",
        ),
        Self::Stopped(cause) => description!(
            "query.runtime.product_publication.stopped",
            from cause,
            "Product publication: stopped.",
        ),
        Self::Refused(..) => description!(
            "query.runtime.product_publication.refused",
            InvalidInput,
            "Product publication: refused.",
        ),
    }
});

impl<Refusal: std::fmt::Debug + Send + Sync + 'static> std::error::Error
    for WorthQueryProductPublicationDenial<Refusal>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Stopped(cause) => Some(cause),
            Self::ClockMismatch | Self::Refused(_) => None,
        }
    }
}
