//! `/scim/v2/Groups`: a group's members, each a user of the same
//! provider. Membership is governance's: SCIM adds and removes members,
//! and a member a provider's sign-ins also claim stays one until both
//! drop it.
use super::{filtered, listed, member, operations, scim, unhex_id, Request};
use crate::{
    identity::{hex, IdentityHome},
    rp::FederatedSubject,
    wire::json::{object, quote, Json},
    Error,
};
use http::StatusCode;
use std::collections::BTreeSet;

use super::super::reply::{done, Reply};

const SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:Group";

type Members = BTreeSet<FederatedSubject>;

fn resource(name: &str, members: &[FederatedSubject]) -> String {
    let members: Vec<String> = (members.iter())
        .map(|m| object([("value", quote(&hex(m.sub().as_bytes())))]))
        .collect();
    object([
        ("schemas", format!("[{}]", quote(SCHEMA))),
        ("id", quote(&hex(name.as_bytes()))),
        ("displayName", quote(name)),
        ("members", format!("[{}]", members.join(","))),
        ("meta", object([("resourceType", quote("Group"))])),
    ])
}

fn answer(idp: &IdentityHome, request: &Request<'_>, name: &str, status: StatusCode) -> Reply {
    let members = idp.scim_group(&request.provider, name)?;
    scim(
        status,
        resource(name, &members.ok_or(Error::NotProvisioned)?),
    )
}

/// The user a member's `value` names.
fn user(request: &Request<'_>, id: &str) -> Result<FederatedSubject, Error> {
    let sub = unhex_id(id).map_err(|_| Error::ProvisioningRefused)?;
    FederatedSubject::new(&request.provider, &sub).map_err(|_| Error::ProvisioningRefused)
}

/// The users a `members` array names.
fn members(request: &Request<'_>, value: Option<&Json>) -> Result<Members, Error> {
    let Some(Json::Array(listed)) = value else {
        return Err(Error::ProvisioningRefused);
    };
    let id = |m| member(m, "value").and_then(Json::as_str);
    (listed.iter())
        .map(|m| user(request, id(m).ok_or(Error::ProvisioningRefused)?))
        .collect()
}

/// The group's name, which a write may repeat but never change.
fn same_name(name: &str, value: Option<&Json>) -> Result<(), Error> {
    match value.map(Json::as_str) {
        None => Ok(()),
        Some(Some(given)) if given == name => Ok(()),
        Some(_) => Err(Error::ProvisioningRefused),
    }
}

pub(super) fn get(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    answer(idp, request, &unhex_id(request.id)?, StatusCode::OK)
}

pub(super) fn list(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    let name = filtered(&request.query, "displayName")?.ok_or(Error::ProvisioningRefused)?;
    let found = idp.scim_group(&request.provider, &name)?;
    let resources: Vec<String> = found.iter().map(|m| resource(&name, m)).collect();
    listed(&resources)
}

pub(super) fn create(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    let name = member(&request.body, "displayName").and_then(Json::as_str);
    let name = name.ok_or(Error::ProvisioningRefused)?;
    let given = member(&request.body, "members");
    let members = given.map_or(Ok(Members::new()), |m| members(request, Some(m)))?;
    idp.provision_group(&request.provider, name, Some(&members), true)?;
    answer(idp, request, name, StatusCode::CREATED)
}

pub(super) fn replace(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    let name = unhex_id(request.id)?;
    same_name(&name, member(&request.body, "displayName"))?;
    let given = member(&request.body, "members");
    let members = given.map_or(Ok(Members::new()), |m| members(request, Some(m)))?;
    idp.provision_group(&request.provider, &name, Some(&members), false)?;
    answer(idp, request, &name, StatusCode::OK)
}

/// Applies `add`, `remove` and `replace` of `members`, including a
/// `members[value eq "<id>"]` path, and a `replace` that repeats the name.
pub(super) fn patch(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    let name = unhex_id(request.id)?;
    let current = idp.scim_group(&request.provider, &name)?;
    let mut set: Members = current.ok_or(Error::NotProvisioned)?.into_iter().collect();
    for (op, path, value) in operations(&request.body)? {
        let path = path.map(|p| p.trim());
        let one = path
            .and_then(|p| p.strip_prefix("members[value eq "))
            .and_then(|p| p.strip_suffix(']'));
        match (op.as_str(), path, one) {
            ("add", Some(p), None) if p.eq_ignore_ascii_case("members") => {
                set.extend(members(request, value)?);
            }
            ("remove", Some(p), None) if p.eq_ignore_ascii_case("members") => match value {
                Some(value) => members(request, Some(value))?.iter().for_each(|m| {
                    set.remove(m);
                }),
                None => set.clear(),
            },
            ("remove", Some(_), Some(id)) => {
                let Some(Json::String(id)) = Json::parse(id.as_bytes()) else {
                    return Err(Error::ProvisioningRefused);
                };
                set.remove(&user(request, &id)?);
            }
            ("replace", Some(p), None) if p.eq_ignore_ascii_case("members") => {
                set = members(request, value)?;
            }
            ("replace", Some(p), None) if p.eq_ignore_ascii_case("displayName") => {
                same_name(&name, value)?;
            }
            ("replace", None, None) => {
                let value = value.ok_or(Error::ProvisioningRefused)?;
                same_name(&name, member(value, "displayName"))?;
                if let Some(given) = member(value, "members") {
                    set = members(request, Some(given))?;
                }
            }
            _ => return Err(Error::ProvisioningRefused),
        }
    }
    idp.provision_group(&request.provider, &name, Some(&set), false)?;
    done()
}

pub(super) fn delete(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    idp.provision_group(&request.provider, &unhex_id(request.id)?, None, false)?;
    done()
}
