//! The selector travels with the validator so any worker can repeat exactly
//! the same page, including its window. No revision or stored review handle.
use super::{codec, PageRequest, PageSpec, Query, Session, BASE};
use crate::Error;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::num::NonZeroUsize;
use worth_query_decl::{lowering::ProgramScope, EntityId, WorthProgram};
use worth_query_host::{Cursor, QueryCondition};

#[derive(Serialize, Deserialize)]
pub(super) struct Representation {
    pub path: String,
    pub params: Value,
    after: Option<String>,
    limit: Option<NonZeroUsize>,
}

impl Representation {
    pub fn new(path: &str, request: PageRequest) -> Self {
        Self {
            path: path.to_owned(),
            params: request.params.0,
            after: request.cursor.map(|c| BASE.encode(c.as_bytes())),
            limit: request.limit,
        }
    }
    pub fn etag(
        &self,
        sign: impl Fn(&[u8], &[u8]) -> [u8; 32],
        rows: &Value,
        next: Option<&Cursor>,
    ) -> Result<String, Error> {
        let selector = serde_json::to_vec(self).map_err(|_| Error::Encoding)?;
        let payload =
            rmp_serde::to_vec(&(rows, next.map(Cursor::as_bytes))).map_err(|_| Error::Encoding)?;
        let mac = sign(&selector, &payload);
        Ok(format!("{}.{}", BASE.encode(selector), BASE.encode(mac)))
    }
    pub fn parse(tag: &str) -> Result<Self, Error> {
        let (selector, _) = tag.split_once('.').ok_or(Error::Precondition)?;
        let selector = BASE.decode(selector).map_err(|_| Error::Precondition)?;
        let request: Self = serde_json::from_slice(&selector).map_err(|_| Error::Precondition)?;
        if request.limit.is_some_and(|limit| limit.get() > 1000) {
            return Err(Error::Precondition);
        }
        Ok(request)
    }
}

pub(super) fn guard<P: WorthProgram, Q: PageSpec>(
    session: &Session<P>,
    read: Representation,
    expected: String,
    subject: Option<EntityId>,
    mismatch: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<QueryCondition, Error> {
    let params = codec::params::<Q>(&read.params).map_err(|_| Error::Precondition)?;
    let after = read
        .after
        .as_ref()
        .map(|cursor| BASE.decode(cursor).map(Cursor::from_bytes))
        .transpose()
        .map_err(|_| Error::Precondition)?;
    let sign = session.representation_signer();
    Ok(QueryCondition::new(
        move || Q::from_params(&params).map_err(Into::into),
        after,
        read.limit,
        move |page| {
            if subject.is_some_and(|id| !page.rows().iter().any(|row| row.entity() == id)) {
                mismatch.store(true, std::sync::atomic::Ordering::Relaxed);
                return Ok(false);
            }
            let rows = codec::page::<Q>(page.rows())
                .map_err(|_| worth_query_host::Error::release_unavailable())?;

            let actual = read
                .etag(&sign, &rows, page.next())
                .map_err(|_| worth_query_host::Error::release_unavailable())?;
            mismatch.store(actual != expected, std::sync::atomic::Ordering::Relaxed);
            Ok(actual == expected)
        },
    ))
}

impl<P: ProgramScope> Query<P> {
    pub(super) fn bind(&self, template: &str, path: &str, params: &mut Value) -> Result<(), Error> {
        if let Ok(codec::Projection::Page(page)) = &self.projection {
            super::table::bind(template, path, &page.params, params)?;
        }
        Ok(())
    }
}
