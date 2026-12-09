//! One tree node as a page: its entries or children in `worth-value`
//! column bytes, its child handles in the page's links.

use sha2::{Digest, Sha256};
use worth_ptree::{Child, Link, Node, NodeBody, Summary};
use worth_store::PageRef;
use worth_value::{
    decode_column, encode_column, ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint,
    WorthBinaryValue,
};

use super::body::{read_body, write_body};
use super::codec::{Incoming, Outgoing, PageCodec};
use super::{MemoKey, Pages};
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
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.tree_node", 1)
        .field("key", K::FINGERPRINT)
        .field("value", V::FINGERPRINT)
        .field("summary", S::FINGERPRINT);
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

/// Writes `node`, whose children are all persisted, and answers its page.
/// Within a checkpoint a leaf already written or a branch with the same
/// content answers the page it already has.
pub(super) fn persist<K, V, S>(
    pages: &Pages,
    node: &Node<K, V, S, PageRef>,
) -> Result<PageRef, Error>
where
    K: PageCodec,
    V: PageCodec,
    S: PageCodec,
{
    let leaf = matches!(node.body(), NodeBody::Leaf(_))
        .then(|| MemoKey::Address(std::ptr::from_ref(node) as usize));
    if let Some(page) = leaf.and_then(|key| pages.remembered(key)) {
        return Ok(page);
    }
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
                    let len = child.len() as u64;
                    Ok((first, (len, child.summary().wire(&mut out)?)))
                })
                .collect::<Result<_, Error>>()?,
        ),
    };
    let body = encode_column(&wire)?.into_vec();
    let links = out.into_links();
    let key = leaf.unwrap_or_else(|| MemoKey::Content(digest(&body, &links)));
    if let Some(page) = pages.remembered(key) {
        return Ok(page);
    }
    let page = write_body(pages.store(), &body, &links)?;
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
    let (body, links) = read_body(pages.store(), page)?;
    let wire: NodeWire<K::Wire, V::Wire, S::Wire> = decode_column(&body)?;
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
                    Ok(Child::cold(first, len, summary, handle))
                })
                .collect::<Result<_, Error>>()?,
        )?,
    };
    incoming.finish()?;
    Ok((node, body.len()))
}

pub(super) fn digest(body: &[u8], links: &[PageRef]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update((body.len() as u64).to_le_bytes());
    hash.update(body);
    for link in links {
        hash.update(link.to_bytes());
    }
    hash.finalize().into()
}
