//! A bounded, sorted page of reconstructible Signal output bytes.
use super::{
    basis::{SignalOverlayBasis, BASIS_BYTES},
    header_match::matching_bytes,
    key::{OverlayEntryKey, KEY_BYTES},
};
use worth_execution::{
    decode_framed_envelope, encode_framed_array, ExecutionImmutableBytes, ExecutionRequest,
    FramedEnvelopeError, FramedEnvelopeSpec,
};

const MAX_ROWS: usize = 256;
const VERSION: u32 = 1;
pub const SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES: usize = 1 << 20;

const SPEC: FramedEnvelopeSpec = FramedEnvelopeSpec {
    magic: *b"WSIGOVLY",
    supported_versions: &[VERSION],
    max_payload_bytes: (SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES
        - worth_execution::FRAMED_ENVELOPE_HEADER_BYTES) as u64,
};

/// A page emitted by the current codec under a single admitted cache basis.
pub struct EncodedSignalOverlayPage {
    basis: SignalOverlayBasis,
    bytes: ExecutionImmutableBytes,
}

impl EncodedSignalOverlayPage {
    pub const fn basis(&self) -> SignalOverlayBasis {
        self.basis
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes.bytes()
    }
}

pub struct SignalOverlayPage<'a> {
    basis: SignalOverlayBasis,
    rows: &'a [u8],
}

#[derive(Debug)]
pub enum SignalOverlayPageDenial {
    BasisMismatch,
    NonCanonicalKeys,
    TooManyRows,
    ValueTooLarge,
    Framing(FramedEnvelopeError),
    Backing(worth_execution::ExecutionRequestArrayDenial),
}

impl From<FramedEnvelopeError> for SignalOverlayPageDenial {
    fn from(cause: FramedEnvelopeError) -> Self {
        Self::Framing(cause)
    }
}

impl<'a> SignalOverlayPage<'a> {
    /// Encode a canonical page. Callers supply entries in ascending key order.
    pub fn encode(
        basis: SignalOverlayBasis,
        entries: &[(OverlayEntryKey, &[u8])],
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<EncodedSignalOverlayPage, SignalOverlayPageDenial> {
        use SignalOverlayPageDenial as Denial;
        if entries.len() > MAX_ROWS {
            return Err(Denial::TooManyRows);
        }
        encode_framed_array(
            SPEC,
            VERSION,
            request,
            |sink| {
                sink(&basis.encode())?;
                let mut previous = None;
                for (key, value) in entries {
                    if key.schema_version_digest != basis.schema_version() {
                        return Err(Denial::BasisMismatch);
                    }
                    let key = key.encode();
                    if previous.is_some_and(|previous| previous >= key) {
                        return Err(Denial::NonCanonicalKeys);
                    }
                    let size = u32::try_from(value.len()).map_err(|_| Denial::ValueTooLarge)?;
                    sink(&key)?;
                    sink(&size.to_be_bytes())?;
                    sink(value)?;
                    previous = Some(key);
                }
                Ok(())
            },
            Denial::Backing,
        )
        .map(|array| EncodedSignalOverlayPage {
            basis,
            bytes: array.into_immutable_bytes(),
        })
    }

    /// Any invalid frame is a cache miss. Check integrity and the exact basis
    /// before inspecting row data or offering bytes to a derived-output decoder.
    pub fn readmit(
        basis: SignalOverlayBasis,
        bytes: &'a [u8],
        request: &ExecutionRequest<'_, '_>,
    ) -> Option<Self> {
        let (_, payload) = decode_framed_envelope(SPEC, bytes, request).ok()?;
        let (recorded, rows) = payload.split_at_checked(BASIS_BYTES)?;
        if !matching_bytes(recorded, &basis.encode()) {
            return None;
        }
        validate_rows(rows, basis)?;
        Some(Self { basis, rows })
    }

    pub fn lookup(&self, key: OverlayEntryKey) -> Option<&'a [u8]> {
        if key.schema_version_digest != self.basis.schema_version() {
            return None;
        }
        let key = key.encode();
        let mut rows = self.rows;
        while !rows.is_empty() {
            let (recorded, value, rest) = take_row(rows)?;
            if matching_bytes(recorded, &key) {
                return Some(value);
            }
            rows = rest;
        }
        None
    }
}

fn validate_rows(mut rows: &[u8], basis: SignalOverlayBasis) -> Option<()> {
    let mut previous = None;
    for _ in 0..MAX_ROWS {
        if rows.is_empty() {
            return Some(());
        }
        let (key, _, rest) = take_row(rows)?;
        if key.get(72..104)? != basis.schema_version().0.bytes()
            || previous.is_some_and(|previous| previous >= key)
        {
            return None;
        }
        previous = Some(key);
        rows = rest;
    }
    rows.is_empty().then_some(())
}

fn take_row(rows: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let (key, rows) = rows.split_at_checked(KEY_BYTES)?;
    let (size, rows) = rows.split_at_checked(4)?;
    let size = u32::from_be_bytes(size.try_into().ok()?);
    let (value, rows) = rows.split_at_checked(usize::try_from(size).ok()?)?;
    Some((key, value, rows))
}

impl worth_foundational::facade::DurableArtifactRetention for EncodedSignalOverlayPage {
    const RETENTION_CLASS: worth_foundational::facade::RetentionClass =
        worth_foundational::facade::RetentionClass::Derived;
}
