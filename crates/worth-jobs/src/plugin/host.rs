//! Plugin inspection and route binding. Lifecycle changes live in lifecycle.rs.
use std::num::NonZeroU8;

use worth_query_decl::lowering::{Declares, Effect};
use worth_query_host::{GovernanceTx, Home, Precondition};
use worth_query_open::IsolatedHome;
use worth_query_ops::{HomeWorkerBuilder, OpsGovernanceTxExt};

use super::manifest::{PluginAdmission, PluginId};
use super::provision::audience;
use super::record::{read, InstalledPlugin, PluginProgram, PluginRecord, PluginState};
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

    /// Plugin `id` as its record stands, if it was ever installed.
    pub fn record<P: PluginProgram>(
        home: &Home<P>,
        id: &PluginId,
    ) -> Result<Option<InstalledPlugin>, Error> {
        home.govern(|g| {
            let record = read(g, id)?;
            record.map(|r| r.installed(g.home_id())).transpose()
        })
        .map(|(answer, _)| answer)
    }

    /// Visits each current installation once on one read-only snapshot of
    /// the owner's home, including installing and suspended plugins.
    /// Each scan page holds at most `page_size` records, including audit
    /// events. Only current records reach `visit`, in unspecified order.
    ///
    /// Publish a catalog only after success, since a later read can fail
    /// after earlier visits. Inspection grants no authority to act as a
    /// plugin. Use [`Self::open_session`] to check active standing.
    pub fn visit_installations<P: PluginProgram>(
        home: &Home<P>,
        page_size: NonZeroU8,
        visit: impl FnMut(InstalledPlugin),
    ) -> Result<(), Error> {
        home.govern_read(|g| visit_current(g, page_size, visit))
    }

    /// Like [`Self::visit_installations`], using the owner snapshot selected
    /// when the isolated home opened. Reopen to see later changes.
    /// The snapshot cannot open a plugin session.
    pub fn visit_isolated_installations<P: PluginProgram>(
        home: &IsolatedHome<P>,
        page_size: NonZeroU8,
        visit: impl FnMut(InstalledPlugin),
    ) -> Result<(), Error> {
        home.govern_read(|g| visit_current(g, page_size, visit))
    }

    pub(super) fn installed<P: PluginProgram>(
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
        let (installed, _) = home.govern(|g| {
            let record = read(g, id)?.ok_or(Error::UnknownPlugin)?;
            let installed = record.installed(g.home_id())?;
            if record.state()? != PluginState::Active {
                return Err(Error::PluginInactive);
            }
            g.require(Precondition::PrincipalActive(installed.principal()))?;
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

fn visit_current<P: PluginProgram>(
    g: &mut GovernanceTx<'_, P, false>,
    page_size: NonZeroU8,
    mut visit: impl FnMut(InstalledPlugin),
) -> Result<(), Error> {
    let mut after = None;
    loop {
        let page = g.scan_records::<PluginRecord>(b"", after.as_ref(), page_size.get().into())?;
        for (_, record) in page.items {
            if record.is_current() {
                visit(record.installed(g.home_id())?);
            }
        }
        let Some(next) = page.next else {
            return Ok(());
        };
        after = Some(next);
    }
}
