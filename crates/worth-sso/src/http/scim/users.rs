//! `/scim/v2/Users`: a user's name and standing. `active: false`, on a
//! `PUT` or a `PATCH`, and `DELETE` deactivate the user and end every
//! session it holds before the request is answered.
use super::{filtered, listed, member, operations, scim, unhex_id, Request};
use crate::{
    identity::{hex, IdentityHome, ScimUser, ScimUserWrite},
    rp::FederatedSubject,
    wire::json::{object, quote, Json},
    Error,
};
use http::StatusCode;

use super::super::reply::{done, Reply};

const SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:User";

/// The user `sub` of the caller's provider.
fn subject(request: &Request<'_>, sub: &str) -> Result<FederatedSubject, Error> {
    FederatedSubject::new(&request.provider, sub).map_err(|_| Error::ProvisioningRefused)
}

/// The user the path names.
fn named(request: &Request<'_>) -> Result<FederatedSubject, Error> {
    let sub = unhex_id(request.id)?;
    FederatedSubject::new(&request.provider, &sub).map_err(|_| Error::NotProvisioned)
}

fn resource(subject: &FederatedSubject, user: &ScimUser) -> String {
    object([
        ("schemas", format!("[{}]", quote(SCHEMA))),
        ("id", quote(&hex(subject.sub().as_bytes()))),
        ("externalId", quote(subject.sub())),
        ("userName", quote(&user.user_name)),
        ("active", user.active.to_string()),
        ("meta", object([("resourceType", quote("User"))])),
    ])
}

fn answer(idp: &IdentityHome, subject: &FederatedSubject, status: StatusCode) -> Reply {
    let user = idp.scim_user(subject)?.ok_or(Error::NotProvisioned)?;
    scim(status, resource(subject, &user))
}

/// `active` as sent: a boolean, or the text of one, as some clients send.
fn active(value: &Json) -> Result<bool, Error> {
    match value {
        Json::Bool(active) => Ok(*active),
        Json::String(text) if text.eq_ignore_ascii_case("true") => Ok(true),
        Json::String(text) if text.eq_ignore_ascii_case("false") => Ok(false),
        Json::Null | Json::Number(_) | Json::String(_) | Json::Array(_) | Json::Object(_) => {
            Err(Error::ProvisioningRefused)
        }
    }
}

fn text(value: Option<&Json>) -> Result<&str, Error> {
    value
        .and_then(Json::as_str)
        .ok_or(Error::ProvisioningRefused)
}

/// The name and standing a `POST` or `PUT` body describes. Left out,
/// `active` is true for a new user and unchanged for one replaced.
fn described(body: &Json) -> Result<(String, Option<bool>), Error> {
    Ok((
        text(member(body, "userName"))?.into(),
        member(body, "active").map(active).transpose()?,
    ))
}

pub(super) fn get(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    answer(idp, &named(request)?, StatusCode::OK)
}

pub(super) fn list(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    let found = match filtered(&request.query, "userName")? {
        Some(name) => idp.scim_user_named(&request.provider, &name)?,
        None => match filtered(&request.query, "externalId")? {
            Some(sub) => Some(subject(request, &sub)?),
            None => return Err(Error::ProvisioningRefused),
        },
    };
    let user = match &found {
        Some(subject) => idp.scim_user(subject)?,
        None => None,
    };
    let resources: Vec<String> = (found.iter().zip(&user))
        .map(|(subject, user)| resource(subject, user))
        .collect();
    listed(&resources)
}

pub(super) fn create(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    let subject = subject(request, text(member(&request.body, "externalId"))?)?;
    let (user_name, active) = described(&request.body)?;
    idp.apply_scim_user(&subject, &ScimUserWrite::Create { user_name, active })?;
    answer(idp, &subject, StatusCode::CREATED)
}

pub(super) fn replace(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    let subject = named(request)?;
    let external = member(&request.body, "externalId").map(|id| text(Some(id)));
    if external.transpose()?.is_some_and(|id| id != subject.sub()) {
        return Err(Error::ProvisioningRefused);
    }
    let (user_name, active) = described(&request.body)?;
    let user_name = Some(user_name);
    idp.apply_scim_user(&subject, &ScimUserWrite::Update { user_name, active })?;
    answer(idp, &subject, StatusCode::OK)
}

/// Applies `replace` and `add` of `active` and `userName`, by path or by
/// a value object; other attributes are profile data this home does not
/// keep, and are ignored. Only what the operations name changes.
pub(super) fn patch(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    let subject = named(request)?;
    let (mut user_name, mut standing) = (None, None);
    let mut set = |name: &str, value: &Json| -> Result<(), Error> {
        if name.eq_ignore_ascii_case("active") {
            standing = Some(active(value)?);
        } else if name.eq_ignore_ascii_case("userName") {
            user_name = Some(text(Some(value))?.into());
        }
        Ok(())
    };
    for (op, path, value) in operations(&request.body)? {
        let value = value.ok_or(Error::ProvisioningRefused);
        match (op.as_str(), path) {
            ("replace" | "add", Some(path)) => set(path, value?)?,
            ("replace" | "add", None) => {
                let Json::Object(members) = value? else {
                    return Err(Error::ProvisioningRefused);
                };
                for (name, value) in members {
                    set(name, value)?;
                }
            }
            _ => return Err(Error::ProvisioningRefused),
        }
    }
    let active = standing;
    idp.apply_scim_user(&subject, &ScimUserWrite::Update { user_name, active })?;
    answer(idp, &subject, StatusCode::OK)
}

pub(super) fn delete(idp: &IdentityHome, request: &Request<'_>) -> Reply {
    idp.apply_scim_user(&named(request)?, &ScimUserWrite::Delete)?;
    done()
}
