use super::Records;
use crate::InspectionDenial as Denial;

impl Records<'_> {
    pub(super) fn visit_manifest_blocks<Reference: Copy, Block>(
        &self,
        root: Reference,
        subject: &'static str,
        mut read: impl FnMut(Reference) -> Result<Block, Denial>,
        children: impl Fn(&Block) -> Option<&[Reference]>,
        mut visit: impl FnMut(&Block) -> Result<(), Denial>,
    ) -> Result<u64, Denial> {
        // Charge one encoded page plus space for the decoded rows, frame on
        // the traversal path and decoder scratch. Heap storage keeps the same
        // budget enforceable when a caller raises the memory limit.
        let block_bytes = 4 * self.format().page_size().bytes() as usize;
        let depth_limit = self.budget / 2 / block_bytes;
        let mut path: Vec<(Block, usize)> = Vec::new();
        let mut next = Some(root);
        let mut blocks = 0;
        loop {
            if let Some(reference) = next {
                if path.len() == depth_limit {
                    return Err(Denial::memory(subject));
                }
                let block = read(reference)?;
                visit(&block)?;
                blocks += 1;
                next = children(&block).and_then(|rows| rows.first()).copied();
                if next.is_some() {
                    path.try_reserve_exact(1)
                        .map_err(|_| Denial::memory(subject))?;
                    path.push((block, 1));
                }
            } else if let Some((parent, index)) = path.last_mut() {
                next = children(parent).and_then(|rows| rows.get(*index)).copied();
                if next.is_some() {
                    *index += 1;
                } else {
                    path.pop();
                }
            } else {
                return Ok(blocks);
            }
        }
    }
}
