//! SCIM 2.0 (RFC 7643, RFC 7644): the users and groups an external
//! provider provisions. A provider's SCIM client is the workload named
//! like the provider, admitted only with a hybrid token for
//! [`SCIM_AUDIENCE`] confined to the purpose the routes were mounted with,
//! and it reaches only its own provider's users and groups. Any other
//! caller gets one empty `401`.
//!
//! A user's `id` is its `externalId` in hex, and its `externalId` is the
//! `sub` its provider's ID tokens name, so provisioning and sign-in reach
//! one principal. A group's `id` is its `displayName` in hex, and the
//! name never changes.
mod groups;
mod users;

use super::reply::{auth_refused, respond, Reply};
use crate::{
    identity::{unhex, IdentityHome},
    policy::TokenPolicy,
    wire::{
        form::Form,
        json::{object, quote, Json},
    },
    Error,
};
use bytes::Bytes;
use http::{request::Parts, Method, Response, StatusCode};
use std::sync::Arc;
use worth_http::{matches_media_type, WorthHttpRouter};
use worth_query_decl::WorthProgram;
use worth_query_host::{PrincipalStatus, PurposeId};

/// The audience of the tokens a SCIM client presents.
pub const SCIM_AUDIENCE: &str = "worth.sso.scim";

const MEDIA: &str = "application/scim+json";
const BODY: usize = 512 * 1024;
const ERROR: &str = "urn:ietf:params:scim:api:messages:2.0:Error";
const LIST: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";

struct Scim {
    idp: IdentityHome,
    purpose: PurposeId,
}

/// A SCIM request, admitted: the provider its caller provisions, the
/// last path segment, the query and the body.
struct Request<'a> {
    provider: Box<str>,
    id: &'a str,
    query: Form,
    body: Json,
}

type Route = fn(&IdentityHome, &Request<'_>) -> Reply;

const USERS: &str = "/scim/v2/Users";
const USER: &str = "/scim/v2/Users/*";
const GROUPS: &str = "/scim/v2/Groups";
const GROUP: &str = "/scim/v2/Groups/*";

const ROUTES: [(Method, &str, Route); 12] = [
    (Method::GET, USERS, users::list),
    (Method::POST, USERS, users::create),
    (Method::GET, USER, users::get),
    (Method::PUT, USER, users::replace),
    (Method::PATCH, USER, users::patch),
    (Method::DELETE, USER, users::delete),
    (Method::GET, GROUPS, groups::list),
    (Method::POST, GROUPS, groups::create),
    (Method::GET, GROUP, groups::get),
    (Method::PUT, GROUP, groups::replace),
    (Method::PATCH, GROUP, groups::patch),
    (Method::DELETE, GROUP, groups::delete),
];

/// Serves SCIM 2.0 at `/scim/v2/Users` and `/scim/v2/Groups` for every
/// provider `idp` federates, to its workload holding `purpose`.
pub fn mount_scim_routes<P: WorthProgram>(
    router: &mut WorthHttpRouter<P>,
    idp: &IdentityHome,
    purpose: PurposeId,
) -> Result<(), Error> {
    let scim = Arc::new(Scim {
        idp: idp.clone(),
        purpose,
    });
    for (method, path, route) in ROUTES {
        let scim = Arc::clone(&scim);
        let handler = move |parts: &Parts, body: Bytes, _| Ok(scim.serve(parts, &body, route));
        router
            .protocol_route(method, path, BODY, handler)
            .map_err(|_| Error::InvalidConfig)?;
    }
    Ok(())
}

impl Scim {
    fn serve(&self, parts: &Parts, body: &[u8], route: Route) -> Response<Bytes> {
        let Ok(provider) = self.caller(parts) else {
            return auth_refused();
        };
        let request = read(parts, body).map(|(id, query, body)| Request {
            provider,
            id,
            query,
            body,
        });
        match request.and_then(|request| route(&self.idp, &request)) {
            Ok(response) => response,
            Err(error) => refused(&error),
        }
    }

    /// The provider whose SCIM client presents the request's token: an
    /// active workload of that name, for this purpose, acting for no user.
    fn caller(&self, parts: &Parts) -> Result<Box<str>, Error> {
        let token = crate::identity::bearer(&parts.headers)?;
        let now = self.idp.now()?;
        let verifier = self.idp.verifier(TokenPolicy::HybridPqOnly, SCIM_AUDIENCE);
        let claims = verifier.verify(token, now)?;
        let workload = claims.workload.as_ref().ok_or(Error::ClaimsRefused)?;
        let admitted = self.idp.revocations().admits(claims.session_id, now)?
            && claims.purpose == Some(self.purpose)
            && workload.on_behalf_of.is_none()
            && self.idp.standing_of(&claims.principal_key)? == PrincipalStatus::Active;
        if !admitted {
            return Err(Error::ClaimsRefused);
        }
        Ok(self.idp.provider(&workload.workload_id)?.id)
    }
}

/// The last path segment, the query, and the body a write carries.
fn read<'a>(parts: &'a Parts, body: &[u8]) -> Result<(&'a str, Form, Json), Error> {
    let id = parts.uri.path().rsplit('/').next().unwrap_or_default();
    let query = parts.uri.query().unwrap_or_default().as_bytes();
    let query = Form::parse(query).ok_or(Error::ProvisioningRefused)?;
    if [Method::GET, Method::DELETE].contains(&parts.method) {
        return Ok((id, query, Json::Null));
    }
    let media = parts.headers.get(http::header::CONTENT_TYPE);
    let media = media.and_then(|m| m.to_str().ok()).unwrap_or_default();
    if !matches_media_type(media, MEDIA) && !matches_media_type(media, "application/json") {
        return Err(Error::ProvisioningRefused);
    }
    let body = Json::parse(body).ok_or(Error::ProvisioningRefused)?;
    Ok((id, query, body))
}

fn scim(status: StatusCode, body: String) -> Reply {
    Ok(respond(status, Some(MEDIA), body.into_bytes()))
}

fn refused(error: &Error) -> Response<Bytes> {
    let (status, scim_type) = if matches!(error, Error::NotProvisioned) {
        (StatusCode::NOT_FOUND, None)
    } else if matches!(error, Error::AlreadyProvisioned) {
        (StatusCode::CONFLICT, Some("uniqueness"))
    } else if matches!(error, Error::ProvisioningRefused | Error::FederationRefused) {
        (StatusCode::BAD_REQUEST, Some("invalidValue"))
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, None)
    };
    let mut members = vec![
        ("schemas", format!("[{}]", quote(ERROR))),
        ("status", quote(status.as_str())),
        ("detail", quote(&error.to_string())),
    ];
    members.extend(scim_type.map(|t| ("scimType", quote(t))));
    respond(status, Some(MEDIA), object(members).into_bytes())
}

/// A list of `resources`, each already JSON.
fn listed(resources: &[String]) -> Reply {
    let count = resources.len().to_string();
    scim(
        StatusCode::OK,
        object([
            ("schemas", format!("[{}]", quote(LIST))),
            ("totalResults", count.clone()),
            ("startIndex", "1".into()),
            ("itemsPerPage", count),
            ("Resources", format!("[{}]", resources.join(","))),
        ]),
    )
}

/// The value of a `filter` of the one form these routes answer,
/// `<attribute> eq "<value>"`, when it names `attribute`. A list without
/// one would be every resource, which is refused as too many.
fn filtered(query: &Form, attribute: &str) -> Result<Option<String>, Error> {
    let filter = query.get("filter").ok_or(Error::ProvisioningRefused)?;
    let mut words = filter.splitn(3, ' ');
    let (Some(name), Some(op), Some(value)) = (words.next(), words.next(), words.next()) else {
        return Err(Error::ProvisioningRefused);
    };
    let Some(Json::String(value)) = Json::parse(value.as_bytes()) else {
        return Err(Error::ProvisioningRefused);
    };
    if !op.eq_ignore_ascii_case("eq") {
        return Err(Error::ProvisioningRefused);
    }
    Ok(name.eq_ignore_ascii_case(attribute).then_some(value))
}

/// The text a resource id writes in hex.
fn unhex_id(id: &str) -> Result<String, Error> {
    let bytes = unhex(id).ok_or(Error::NotProvisioned)?;
    String::from_utf8(bytes).map_err(|_| Error::NotProvisioned)
}

/// A member of an object, its name read as SCIM reads attribute names:
/// in any case.
fn member<'a>(value: &'a Json, name: &str) -> Option<&'a Json> {
    let Json::Object(members) = value else {
        return None;
    };
    let mut found = members.iter().filter(|(k, _)| k.eq_ignore_ascii_case(name));
    found.next().map(|(_, v)| v)
}

/// The operations of a PatchOp body, each with its `op` in lowercase.
fn operations(body: &Json) -> Result<Vec<(String, Option<&str>, Option<&Json>)>, Error> {
    let Some(Json::Array(ops)) = member(body, "Operations") else {
        return Err(Error::ProvisioningRefused);
    };
    ops.iter()
        .map(|op| {
            let name = member(op, "op").and_then(Json::as_str);
            let name = name.ok_or(Error::ProvisioningRefused)?.to_ascii_lowercase();
            Ok((
                name,
                member(op, "path").and_then(Json::as_str),
                member(op, "value"),
            ))
        })
        .collect()
}
