//! The authority as the one host record that keeps it durable: its lanes
//! with their epochs, its memberships, and its grant holdings, as one flat
//! row, each section led by its length.

use std::collections::BTreeMap;

use worth_authz::GrantTarget;
use worth_id::{BranchId, EntityId, ScopeKey};
use worth_value::{InlineBytes, Timestamp, Value};

use super::authority::{lane_bytes, lane_from, Authority, Epoch, Holding};
use crate::home::records::{corrupt, HostRecord};
use crate::Error;

pub(super) struct AuthorityRecord(pub(super) Authority);

pub(super) const AUTHORITY_KEY: &[u8] = b"authority";

fn count(len: usize) -> Value {
    Value::UInt(worth_id::usize_to_u64(len))
}

fn target_fields(target: GrantTarget) -> [Value; 2] {
    match target {
        GrantTarget::Entity(entity) => [Value::UInt(0), Value::Entity(entity)],
        GrantTarget::Scope(scope) => [Value::UInt(1), Value::UInt(scope.get())],
        GrantTarget::Branch(branch) => [Value::UInt(2), Value::UInt(branch.get())],
    }
}

impl HostRecord for AuthorityRecord {
    const SPACE: &'static str = "worth.host.posture.authority";
    const INDEXED: bool = false;

    fn key(&self) -> Vec<u8> {
        AUTHORITY_KEY.to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        let authority = &self.0;
        let mut row = vec![count(authority.lanes.len())];
        for (lane, epoch) in &authority.lanes {
            row.extend([
                Value::Bytes(InlineBytes::from_array(&lane_bytes(*lane))),
                Value::Bytes(InlineBytes::from_array(&epoch.digest)),
                Value::UInt(epoch.changes),
                Value::UInt(epoch.passed),
                count(epoch.ahead.len()),
            ]);
            row.extend(
                epoch
                    .ahead
                    .iter()
                    .map(|boundary| Value::Timestamp(*boundary)),
            );
        }
        let edges = (authority.groups.iter())
            .flat_map(|(member, groups)| groups.iter().map(move |group| (*member, *group)));
        let edges: Vec<_> = edges.collect();
        row.push(count(edges.len()));
        for (member, group) in edges {
            row.extend([Value::Entity(member), Value::Entity(group)]);
        }
        row.push(count(authority.holdings.len()));
        for ((grant, target), holding) in &authority.holdings {
            row.push(Value::Entity(*grant));
            row.extend(target_fields(*target));
            row.push(Value::Entity(holding.subject));
            row.push(holding.parent.map_or(Value::Bool(false), Value::Entity));
        }
        row
    }

    fn decode(_: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let mut cursor = Cursor { fields, at: 0 };
        let mut authority = Authority::default();
        for _ in 0..cursor.uint()? {
            let lane = lane_from(cursor.bytes()?).ok_or_else(refuse)?;
            let digest = cursor.bytes()?.try_into().map_err(|_| refuse())?;
            let (changes, passed) = (cursor.uint()?, cursor.uint()?);
            let ahead = (0..cursor.uint()?)
                .map(|_| cursor.timestamp())
                .collect::<Result<_, _>>()?;
            let epoch = Epoch {
                digest,
                changes,
                passed,
                ahead,
            };
            authority.lanes.insert(lane, epoch);
        }
        for _ in 0..cursor.uint()? {
            let (member, group) = (cursor.entity()?, cursor.entity()?);
            authority.groups.entry(member).or_default().insert(group);
        }
        let mut holdings = BTreeMap::new();
        for _ in 0..cursor.uint()? {
            let grant = cursor.entity()?;
            let target = match cursor.uint()? {
                0 => GrantTarget::Entity(cursor.entity()?),
                1 => GrantTarget::Scope(ScopeKey::new(cursor.uint()?)),
                2 => GrantTarget::Branch(BranchId::new(cursor.uint()?)),
                _ => return Err(refuse()),
            };
            let subject = cursor.entity()?;
            let parent = match cursor.next()? {
                Value::Entity(parent) => Some(*parent),
                Value::Bool(false) => None,
                Value::Bool(true)
                | Value::Int(_)
                | Value::UInt(_)
                | Value::Float(_)
                | Value::Decimal(_)
                | Value::BigInt(_)
                | Value::Text(_)
                | Value::Bytes(_)
                | Value::Date(_)
                | Value::Timestamp(_)
                | Value::Name(_)
                | Value::Blob(_)
                | Value::Secret(_)
                | Value::Stamp(_) => return Err(refuse()),
            };
            holdings.insert((grant, target), Holding { subject, parent });
        }
        authority.holdings = holdings;
        match cursor.at == fields.len() {
            true => Ok(Self(authority)),
            false => Err(refuse()),
        }
    }
}

fn refuse() -> Error {
    corrupt("host posture authority record")
}

/// Reads one flat row field by field.
struct Cursor<'f> {
    fields: &'f [Value],
    at: usize,
}

impl<'f> Cursor<'f> {
    fn next(&mut self) -> Result<&'f Value, Error> {
        let field = self.fields.get(self.at).ok_or_else(refuse)?;
        self.at = self.at.saturating_add(1);
        Ok(field)
    }

    fn uint(&mut self) -> Result<u64, Error> {
        let Value::UInt(value) = self.next()? else {
            return Err(refuse());
        };
        Ok(*value)
    }

    fn entity(&mut self) -> Result<EntityId, Error> {
        let Value::Entity(entity) = self.next()? else {
            return Err(refuse());
        };
        Ok(*entity)
    }

    fn bytes(&mut self) -> Result<&'f [u8], Error> {
        let Value::Bytes(bytes) = self.next()? else {
            return Err(refuse());
        };
        Ok(bytes.as_bytes())
    }

    fn timestamp(&mut self) -> Result<Timestamp, Error> {
        let Value::Timestamp(at) = self.next()? else {
            return Err(refuse());
        };
        Ok(*at)
    }
}
