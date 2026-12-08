//! Resolve linear attachment intents only after the retained idempotency lookup.
use super::Denial;
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_foundational::{facade::AspectValue, time::MonotonicInstant};
use worth_query_declaration::facade::{
    application_schema::{ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding},
    blobs::BlobFieldBinding,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBinding;
use worth_runtime_world::facade::{
    BlobAttachment, BlobPromotion, GlobalRelationalWorld, StagedBlobId,
};

pub(in super::super) struct BlobWriteAdmission {
    staging: BTreeMap<[u8; 32], StagedBlobId>,
    principal: Option<[u8; 32]>,
    world: Option<Arc<GlobalRelationalWorld>>,
    now: MonotonicInstant,
    attachments: Vec<BlobAttachment>,
}

impl BlobWriteAdmission {
    pub(in super::super) fn new(
        staging: BTreeMap<[u8; 32], StagedBlobId>,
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
        let principal = self.principal.ok_or_else(unavailable)?;
        let world = self.world.as_ref().ok_or_else(unavailable)?;
        let attachment = world
            .blob_staging()
            .observe_attachment(staged, principal, self.now)
            .map_err(|_| unavailable())?;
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
            .map(Some)
            .map_err(|_| unavailable())
    }
}

fn unavailable() -> Denial {
    Denial::staged_blob_unavailable()
}
