//! Installing, suspending and serving plugins. A plugin's standing lives in
//! three planes: the application home's governance (its principal, its
//! grants and its record, always changed together in one governance
//! commit), the identity home (its workload, which issues its tokens), and
//! the work it is handed (leases and admissions, which every commit fences
//! on its principal's standing). Each call moves the home first and the
//! identity home second, and each is idempotent: a call cut off between
//! the two homes is finished by calling it again, and a suspended plugin
//! never acts in the home again whatever the identity home still says.
use worth_query_decl::{Declares, Effect};
use worth_query_host::{Home, HomeWorkerBuilder};
use worth_sso::IdentityHome;

use super::manifest::{PluginAdmission, PluginId, PluginManifest};
use super::provision::{activate, audience, claim, grants_of, names, register, retire};
use super::record::{read, InstalledPlugin, PluginProgram, PluginState};
use super::session::PluginSession;
use crate::{
    Error, JobDispatch, JobHost, JobProgram, LeasedJob, WebhookAdmission, WebhookConfig,
    WebhookMount, WebhookProgram, WebhookVerifier, WorthJob, WorthWebhook, WorthWebhookIngress,
};

/// Installs, suspends and inspects the plugins of a home.
pub struct PluginHost;

impl PluginHost {
    /// The audience the workload tokens of every plugin installed in
    /// `home` name: what an integration front door's authenticator admits.
    pub fn audience<P>(home: &Home<P>) -> String {
        audience(home)
    }

    /// Installs `manifest` in `home`: claims its id with its record, then
    /// enrolls its workload in `idp`, then, in one governance commit,
    /// activates its principal with its manifest's grants, every right
    /// that only discloses bound to its purpose, and marks it active.
    /// Installing the same manifest again finishes an install cut off
    /// between the homes, or answers the installed plugin and changes
    /// nothing; another manifest for the same id, or a workload registered
    /// otherwise under its name, is refused with [`Error::PluginConflict`],
    /// and a suspended plugin or a revoked workload with
    /// [`Error::PluginInactive`]. An install a suspension overtook retires
    /// the workload it enrolled before it is refused.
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
        // A suspension that raced the install revoked no workload yet:
        // the one just registered is retired before the refusal.
        if let Err(error) = activate(home, &manifest, &names) {
            if matches!(error, Error::PluginInactive) {
                retire(idp, &names)?;
            }
            return Err(error);
        }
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
        retire(idp, &names)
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
    /// [`JobHost::serve`] does, for its own principal alone: a job of the
    /// lane whose agent is another ends refused, never leased. Refused
    /// with [`Error::UndeclaredRoute`] unless its manifest declares `J`'s
    /// lane, purpose and admission, and with [`Error::PluginInactive`]
    /// unless it is active.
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
        jobs.serve_for::<J>(worker, Some(installed.principal()), deliver)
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
