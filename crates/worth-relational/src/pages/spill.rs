//! A large value kept on its own pages, so the tree leaf that holds it
//! carries one link instead of the value's bytes.

use std::sync::Arc;

use worth_store::PageRef;
use worth_value::{decode_admitted, encode_column, DecodeBudget};

use super::body::{read_body, write_body};
use super::codec::{Incoming, Outgoing, PageCodec};
use super::node::digest;
use super::Pages;
use crate::Error;

/// A value built in memory, or persisted behind a page and loaded on each
/// read without being kept.
pub(crate) enum Spilled<T> {
    Resident(Arc<T>),
    Cold { pages: Pages, page: PageRef },
}

impl<T> Clone for Spilled<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Resident(value) => Self::Resident(Arc::clone(value)),
            Self::Cold { pages, page } => Self::Cold {
                pages: pages.clone(),
                page: *page,
            },
        }
    }
}

impl<T: PageCodec> Spilled<T> {
    pub(crate) fn new(value: T) -> Self {
        Self::Resident(Arc::new(value))
    }

    pub(crate) fn load(&self) -> Result<Arc<T>, Error> {
        match self {
            Self::Resident(value) => Ok(Arc::clone(value)),
            Self::Cold { pages, page } => {
                pages.loaded();
                let (body, links) = read_body(pages, *page)?;
                let wire = decode_admitted::<T::Wire>(&body, DecodeBudget::STORED)?;
                let mut incoming = Incoming::new(pages, links);
                let value = T::unwire(wire, &mut incoming)?;
                incoming.finish()?;
                Ok(Arc::new(value))
            }
        }
    }
}

impl<T: PageCodec> PageCodec for Spilled<T> {
    type Wire = u8;

    fn wire(&self, out: &mut Outgoing<'_>) -> Result<u8, Error> {
        let page = match self {
            Self::Cold { page, .. } => *page,
            Self::Resident(value) => {
                let pages = out.pages();
                let mut inner = Outgoing::new(pages);
                let body = encode_column(&value.wire(&mut inner)?)?.into_vec();
                let links = inner.into_links();
                let key = digest(&body, &links);
                match pages.remembered(key) {
                    Some(page) => page,
                    None => {
                        let page = write_body(pages.writer()?, &body, &links)?;
                        pages.persisted();
                        pages.remember(key, page);
                        page
                    }
                }
            }
        };
        out.link(page);
        Ok(0)
    }

    fn unwire(wire: u8, incoming: &mut Incoming<'_>) -> Result<Self, Error> {
        if wire != 0 {
            return Err(Error::Corrupt("spilled value tag"));
        }
        let value = Self::Cold {
            pages: incoming.pages().clone(),
            page: incoming.link()?,
        };
        if incoming.pages().inspecting() {
            value.load()?;
        }
        Ok(value)
    }
}
