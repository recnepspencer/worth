//! Allocation admission for owned redo decoding. Admission grants no replay authority.

use std::{collections::TryReserveError, convert::Infallible};

use super::PhysicalRecoveryProjectionDenial;
use crate::CanonicalRedoWireDenial;

/// The caller owns every admitted charge until the decoded values and decoder
/// scratch have been disposed. Requests include temporarily overlapping backing;
/// implementations may conservatively retain all requests for that lifetime.
pub trait PhysicalRecoveryDecodeStorage {
    type Denial;
    fn admit_allocation(&mut self, bytes: u64) -> Result<(), Self::Denial>;
}

#[derive(Debug)]
pub enum PhysicalRecoveryDecodeFailure<D> {
    Canonical(CanonicalRedoWireDenial),
    Projection(PhysicalRecoveryProjectionDenial),
    Allocation(D),
    AllocationFailed {
        requested: u64,
        cause: TryReserveError,
    },
    AllocatorExceededReservation {
        requested: u64,
        actual: u64,
    },
    SizeOverflow,
}

impl<D> From<PhysicalRecoveryProjectionDenial> for PhysicalRecoveryDecodeFailure<D> {
    fn from(denial: PhysicalRecoveryProjectionDenial) -> Self {
        Self::Projection(denial)
    }
}

impl<D> From<CanonicalRedoWireDenial> for PhysicalRecoveryDecodeFailure<D> {
    fn from(denial: CanonicalRedoWireDenial) -> Self {
        Self::Canonical(denial)
    }
}

/// A decode allocation budget exceeded its caller-admitted byte ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeStorageBudgetExceeded {
    pub admitted: u64,
    pub required: u64,
}

/// Conservative byte-budget [`PhysicalRecoveryDecodeStorage`] enforcing an
/// exact caller-supplied allocation limit before every owned decode allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundedDecodeStorage {
    admitted: u64,
    used: u64,
}

impl BoundedDecodeStorage {
    pub fn new(admitted: u64) -> Self {
        Self { admitted, used: 0 }
    }

    pub fn used_bytes(&self) -> u64 {
        self.used
    }
}

impl PhysicalRecoveryDecodeStorage for BoundedDecodeStorage {
    type Denial = DecodeStorageBudgetExceeded;

    fn admit_allocation(&mut self, bytes: u64) -> Result<(), Self::Denial> {
        let Some(required) = self.used.checked_add(bytes) else {
            return Err(DecodeStorageBudgetExceeded {
                admitted: self.admitted,
                required: u64::MAX,
            });
        };
        if required > self.admitted {
            return Err(DecodeStorageBudgetExceeded {
                admitted: self.admitted,
                required,
            });
        }
        self.used = required;
        Ok(())
    }
}

pub(crate) struct UnrestrictedDecodeStorage;

impl PhysicalRecoveryDecodeStorage for UnrestrictedDecodeStorage {
    type Denial = Infallible;
    fn admit_allocation(&mut self, _: u64) -> Result<(), Infallible> {
        Ok(())
    }
}

pub(crate) fn reserve_vec<T, S: PhysicalRecoveryDecodeStorage>(
    count: usize,
    storage: &mut S,
) -> Result<Vec<T>, PhysicalRecoveryDecodeFailure<S::Denial>> {
    let bytes = admit_reservation::<T, S>(count, storage)?;
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|cause| {
        PhysicalRecoveryDecodeFailure::AllocationFailed {
            requested: bytes,
            cause,
        }
    })?;
    if std::mem::size_of::<T>() != 0 && values.capacity() != count {
        let actual = (values.capacity() as u64)
            .checked_mul(std::mem::size_of::<T>() as u64)
            .ok_or(PhysicalRecoveryDecodeFailure::SizeOverflow)?;
        return Err(
            PhysicalRecoveryDecodeFailure::AllocatorExceededReservation {
                requested: bytes,
                actual,
            },
        );
    }
    Ok(values)
}

/// The storage charge of a `count`-element scratch vector, admitted without
/// allocating it: a caller that finds it needs no scratch still charges its
/// storage exactly as `reserve_vec` would.
pub(crate) fn admit_reservation<T, S: PhysicalRecoveryDecodeStorage>(
    count: usize,
    storage: &mut S,
) -> Result<u64, PhysicalRecoveryDecodeFailure<S::Denial>> {
    let bytes = count
        .checked_mul(std::mem::size_of::<T>())
        .filter(|bytes| *bytes <= isize::MAX as usize)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or(PhysicalRecoveryDecodeFailure::SizeOverflow)?;
    storage
        .admit_allocation(bytes)
        .map_err(PhysicalRecoveryDecodeFailure::Allocation)?;
    Ok(bytes)
}

pub(crate) fn copy_box<S: PhysicalRecoveryDecodeStorage>(
    bytes: &[u8],
    storage: &mut S,
) -> Result<Box<[u8]>, PhysicalRecoveryDecodeFailure<S::Denial>> {
    copy_box_joined([bytes, &[]], 0, storage)
}

/// One admitted owned copy of `parts[0]`, `zeros` zero bytes and `parts[1]`.
pub(crate) fn copy_box_joined<S: PhysicalRecoveryDecodeStorage>(
    parts: [&[u8]; 2],
    zeros: usize,
    storage: &mut S,
) -> Result<Box<[u8]>, PhysicalRecoveryDecodeFailure<S::Denial>> {
    let length = parts[0]
        .len()
        .checked_add(zeros)
        .and_then(|length| length.checked_add(parts[1].len()))
        .ok_or(PhysicalRecoveryDecodeFailure::SizeOverflow)?;
    let mut owned = reserve_vec(length, storage)?;
    owned.extend_from_slice(parts[0]);
    owned.resize(parts[0].len() + zeros, 0);
    owned.extend_from_slice(parts[1]);
    Ok(owned.into_boxed_slice())
}

pub(crate) fn projection_denial(
    failure: PhysicalRecoveryDecodeFailure<Infallible>,
) -> PhysicalRecoveryProjectionDenial {
    match failure {
        PhysicalRecoveryDecodeFailure::Projection(denial) => denial,
        PhysicalRecoveryDecodeFailure::Allocation(never) => match never {},
        _ => PhysicalRecoveryProjectionDenial::EntryLimit,
    }
}

pub(crate) fn canonical_denial(
    failure: PhysicalRecoveryDecodeFailure<Infallible>,
) -> CanonicalRedoWireDenial {
    match failure {
        PhysicalRecoveryDecodeFailure::Canonical(denial) => denial,
        PhysicalRecoveryDecodeFailure::Projection(PhysicalRecoveryProjectionDenial::EntryLimit) => {
            CanonicalRedoWireDenial::ProjectionEntryLimit
        }
        PhysicalRecoveryDecodeFailure::Projection(
            PhysicalRecoveryProjectionDenial::UnsupportedVersion(version),
        ) => CanonicalRedoWireDenial::UnsupportedRecoveryProjectionVersion(version),
        PhysicalRecoveryDecodeFailure::Projection(_) => {
            CanonicalRedoWireDenial::InvalidRecoveryProjection
        }
        PhysicalRecoveryDecodeFailure::Allocation(never) => match never {},
        _ => CanonicalRedoWireDenial::CounterOverflow,
    }
}
