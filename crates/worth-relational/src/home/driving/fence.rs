use super::{DriveReport, EffectDriver, EffectPin, Error, Home};

/// The provider must durably raise this destination's fence before
/// acknowledging. Check it atomically with stable-key acceptance. Retain
/// outcomes and generation closures across crashes and term changes.
pub struct ProviderFence {
    home: worth_id::HomeId,
    destination: u64,
    term: u64,
}
impl ProviderFence {
    pub fn term(&self) -> u64 {
        self.term
    }
    pub fn destination(&self) -> u64 {
        self.destination
    }
    pub fn home(&self) -> worth_id::HomeId {
        self.home
    }
}

/// Explicit enrollment. Ordinary drivers have no registration fallback.
// v2-guard: law-trait
pub trait FencedProvider: EffectDriver {
    fn register(&self, fence: &ProviderFence) -> bool;
}
pub struct ProviderAttempt<'a> {
    pub(super) pin: &'a EffectPin,
    pub(super) fence: Option<&'a ProviderFence>,
}
impl ProviderAttempt<'_> {
    /// A clustered Home commits the elected term as its incarnation.
    pub fn incarnation(&self) -> Option<u64> {
        self.fence.map(ProviderFence::term)
    }
    pub fn generation(&self) -> u64 {
        self.pin.generation
    }
    pub fn fence(&self) -> Option<&ProviderFence> {
        self.fence
    }
}

impl Home {
    pub fn drive_fenced(
        &self,
        destination: u64,
        driver: &impl FencedProvider,
        limit: usize,
    ) -> Result<DriveReport, Error> {
        self.read_fence()?;
        let leader = self.leader()?;
        let fence = ProviderFence {
            home: self.store().home(),
            destination,
            term: leader.term(),
        };
        if limit == 0 || !self.effect_posture()?.admits(destination) || !driver.register(&fence) {
            return Ok(DriveReport::default());
        }
        self.read_fence()?;
        self.drive(driver, limit, Some(&fence))
    }
}
