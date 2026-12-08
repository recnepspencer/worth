use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::value::RawValue;
use worth_query_host::facade::WorthQueryTypedLiveRefreshDenial;

use super::ProjectionRevocationReason;
use crate::wire::{bounded_json, FrameEncodingDenied, MAX_PAYLOAD_BYTES};

pub(super) type DisclosedView = BTreeMap<String, DisclosedRow>;

#[derive(Serialize)]
#[serde(transparent)]
pub(super) struct DisclosedRow(Box<RawValue>);

impl DisclosedRow {
    pub(super) fn json(&self) -> &str {
        self.0.get()
    }
}

impl PartialEq for DisclosedRow {
    fn eq(&self, other: &Self) -> bool {
        self.json() == other.json()
    }
}

pub(super) fn disclosed_view<Row>(
    rows: &[Row],
    key_of: fn(&Row) -> String,
    encode: impl Fn(&Row, usize) -> Result<Vec<u8>, FrameEncodingDenied>,
) -> Result<DisclosedView, FrameEncodingDenied> {
    let mut result = BTreeMap::new();
    let mut budget = MAX_PAYLOAD_BYTES;
    for row in rows {
        let key = key_of(row);
        budget = budget.checked_sub(key.len()).ok_or(FrameEncodingDenied)?;
        let serialized = encode(row, budget)?;
        budget -= serialized.len();
        let json = String::from_utf8(serialized).map_err(|_| FrameEncodingDenied)?;
        let raw = RawValue::from_string(json).map_err(|_| FrameEncodingDenied)?;
        if result.insert(key, DisclosedRow(raw)).is_some() {
            return Err(FrameEncodingDenied);
        }
    }
    Ok(result)
}

pub(super) fn canonical_row(
    row: &impl Serialize,
    limit: usize,
) -> Result<Vec<u8>, FrameEncodingDenied> {
    let bytes = bounded_json(row, limit)?;
    let mut value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| FrameEncodingDenied)?;
    value.sort_all_objects();
    bounded_json(&value, limit)
}

pub(super) struct ProjectionRefresh {
    pub(super) view: Option<DisclosedView>,
    pub(super) drain_native: bool,
}

pub(super) type ProjectionRevocationWatcher =
    Box<dyn FnMut(std::time::Instant) -> Result<ProjectionRefresh, SourceClosed> + Send>;

pub(super) enum SourceClosed {
    Revoked(ProjectionRevocationReason),
    Withdraw,
    Lagged,
}

impl From<WorthQueryTypedLiveRefreshDenial> for SourceClosed {
    fn from(denial: WorthQueryTypedLiveRefreshDenial) -> Self {
        match denial {
            WorthQueryTypedLiveRefreshDenial::Overflow(_)
            | WorthQueryTypedLiveRefreshDenial::ResultLimitExceeded => Self::Lagged,
            WorthQueryTypedLiveRefreshDenial::AuthorizationDenied(_)
            | WorthQueryTypedLiveRefreshDenial::StaleScope => Self::Withdraw,
            WorthQueryTypedLiveRefreshDenial::StalePrincipal
            | WorthQueryTypedLiveRefreshDenial::SessionExpired => {
                Self::Revoked(ProjectionRevocationReason::AuthorityChanged)
            }
            _ => Self::Revoked(ProjectionRevocationReason::Unavailable),
        }
    }
}
