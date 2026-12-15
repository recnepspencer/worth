//! The revocation window: every ended family and every sign-out
//! everywhere whose tokens may still be unexpired, kept in a home record
//! so the watermark can tell other homes of them.
//!
//! An entry is written unstamped. A token of an ended family was minted
//! from a clock read before the end committed, so any attempt that reads
//! the entry later reads a clock at least that late: the first such
//! attempt stamps it, and the entry is kept until every token it ends has
//! expired: the family's access lifetime, or [`MAX_ACCESS_TTL`] for a
//! sign-out, past the stamp.
use super::{
    ledger::Ledger,
    records::{bytes, Family, Identity, Record, RevocationWindow},
    sessions::{after, family_id},
};
use crate::{claims::MAX_ACCESS_TTL, Error};
use worth_query_decl::WorthBinaryValue;
use worth_query_host::{Draft, Timestamp, Value};
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes};

const SLOT: u64 = 0;
const KEY: [Value; 1] = [Value::UInt(SLOT)];

#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "worth.sso.window_family")]
pub(crate) struct FamilyEntry {
    pub family: [u8; 16],
    ttl: u64,
    refresh_expires_at: Timestamp,
    until: Option<Timestamp>,
}

#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "worth.sso.window_principal")]
pub(crate) struct PrincipalEntry {
    pub principal: InlineBytes,
    pub sign_outs: u64,
    until: Option<Timestamp>,
}

#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "worth.sso.revocation_window")]
pub(crate) struct Window {
    pub families: Vec<FamilyEntry>,
    pub principals: Vec<PrincipalEntry>,
    /// The revocation epoch the last watermark carried.
    pub published_epoch: u64,
    /// How many retired keys the last watermark carried.
    pub published_retired: u64,
    pub published_at: Option<Timestamp>,
}

impl Window {
    pub(crate) fn read(ledger: &mut impl Ledger) -> Result<Self, Error> {
        let Some(stored) = ledger.read::<RevocationWindow>(&KEY)? else {
            return Ok(Self {
                families: Vec::new(),
                principals: Vec::new(),
                published_epoch: 0,
                published_retired: 0,
                published_at: None,
            });
        };
        decode_admitted::<Self>(stored.window.as_bytes(), DecodeBudget::STORED)
            .map_err(|_| Error::WindowFull)
    }

    /// Reads the window in this attempt, stamping every entry an earlier
    /// commit wrote and forgetting those whose tokens have all expired.
    pub(crate) fn settled(
        w: &mut Draft<'_, Identity, Record>,
        now: Timestamp,
    ) -> Result<Self, Error> {
        let mut window = Self::read(w)?;
        for entry in &mut window.families {
            entry.until.get_or_insert(after(now, entry.ttl)?);
        }
        for entry in &mut window.principals {
            let longest = now.checked_add_whole_micros(MAX_ACCESS_TTL);
            entry
                .until
                .get_or_insert(longest.map_err(|_| Error::SessionRefused)?);
        }
        window
            .families
            .retain(|e| now < e.refresh_expires_at && e.until.is_none_or(|until| now < until));
        window
            .principals
            .retain(|e| e.until.is_none_or(|until| now < until));
        Ok(window)
    }

    pub(crate) fn write(self, w: &mut Draft<'_, Identity, Record>) -> Result<(), Error> {
        let encoded = encode_column(&self)?.into_vec();
        let window = bytes(&encoded).map_err(|_| Error::WindowFull)?;
        w.put_record(RevocationWindow { slot: SLOT, window })?;
        Ok(())
    }

    /// Adds `family`, ended in this attempt, unstamped.
    pub(crate) fn ended(&mut self, family: &Family) {
        let id = family_id(family);
        self.families.retain(|e| e.family != id);
        self.families.push(FamilyEntry {
            family: id,
            ttl: family.ttl,
            refresh_expires_at: family.refresh_expires_at,
            until: None,
        });
    }

    /// Adds `principal`'s sign-out count, reached in this attempt,
    /// unstamped.
    pub(crate) fn signed_out(&mut self, principal: &[u8], sign_outs: u64) -> Result<(), Error> {
        self.principals
            .retain(|e| e.principal.as_bytes() != principal);
        self.principals.push(PrincipalEntry {
            principal: InlineBytes::try_new(principal)?,
            sign_outs,
            until: None,
        });
        Ok(())
    }
}
