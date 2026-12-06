use crate::ExpectedSubstrateRev;

/// Global writes are available in live environments.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubstrateWritePosture {
    Live,
    Sandbox,
}

/// A refusal at the global write boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum SubstrateDenial {
    /// The compare-and-set condition failed.
    SubstrateHeadMoved {
        expected: ExpectedSubstrateRev,
        current: ExpectedSubstrateRev,
    },
    /// Sandbox sessions have read-only access to global state.
    SandboxGlobalWrite,
}

impl SubstrateWritePosture {
    /// Rejects sandbox writes before opening a transaction.
    pub const fn check(self) -> Result<(), SubstrateDenial> {
        match self {
            Self::Live => Ok(()),
            Self::Sandbox => Err(SubstrateDenial::SandboxGlobalWrite),
        }
    }
}

impl ExpectedSubstrateRev {
    /// Compares the observed revision with the current revision at publication.
    pub fn check_current(self, current: Self) -> Result<(), SubstrateDenial> {
        if self == current {
            Ok(())
        } else {
            Err(SubstrateDenial::SubstrateHeadMoved {
                expected: self,
                current,
            })
        }
    }
}

impl std::fmt::Display for SubstrateDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::SubstrateHeadMoved { .. } => "the global revision changed",
            Self::SandboxGlobalWrite => "sandbox sessions cannot write global data",
        })
    }
}

impl std::error::Error for SubstrateDenial {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SubstrateSeq;
    use worth_foundational::facade::HomeIdentity;

    fn observed(home: u8, position: u64) -> ExpectedSubstrateRev {
        ExpectedSubstrateRev::observed(
            HomeIdentity::from_observed_bytes([home; 16]).unwrap(),
            SubstrateSeq::from_position(position),
        )
    }

    #[test]
    fn compare_and_set_requires_the_same_home_and_position() {
        let expected = observed(1, 4);
        assert_eq!(expected.check_current(observed(1, 4)), Ok(()));
        for current in [observed(1, 5), observed(2, 4)] {
            assert_eq!(
                expected.check_current(current),
                Err(SubstrateDenial::SubstrateHeadMoved { expected, current }),
            );
        }
    }

    #[test]
    fn sandbox_posture_refuses_writes() {
        assert_eq!(SubstrateWritePosture::Live.check(), Ok(()));
        assert_eq!(
            SubstrateWritePosture::Sandbox.check(),
            Err(SubstrateDenial::SandboxGlobalWrite),
        );
    }
}
