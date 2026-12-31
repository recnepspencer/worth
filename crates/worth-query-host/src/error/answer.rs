//! What a supplier and an asker are told of a value the check refused.
use std::fmt;

use worth_query_decl::lowering::RefusalOf;
use worth_query_decl::lowering::{ProducerRefusal, WorthAnswer};
use worth_value::{decode_admitted, encode_column, DecodeBudget};

/// A value its question's check refused, with the declared reason.
#[derive(Clone, Debug)]
pub struct AnswerRefusal {
    answer: &'static str,
    reason: Vec<u8>,
    shown: Box<str>,
}

impl AnswerRefusal {
    pub(crate) fn new(
        answer: &'static str,
        reason: &impl ProducerRefusal,
    ) -> Result<Self, worth_value::Error> {
        Ok(Self {
            answer,
            reason: encode_column(reason)?.into_vec(),
            shown: reason.to_string().into(),
        })
    }

    /// The answer entity whose check refused.
    pub fn answer(&self) -> &'static str {
        self.answer
    }

    /// The canonical bytes of the typed reason.
    pub fn as_bytes(&self) -> &[u8] {
        &self.reason
    }

    /// The typed reason, when `A` is the answer that was refused.
    pub fn reason<A: WorthAnswer>(&self) -> Option<RefusalOf<A>> {
        (self.answer == A::ROW_NAME)
            .then(|| decode_admitted(&self.reason, DecodeBudget::STORED).ok())
            .flatten()
    }
}

impl fmt::Display for AnswerRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the value for `{}` was refused: {}",
            self.answer, self.shown
        )
    }
}
