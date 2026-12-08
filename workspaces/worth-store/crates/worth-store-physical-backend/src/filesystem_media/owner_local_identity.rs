use std::sync::atomic::{AtomicU64, Ordering};

/// Correlates primitive attempts within one media-owner incarnation.
///
/// It is diagnostic identity, not persisted artifact identity or authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaOperationIdentity(u64);

impl MediaOperationIdentity {
    pub const fn value(self) -> u64 {
        self.0
    }

    pub(super) const fn new(value: u64) -> Self {
        Self(value)
    }

    #[cfg(test)]
    pub(super) const fn for_test(value: u64) -> Self {
        Self(value)
    }
}

/// Identifies one live filesystem-media owner incarnation.
///
/// It is ephemeral correlation, not stable Store identity or authority by
/// itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaOwnerIdentity([u8; 16]);

impl MediaOwnerIdentity {
    pub const fn bytes(self) -> [u8; 16] {
        self.0
    }

    pub(super) fn generate() -> Result<Self, getrandom::Error> {
        loop {
            let mut bytes = [0_u8; 16];
            getrandom::fill(&mut bytes)?;
            if bytes != [0_u8; 16] {
                return Ok(Self(bytes));
            }
        }
    }

    #[cfg(test)]
    pub(super) const fn for_test(value: u8) -> Self {
        Self([value; 16])
    }
}

/// Correlates diagnostics with a handle held by one exact media owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaHandleIdentity {
    owner: MediaOwnerIdentity,
    generation: u64,
}

impl MediaHandleIdentity {
    pub const fn owner(self) -> MediaOwnerIdentity {
        self.owner
    }

    pub const fn generation(self) -> u64 {
        self.generation
    }

    pub(super) const fn new(owner: MediaOwnerIdentity, generation: u64) -> Self {
        Self { owner, generation }
    }

    #[cfg(test)]
    pub(super) const fn for_test(value: u64) -> Self {
        Self::new(MediaOwnerIdentity::for_test(1), value)
    }
}

/// Binds concrete capability handles to one qualified media environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaQualificationIdentity(u64);

impl MediaQualificationIdentity {
    pub const fn value(self) -> u64 {
        self.0
    }

    pub(super) fn generate() -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        next_identity(&NEXT).map(Self)
    }
}

/// Issues the counter's current value and advances it; `None` once exhausted.
pub(super) fn next_identity(counter: &AtomicU64) -> Option<u64> {
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        let next = current.checked_add(1)?;
        match counter.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(previous) => return Some(previous),
            Err(observed) => current = observed,
        }
    }
}
