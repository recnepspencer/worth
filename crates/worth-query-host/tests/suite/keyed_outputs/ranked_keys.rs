//! The rank sets evaluation order. An owner has one label for each number
//! across all its orders, even when the later rank relinquishes it.
use super::*;
use crate::suite::fixture::{grant, EDITED_ELSEWHERE, OWNER, SCOPE};
use std::sync::{Arc, OnceLock};
use worth_query_decl::{Footprint, WorthKey};
use worth_query_decl::{WorthNameRole, WorthNamingScheme};
use worth_query_host::{
    EntityId, EntityName, GrantTarget, NamePlan, NameSelection, ReferenceBreach, ResolvedName,
};
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "labels.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}
#[derive(WorthNamingScheme)]
#[worth(scheme = "labels.names", entity = Label, role = Role)]
pub struct LabelNames;

#[derive(WorthSchema)]
#[worth(entity = "labels.account")]
pub struct Account {
    pub number: u64,
}
#[derive(WorthSchema)]
#[worth(entity="labels.order",disclosed_with=Account,via=account)]
pub struct Order {
    pub account: EntityRef<Account>,
    pub position: u64,
    pub number: u64,
}
#[derive(WorthSchema)]
#[worth(entity = "labels.policy")]
pub struct Policy {
    #[worth(public_projection)]
    pub combine: bool,
}
#[derive(WorthSchema)]
#[worth(relation="labels.uses",from=Order,to=Policy,max_out=1,cross_context)]
pub struct Uses;

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(key="labels.number",version=1,life=owner)]
pub struct Number(u64);
#[derive(WorthSchema)]
#[worth(entity="labels.label",disclosed_with=Account,via=account,emitted_key=Number)]
pub struct Label {
    pub account: EntityRef<Account>,
    pub position: u64,
}

#[derive(WorthSchema)]
#[worth(entity="labels.request", disclosed_with=Account, via=account)]
pub struct Request {
    pub account: EntityRef<Account>,
    pub number: u64,
}
#[derive(WorthSchema)]
#[worth(entity="labels.tag",disclosed_with=Account,via=account,local_key=Number)]
pub struct Tag {
    pub account: EntityRef<Account>,
    #[worth(link=NamesLabel)]
    pub label: EntityRef<Label>,
}
#[derive(WorthSchema)]
#[worth(relation="labels.names_label",from=Tag,to=Label,max_out=1,on_delete=block)]
pub struct NamesLabel;
#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "labels.unprinted")]
pub enum Unprinted {
    #[worth(say = "combined orders are not printed")]
    Combined,
}
#[derive(WorthProducer)]
#[worth(producer="labels.bind", subject = Request, emits(Tag), targets(Label), output=u64, reads(Request::NUMBER))]
pub struct Bind;
#[derive(WorthQuery)]
#[worth(query="labels.tags",from=Tag,public,order_by(label))]
pub struct Tags;
#[derive(WorthProducer)]
#[worth(producer="labels.print", subject = Order, output=u64, refusal=Unprinted, emits(Label), rank=Order::POSITION, owner=Order::ACCOUNT, linked(Uses,Policy::COMBINE), reads(Order::{NUMBER, POSITION}), names(LabelNames))]
pub struct Print;
#[derive(WorthAction)]
#[worth(action = "labels.edit", writes(Account, Order, Policy, Uses, Request))]
pub struct Edit {}
#[derive(WorthQuery)]
#[worth(query="labels.all",from=Label,public,order_by(position))]
pub struct Labels;
worth_program! {
    pub struct Shop;
    name:"labels.shop",entities:[Account,Order,Label,Policy,Request,Tag],relations:[Uses,NamesLabel],
    producers:[Print,Bind],actions:[Edit],queries:[Labels,Tags],naming:[LabelNames],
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
    Home::<Shop>::builder(RamMedia::new(&RamDisk::new()), config())
        // Overlapping footprints force distinct rank waves.
        .footprint(Order::POSITION, |_| Footprint::Keys(vec![0]))
        .produce_rows::<Print>(move |r, id, rows| {
            let position = r.field(id, Order::POSITION)?;
            let mut number = r.field(id, Order::NUMBER)?;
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
        .produce_rows::<Bind>(|r, id, rows| {
            let number = r.field(id, Request::NUMBER)?;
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        })
        .and_then(Acted::executed)
        .unwrap();
    let opening = s.pin().unwrap();
    let tag = opening.query(Tags).unwrap().rows()[0].id().unwrap();
    let original = opening.row(tag).unwrap().label;
    for (from, to, position) in [(late, early, 1), (early, late, 2)] {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(to, Order::NUMBER, 7)?;
            d.set(from, Order::NUMBER, 0)
        })
        .and_then(Acted::executed)
        .unwrap();
        let pin = s.pin().unwrap();
        let labels = pin.query(Labels).unwrap();
        assert_eq!(labels.rows().len(), 1);
        assert_eq!(labels.rows()[0].id().unwrap(), original);
        assert_eq!(pin.row(tag).unwrap().label, original);
        assert!(pin.edge::<NamesLabel>(tag, original).unwrap());
        assert_eq!(
            pin.get(labels.rows()[0].id().unwrap())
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
    let ((policy, first), _) = home
        .session(admin)
        .unwrap()
        .act::<Edit, _>(Run::Fresh, admin, None, |d| {
            let policy = d.insert(Policy { combine: false })?;
            d.in_scope(if hidden { other } else { SCOPE });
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
            Ok((policy, ids.into_iter().min().unwrap()))
        })
        .and_then(Acted::executed)
        .unwrap();
    let s = home.session(who).unwrap();
    let head = s.pin().unwrap().commit();
    let err = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(policy, Policy::COMBINE, true)
        })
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
            matches!(err,Error::ContestedKey{row:"labels.label",subject} if subject==first),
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
            assert!(matches!(err, Error::ReleaseUnavailable), "{err:?}");
            format!("{err:?} {err} {:?} {:?}", err.kind(), err.spec().code)
        });
        assert_eq!(told[0], told[1]);
    }
    let (shown, _) = combine(&shop_that(true), false, false);
    assert!(matches!(shown, Error::ProducerRefused(_)), "{shown:?}");
}

#[test]
fn ranked_keys_refuse_a_claim_against_an_unchanged_holder() {
    let home = shop();
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let (early, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        })
        .and_then(Acted::executed)
        .unwrap();
    let err = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| d.set(early, Order::NUMBER, 7))
        .err()
        .unwrap();
    assert!(
        matches!(err,Error::ContestedKey{row:"labels.label",subject} if subject==early.id()),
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| d.insert(Account { number: 1 }))
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("retirement").unwrap();
    branches.switch(draft).unwrap();
    let (order, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Order {
                account,
                position: 1,
                number: 99,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let label = pin.query(Labels).unwrap().rows()[0].id().unwrap();
    watch
        .set(pin.name_of(label.id()).unwrap().unwrap())
        .unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(order))
        .unwrap();
    branches.switch(MAIN).unwrap();
    let (request, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Order {
                account,
                position: 2,
                number: 7,
            })?;
            d.insert(Request { account, number: 7 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let head = s.pin().unwrap().commit();
    for result in [
        branches.review(draft).map(drop),
        branches.merge_branch(draft, None, None).map(drop),
    ] {
        assert!(
            matches!(&result,Err(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Withdrawn && b.subject==request.id()),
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = s.pin().unwrap();
    let holder = before.query(Labels).unwrap().rows()[0].id().unwrap();
    let name = before.name_of(holder.id()).unwrap().unwrap();
    let broken = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| d.set(order, Order::NUMBER, 100))
        .and_then(Acted::executed);
    assert!(
        matches!(&broken,Err(Error::BrokenReference(b)) if b.subject == request.id() && b.breach==ReferenceBreach::Withdrawn),
        "{broken:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before.commit());
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(request, Request::NUMBER, 100)?;
        d.set(order, Order::NUMBER, 100)
    })
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let tag = pin.query(Tags).unwrap().rows()[0].id().unwrap();
    assert_eq!(pin.row(tag).unwrap().label, holder);
    assert_eq!(pin.name_of(holder.id()).unwrap(), Some(name));
}
