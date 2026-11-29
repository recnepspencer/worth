//! The authoritative commit fact seals the wave member before optional work.
use super::{PerformedMembers, PublicationReadiness};
use crate::domain_computation::primary_graph::application_contribution::producer::execution::ProducerCommitReceipt;

/// Only a newly committed effect lends this member's publication seal.
/// A replay never constructs this capability.
pub struct PublishedMember<'record> {
    performed: &'record mut bool,
}
impl PublishedMember<'_> {
    pub fn performed(self) {
        *self.performed = true;
    }
}

/// The receipt and a read-only view of the record at its publication handoff.
pub struct PublicationHandoff<'record> {
    receipt: ProducerCommitReceipt,
    recorded: &'record bool,
}
impl<'record> PublicationHandoff<'record> {
    pub fn into_parts(self) -> (ProducerCommitReceipt, &'record bool) {
        (self.receipt, self.recorded)
    }
}

impl PerformedMembers {
    pub fn mark_accepted(&mut self, readiness: PublicationReadiness) {
        self.entries[readiness.member].accepted = true;
    }

    pub fn publication<'record>(
        &'record mut self,
        readiness: PublicationReadiness,
        receipt: ProducerCommitReceipt,
        mark: impl FnOnce(PublishedMember<'_>),
    ) -> PublicationHandoff<'record> {
        // Every publication paid positive owner work under the bounded
        // request, so the number of publications cannot exhaust this counter.
        self.commit_generation = self
            .commit_generation
            .checked_add(1)
            .expect("bounded positive publication work leaves a finite generation");
        self.entries[readiness.member].published_at = self.commit_generation;
        self.entries[readiness.member].accepted = true;
        let performed = &mut self.entries[readiness.member].performed;
        let receipt = receipt.record_publication(|| mark(PublishedMember { performed }));
        PublicationHandoff {
            receipt,
            recorded: performed,
        }
    }
}

mod court_doors_for_test {
    use super::*;

    impl PerformedMembers {
        #[doc(hidden)]
        pub fn publication_for_test<'record>(
            &'record mut self,
            readiness: PublicationReadiness,
            receipt: ProducerCommitReceipt,
            mark: impl FnOnce(PublishedMember<'_>),
        ) -> PublicationHandoff<'record> {
            Self::publication(self, readiness, receipt, mark)
        }
    }

    impl PublishedMember<'_> {
        #[doc(hidden)]
        pub fn performed_for_test(self) {
            Self::performed(self)
        }
    }
}
