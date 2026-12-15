use worth_sso::{AuthCode, RefreshTokenDigest, RefreshTokenSecret};

fn show(token: &RefreshTokenSecret, code: &AuthCode) -> String {
    format!("{token}{code}")
}

fn store(token: &RefreshTokenSecret) {
    let _ = worth_value::encode_column(token);
}

fn copy(token: &RefreshTokenSecret) -> RefreshTokenSecret {
    token.clone()
}

fn forge() -> RefreshTokenDigest {
    RefreshTokenDigest([0; 48])
}

fn code_digest(code: &AuthCode) -> [u8; 48] {
    code.digest()
}

fn main() {
    let _ = (show, store, copy, forge, code_digest);
}
