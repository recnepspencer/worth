use super::*;

impl<Schema, Family> PreparedRequiredFreshSlot<Schema, Family>
where
    Schema: ApplicationSchema + 'static,
    Family: WorthQueryProducerOutputFamily<Schema> + 'static,
    WorthQueryAdmittedOutputDemand<Schema, Family>: Send,
    FamilySourceValue<Schema, Family>:
        WorthQueryApplicationProjection<Schema, FamilySourceQuery<Schema, Family>> + 'static,
    FamilySourceQuery<Schema, Family>: 'static,
{
    /// Allocate the typed erasure slot before the successor can be admitted.
    /// The real demand and its interest are moved into this storage later.
    pub fn prepare(
        claim: SelectedRequiredRefreshClaim,
        installed: &InstalledProducerProvider<Schema>,
    ) -> Result<Self, WorthQueryOutputDemandDenial> {
        let pending_provenance =
            RequiredSuccessorProvenance::prepare_from_ready(&claim, installed)?;

        let successor = Box::new(TypedRequiredSuccessor {
            demand: None,
            pending_claim: Some(claim),
            pending_provenance: Some(pending_provenance),
            predecessor: None,
        });
        Ok(Self { successor })
    }

    /// The exact owned claim used by this prepared slot is borrowed for the
    /// successor's registry admission and predecessor transfer. It cannot be
    /// exchanged for a later claim before `finish`.
    pub fn claim(&self) -> &SelectedRequiredRefreshClaim {
        self.successor
            .pending_claim
            .as_ref()
            .expect("prepared required successor owns its Ready refresh claim")
    }

    /// Bind the actual issued mode to the newly admitted demand before the
    /// registry replacement, scheduling, or producer effect can run.
    pub(crate) fn bind_admitted(
        &mut self,
        demand: &mut WorthQueryAdmittedOutputDemand<Schema, Family>,
    ) {
        assert!(demand.progression_provenance.required().is_none());
        let mut provenance = self
            .successor
            .pending_provenance
            .take()
            .expect("prepared required successor carries one authentic mode");
        provenance.bind_successor(demand.installed_entry.edition);
        demand.progression_provenance = DemandProgressionProvenance::RequiredSuccessor(provenance);
    }

    pub fn finish(
        mut self,
        demand: WorthQueryAdmittedOutputDemand<Schema, Family>,
        outcome: RequiredFreshOutcome,
    ) -> RequiredFreshProgress<Schema> {
        assert!(demand.progression_provenance.required().is_some());
        self.successor.predecessor = Some(
            self.successor
                .pending_claim
                .take()
                .expect("prepared required successor owns its original claim")
                .into_predecessor(),
        );
        self.successor.demand = Some(demand);
        RequiredFreshProgress {
            contacts: super::contacts::ContactAttribution::Unowned,
            outcome: Some(outcome),
            successor: self.successor,
        }
    }
}
