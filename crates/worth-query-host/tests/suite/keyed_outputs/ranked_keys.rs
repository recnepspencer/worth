//! The rank sets evaluation order. An owner has one label for each number
//! across all its orders, even when the later rank relinquishes it.
use super::*;
use crate::suite::fixture::{grant, EDITED_ELSEWHERE, OWNER, SCOPE};
use worth_query_decl::{Footprint, WorthKey};
use worth_query_host::{EntityId, GrantTarget};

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

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "labels.unprinted")]
pub enum Unprinted {
    #[worth(say = "combined orders are not printed")]
    Combined,
}
#[derive(WorthProducer)]
#[worth(producer="labels.print", subject = Order, output=u64, refusal=Unprinted, emits(Label), rank=Order::POSITION, owner=Order::ACCOUNT, linked(Uses,Policy::COMBINE), reads(Order::{NUMBER, POSITION}))]
pub struct Print;
#[derive(WorthAction)]
#[worth(action = "labels.edit", writes(Account, Order, Policy, Uses))]
pub struct Edit {}
#[derive(WorthQuery)]
#[worth(query="labels.all",from=Label,public,order_by(position))]
pub struct Labels;
worth_program! {
    pub struct Shop;
    name:"labels.shop",entities:[Account,Order,Label,Policy],relations:[Uses],
    producers:[Print],actions:[Edit],queries:[Labels],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
fn shop() -> Home<Shop> {
    shop_that(false)
}

/// Combined orders contest one label, or `refuse` to print any.
fn shop_that(refuses: bool) -> Home<Shop> {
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
            if number != 0 {
                rows.put(Number(number), NewLabel { position })?;
            }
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
