//! Native selections and queue claims keep their own admission payer.
//! The checkpoint handoff consumes the sealed paid inspection; storage carries its Ready.
use super::*;
use crate::domain_computation::primary_graph::application_output_demand::RequiredWorkClaim;
pub enum MemberInput<Ready> {
    /// The popped claim pays its registry selection at first inspection.
    Queued {
        claim: RequiredWorkClaim,
        ready: Option<Ready>,
    },
    Selected(Ready),
}
impl<Ready> MemberInput<Ready> {
    /// The actual owner that issued this native pin has paid for its selection.
    pub fn native(ready: Ready) -> Self {
        Self::Selected(ready)
    }
    pub fn selected(&self) -> &Ready {
        self.bound_ready()
            .expect("inspection must bind the claim first")
    }
    pub fn bound_ready(&self) -> Option<&Ready> {
        match self {
            Self::Selected(ready) => Some(ready),
            Self::Queued { ready, .. } => ready.as_ref(),
        }
    }
    pub fn claim(&self) -> Option<&RequiredWorkClaim> {
        match self {
            Self::Queued { claim, .. } => Some(claim),
            Self::Selected(_) => None,
        }
    }
    pub fn claim_mut(&mut self) -> Option<&mut RequiredWorkClaim> {
        match self {
            Self::Queued { claim, .. } => Some(claim),
            Self::Selected(_) => None,
        }
    }
    pub fn finish_claim(&mut self) {
        if let Self::Queued { ready, .. } = self {
            let ready = ready.take().expect("a Current claim owns its pin");
            *self = Self::Selected(ready);
        }
    }
    pub fn clear_claim_binding(&mut self) {
        if let Self::Queued { ready, .. } = self {
            *ready = None;
        }
    }
    pub fn bind_inspected_native(&mut self, next: Ready) {
        self.rebind_native(next);
    }
    pub fn rebind_native(&mut self, next: Ready) {
        self.bind(next);
    }
    fn bind(&mut self, next: Ready) {
        match self {
            Self::Selected(ready) => *ready = next,
            Self::Queued { ready, .. } => *ready = Some(next),
        }
    }
}
impl MemberInput<SelectedReadyReadmission> {
    pub fn rebind_checkpoint(
        &mut self,
        paid: super::super::super::super::required_continuations::CheckpointReady,
    ) {
        self.bind(paid.into_readmission());
    }
}
impl RequiredMember {
    pub fn key(&self) -> &WorthQueryOutputDemandKey {
        match self.ready.claim() {
            Some(claim) => claim.key(),
            None => self.ready.selected().key(),
        }
    }
}
impl RequiredFrontier {
    pub fn insert_claim(
        &mut self,
        claim: RequiredWorkClaim,
        queued: usize,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        self.reserve_slot()?;
        self.members.push(RequiredMember {
            ready: MemberInput::Queued { claim, ready: None },
            caller: false,
            queued: Some(queued),
            caller_successor: false,
            resolved_successor: false,
            contacts: 0,
            state: MemberState::Inspect,
            dependency_schedule: DependencySchedule::OwnSelection,
        });
        Ok(())
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Ready> MemberInput<Ready> {
        #[doc(hidden)]
        pub fn native_for_test(ready: Ready) -> Self {
            Self::native(ready)
        }
    }
}
