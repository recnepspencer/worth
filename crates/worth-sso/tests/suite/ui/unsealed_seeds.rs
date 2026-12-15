use worth_sso::HybridSigningKey;

fn expand(seeds: [u8; 64]) -> HybridSigningKey {
    HybridSigningKey::from_seeds(seeds)
}

fn copy(key: &HybridSigningKey) -> HybridSigningKey {
    HybridSigningKey::clone(key)
}

fn export(key: &HybridSigningKey) -> String {
    let _ = &key.ml_dsa_65;
    let _ = key.sign(b"any message");
    key.to_string()
}

fn main() {
    let _ = (expand, copy, export, worth_sso::keys::seeds::Seeds::draw);
}
