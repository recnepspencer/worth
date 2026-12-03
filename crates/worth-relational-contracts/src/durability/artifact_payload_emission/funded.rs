//! Serialize a payload of unknown length once into request-funded bytes.
//!
//! Each write is charged (or polled) on the original request before it is
//! copied. The backing doubles; every growth first funds its reallocation
//! peak on the caller's retained reservation, and `finish` shrinks to the
//! exact emitted length, funding that peak too. The retained owner releases
//! its bytes before its reservation.
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use worth_execution::{
    ExecutionAllocationDenial, ExecutionMemoryReservation, MapKernelContext, MapKernelStop,
};

/// Why funded emission refused its next bytes.
#[derive(Debug)]
pub enum FundedEmissionDenial {
    /// The original request stopped while charging or polling a write.
    Request(MapKernelStop),
    /// The retained reservation refused a growth or shrink peak.
    Backing(ExecutionAllocationDenial),
    /// The emitted length left the allocation address space.
    LayoutOverflow,
    /// The allocator refused an already funded capacity.
    AllocationFailed,
}

/// Exactly the emitted bytes, retained with the reservation that funds them.
#[derive(Debug)]
pub struct FundedBytes {
    bytes: Vec<u8>,
    _memory: Option<ExecutionMemoryReservation>,
}

impl FundedBytes {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn storage_bytes(&self) -> u64 {
        self.bytes.capacity() as u64
    }
}

/// A `Write` sink over request-funded growing bytes; see the module notes.
pub struct FundedWriter<'context, 'scope, 'authority> {
    bytes: Vec<u8>,
    memory: Option<ExecutionMemoryReservation>,
    context: &'context mut MapKernelContext<'scope, 'authority>,
    refusal: Option<FundedEmissionDenial>,
}

impl<'context, 'scope, 'authority> FundedWriter<'context, 'scope, 'authority> {
    /// `memory` is the caller's (initially empty) retained reservation.
    pub fn new(
        memory: Option<ExecutionMemoryReservation>,
        context: &'context mut MapKernelContext<'scope, 'authority>,
    ) -> Self {
        Self {
            bytes: Vec::new(),
            memory,
            context,
            refusal: None,
        }
    }

    /// Bytes emitted so far.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The first recorded refusal, releasing any partial backing.
    pub fn into_refusal(mut self) -> Option<FundedEmissionDenial> {
        self.refusal.take()
    }

    /// The first recorded refusal, else the funded bytes at their current
    /// reserved capacity without a transient shrink reallocation.
    pub fn finish_unshrunk(mut self) -> Result<FundedBytes, FundedEmissionDenial> {
        if let Some(cause) = self.refusal.take() {
            return Err(cause);
        }
        Ok(FundedBytes {
            bytes: self.bytes,
            _memory: self.memory,
        })
    }

    /// The first recorded refusal, else the exact funded bytes.
    pub fn finish(mut self) -> Result<FundedBytes, FundedEmissionDenial> {
        if let Some(cause) = self.refusal.take() {
            return Err(cause);
        }
        if self.bytes.len() != self.bytes.capacity() {
            if let Some(memory) = &mut self.memory {
                let peak = self
                    .bytes
                    .len()
                    .checked_add(self.bytes.capacity())
                    .ok_or(FundedEmissionDenial::LayoutOverflow)?;
                memory
                    .grow_for_allocation(peak as u64)
                    .map_err(FundedEmissionDenial::Backing)?;
            }
            self.bytes.shrink_to_fit();
            if let Some(memory) = &mut self.memory {
                memory
                    .resize(self.bytes.capacity() as u64)
                    .expect("releasing transient shrink backing cannot exhaust memory");
            }
        }
        Ok(FundedBytes {
            bytes: self.bytes,
            _memory: self.memory,
        })
    }

    fn append(&mut self, input: &[u8]) -> Result<(), FundedEmissionDenial> {
        if self.context.has_accounting() {
            self.context.checkpoint(input.len() as u64)
        } else {
            self.context.poll()
        }
        .map_err(FundedEmissionDenial::Request)?;
        let required = self
            .bytes
            .len()
            .checked_add(input.len())
            .ok_or(FundedEmissionDenial::LayoutOverflow)?;
        if required > self.bytes.capacity() {
            self.grow(required)?;
        }
        for chunk in input.chunks(64 * 1024) {
            self.context.poll().map_err(FundedEmissionDenial::Request)?;
            self.bytes.extend_from_slice(chunk);
        }
        Ok(())
    }

    fn grow(&mut self, required: usize) -> Result<(), FundedEmissionDenial> {
        let capacity = required
            .checked_next_power_of_two()
            .filter(|capacity| *capacity <= isize::MAX as usize)
            .ok_or(FundedEmissionDenial::LayoutOverflow)?;
        if let Some(memory) = &mut self.memory {
            // Reallocation may hold old and new backing simultaneously.
            let peak = self
                .bytes
                .capacity()
                .checked_add(capacity)
                .ok_or(FundedEmissionDenial::LayoutOverflow)?;
            memory
                .grow_for_allocation(peak as u64)
                .map_err(FundedEmissionDenial::Backing)?;
        }
        self.bytes
            .try_reserve_exact(capacity - self.bytes.len())
            .map_err(|_| FundedEmissionDenial::AllocationFailed)?;
        if self.bytes.capacity() != capacity {
            return Err(FundedEmissionDenial::AllocationFailed);
        }
        if let Some(memory) = &mut self.memory {
            memory
                .resize(capacity as u64)
                .expect("releasing transient growth backing cannot exhaust memory");
        }
        Ok(())
    }
}

impl Write for FundedWriter<'_, '_, '_> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if self.refusal.is_some() {
            return Err(io::Error::other("funded payload emission already refused"));
        }
        match self.append(input) {
            Ok(()) => Ok(input.len()),
            Err(cause) => {
                self.refusal = Some(cause);
                Err(io::Error::other("funded payload emission refused"))
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// SHA-256 hash `bytes` inside the caller's request context, polling every
/// 64 KiB so cancellation and deadlines remain responsive on large payloads.
pub fn hash_polled(
    bytes: &[u8],
    context: &mut MapKernelContext<'_, '_>,
) -> Result<[u8; 32], MapKernelStop> {
    hash_polled_observed(bytes, context, |_| {})
}

/// Like [`hash_polled`], reporting each hashed chunk length to `observe`.
pub fn hash_polled_observed(
    bytes: &[u8],
    context: &mut MapKernelContext<'_, '_>,
    mut observe: impl FnMut(usize),
) -> Result<[u8; 32], MapKernelStop> {
    let mut hash = Sha256::new();
    if bytes.is_empty() {
        context.poll()?;
        return Ok(hash.finalize().into());
    }
    for chunk in bytes.chunks(64 * 1024) {
        context.poll()?;
        observe(chunk.len());
        hash.update(chunk);
    }
    Ok(hash.finalize().into())
}
