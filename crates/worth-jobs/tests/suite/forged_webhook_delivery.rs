//! Forged `WebhookDelivery` payloads (mismatched `Correlation` or mismatched
//! provider constructed via `WorthBinaryValue` wire decoding) are refused at
//! runtime by `admit_direct`.

use worth_jobs::{Error, WebhookDelivery};
use worth_query_decl::{BoundedString, InlineBytes, WorthBinaryValue};

use super::webhook_world::{paid, signed, RecordPayment, Test, World, SECRET};

/// Wire-compatible forgery mirror of `WebhookDelivery`.
#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "worth.jobs.webhook_delivery")]
struct ForgedDelivery {
    inbox: InlineBytes<32>,
    provider: BoundedString<64>,
    max_body_bytes: u64,
    reply_effect: Option<u64>,
    reply_event: Option<InlineBytes<32>>,
    intake_agent: Option<InlineBytes<16>>,
    intake_branch: Option<u64>,
    intake_grant: Option<InlineBytes<16>>,
}

fn forge(wire: &ForgedDelivery) -> Result<WebhookDelivery, Box<dyn std::error::Error>> {
    let encoded = worth_value::encode_column(wire)?;
    let decoded = worth_value::decode_admitted::<WebhookDelivery>(
        encoded.as_bytes(),
        worth_value::DecodeBudget::STORED,
    )?;
    Ok(decoded)
}

#[test]
fn forged_webhook_delivery_mismatched_correlation_or_provider_is_refused() -> Test {
    let w = World::new()?;
    let mount = w.billing(w.hmac(SECRET, None)?)?;
    let body = paid(42, 1)?;
    let sent = signed(SECRET, "evt_forged", w.seconds()?, &body)?;
    let accepted = mount.receive(&sent, &body)?;
    let billing = w.home.session(w.people.billing)?;

    // 1. Forge a `WebhookDelivery` claiming a non-None `Correlation` when `Billing::correlation`
    //    returns `None`: `admit_direct` must recompute `H::correlation(&event)` and refuse!
    let forged_correlation = forge(&ForgedDelivery {
        inbox: InlineBytes::new(accepted.key.to_bytes().to_vec())?,
        provider: BoundedString::new("billing")?,
        max_body_bytes: 65_536,
        reply_effect: Some(99),
        reply_event: Some(InlineBytes::new([7u8; 32].to_vec())?),
        intake_agent: None,
        intake_branch: None,
        intake_grant: None,
    })?;
    let res = billing.execute_checked(
        &billing
            .plan(RecordPayment {
                delivery: forged_correlation,
            })
            .unwrap(),
        None,
        |_| Ok::<(), worth_jobs::Error>(()),
    );
    assert!(
        matches!(res, Err(Error::Corrupt)),
        "forged correlation must be refused with Error::Corrupt"
    );
    assert!(w.payments()?.is_empty());

    // 2. Forge a `WebhookDelivery` with a mismatched provider name (`"partner"` instead of `"billing"`).
    let wrong_provider = forge(&ForgedDelivery {
        inbox: InlineBytes::new(accepted.key.to_bytes().to_vec())?,
        provider: BoundedString::new("partner")?,
        max_body_bytes: 65_536,
        reply_effect: None,
        reply_event: None,
        intake_agent: None,
        intake_branch: None,
        intake_grant: None,
    })?;
    let res = billing.execute_checked(
        &billing
            .plan(RecordPayment {
                delivery: wrong_provider,
            })
            .unwrap(),
        None,
        |_| Ok::<(), worth_jobs::Error>(()),
    );
    assert!(
        matches!(res, Err(Error::Corrupt)),
        "mismatched provider must be refused with Error::Corrupt"
    );
    assert!(w.payments()?.is_empty());

    // 3. Legitimate delivery still admits cleanly via the worker.
    let mut worker = w.worker(&mount)?;
    worker.drain_due()?;
    assert_eq!(w.payments()?, [(42, 1)]);
    Ok(())
}
