//! Home retires a consumed delivery through World, never through copied facts.
use super::ConsumedCompositePublication;
use crate::history::PublicationFactsRetirement;
use worth_execution::{CooperativeRetirementState, CooperativeStep};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, WorkCeilingDenial};
use worth_relational::facade::{
    branch::RelationalBranchBasisRetirementDenial, runtime::RelationalRuntime,
};

#[derive(Debug)]
pub enum ConsumedPublicationRetirementDenial {
    UndeliveredCustody,
    UnsettledComponent,
    Native(RelationalBranchBasisRetirementDenial),
    Execution(WorkCeilingDenial),
}
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ConsumedPublicationRetirementProgress {
    Advanced,
    Complete,
}

type Backing = CooperativeRetirementState<ConsumedDelivery, ConsumedDelivery>;

struct ConsumedDelivery {
    original: ConsumedCompositePublication,
    facts: Option<PublicationFactsRetirement>,
}
/// Vacant storage funded before Home seals World; it carries no publication.
#[must_use]
pub struct PreparedConsumedPublicationRetirement {
    backing: Box<Backing>,
    _funding: Option<ExecutionMemoryReservation>,
}
/// Owns the actual consumed publication and every partly retired original share.
#[must_use]
pub struct ConsumedPublicationRetirement {
    allocation: PreparedConsumedPublicationRetirement,
}
/// Contains no publication/read accessor; explicit Home reclaim destroys its data.
/// ```compile_fail
/// use worth_runtime_world::facade::RetiredConsumedPublication;
/// fn cannot_read(value: RetiredConsumedPublication) { value.component_results(); }
/// ```
#[must_use]
pub struct RetiredConsumedPublication {
    _allocation: PreparedConsumedPublicationRetirement,
}

impl ConsumedCompositePublication {
    fn preflight_home_retirement(&self) -> Result<(), ConsumedPublicationRetirementDenial> {
        use ConsumedPublicationRetirementDenial as Denial;
        self.delivery
            .preflight_home_retirement()
            .map_err(|()| Denial::UndeliveredCustody)?;
        self.facts()
            .component_results
            .preflight_home_retirement()
            .map_err(|()| Denial::UnsettledComponent)
    }
    pub fn prepare_home_retirement(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<PreparedConsumedPublicationRetirement, ConsumedPublicationRetirementDenial> {
        use ConsumedPublicationRetirementDenial as Denial;
        request.consult().map_err(Denial::Execution)?;
        self.preflight_home_retirement()?;
        let funding = request
            .reserve_retained_memory(std::mem::size_of::<Backing>() as u64)
            .map_err(Denial::Execution)?;
        Ok(PreparedConsumedPublicationRetirement {
            backing: Box::new(Backing::Retiring(None)),
            _funding: funding,
        })
    }
}
impl PreparedConsumedPublicationRetirement {
    /// Prepaid storage is not permission to retire another delivery. Refusal
    /// returns both original owners, so the caller can finish its handoffs.
    pub fn begin(
        mut self,
        publication: ConsumedCompositePublication,
    ) -> Result<
        ConsumedPublicationRetirement,
        (
            Self,
            ConsumedCompositePublication,
            ConsumedPublicationRetirementDenial,
        ),
    > {
        if let Err(cause) = publication.preflight_home_retirement() {
            return Err((self, publication, cause));
        }
        *self.backing = Backing::Retiring(Some(ConsumedDelivery {
            original: publication,
            facts: None,
        }));
        Ok(ConsumedPublicationRetirement { allocation: self })
    }
}
impl ConsumedPublicationRetirement {
    pub fn advance(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<ConsumedPublicationRetirementProgress, ConsumedPublicationRetirementDenial> {
        use ConsumedPublicationRetirementDenial as Denial;
        use ConsumedPublicationRetirementProgress as Progress;
        let step = self.allocation.backing.advance_with(
            request,
            |delivery, request| delivery.advance(request, native),
            Ok,
        )?;
        Ok(
            match step.into_progress(Denial::UndeliveredCustody, Denial::Execution)? {
                Some(()) => Progress::Complete,
                None => Progress::Advanced,
            },
        )
    }
    pub fn into_retired(self) -> Result<RetiredConsumedPublication, Self> {
        if matches!(*self.allocation.backing, Backing::Retired { .. }) {
            Ok(RetiredConsumedPublication {
                _allocation: self.allocation,
            })
        } else {
            Err(self)
        }
    }
}

impl ConsumedDelivery {
    fn advance(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<CooperativeStep<()>, ConsumedPublicationRetirementDenial> {
        use ConsumedPublicationRetirementDenial as Denial;
        request.consult().map_err(Denial::Execution)?;
        let Some(facts) = &mut self.facts else {
            self.original
                .delivery
                .preflight_home_retirement()
                .map_err(|()| Denial::UndeliveredCustody)?;
            self.facts = Some(PublicationFactsRetirement::new(
                self.original.delivery.take_envelope_for_retirement(),
            ));
            return Ok(CooperativeStep::Continue);
        };
        Ok(if facts.advance(request, native).map_err(Denial::Native)? {
            CooperativeStep::Complete(())
        } else {
            CooperativeStep::Continue
        })
    }
}

impl RetiredConsumedPublication {
    /// Explicitly unbudgeted destruction after the owning Home retires.
    pub fn reclaim(self) {
        drop(self);
    }
}

use worth_execution::report::Disposition::Final;

crate::denial_report::world_denial_report!(ConsumedPublicationRetirementDenial, "consumed_publication_retirement", {
    Self::UndeliveredCustody => (
        "undelivered_custody",
        "The consumed World publication has undelivered custody.",
        (Conflict, Final)
    ),
    Self::UnsettledComponent => (
        "unsettled_component",
        "A component of the consumed World publication is unsettled.",
        (Conflict, Final)
    ),
    Self::Native(cause) => (
        "native",
        "Relational refused retirement of the consumed World publication.",
        (via crate::denial_report::native_branch_retirement(cause))
    ),
    Self::Execution(cause) => (
        "execution",
        "The execution request stopped consumed World publication retirement.",
        (from cause)
    ),
});
