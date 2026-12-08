//! One bounded home manifest, with opaque owner-native section bytes.
#[cfg(test)]
mod tests;
use worth_foundational::facade::{
    BoundaryProtocolCompatibilityWindow, BoundaryProtocolIdentity,
    BoundaryProtocolUnsupportedVersion, BoundaryProtocolVersion, DurableArtifactRetention,
    DurableOwnerFamily, RetentionClass,
};
use worth_store::physical_runtime::{AnchoredRecordMembership, AnchoredRecordReadMembership};

pub const HOME_CHECKPOINT_PROTOCOL: BoundaryProtocolIdentity =
    BoundaryProtocolIdentity::new("worth.application.home.checkpoint");
pub const HOME_CHECKPOINT_VERSION: BoundaryProtocolVersion = BoundaryProtocolVersion::new(5);
const MAGIC: &[u8; 8] = b"WAPHCKP1";
pub(super) const HEADER_BYTES: usize = 54;
pub(super) const QUERY_SECTION_HEADER_BYTES: usize = 8;
/// Sealed D14 marker prefix published on `home.checkpoint` with zero members and
/// an 8-byte monotonic attempt nonce when derived material is discarded. `decode()`
/// still refuses count == 0 as malformed so no owner ever reads bytes from a
/// discarded checkpoint.
const DERIVED_DISCARDED_PREFIX: [u8; 14] = [
    b'W', b'A', b'P', b'H', b'C', b'K', b'P', b'1', 5, 0, 0, 0, 0, 0,
];
pub(super) const DERIVED_DISCARDED_BYTES: usize = 22;

pub(super) fn encode_derived_discarded(nonce: u64) -> [u8; DERIVED_DISCARDED_BYTES] {
    let mut out = [0_u8; DERIVED_DISCARDED_BYTES];
    out[..14].copy_from_slice(&DERIVED_DISCARDED_PREFIX);
    out[14..22].copy_from_slice(&nonce.to_le_bytes());
    out
}

pub(super) fn is_derived_discarded(bytes: &[u8]) -> bool {
    bytes.len() == DERIVED_DISCARDED_BYTES && bytes[..14] == DERIVED_DISCARDED_PREFIX
}

#[derive(Debug)]
pub enum HomeManifestDenial {
    Malformed,
    UnsupportedVersion(BoundaryProtocolUnsupportedVersion),
    InvalidVersion,
    SizeLimit,
    UnsupportedOwner(DurableOwnerFamily),
    UnknownOwner { tag: u16 },
}

#[derive(Clone)]
pub(crate) struct SelectedHomeManifest {
    membership: AnchoredRecordReadMembership,
    bytes: worth_execution::ExecutionImmutableBytes,
    relational: std::ops::Range<usize>,
    world: std::ops::Range<usize>,
    signal: std::ops::Range<usize>,
    forks: std::ops::Range<usize>,
    branch_custody: std::ops::Range<usize>,
}

impl DurableArtifactRetention for SelectedHomeManifest {
    const RETENTION_CLASS: RetentionClass = RetentionClass::Derived;
}

impl SelectedHomeManifest {
    pub(super) fn from_verified_read(
        bytes: worth_execution::ExecutionImmutableBytes,
        membership: AnchoredRecordReadMembership,
    ) -> Result<Self, HomeManifestDenial> {
        let sections = decode(bytes.as_ref())?;
        let native_end = HEADER_BYTES
            .checked_add(sections.relational.len())
            .ok_or(HomeManifestDenial::SizeLimit)?;
        let relational = HEADER_BYTES..native_end;
        let world_end = native_end
            .checked_add(sections.world.len())
            .ok_or(HomeManifestDenial::SizeLimit)?;
        let world = native_end..world_end;
        let signal_end = world_end
            .checked_add(sections.signal.len())
            .ok_or(HomeManifestDenial::SizeLimit)?;
        let signal = world_end..signal_end;
        let forks_start = signal_end + QUERY_SECTION_HEADER_BYTES;
        let forks_end = forks_start + sections.forks.len();
        let forks = forks_start..forks_end;
        let branch_custody = forks_end..bytes.len();
        bytes
            .get(relational.clone())
            .ok_or(HomeManifestDenial::Malformed)?;
        bytes
            .get(world.clone())
            .ok_or(HomeManifestDenial::Malformed)?;
        Ok(Self {
            membership,
            bytes,
            relational,
            world,
            signal,
            forks,
            branch_custody,
        })
    }

    pub(crate) fn relational(&self) -> (&[u8], &AnchoredRecordMembership) {
        (
            self.bytes
                .get(self.relational.clone())
                .expect("admitted Native region"),
            self.membership.membership(),
        )
    }
    pub(crate) fn world(&self) -> &[u8] {
        self.bytes
            .get(self.world.clone())
            .expect("admitted World region")
    }
    pub(crate) fn relational_read(
        &self,
    ) -> (
        worth_execution::ExecutionImmutableBytes,
        std::ops::Range<usize>,
        &AnchoredRecordReadMembership,
    ) {
        (
            self.bytes.clone(),
            self.relational.clone(),
            &self.membership,
        )
    }
    pub(crate) fn world_region(
        &self,
    ) -> (
        worth_execution::ExecutionImmutableBytes,
        std::ops::Range<usize>,
    ) {
        (self.bytes.clone(), self.world.clone())
    }
    pub(crate) fn forks(&self) -> &[u8] {
        self.bytes
            .get(self.forks.clone())
            .expect("admitted fork section")
    }
    pub(crate) fn branch_custody(&self) -> &[u8] {
        self.bytes
            .get(self.branch_custody.clone())
            .expect("admitted custody section")
    }

    pub(crate) fn signal_region(
        &self,
    ) -> (
        worth_execution::ExecutionImmutableBytes,
        std::ops::Range<usize>,
    ) {
        (self.bytes.clone(), self.signal.clone())
    }
    #[cfg(test)]
    pub(crate) fn generation(&self) -> u64 {
        self.membership.membership().version().generation()
    }
    pub(crate) fn version(&self) -> worth_store::physical_runtime::AnchoredRecordVersion {
        self.membership.membership().version()
    }
    pub(crate) fn members(&self) -> &[worth_store::physical_runtime::AnchoredRecordMemberLocator] {
        self.membership.membership().members()
    }
}

/// `native` is the Relational section in order, possibly in several parts, so
/// the frame is the one copy of a section its owner keeps unassembled.
pub(super) fn emit(
    native: &[&[u8]],
    world: &[u8],
    signal: &[u8],
    (forks, branch_custody): (&[u8], &[u8]),
    bytes: &mut Vec<u8>,
) {
    let native_len: usize = native.iter().map(|part| part.len()).sum();
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&HOME_CHECKPOINT_VERSION.get().to_le_bytes());
    bytes.extend_from_slice(&4_u16.to_le_bytes());
    for (family, length) in [
        (DurableOwnerFamily::Relational, native_len),
        (DurableOwnerFamily::World, world.len()),
        (DurableOwnerFamily::Signal, signal.len()),
        (
            DurableOwnerFamily::Query,
            QUERY_SECTION_HEADER_BYTES + forks.len() + branch_custody.len(),
        ),
    ] {
        bytes.extend_from_slice(&family.tag().to_le_bytes());
        bytes.extend_from_slice(&(length as u64).to_le_bytes());
    }
    for part in native {
        bytes.extend_from_slice(part);
    }
    bytes.extend_from_slice(world);
    bytes.extend_from_slice(signal);
    bytes.extend_from_slice(&(forks.len() as u64).to_le_bytes());
    bytes.extend_from_slice(forks);
    bytes.extend_from_slice(branch_custody);
}

pub(crate) struct HomeManifestSections<'a> {
    pub(crate) relational: &'a [u8],
    pub(crate) world: &'a [u8],
    pub(crate) signal: &'a [u8],
    pub(crate) forks: &'a [u8],
    #[cfg(test)]
    pub(crate) branch_custody: &'a [u8],
}
pub(crate) fn decode(bytes: &[u8]) -> Result<HomeManifestSections<'_>, HomeManifestDenial> {
    use HomeManifestDenial as Denial;
    if bytes.len() > 1 << 30 {
        return Err(Denial::SizeLimit);
    }
    let rest = bytes.strip_prefix(MAGIC).ok_or(Denial::Malformed)?;
    let (version, rest) = rest.split_first_chunk::<4>().ok_or(Denial::Malformed)?;
    let version = BoundaryProtocolVersion::try_new(u32::from_le_bytes(*version))
        .map_err(|_| Denial::InvalidVersion)?;
    BoundaryProtocolCompatibilityWindow::inclusive(
        HOME_CHECKPOINT_VERSION,
        HOME_CHECKPOINT_VERSION,
    )
    .admit(version)
    .map_err(Denial::UnsupportedVersion)?;
    let (count, rest) = rest.split_first_chunk::<2>().ok_or(Denial::Malformed)?;
    if u16::from_le_bytes(*count) != 4 {
        return Err(Denial::Malformed);
    }
    let (native, rest) = length(rest, DurableOwnerFamily::Relational)?;
    let (world, rest) = length(rest, DurableOwnerFamily::World)?;
    let (signal, rest) = length(rest, DurableOwnerFamily::Signal)?;
    let (query, payload) = length(rest, DurableOwnerFamily::Query)?;
    if native == 0
        || world == 0
        || signal == 0
        || query < QUERY_SECTION_HEADER_BYTES
        || native
            .checked_add(world)
            .and_then(|size| size.checked_add(signal))
            .and_then(|size| size.checked_add(query))
            != Some(payload.len())
    {
        return Err(Denial::Malformed);
    }
    let (relational, rest) = payload.split_at_checked(native).ok_or(Denial::Malformed)?;
    let (world, rest) = rest.split_at_checked(world).ok_or(Denial::Malformed)?;
    let (signal, query) = rest.split_at_checked(signal).ok_or(Denial::Malformed)?;
    let (forks_len, query) = query
        .split_first_chunk::<QUERY_SECTION_HEADER_BYTES>()
        .ok_or(Denial::Malformed)?;
    let forks_len =
        usize::try_from(u64::from_le_bytes(*forks_len)).map_err(|_| Denial::SizeLimit)?;
    let (forks, branch_custody) = query.split_at_checked(forks_len).ok_or(Denial::Malformed)?;
    if forks.is_empty() != branch_custody.is_empty() {
        return Err(Denial::Malformed);
    }
    Ok(HomeManifestSections {
        relational,
        world,
        signal,
        forks,
        #[cfg(test)]
        branch_custody,
    })
}
fn length(
    bytes: &[u8],
    expected: DurableOwnerFamily,
) -> Result<(usize, &[u8]), HomeManifestDenial> {
    use HomeManifestDenial as Denial;
    let (tag, rest) = bytes.split_first_chunk::<2>().ok_or(Denial::Malformed)?;
    let tag = u16::from_le_bytes(*tag);
    let family = DurableOwnerFamily::from_tag(tag).map_err(|_| Denial::UnknownOwner { tag })?;
    if family != expected {
        return Err(match family {
            DurableOwnerFamily::Relational
            | DurableOwnerFamily::World
            | DurableOwnerFamily::Signal
            | DurableOwnerFamily::Query => Denial::Malformed,
            family @ (DurableOwnerFamily::Bridge
            | DurableOwnerFamily::Dispatch
            | DurableOwnerFamily::Correction) => Denial::UnsupportedOwner(family),
        });
    }
    let (length, rest) = rest.split_first_chunk::<8>().ok_or(Denial::Malformed)?;
    let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| Denial::SizeLimit)?;
    Ok((length, rest))
}
