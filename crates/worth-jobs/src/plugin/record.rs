//! Slot zero holds current standing. Positive slots are audit events that
//! no branch undo, checkout or fork rewinds, holding the manifest's
//! canonical bytes, its digest, the plugin's principal and where it stands.
//! Only governance commits write it, each with the grants and standing it
//! records, so no part of a plugin is ever kept anywhere else.
use worth_id::Domain;
use worth_query_decl::{
    Declares, Derivation, EntityId, InlineBytes, Record, Timestamp, Value, WorthProgram,
    WorthRecord,
};
use worth_query_host::{GovernanceTx, HomeId};

use super::manifest::{PluginId, VerifiedPluginManifest, MAX_MANIFEST};
use super::provision::workload_name;
use crate::Error;

const INSTALLING: u64 = 0;
const ACTIVE: u64 = 1;
const SUSPENDED: u64 = 2;

/// One installed plugin. List it among the program's records.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(name = "worth.jobs.plugin", key(plugin, slot), access = "owned")]
pub struct PluginRecord {
    plugin: InlineBytes<32>,
    slot: u64,
    sequence: u64,
    generation: u64,
    changed: i64,
    publisher: InlineBytes<32>,
    signature: InlineBytes<4096>,
    recovery: InlineBytes<4096>,
    state: u64,
    digest: InlineBytes<32>,
    principal: InlineBytes<16>,
    manifest: InlineBytes<MAX_MANIFEST>,
}

/// A program that installs plugins.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not install plugins",
    note = "list `worth_jobs::PluginRecord` among the program's records"
)]
// v2-guard: law-trait
pub trait PluginProgram:
    WorthProgram + Declares<Record, PluginRecord> + Send + Sync + 'static
{
}

impl<P> PluginProgram for P where
    P: WorthProgram + Declares<Record, PluginRecord> + Send + Sync + 'static
{
}

/// Where an installed plugin stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginState {
    /// Its id is claimed for its manifest; it holds no grant and its
    /// principal is not active yet.
    Installing,
    /// Its principal is active and holds its manifest's grants.
    Active,
    /// Its principal is deactivated, its grants revoked and its workload
    /// revoked. Recovery requires a new publisher authorization.
    Suspended,
}

/// An installed plugin: its manifest, principal and standing.
#[derive(Clone, Debug)]
pub struct InstalledPlugin {
    manifest: VerifiedPluginManifest,
    principal: EntityId,
    state: PluginState,
    workload: String,
    pub(super) generation: u64,
    sequence: u64,
    changed: Timestamp,
    recovery: Vec<u8>,
}

impl InstalledPlugin {
    /// One-based transition number, also the key for PluginHost::audit.
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn changed_at(&self) -> Timestamp {
        self.changed
    }

    /// Publisher authorization retained on a recovered generation.
    pub fn recovery_signature(&self) -> &[u8] {
        &self.recovery
    }

    pub fn plugin_id(&self) -> &PluginId {
        self.manifest.plugin_id()
    }

    pub fn manifest(&self) -> &VerifiedPluginManifest {
        &self.manifest
    }

    /// The principal its sessions, jobs and webhook admissions act as.
    pub fn principal(&self) -> EntityId {
        self.principal
    }

    pub fn state(&self) -> PluginState {
        self.state
    }

    /// Its workload's name in the identity home: the client id its token
    /// requests assert.
    pub fn workload(&self) -> &str {
        &self.workload
    }
}

/// The digest of plugin id `id`, which keys its record.
fn id_digest(id: &PluginId) -> [u8; 32] {
    Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.plugin_id\0")
        .fixed(id.as_str().as_bytes())
        .finish()
}

/// The key of plugin `id`'s record.
pub(crate) fn key(id: &PluginId, slot: u64) -> Result<[Value; 2], Error> {
    let digest = id_digest(id).to_vec();
    Ok([
        Value::Bytes(worth_value::RawBytes::try_new(digest)?),
        Value::UInt(slot),
    ])
}

impl PluginRecord {
    pub(crate) fn installing(
        manifest: &VerifiedPluginManifest,
        principal: EntityId,
        generation: u64,
        sequence: u64,
        recovery: &[u8],
    ) -> Result<Self, Error> {
        let (publisher, signature) = (&manifest.publisher, &manifest.signature);
        Ok(Self {
            generation,
            sequence,
            slot: 0,
            changed: 0,
            publisher: InlineBytes::new(*publisher)?,
            signature: InlineBytes::new(signature.clone())?,
            recovery: InlineBytes::new(recovery.to_vec())?,
            plugin: InlineBytes::new(id_digest(manifest.plugin_id()))?,
            state: INSTALLING,
            digest: InlineBytes::new(manifest.digest())?,
            principal: InlineBytes::new(principal.to_le_bytes())?,
            manifest: InlineBytes::new(manifest.to_bytes().to_vec())?,
        })
    }

    pub(super) fn save<P: PluginProgram>(
        mut self,
        g: &mut GovernanceTx<'_, P>,
    ) -> Result<(), Error> {
        self.sequence = self.sequence.checked_add(1).ok_or(Error::PluginConflict)?;
        self.changed = g.now()?.unix_micros();
        g.put_record(self.clone())?;
        self.slot = self.sequence;
        Ok(g.put_record(self)?)
    }

    pub(super) fn is_current(&self) -> bool {
        self.slot == 0
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn publisher(&self) -> &[u8] {
        self.publisher.as_bytes()
    }

    pub(crate) fn state(&self) -> Result<PluginState, Error> {
        match self.state {
            INSTALLING => Ok(PluginState::Installing),
            ACTIVE => Ok(PluginState::Active),
            SUSPENDED => Ok(PluginState::Suspended),
            _ => Err(Error::Corrupt),
        }
    }

    pub(crate) fn set(&mut self, state: PluginState) {
        self.state = match state {
            PluginState::Installing => INSTALLING,
            PluginState::Active => ACTIVE,
            PluginState::Suspended => SUSPENDED,
        };
    }

    /// Whether it records the manifest whose digest is `digest`.
    pub(crate) fn records(&self, digest: [u8; 32]) -> bool {
        self.digest.as_bytes() == digest
    }

    /// Decode a committed manifest and restore its publisher evidence.
    pub(crate) fn installed(&self, home: HomeId) -> Result<InstalledPlugin, Error> {
        let principal: [u8; 16] = self
            .principal
            .as_bytes()
            .try_into()
            .map_err(|_| Error::ManifestRefused)?;
        let manifest = crate::PluginManifest::decode(self.manifest.as_bytes())?;
        let publisher = self
            .publisher()
            .try_into()
            .map_err(|_| Error::ManifestRefused)?;
        let manifest = VerifiedPluginManifest {
            manifest,
            publisher,
            signature: self.signature.as_bytes().to_vec(),
        };
        let workload = workload_name(home, manifest.plugin_id(), self.generation);
        Ok(InstalledPlugin {
            generation: self.generation,
            sequence: self.sequence,
            changed: Timestamp::from_unix_micros(self.changed),
            recovery: self.recovery.as_bytes().to_vec(),
            manifest,
            principal: EntityId::from_le_bytes(principal),
            state: self.state()?,
            workload,
        })
    }
}

/// Plugin `id`'s record as governance transaction `g` reads it.
pub(crate) fn read<P: PluginProgram>(
    g: &mut GovernanceTx<'_, P>,
    id: &PluginId,
) -> Result<Option<PluginRecord>, Error> {
    Ok(g.record::<PluginRecord>(&key(id, 0)?)?)
}
