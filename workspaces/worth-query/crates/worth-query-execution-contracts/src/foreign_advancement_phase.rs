/// The receiving installed runtime differs from the one that lent the phase.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct WorthQueryForeignAdvancementPhase;

impl TryFrom<crate::facade::WorthQueryAdvancementDenial>
    for WorthQueryForeignAdvancementPhase
{
    type Error = crate::facade::WorthQueryAdvancementDenial;

    fn try_from(denial: Self::Error) -> Result<Self, Self::Error> {
        match denial {
            crate::facade::WorthQueryAdvancementDenial::Resource(
                crate::facade::WorthQueryManagedComputationResourceDenial::ForeignAdvancementPhase,
            ) => Ok(Self),
            denial => Err(denial),
        }
    }
}

impl From<WorthQueryForeignAdvancementPhase>
    for crate::facade::WorthQueryAdvancementDenial
{
    fn from(_: WorthQueryForeignAdvancementPhase) -> Self {
        Self::Resource(crate::facade::WorthQueryManagedComputationResourceDenial::ForeignAdvancementPhase)
    }
}

worth_query_admission::query_denial_report!(WorthQueryForeignAdvancementPhase, _denial => worth_query_admission::query_denial_description!("query.runtime.foreign_advancement_phase", Conflict, "Foreign advancement phase denied."));

impl std::error::Error for WorthQueryForeignAdvancementPhase {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
