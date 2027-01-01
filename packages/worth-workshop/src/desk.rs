//! The purchase desk: one application home whose buyers sign in through
//! its identity provider, and the jobs host and webhook ingress its ERP
//! plugins work through. Every precondition a call depends on is read in
//! the very draft that writes, so no check races the commit it guards.
use std::sync::Arc;

use worth_jobs::{
    InstalledPlugin, JobAuthority, JobDispatcher, JobHost, JobId, PluginHost,
    VerifiedPluginManifest, WorthWebhookIngress,
};
use worth_query_decl::{Ability, BoundedVec, EntityId, Label, Rights};
use worth_query_host::{Grant, GrantTarget, Home, Session, MAIN};
use worth_query_open::{FreshAuthIssuer, HomeBuilder, HomeConfig, Media};
use worth_query_ops::{OpsHome, OpsSessionExt};
use worth_sso::{
    HybridSigningKey, Identity, KeyCustody, SsoConfig, SsoStepUpAuthenticator, SubjectId, WorthSso,
};

use crate::program::{
    line_ref, line_scope, order_ref, order_scope, AcceptPrice, DraftLine, DraftOrder, RevisePrice,
    Sku, SubmitAuthority, SubmitOrder, Workshop,
};
use crate::Error;

/// The step-up issuer every [`AcceptPrice`] proof must come from.
pub type StepUpIssuer = FreshAuthIssuer<SsoStepUpAuthenticator>;

/// One line of an order being drafted.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct NewLine {
    pub sku: String,
    pub quantity: i64,
    pub unit_price_cents: i64,
}

/// An order being drafted, with its sensitive budget and note.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct NewOrder {
    pub number: u64,
    pub supplier: String,
    pub budget_cents: i64,
    pub internal_note: String,
    pub lines: Vec<NewLine>,
}

/// The application home, its identity provider, jobs host and ingress.
pub struct PurchaseDesk {
    home: Home<Workshop>,
    sso: WorthSso,
    jobs: JobHost<Workshop>,
    ingress: WorthWebhookIngress<Workshop>,
    issuer: Arc<StepUpIssuer>,
}

/// The identity provider a desk opens over: its home, its key custody and
/// its configuration.
pub type IdentityParts<'a> = (&'a Home<Identity>, &'a KeyCustody, SsoConfig);

impl PurchaseDesk {
    /// Opens the desk's home on `media` under `config`, its buyers signing
    /// in through the provider `identity` opens, and its leases signed by
    /// `lease_key`. [`AcceptPrice`] trusts only that provider's step-ups.
    pub fn open(
        media: impl Media + 'static,
        config: HomeConfig,
        identity: IdentityParts<'_>,
        lease_key: HybridSigningKey,
    ) -> Result<Self, Error> {
        let (identity, custody, sso) = identity;
        let sso = WorthSso::open(identity, custody, sso)?;
        let step_up = sso.step_up_authenticator();
        let issuer = Arc::new(FreshAuthIssuer::new(step_up.clone()));
        let config = config.action_issuer::<AcceptPrice, _>(&issuer);
        let (home, _) = workshop_home(media, config).open()?;
        step_up.bind(&home)?;
        Ok(Self {
            jobs: JobHost::open(home.clone(), lease_key)?,
            ingress: WorthWebhookIngress::open(home.clone())?,
            home,
            sso,
            issuer,
        })
    }

    /// An environment fork of the desk's home on `media` under `config`,
    /// [`AcceptPrice`] bound to the same issuer: it dispatches nothing it
    /// inherited and holds whatever it is asked to send.
    pub fn environment_fork(
        &self,
        media: impl Media + 'static,
        config: HomeConfig,
    ) -> Result<Home<Workshop>, Error> {
        let config = config.action_issuer::<AcceptPrice, _>(&self.issuer);
        Ok(OpsHome::new(&self.home).environment_fork(media, config)?.0)
    }

    pub fn home(&self) -> &Home<Workshop> {
        &self.home
    }

    pub fn sso(&self) -> &WorthSso {
        &self.sso
    }

    pub fn jobs(&self) -> &JobHost<Workshop> {
        &self.jobs
    }

    pub fn ingress(&self) -> &WorthWebhookIngress<Workshop> {
        &self.ingress
    }

    /// The issuer whose proofs [`AcceptPrice`] spends.
    pub fn issuer(&self) -> &StepUpIssuer {
        &self.issuer
    }

    /// Installs the plugin `manifest` declares, its workload enrolled in
    /// the desk's own identity provider.
    pub fn install(&self, manifest: VerifiedPluginManifest) -> Result<InstalledPlugin, Error> {
        Ok(PluginHost::install(
            &self.home,
            self.sso.identity(),
            manifest,
        )?)
    }

    /// Enrolls the buyer `subject` signs in as: it drafts, submits and
    /// reads its orders whole, revises their lines, approves merges into
    /// `MAIN`, and may delegate its order rights, never its lines', to a
    /// plugin.
    pub fn enroll_buyer(&self, subject: SubjectId) -> Result<EntityId, Error> {
        let on_main = [
            Ability::Enter,
            Ability::Commit,
            Ability::Read,
            Ability::Write,
            Ability::Approve,
            Ability::Fork,
        ];
        let orders = [Ability::Read, Ability::ReadSensitive, Ability::Write];
        let lines = [Ability::Read, Ability::Write];
        self.enroll(&subject.principal_key(), &on_main, (&orders, &lines), true)
    }

    /// Enrolls the procurement lead `subject` signs in as: it reads the
    /// orders, lands reviewed price intakes into `MAIN` and retires them.
    pub fn enroll_lead(&self, subject: SubjectId) -> Result<EntityId, Error> {
        let on_main = [
            Ability::Enter,
            Ability::Read,
            Ability::Merge,
            Ability::Delete,
        ];
        let lines = [Ability::Read, Ability::Write];
        let rows = (&[Ability::Read][..], &lines[..]);
        self.enroll(&subject.principal_key(), &on_main, rows, false)
    }

    /// Registers `key`'s principal with `main` on `MAIN` and `orders` and
    /// `lines` on those scopes; its order rights are `delegable` or not.
    fn enroll(
        &self,
        key: &[u8],
        main: &[Ability],
        (orders, lines): (&[Ability], &[Ability]),
        delegable: bool,
    ) -> Result<EntityId, Error> {
        let who = self.home.govern(|tx| tx.set_principal(key, true))?.0;
        let label = [b"workshop.main\0", key].concat();
        self.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(&label),
                who,
                Rights::of(main),
                GrantTarget::Branch(MAIN),
            ))
        })?;
        let grant = Grant::allow(
            worth_query_host::grant_named(&rows_label(who)),
            who,
            Rights::of(orders),
            GrantTarget::Scope(order_scope()),
        );
        self.home
            .govern(|tx| tx.grant(&if delegable { grant.delegable() } else { grant }))?;
        let label = format!("workshop.lines\0{}", who.diagnostic()).into_bytes();
        self.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(&label),
                who,
                Rights::of(lines),
                GrantTarget::Scope(line_scope()),
            ))
        })?;
        Ok(who)
    }

    /// `MAIN` merges only under an approval by someone other than its
    /// lander, which the price intakes' quorum demands. The protection is
    /// extended, never replaced: the price gate's policy stays governing.
    pub fn require_distinct_approver(&self) -> Result<(), Error> {
        let g = OpsHome::new(&self.home).governance();
        let protection = g.protection(MAIN)?.require_distinct_approver();
        Ok(g.protect(MAIN, protection)?)
    }

    /// The buyer `buyer` delegates its order rights to `plugin`, for the
    /// plugin's purpose only: the authority its submitted syncs land on,
    /// which ends the moment the buyer's own rights do.
    pub fn delegate(
        &self,
        buyer: &Session<Workshop>,
        plugin: &InstalledPlugin,
    ) -> Result<JobAuthority, Error> {
        let parent = worth_query_host::grant_named(&rows_label(buyer.principal()));
        let label = format!(
            "workshop.delegation\0{}\0{}",
            buyer.principal().diagnostic(),
            plugin.plugin_id().as_str()
        )
        .into_bytes();
        let grant = worth_query_host::grant_named(&label);
        let rows = Rights::of(&[Ability::Read, Ability::Write]);
        let target = GrantTarget::Scope(order_scope());
        let child = Grant::allow(grant, plugin.principal(), rows, target).delegated_from(parent);
        buyer.grant(&child.for_purpose(plugin.manifest().purpose()))?;
        Ok(JobAuthority::Delegated {
            agent: plugin.principal(),
            grant,
            target,
        })
    }

    /// `buyer` drafts `order` on its session's branch.
    pub fn draft(&self, buyer: &Session<Workshop>, order: &NewOrder) -> Result<(), Error> {
        let mut lines = Vec::with_capacity(order.lines.len());
        for new in &order.lines {
            lines.push(DraftLine {
                sku: Sku::new(&new.sku)?,
                quantity: new.quantity,
                unit_price_cents: new.unit_price_cents,
            });
        }
        let plan = buyer
            .plan(DraftOrder {
                number: order.number,
                supplier: Label::new(&order.supplier)?,
                budget_cents: order.budget_cents,
                internal_note: Label::new(&order.internal_note)?,
                lines: BoundedVec::new(lines)?,
            })
            .map_err(worth_query_host::Error::from)?;
        buyer.execute_checked(&plan, None, |_| Ok(()))
    }

    /// `buyer` submits order `number`: in one commit its status moves to
    /// submitted and its sync is asked for on `authority`. An order already
    /// submitted refuses with `JobExists`, and one never drafted with
    /// [`Error::UnknownOrder`], each decided in that very commit.
    pub fn submit(
        buyer: &Session<Workshop>,
        number: u64,
        authority: JobAuthority,
    ) -> Result<JobId, Error> {
        let order = order_ref(number)?;
        let authority = SubmitAuthority::from_job_authority(authority)?;
        let plan = buyer
            .plan(SubmitOrder {
                order,
                number,
                authority,
            })
            .map_err(worth_query_host::Error::from)?;
        buyer.execute_checked(&plan, None, |_| Ok(()))
    }

    /// `buyer` renegotiates line `line` of order `number` to `price`
    /// directly, on its session's branch. On `MAIN` it lands only at a
    /// price [`AcceptPrice`] approved first.
    pub fn revise_price(
        &self,
        buyer: &Session<Workshop>,
        (number, line): (u64, u64),
        price: i64,
    ) -> Result<(), Error> {
        let line = line_ref(number, line)?;
        Ok(buyer
            .act(RevisePrice { line, price })
            .map_err(worth_query_host::Error::from)?)
    }
}

/// The desk's home on `media` under `config`, not yet open; `ErpHandoff`,
/// `AdmitAck` auto-install and `JobDispatcher<Workshop>` is provided on
/// `Home::open()`.
pub fn workshop_home(media: impl Media + 'static, config: HomeConfig) -> HomeBuilder<Workshop> {
    HomeBuilder::new(media, config).provide_from(JobDispatcher::open)
}

/// The label of `who`'s grant on the orders' rows.
fn rows_label(who: EntityId) -> Vec<u8> {
    format!("workshop.orders\0{}", who.diagnostic()).into_bytes()
}
