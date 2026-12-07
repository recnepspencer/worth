//! A bounded, sorted page of reconstructible Signal output bytes.
use super::{
    basis::SignalOverlayBasis,
    header_match::readmit_header,
    key::{DisclosureScopeKey, OverlayEntryKey, KEY_BYTES, SCHEMA_BYTES, SCOPE_BYTES},
    page_lookup,
};
use worth_execution::{
    decode_framed_envelope, encode_framed_array, ExecutionImmutableBytes, ExecutionRequest,
    FramedEnvelopeError, FramedEnvelopeSpec,
};

pub(super) const MAX_ROWS: usize = 256;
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
    scope: DisclosureScopeKey,
    bytes: ExecutionImmutableBytes,
}

impl EncodedSignalOverlayPage {
    pub const fn basis(&self) -> SignalOverlayBasis {
        self.basis
    }

    pub const fn scope(&self) -> DisclosureScopeKey {
        self.scope
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes.bytes()
    }
}

pub struct SignalOverlayPage<'a> {
    basis: SignalOverlayBasis,
    scope: DisclosureScopeKey,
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
        scope: DisclosureScopeKey,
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
                sink(scope.0.bytes())?;
                let mut previous = None;
                for (key, value) in entries {
                    if key.schema_version_digest != basis.schema_version()
                        || key.disclosure_scope_key != scope
                    {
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
            scope,
            bytes: array.into_immutable_bytes(),
        })
    }

    /// Any invalid frame is a cache miss. Check integrity and the exact basis
    /// before inspecting row data or offering bytes to a derived-output decoder.
    pub fn readmit(
        basis: SignalOverlayBasis,
        scope: DisclosureScopeKey,
        bytes: &'a [u8],
        request: &ExecutionRequest<'_, '_>,
    ) -> Option<Self> {
        let checked_payload = decode_framed_envelope(SPEC, bytes, request)
            .ok()
            .map(|(_, payload)| payload);
        let rows = readmit_header(checked_payload, &basis.encode(), scope.0.bytes())?;
        validate_rows(rows, basis, scope)?;
        Some(Self { basis, scope, rows })
    }

    pub fn lookup(&self, key: OverlayEntryKey) -> Option<&'a [u8]> {
        if key.schema_version_digest != self.basis.schema_version()
            || key.disclosure_scope_key != self.scope
        {
            return None;
        }
        page_lookup::lookup(self.rows, &key.encode())
    }
}

fn validate_rows(rows: &[u8], basis: SignalOverlayBasis, scope: DisclosureScopeKey) -> Option<()> {
    let mut previous = None;
    let mut start = 0;
    for _ in 0..MAX_ROWS {
        if start == rows.len() {
            return Some(());
        }
        let (_, next) = page_lookup::next_row(rows, start, KEY_BYTES)?;
        let key = &rows[start..start + KEY_BYTES];
        if key.get(SCHEMA_BYTES)? != basis.schema_version().0.bytes()
            || key.get(SCOPE_BYTES)? != scope.0.bytes()
            || previous.is_some_and(|previous| previous >= key)
        {
            return None;
        }
        previous = Some(key);
        start = next;
    }
    (start == rows.len()).then_some(())
}

impl worth_foundational::facade::DurableArtifactRetention for EncodedSignalOverlayPage {
    const RETENTION_CLASS: worth_foundational::facade::RetentionClass =
        worth_foundational::facade::RetentionClass::Derived;
}
