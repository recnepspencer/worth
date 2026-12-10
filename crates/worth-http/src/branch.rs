//! Branch selection headers. `X-Worth-Branch` names the branch a request
//! reads or writes, only under a prefix the policy allows; `If-Match`
//! carries the branch head (`"<64 hex>"`) a read expects. A malformed,
//! repeated or disallowed header is refused before any handler runs; a
//! branch the principal may not read is not found, exactly like one that
//! does not exist.

use http::header::IF_MATCH;
use http::HeaderMap;
use worth_query_host::{CommitId, Error as HostError, Session};

use crate::error::Error;
use crate::message::unhex;
use crate::problem::{ProblemDetails, ProblemKind};

/// The branch header.
pub const BRANCH_HEADER: &str = "x-worth-branch";

/// What a route does with the branch headers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RouteClass {
    /// Reads answered from one pinned head: both headers.
    Read,
    /// Writes and uploads: the branch header; `If-Match` is refused,
    /// since an action states its preconditions per row.
    Write,
    /// Signed webhooks: neither; they run on the main branch.
    Webhook,
}

/// Which branches a request may name.
#[derive(Clone, Debug, Default)]
pub struct BranchHeaderPolicy {
    prefixes: Vec<String>,
}

/// The branch a request selected and the head it expects.
#[derive(Clone, Debug, Default)]
pub(crate) struct BranchSelection {
    pub(crate) name: Option<String>,
    pub(crate) expected: Option<CommitId>,
}

fn is_branch_name(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._/".contains(&b))
        && !name.starts_with('/')
        && !name.contains("//")
}

fn refused(detail: &'static str) -> ProblemDetails {
    ProblemDetails::new(ProblemKind::BadRequest).with_detail(detail)
}

/// The one value of header `name`, as visible ASCII.
fn single(
    headers: &HeaderMap,
    name: impl http::header::AsHeaderName,
) -> Result<Option<&str>, ProblemDetails> {
    let mut values = headers.get_all(name).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(refused("a branch header is repeated"));
    }
    value
        .to_str()
        .map(Some)
        .map_err(|_| refused("a branch header is not visible ASCII"))
}

impl BranchHeaderPolicy {
    /// Every request reads and writes the main branch; any branch header
    /// is refused.
    pub fn main_only() -> Self {
        Self::default()
    }

    /// Requests may name a branch whose name starts with one of
    /// `prefixes`.
    pub fn named(prefixes: &[&str]) -> Result<Self, Error> {
        if prefixes.iter().any(|p| !is_branch_name(p)) {
            return Err(Error::Config {
                why: "a branch prefix is not a branch name: 1-128 of [A-Za-z0-9-._/]",
            });
        }
        Ok(Self {
            prefixes: prefixes.iter().map(|p| (*p).to_owned()).collect(),
        })
    }

    /// The selection `headers` make on a route of `class`.
    pub(crate) fn select(
        &self,
        headers: &HeaderMap,
        class: RouteClass,
    ) -> Result<BranchSelection, ProblemDetails> {
        let name = single(headers, BRANCH_HEADER)?;
        let expected = single(headers, IF_MATCH)?;
        if let Some(name) = name {
            if class == RouteClass::Webhook {
                return Err(refused(
                    "a webhook runs on the main branch; send no branch header",
                ));
            }
            if !is_branch_name(name) {
                return Err(refused("the branch name is malformed"));
            }
            if !self.prefixes.iter().any(|p| name.starts_with(p.as_str())) {
                return Err(ProblemDetails::new(ProblemKind::Forbidden)
                    .with_detail("the branch is outside this server's branch policy"));
            }
        }
        let expected =
            match (expected, class) {
                (None, _) => None,
                (Some(tag), RouteClass::Read) => {
                    let hex = tag.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
                    let head = hex.and_then(unhex::<32>).ok_or_else(|| {
                        refused("If-Match must be one strong ETag of a branch head")
                    })?;
                    Some(CommitId::from_bytes(head))
                }
                (Some(_), RouteClass::Write | RouteClass::Webhook) => return Err(refused(
                    "If-Match is answered on read routes; an action states expect_stamp per row",
                )),
            };
        Ok(BranchSelection {
            name: name.map(str::to_owned),
            expected,
        })
    }
}

impl BranchSelection {
    /// Moves `session` onto the selected branch. A session opens on the
    /// main branch, where its rows disclose by its grants; a named branch
    /// needs `Read` on that branch, and one the principal may not read is
    /// not found, exactly like one that does not exist.
    pub(crate) fn enter<P>(&self, session: &Session<P>) -> Result<(), HostError> {
        let Some(name) = &self.name else {
            return Ok(());
        };
        let branches = session.branches();
        branches.switch(branches.lookup(name)?)
    }
}
