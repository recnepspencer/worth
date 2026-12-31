//! Rank orders evaluation. A label stays unique across all orders of one owner.
use super::*;
use crate::suite::fixture::{grant, EDITED_ELSEWHERE, OWNER, SCOPE};
use std::sync::{Arc, OnceLock};
use worth_query_decl::lowering::Footprint;
use worth_query_decl::{EntityId, WorthKey, WorthNameRole, WorthNamingScheme};
use worth_query_host::{EntityName, GrantTarget, NameSelection, ResolvedName, SnapshotRead};
use worth_query_open::NamePlan;
use worth_query_ops::OpsReadExt;
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "labels.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}
#[derive(WorthNamingScheme)]
#[worth(name = "labels.names", entity = Label, role = Role)]
pub struct LabelNames;

#[derive(WorthEntity)]
#[worth(name = "labels.account")]
pub struct Account {
    pub number: u64,
}
#[derive(WorthEntity)]
#[worth(name="labels.order",disclosed_with=Account,via=account)]
pub struct Order {
    pub account: EntityRef<Account>,
    pub position: u64,
    pub number: u64,
}
#[derive(WorthEntity)]
#[worth(name = "labels.policy")]
pub struct Policy {
    #[worth(public_projection)]
    pub combine: bool,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="labels.uses",from=Order,to=Policy,max_out=1,cross_context)]
pub struct Uses;

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name="labels.number",version=1,life=owner)]
pub struct Number(u64);
#[derive(WorthEntity)]
#[worth(name="labels.label",disclosed_with=Account,via=account,emitted_key=Number)]
pub struct Label {
    pub account: EntityRef<Account>,
    pub position: u64,
}

#[derive(WorthEntity)]
#[worth(name="labels.request", disclosed_with=Account, via=account)]
pub struct Request {
    pub account: EntityRef<Account>,
    pub number: u64,
}
#[derive(WorthEntity)]
#[worth(name="labels.tag",disclosed_with=Account,via=account,local_key=Number)]
pub struct Tag {
    pub account: EntityRef<Account>,
    #[worth(link=NamesLabel)]
    pub label: EntityRef<Label>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="labels.names_label",from=Tag,to=Label,max_out=1,on_delete=block)]
pub struct NamesLabel;
#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "labels.unprinted")]
pub enum Unprinted {
    #[worth(say = "combined orders are not printed")]
    Combined,
}
#[derive(WorthProducer)]
#[worth(name="labels.bind", subject = Request, emits(Tag), targets(Label), output=u64, reads(Request::NUMBER))]
pub struct Bind;
#[derive(WorthQuery)]
#[worth(name="labels.tags",from=Tag,public,order_by(label))]
pub struct Tags;
#[derive(WorthProducer)]
#[worth(name="labels.print", subject = Order, output=u64, refusal=Unprinted, emits(Label), rank=Order::POSITION, owner=Order::ACCOUNT, linked(Uses,Policy::COMBINE), reads(Order::{NUMBER, POSITION}), names(LabelNames))]
pub struct Print;
#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "labels.edit_op")]
#[repr(u8)]
pub enum LabelEditOp {
    SwapOrderNumbers {
        to: EntityRef<Order>,
        from: EntityRef<Order>,
    } = 1,
    SeedCombineOrders {
        scope_raw: u64,
        reverse: bool,
    } = 2,
}

#[derive(Debug, Default)]
pub struct LabelEditOut {
    pub policy: Option<EntityRef<Policy>>,
    pub first_order: Option<EntityId>,
}

#[worth_query_host::action(name = "labels.edit", writes(Account, Order, Policy, Uses, Request))]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Shop, Edit>,
    op: LabelEditOp,
) -> Result<LabelEditOut, Error> {
    let mut out = LabelEditOut::default();
    match op {
        LabelEditOp::SwapOrderNumbers { to, from } => {
            d.set(to, Order::NUMBER, 7)?;
            d.set(from, Order::NUMBER, 0)?;
        }
        LabelEditOp::SeedCombineOrders { scope_raw, reverse } => {
            let policy = d.insert(Policy { combine: false })?;
            d.in_scope(worth_query_decl::ScopeKey::__from_raw_storage(scope_raw));
            let account = d.insert(Account { number: 1 })?;
            let mut ids = Vec::new();
            for position in if reverse { [2, 1] } else { [1, 2] } {
                let order = d.insert(Order {
                    account,
                    position,
                    number: position + 2,
                })?;
                d.relate::<Uses>(order, policy)?;
                ids.push(order.id());
            }
            out.policy = Some(policy);
            out.first_order = ids.into_iter().min();
        }
    }
    Ok(out)
}
#[derive(WorthQuery)]
#[worth(name="labels.all",from=Label,public,order_by(position))]
pub struct Labels;
#[worth_query_host::action(name = "labels.shop.set_policy_combine", writes(Policy::COMBINE))]
pub fn set_policy_combine(
    d: &mut worth_query_host::Draft<'_, Shop, SetPolicyCombine>,
    row: worth_query_decl::EntityRef<Policy>,
    value: bool,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Policy::COMBINE, value)
}

#[worth_query_host::action(name = "labels.shop.set_order_number", writes(Order::NUMBER))]
pub fn set_order_number(
    d: &mut worth_query_host::Draft<'_, Shop, SetOrderNumber>,
    row: worth_query_decl::EntityRef<Order>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Order::NUMBER, value)
}

#[worth_query_host::action(name = "labels.shop.insert_account", writes(Account))]
pub fn insert_account(
    d: &mut worth_query_host::Draft<'_, Shop, InsertAccount>,
    scope: Option<u64>,
    number: u64,
) -> Result<worth_query_decl::EntityRef<Account>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Account { number }),
        None => d.insert(Account { number }),
    }
}

#[worth_query_host::action(name = "labels.shop.insert_order", writes(Order))]
pub fn insert_order(
    d: &mut worth_query_host::Draft<'_, Shop, InsertOrder>,
    scope: Option<u64>,
    account: EntityRef<Account>,
    position: u64,
    number: u64,
) -> Result<worth_query_decl::EntityRef<Order>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Order {
                account,
                position,
                number,
            }),
        None => d.insert(Order {
            account,
            position,
            number,
        }),
    }
}

#[worth_query_host::action(
    name = "labels.shop.act_ranked_keys_can_move_in_either_direction_in_one_commit",
    writes(Account, Order, Policy, Uses, Request)
)]
pub fn act_ranked_keys_can_move_in_either_direction_in_one_commit(
    d: &mut worth_query_host::Draft<'_, Shop, ActRankedKeysCanMoveInEitherDirectionInOneCommit>,
) -> Result<
    (
        worth_query_decl::EntityRef<Order>,
        worth_query_decl::EntityRef<Order>,
    ),
    worth_query_host::Error,
> {
    let account = d.insert(Account { number: 1 })?;
    d.insert(Request { account, number: 7 })?;
    Ok((
        d.insert(Order {
            account,
            position: 1,
            number: 0,
        })?,
        d.insert(Order {
            account,
            position: 2,
            number: 7,
        })?,
    ))
}

#[worth_query_host::action(
    name = "labels.shop.act_ranked_keys_refuse_a_claim_against_an_unchanged_holder",
    writes(Account, Order, Policy, Uses, Request)
)]
pub fn act_ranked_keys_refuse_a_claim_against_an_unchanged_holder(
    d: &mut worth_query_host::Draft<'_, Shop, ActRankedKeysRefuseAClaimAgainstAnUnchangedHolder>,
) -> Result<worth_query_decl::EntityRef<Order>, worth_query_host::Error> {
    let account = d.insert(Account { number: 1 })?;
    d.insert(Order {
        account,
        position: 2,
        number: 7,
    })?;
    d.insert(Order {
        account,
        position: 1,
        number: 0,
    })
}

#[worth_query_host::action(
    name = "labels.shop.act_a_drafted_name_alone_wakes_a_ranked_holder_under_a_clean_tag",
    writes(Account, Order, Policy, Uses, Request)
)]
pub fn act_a_drafted_name_alone_wakes_a_ranked_holder_under_a_clean_tag(
    d: &mut worth_query_host::Draft<'_, Shop, ActADraftedNameAloneWakesARankedHolderUnderACleanTag>,
    order: worth_query_decl::EntityRef<Order>,
) -> Result<(), worth_query_host::Error> {
    d.delete(order)
}

#[worth_query_host::action(
    name = "labels.shop.act_a_drafted_name_alone_wakes_a_ranked_holder_under_a_clean_tag_2",
    writes(Account, Order, Policy, Uses, Request)
)]
pub fn act_a_drafted_name_alone_wakes_a_ranked_holder_under_a_clean_tag_2(
    d: &mut worth_query_host::Draft<
        '_,
        Shop,
        ActADraftedNameAloneWakesARankedHolderUnderACleanTag2,
    >,
    account: worth_query_decl::EntityRef<Account>,
) -> Result<worth_query_decl::EntityRef<Request>, worth_query_host::Error> {
    d.insert(Order {
        account,
        position: 2,
        number: 7,
    })?;
    d.insert(Request { account, number: 7 })
}

#[worth_query_host::action(
    name = "labels.shop.act_a_kept_holder_cannot_satisfy_a_request_for_its_old_key",
    writes(Account, Order, Policy, Uses, Request)
)]
pub fn act_a_kept_holder_cannot_satisfy_a_request_for_its_old_key(
    d: &mut worth_query_host::Draft<'_, Shop, ActAKeptHolderCannotSatisfyARequestForItsOldKey>,
) -> Result<
    (
        worth_query_decl::EntityRef<Order>,
        worth_query_decl::EntityRef<Request>,
    ),
    worth_query_host::Error,
> {
    let account = d.insert(Account { number: 1 })?;
    Ok((
        d.insert(Order {
            account,
            position: 1,
            number: 99,
        })?,
        d.insert(Request {
            account,
            number: 99,
        })?,
    ))
}

#[worth_query_host::action(
    name = "labels.shop.act_a_kept_holder_cannot_satisfy_a_request_for_its_old_key_2",
    writes(Account, Order, Policy, Uses, Request)
)]
pub fn act_a_kept_holder_cannot_satisfy_a_request_for_its_old_key_2(
    d: &mut worth_query_host::Draft<'_, Shop, ActAKeptHolderCannotSatisfyARequestForItsOldKey2>,
    request: worth_query_decl::EntityRef<Request>,
    order: worth_query_decl::EntityRef<Order>,
) -> Result<(), worth_query_host::Error> {
    d.set(request, Request::NUMBER, 100)?;
    d.set(order, Order::NUMBER, 100)
}

worth_program! {
    pub struct Shop;
    name:"labels.shop",


    declare: [Account,Order,Label,Policy,Request,Tag, Print,Bind, Edit, LabelNames, Labels,Tags, Uses,NamesLabel, SetPolicyCombine, SetOrderNumber, InsertAccount, InsertOrder, ActRankedKeysCanMoveInEitherDirectionInOneCommit, ActRankedKeysRefuseAClaimAgainstAnUnchangedHolder, ActADraftedNameAloneWakesARankedHolderUnderACleanTag, ActADraftedNameAloneWakesARankedHolderUnderACleanTag2, ActAKeptHolderCannotSatisfyARequestForItsOldKey, ActAKeptHolderCannotSatisfyARequestForItsOldKey2],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
fn shop() -> Home<Shop> {
    printing(false, Default::default())
}
fn watching(watch: Arc<OnceLock<EntityName>>) -> Home<Shop> {
    printing(false, watch)
}
/// Combined orders contest one label, or `refuse` to print any.
fn shop_that(refuses: bool) -> Home<Shop> {
    printing(refuses, Default::default())
}
fn printing(refuses: bool, watch: Arc<OnceLock<EntityName>>) -> Home<Shop> {
    worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config())
        // Overlapping footprints force distinct rank waves.
        .bind_footprint(Order::POSITION, 1, |_| Footprint::Keys(vec![0]))
        .bind_row_producer::<Print>(move |r, id, rows| {
            let position = r.read_field(id, Order::POSITION)?;
            let mut number = r.read_field(id, Order::NUMBER)?;
            if r.linked_field::<Uses, _, _>(id, Policy::COMBINE)?
                .unwrap_or(false)
            {
                if refuses {
                    return Err(Unprinted::Combined.into());
                }
                number = 1;
            }
            if number == 7
                && let Some(name) = watch.get()
                && matches!(
                    r.resolve_name(*name, NameSelection::Exact),
                    Ok(ResolvedName::Retired { .. })
                )
            {
                number = 0;
            }
            if number != 0 {
                let slot = rows.put(Number(number), NewLabel { position })?;
                if number == 99 {
                    rows.name(slot, NamePlan::birth::<LabelNames>(&Number(99)))?;
                } else if number == 100 {
                    rows.name(slot, NamePlan::merge_keeping(Number(99), &[]))?;
                }
            }
            Ok(number)
        })
        .bind_row_producer::<Bind>(|r, id, rows| {
            let number = r.read_field(id, Request::NUMBER)?;
            let label = rows.target::<Label>(Number(number))?.into();
            rows.put(Number(number), NewTag { label })?;
            Ok(number)
        })
        .open()
        .unwrap()
        .0
}

#[test]
fn ranked_keys_can_move_in_either_direction_in_one_commit() {
    let home = shop();
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let ((early, late), _) = s
        .act(Run::fresh(
            ActRankedKeysCanMoveInEitherDirectionInOneCommit {},
        ))
        .and_then(Acted::executed)
        .unwrap();
    let opening = s.pin().unwrap();
    let tag = opening.query(Tags).unwrap().rows()[0].id().unwrap();
    let original = opening.row(tag).unwrap().label;
    for (from, to, position) in [(late, early, 1), (early, late, 2)] {
        s.act(Run::fresh(Edit {
            op: LabelEditOp::SwapOrderNumbers { to, from },
        }))
        .and_then(Acted::executed)
        .unwrap();
        let pin = s.pin().unwrap();
        let labels = pin.query(Labels).unwrap();
        assert_eq!(labels.rows().len(), 1);
        assert_eq!(labels.rows()[0].id().unwrap(), original);
        assert_eq!(pin.row(tag).unwrap().label, original);
        assert!(pin.edge::<NamesLabel>(tag, original).unwrap());
        assert_eq!(
            pin.get_row(labels.rows()[0].id().unwrap())
                .unwrap()
                .unwrap()
                .position,
            position
        );
    }
}

/// Combines the orders of an account the editor may see, or that is
/// `hidden`, and returns the refusal and the first order.
fn combine(home: &Home<Shop>, hidden: bool, reverse: bool) -> (Error, EntityId) {
    let admin = principal(home, "admin", OWNER);
    let who = principal(home, "editor", OWNER);
    let other = EDITED_ELSEWHERE[0];
    grant(home, ("private", admin), OWNER, GrantTarget::Scope(other));
    let seeded = home
        .session(admin)
        .unwrap()
        .act(Run::fresh(Edit {
            op: LabelEditOp::SeedCombineOrders {
                scope_raw: if hidden { other } else { SCOPE }.get(),
                reverse,
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let (policy, first) = (seeded.policy.unwrap(), seeded.first_order.unwrap());
    let s = home.session(who).unwrap();
    let head = s.pin().unwrap().commit();
    let err = s
        .act(Run::fresh(SetPolicyCombine {
            row: policy,
            value: true,
        }))
        .err()
        .unwrap();
    assert_eq!(s.pin().unwrap().commit(), head);
    (err, first)
}

#[test]
fn ranked_keys_report_the_first_contesting_subject() {
    for reverse in [false, true] {
        let (err, first) = combine(&shop(), false, reverse);
        assert!(
            matches!(worth_query_runtime::error_inner(&err), worth_query_runtime::ErrorInner::Relational(inner) if matches!(inner.as_ref(), worth_relational::Error::ContestedKey{row:"labels.label",subject} if *subject==first)),
            "{err:?}"
        );
    }
}
/// Whether a hidden order broke a law of its rows or refused to be printed
/// is as hidden as the order.
#[test]
fn disclosure_twins_hide_the_ranked_keys_contest_in_both_orders() {
    for reverse in [false, true] {
        let told = [false, true].map(|refuses| {
            let (err, _) = combine(&shop_that(refuses), true, reverse);
            assert!(
                matches!(err, ref e if e.code() == "HOST_RELEASE_UNAVAILABLE"),
                "{err:?}"
            );
            format!("{err:?} {err} {:?} {:?}", err.kind(), err.spec().code)
        });
        assert_eq!(told[0], told[1]);
    }
    let (shown, _) = combine(&shop_that(true), false, false);
    assert!(
        matches!(shown, ref e if e.category() == worth_query_host::ErrorKind::ProducerRefusal),
        "{shown:?}"
    );
}

#[test]
fn ranked_keys_refuse_a_claim_against_an_unchanged_holder() {
    let home = shop();
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let (early, _) = s
        .act(Run::fresh(
            ActRankedKeysRefuseAClaimAgainstAnUnchangedHolder {},
        ))
        .and_then(Acted::executed)
        .unwrap();
    let err = s
        .act(Run::fresh(SetOrderNumber {
            row: early,
            value: 7,
        }))
        .err()
        .unwrap();
    assert!(
        matches!(worth_query_runtime::error_inner(&err), worth_query_runtime::ErrorInner::Relational(inner) if matches!(inner.as_ref(), worth_relational::Error::ContestedKey{row:"labels.label",subject} if *subject==early.id())),
        "{err:?}"
    );
}

#[test]
fn a_drafted_name_alone_wakes_a_ranked_holder_under_a_clean_tag() {
    let watch = Arc::new(OnceLock::new());
    let home = watching(watch.clone());
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let (account, _) = s
        .act(Run::fresh(InsertAccount {
            scope: None,
            number: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("retirement").unwrap();
    branches.switch(draft).unwrap();
    let (order, _) = s
        .act(Run::fresh(InsertOrder {
            scope: None,
            account,
            position: 1,
            number: 99,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let label = pin.query(Labels).unwrap().rows()[0].id().unwrap();
    watch
        .set(pin.name_of(label.id()).unwrap().unwrap())
        .unwrap();
    s.act(Run::fresh(
        ActADraftedNameAloneWakesARankedHolderUnderACleanTag { order },
    ))
    .unwrap();
    branches.switch(MAIN).unwrap();
    let (_request, _) = s
        .act(Run::fresh(
            ActADraftedNameAloneWakesARankedHolderUnderACleanTag2 { account },
        ))
        .and_then(Acted::executed)
        .unwrap();
    let head = s.pin().unwrap().commit();
    for result in [
        branches
            .review(worth_query_host::ReviewTarget::Merge(draft))
            .map(drop),
        branches.merge_branch(draft, None, None).map(drop),
    ] {
        assert!(
            matches!(&result, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
    }
}

#[test]
fn a_kept_holder_cannot_satisfy_a_request_for_its_old_key() {
    let home = shop();
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let ((order, request), _) = s
        .act(Run::fresh(
            ActAKeptHolderCannotSatisfyARequestForItsOldKey {},
        ))
        .and_then(Acted::executed)
        .unwrap();
    let before = s.pin().unwrap();
    let holder = before.query(Labels).unwrap().rows()[0].id().unwrap();
    let name = before.name_of(holder.id()).unwrap().unwrap();
    let broken = s
        .act(Run::fresh(SetOrderNumber {
            row: order,
            value: 100,
        }))
        .and_then(Acted::executed);
    assert!(
        matches!(&broken, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
        "{broken:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before.commit());
    s.act(Run::fresh(
        ActAKeptHolderCannotSatisfyARequestForItsOldKey2 { request, order },
    ))
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let tag = pin.query(Tags).unwrap().rows()[0].id().unwrap();
    assert_eq!(pin.row(tag).unwrap().label, holder);
    assert_eq!(pin.name_of(holder.id()).unwrap(), Some(name));
}
