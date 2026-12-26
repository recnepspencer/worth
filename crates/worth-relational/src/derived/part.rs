//! The target tree needs each footprint for its summaries. Leave the ordered
//! observations encoded until that particular reader is demanded. A large
//! record gets its own page links so neighbouring edits need not copy it.
use super::footprint::Footprint;
use super::persist::Settled;
use crate::pages::{Incoming, Outgoing, PageCodec, Spilled};
use crate::Error;
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes};

#[derive(Clone)]
pub(crate) struct Part {
    pub(super) footprint: Footprint,
    body: Body,
}

#[derive(Clone)]
enum Body {
    Fresh(Settled),
    Inline(InlineBytes),
    Linked(Spilled<Settled>),
}

impl Part {
    // About one store page of full point reads, counting reads of any kind. Pack shorter lists together.
    fn large(value: &Settled) -> bool {
        value.reads.len() > 64
    }

    pub(super) fn new(value: Settled) -> Self {
        Self {
            footprint: Footprint::of(&value),
            body: if Self::large(&value) {
                Body::Linked(Spilled::new(value))
            } else {
                Body::Fresh(value)
            },
        }
    }

    pub(super) fn load(&self) -> Result<Settled, Error> {
        let value = match &self.body {
            Body::Fresh(value) => return Ok(value.clone()),
            Body::Inline(bytes) => decode_admitted(bytes.as_bytes(), DecodeBudget::STORED)?,
            Body::Linked(part) => (*part.load()?).clone(),
        };
        if Self::large(&value) != matches!(self.body, Body::Linked(_))
            || Footprint::of(&value) != self.footprint
        {
            return Err(Error::Corrupt("derived part layout or footprint"));
        }
        Ok(value)
    }
}

impl PageCodec for Part {
    type Wire = (<Footprint as PageCodec>::Wire, Option<InlineBytes>);

    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        let bytes = match &self.body {
            Body::Fresh(value) => Some(InlineBytes::try_new(encode_column(value)?.into_vec())?),
            Body::Inline(bytes) => Some(bytes.clone()),
            Body::Linked(part) => {
                part.wire(out)?;
                None
            }
        };
        Ok((self.footprint.wire(out)?, bytes))
    }

    fn unwire((summary, bytes): Self::Wire, input: &mut Incoming<'_>) -> Result<Self, Error> {
        let part = Self {
            footprint: Footprint::unwire(summary, input)?,
            body: match bytes {
                Some(bytes) => Body::Inline(bytes),
                None => Body::Linked(Spilled::unwire(0, input)?),
            },
        };
        if input.pages().inspecting() {
            part.load()?;
        }
        Ok(part)
    }
}
