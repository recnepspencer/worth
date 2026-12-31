//! Effect ledger operations on `OpsHome`.

use worth_authz::DisclosedOptional;
use worth_home::{DriveReport, EffectDriver, EffectPin, Receipt};
use worth_id::EntityId;
use worth_query_decl::{PurposeId, WorthProgram};
use worth_query_host::{Error, Home};
use worth_query_runtime::{corrupt, error_from_inner, ErrorInner, RuntimeHome, RuntimeSnapshot};
use worth_relational::{EffectPosture, IdempotencyKey, Inbound, Reader, ReconcileOutcome};
use worth_store::{BlobId, BlobReader};
use worth_value::Timestamp;

use super::OpsHome;

impl<P: WorthProgram> OpsHome<'_, P> {
    /// Sends pending effects under durable claims and reconciles uncertain
    /// and orphaned claims by key, at most `limit` total per pass.
    pub fn drive_effects(
        &self,
        driver: &dyn EffectDriver,
        limit: usize,
    ) -> Result<DriveReport, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.drive_effects(driver, limit)?)
    }

    /// Up to `limit` pending effects this home may dispatch, in lane order.
    pub fn due_effects(&self, limit: usize) -> Result<Vec<worth_relational::EffectRecord>, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.due_effects(limit)?)
    }

    /// Effect `id` as the ledger records it.
    pub fn effect(&self, id: u64) -> Result<worth_relational::EffectRecord, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.effect(id)?)
    }

    /// Earliest authority-clock deadline across enabled lanes.
    pub fn next_effect_due(&self) -> Result<Option<Timestamp>, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.next_due()?)
    }

    pub fn dead_letters(
        &self,
        after: Option<u64>,
        limit: u16,
    ) -> Result<Vec<worth_relational::EffectRecord>, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.dead_letters(after, limit)?)
    }

    pub fn resume_probe(&self, id: u64, expected_generation: u64) -> Result<Receipt, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.resume_probe(id, expected_generation)?)
    }

    /// Correlate a completion only.
    pub fn effect_pin(&self, id: u64, key: &IdempotencyKey) -> Result<EffectPin, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.effect_pin(id, key)?)
    }

    /// Authenticate the provider reply before submitting the pin captured before I/O.
    pub fn report_effect(
        &self,
        pin: EffectPin,
        outcome: ReconcileOutcome,
    ) -> Result<Inbound<Receipt>, Error> {
        Ok(self.core().rel.report(pin, outcome)?)
    }

    /// Confirms an unsettled effect directly by id and idempotency key.
    pub fn confirm_effect(&self, id: u64, key: &IdempotencyKey) -> Result<Inbound<Receipt>, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.confirm_effect(id, key)?)
    }

    /// Which effects this home may dispatch.
    pub fn effect_posture(&self) -> Result<EffectPosture, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.effect_posture()?)
    }

    /// Sets which effects this home may dispatch, durably.
    pub fn set_effect_posture(&self, posture: EffectPosture) -> Result<Receipt, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.set_effect_posture(posture)?)
    }

    /// Trusted driver read of a retained effect input blob.
    pub fn open_effect_input(
        &self,
        effect: u64,
        index: usize,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<BlobReader, Error> {
        let core = self.core();
        core.require_open()?;
        let record = core.rel.effect(effect)?;
        let input = record
            .retained_input(index)
            .ok_or_else(|| error_from_inner(ErrorInner::LeaseChanged))?;
        let reader = Reader::new(agent).for_purpose(Some(purpose));
        let snapshot = <Home<P> as RuntimeHome<P>>::pin_head(core, record.origin(), reader)?;
        let pinned = snapshot.runtime_pinned()?;
        let (entity, aspect) = input.source();
        pinned.read(|view| {
            let (_, fields) = view
                .fields(entity, &[aspect])?
                .ok_or_else(|| error_from_inner(ErrorInner::LeaseChanged))?;
            let [DisclosedOptional::Present(_) | DisclosedOptional::Absent] = fields.as_slice()
            else {
                return Err(error_from_inner(ErrorInner::LeaseChanged));
            };
            let blob = input.blob();
            let reader = pinned
                .blobs()
                .reader(BlobId::from_bytes(blob.chunk_root()))?;
            if reader.content_digest() != blob.content_digest() || reader.len() != blob.length() {
                return Err(corrupt("effect input"));
            }
            Ok(reader)
        })
    }
}
