//! Coalesce a serializer's many small writes into bounded chunks.
//!
//! MessagePack emits one write per marker and scalar, so a commit payload
//! reaches its sink as thousands of writes of a few bytes. Each downstream
//! meter checkpoint, digest update and request-array copy then runs once per
//! chunk instead of once per marker. Bytes, their order and their total are
//! unchanged; only the granularity at which a sink observes them grows to at
//! most [`STAGED_CHUNK`] bytes.
use std::io::{self, Write};

/// Bytes coalesced before one downstream write.
pub const STAGED_CHUNK: usize = 4096;

/// A fixed inline stage in front of `inner`. Call [`StagedWrite::finish`]:
/// a dropped stage discards its unwritten tail.
pub struct StagedWrite<'a, W: Write + ?Sized> {
    inner: &'a mut W,
    staged: [u8; STAGED_CHUNK],
    len: usize,
    emitted: usize,
}

impl<'a, W: Write + ?Sized> StagedWrite<'a, W> {
    pub fn new(inner: &'a mut W) -> Self {
        Self {
            inner,
            staged: [0; STAGED_CHUNK],
            len: 0,
            emitted: 0,
        }
    }

    /// Writes the staged tail, so every byte reached `inner` exactly once.
    pub fn finish(mut self) -> io::Result<()> {
        self.drain()
    }

    /// Position in this stream, including bytes still in the inline stage.
    pub fn position(&self) -> io::Result<usize> {
        Self::end(self.emitted, self.len)
    }

    fn end(emitted: usize, buffered: usize) -> io::Result<usize> {
        emitted
            .checked_add(buffered)
            .ok_or_else(|| io::Error::other("staged output exceeds the stream address space"))
    }

    fn drain(&mut self) -> io::Result<()> {
        let len = std::mem::take(&mut self.len);
        if len == 0 {
            return Ok(());
        }
        let end = Self::end(self.emitted, len)?;
        self.inner.write_all(&self.staged[..len])?;
        self.emitted = end;
        Ok(())
    }
}

impl<W: Write + ?Sized> Write for StagedWrite<'_, W> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.write_all(input)?;
        Ok(input.len())
    }

    fn write_all(&mut self, input: &[u8]) -> io::Result<()> {
        if input.len() > STAGED_CHUNK - self.len {
            self.drain()?;
            if input.len() >= STAGED_CHUNK {
                let end = Self::end(self.emitted, input.len())?;
                self.inner.write_all(input)?;
                self.emitted = end;
                return Ok(());
            }
        }
        let next = self.len + input.len();
        self.staged[self.len..next].copy_from_slice(input);
        self.len = next;
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.drain()?;
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::{StagedWrite, STAGED_CHUNK};
    use std::io::Write;

    /// Records each downstream write so the test sees chunking and bytes.
    #[derive(Default)]
    struct Recorder {
        writes: Vec<Vec<u8>>,
    }
    impl Write for Recorder {
        fn write(&mut self, input: &[u8]) -> std::io::Result<usize> {
            self.writes.push(input.to_vec());
            Ok(input.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn staged_positions_preserve_platform_width_and_detect_overflow() {
        let mut sink = std::io::sink();
        let mut staged = StagedWrite::new(&mut sink);
        staged.emitted = usize::MAX - 1;
        staged.write_all(&[3]).unwrap();
        assert_eq!(staged.position().unwrap(), usize::MAX);
        staged.write_all(&[7]).unwrap();
        assert!(staged.position().is_err());
        assert!(staged.finish().is_err());
    }

    #[test]
    fn coalesced_writes_reach_the_sink_once_in_order_and_in_bounded_chunks() {
        let inputs: Vec<Vec<u8>> = (0..3000_u32)
            .map(|i| vec![(i % 251) as u8; 1 + (i % 7) as usize])
            .chain([vec![9; STAGED_CHUNK + 3], vec![7; 2]])
            .collect();
        let mut sink = Recorder::default();
        let mut staged = StagedWrite::new(&mut sink);
        let mut position = 0;
        for input in &inputs {
            staged.write_all(input).unwrap();
            position += input.len();
            assert_eq!(staged.position().unwrap(), position);
        }
        staged.finish().unwrap();
        assert_eq!(sink.writes.concat(), inputs.concat());
        let oversized = sink
            .writes
            .iter()
            .filter(|w| w.len() > STAGED_CHUNK)
            .count();
        assert_eq!(
            oversized, 1,
            "only the one oversized input passes through whole"
        );
        assert!(
            sink.writes.len() < inputs.len() / 100,
            "{} writes",
            sink.writes.len()
        );
    }
}
