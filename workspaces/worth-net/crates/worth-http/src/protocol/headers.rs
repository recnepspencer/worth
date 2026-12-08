use http::{header, HeaderMap};
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_query_host::facade::{branches::BranchName, ExpectedHeadToken};

use super::{commit_coordinate, ProblemDetails};

#[derive(Debug, Default, Clone, Copy, Eq, PartialEq)]
pub enum BranchHeaderPolicy {
    #[default]
    Deny,
    AllowNamedBranches,
}

#[derive(Default)]
pub(crate) struct ProtocolHeaders {
    pub(crate) key: Option<String>,
    pub(crate) head: Option<ExpectedHeadToken>,
    pub(crate) branch: Option<BranchName>,
    pub(crate) as_of: Option<DurableCompositeCommitIdentity>,
}

impl ProtocolHeaders {
    pub(crate) fn parse(
        headers: &HeaderMap,
        branches: BranchHeaderPolicy,
    ) -> Result<Self, ProblemDetails> {
        let key = single(headers, "idempotency-key")?
            .map(|key| {
                if key.len() > 256
                    || !key
                        .bytes()
                        .all(|byte| byte.is_ascii_graphic() && byte != b',')
                {
                    return Err(ProblemDetails::bad_request());
                }
                Ok(key.to_owned())
            })
            .transpose()?;

        let head = single(headers, header::IF_MATCH.as_str())?
            .map(|head| {
                let head = head
                    .strip_prefix('"')
                    .and_then(|head| head.strip_suffix('"'))
                    .ok_or_else(ProblemDetails::bad_request)?;
                ExpectedHeadToken::parse_opaque_string(head)
                    .map_err(|_| ProblemDetails::bad_request())
            })
            .transpose()?;

        let branch = single(headers, "x-worth-branch")?
            .map(|branch| match branches {
                BranchHeaderPolicy::Deny => Err(ProblemDetails::bad_request()),
                BranchHeaderPolicy::AllowNamedBranches => {
                    BranchName::new(branch).map_err(|_| ProblemDetails::bad_request())
                }
            })
            .transpose()?;

        let as_of = single(headers, "x-worth-as-of")?
            .map(|value| commit_coordinate::decode(value).ok_or_else(ProblemDetails::bad_request))
            .transpose()?;

        Ok(Self {
            key,
            head,
            branch,
            as_of,
        })
    }
}

pub(crate) fn single<'a>(
    headers: &'a HeaderMap,
    name: &str,
) -> Result<Option<&'a str>, ProblemDetails> {
    let all = headers.get_all(name);
    let mut values = all.iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(ProblemDetails::bad_request());
    }
    let value = value.to_str().map_err(|_| ProblemDetails::bad_request())?;
    if value.is_empty() {
        return Err(ProblemDetails::bad_request());
    }
    Ok(Some(value))
}
