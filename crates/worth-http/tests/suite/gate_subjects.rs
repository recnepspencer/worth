//! Compare whole HTTP answers, including status, headers and encoded id.
use super::bank::{
    open, request, step, Auth, Bank, Customer, Deposit, Json, Test, Update, HIDDEN, MAIN_SCOPE,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use worth_http::{HttpLimits, WorthHttpRouter, WorthHttpServer};
use worth_query_decl::lowering::WorthGate;
use worth_query_decl::{BranchProtection, EntityRef, Landing, Scope, ScopeRows, Violation};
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

fn visible() -> EntityRef<Customer> {
    EntityRef::keyed(MAIN_SCOPE, b"visible")
}

fn reply(count: usize, number: i64) -> Test<Vec<u8>> {
    let world = open()?;
    let g = worth_query_ops::OpsHome::new(&world.home).governance();
    let policy = g.protection(MAIN)?;
    g.protect(MAIN, BranchProtection::open())?;
    let keys: Vec<_> = (0_u32..1000)
        .map(u32::to_le_bytes)
        .filter(|key| EntityRef::<Customer>::keyed(HIDDEN, key) < visible())
        .take(count)
        .collect();
    assert_eq!(keys.len(), count);
    if count > 0 {
        world
            .home
            .session(world.teller)?
            .act(Run::fresh(world.teller, Update {}), |d, _| {
                for key in &keys {
                    d.in_scope(HIDDEN)
                        .insert_keyed(key, Customer { number: -11 })?;
                }
                Ok(())
            })?
            .executed()?;
    }
    g.protect(MAIN, policy)?;
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.action::<Deposit, Json>("/number", |d, input| {
        d.insert_keyed(
            b"visible",
            Customer {
                number: input.amount,
            },
        )?;
        Ok(input.amount)
    })?;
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
            &number.to_string(),
        ),
    )?;
    assert!(!world.home.session(world.teller)?.pin()?.exists(visible())?);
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
    let encoded = URL_SAFE_NO_PAD.encode(visible().id().to_le_bytes());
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
        &request("POST", "/refuse", "Idempotency-Key: denied\r\n", "0"),
    )?;
    assert!(missing.starts_with(b"HTTP/1.1 404 "));
    for count in [1, 5] {
        assert_eq!(reply(count, 10)?, missing);
    }
    Ok(())
}
