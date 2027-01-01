//! The declared program every world runs: open, sensitive and secret
//! fields; a filing relation grants inherit through and a flagging
//! relation a conflict-of-interest rule reads (it points docs at folders,
//! never at a principal, so the rule withholds nothing: it is here so the
//! policy reads relations and its edges move the relation epoch); a
//! required Tier-1 producer and a memoized one; an external action that
//! sends a durable effect and a pure one a schedule fires; release
//! branches nothing may fork from.

use std::sync::Arc;
use worth_query_host::SnapshotRead;

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, Rights,
    ScopeKey, SecretField, WorthAction, WorthBranch, WorthEntity, WorthProducer, WorthQuery,
};
use worth_query_host::{Draft, Error, HomeId, Occurrence, ScheduledAction, TickSpan};
use worth_query_open::{HomeBuilder, HomeConfig, ManualClock};
use worth_query_ops::{MissedTicks, OpsDraftExt, Temporal};

#[derive(WorthEntity)]
#[worth(name = "dst.folder")]
pub struct Folder {
    pub label: BoundedString<16>,
    pub pin: Option<SecretField<BoundedString<16>>>,
}

#[derive(WorthEntity)]
#[worth(name = "dst.doc")]
pub struct Doc {
    pub size: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

/// A table only the twin's hidden writes touch.
#[derive(WorthEntity)]
#[worth(name = "dst.ledger")]
pub struct Ledger {
    pub amount: i64,
}

/// A doc filed in a folder: a grant on the folder covers what it files.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "dst.filed_in", from = Doc, to = Folder)]
pub struct FiledIn;

/// A doc flagged against a folder: the conflict rule's relation, whose
/// target is never a principal, so the rule is consulted but never denies.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "dst.flagged", from = Doc, to = Folder)]
pub struct Flagged;

/// A doc's weight, settled in the commit that edits it.
#[derive(WorthProducer)]
#[worth(name = "dst.weight", subject = Doc, output = i64, reads(Doc::{COST, SIZE}))]
pub struct Weight;

/// A doc's size as its reader sees it, memoized.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "dst.seen", question=worth_query_decl::EntityRef<Doc>, output = i64, reads(Doc::{COST, SIZE}), memo = none)]
pub struct Seen;

#[derive(WorthQuery)]
#[worth(name = "dst.docs", from = Doc, public, order_by(size))]
pub struct Docs;

/// Notifies a doc's owner: an external effect.
#[worth_query_host::action(
    name = "dst.notify",
    subject = doc,
    writes(Doc),
    effect = external
)]
pub fn notify(
    d: &mut Draft<'_, Vault, Notify>,
    doc: EntityRef<Doc>,
    size: i64,
    operation: u64,
) -> Result<(), Error> {
    d.send(&notice(operation))?;
    d.set(doc, Doc::SIZE, size)
}

/// Books a ledger line: a pure action a schedule fires.
#[derive(WorthAction)]
#[worth(name = "dst.book", writes(Ledger))]
pub struct Book {}

impl ScheduledAction<Vault> for Book {
    fn apply_scheduled(
        w: &mut Draft<'_, Vault, Self>,
        occurrence: &Occurrence,
        _: &(),
    ) -> Result<(), Error> {
        let amount = i64::try_from(occurrence.ordinal()).unwrap_or(i64::MAX);
        w.insert(Ledger { amount }).map(|_| ())
    }
}

#[worth_query_host::action(ephemeral, name = "dst.seed_vault", writes(Folder, Ledger))]
pub fn seed_vault(
    d: &mut Draft<'_, Vault, SeedVault>,
) -> Result<(Vec<EntityRef<Folder>>, EntityRef<Ledger>), Error> {
    let mut folders = Vec::new();
    for label in ["first", "second", "third"] {
        let label = BoundedString::new(label).expect("a label");
        folders.push(d.insert(Folder { label, pin: None })?);
    }
    Ok((folders, d.insert(Ledger { amount: 0 })?))
}

#[worth_query_host::action(name = "dst.schedule_book", writes(Ledger))]
pub fn schedule_book(
    d: &mut Draft<'_, Vault, ScheduleBook>,
    period_micros: u64,
) -> Result<(), Error> {
    let every = Temporal::Interval {
        period: TickSpan::new(period_micros).expect("a period"),
        missed: MissedTicks::CollapseToOne,
    };
    d.schedule::<Book>(b"book", every)?;
    Ok(())
}

#[worth_query_host::action(name = "dst.insert_doc", writes(Doc, FiledIn))]
pub fn insert_doc(
    d: &mut Draft<'_, Vault, InsertDoc>,
    folder: EntityRef<Folder>,
    size: i64,
    cost: i64,
) -> Result<EntityRef<Doc>, Error> {
    let doc = d.insert(Doc { size, cost })?;
    d.relate::<FiledIn>(doc, folder)?;
    Ok(doc)
}

#[worth_query_host::action(name = "dst.set_doc_size", writes(Doc::SIZE))]
pub fn set_doc_size(
    d: &mut Draft<'_, Vault, SetDocSize>,
    doc: EntityRef<Doc>,
    size: i64,
) -> Result<(), Error> {
    d.set(doc, Doc::SIZE, size)
}

#[worth_query_host::action(name = "dst.set_doc_cost", writes(Doc::COST))]
pub fn set_doc_cost(
    d: &mut Draft<'_, Vault, SetDocCost>,
    doc: EntityRef<Doc>,
    cost: i64,
) -> Result<(), Error> {
    d.set(doc, Doc::COST, cost)
}

#[worth_query_host::action(name = "dst.refile_doc", writes(FiledIn))]
pub fn refile_doc(
    d: &mut Draft<'_, Vault, RefileDoc>,
    doc: EntityRef<Doc>,
    from: EntityRef<Folder>,
    to: EntityRef<Folder>,
) -> Result<(), Error> {
    d.unrelate::<FiledIn>(doc, from)?;
    d.relate::<FiledIn>(doc, to)
}

#[worth_query_host::action(name = "dst.flag_doc", writes(Flagged))]
pub fn flag_doc(
    d: &mut Draft<'_, Vault, FlagDoc>,
    doc: EntityRef<Doc>,
    folder: EntityRef<Folder>,
) -> Result<(), Error> {
    d.relate::<Flagged>(doc, folder)
}

#[worth_query_host::action(name = "dst.delete_doc", writes(Doc, FiledIn))]
pub fn delete_doc(
    d: &mut Draft<'_, Vault, DeleteDoc>,
    doc: EntityRef<Doc>,
    folder: EntityRef<Folder>,
) -> Result<(), Error> {
    d.unrelate::<FiledIn>(doc, folder)?;
    d.delete(doc)
}

#[worth_query_host::action(name = "dst.insert_ledger", writes(Ledger))]
pub fn insert_ledger(
    d: &mut Draft<'_, Vault, InsertLedger>,
    amount: i64,
) -> Result<EntityRef<Ledger>, Error> {
    d.insert(Ledger { amount })
}

#[worth_query_host::action(name = "dst.set_ledger_amount", writes(Ledger::AMOUNT))]
pub fn set_ledger_amount(
    d: &mut Draft<'_, Vault, SetLedgerAmount>,
    ledger: EntityRef<Ledger>,
    amount: i64,
) -> Result<(), Error> {
    d.set(ledger, Ledger::AMOUNT, amount)
}

#[worth_query_host::action(name = "dst.delete_ledger", writes(Ledger))]
pub fn delete_ledger(
    d: &mut Draft<'_, Vault, DeleteLedger>,
    ledger: EntityRef<Ledger>,
) -> Result<(), Error> {
    d.delete(ledger)
}

/// Release branches take no fork.
#[derive(WorthBranch)]
#[worth(prefix = "release/", forbid_branch_from, forbid_delete)]
pub struct Release;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue, worth_query_decl::WorthEffect)]
#[worth(name = "dst.vault_notice", destination = 9, operation = 1)]
pub struct VaultNotice {
    pub operation: u64,
}

worth_program! {
    pub struct Vault;
    name: "dst.vault",
    version: 1,
    declare: [
        Release,
        Folder,
        Doc,
        Ledger,
        Weight,
        SeedVault,
        ScheduleBook,
        InsertDoc,
        SetDocSize,
        SetDocCost,
        RefileDoc,
        FlagDoc,
        DeleteDoc,
        InsertLedger,
        SetLedgerAmount,
        DeleteLedger,
        Notify,
        Book,
        VaultNotice,
        Docs,
        Seen,
        FiledIn,
        Flagged,
    ],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new()
            .inherit_through::<FiledIn>()
            .deny_on_relation::<Flagged>(Rights::of(&[Ability::Write]))
    ),
}

pub const HOME: HomeId = HomeId::from_bytes([0xD8; 16]);
pub const SCOPE: ScopeKey = ScopeKey::DEFAULT;
pub const EDITOR: &[Ability] = &[
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Write,
    Ability::Merge,
];
/// What an editor may do on the branch it edits besides its rows' rights.
pub const LIFECYCLE: &[Ability] = &[Ability::Enter, Ability::Commit, Ability::Fork];

/// The weight a doc of `size` and `cost` settles to.
pub fn weight(size: i64, cost: i64) -> i64 {
    size * 3 + cost
}

pub fn notice(operation: u64) -> VaultNotice {
    VaultNotice { operation }
}

/// The program's home builder on `media`, its producer and schedules
/// implemented.
pub fn builder(
    media: impl worth_query_open::Media + 'static,
    clock: &Arc<ManualClock>,
    memo: worth_query_open::MemoBudget,
) -> HomeBuilder<Vault> {
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_open::CursorKey::new([9; 32]),
    )
    .birth_key(crate::suite::birth_key());
    configured(media, config.memo_budget(memo))
}

pub(super) fn configured(
    media: impl worth_query_open::Media + 'static,
    config: HomeConfig,
) -> HomeBuilder<Vault> {
    worth_query_open::HomeBuilder::<Vault>::new(media, config)
        .bind_recipe::<Seen>(|r, &doc| {
            Ok(if r.exists(doc)? {
                r.view(doc)?.size
            } else {
                -1
            })
        })
        .bind_producer::<Weight>(|reads, id| {
            Ok(weight(
                reads.read_field(id, Doc::SIZE)?,
                reads.read_field(id, Doc::COST)?,
            ))
        })
        .bind_schedule::<Book>()
}
