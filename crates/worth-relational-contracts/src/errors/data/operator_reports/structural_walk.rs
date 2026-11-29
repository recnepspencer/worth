use super::*;
use crate::validation::custom_rule::interruption::CustomInvariantInterruption;
use crate::validation::data::structural_read::StructuralReadError;
use crate::validation::data::structural_walk_denial::StructuralWalkDenialKind;

report!(CustomInvariantInterruption, cause => match cause {
    CustomInvariantInterruption::Cancelled => (DenialClass::Cancelled, Disposition::Final,
        "relational.invariant.cancelled", "The invariant evaluation was cancelled."),
    CustomInvariantInterruption::DeadlineElapsed => (DenialClass::DeadlineElapsed, Disposition::Final,
        "relational.invariant.deadline", "The invariant evaluation deadline elapsed."),
});
display_error!(CustomInvariantInterruption);

report!(StructuralReadError, cause => {
    let (class, disposition) = match cause {
        StructuralReadError::WorkBudgetExceeded => (DenialClass::Exhausted, Disposition::Final),
        StructuralReadError::OutsideDeclaredAccess => (DenialClass::Authorization, Disposition::Reauthorize),
        StructuralReadError::RecordUnavailable => (DenialClass::NotFound, Disposition::Final),
    };
    (class, disposition, "relational.structural.read", "The structural read was refused.")
});
display_error!(StructuralReadError);

report!(StructuralWalkDenialKind, cause => {
    let (class, disposition) = match cause {
        StructuralWalkDenialKind::Interrupted(stop) => (stop.denial_class(), stop.disposition()),
        StructuralWalkDenialKind::Read(stop) => (stop.denial_class(), stop.disposition()),
        StructuralWalkDenialKind::MemoryAdmission(_) | StructuralWalkDenialKind::MemoryBudgetExceeded =>
            (DenialClass::Exhausted, Disposition::Final),
    };
    (class, disposition, "relational.structural.walk", "The structural walk was refused.")
});

display_error!(StructuralWalkDenialKind, cause => cause.diagnostic_summary(); cause => match cause {
    StructuralWalkDenialKind::Interrupted(stop) => Some(stop),
    StructuralWalkDenialKind::Read(stop) => Some(stop),
    StructuralWalkDenialKind::MemoryAdmission(stop) => Some(stop),
    StructuralWalkDenialKind::MemoryBudgetExceeded => None,
});
