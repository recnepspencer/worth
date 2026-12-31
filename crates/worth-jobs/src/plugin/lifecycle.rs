//! The governance commit fences a generation before any identity work.
//! A durable Installing record is the retry point between the two homes.
//! No generation ever uses another's principal, workload or grants.
use worth_query_decl::{EntityId, Rights};
use worth_query_host::{GovernanceTx, Grant, GrantTarget, Home};
use worth_query_ops::OpsGovernanceTxExt;
use worth_sso::{HybridSigningKey, HybridVerifyingKey, IdentityHome};

use super::provision::{grants_of, names, register, retire, Names};
use super::record::{key, read};
use crate::{
    Error, InstalledPlugin, PluginHost, PluginId, PluginProgram, PluginRecord, PluginState,
    VerifiedPluginManifest,
};

const RECOVER: &[u8] = b"worth.jobs.plugin_recovery.v1\0";

impl InstalledPlugin {
    fn challenge(&self) -> Vec<u8> {
        // Workloads bind the complete home id, plugin id and generation.
        [
            self.workload().as_bytes(),
            &self.sequence().to_le_bytes(),
            &self.manifest().digest(),
        ]
        .concat()
    }

    /// Authorize only this suspension. The host checks the publisher pinned at install.
    pub fn sign_recovery(&self, publisher: &HybridSigningKey) -> Result<Vec<u8>, Error> {
        if self.state() != PluginState::Suspended {
            return Err(Error::PluginInactive);
        }
        Ok(publisher.sign_in_domain(RECOVER, &self.challenge())?)
    }
}

impl PluginHost {
    /// Install a verified manifest under the host's chosen trust root.
    /// Repeating the same install finishes an interrupted provisioning.
    pub fn install<P: PluginProgram>(
        home: &Home<P>,
        idp: &IdentityHome,
        manifest: VerifiedPluginManifest,
    ) -> Result<InstalledPlugin, Error> {
        let id = manifest.plugin_id();
        let (pending, _) = home.govern(|g| {
            if let Some(record) = read(g, id)? {
                if !record.records(manifest.digest()) {
                    return Err(Error::PluginConflict);
                }
                require_publisher(&record, &manifest)?;
                return record.installed(g.home_id());
            }
            claim(home, g, &manifest, 1, 0, &[])
        })?;
        finish(home, idp, pending)
    }

    /// Replace an active version under the same publisher. An upgrade
    /// cannot unsuspend a plugin or change the identity it targets.
    pub fn upgrade<P: PluginProgram>(
        home: &Home<P>,
        idp: &IdentityHome,
        id: &PluginId,
        manifest: VerifiedPluginManifest,
    ) -> Result<InstalledPlugin, Error> {
        let (pending, _) = home.govern(|g| {
            let record = read(g, id)?.ok_or(Error::UnknownPlugin)?;
            require_publisher(&record, &manifest)?;
            let old = record.installed(g.home_id())?;
            if old.state() != PluginState::Active {
                return Err(Error::PluginInactive);
            }
            if manifest.plugin_id() != id || manifest.version() <= old.manifest().version() {
                return Err(Error::PluginConflict);
            }
            disable(home, g, &old)?;
            replace(home, g, &old, &manifest, &[])
        })?;
        finish(home, idp, pending)
    }

    /// Re-enroll a suspended plugin on fresh authority with a publisher
    /// signature over exactly this home's suspension.
    pub fn recover<P: PluginProgram>(
        home: &Home<P>,
        idp: &IdentityHome,
        id: &PluginId,
        publisher: &HybridVerifyingKey,
        signature: &[u8],
    ) -> Result<InstalledPlugin, Error> {
        let (pending, _) = home.govern(|g| {
            let record = read(g, id)?.ok_or(Error::UnknownPlugin)?;
            if record.publisher() != publisher.key_id().to_bytes() {
                return Err(Error::ManifestRefused);
            }
            let old = record.installed(g.home_id())?;
            if old.state() != PluginState::Suspended {
                return Err(Error::PluginInactive);
            }
            publisher
                .verify_in_domain(RECOVER, &old.challenge(), signature)
                .map_err(|_| Error::ManifestRefused)?;
            replace(home, g, &old, old.manifest(), signature)
        })?;
        finish(home, idp, pending)
    }

    /// Finish a claim interrupted between the application and identity homes.
    pub fn resume<P: PluginProgram>(
        home: &Home<P>,
        idp: &IdentityHome,
        id: &PluginId,
    ) -> Result<InstalledPlugin, Error> {
        finish(home, idp, Self::installed(home, id)?)
    }

    /// Fence sessions, jobs and grants in one commit, then retire the workload.
    /// Repeating suspension finishes an interrupted retirement.
    pub fn suspend<P: PluginProgram>(
        home: &Home<P>,
        idp: &IdentityHome,
        id: &PluginId,
    ) -> Result<(), Error> {
        let (generation, _) = home.govern(|g| {
            let mut record = read(g, id)?.ok_or(Error::UnknownPlugin)?;
            let generation = record.generation();
            if record.state()? != PluginState::Suspended {
                let installed = record.installed(g.home_id())?;
                disable(home, g, &installed)?;
                record.set(PluginState::Suspended);
                record.save(g)?;
            }
            Ok::<_, Error>(generation)
        })?;
        retire(idp, &names(home, id, generation))?;
        retire_previous(home, idp, id, generation)
    }

    /// Read a single immutable transition (1 through the current sequence).
    pub fn audit<P: PluginProgram>(
        home: &Home<P>,
        id: &PluginId,
        sequence: u64,
    ) -> Result<Option<InstalledPlugin>, Error> {
        if sequence == 0 {
            return Ok(None);
        }
        home.govern_read(|g| {
            g.record::<PluginRecord>(&key(id, sequence)?)?
                .map(|r| r.installed(g.home_id()))
                .transpose()
        })
    }
}

/// Forks copy branch grants only at creation. Move those copies before
/// identity work so another suspension during Installing preserves them.
/// The inactive principal cannot use them until activation.
fn replace<P: PluginProgram>(
    home: &Home<P>,
    g: &mut GovernanceTx<'_, P>,
    old: &InstalledPlugin,
    manifest: &VerifiedPluginManifest,
    recovery: &[u8],
) -> Result<InstalledPlugin, Error> {
    let generation = old.generation.checked_add(1).ok_or(Error::PluginConflict)?;
    let pending = claim(home, g, manifest, generation, old.sequence(), recovery)?;
    let prior = grants_of(old.manifest(), old.principal());
    let next = grants_of(manifest, pending.principal());
    for held in g.grants_held_by(old.principal())? {
        let GrantTarget::Branch(branch) = held.target() else {
            continue;
        };
        let Some(source) = prior.iter().find(|grant| {
            grant.id() == held.id() && matches!(grant.target(), GrantTarget::Branch(_))
        }) else {
            continue;
        };
        if source.target() == held.target() || !g.is_feature(branch)? {
            continue;
        }
        g.revoke(held.target(), held.id())?;
        // Never turn a denial, delegation or conditional grant into an install's own.
        if held != narrowed(source, old.principal(), held.rights(), held.target()) {
            continue;
        }
        let half = |grant: &&Grant| {
            grant.target() == source.target()
                && grant.purpose().is_some() == source.purpose().is_some()
        };
        let Some(replacement) = next.iter().find(half) else {
            continue;
        };
        let rights = held
            .rights()
            .intersect(source.rights())
            .intersect(replacement.rights());
        if !rights.is_empty() {
            let principal = pending.principal();
            g.grant(&narrowed(replacement, principal, rights, held.target()))?;
        }
    }
    Ok(pending)
}

/// Install grant `of` as `principal` holds it on a feature: its `rights`
/// there, for the same purpose.
fn narrowed(of: &Grant, principal: EntityId, rights: Rights, target: GrantTarget) -> Grant {
    let allow = Grant::allow(of.id(), principal, rights, target);
    match of.purpose() {
        Some(purpose) => allow.for_purpose(purpose),
        None => allow,
    }
}

fn require_publisher(
    record: &PluginRecord,
    manifest: &VerifiedPluginManifest,
) -> Result<(), Error> {
    let publisher = &manifest.publisher;
    if record.publisher() != publisher {
        return Err(Error::ManifestRefused);
    }
    Ok(())
}

fn claim<P: PluginProgram>(
    home: &Home<P>,
    g: &mut GovernanceTx<'_, P>,
    manifest: &VerifiedPluginManifest,
    generation: u64,
    sequence: u64,
    recovery: &[u8],
) -> Result<InstalledPlugin, Error> {
    let principal = g.set_principal(&names(home, manifest.plugin_id(), generation).key, false)?;
    let record = PluginRecord::installing(manifest, principal, generation, sequence, recovery)?;
    let pending = record.installed(g.home_id())?;
    record.save(g)?;
    Ok(pending)
}

fn disable<P: PluginProgram>(
    home: &Home<P>,
    g: &mut GovernanceTx<'_, P>,
    old: &InstalledPlugin,
) -> Result<(), Error> {
    if old.state() == PluginState::Active {
        for grant in grants_of(old.manifest(), old.principal()) {
            g.revoke(grant.target(), grant.id())?;
        }
    }
    g.set_principal(&names(home, old.plugin_id(), old.generation).key, false)?;
    Ok(())
}

fn retire_previous<P: worth_query_decl::lowering::ProgramScope>(
    home: &Home<P>,
    idp: &IdentityHome,
    id: &PluginId,
    generation: u64,
) -> Result<(), Error> {
    if generation > 1 {
        retire(idp, &names(home, id, generation - 1))?;
    }
    Ok(())
}

fn finish<P: PluginProgram>(
    home: &Home<P>,
    idp: &IdentityHome,
    pending: InstalledPlugin,
) -> Result<InstalledPlugin, Error> {
    match pending.state() {
        PluginState::Active => return Ok(pending),
        PluginState::Suspended => return Err(Error::PluginInactive),
        PluginState::Installing => {}
    }
    let id = pending.plugin_id();
    let generation = pending.generation;
    let current = names(home, id, generation);
    retire_previous(home, idp, id, generation)?;
    register(idp, pending.manifest(), &current)?;
    if let Err(error) = activate(home, pending.manifest(), &current, generation) {
        if matches!(error, Error::PluginInactive | Error::PluginConflict) {
            retire(idp, &current)?;
        }
        return Err(error);
    }
    let installed = PluginHost::installed(home, id)?;
    if installed.generation != generation || installed.state() != PluginState::Active {
        return Err(Error::PluginInactive);
    }
    Ok(installed)
}

/// Activates the principal of a plugin still installing `manifest`, with
/// its grants, and marks it active, in one governance commit.
fn activate<P: PluginProgram>(
    home: &Home<P>,
    manifest: &VerifiedPluginManifest,
    names: &Names,
    generation: u64,
) -> Result<(), Error> {
    home.govern(|g| {
        let mut record = read(g, manifest.plugin_id())?.ok_or(Error::UnknownPlugin)?;
        match record.state()? {
            _ if record.generation() != generation || !record.records(manifest.digest()) => {
                return Err(Error::PluginConflict)
            }
            PluginState::Suspended => return Err(Error::PluginInactive),
            PluginState::Active => return Ok(()),
            PluginState::Installing => {}
        }
        let principal = g.set_principal(&names.key, true)?;
        for grant in grants_of(manifest, principal) {
            g.grant(&grant)?;
        }
        record.set(PluginState::Active);
        record.save(g)
    })
    .map(|(answer, _)| answer)
}
