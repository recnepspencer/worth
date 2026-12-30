//! The purchase desk: one application home whose buyers sign in through
//! its identity provider, and the jobs host and webhook ingress its ERP
//! plugins work through. Every precondition a call depends on is read in
//! the very draft that writes, so no check races the commit it guards.
use std::sync::Arc;

use worth_jobs::{
    dispatch, InstalledPlugin, JobAuthority, JobHost, JobId, JobOptions, PluginHost,
    VerifiedPluginManifest, WorthWebhookIngress,
};
use worth_query_decl::{BoundedString, Principal};
use worth_query_host::{
    Ability, EntityId, FreshAuthIssuer, FreshAuthProof, Grant, GrantTarget, Home, HomeBuilder,
    HomeConfig, Media, RefusalKind, Rights, Run, Session, MAIN,
};
use worth_sso::{
    HybridSigningKey, Identity, KeyCustody, SsoConfig, SsoStepUpAuthenticator, SubjectId, WorthSso,
};

use crate::erp::{admit_ack, ErpSync, SyncPurchaseOrderToErp, SYNC_LEASE};
use crate::program::{
    line_key, line_ref, line_scope, order_key, order_ref, order_scope, AcceptPrice, DraftOrder,
    PoLine, PurchaseOrder, RevisePrice, SubmitOrder, Workshop, ERP_DRAFT, ERP_SUBMITTED,
    SHIPMENT_NONE,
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
        Ok(self.home.environment_fork(media, config)?.0)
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
        let g = self.home.governance();
        let who = g.register_principal(key)?;
        let label = [b"workshop.main\0", key].concat();
        g.grant(&Grant::allow(
            g.grant_id(&label),
            who,
            Rights::of(main),
            GrantTarget::Branch(MAIN),
        ))?;
        let grant = Grant::allow(
            g.grant_id(&rows_label(who)),
            who,
            Rights::of(orders),
            GrantTarget::Scope(order_scope()),
        );
        g.grant(&if delegable { grant.delegable() } else { grant })?;
        let label = [&b"workshop.lines\0"[..], &who.to_le_bytes()].concat();
        g.grant(&Grant::allow(
            g.grant_id(&label),
            who,
            Rights::of(lines),
            GrantTarget::Scope(line_scope()),
        ))?;
        Ok(who)
    }

    /// `MAIN` merges only under an approval by someone other than its
    /// lander, which the price intakes' quorum demands. The protection is
    /// extended, never replaced: the price gate's policy stays governing.
    pub fn require_distinct_approver(&self) -> Result<(), Error> {
        let g = self.home.governance();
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
        let g = buyer.governance();
        let parent = self
            .home
            .governance()
            .grant_id(&rows_label(buyer.principal()));
        let label = [
            &b"workshop.delegation\0"[..],
            &buyer.principal().to_le_bytes(),
            plugin.plugin_id().as_str().as_bytes(),
        ]
        .concat();
        let grant = self.home.governance().grant_id(&label);
        let rows = Rights::of(&[Ability::Read, Ability::Write]);
        let target = GrantTarget::Scope(order_scope());
        let child = Grant::allow(grant, plugin.principal(), rows, target).delegated_from(parent);
        g.grant(&child.for_purpose(plugin.manifest().purpose()))?;
        Ok(JobAuthority::Delegated {
            agent: plugin.principal(),
            grant,
            target,
        })
    }

    /// `buyer` drafts `order` on its session's branch.
    pub fn draft(&self, buyer: &Session<Workshop>, order: &NewOrder) -> Result<(), Error> {
        let who = buyer.principal();
        let acted = buyer.try_act::<DraftOrder, _, Error>(Run::Fresh, who, None, |d| {
            let d = d.in_scope(order_scope());
            let po = d.insert_keyed(
                &order_key(order.number),
                PurchaseOrder {
                    number: order.number,
                    buyer: Principal::new(who),
                    supplier: BoundedString::new(&order.supplier)?,
                    erp_status: ERP_DRAFT,
                    shipment: SHIPMENT_NONE,
                    shipment_seq: 0,
                    budget_cents: order.budget_cents,
                    internal_note: BoundedString::new(&order.internal_note)?,
                },
            )?;
            d.in_scope(line_scope());
            for (line, new) in (1..).zip(&order.lines) {
                d.insert_keyed(
                    &line_key(order.number, line),
                    PoLine {
                        po,
                        number: order.number,
                        line,
                        sku: BoundedString::new(&new.sku)?,
                        quantity: new.quantity,
                        unit_price_cents: new.unit_price_cents,
                        approved_unit_price_cents: new.unit_price_cents,
                        line_total_cents: 0,
                    },
                )?;
            }
            Ok(())
        })?;
        acted.executed()?;
        Ok(())
    }

    /// `buyer` submits order `number`: in one commit its status moves to
    /// submitted and its sync is asked for on `authority`. An order already
    /// submitted refuses with `JobExists`, and one never drafted with
    /// [`Error::UnknownOrder`], each decided in that very commit.
    pub fn submit(
        &self,
        buyer: &Session<Workshop>,
        number: u64,
        authority: JobAuthority,
    ) -> Result<JobId, Error> {
        let order = order_ref(number);
        let options = JobOptions {
            authority,
            timeout: SYNC_LEASE,
            max_attempts: 3,
        };
        let acted = buyer.try_act::<SubmitOrder, _, Error>(Run::Fresh, order.id(), None, |d| {
            match d.field(order, PurchaseOrder::ERP_STATUS) {
                Ok(Some(ERP_DRAFT)) => {}
                Ok(Some(_)) => return Err(worth_jobs::Error::JobExists.into()),
                Ok(None) => return Err(Error::UnknownOrder(number)),
                Err(e) if e.kind() == RefusalKind::NotFound => {
                    return Err(Error::UnknownOrder(number))
                }
                Err(e) => return Err(e.into()),
            }
            d.set(order, PurchaseOrder::ERP_STATUS, ERP_SUBMITTED)?;
            let sync = d.ask::<ErpSync>(order)?;
            Ok(dispatch::<SyncPurchaseOrderToErp>(d, &sync, options)?)
        })?;
        Ok(acted.executed()?.0)
    }

    /// `buyer` stands behind `price` for line `line` of order `number`,
    /// spending `proof`, a step-up for exactly this acceptance.
    pub fn accept_price(
        &self,
        buyer: &Session<Workshop>,
        (number, line): (u64, u64),
        price: i64,
        proof: Option<&FreshAuthProof>,
    ) -> Result<(), Error> {
        let line = line_ref(number, line);
        let acted = buyer.act::<AcceptPrice, _>(Run::Fresh, line.id(), proof, |d| {
            d.set(line, PoLine::APPROVED_UNIT_PRICE_CENTS, price)
        })?;
        acted.executed()?;
        Ok(())
    }

    /// `buyer` renegotiates line `line` of order `number` to `price`
    /// directly, on its session's branch. On `MAIN` it lands only at a
    /// price [`accept_price`](Self::accept_price) approved first.
    pub fn revise_price(
        &self,
        buyer: &Session<Workshop>,
        (number, line): (u64, u64),
        price: i64,
    ) -> Result<(), Error> {
        let line = line_ref(number, line);
        let acted = buyer.act::<RevisePrice, _>(Run::Fresh, line.id(), None, |d| {
            d.set(line, PoLine::UNIT_PRICE_CENTS, price)
        })?;
        acted.executed()?;
        Ok(())
    }
}

/// The desk's home on `media` under `config`, not yet open, with the check
/// every acknowledgement of a sync must pass.
pub fn workshop_home(media: impl Media + 'static, config: HomeConfig) -> HomeBuilder<Workshop> {
    Home::builder(media, config).admit_answer::<ErpSync>(|asked, ack, _, _| admit_ack(asked, ack))
}

/// The label of `who`'s grant on the orders' rows.
fn rows_label(who: EntityId) -> Vec<u8> {
    [&b"workshop.orders\0"[..], &who.to_le_bytes()].concat()
}
