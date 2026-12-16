//! Installing, suspending and serving plugins. A plugin's standing lives in
//! three planes: the application home's governance (its principal, its
//! grants and its record, always changed together in one governance
//! commit), the identity home (its workload, which issues its tokens), and
//! the work it is handed (leases and admissions, which every commit fences
//! on its principal's standing). Each call moves the home first and the
//! identity home second, and each is idempotent: a call cut off between
//! the two homes is finished by calling it again, and a suspended plugin
//! never acts in the home again whatever the identity home still says.
use std::time::Duration;

use worth_query_decl::{Declares, Effect};
use worth_query_host::{Ability, EntityId, Grant, GrantTarget, Home, HomeWorkerBuilder, Rights};
use worth_sso::{IdentityHome, WorkloadKind, WorkloadSpec};

use super::manifest::{GrantSpec, PluginAdmission, PluginId, PluginManifest};
use super::record::{read, InstalledPlugin, PluginProgram, PluginRecord, PluginState};
use super::session::PluginSession;
use crate::intake_records::hex;
use crate::{
    Error, JobDispatch, JobHost, JobProgram, LeasedJob, WebhookAdmission, WebhookConfig,
    WebhookMount, WebhookProgram, WebhookVerifier, WorthJob, WorthWebhook, WorthWebhookIngress,
};

/// The rights that disclose a row, which a plugin holds for its purpose.
const DISCLOSES: Rights = Rights::NONE
    .with(Ability::Read)
    .with(Ability::ReadSensitive)
    .with(Ability::Reveal);

/// How long each of a plugin's workload tokens lives.
const TOKEN_TTL: Duration = Duration::from_secs(300);

/// Installs, suspends and inspects the plugins of a home.
pub struct PluginHost;

/// Where a plugin's identity lives in both homes: its workload's name in
/// the identity home, `plugin.<id>.<home>`, and the directory key that
/// names its principal in every home, `worth:workload:<workload>`.
struct Names {
    workload: String,
    key: Vec<u8>,
    audience: String,
}

fn names<P>(home: &Home<P>, id: &PluginId) -> Names {
    let home_id = home.home_id().to_bytes();
    let tag = hex(home_id.get(..4).unwrap_or_default());
    let workload = format!("plugin.{}.{tag}", id.as_str());
    Names {
        key: format!("worth:workload:{workload}").into_bytes(),
        audience: format!("worth.home.{}", hex(&home_id)),
        workload,
    }
}

/// The grants plugin `manifest` holds once active, one per entry. The
/// platform authorizes a write for no purpose, and a write reads what it
/// writes, so only a grant that discloses rows and writes none is bound to
/// the plugin's purpose; a branch's lifecycle rights open no row.
fn grants_of<P>(home: &Home<P>, manifest: &PluginManifest, principal: EntityId) -> Vec<Grant> {
    let g = home.governance();
    let id = manifest.plugin_id().as_str();
    let grant = |(i, spec): (usize, &GrantSpec)| {
        let label = format!("worth.jobs.plugin\0{id}\0{i}");
        let allow = Grant::allow(
            g.grant_id(label.as_bytes()),
            principal,
            spec.rights,
            spec.target,
        );
        let data = !matches!(spec.target, GrantTarget::Branch(_));
        match data && DISCLOSES.covers(spec.rights) {
            true => allow.for_purpose(manifest.purpose()),
            false => allow,
        }
    };
    manifest.grants().iter().enumerate().map(grant).collect()
}

/// Registers `manifest`'s workload in `idp`. A name already taken is this
/// install's own, registered by a call cut off before the home activated
/// it: the record claimed the id for this manifest first, and the name
/// carries the home's tag.
fn register(idp: &IdentityHome, manifest: &PluginManifest, names: &Names) -> Result<(), Error> {
    let spec = WorkloadSpec::new(
        &names.workload,
        WorkloadKind::Plugin,
        manifest.verifying_key().clone(),
        manifest.purpose(),
        &names.audience,
        TOKEN_TTL,
    )?;
    match idp.register_workload(spec) {
        Ok(registered) if *registered.principal_key != *names.key => Err(Error::PluginConflict),
        Ok(_) | Err(worth_sso::Error::WorkloadRefused) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Claims `manifest`'s id with an installing record, unless a record of
/// it stands; answers the state its record is in.
fn claim<P: PluginProgram>(
    home: &Home<P>,
    manifest: &PluginManifest,
    names: &Names,
) -> Result<PluginState, Error> {
    home.govern(|g| {
        let principal = g.principal_id(&names.key);
        match read(g, manifest.plugin_id())? {
            None => {
                g.put_record(PluginRecord::installing(manifest, principal)?)?;
                Ok(PluginState::Installing)
            }
            Some(record) if !record.records(manifest.digest()) => Err(Error::PluginConflict),
            Some(record) => Ok(record.state()),
        }
    })
}

/// Activates the principal of a plugin still installing `manifest`, with
/// its grants, and marks it active, in one governance commit.
fn activate<P: PluginProgram>(
    home: &Home<P>,
    manifest: &PluginManifest,
    names: &Names,
) -> Result<(), Error> {
    home.govern(|g| {
        let mut record = read(g, manifest.plugin_id())?.ok_or(Error::UnknownPlugin)?;
        match record.state() {
            _ if !record.records(manifest.digest()) => return Err(Error::PluginConflict),
            PluginState::Suspended => return Err(Error::PluginInactive),
            PluginState::Active => return Ok(()),
            PluginState::Installing => {}
        }
        let principal = g.set_principal(&names.key, true)?;
        for grant in grants_of(home, manifest, principal) {
            g.grant(&grant)?;
        }
        record.set(PluginState::Active);
        Ok(g.put_record(record)?)
    })
}

impl PluginHost {
    /// Installs `manifest` in `home`: claims its id with its record, then
    /// registers its workload in `idp`, then, in one governance commit,
    /// activates its principal with its manifest's grants, those that only
    /// read rows bound to its purpose, and marks it active. Installing the
    /// same manifest again finishes an install cut off between the homes,
    /// or answers the installed plugin and changes nothing; another
    /// manifest for the same id is refused with [`Error::PluginConflict`],
    /// and a suspended plugin with [`Error::PluginInactive`].
    pub fn install<P: PluginProgram>(
        home: &Home<P>,
        idp: &IdentityHome,
        manifest: PluginManifest,
    ) -> Result<InstalledPlugin, Error> {
        let (id, names) = (
            manifest.plugin_id().clone(),
            names(home, manifest.plugin_id()),
        );
        match claim(home, &manifest, &names)? {
            PluginState::Suspended => return Err(Error::PluginInactive),
            PluginState::Active => return Self::installed(home, &id),
            PluginState::Installing => {}
        }
        register(idp, &manifest, &names)?;
        activate(home, &manifest, &names)?;
        Self::installed(home, &id)
    }

    /// The one-call kill switch: in one governance commit, deactivates
    /// plugin `id`'s principal, revokes every grant its manifest installed
    /// and marks it suspended; then revokes its workload in `idp`, ending
    /// every token family it holds. From that commit on no lease is issued
    /// to it, no result or webhook it admits lands and no session of it
    /// reads, while other plugins go on. Suspending it again finishes a
    /// suspension cut off before the identity home and changes nothing
    /// else.
    pub fn suspend<P: PluginProgram>(
        home: &Home<P>,
        idp: &IdentityHome,
        id: &PluginId,
    ) -> Result<(), Error> {
        let names = names(home, id);
        let installed = Self::record(home, id)?.ok_or(Error::UnknownPlugin)?;
        let grants = grants_of(home, installed.manifest(), installed.principal());
        home.govern(|g| {
            let mut record = read(g, id)?.ok_or(Error::UnknownPlugin)?;
            match record.state() {
                PluginState::Suspended => return Ok(()),
                PluginState::Active => {
                    for grant in &grants {
                        g.revoke(grant.target(), grant.id())?;
                    }
                }
                PluginState::Installing => {}
            }
            g.set_principal(&names.key, false)?;
            record.set(PluginState::Suspended);
            Ok::<_, Error>(g.put_record(record)?)
        })?;
        // A workload never registered has no token to revoke.
        match idp.revoke_workload(&names.workload) {
            Ok(()) | Err(worth_sso::Error::ClientRefused) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// Plugin `id` as its record stands, if it was ever installed.
    pub fn record<P: PluginProgram>(
        home: &Home<P>,
        id: &PluginId,
    ) -> Result<Option<InstalledPlugin>, Error> {
        let workload = names(home, id).workload;
        home.govern(|g| {
            let record = read(g, id)?;
            record.map(|r| r.installed(workload.clone())).transpose()
        })
    }

    fn installed<P: PluginProgram>(
        home: &Home<P>,
        id: &PluginId,
    ) -> Result<InstalledPlugin, Error> {
        Self::record(home, id)?.ok_or(Error::UnknownPlugin)
    }

    /// A session as active plugin `id`'s principal, acting for its purpose
    /// and nothing else; refused with [`Error::PluginInactive`] unless it
    /// is active.
    pub fn open_session<P: PluginProgram>(
        home: &Home<P>,
        id: &PluginId,
    ) -> Result<PluginSession<P>, Error> {
        let workload = names(home, id).workload;
        let installed = home.govern(|g| {
            let record = read(g, id)?.ok_or(Error::UnknownPlugin)?;
            let installed = record.installed(workload.clone())?;
            if record.state() != PluginState::Active {
                return Err(Error::PluginInactive);
            }
            g.require_principal_active(installed.principal())?;
            Ok(installed)
        })?;
        let session = home.session(installed.principal())?;
        Ok(PluginSession::new(
            session.with_purpose(Some(installed.manifest().purpose())),
        ))
    }

    /// Serves jobs of kind `J` to `plugin` on `worker`, as
    /// [`JobHost::serve`] does; refused with [`Error::UndeclaredRoute`]
    /// unless its manifest declares `J`'s lane, purpose and admission, and
    /// with [`Error::PluginInactive`] unless it is active.
    pub fn serve_jobs<'a, P, J: WorthJob>(
        jobs: &JobHost<P>,
        plugin: &PluginId,
        worker: HomeWorkerBuilder<'a, P>,
        deliver: impl Fn(LeasedJob<J>) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Result<HomeWorkerBuilder<'a, P>, Error>
    where
        P: JobProgram + PluginProgram + Declares<Effect, JobDispatch<J>>,
    {
        let installed = Self::active(jobs.home(), plugin)?;
        let m = installed.manifest();
        let declared = m.effects().contains(&(J::DESTINATION, J::OPERATION))
            && m.purpose() == J::PURPOSE
            && *m.admission() == PluginAdmission::of(J::ADMISSION);
        if !declared {
            return Err(Error::UndeclaredRoute);
        }
        jobs.serve::<J>(worker, deliver)
    }

    /// Mounts provider `H` on `ingress` with `plugin` as its integration
    /// principal, as [`WorthWebhookIngress::mount`] does; refused with
    /// [`Error::UndeclaredRoute`] unless its manifest declares the
    /// provider, its lane, purpose and admission and `config` names the
    /// plugin's principal, and with [`Error::PluginInactive`] unless it is
    /// active.
    pub fn mount_webhook<P, H: WorthWebhook, V: WebhookVerifier>(
        ingress: &WorthWebhookIngress<P>,
        plugin: &PluginId,
        config: WebhookConfig<V>,
        admission: WebhookAdmission<P, H>,
    ) -> Result<WebhookMount<P, H, V>, Error>
    where
        P: WebhookProgram + PluginProgram,
    {
        let installed = Self::active(ingress.home(), plugin)?;
        let m = installed.manifest();
        let owns = m.webhooks().iter().any(|w| {
            (w.provider.as_str(), w.destination, w.operation)
                == (H::PROVIDER, H::DESTINATION, H::OPERATION)
        });
        let declared = owns
            && m.purpose() == H::PURPOSE
            && *m.admission() == PluginAdmission::of(H::ADMISSION)
            && config.integration_principal == installed.principal();
        if !declared {
            return Err(Error::UndeclaredRoute);
        }
        ingress.mount(config, admission)
    }

    fn active<P: PluginProgram>(home: &Home<P>, id: &PluginId) -> Result<InstalledPlugin, Error> {
        let installed = Self::installed(home, id)?;
        match installed.state() {
            PluginState::Active => Ok(installed),
            PluginState::Installing | PluginState::Suspended => Err(Error::PluginInactive),
        }
    }
}
