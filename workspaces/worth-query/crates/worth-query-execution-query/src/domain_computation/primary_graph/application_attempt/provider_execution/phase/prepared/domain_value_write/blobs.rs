//! Resolve linear attachment intents only after the retained idempotency lookup.
use super::Denial;
use worth_query_execution_attempt::facade::blobs::{AuthoredBlobStaging, AuthoredBlobStagings};
use std::sync::Arc;
use worth_foundational::{facade::AspectValue, time::MonotonicInstant};
use worth_query_declaration::facade::{
    application_schema::{ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding},
    blobs::BlobFieldBinding,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBinding;
use worth_runtime_world::facade::{
    AttemptStagingGuard, BlobAttachment, BlobPromotion, GlobalRelationalWorld,
};

pub(in super::super) struct BlobWriteAdmission {
    staging: AuthoredBlobStagings,
    principal: Option<[u8; 32]>,
    world: Option<Arc<GlobalRelationalWorld>>,
    now: MonotonicInstant,
    attachments: Vec<BlobAttachment>,
    guards: Vec<AttemptStagingGuard>,
}

impl BlobWriteAdmission {
    pub(in super::super) fn new(
        staging: AuthoredBlobStagings,
        principal: Option<[u8; 32]>,
        world: Option<Arc<GlobalRelationalWorld>>,
        now: MonotonicInstant,
    ) -> Self {
        Self {
            staging,
            principal,
            world,
            now,
            attachments: Vec::new(),
            guards: Vec::new(),
        }
    }

    pub(super) fn resolve(
        &mut self,
        binding: &WorthQueryInstalledApplicationValueBinding,
        value: &mut AspectValue,
    ) -> Result<(), Denial> {
        if binding.identity() != &BlobFieldBinding::IDENTITY {
            return Ok(());
        }
        let marker = BlobFieldBinding::decode(value).map_err(|_| unavailable())?;
        if marker.digest() != [0; 32] || marker.byte_len() != 0 {
            return Err(unavailable());
        }
        let staged = self
            .staging
            .remove(BlobFieldBinding::stored_object(&marker))
            .ok_or_else(unavailable)?;
        let attachment = match staged {
            AuthoredBlobStaging::Upload(id) => {
                let principal = self.principal.ok_or_else(unavailable)?;
                let world = self.world.as_ref().ok_or_else(unavailable)?;
                world.blob_staging().observe_attachment(id, principal, self.now)
            }
            AuthoredBlobStaging::Attempt(guard) => {
                let attachment = guard.observe(self.now);
                self.guards.push(guard);
                attachment
            }
        }.map_err(|_| unavailable())?;
        let (object, digest, byte_len) = attachment.parts();
        *value = BlobFieldBinding::encode(&BlobFieldBinding::describe(object, digest, byte_len))
            .map_err(|_| unavailable())?;
        self.attachments.push(attachment);
        Ok(())
    }

    pub(in super::super) fn claim(self) -> Result<Option<BlobPromotion>, Denial> {
        if self.attachments.is_empty() {
            return Ok(None);
        }
        self.world
            .ok_or_else(unavailable)?
            .claim_blob_promotion(&self.attachments, self.now)
            .map(|mut promotion| {
                promotion.retain_attempt_leases(self.guards);
                Some(promotion)
            })
            .map_err(|_| unavailable())
    }
}

fn unavailable() -> Denial {
    Denial::staged_blob_unavailable()
}
