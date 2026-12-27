//! One tree node as a page: its entries or children in `worth-value`
//! column bytes, its child handles in the page's links.

use std::marker::PhantomData;
use std::mem::{size_of, size_of_val};
use std::sync::{atomic::Ordering, Arc};

use worth_id::{usize_to_u64, Derivation, Domain};
use worth_ptree::{Child, Eviction, Link, Node, NodeBody, NodeId, NodeStore, Summary};
use worth_store::{PageRef, PagedNodeStore};
use worth_value::{
    decode_admitted, encode_column, ColumnReader, ColumnWriter, DecodeBudget, Error as ValueError,
    TypeFingerprint, WorthBinaryValue,
};

use super::body::read_body;
use super::codec::{Incoming, Outgoing, PageCodec};
use super::security::PageSecurity;
use super::{PagedTreeStore, Pages, Persisted};
use crate::Error;

const LEAF: u8 = 0;
const BRANCH: u8 = 1;

/// A node's bytes: leaf entries, or each child's first key, length and
/// summary (the child's handle is the page's next link).
enum NodeWire<K, V, S> {
    Leaf(Vec<(K, V)>),
    Branch(Vec<(K, (u64, S))>),
}

impl<K, V, S> WorthBinaryValue for NodeWire<K, V, S>
where
    K: WorthBinaryValue,
    V: WorthBinaryValue,
    S: WorthBinaryValue,
{
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.tree_node", 1)
            .__derived_field("key", K::FINGERPRINT)
            .__derived_field("value", V::FINGERPRINT)
            .__derived_field("summary", S::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1 + 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        match self {
            Self::Leaf(entries) => {
                out.write_tag_u8(LEAF);
                out.write(entries)
            }
            Self::Branch(children) => {
                out.write_tag_u8(BRANCH);
                out.write(children)
            }
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        match input.read_tag_u8()? {
            LEAF => Ok(Self::Leaf(input.read()?)),
            BRANCH => Ok(Self::Branch(input.read()?)),
            _ => Err(ValueError::OutOfRange {
                what: "tree node tag",
            }),
        }
    }
}

impl<K: PageCodec, V: PageCodec, S: PageCodec> super::PagedTreeStore<K, V, S> {
    pub(crate) const NODE_FORMAT: TypeFingerprint =
        NodeWire::<K::Wire, V::Wire, S::Wire>::FINGERPRINT;
}

/// Writes `node`, whose children are all persisted, and answers its page.
/// Within a checkpoint a node with the same content as one already
/// written answers the page it already has.
pub(super) fn persist<K, V, S>(
    pages: &Pages,
    node: &Node<K, V, S, PageRef>,
) -> Result<PageRef, Error>
where
    K: PageCodec,
    V: PageCodec,
    S: PageCodec,
{
    let mut out = Outgoing::new(pages);
    let wire = match node.body() {
        NodeBody::Leaf(entries) => NodeWire::Leaf(
            entries
                .iter()
                .map(|(key, value)| Ok((key.wire(&mut out)?, value.wire(&mut out)?)))
                .collect::<Result<_, Error>>()?,
        ),
        NodeBody::Branch(children) => NodeWire::Branch(
            children
                .iter()
                .map(|child| {
                    let first = child.first().wire(&mut out)?;
                    let Link::Cold(handle) = child.link() else {
                        return Err(Error::Corrupt("a persisted branch links a resident child"));
                    };
                    out.link(*handle);
                    let len = usize_to_u64(child.len());
                    Ok((first, (len, child.summary().wire(&mut out)?)))
                })
                .collect::<Result<_, Error>>()?,
        ),
    };
    let body = encode_column(&wire)?.into_vec();
    let links = out.into_links();
    let key = digest(&body, &links);
    if let Some(page) = pages.remembered(key) {
        return Ok(page);
    }
    let page = if S::PACK_OVERFLOW {
        super::body::write_packed(pages, &body, &links)?
    } else {
        pages.write_body(&body, &links)?
    };
    pages.persisted();
    pages.remember(key, page);
    Ok(page)
}

/// The node `page` holds, decoded and validated, and its body's length.
pub(super) fn load<K, V, S>(
    pages: &Pages,
    page: PageRef,
) -> Result<(Node<K, V, S, PageRef>, usize), Error>
where
    K: PageCodec + Ord,
    V: PageCodec,
    S: PageCodec + Summary<K, V>,
{
    let (body, links) = read_body(pages, page)?;
    let wire: NodeWire<K::Wire, V::Wire, S::Wire> = decode_admitted(&body, DecodeBudget::STORED)
        .map_err(|error| {
            // The commit node fingerprint includes the index slot format.
            // Preserve a version mismatch even for an otherwise intact page.
            if let ValueError::FingerprintMismatch { .. } = error {
                Error::Value(error)
            } else {
                Error::Corrupt("invalid tree node encoding")
            }
        })?;
    let mut incoming = Incoming::new(pages, links);
    let node = match wire {
        NodeWire::Leaf(entries) => Node::leaf(
            entries
                .into_iter()
                .map(|(key, value)| {
                    Ok((
                        K::unwire(key, &mut incoming)?,
                        V::unwire(value, &mut incoming)?,
                    ))
                })
                .collect::<Result<_, Error>>()?,
        )?,
        NodeWire::Branch(children) => Node::branch(
            children
                .into_iter()
                .map(|(first, (len, summary))| {
                    let first = K::unwire(first, &mut incoming)?;
                    let handle = incoming.link()?;
                    let len = usize::try_from(len).map_err(|_| Error::Corrupt("child length"))?;
                    let summary = S::unwire(summary, &mut incoming)?;
                    summary.validate_length(len)?;
                    Ok(Child::cold(first, len, summary, handle))
                })
                .collect::<Result<_, Error>>()?,
        )?,
    };
    incoming.finish()?;
    Ok((node, body.len()))
}

/// What a decoded node holds: its page bytes, and its entries or children.
fn footprint<K, V, S>(node: &Node<K, V, S, PageRef>, body: usize) -> u64 {
    let parts = match node.body() {
        NodeBody::Leaf(entries) => size_of_val(entries),
        NodeBody::Branch(children) => size_of_val(children),
    };
    usize_to_u64(size_of::<Node<K, V, S, PageRef>>() + parts).saturating_add(usize_to_u64(body))
}

/// What names a page's content within a checkpoint: the security header
/// [`write_body`] frames it under, its body and its links.
pub(super) fn digest(body: &[u8], links: &[PageRef]) -> [u8; 32] {
    let hash = Derivation::new(Domain::Page)
        .fixed(&PageSecurity::LOCAL.wire())
        .framed(body);
    (links.iter())
        .fold(hash, |hash, link| hash.fixed(&link.to_bytes()))
        .finish()
}

impl<K, V, S> NodeStore<K, V, S> for PagedTreeStore<K, V, S>
where
    K: PageCodec + Ord,
    V: PageCodec,
    S: PageCodec + Summary<K, V>,
{
    type Handle = PageRef;
    type Error = Error;

    fn shares_handles(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pages.shared, &other.pages.shared)
    }

    fn load(&self, handle: &PageRef) -> Result<Arc<Node<K, V, S, PageRef>>, Error> {
        self.pages.loaded();
        if let Some(node) = self.decoded.get(*handle) {
            return Ok(node);
        }
        let (node, body) = load(&self.pages, *handle)?;
        if let NodeBody::Leaf(entries) = node.body() {
            self.pages
                .shared
                .rows
                .fetch_add(usize_to_u64(entries.len()), Ordering::Relaxed);
        }
        let bytes = footprint(&node, body);
        Ok(self.decoded.keep(*handle, node, bytes))
    }

    fn persist(&self, node: &Node<K, V, S, PageRef>) -> Result<PageRef, Error> {
        persist(&self.pages, node)
    }

    fn once(&self, id: NodeId, evict: bool, walk: impl FnOnce() -> Persisted) -> Persisted {
        self.pages.once(id, evict, walk)
    }
}

impl<K, V, S> Clone for PagedTreeStore<K, V, S> {
    fn clone(&self) -> Self {
        Self {
            pages: self.pages.clone(),
            decoded: self.decoded.clone(),
            pin: self.pin.clone(),
            types: PhantomData,
        }
    }
}

impl<K, V, S> PagedTreeStore<K, V, S>
where
    K: Send + Sync + 'static,
    V: Send + Sync + 'static,
    S: Send + Sync + 'static,
{
    /// Trees over `store`'s pages.
    pub fn new(store: PagedNodeStore) -> Self {
        Self::over(&Pages::new(store))
    }

    pub(crate) fn over(pages: &Pages) -> Self {
        Self {
            pages: pages.clone(),
            decoded: Arc::new(pages.decoded_cache()),
            pin: None,
            types: PhantomData,
        }
    }
}

impl<K, V, S> PagedTreeStore<K, V, S> {
    /// Queue only weak references: a seed or failed checkpoint may never
    /// open a manifest. No pending request can keep its home alive.
    pub(crate) fn when_pinned(&self, eviction: Eviction<K, V, S, Self>)
    where
        Self: NodeStore<K, V, S, Handle = PageRef>,
        K: Send + Sync + 'static,
        V: Send + Sync + 'static,
        S: Send + Sync + 'static,
    {
        let decoded = Arc::downgrade(&self.decoded);
        self.pages.readers().push(Box::new(move |pages, pin| {
            if let Some(decoded) = decoded.upgrade() {
                eviction.install(
                    Self {
                        pages: pages.clone(),
                        decoded,
                        pin: Some(pin.clone()),
                        types: PhantomData,
                    },
                    pin,
                );
            }
        }));
    }

    /// Nodes loaded through this store and every store sharing its pages.
    pub fn loads(&self) -> u64 {
        self.pages.loads()
    }

    /// Nodes written through this store and every store sharing its pages.
    pub fn persists(&self) -> u64 {
        self.pages.persists()
    }
}
