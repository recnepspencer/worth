//! Primitive canonical custody fields, shared by journal and checkpoint frames.
use super::vocabulary::{HomeCustodyPrincipal, HomeReviewChoice, HomeReviewId, MAXIMUM_TEXT_BYTES};
use super::HomeBranchCustodyDenial as Denial;

pub(super) enum Frame<'a> {
    Measure(&'a mut usize),
    Write(&'a mut Vec<u8>),
}

impl Frame<'_> {
    pub(super) fn bytes(&mut self, bytes: &[u8]) {
        match self {
            Self::Measure(len) => **len = len.saturating_add(bytes.len()),
            Self::Write(out) => out.extend_from_slice(bytes),
        }
    }

    pub(super) fn tag(&mut self, tag: u8) {
        self.bytes(&[tag]);
    }

    pub(super) fn u64(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }

    pub(super) fn optional_u64(&mut self, value: Option<u64>) {
        self.tag(u8::from(value.is_some()));
        self.u64(value.unwrap_or(0));
    }

    pub(super) fn optional_digest(&mut self, digest: Option<[u8; 32]>) {
        self.tag(u8::from(digest.is_some()));
        if let Some(digest) = digest {
            self.bytes(&digest);
        }
    }

    pub(super) fn text(&mut self, text: &str) {
        self.bytes(&(text.len() as u32).to_le_bytes());
        self.bytes(text.as_bytes());
    }

    pub(super) fn choice(&mut self, choice: &HomeReviewChoice) {
        let bytes = choice.bytes();
        self.bytes(&(bytes.len() as u16).to_le_bytes());
        self.bytes(bytes);
    }

    pub(super) fn principal(&mut self, principal: &HomeCustodyPrincipal) {
        self.text(principal.issuer());
        self.text(principal.subject());
    }

    pub(super) fn review(&mut self, tag: u8, review: HomeReviewId, revision: u64) {
        self.tag(tag);
        self.u64(review.0);
        self.u64(revision);
    }

    pub(super) fn promotion(&mut self, tag: u8, promotion: u64) {
        self.tag(tag);
        self.u64(promotion);
    }
}

pub(super) struct Input<'a>(pub(super) &'a [u8]);

impl<'a> Input<'a> {
    pub(super) fn take(&mut self, count: usize) -> Result<&'a [u8], Denial> {
        if count > self.0.len() {
            return Err(Denial::Malformed);
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }

    pub(super) fn array<const N: usize>(&mut self) -> Result<[u8; N], Denial> {
        self.take(N)?.try_into().map_err(|_| Denial::Malformed)
    }

    pub(super) fn byte(&mut self) -> Result<u8, Denial> {
        self.array::<1>().map(|[byte]| byte)
    }

    pub(super) fn u64(&mut self) -> Result<u64, Denial> {
        self.array().map(u64::from_le_bytes)
    }

    pub(super) fn optional(&mut self) -> Result<Option<u64>, Denial> {
        match (self.byte()?, self.u64()?) {
            (0, 0) => Ok(None),
            (1, value) => Ok(Some(value)),
            _ => Err(Denial::Malformed),
        }
    }

    pub(super) fn optional_digest(&mut self) -> Result<Option<[u8; 32]>, Denial> {
        match self.byte()? {
            0 => Ok(None),
            1 => Ok(Some(self.array()?)),
            _ => Err(Denial::Malformed),
        }
    }

    pub(super) fn rows(&mut self, minimum_record_bytes: usize) -> Result<usize, Denial> {
        let count = usize::try_from(self.u64()?).map_err(|_| Denial::Malformed)?;
        if count > self.0.len() / minimum_record_bytes {
            return Err(Denial::Malformed);
        }
        Ok(count)
    }

    pub(super) fn text(&mut self) -> Result<String, Denial> {
        let length = u32::from_le_bytes(self.array()?) as usize;
        if length > MAXIMUM_TEXT_BYTES {
            return Err(Denial::Malformed);
        }
        std::str::from_utf8(self.take(length)?)
            .map(str::to_owned)
            .map_err(|_| Denial::Malformed)
    }

    pub(super) fn choice(&mut self) -> Result<HomeReviewChoice, Denial> {
        let length = usize::from(u16::from_le_bytes(self.array()?));
        HomeReviewChoice::new(self.take(length)?).ok_or(Denial::Malformed)
    }

    pub(super) fn principal(&mut self) -> Result<HomeCustodyPrincipal, Denial> {
        Ok(HomeCustodyPrincipal::new(self.text()?, self.text()?))
    }
}
