/// Fixed chunk width declared for one blob ingest. Store admits only a
/// non-zero width here; the ingest declaration owns the supported range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlobChunkSize {
    bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobChunkSizeDenial {
    ZeroBytes,
}

impl BlobChunkSize {
    pub const fn from_bytes(bytes: u64) -> Result<Self, BlobChunkSizeDenial> {
        if bytes == 0 {
            return Err(BlobChunkSizeDenial::ZeroBytes);
        }
        Ok(Self { bytes })
    }

    pub const fn bytes(self) -> u64 {
        self.bytes
    }
}
