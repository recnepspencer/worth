use super::*;
/// The shop whose billing webhooks the script delivers.
pub(super) struct Inbox {
    pub(super) shop: webhook_world::World,
    mount: WebhookMount<Shop, Billing, HmacVerifier>,
    keys: Vec<(usize, InboxKey)>,
}

impl Inbox {
    pub(super) fn new() -> Test<Self> {
        let shop = webhook_world::World::new()?;
        let mount = shop.billing(shop.hmac(SECRET, None)?)?;
        Ok(Self {
            shop,
            mount,
            keys: Vec::new(),
        })
    }

    pub(super) fn deliver(&mut self, n: usize) -> Test<&'static str> {
        let seq = u64::try_from(n)?;
        let body = paid(1, seq)?;
        let sent = signed(SECRET, &format!("inv1_seq{n}"), self.shop.seconds()?, &body)?;
        let receipt = self.mount.receive(&sent, &body)?;
        self.keys.push((n, receipt.key));
        Ok(match receipt.status {
            InboxStatus::Accepted => "ok",
            InboxStatus::Deduplicated => "dedup",
            other @ (InboxStatus::Superseded { .. }
            | InboxStatus::Admitted { .. }
            | InboxStatus::Quarantined { .. }
            | InboxStatus::Rejected { .. }) => {
                return Err(format!("a delivery answered {other:?}").into())
            }
        })
    }

    pub(super) fn admit(&self, n: usize) -> Test<&'static str> {
        let key = self
            .keys
            .iter()
            .find(|(m, _)| *m == n)
            .ok_or("no delivery")?
            .1;
        Ok(match self.mount.admit(key)? {
            InboxStatus::Admitted { .. } => "admitted",
            InboxStatus::Superseded { .. } => "superseded",
            other @ (InboxStatus::Accepted
            | InboxStatus::Deduplicated
            | InboxStatus::Quarantined { .. }
            | InboxStatus::Rejected { .. }) => {
                return Err(format!("an admission answered {other:?}").into())
            }
        })
    }
}
