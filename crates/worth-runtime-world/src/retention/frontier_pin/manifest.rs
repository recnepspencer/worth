//! The sealed whole-Home frontier a pin captures.
use worth_execution::{
    fill_admitted_framed_buffer, inspect_framed_envelope, ExecutionAllocationPolicy,
    ExecutionByteBuffer, FramedEnvelopeError, FramedEnvelopeSpec, FRAMED_ENVELOPE_HEADER_BYTES,
};
use worth_foundational::{facade::HomeIncarnation, Sha256Digest};

// Version 1 was an unframed frontier. Only the framed version is admitted.
pub const HOME_ROOT_MANIFEST_VERSION: u16 = 2;
const PAYLOAD_BYTES: usize = 8 + 8 + 4 * 16 + 32;
const FRAME: FramedEnvelopeSpec = FramedEnvelopeSpec {
    magic: *b"WRTHHRMF",
    supported_versions: &[HOME_ROOT_MANIFEST_VERSION as u32],
    max_payload_bytes: PAYLOAD_BYTES as u64,
};

/// One component's exact coordinate inside a published physical root: the
/// root generation and the component's durable head position in that root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhysicalRootPointer {
    root_generation: u64,
    position: u64,
}

impl PhysicalRootPointer {
    /// Recorded by the Home's physical retention owner from the pinned root.
    pub const fn from_retention_owner(root_generation: u64, position: u64) -> Self {
        Self {
            root_generation,
            position,
        }
    }
    pub const fn root_generation(self) -> u64 {
        self.root_generation
    }
    pub const fn position(self) -> u64 {
        self.position
    }
}

/// Fixed-size whole-Home frontier: Native, World, Signal, the persistent
/// product-name map and the installed program, sealed by one SHA-256 digest.
/// Resolving any product through this manifest uses the product map of this
/// exact frontier, never a newer one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeRootManifest {
    format_version: u16,
    home_incarnation: HomeIncarnation,
    frontier_sequence: u64,
    native_root: PhysicalRootPointer,
    world_root: PhysicalRootPointer,
    signal_root: PhysicalRootPointer,
    product_map_root: PhysicalRootPointer,
    installed_program_digest: [u8; 32],
    manifest_digest: [u8; 32],
}

/// The component coordinates one frontier capture observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomeFrontierComponents {
    pub native_root: PhysicalRootPointer,
    pub world_root: PhysicalRootPointer,
    pub signal_root: PhysicalRootPointer,
    pub product_map_root: PhysicalRootPointer,
}

impl HomeRootManifest {
    /// Seal a captured frontier. The digest covers every field above it.
    pub fn seal(
        home_incarnation: HomeIncarnation,
        frontier_sequence: u64,
        components: HomeFrontierComponents,
        installed_program_digest: [u8; 32],
    ) -> Self {
        let mut manifest = Self {
            format_version: HOME_ROOT_MANIFEST_VERSION,
            home_incarnation,
            frontier_sequence,
            native_root: components.native_root,
            world_root: components.world_root,
            signal_root: components.signal_root,
            product_map_root: components.product_map_root,
            installed_program_digest,
            manifest_digest: [0; 32],
        };
        manifest.manifest_digest = manifest.digest_fields();
        manifest
    }

    pub const fn format_version(&self) -> u16 {
        self.format_version
    }
    pub const fn home_incarnation(&self) -> HomeIncarnation {
        self.home_incarnation
    }
    pub const fn frontier_sequence(&self) -> u64 {
        self.frontier_sequence
    }
    pub const fn native_root(&self) -> PhysicalRootPointer {
        self.native_root
    }
    pub const fn world_root(&self) -> PhysicalRootPointer {
        self.world_root
    }
    pub const fn signal_root(&self) -> PhysicalRootPointer {
        self.signal_root
    }
    pub const fn product_map_root(&self) -> PhysicalRootPointer {
        self.product_map_root
    }
    pub const fn installed_program_digest(&self) -> [u8; 32] {
        self.installed_program_digest
    }
    pub const fn manifest_digest(&self) -> [u8; 32] {
        self.manifest_digest
    }

    /// Canonical versioned frame of the fixed-size frontier.
    pub fn encode(&self) -> Vec<u8> {
        // The synchronous retention port encodes a fixed-size frontier. Its
        // complete backing is reserved before the frame writer runs.
        let mut frame = ExecutionByteBuffer::allocate(
            FRAMED_ENVELOPE_HEADER_BYTES + PAYLOAD_BYTES,
            ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("the fixed-size frontier frame has a valid allocation");
        let payload = self.encode_fields();
        fill_admitted_framed_buffer(
            FRAME,
            self.format_version.into(),
            &mut frame,
            |sink| sink(&payload),
            |_| FramedEnvelopeError::Allocation,
        )
        .expect("the valid frontier frame fits its admitted backing");
        frame.bytes().to_vec()
    }

    /// Encode the manifest using the caller's execution backing.
    pub fn encode_with_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<worth_execution::ExecutionImmutableBytes, super::RetentionPortDenial> {
        let payload = self.encode_fields();
        worth_execution::encode_framed_bytes(
            FRAME,
            self.format_version.into(),
            request,
            |sink| sink(&payload),
            |cause| match cause {
                worth_execution::ExecutionRequestArrayDenial::Request(cause) => {
                    FramedEnvelopeError::Execution(cause)
                }
                worth_execution::ExecutionRequestArrayDenial::Allocation(_) => {
                    FramedEnvelopeError::Allocation
                }
            },
        )
        .map_err(|cause| match cause {
            FramedEnvelopeError::Execution(stop) => {
                super::RetentionPortDenial::RequestStopped(stop)
            }
            FramedEnvelopeError::Allocation => super::RetentionPortDenial::StorageUnavailable,
            _ => super::RetentionPortDenial::CorruptManifest,
        })
    }

    /// Decode the canonical frame and reject unsupported or damaged bytes.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (version, payload) =
            inspect_framed_envelope(FRAME, bytes, |_| Ok::<_, FramedEnvelopeError>(())).ok()?;
        let payload: &[u8; PAYLOAD_BYTES] = payload.try_into().ok()?;
        let u64_at = |at| u64::from_le_bytes(payload[at..at + 8].try_into().unwrap());
        let pointer = |at| PhysicalRootPointer::from_retention_owner(u64_at(at), u64_at(at + 8));
        Some(Self {
            format_version: version as u16,
            home_incarnation: HomeIncarnation::from_recorded(u64_at(0))?,
            frontier_sequence: u64_at(8),
            native_root: pointer(16),
            world_root: pointer(32),
            signal_root: pointer(48),
            product_map_root: pointer(64),
            installed_program_digest: payload[80..].try_into().unwrap(),
            manifest_digest: bytes[..FRAMED_ENVELOPE_HEADER_BYTES]
                .last_chunk::<32>()
                .copied()?,
        })
    }

    fn encode_fields(&self) -> [u8; PAYLOAD_BYTES] {
        let mut bytes = [0; PAYLOAD_BYTES];
        let coordinates = [
            self.home_incarnation.get(),
            self.frontier_sequence,
            self.native_root.root_generation(),
            self.native_root.position(),
            self.world_root.root_generation(),
            self.world_root.position(),
            self.signal_root.root_generation(),
            self.signal_root.position(),
            self.product_map_root.root_generation(),
            self.product_map_root.position(),
        ];
        for (field, value) in bytes[..80].chunks_exact_mut(8).zip(coordinates) {
            field.copy_from_slice(&value.to_le_bytes());
        }
        bytes[80..].copy_from_slice(&self.installed_program_digest);
        bytes
    }

    fn digest_fields(&self) -> [u8; 32] {
        let mut digest = Sha256Digest::default();
        digest.update(&self.encode_fields());
        digest.finish()
    }
}
