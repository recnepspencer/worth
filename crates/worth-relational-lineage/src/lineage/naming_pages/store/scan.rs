//! Ordered prefix scans over one cold naming page run.
use super::{
    admit_row, admit_staged_row, parse_value_envelope, Cause, ColdNamingStore, NamingPageRef,
    ValueEnvelope,
};
use crate::lineage::naming_pages::tables::VALUE_CHUNKED_TAG;

impl ColdNamingStore {
    /// Visits every row of `pages` starting with `prefix`, ascending, one
    /// page resident at a time; `visit` returns `false` to stop.
    ///
    /// When a page contains any chunked row, its matching `(key, raw)` entries
    /// are staged and the logical page borrow is released before faulting any
    /// continuation chunk page, so chunked scans succeed under a 1-page budget.
    ///
    /// Complexity: O(log pages + rows visited), faulting only the pages the
    /// prefix range spans.
    pub fn scan(
        &self,
        pages: &[NamingPageRef],
        prefix: &[u8],
        visit: impl FnMut(&[u8], &[u8]) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        self.scan_with(pages, prefix, &|_, _| Ok(()), visit)
    }

    pub(in super::super) fn scan_with(
        &self,
        pages: &[NamingPageRef],
        prefix: &[u8],
        admit: &impl Fn(u64, u64) -> Result<(), Cause>,
        visit: impl FnMut(&[u8], &[u8]) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        let start = pages.partition_point(|page| page.last.as_slice() < prefix);
        self.scan_filtered_with(pages, start, prefix, admit, |_| Ok(true), visit)
    }

    /// Visits matching rows of `pages` starting at `start_page` with `prefix`,
    /// applying `key_matches` BEFORE reassembling any continuation chunks so
    /// filtered-out keys never fault `VALUE_CHUNK` pages.
    pub fn scan_filtered(
        &self,
        pages: &[NamingPageRef],
        start_page: usize,
        prefix: &[u8],
        key_matches: impl FnMut(&[u8]) -> Result<bool, Cause>,
        visit: impl FnMut(&[u8], &[u8]) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        self.scan_filtered_with(
            pages,
            start_page,
            prefix,
            &|_, _| Ok(()),
            key_matches,
            visit,
        )
    }

    fn scan_filtered_with(
        &self,
        pages: &[NamingPageRef],
        start_page: usize,
        prefix: &[u8],
        admit: &impl Fn(u64, u64) -> Result<(), Cause>,
        mut key_matches: impl FnMut(&[u8]) -> Result<bool, Cause>,
        mut visit: impl FnMut(&[u8], &[u8]) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        for reference in pages.get(start_page..).unwrap_or(&[]) {
            if !reference.first.starts_with(prefix) && reference.first.as_slice() > prefix {
                break;
            }
            if !self.scan_page_filtered_with(
                pages,
                reference,
                prefix,
                admit,
                &mut key_matches,
                &mut visit,
            )? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Scans one primary page, applying `key_matches` before reassembling any
    /// chunked row. Returns `Ok(true)` to continue scanning, `Ok(false)` when
    /// `visit` stopped early or the `prefix` run ended.
    pub(in super::super) fn scan_page_filtered(
        &self,
        pages: &[NamingPageRef],
        reference: &NamingPageRef,
        prefix: &[u8],
        key_matches: impl FnMut(&[u8]) -> Result<bool, Cause>,
        visit: impl FnMut(&[u8], &[u8]) -> Result<bool, Cause>,
    ) -> Result<bool, Cause> {
        self.scan_page_filtered_with(pages, reference, prefix, &|_, _| Ok(()), key_matches, visit)
    }

    fn scan_page_filtered_with(
        &self,
        pages: &[NamingPageRef],
        reference: &NamingPageRef,
        prefix: &[u8],
        admit: &impl Fn(u64, u64) -> Result<(), Cause>,
        mut key_matches: impl FnMut(&[u8]) -> Result<bool, Cause>,
        mut visit: impl FnMut(&[u8], &[u8]) -> Result<bool, Cause>,
    ) -> Result<bool, Cause> {
        admit(1, 0)?;
        let page = self.page(reference)?;
        let has_chunked = page
            .page
            .rows
            .iter()
            .any(|(k, r)| k.starts_with(prefix) && r.first() == Some(&VALUE_CHUNKED_TAG));
        if !has_chunked {
            for (key, raw) in &page.page.rows {
                if key.as_slice() < prefix {
                    continue;
                }
                if !key.starts_with(prefix) {
                    return Ok(false);
                }
                match parse_value_envelope(raw)? {
                    ValueEnvelope::Inline => {}
                    ValueEnvelope::Chunked { .. } | ValueEnvelope::Tombstone => {
                        return Err(Cause::Damaged);
                    }
                }
                if !key_matches(key)? {
                    continue;
                }
                admit_row(key.len().saturating_add(raw.len() - 1), 0, admit)?;
                if !visit(key, &raw[1..])? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        let mut staged = Vec::new();
        let mut hit_end = false;
        for (key, raw) in &page.page.rows {
            if key.as_slice() < prefix {
                continue;
            }
            if !key.starts_with(prefix) {
                hit_end = true;
                break;
            }
            if key_matches(key)? {
                admit_staged_row(key, raw, admit)?;
                staged.push((key.clone(), raw.clone()));
            }
        }
        // Release the logical page borrow before faulting any chunk pages.
        drop(page);
        for (key, raw) in staged {
            let keep = match parse_value_envelope(&raw)? {
                ValueEnvelope::Inline => {
                    admit_row(key.len().saturating_add(raw.len() - 1), 0, admit)?;
                    visit(&key, &raw[1..])?
                }
                ValueEnvelope::Chunked { total, count } => {
                    admit_row(key.len().saturating_add(total), count, admit)?;
                    let full = self.reassemble(pages, &key, &raw)?;
                    visit(&key, &full)?
                }
                ValueEnvelope::Tombstone => return Err(Cause::Damaged),
            };
            if !keep {
                return Ok(false);
            }
        }
        Ok(!hit_end)
    }
}
