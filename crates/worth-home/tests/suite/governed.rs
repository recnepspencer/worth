//! A governed home for the branch-policy suites: one table of labels and
//! a price aspect whose field merges manually, a policy whose gate refuses
//! a label named `bad`, and principals granted exactly what each test
//! names.

use std::num::NonZeroU8;
use std::sync::{Arc, OnceLock};

use worth_authz::{
    Ability, AbilityId, BranchPolicyId, BranchProtection, Bypass, FieldPolicy, GateId, Grant,
    GrantTarget, QuorumExpr, RebacPolicy, Rights, RuleId,
};
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, AspectDecl, BranchPolicyDecl, DisclosedCommit, DurabilityPolicy,
    Error, GateDecl, InvariantRefusal, InvariantScope, ManualField, Resolutions, Schema,
    SchemaBuilder, Sharing, Tx, MAIN,
};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{clock, open, principal, NODE, SCOPE};

/// `[name: Text]`.
pub(crate) const NAME: SchemaAspectId = SchemaAspectId::new(1);
/// `[price: Int]`, merged manually as the schema says.
pub(crate) const PRICE: SchemaAspectId = SchemaAspectId::new(2);
/// `[net: Int]`, one of two manual fields of one row.
pub(crate) const TERMS: SchemaAspectId = SchemaAspectId::new(3);
/// `[discount: Int]`, the other manual field of the row.
pub(crate) const DISCOUNT: SchemaAspectId = SchemaAspectId::new(4);
/// A partition the suites grant no principal anything in, unless a test
/// says so.
pub(crate) const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(2);
pub(crate) const POLICY: BranchPolicyId = BranchPolicyId::new(7);
pub(crate) const NO_BAD: GateId = GateId::new(1);
pub(crate) const REVIEW: RuleId = RuleId::new(11);
/// The domain ability that bypasses what a test declares bypassable.
pub(crate) const OVERRIDE: AbilityId = AbilityId::named("governed.labels", "override");
/// The domain ability resolving a manual price needs.
pub(crate) const PRICING: AbilityId = AbilityId::named("governed.labels", "pricing");

/// The ReBAC policy of [`schema_with`]: nothing but the domain abilities
/// the governed program declares.
pub(crate) fn rebac() -> RebacPolicy {
    let declared = Rights::NONE
        .with(Ability::Custom(OVERRIDE))
        .with(Ability::Custom(PRICING));
    RebacPolicy::new().with_abilities(declared)
}

pub(crate) const ALICE: u64 = 1;
pub(crate) const BOB: u64 = 2;
pub(crate) const CAROL: u64 = 3;
pub(crate) const DAVE: u64 = 4;

/// The gate refusing any label named `bad` anywhere in the table,
/// bypassable by `bypass`.
pub(crate) fn no_bad(bypass: Bypass) -> GateDecl {
    GateDecl::new(
        (NO_BAD, NODE),
        &[NAME],
        |_| Ok(InvariantScope::Table),
        refuse_bad,
    )
    .reasons(&["bad_label"])
    .bypassable_by(bypass)
}

/// The gate refusing a label named `bad` on the one row `watched` holds
/// once it is set.
pub(crate) fn no_bad_row(watched: Arc<OnceLock<EntityId>>) -> GateDecl {
    let row = move |_: &_| {
        let entity = watched.get().ok_or(InvariantRefusal("no row yet".into()))?;
        Ok(InvariantScope::Row(*entity))
    };
    GateDecl::new((NO_BAD, NODE), &[NAME], row, refuse_bad).reasons(&["bad_label"])
}

/// The gate refusing a label named `bad` in the suite's one partition.
pub(crate) fn no_bad_in_scope() -> GateDecl {
    let partition = |_: &_| Ok(InvariantScope::Partition(SCOPE));
    GateDecl::new((NO_BAD, NODE), &[NAME], partition, refuse_bad).reasons(&["bad_label"])
}

fn refuse_bad(
    _: &worth_relational::GateLanding,
    _: InvariantScope,
    rows: &[worth_relational::ScopedRow],
    _: worth_relational::CheckReads<'_>,
) -> Result<(), worth_relational::GateRefusal> {
    let bad = |row: &worth_relational::ScopedRow| matches!(row.aspects[0].as_deref(), Some([Value::Text(name)]) if &**name == "bad");
    match rows.iter().any(bad) {
        true => Err(worth_relational::GateRefusal {
            reason: Some("bad_label"),
            ..Default::default()
        }),
        false => Ok(()),
    }
}

/// `count` approvers holding approve on the target, none of them an
/// author of what the merge carries.
pub(crate) fn distinct(count: u8) -> QuorumExpr {
    QuorumExpr::AtLeast {
        count: NonZeroU8::new(count).unwrap(),
        ability: Ability::Approve,
        distinct_from_authors: true,
    }
}

/// An approval rule demanding `quorum` of every merge into a governed
/// branch.
pub(crate) fn review(quorum: QuorumExpr) -> ApprovalDecl {
    ApprovalDecl::new(REVIEW, ApprovalTouch::Always, quorum)
}

/// The schema: `policy`, and the price field merged as `price` says.
pub(crate) fn schema(policy: BranchPolicyDecl, price: Option<ManualField>) -> Schema {
    schema_with(policy, price, &[])
}

/// [`schema`], with `TERMS` and `DISCOUNT` merged as `terms` say, in that
/// order.
pub(crate) fn schema_with(
    policy: BranchPolicyDecl,
    price: Option<ManualField>,
    terms: &[ManualField],
) -> Schema {
    builder(policy, price, terms)
        .policy(rebac())
        .build()
        .expect("the governed schema is valid")
}

/// [`schema_with`], short of its ReBAC policy, for a suite to extend.
pub(crate) fn builder(
    policy: BranchPolicyDecl,
    price: Option<ManualField>,
    terms: &[ManualField],
) -> SchemaBuilder {
    let open = FieldPolicy::Open;
    let prices = AspectDecl::fields(PRICE, NODE, &[open]);
    let manual = |aspect, field: Option<&ManualField>| {
        let decl = AspectDecl::fields(aspect, NODE, &[open]);
        match field {
            Some(field) => decl.manual(field.clone()),
            None => decl,
        }
    };
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(NAME, NODE, &[open]))
        .aspect(match price {
            Some(manual) => prices.manual(manual),
            None => prices,
        })
        .aspect(manual(TERMS, terms.first()))
        .aspect(manual(DISCOUNT, terms.get(1)))
        .branch_policy(policy)
}

/// A fresh home under `schema`.
pub(crate) fn home(schema: Schema) -> Home {
    open(&RamDisk::new(), schema, &clock())
}

/// Puts `branch` under `POLICY`, still open to direct writes.
pub(crate) fn govern(home: &Home, branch: BranchId) {
    protect(home, branch, BranchProtection::open());
}

/// Puts `branch` under `POLICY` and closes it to every change but a merge,
/// as a policy asking for approvals requires.
pub(crate) fn govern_merges(home: &Home, branch: BranchId) {
    let merges_only = BranchProtection::open().forbid_direct_writes();
    protect(home, branch, merges_only);
}

fn protect(home: &Home, branch: BranchId, protection: BranchProtection) {
    let governed = Sharing::Shared(protection.governed_by(POLICY));
    home.set_sharing(branch, governed, None).unwrap();
}

/// A label named `name` priced `price`, written by `tx`.
pub(crate) fn item(tx: &mut Tx, name: &str, price: i64) -> Result<EntityId, Error> {
    item_in(tx, SCOPE, name, price)
}

/// [`item`], placed in `scope`.
pub(crate) fn item_in(
    tx: &mut Tx,
    scope: ScopeKey,
    name: &str,
    price: i64,
) -> Result<EntityId, Error> {
    let node = tx.create(NODE, 0, scope)?;
    tx.put(node, NAME, vec![Value::text(name)])?;
    tx.put(node, PRICE, vec![Value::Int(price)])?;
    Ok(node)
}

/// Activates principal `slot` and grants it `rights` on `target`.
pub(crate) fn grant(home: &Home, slot: u64, rights: &[Ability], target: GrantTarget) -> EntityId {
    let who = principal(slot);
    let id = EntityId::new(TableId::new(93), grant_slot(slot, target), 0);
    home.act(MAIN, |tx| {
        tx.set_principal(who, true)?;
        tx.grant(&Grant::allow(id, who, Rights::of(rights), target))
    })
    .unwrap();
    id
}

fn grant_slot(slot: u64, target: GrantTarget) -> u64 {
    let place = match target {
        GrantTarget::Branch(branch) => branch.get(),
        GrantTarget::Scope(scope) => 1_000 + scope.get(),
        other => panic!("no grant slot for {other:?}"),
    };
    slot * 10_000 + place
}

/// A fork of `MAIN` taken now.
pub(crate) fn fork(home: &Home) -> BranchId {
    home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

/// Merging as principal `slot`.
pub(crate) fn as_principal(slot: u64) -> MergeOptions<'static> {
    MergeOptions {
        actor: Some(principal(slot)),
        ..MergeOptions::default()
    }
}

/// `who` commits `action` on `branch`.
pub(crate) fn act_as(
    home: &Home,
    (branch, who): (BranchId, u64),
    action: impl FnOnce(&mut Tx) -> Result<(), Error>,
) -> Result<Option<CommitId>, Error> {
    let mut tx = home.begin(branch, Some(principal(who).into()))?;
    action(&mut tx)?;
    Ok(home.commit(tx).into_result()?.commit())
}

/// The newest account on `branch`, as a reader holding every right there
/// observes it.
pub(crate) fn newest(home: &Home, branch: BranchId) -> DisclosedCommit {
    let auditor = 99;
    let all = [Ability::Enter, Ability::Read, Ability::ReadSensitive];
    grant(home, auditor, &all, GrantTarget::Branch(branch));
    let view = home.view(branch, principal(auditor), None).unwrap();
    let log = view.commit_log(None, 4, 64).unwrap();
    log.commits.into_iter().next().expect("an account")
}

/// The plan digest of merging `source` into `target` with no resolutions.
pub(crate) fn plan(
    home: &Home,
    target: BranchId,
    source: BranchId,
) -> worth_home::ApprovalProposal {
    home.preview_merge(target, source, &Resolutions::new(), &unbounded_work())
        .unwrap()
        .proposal
}
