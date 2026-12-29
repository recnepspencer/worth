//! Large values live on their own pages. All pre-checkpoint snapshots
//! share one transition, once the published manifest protects the page.
use std::sync::{Arc, PoisonError, RwLock};

use worth_store::{PageRef, RootPin};
use worth_value::{decode_admitted, encode_column, DecodeBudget};

use super::body::read_body;
use super::codec::{Incoming, Outgoing, PageCodec};
use super::node::digest;
use super::Pages;
use crate::Error;

pub struct Spilled<T>(Arc<RwLock<Location<T>>>);

enum Location<T> {
    Resident(Arc<T>),
    Cold {
        pages: Pages,
        page: PageRef,
        // A reopened reader already holds its manifest. An older snapshot
        // must retain the new manifest independently of the live head.
        _pin: Option<Arc<RootPin>>,
    },
}

impl<T> Clone for Spilled<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: PageCodec> Spilled<T> {
    pub(crate) fn new(value: T) -> Self {
        Self(Arc::new(RwLock::new(Location::Resident(Arc::new(value)))))
    }

    pub fn load(&self) -> Result<Arc<T>, Error> {
        let (pages, page) = match &*self.0.read().unwrap_or_else(PoisonError::into_inner) {
            Location::Resident(value) => return Ok(value.clone()),
            Location::Cold { pages, page, .. } => (pages.clone(), *page),
        };
        pages.loaded();
        let (body, links) = read_body(&pages, page)?;
        let wire = decode_admitted::<T::Wire>(&body, DecodeBudget::STORED)?;
        let mut incoming = Incoming::new(&pages, links);
        let value = T::unwire(wire, &mut incoming)?;
        incoming.finish()?;
        Ok(Arc::new(value))
    }
}

impl<T: PageCodec + Send + Sync + 'static> PageCodec for Spilled<T> {
    type Wire = u8;

    fn wire(&self, out: &mut Outgoing<'_>) -> Result<u8, Error> {
        let value = match &*self.0.read().unwrap_or_else(PoisonError::into_inner) {
            Location::Cold { page, .. } => {
                out.link(*page);
                return Ok(0);
            }
            Location::Resident(value) => value.clone(),
        };
        let pages = out.pages();
        let mut inner = Outgoing::new(pages);
        let body = encode_column(&value.wire(&mut inner)?)?.into_vec();
        let links = inner.into_links();
        let key = digest(&body, &links);
        let page = match pages.remembered(key) {
            Some(page) => page,
            None => {
                let page = pages.write_body(&body, &links)?;
                pages.persisted();
                pages.remember(key, page);
                page
            }
        };
        if pages
            .memo()
            .as_ref()
            .is_some_and(|pass| pass.replica_writer.is_none())
        {
            let weak = Arc::downgrade(&self.0);
            pages.readers().push(Box::new(move |pages, pin| {
                if let Some(shared) = weak.upgrade() {
                    let mut location = shared.write().unwrap_or_else(PoisonError::into_inner);
                    if matches!(*location, Location::Resident(_)) {
                        *location = Location::Cold {
                            pages: pages.clone(),
                            page,
                            _pin: Some(pin),
                        };
                    }
                }
            }));
        }
        out.link(page);
        Ok(0)
    }

    fn unwire(wire: u8, incoming: &mut Incoming<'_>) -> Result<Self, Error> {
        if wire != 0 {
            return Err(Error::Corrupt("spilled value tag"));
        }
        let value = Self(Arc::new(RwLock::new(Location::Cold {
            pages: incoming.pages().clone(),
            page: incoming.link()?,
            _pin: None,
        })));
        if incoming.pages().inspecting() {
            value.load()?;
        }
        Ok(value)
    }
}
