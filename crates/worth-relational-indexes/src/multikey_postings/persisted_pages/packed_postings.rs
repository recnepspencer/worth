//! Physical posting pages contain consecutive MessagePack posting blocks.
use std::{io::Write, ops::Bound, sync::Arc};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use smallvec::SmallVec;

use crate::multikey_postings::{
    posting_index::{MultikeyPostingIndex, PostingBlock, PostingEntry, POSTING_BLOCK_SIZE},
    posting_tree::PostingTree,
};

use super::{verify_page, BoundedPage, PersistedMultikeyIndexRoot, PersistedPostingPageHeader};

/// An ordered run of logical headers and the digest of its physical page.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct PostingPage {
    pub(super) block_count: u32,
    pub(super) sha256: [u8; 32],
}

pub(super) struct PackedPostings<K, R> {
    pub(super) headers: Vec<PersistedPostingPageHeader<K, R>>,
    pub(super) directory: Vec<PostingPage>,
    pub(super) bodies: Vec<Vec<u8>>,
}

impl<K, R> PackedPostings<K, R> {
    fn finish_page(&mut self, page: BoundedPage, block_count: u32) {
        self.directory.push(PostingPage {
            block_count,
            sha256: Sha256::digest(&page.0).into(),
        });
        self.bodies.push(page.0);
    }
}

pub(super) fn seal<K, R>(index: &MultikeyPostingIndex<K, R>) -> Result<PackedPostings<K, R>, String>
where
    K: Ord + Clone + Serialize,
    R: Copy + Ord + Serialize,
{
    let mut packed = PackedPostings {
        headers: Vec::with_capacity(index.key_count()),
        directory: Vec::new(),
        bodies: Vec::new(),
    };
    let mut page = BoundedPage::default();
    let mut block_count = 0;
    let mut frame = BoundedPage::default();
    for (key, blocks) in index.key_blocks((Bound::Unbounded, Bound::Unbounded)) {
        for (ordinal, block) in blocks.enumerate() {
            frame.0.clear();
            rmp_serde::encode::write(&mut frame, &block.entries)
                .map_err(|error| error.to_string())?;
            if !page.fits(frame.0.len()) {
                packed.finish_page(std::mem::take(&mut page), block_count);
                block_count = 0;
            }
            page.write_all(&frame.0)
                .map_err(|error| error.to_string())?;
            block_count += 1;
            packed.headers.push(PersistedPostingPageHeader {
                key: key.clone(),
                block_ordinal: u32::try_from(ordinal).map_err(|error| error.to_string())?,
                bounds: (
                    block.entries[0].row_id,
                    block.entries[block.entries.len() - 1].row_id,
                ),
                summary: block.summary,
            });
        }
    }
    if block_count != 0 {
        packed.finish_page(page, block_count);
    }
    Ok(packed)
}

pub(super) fn decode<K, R>(
    root: &PersistedMultikeyIndexRoot<K, R>,
    index: &mut MultikeyPostingIndex<K, R>,
) -> Option<()>
where
    K: Ord + Clone,
    R: Copy + Ord + for<'de> Deserialize<'de>,
{
    let directory = &root.manifest.posting_directory;
    if directory.len() != root.posting_pages.len() {
        return None;
    }
    let mut headers = root.manifest.posting_headers.as_slice();
    let mut active: Option<PostingList<'_, K, R>> = None;
    for (descriptor, bytes) in directory.iter().zip(&root.posting_pages) {
        let (page_headers, remaining) =
            headers.split_at_checked(descriptor.block_count as usize)?;
        if page_headers.is_empty() {
            return None;
        }
        headers = remaining;
        verify_page(bytes, &descriptor.sha256)?;
        let mut decoder = rmp_serde::Deserializer::new(bytes.as_slice());
        for header in page_headers {
            if active.as_ref().is_none_or(|list| list.key != &header.key) {
                if let Some(prior) = active.take() {
                    if prior.key >= &header.key {
                        return None;
                    }
                    prior.insert(index);
                }
                active = Some(PostingList {
                    key: &header.key,
                    blocks: SmallVec::new(),
                });
            }
            let entries = Vec::deserialize(&mut decoder).ok()?;
            active.as_mut()?.push(header, entries, index)?;
        }
        if !decoder.get_ref().is_empty() {
            return None;
        }
    }
    if !headers.is_empty() {
        return None;
    }
    if let Some(last) = active {
        last.insert(index);
    }
    Some(())
}

struct PostingList<'a, K, R> {
    key: &'a K,
    blocks: SmallVec<[Arc<PostingTree<R>>; 1]>,
}

impl<K: Ord + Clone, R: Copy + Ord> PostingList<'_, K, R> {
    fn push(
        &mut self,
        header: &PersistedPostingPageHeader<K, R>,
        entries: Vec<PostingEntry<R>>,
        index: &MultikeyPostingIndex<K, R>,
    ) -> Option<()> {
        if header.block_ordinal as usize != self.blocks.len()
            || entries.first()?.row_id != header.bounds.0
            || entries.last()?.row_id != header.bounds.1
            || entries.len() > POSTING_BLOCK_SIZE
        {
            return None;
        }
        let mut previous = self.blocks.last().map(|last| last.bounds.1);
        for posting in &entries {
            if previous.is_some_and(|last| last >= posting.row_id)
                || posting.tf == 0
                || index
                    .doc_meta(posting.row_id)
                    .is_none_or(|doc| doc.doc_len != posting.doc_len)
            {
                return None;
            }
            previous = Some(posting.row_id);
        }
        let block = PostingBlock::from_entries(entries);
        if block.summary != header.summary {
            return None;
        }
        self.blocks.push(PostingTree::leaf(block));
        Some(())
    }

    fn insert(mut self, index: &mut MultikeyPostingIndex<K, R>) {
        let tree = if self.blocks.len() == 1 {
            self.blocks.pop().expect("validated posting block")
        } else {
            PostingTree::from_ordered_blocks(self.blocks.into_vec())
        };
        index.postings.insert(self.key.clone(), tree);
    }
}
