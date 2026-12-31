//! A domain refusal is a canonical value. Its presentation is never its wire identity.
use std::fmt::{self, Debug, Display};

use crate::{Verdict, WorthBinaryValue};
use worth_value::ColumnReader;
use worth_value::ColumnWriter;
use worth_value::Error as ValueError;
use worth_value::TypeFingerprint;

/// A producer's bounded, reference-free domain evidence.
// v2-guard: law-trait
pub trait ProducerRefusal:
    WorthBinaryValue + Clone + Display + Debug + Send + Sync + 'static
{
}

/// The default for a producer that cannot refuse in its domain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NoRefusal {}

impl ProducerRefusal for NoRefusal {}

impl Display for NoRefusal {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {}
    }
}

impl WorthBinaryValue for NoRefusal {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.no_refusal", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, _: &mut ColumnWriter) -> Result<(), ValueError> {
        match *self {}
    }

    fn decode(_: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        Err(ValueError::NonCanonical {
            reason: "NoRefusal has no inhabitants",
        })
    }
}

impl<P: WorthBinaryValue, R: WorthBinaryValue> WorthBinaryValue for Verdict<P, R> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.verdict", 1)
        .__derived_variant(0, "Proved")
        .__derived_field("0", P::FINGERPRINT)
        .__derived_variant(1, "Refuted")
        .__derived_field("0", R::FINGERPRINT)
        .__derived_variant(2, "Undecided")
        .__derived_field("0", R::FINGERPRINT)
        .__derived_variant(3, "NotApplicable");
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        match self {
            Self::Proved(proof) => {
                out.write_tag_u8(0);
                out.write(proof)
            }
            Self::Refuted(reason) => {
                out.write_tag_u8(1);
                out.write(reason)
            }
            Self::Undecided(reason) => {
                out.write_tag_u8(2);
                out.write(reason)
            }
            Self::NotApplicable => {
                out.write_tag_u8(3);
                Ok(())
            }
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        match input.read_tag_u8()? {
            0 => Ok(Self::Proved(input.read()?)),
            1 => Ok(Self::Refuted(input.read()?)),
            2 => Ok(Self::Undecided(input.read()?)),
            3 => Ok(Self::NotApplicable),
            tag => Err(ValueError::UnknownTag { tag: tag.into() }),
        }
    }
}
