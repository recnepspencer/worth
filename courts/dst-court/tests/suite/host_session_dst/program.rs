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
    WorthRelation,
};
use worth_query_host::HomeId;
use worth_query_open::{HomeBuilder, HomeConfig, ManualClock};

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
#[worth(name = "dst.seen", question=worth_query_decl::EntityRef<Doc>, output = i64, reads(Doc::{COST, SIZE}))]
pub struct Seen;

#[derive(WorthQuery)]
#[worth(name = "dst.docs", from = Doc, public, order_by(size))]
pub struct Docs;

/// Notifies a doc's owner: an external effect.
#[derive(WorthAction)]
#[worth(name = "dst.notify", writes(Doc), effect = external)]
pub struct Notify {
    pub doc: EntityRef<Doc>,
}

/// Books a ledger line: a pure action a schedule fires.
#[derive(WorthAction)]
#[worth(name = "dst.book", writes(Ledger))]
pub struct Book {
    pub ledger: EntityRef<Ledger>,
}

/// Edits any row of the vault.
#[derive(WorthAction)]
#[worth(name = "dst.edit", writes(Folder, Doc, Ledger, FiledIn, Flagged))]
pub struct Edit {}

/// Release branches take no fork.
#[derive(WorthBranch)]
#[worth(prefix = "release/", forbid_branch_from, forbid_delete)]
pub struct Release;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "dst.vault_notice")]
pub struct VaultNotice {
    pub operation: u64,
}

impl worth_query_decl::WorthEffect for VaultNotice {
    const DESTINATION: u64 = 9;
    const OPERATION: u64 = 1;
}

worth_program! {
    pub struct Vault;
    name: "dst.vault",
    version: 1,
    entities: [Folder, Doc, Ledger],
    relations: [FiledIn, Flagged],
    queries: [Docs],
    actions: [Edit, Notify, Book],
    effects: [VaultNotice],
    producers: [Weight], recipes: [Seen],
    branches: [Release],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new()
            .inherit_through(FiledIn::RELATION.kind())
            .deny_on_relation(Flagged::RELATION.kind(), Rights::of(&[Ability::Write]))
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
        .bind_schedule::<Book>(|w, occurrence| {
            let amount = i64::try_from(occurrence.ordinal()).unwrap_or(i64::MAX);
            w.insert(Ledger { amount }).map(|_| ())
        })
}
