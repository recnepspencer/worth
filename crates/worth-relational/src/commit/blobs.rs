//! A staging ticket is a lookup key, never authority. The home row holds the principal and, once
//! finished, the only reference an upload may introduce. The attaching commit spends the ticket
//! and leaves an owner-only receipt under the original expiry key.

use super::{spills::keep, Tx};
use crate::{
    effects::EffectPayload,
    rows::{CustodyRow, LoggedWrite, RowKey, StoredCell, SystemCluster, PRESENCE},
    Error,
};
use worth_id::{EntityId, HomeId, SchemaAspectId, TableId};
use worth_store::{BlobId, BlobPin, BlobStore, LeaseId};
use worth_value::{
    BlobRef, ColumnReader, ColumnWriter, Timestamp, TypeFingerprint, Value, WorthBinaryValue,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StagedBlobId {
    pub(crate) home: HomeId,
    pub(crate) lease: LeaseId,
    pub(crate) expires: Timestamp,
}

pub fn unavailable() -> Error {
    // Never disclose even the number of a different principal's lease.
    worth_store::Error::LeaseMissing { lease: 0 }.into()
}

impl StagedBlobId {
    pub fn new(home: HomeId, lease: LeaseId, expires: Timestamp) -> Self {
        Self {
            home,
            lease,
            expires,
        }
    }
    pub fn lease(self) -> LeaseId {
        self.lease
    }
    pub fn expires_at(self) -> Timestamp {
        self.expires
    }
    /// Expiry order lets maintenance bound the number of rows it visits.
    pub fn key(self) -> RowKey {
        let ordered = self.expires.unix_micros().cast_unsigned() ^ (1 << 63);
        let entity = EntityId::new(TableId::new(0), ordered, 0);
        RowKey::system(SystemCluster::BlobCustody, entity, PRESENCE).with_item(EntityId::new(
            TableId::new(0),
            self.lease.get(),
            0,
        ))
    }
    /// When the upload of the custody row at `key` expires.
    pub fn expiry_of(key: &RowKey) -> Timestamp {
        Timestamp::from_unix_micros((key.entity().slot() ^ (1 << 63)).cast_signed())
    }
    pub fn held(
        self,
        home: HomeId,
        owner: EntityId,
        now: Timestamp,
        fields: Option<&StoredCell>,
    ) -> Result<CustodyRow, Error> {
        if self.home != home || now >= self.expires {
            return Err(unavailable());
        }
        let row = CustodyRow::decode(fields.ok_or_else(unavailable)?)?;
        if row.owner() != owner {
            return Err(unavailable());
        }
        Ok(row)
    }
}

/// Decoding recovers a lookup key. Authority always comes from the
/// current home row and the principal at seal.
impl WorthBinaryValue for StagedBlobId {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.staged_blob_id", 1)
        .__derived_field("home", <[u8; 16]>::FINGERPRINT)
        .__derived_field("lease", u64::FINGERPRINT)
        .__derived_field("expires", Timestamp::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 16 + 8 + 8;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.home.to_bytes())?;
        out.write(&self.lease.get())?;
        out.write(&self.expires)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Ok(Self {
            home: HomeId::from_bytes(input.read()?),
            lease: LeaseId::new(input.read()?),
            expires: input.read()?,
        })
    }
}

type Target = (EntityId, SchemaAspectId);

#[derive(Default)]
pub(super) struct Attachments {
    pub(super) pending: Vec<(Target, StagedBlobId, BlobRef)>,
    pub(super) outputs: Vec<BlobPin>,
    /// The spilled fields this commit has already stored.
    spilled: std::collections::BTreeSet<BlobRef>,
}

impl Tx {
    /// Writes `aspect` of `entity`.
    pub fn put(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        fields: Vec<Value>,
    ) -> Result<(), Error> {
        if self.authority.disclosure_audience().is_some()
            && fields.iter().any(|v| v.held_blob().is_some())
        {
            let [Value::Blob(blob)] = fields.as_slice() else {
                return Err(unavailable());
            };
            self.check_blob_field(entity, aspect, **blob)?;
        }
        self.put_cell(entity, aspect, fields)
    }
    fn staged(&mut self, id: StagedBlobId) -> Result<(EntityId, BlobRef), Error> {
        let actor = (self.authority.disclosure_audience()).ok_or_else(unavailable)?;
        let fields = self.home.get(&id.key())?;
        match id.held(
            self.base.home,
            actor.principal(),
            actor.at(),
            fields.as_ref(),
        )? {
            CustodyRow::Finished(owner, blob) => Ok((owner, blob)),
            CustodyRow::Uploading(_) | CustodyRow::Attached(_) => Err(unavailable()),
        }
    }
    /// Constrain every attachment in this action to the supplied custody
    /// set. Release unused tickets in the publishing transaction.
    pub fn settle_uploads(&mut self, tickets: &[StagedBlobId]) -> Result<(), Error> {
        let owner = self
            .authority
            .disclosure_audience()
            .ok_or_else(unavailable)?
            .principal();
        if self
            .blobs
            .pending
            .iter()
            .any(|(_, id, _)| !tickets.contains(id))
        {
            return Err(unavailable());
        }
        for &id in tickets {
            if !self.blobs.pending.iter().any(|(_, used, _)| *used == id) {
                self.release_finished_upload(owner, id)?;
            }
        }
        Ok(())
    }

    /// Drop a finished ticket in the same transaction as its owning
    /// record. A spent receipt or a ticket already collected needs no work.
    pub fn release_finished_upload(
        &mut self,
        owner: EntityId,
        id: StagedBlobId,
    ) -> Result<(), Error> {
        // A restored child inherits records but no source custody.
        if id.home != self.base.home {
            return Ok(());
        }
        if let Some(fields) = self.home.get(&id.key())? {
            let row = CustodyRow::decode(&fields)?;
            if row.owner() == owner && matches!(row, CustodyRow::Finished(..)) {
                self.home.delete(id.key())?;
            }
        }
        Ok(())
    }

    /// Resolve the field value for typed validation and dependent indexes.
    /// No attachment is pending while the caller can still refuse the row.
    pub fn resolve_blob(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        id: StagedBlobId,
    ) -> Result<BlobRef, Error> {
        let target = (entity, aspect);
        if self
            .blobs
            .pending
            .iter()
            .any(|(at, used, _)| *at == target || *used == id)
        {
            return Err(unavailable());
        }
        self.staged(id).map(|(_, blob)| blob)
    }
    /// Register the attachment only after the target write succeeds.
    /// Even equal content enters the attempted writes for authorization.
    pub fn bind_blob(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        id: StagedBlobId,
    ) -> Result<(), Error> {
        let blob = self.resolve_blob(entity, aspect, id)?;
        self.put_cell(entity, aspect, vec![Value::blob(blob)])?;
        self.blobs.pending.push(((entity, aspect), id, blob));
        Ok(())
    }
    /// Also called before typed no-op suppression, so a guessed digest
    /// cannot be tested for equality against a withheld field.
    pub fn check_blob_field(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
        blob: BlobRef,
    ) -> Result<(), Error> {
        if self
            .blobs
            .pending
            .iter()
            .any(|(at, _, held)| *at == (entity, aspect) && *held == blob)
        {
            return Ok(());
        }
        Err(unavailable())
    }
    /// No further branch writes are possible. Check the settled target and
    /// spend its ticket in the same tracked delta as the row.
    pub(super) fn consume_blobs(&mut self) -> Result<(), Error> {
        for ((entity, aspect), id, blob) in std::mem::take(&mut self.blobs.pending) {
            let (owner, staged) = self.staged(id)?;
            self.retain_boundary(Some(id.expires));
            if staged != blob || self.get(entity, aspect)?.as_deref() != Some(&[Value::blob(blob)])
            {
                return Err(unavailable());
            }
            self.home
                .put(id.key(), CustodyRow::Attached(owner).cell())?;
        }
        Ok(())
    }
    /// Internal merges, producers and system actions may also introduce
    /// references. Verify their storage and bridge the gap to publication.
    pub(super) fn retain_references(
        &mut self,
        store: &BlobStore,
        writes: &[LoggedWrite],
        home: &[LoggedWrite],
    ) -> Result<(), Error> {
        for cell in writes.iter().chain(home).filter_map(|w| w.after.as_ref()) {
            self.blobs.hold(store, cell)?;
        }
        // A ledger row stores its payload as a row stores a field.
        for effect in &self.effects {
            if let EffectPayload::Blob(_) = effect.payload
                && self.authority.disclosure_audience().is_some()
            {
                return Err(unavailable());
            }
            self.blobs.hold(store, &effect.payload.stored())?;
        }
        Ok(())
    }
}

impl Attachments {
    /// Holds every blob `cell` names until publication.
    pub(super) fn hold(&mut self, store: &BlobStore, cell: &StoredCell) -> Result<(), Error> {
        self.flush(store, cell)?;
        for blob in cell.held_blobs() {
            if !self.spilled.contains(blob) {
                self.retain(store, *blob)?;
            }
        }
        Ok(())
    }
    /// Stores each spilled field of `cell` whose bytes are still in
    /// memory, once per commit, and holds it until publication.
    fn flush(&mut self, store: &BlobStore, cell: &StoredCell) -> Result<(), Error> {
        for unflushed in cell.unflushed() {
            if self.spilled.insert(*unflushed.0.blob()) {
                keep(store, unflushed, &mut self.outputs)?;
            }
        }
        Ok(())
    }
    fn retain(&mut self, store: &BlobStore, blob: BlobRef) -> Result<(), Error> {
        if blob.content_digest() != blob.chunk_root() {
            return Err(unavailable());
        }
        let reader = store.reader(BlobId::from_bytes(blob.chunk_root()))?;
        if reader.len() != blob.length() {
            return Err(unavailable());
        }
        self.outputs.push(reader.into_pin());
        Ok(())
    }
}
