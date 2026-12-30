use crate::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue, WorthSummary};

/// The entire answer or a refusal independent of the existence of members.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reduced<T> {
    Complete(T),
    Undisclosed,
}

impl<T> Reduced<T> {
    /// Supply the owner's visibility and each declared leaf field's access
    /// in that placement. Even opening the tree belongs inside `read`.
    pub fn read_if<E>(
        owner_visible: bool,
        fields: impl IntoIterator<Item = bool>,
        read: impl FnOnce() -> Result<T, E>,
    ) -> Result<Self, E> {
        if super::exact_sum::open_reduction(
            owner_visible,
            fields.into_iter().all(|visible| visible),
        ) {
            read().map(Self::Complete)
        } else {
            Ok(Self::Undisclosed)
        }
    }
}

impl<T: WorthBinaryValue> WorthBinaryValue for Reduced<T> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.reduced", 1)
        .__derived_variant(0, "Undisclosed")
        .__derived_variant(1, "Complete")
        .__derived_field("answer", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Undisclosed => out.write_tag_u8(0),
            Self::Complete(value) => {
                out.write_tag_u8(1);
                out.write(value)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        match input.read_tag_u8()? {
            0 => Ok(Self::Undisclosed),
            1 => input.read().map(Self::Complete),
            tag => Err(Error::UnknownTag {
                tag: u16::from(tag),
            }),
        }
    }
}

impl<S: WorthSummary> WorthSummary for Reduced<S> {
    const MAX_WIRE_BYTES: usize =
        S::MAX_WIRE_BYTES
            .saturating_add(1)
            .saturating_add(if S::FINGERPRINT.is_framed() {
                ColumnWriter::FRAME_BYTES
            } else {
                0
            });

    fn empty() -> Self {
        Self::Complete(S::empty())
    }

    fn combine(&self, later: &Self) -> Self {
        match (self, later) {
            (Self::Complete(a), Self::Complete(b)) => Self::Complete(a.combine(b)),
            _ => Self::Undisclosed,
        }
    }

    fn samples() -> Vec<Self> {
        std::iter::once(Self::Undisclosed)
            .chain(S::samples().into_iter().take(15).map(Self::Complete))
            .collect()
    }
}
