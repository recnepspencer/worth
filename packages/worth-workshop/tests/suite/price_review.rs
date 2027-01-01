//! A supplier's price change beyond tolerance waits on an intake, never on
//! `MAIN`. It lands only when the buyer has stood behind the new price
//! with a fresh WebAuthn step-up, the buyer approved the merge and the
//! lead, someone else, landed it; the intake goes with it. A concurrent
//! revision on `MAIN` surfaces as a conflict in the review. Nothing sets a
//! price on `MAIN` around the step-up: not a bare revision, and not the
//! sync plugin, which writes no line at all.
use worth_jobs::{InboxStatus, PluginHost};
use worth_query_decl::{BoundedVec, Label};
use worth_query_host::{
    BranchId, FreshAuthProof, IdempotencyKey, RefusalKind, ReviewedHead, Session,
};
use worth_query_ops::HomeWorker;
use worth_workshop::PoLine;
use worth_workshop::{AcceptPrice, DraftLine, DraftOrder, Error, PriceEvent, Sku, Workshop};

use super::desk_world::{Test, World, BOLTS, BOLT_PRICE, ORDER};

const QUOTED: i64 = 140;
/// A price within 5% of the bolt's.
const ABSORBED: i64 = 130;

/// The buyer's order 1 drafted, the supplier's new bolt price quarantined.
fn quarantined(w: &World) -> Test<(HomeWorker<'static, Workshop>, BranchId)> {
    w.draft(ORDER)?;
    let absorbed = PriceEvent {
        number: ORDER,
        line: BOLTS.1,
        seq: 1,
        unit_price_cents: ABSORBED,
    };
    let relayed = w.price_change("price-0", &absorbed)?;
    assert!(relayed.is_none(), "the supplier absorbs a move within 5%");
    let (mut worker, _) = w.worker()?;
    let key = w.reprice("price-1", BOLTS, 1, QUOTED)?;
    w.pump(&mut worker, || {
        Ok(!matches!(w.prices.status(key)?, InboxStatus::Accepted))
    })?;
    let InboxStatus::Quarantined { branch_id } = w.prices.status(key)? else {
        return Err(format!("{:?}", w.prices.status(key)?).into());
    };
    Ok((worker, branch_id))
}

fn bolt(w: &World) -> Test<(i64, i64)> {
    let order = w.order(ORDER)?;
    let line = order.lines.first().ok_or("a bolt line")?;
    Ok((line.unit_price_cents, line.approved_unit_price_cents))
}

/// Whether `refusal` is `MAIN`'s price gate refusing an unapproved price.
fn gated(refusal: &worth_query_host::Error) -> bool {
    gated_for(refusal, "unapproved_price")
}

/// Whether `refusal` is `MAIN`'s price gate, refusing for `reason`.
fn gated_for(refusal: &worth_query_host::Error, reason: &str) -> bool {
    refusal.kind() == RefusalKind::Gate && refusal.spec().gate_reason == Some(reason)
}

fn accept_bolts(
    buyer: &Session<Workshop>,
    reviewed: &ReviewedHead,
    key: IdempotencyKey,
    price: i64,
    proof: Option<&FreshAuthProof>,
) -> Result<(), worth_query_host::Error> {
    let plan = buyer.plan_reviewed(
        reviewed,
        key,
        AcceptPrice {
            line: PoLine::at(BOLTS)?,
            price,
        },
    )?;
    buyer.execute(&plan, proof)
}

/// Whether `refusal` is a write to rows its writer's grants do not open,
/// refused before any gate: an insert as out of reach, a change to a row
/// as though the row were not there.
fn unwritable_host(refusal: &worth_query_host::Error) -> bool {
    let kinds = [RefusalKind::Authz, RefusalKind::NotFound];
    kinds.contains(&refusal.kind())
}

fn unwritable(refusal: &Error) -> bool {
    match refusal {
        Error::Home(e) => unwritable_host(e),
        Error::Jobs(e) => matches!(&**e, worth_jobs::Error::Home(h) if unwritable_host(h)),
        Error::Identity(_) | Error::Http(_) | Error::Wire(_) | Error::UnknownOrder(_) => false,
    }
}

fn refused_by_gate<T>(result: Result<T, Error>) -> bool {
    match result {
        Err(Error::Jobs(e)) => matches!(&*e, worth_jobs::Error::Home(h) if gated(h)),
        Err(Error::Home(e)) => gated(&e),
        _ => false,
    }
}

#[test]
fn a_price_beyond_tolerance_lands_only_after_step_up_and_a_distinct_approval() -> Test {
    let mut w = World::open()?;
    let (_worker, intake) = quarantined(&w)?;
    assert_eq!(w.desk.price_intakes()?, [intake]);
    assert_eq!(bolt(&w)?, (BOLT_PRICE, BOLT_PRICE), "MAIN holds none of it");
    let (buyer, lead) = (w.buyer_session()?, w.session(w.lead)?);
    let review = w.desk.review(&buyer, intake)?;
    assert!(review.conflicts().is_empty());
    // No quorum: the lead alone lands nothing.
    assert!(w
        .desk
        .land(&lead, w.desk.review(&lead, intake)?, None)
        .is_err());
    // The buyer approves the merge but never stood behind the price: the
    // gate on MAIN refuses it.
    let approval = w.desk.approve(&buyer, &review)?;
    let refused = w
        .desk
        .land(&lead, w.desk.review(&lead, intake)?, Some(&approval));
    assert!(refused_by_gate(refused), "the unapproved price is gated");
    assert!(
        w.desk
            .land(&buyer, w.desk.review(&buyer, intake)?, Some(&approval))
            .is_err(),
        "nor lands its own"
    );
    use worth_query_ops::OpsSessionExt;
    // Standing behind it takes a step-up, which is spent once.
    let shown = buyer.durable_shown()?;
    let saved = shown.review_token()?;
    let key = IdempotencyKey::unbounded([18; 32]);
    let unproven = accept_bolts(&buyer, shown.head(), key, QUOTED, None);
    assert!(matches!(
        &unproven,
        Err(e) if e.step_up_subject().is_some()
    ));
    let plan = buyer.plan_reviewed(
        shown.head(),
        key,
        AcceptPrice {
            line: PoLine::at(BOLTS)?,
            price: QUOTED,
        },
    )?;
    let proof = w.step_up(&plan)?;
    accept_bolts(&buyer, shown.head(), key, QUOTED, Some(&proof))?;
    drop(shown);
    let reviewed = buyer.decode_reviewed_head(&saved)?;
    // Current step-up authorization precedes receipt lookup.
    let fresh = w.step_up(&plan)?;
    let (_, publication) =
        buyer.observe_publication(|s| accept_bolts(s, &reviewed, key, QUOTED, Some(&fresh)))?;
    assert!(publication.is_none());
    let changed = buyer.plan_reviewed(
        &reviewed,
        key,
        AcceptPrice {
            line: PoLine::at(BOLTS)?,
            price: QUOTED + 1,
        },
    )?;
    let changed_proof = w.step_up(&changed)?;
    assert!(matches!(
        buyer
            .execute(&changed, Some(&changed_proof))
            .map_err(worth_query_host::Refused::from),
        Err(worth_query_host::Refused::IdempotencyConflict {})
    ));
    // A fresh request still needs an unspent step-up.
    let next = buyer.durable_shown()?;
    assert!(accept_bolts(
        &buyer,
        next.head(),
        IdempotencyKey::unbounded([19; 32]),
        QUOTED,
        Some(&proof)
    )
    .is_err());
    assert_eq!(bolt(&w)?, (BOLT_PRICE, QUOTED));
    // MAIN moved, so the buyer reviews and approves again.
    let review = w.desk.review(&buyer, intake)?;
    let approval = w.desk.approve(&buyer, &review)?;
    w.desk
        .land(&lead, w.desk.review(&lead, intake)?, Some(&approval))?;
    assert_eq!(bolt(&w)?, (QUOTED, QUOTED));
    assert_eq!(
        w.order(ORDER)?.total_cents,
        worth_query_host::Whole::Known(100 * QUOTED + 100 * 40)
    );
    assert!(
        w.desk.price_intakes()?.is_empty(),
        "the intake went with it"
    );
    Ok(())
}

#[test]
fn a_concurrent_revision_on_main_surfaces_a_conflict_in_the_review() -> Test {
    let mut w = World::open()?;
    let (_worker, intake) = quarantined(&w)?;
    let buyer = w.buyer_session()?;
    use worth_query_ops::OpsSessionExt;
    let stale = buyer.durable_shown()?;
    w.draft(ORDER + 1)?;
    let key = IdempotencyKey::unbounded([21; 32]);
    let proof = w.step_up(&buyer.plan_reviewed(
        stale.head(),
        key,
        AcceptPrice {
            line: PoLine::at(BOLTS)?,
            price: 130,
        },
    )?)?;
    let moved = accept_bolts(&buyer, stale.head(), key, 130, Some(&proof));
    assert!(matches!(
        moved,
        Err(ref e) if e.is_lost_race()
    ));
    let proof = w.step_up(&buyer.plan_reviewed(
        buyer.durable_shown()?.head(),
        key,
        AcceptPrice {
            line: PoLine::at(BOLTS)?,
            price: 130,
        },
    )?)?;
    accept_bolts(
        &buyer,
        buyer.durable_shown()?.head(),
        key,
        130,
        Some(&proof),
    )?;
    w.desk.revise_price(&buyer, BOLTS, 130)?;
    let review = w.desk.review(&buyer, intake)?;
    let conflicts = review.conflicts().len();
    assert!(conflicts > 0, "the review names the conflict");
    w.desk.reject(&w.session(w.lead)?, intake)?;
    assert!(w.desk.price_intakes()?.is_empty());
    assert_eq!(bolt(&w)?, (130, 130));
    Ok(())
}

#[test]
fn a_price_written_straight_onto_main_lands_only_once_stepped_up_to() -> Test {
    let mut w = World::open()?;
    w.draft(ORDER)?;
    let buyer = w.buyer_session()?;
    let line = PoLine::at((BOLTS.0, BOLTS.1))?;
    use worth_query_ops::OpsSessionExt;
    let direct = buyer.act(PoLine::edit(line).unit_price_cents(QUOTED));
    assert!(
        matches!(&direct, Err(e) if gated(e)),
        "{:?}",
        direct.map(drop)
    );
    // Nor does the buyer's own revision before it stood behind the price.
    let revised = w.desk.revise_price(&buyer, BOLTS, QUOTED);
    assert!(refused_by_gate(revised), "a revision is gated too");
    assert_eq!(bolt(&w)?, (BOLT_PRICE, BOLT_PRICE));
    // Once the buyer steps up to approve it, the revision lands.
    let proof = w.step_up(&buyer.plan_reviewed(
        buyer.durable_shown()?.head(),
        IdempotencyKey::unbounded([21; 32]),
        AcceptPrice {
            line: PoLine::at(BOLTS)?,
            price: QUOTED,
        },
    )?)?;
    accept_bolts(
        &buyer,
        buyer.durable_shown()?.head(),
        IdempotencyKey::unbounded([21; 32]),
        QUOTED,
        Some(&proof),
    )?;
    w.desk.revise_price(&buyer, BOLTS, QUOTED)?;
    assert_eq!(bolt(&w)?, (QUOTED, QUOTED));
    Ok(())
}

#[test]
fn the_sync_plugins_own_session_writes_no_line_on_main() -> Test {
    let w = World::open()?;
    w.draft(ORDER)?;
    let sync = PluginHost::open_session(w.desk.home(), w.sync.installed.plugin_id())?;
    let line = PoLine::at((BOLTS.0, BOLTS.1))?;
    let revised = sync.act(PoLine::edit(line).unit_price_cents(QUOTED));
    assert!(
        matches!(&revised, Err(e) if unwritable_host(e)),
        "{:?}",
        revised.map(drop)
    );
    let total = w.order(ORDER)?.total_cents;
    let sku = Sku::new("ROGUE")?;
    let drafted = sync.act(DraftOrder {
        number: ORDER + 10,
        supplier: Label::new("Rogue")?,
        budget_cents: 1,
        internal_note: Label::new("rogue")?,
        lines: BoundedVec::new(vec![DraftLine {
            sku,
            quantity: 1,
            unit_price_cents: 1,
        }])?,
    });
    assert!(
        matches!(&drafted, Err(e) if unwritable(e)),
        "{:?}",
        drafted.map(drop)
    );
    assert_eq!(bolt(&w)?, (BOLT_PRICE, BOLT_PRICE));
    let order = w.order(ORDER)?;
    assert_eq!(order.lines.len(), 2, "no line was added");
    assert_eq!(order.total_cents, total);
    Ok(())
}

#[test]
fn price_step_up_refuses_a_substituted_amount_without_spending_the_proof() -> Test {
    use worth_query_ops::OpsSessionExt;
    let mut w = World::open()?;
    w.draft(ORDER)?;
    let buyer = w.buyer_session()?;
    let shown = buyer.durable_shown()?;
    let key = IdempotencyKey::unbounded([42; 32]);
    let proof = w.step_up(&buyer.plan_reviewed(
        shown.head(),
        key,
        AcceptPrice {
            line: PoLine::at(BOLTS)?,
            price: 1_000,
        },
    )?)?;
    let changed = accept_bolts(&buyer, shown.head(), key, 100_000, Some(&proof));
    assert!(
        matches!(changed, Err(ref e) if e.step_up_subject() == Some(PoLine::at(BOLTS)?.id())),
        "{changed:?}"
    );
    accept_bolts(&buyer, shown.head(), key, 1_000, Some(&proof))?;
    assert_eq!(bolt(&w)?, (BOLT_PRICE, 1_000));
    Ok(())
}

#[test]
fn reviewed_http_price_requires_the_disclosed_page_and_a_passkey_for_exact_cents() -> Test {
    use super::buyer::{binary, Browser};
    use super::wire::request;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
    let mut w = World::open()?;
    w.draft(ORDER)?;
    let buyer = w.buyer_session()?;
    let head = buyer.review_position()?;
    let price_plan = |price| -> Test<_> {
        Ok(buyer.plan_reviewed_query(
            &head,
            AcceptPrice {
                line: PoLine::at(BOLTS)?,
                price,
            },
        )?)
    };
    let token = w.buyer.token.clone();
    let page = w.buyer_door.get("/desk/lines", &token)?;
    assert_eq!(page.status, 200, "{}", page.text()?);
    let tag = page.header("ETag").ok_or("missing page ETag")?;
    let line = BASE.encode(PoLine::at(BOLTS)?.id().to_le_bytes());
    let path = format!("/desk/lines/{line}/accept-price");
    let post = |price: i64, review: bool, proof: &str| {
        let mut head =
            format!("Authorization: Bearer {token}\r\nContent-Type: application/json\r\n");
        if review {
            head.push_str(&format!("If-Match: {tag}\r\n"));
        }
        if !proof.is_empty() {
            head.push_str(&format!("Worth-Proof: {proof}\r\n"));
        }
        w.buyer_door.exchange(&request(
            "POST",
            &path,
            &head,
            format!(r#"{{"price":{price}}}"#).as_bytes(),
        ))
    };
    assert_eq!(post(1000, false, "")?.status, 428);
    let challenge = post(1000, true, "")?;
    assert_eq!(challenge.status, 401, "{}", challenge.text()?);
    let (assertion, intent, target) = w.buyer.assertion(&w.buyer_door, &price_plan(1000)?)?;
    let expected = worth_http::StepUpChallenge::new(intent, [target]).header_value();
    assert_eq!(
        challenge.header("WWW-Authenticate"),
        Some(expected.as_str())
    );
    let wrong = post(100000, true, &BASE.encode(binary(&assertion)?))?;
    assert_eq!(wrong.status, 401);
    assert_ne!(
        wrong.header("WWW-Authenticate"),
        challenge.header("WWW-Authenticate")
    );
    assert_eq!(bolt(&w)?.1, BOLT_PRICE);
    let (assertion, ..) = w.buyer.assertion(&w.buyer_door, &price_plan(1000)?)?;
    let result = post(1000, true, &BASE.encode(binary(&assertion)?))?;
    assert_eq!(result.status, 200, "{}", result.text()?);
    assert_eq!(bolt(&w)?.1, 1000);
    let (assertion, ..) = w.buyer.assertion(&w.buyer_door, &price_plan(100000)?)?;
    assert_eq!(
        post(100000, true, &BASE.encode(binary(&assertion)?))?.status,
        412
    );
    assert_eq!(bolt(&w)?.1, 1000);
    Ok(())
}

#[test]
fn desk_client_requires_review_and_posts_exact_integer_tokens() -> Test {
    use worth_workshop::Desk;
    let api = Desk::openapi()?;
    assert!(
        api.contains("Worth-Proof") && api.contains("WWW-Authenticate") && api.contains("\"428\"")
    );
    let root = std::env::temp_dir()
        .canonicalize()?
        .join(format!("desk-client-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    Desk::typescript()?.sync_dir(&root)?;
    std::fs::write(
        root.join("purchase.ts"),
        r#"
import {post_desk_lines_line_accept_price as accept, get_desk_lines as lines, type ActionAdapter} from './index';
async function purchase() {
  const price = 9223372036854775807n;
  const send: ActionAdapter = async (_, path, body, headers) => {
    if (path !== '/desk/lines/abc/accept-price' || body !== '{"price":9223372036854775807}' ||
        headers['If-Match'] !== '"review"' || headers['Worth-Proof'] !== 'proof') throw Error('wrong wire request');
    return {status: 200, body: '{"outcome":"Executed","result":null}'};
  };
  const input = {line:'abc', price};
  if (false) {
    // @ts-expect-error a reviewed action has no unguarded overload
    await accept(send, input);
    // @ts-expect-error cents never pass through a JS number
    await accept(send, {line:'abc', price:42}, {ifMatch:'x'});
  }
  const result = await accept(send, input, {ifMatch:'"review"', proof:'proof'});
  if (!result.ok || result.outcome !== 'Executed' || result.value !== null) throw Error('bad result');
  const read = await lines(async () => ({status:200, etag:'"page"', body:
    '{"rows":[{"id":"abc","fields":{"po":"ref","number":1,"line":1,"sku":"bolt","quantity":3,"unit_price_cents":10,"approved_unit_price_cents":9223372036854775807,"line_total_cents":30}}],"next_cursor":null}'}));
  if (!read.ok || read.value[0].fields.approved_unit_price_cents !== price) throw Error('rounded price');
}
void purchase();
"#,
    )?;
    let tsc = std::process::Command::new(if cfg!(windows) { "tsc.cmd" } else { "tsc" })
        .current_dir(&root)
        .args([
            "--strict",
            "--noUnusedLocals",
            "--target",
            "ES2022",
            "--module",
            "Node16",
            "purchase.ts",
        ])
        .status()?;
    assert!(tsc.success());
    let node = std::process::Command::new("node")
        .current_dir(&root)
        .arg("purchase.js")
        .status()?;
    std::fs::remove_dir_all(root)?;
    assert!(node.success());
    Ok(())
}
