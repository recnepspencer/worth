use crate::full_verification_reason::FullVerificationReason;

pub enum PublicationRecoveryStop {
    Reason(FullVerificationReason),
    Closure(crate::facade::ConsumedOutputVerificationStop),
    Registration(crate::settlement_registration_stop::SettlementRegistrationStop),
    Admission(worth_relational::facade::mvcc::CompanionPreflightStop),
}

impl PublicationRecoveryStop {
    pub fn reason(self) -> FullVerificationReason {
        match self {
            Self::Reason(reason) => reason,
            Self::Closure(_) | Self::Registration(_) | Self::Admission(_) => {
                FullVerificationReason::RegistrationIncomplete
            }
        }
    }
}
