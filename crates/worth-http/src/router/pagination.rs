//! Pagination belongs to ordinary JSON reads. Streams keep their own resume position.
use crate::{
    codec::QueryParams,
    framing::{target::decode, Head},
    Error,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use std::num::NonZeroUsize;
use worth_query_host::Cursor;

pub(super) struct PageRequest {
    pub params: QueryParams,
    pub cursor: Option<Cursor>,
    pub limit: Option<NonZeroUsize>,
}

impl PageRequest {
    pub fn parse(head: &Head) -> Result<Self, Error> {
        let (mut params, mut cursor, mut limit) = (None, None, None);
        if let Some(query) = head.query() {
            for pair in query.split('&') {
                let (name, value) = pair.split_once('=').ok_or(Error::Invalid)?;
                let value = decode(value)?;
                match name {
                    "params" if params.is_none() => params = Some(value),
                    "cursor" if cursor.is_none() => {
                        cursor = Some(Cursor::from_bytes(
                            BASE.decode(value).map_err(|_| Error::InvalidPage)?,
                        ))
                    }
                    "limit" if limit.is_none() && value.bytes().all(|b| b.is_ascii_digit()) => {
                        let size = value
                            .parse::<NonZeroUsize>()
                            .map_err(|_| Error::InvalidPage)?;
                        if size.get() > 1000 {
                            return Err(Error::InvalidPage);
                        }
                        limit = Some(size);
                    }
                    "cursor" | "limit" => return Err(Error::InvalidPage),
                    _ => return Err(Error::Invalid),
                }
            }
        }
        Ok(Self {
            params: QueryParams::parse(params)?,
            cursor,
            limit,
        })
    }
}
