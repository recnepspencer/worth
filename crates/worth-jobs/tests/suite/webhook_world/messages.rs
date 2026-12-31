use super::*;

/// The Standard Webhooks headers of event `id`, sent at `seconds`, over
/// `body`, tagged by HMAC-SHA256 under `secret`.
pub fn signed(secret: &[u8], id: &str, seconds: u64, body: &[u8]) -> Test<HeaderMap> {
    let content = [format!("{id}.{seconds}.").as_bytes(), body].concat();
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret), &content);
    headers(
        id,
        seconds,
        &format!("v1,{}", STANDARD.encode(tag.as_ref())),
    )
}

pub fn headers(id: &str, seconds: u64, signature: &str) -> Test<HeaderMap> {
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("webhook-id", id.to_owned()),
        ("webhook-timestamp", seconds.to_string()),
        ("webhook-signature", signature.to_owned()),
    ] {
        headers.insert(HeaderName::from_static(name), HeaderValue::try_from(value)?);
    }
    Ok(headers)
}

pub fn paid(invoice: u64, seq: u64) -> Test<Vec<u8>> {
    let event = InvoicePaid {
        invoice,
        seq,
        amount: 100 * seq,
    };
    Ok(worth_value::encode_column(&event)?.into_vec())
}
