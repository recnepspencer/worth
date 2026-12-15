//! How the OAuth routes read a request: an authorization by GET or by a
//! form POST, the form media types clients send, percent escapes read
//! strictly, the values a request must carry, and a return page that
//! already has a query.
use super::{fixture::*, oidc_client::*, sso_world::*};

const FORM: &str = "application/x-www-form-urlencoded";
const INVALID_REQUEST: &[u8] = br#"{"error":"invalid_request"}"#;

fn refused(reply: &Reply) {
    assert_eq!(
        (reply.status, &reply.body[..]),
        (400, INVALID_REQUEST),
        "{}",
        reply.head
    );
}

/// The parameters of a default authorization request, as a form.
fn parameters(pkce: &Pkce) -> Test<String> {
    let request = authorization(pkce, &[]);
    Ok(request.split_once('?').ok_or("query")?.1.to_owned())
}

fn post_authorization(w: &World, media: &str, form: &str) -> Test<Reply> {
    let headers = format!("Content-Type: {media}\r\n");
    w.send("POST", "/oauth/authorize", &headers, form.as_bytes())
}

#[test]
fn an_authorization_posted_as_a_form_completes_like_one_sent_by_get() -> Test {
    let w = World::open()?;
    let pkce = pkce(1);
    let cookie = w.recover(1)?;
    let tx = tx_of(&post_authorization(&w, FORM, &parameters(&pkce)?)?)?;
    let redirect = complete(&w, &cookie, &tx)?.decode::<Redirect>()?;
    let code = code_of(redirect.location.as_str())?;
    assert_eq!(redeem(&w, &code, CALLBACK, &pkce.verifier)?.status, 200);
    // A POST reads its body, never its query.
    let path = authorization(&pkce, &[]);
    let headers = format!("Content-Type: {FORM}\r\n");
    refused(&w.send("POST", &path, &headers, b"")?);
    Ok(())
}

#[test]
fn a_form_may_name_its_type_in_any_case_and_only_a_utf8_charset() -> Test {
    let w = World::open()?;
    let form = parameters(&pkce(1))?;
    for media in [
        "application/x-www-form-urlencoded; charset=UTF-8",
        "application/x-www-form-urlencoded;charset=utf-8",
        "Application/X-WWW-Form-Urlencoded",
    ] {
        tx_of(&post_authorization(&w, media, &form)?)?;
    }
    for media in [
        "application/x-www-form-urlencoded; charset=iso-8859-1",
        "application/x-www-form-urlencoded; charset=utf-8; boundary=x",
        "application/x-www-form-urlencoded; utf-8",
        "application/x-www-form-urlencodedx",
        "text/plain",
    ] {
        refused(&post_authorization(&w, media, &form)?);
    }
    // The binary `/auth` type stays exact.
    let begin = "/auth/passkey/login/begin";
    let typed = "Content-Type: application/octet-stream; charset=utf-8\r\n";
    assert_eq!(w.send("POST", begin, typed, b"")?.status, 401);
    Ok(())
}

#[test]
fn a_percent_escape_is_two_hex_digits_and_nothing_else() -> Test {
    let w = World::open()?;
    let pkce = pkce(1);
    let without_state = authorization(&pkce, &[("state", "")]);
    for escape in ["%+a", "%+0", "%-1", "%0", "%zz"] {
        refused(&w.get(&format!("{without_state}&state={escape}"), None)?);
    }
    tx_of(&w.get(&format!("{without_state}&state=%2Ba"), None)?)?;
    Ok(())
}

#[test]
fn an_authorization_needs_a_state_and_a_nonce_that_are_not_empty() -> Test {
    let w = World::open()?;
    let pkce = pkce(1);
    for name in ["state", "nonce"] {
        let without = authorization(&pkce, &[(name, "")]);
        refused(&w.get(&without, None)?);
        refused(&w.get(&format!("{without}&{name}="), None)?);
    }
    Ok(())
}

#[test]
fn logout_returns_to_a_page_with_a_query_by_adding_the_state_to_it() -> Test {
    const BACK: &str = "https://notes.example.com/bye?from=idp";
    let w = World::serving(notes().post_logout_redirect_uri(BACK), |config| config)?;
    let pkce = pkce(1);
    let (_, code) = code_for(&w, 1, &pkce)?;
    let tokens = redeem(&w, &code, CALLBACK, &pkce.verifier)?;
    let hint = member(tokens.text()?, "id_token").ok_or("id_token")?;
    let logout = format!(
        "/oauth/logout?id_token_hint={hint}&post_logout_redirect_uri={}&state=s-1",
        encode(BACK)
    );
    let reply = w.get(&logout, None)?;
    assert_eq!(reply.status, 302, "{}", reply.head);
    assert_eq!(
        reply.header("Location"),
        Some(&*format!("{BACK}&state=s-1"))
    );
    Ok(())
}
