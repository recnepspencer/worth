//! Compare whole HTTP answers, including status, headers and encoded id.
use super::bank::{
    open, request, step, Auth, Bank, Customer, CustomerKey, DepositCustomer, SeedHiddenCustomers,
    Test, HIDDEN, MAIN_SCOPE,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use worth_http::{HttpLimits, WorthHttpRouter, WorthHttpServer};
use worth_query_decl::lowering::WorthGate;
use worth_query_decl::{
    BoundedString, BoundedVec, BranchProtection, EntityRef, Landing, Scope, ScopeRows, Violation,
};
use worth_query_host::{Run, SnapshotRead, MAIN};

pub struct Number<const EARLY: bool>;

impl<const EARLY: bool> WorthGate for Number<EARLY> {
    const NAME: &'static str = if EARLY {
        "bank.reserved"
    } else {
        "bank.number"
    };
    const REASONS: &'static [&'static str] = &["reserved", "incomplete"];
    type Entity = Customer;

    fn prepare_scope(_: &Landing) -> Scope<Customer> {
        Scope::table()
    }

    fn check(
        _: &Landing,
        _: &Scope<Customer>,
        rows: ScopeRows<'_, Customer>,
    ) -> Result<(), Violation> {
        for row in rows.iter() {
            let reason = match row.get(Customer::NUMBER)? {
                -11 => "reserved",
                -12 if !EARLY => "incomplete",
                _ => continue,
            };
            return Err(Violation::with_subject(reason, row.id()));
        }
        Ok(())
    }
}

fn visible() -> Test<EntityRef<Customer>> {
    let key = CustomerKey(BoundedString::new("visible")?);
    Ok(EntityRef::keyed(MAIN_SCOPE, &key)?)
}

fn reply(count: usize, number: i64) -> Test<Vec<u8>> {
    let world = open()?;
    let g = worth_query_ops::OpsHome::new(&world.home).governance();
    let policy = g.protection(MAIN)?;
    g.protect(MAIN, BranchProtection::open())?;
    let vis = visible()?;
    let mut keys = Vec::new();
    if count > 0 {
        for n in 0_u32..1000 {
            let key = BoundedString::new(format!("k{n}"))?;
            if EntityRef::<Customer>::keyed(HIDDEN, &CustomerKey(key.clone()))? < vis {
                keys.push(key);
                if keys.len() == count {
                    break;
                }
            }
        }
    }
    assert_eq!(keys.len(), count);
    if count > 0 {
        world
            .home
            .session(world.teller)?
            .act(Run::fresh(SeedHiddenCustomers {
                keys: BoundedVec::new(keys)?,
            }))?
            .executed()?;
    }
    g.protect(MAIN, policy)?;
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.action::<DepositCustomer>("/number")?;
    let server = WorthHttpServer::new(world.home.clone(), routes, Auth, HttpLimits::default())?;
    let mut reactor = server.reactor()?;
    let id = reactor.connect(None)?;
    let reply = step(
        &mut reactor,
        id,
        &request(
            "POST",
            "/number",
            "Idempotency-Key: number\r\n",
            &serde_json::json!({"amount":number}).to_string(),
        ),
    )?;
    assert!(!world.home.session(world.teller)?.pin()?.exists(vis)?);
    Ok(reply)
}

#[test]
fn visible_failure_wins_over_earlier_hidden_rules_and_lower_ids() -> Test {
    let plain = reply(0, -12)?;
    assert_eq!(plain, reply(5, -12)?);
    let text = std::str::from_utf8(&plain)?;
    assert!(text.starts_with("HTTP/1.1 409 "), "{text}");
    let (_, body) = text.split_once("\r\n\r\n").ok_or("no body")?;
    let problem: serde_json::Value = serde_json::from_str(body)?;
    assert_eq!(
        problem.get("gate_reason"),
        Some(&serde_json::json!("incomplete"))
    );
    let encoded = URL_SAFE_NO_PAD.encode(visible()?.id().to_le_bytes());
    assert_eq!(
        problem.get("gate_subject"),
        Some(&serde_json::Value::String(encoded))
    );
    Ok(())
}

#[test]
fn hidden_only_is_the_uniform_read_denial() -> Test {
    let world = open()?;
    let mut reactor = world.server.reactor()?;
    let id = reactor.connect(None)?;
    let missing = step(
        &mut reactor,
        id,
        &request(
            "POST",
            "/refuse",
            "Idempotency-Key: denied\r\n",
            r#"{"amount":0}"#,
        ),
    )?;
    assert!(missing.starts_with(b"HTTP/1.1 404 "));
    for count in [1, 5] {
        assert_eq!(reply(count, 10)?, missing);
    }
    Ok(())
}
