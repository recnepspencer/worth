use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_aftermath::{
    DeclaredAftermathPostcondition, DeclaredCompensation, DeclaredCorrectionAuthority,
    DeclaredReconciliationProcedure, PortableApplicationAftermathContract,
    PortableCorrectionMechanism,
};

use crate::binary_encoding::BinaryEncodingSink;
use crate::binary_input::BinaryInput;
use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};

use super::super::super::super::decode_budget::RecordDecodeAttempt;
use super::super::super::wire_vocabulary::{decode_optional, write_optional};

mod correction_binding;

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    contract: &PortableApplicationAftermathContract,
) -> Result<(), Denial> {
    output.u16(authority_tag(contract.authority()))?;
    write_optional(output, contract.mechanism(), write_mechanism)?;
    write_optional(output, contract.reconciliation(), |output, value| {
        output.text(value.procedure_slot())
    })?;
    if let Some(binding) = contract.correction_binding() {
        correction_binding::write(output, binding)?;
    }
    Ok(())
}

pub(super) fn decode(
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
    has_correction_binding: bool,
) -> Result<PortableApplicationAftermathContract, Denial> {
    let authority = authority_from_tag(input.u16()?)?;
    let mechanism = match input.u16()? {
        0 => None,
        1 => Some(decode_mechanism(input)?),
        _ => return Err(Denial::new(Kind::UnsupportedRecordVariant)),
    };
    let reconciliation = decode_optional(input, |input| {
        let expression = DeclaredReconciliationProcedure::new(input.text()?.to_owned());
        expression
            .validate()
            .map_err(|_| Denial::new(Kind::InvalidRecordShape))?;
        Ok(expression)
    })?;
    let contract = PortableApplicationAftermathContract::from_untrusted_fields(
        ARCHIVE_DECODE,
        authority,
        mechanism,
        reconciliation,
    );
    Ok(if has_correction_binding {
        contract.with_untrusted_correction_binding(correction_binding::decode(input, budget)?)
    } else {
        contract
    })
}

fn write_mechanism(
    output: &mut dyn BinaryEncodingSink,
    mechanism: &PortableCorrectionMechanism,
) -> Result<(), Denial> {
    match mechanism {
        PortableCorrectionMechanism::RecordedInverse(_) => {
            Err(Denial::new(Kind::UnsupportedRecordVariant))
        }
        PortableCorrectionMechanism::Compensation(value) => {
            output.u16(2)?;
            output.text(value.compensating_operation_slot())?;
            write_postcondition(output, value.postcondition())
        }
    }
}

fn decode_mechanism(input: &mut BinaryInput<'_>) -> Result<PortableCorrectionMechanism, Denial> {
    if input.u16()? != 2 {
        return Err(Denial::new(Kind::UnsupportedRecordVariant));
    }
    let slot = input.text()?.to_owned();
    let postcondition = decode_postcondition(input)?;
    let expression = DeclaredCompensation::new(slot, postcondition);
    expression
        .validate()
        .map_err(|_| Denial::new(Kind::InvalidRecordShape))?;
    Ok(PortableCorrectionMechanism::Compensation(expression))
}

fn write_postcondition(
    output: &mut dyn BinaryEncodingSink,
    value: &DeclaredAftermathPostcondition,
) -> Result<(), Denial> {
    match value {
        DeclaredAftermathPostcondition::ExactPriorTruth => Err(Denial::new(Kind::UnsupportedRecordVariant)),
        DeclaredAftermathPostcondition::InvariantRestored { invariant } => {
            output.u16(2)?;
            output.text(invariant)
        }
        DeclaredAftermathPostcondition::BusinessPostcondition { identity } => {
            output.u16(3)?;
            output.text(identity)
        }
    }
}

fn decode_postcondition(
    input: &mut BinaryInput<'_>,
) -> Result<DeclaredAftermathPostcondition, Denial> {
    match input.u16()? {
        2 => Ok(DeclaredAftermathPostcondition::InvariantRestored {
            invariant: input.text()?.to_owned(),
        }),
        3 => Ok(DeclaredAftermathPostcondition::BusinessPostcondition {
            identity: input.text()?.to_owned(),
        }),
        _ => Err(Denial::new(Kind::UnsupportedRecordVariant)),
    }
}

const fn authority_tag(value: DeclaredCorrectionAuthority) -> u16 {
    match value {
        DeclaredCorrectionAuthority::RuntimeAlone => 1,
        DeclaredCorrectionAuthority::RuntimeWithExternalOwner => 2,
        DeclaredCorrectionAuthority::NotCorrectable => 3,
    }
}
fn authority_from_tag(tag: u16) -> Result<DeclaredCorrectionAuthority, Denial> {
    match tag {
        1 => Ok(DeclaredCorrectionAuthority::RuntimeAlone),
        2 => Ok(DeclaredCorrectionAuthority::RuntimeWithExternalOwner),
        3 => Ok(DeclaredCorrectionAuthority::NotCorrectable),
        _ => Err(Denial::new(Kind::UnsupportedRecordVariant)),
    }
}
