use worth_store_physical_format::PersistedRecordIdentity;

pub const LOCATOR_BYTES: usize = 16 + 8 + 8;

pub struct ChunkLocator {
    pub record: PersistedRecordIdentity,
    pub bytes: u64,
}

impl ChunkLocator {
    pub fn encode(self, manifest: &mut Vec<u8>) {
        manifest.extend_from_slice(&self.record.allocation_epoch());
        manifest.extend_from_slice(&self.record.ordinal().to_le_bytes());
        manifest.extend_from_slice(&self.bytes.to_le_bytes());
    }

    pub fn decode(bytes: [u8; LOCATOR_BYTES]) -> Option<Self> {
        let epoch = bytes[..16].try_into().ok()?;
        let ordinal = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
        let bytes = u64::from_le_bytes(bytes[24..].try_into().ok()?);
        Some(Self {
            record: PersistedRecordIdentity::new(epoch, ordinal)?,
            bytes,
        })
    }
}
