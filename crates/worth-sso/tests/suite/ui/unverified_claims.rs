use worth_sso::{TokenClaims, UnverifiedToken};

fn peek(token: &UnverifiedToken) -> TokenClaims {
    let _ = token.payload();
    TokenClaims::from_payload(&token.signed)
}

fn main() {
    let _ = peek;
}
