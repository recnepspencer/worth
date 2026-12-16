//! An installed plugin as the home keeps it: one keyed home record, which
//! no branch undo, checkout or fork rewinds, holding the manifest's
//! canonical bytes, its digest, the plugin's principal and where it stands.
//! Only governance commits write it, each with the grants and standing it
//! records, so no part of a plugin is ever kept anywhere else.
use worth_query_decl::{Declares, InlineBytes, Record, WorthProgram, WorthRecord};
use worth_query_host::{Derivation, Domain, GovernanceTx, PrincipalId, Value};

use super::manifest::{PluginId, PluginManifest, MAX_MANIFEST};
use crate::Error;

const INSTALLING: u64 = 0;
const ACTIVE: u64 = 1;
const SUSPENDED: u64 = 2;

/// One installed plugin. List it among the program's records.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(record = "worth.jobs.plugin", key(plugin))]
pub struct PluginRecord {
    plugin: InlineBytes<32>,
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
    /// revoked; it is never installed again.
    Suspended,
}

/// An installed plugin: its manifest, principal and standing.
#[derive(Clone, Debug)]
pub struct InstalledPlugin {
    manifest: PluginManifest,
    principal: PrincipalId,
    state: PluginState,
    workload: String,
}

impl InstalledPlugin {
    pub fn plugin_id(&self) -> &PluginId {
        self.manifest.plugin_id()
    }

    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    /// The principal its sessions, jobs and webhook admissions act as.
    pub fn principal(&self) -> PrincipalId {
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
pub(crate) fn key(id: &PluginId) -> Result<[Value; 1], Error> {
    let digest = id_digest(id).to_vec();
    Ok([Value::Bytes(worth_value::InlineBytes::try_new(digest)?)])
}

impl PluginRecord {
    pub(crate) fn installing(
        manifest: &PluginManifest,
        principal: PrincipalId,
    ) -> Result<Self, Error> {
        Ok(Self {
            plugin: InlineBytes::new(id_digest(manifest.plugin_id()))?,
            state: INSTALLING,
            digest: InlineBytes::new(manifest.digest())?,
            principal: InlineBytes::new(principal.to_le_bytes())?,
            manifest: InlineBytes::new(manifest.to_bytes().to_vec())?,
        })
    }

    pub(crate) fn state(&self) -> PluginState {
        match self.state {
            INSTALLING => PluginState::Installing,
            ACTIVE => PluginState::Active,
            _ => PluginState::Suspended,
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

    /// The plugin it records, its manifest decoded and validated again,
    /// whose workload is `workload`.
    pub(crate) fn installed(&self, workload: String) -> Result<InstalledPlugin, Error> {
        let principal: [u8; 16] = self
            .principal
            .as_bytes()
            .try_into()
            .map_err(|_| Error::ManifestRefused)?;
        Ok(InstalledPlugin {
            manifest: PluginManifest::decode(self.manifest.as_bytes())?,
            principal: PrincipalId::from_le_bytes(principal),
            state: self.state(),
            workload,
        })
    }
}

/// Plugin `id`'s record as governance transaction `g` reads it.
pub(crate) fn read<P: PluginProgram>(
    g: &mut GovernanceTx<'_, P>,
    id: &PluginId,
) -> Result<Option<PluginRecord>, Error> {
    Ok(g.record::<PluginRecord>(&key(id)?)?)
}
