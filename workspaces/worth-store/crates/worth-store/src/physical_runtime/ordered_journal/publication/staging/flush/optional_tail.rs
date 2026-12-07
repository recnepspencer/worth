//! Publish a lead whose follower permits separate publication.
use super::*;

impl ServingPhysicalRuntime {
    /// The lead, with its followers when they fit one batch beside it. A
    /// follower that supplied no entries is settled with the lead's fate.
    pub(super) fn publish_tail(
        &self,
        mut tail: Vec<(OrderedJournalName, OrderedJournalPublication)>,
        journal: OrderedJournalName,
        writer: &AdmissionReservation,
        interruption: Interruption,
        settle_follower: &dyn Fn(OrderedJournalFollowerFate),
    ) -> Result<OrderedJournalPublished, Failure> {
        let declined = tail.len() > 1 && !self.fits(shape(tail.iter().map(|(n, p)| (*n, p))));
        if declined {
            tail.truncate(1);
            settle_follower(OrderedJournalFollowerFate::Declined);
        }
        match self.publish_planned(tail, writer, interruption, None) {
            Ok(Ok(published)) if !declined => {
                Ok(self.settle_tail(published.entries(), journal, settle_follower))
            }
            Ok(Ok(published)) => Ok(published.entries()[0].1),
            Ok(Err(failure)) | Err((_, failure)) if !declined => {
                settle_follower(match failure.proven_no_effect() {
                    true => OrderedJournalFollowerFate::ProvenNoEffect,
                    false => OrderedJournalFollowerFate::Unresolved,
                });
                Err(failure)
            }
            Ok(Err(failure)) | Err((_, failure)) => Err(failure),
        }
    }
}
