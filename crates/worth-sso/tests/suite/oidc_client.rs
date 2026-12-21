//! An OAuth client and relying party, written from RFC 6749, RFC 7636 and
//! OpenID Connect Core: it starts the code flow, finishes it on the login
//! page, redeems the code and checks the JWS the provider signs with keys
//! read from its JWKS, by the algorithms' own verifiers.
use super::{fixture::*, sso_world::*};
use aws_lc_rs::{
    digest::{digest, SHA256},
    signature::{UnparsedPublicKey, ED25519, ML_DSA_65},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use worth_query_decl::BoundedString;

pub const ML_DSA_65_PUBLIC: usize = 1952;

pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// The string value of member `key` in a flat JSON text.
pub fn member<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let start = json.find(&format!("\"{key}\":\""))? + key.len() + 4;
    let rest = json.get(start..)?;
    rest.get(..rest.find('"')?)
}

/// A PKCE verifier and its S256 challenge.
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

pub fn pkce(seed: u8) -> Pkce {
    let verifier = URL_SAFE_NO_PAD.encode([seed; 32]);
    let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
    Pkce {
        verifier,
        challenge,
    }
}

/// An authorization request's query, with `changes` replacing or adding
/// fields and an empty value dropping one.
pub fn authorization(pkce: &Pkce, changes: &[(&str, &str)]) -> String {
    let mut fields = vec![
        ("response_type", "code".to_owned()),
        ("client_id", CLIENT.to_owned()),
        ("redirect_uri", CALLBACK.to_owned()),
        ("scope", "openid notes".to_owned()),
        ("state", "s-1".to_owned()),
        ("nonce", "n-1".to_owned()),
        ("code_challenge", pkce.challenge.clone()),
        ("code_challenge_method", "S256".to_owned()),
    ];
    for (name, value) in changes {
        fields.retain(|(n, _)| n != name);
        if !value.is_empty() {
            fields.push((name, (*value).to_owned()));
        }
    }
    let query: Vec<String> = fields
        .iter()
        .map(|(n, v)| format!("{n}={}", encode(v)))
        .collect();
    format!("/oauth/authorize?{}", query.join("&"))
}

/// The transaction the login page is sent with.
pub fn tx_of(reply: &Reply) -> Test<String> {
    assert_eq!(reply.status, 302, "{}", reply.head);
    let location = reply.header("Location").ok_or("location")?;
    Ok(location
        .strip_prefix("/login?tx=")
        .ok_or("the login page")?
        .to_owned())
}

/// The login page finishing transaction `tx` for the signed-in browser:
/// where it sends the browser next.
pub fn complete(w: &impl Front, cookie: &str, tx: &str) -> Test<Reply> {
    let body = binary(&AuthTxComplete {
        tx: BoundedString::new(tx)?,
    })?;
    w.post("/auth/tx/complete", Some(cookie), &body)
}

/// The code a redirect to the client carries.
pub fn code_of(location: &str) -> Test<String> {
    let query = location.split_once('?').ok_or("query")?.1;
    let code = query.split('&').find_map(|f| f.strip_prefix("code="));
    Ok(code.ok_or("code")?.to_owned())
}

pub fn redeem(w: &impl Front, code: &str, redirect: &str, verifier: &str) -> Test<Reply> {
    let body = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={CLIENT}&code_verifier={}",
        encode(code),
        encode(redirect),
        encode(verifier)
    );
    w.form("/oauth/token", &body)
}

pub fn refresh(w: &World, token: &str) -> Test<Reply> {
    let body = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={CLIENT}",
        encode(token)
    );
    w.form("/oauth/token", &body)
}

/// A browser of subject `n` signed in by recovery, and a code the client
/// holds for it with `pkce`.
pub fn code_for(w: &World, n: u8, pkce: &Pkce) -> Test<(String, String)> {
    let cookie = w.recover(n)?;
    let tx = tx_of(&w.get(&authorization(pkce, &[]), None)?)?;
    let redirect = complete(w, &cookie, &tx)?.decode::<Redirect>()?;
    Ok((cookie, code_of(redirect.location.as_str())?))
}

/// Verifies compact JWS `token` of type `typ` by both halves of the JWKS
/// key its `kid` names; returns its claims.
pub fn verified_claims(w: &World, token: &str, typ: &str) -> Test<String> {
    let segments: Vec<&str> = token.split('.').collect();
    let [header, claims, signature] =
        <[&str; 3]>::try_from(segments).map_err(|_| "three segments")?;
    let header = String::from_utf8(URL_SAFE_NO_PAD.decode(header)?)?;
    assert_eq!(member(&header, "alg"), Some("MLDSA65-Ed25519"));
    assert_eq!(member(&header, "typ"), Some(typ));
    let kid = member(&header, "kid").ok_or("kid")?;
    let jwks = w.get("/.well-known/jwks.json", None)?;
    let entry = jwks
        .text()?
        .split("{\"kty\"")
        .find(|e| member(e, "kid") == Some(kid));
    let public =
        URL_SAFE_NO_PAD.decode(member(entry.ok_or("the kid's key")?, "pub").ok_or("pub")?)?;
    let (ml_dsa_key, ed25519_key) = public.split_at(ML_DSA_65_PUBLIC);
    let signature = URL_SAFE_NO_PAD.decode(signature)?;
    let (ml_dsa, ed25519) = signature.split_at(ML_DSA_65_SIGNATURE);
    let signed = token.rsplit_once('.').ok_or("signed part")?.0.as_bytes();
    UnparsedPublicKey::new(&ML_DSA_65, ml_dsa_key)
        .verify(signed, ml_dsa)
        .map_err(|_| "ML-DSA-65")?;
    UnparsedPublicKey::new(&ED25519, ed25519_key)
        .verify(signed, ed25519)
        .map_err(|_| "Ed25519")?;
    Ok(String::from_utf8(URL_SAFE_NO_PAD.decode(claims)?)?)
}

/// The session family an ID token's `sid` names.
pub fn sid(claims: &str) -> Test<[u8; 16]> {
    let hex = member(claims, "sid").ok_or("sid")?;
    let mut family = [0; 16];
    for (at, byte) in family.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(at * 2..at * 2 + 2).ok_or("sid")?, 16)?;
    }
    Ok(family)
}
