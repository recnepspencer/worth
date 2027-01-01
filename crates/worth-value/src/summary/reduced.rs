use crate::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue, WorthSummary};

/// The entire answer or a refusal independent of the existence of members.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Whole<T> {
    Known(T),
    Undisclosed,
}

impl<T> Whole<T> {
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Whole<U> {
        match self {
            Self::Known(value) => Whole::Known(f(value)),
            Self::Undisclosed => Whole::Undisclosed,
        }
    }
    pub fn try_map<U, E>(self, f: impl FnOnce(T) -> Result<U, E>) -> Result<Whole<U>, E> {
        match self {
            Self::Known(value) => f(value).map(Whole::Known),
            Self::Undisclosed => Ok(Whole::Undisclosed),
        }
    }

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
            read().map(Self::Known)
        } else {
            Ok(Self::Undisclosed)
        }
    }
}

impl<T: WorthBinaryValue> WorthBinaryValue for Whole<T> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.whole", 1)
        .__derived_variant(0, "Undisclosed")
        .__derived_variant(1, "Known")
        .__derived_field("answer", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Undisclosed => out.write_tag_u8(0),
            Self::Known(value) => {
                out.write_tag_u8(1);
                out.write(value)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        match input.read_tag_u8()? {
            0 => Ok(Self::Undisclosed),
            1 => input.read().map(Self::Known),
            tag => Err(Error::UnknownTag {
                tag: u16::from(tag),
            }),
        }
    }
}

impl<S: WorthSummary> WorthSummary for Whole<S> {
    const MAX_WIRE_BYTES: usize =
        S::MAX_WIRE_BYTES
            .saturating_add(1)
            .saturating_add(if S::FINGERPRINT.is_framed() {
                ColumnWriter::FRAME_BYTES
            } else {
                0
            });

    fn empty() -> Self {
        Self::Known(S::empty())
    }

    fn combine(&self, later: &Self) -> Self {
        match (self, later) {
            (Self::Known(a), Self::Known(b)) => Self::Known(a.combine(b)),
            _ => Self::Undisclosed,
        }
    }

    fn samples() -> Vec<Self> {
        std::iter::once(Self::Undisclosed)
            .chain(S::samples().into_iter().take(15).map(Self::Known))
            .collect()
    }
}
