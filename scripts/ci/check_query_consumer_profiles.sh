#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$root/target/query-consumer-profiles"}
fixture=$(mktemp -d)
trap 'rm -r -- "$fixture"' EXIT

for profile in full core sace; do
    mkdir "$fixture/$profile"
    manifest="$fixture/$profile/Cargo.toml"
    decl=''
    host=''
    if [[ "$profile" != full ]]; then
        decl=', default-features = false'
        host=$decl
    fi
    if [[ "$profile" == sace ]]; then
        host+=', features = ["directory-home", "signal", "semantic-git", "multikey-indexes", "rebac", "blobs"]'
    fi
    cat > "$manifest" <<MANIFEST
[package]
name = "worth-query-consumer-profile"
version = "0.0.0"
edition = "2024"

[dependencies]
worth-query-decl = { path = "$root/workspaces/worth-query/crates/worth-query-decl"$decl }
worth-query-host = { path = "$root/workspaces/worth-query/crates/worth-query-host"$host }

[[test]]
name = "directory_home"
path = "$root/scripts/ci/fixtures/query_consumer_profile.rs"
MANIFEST
    if [[ "$profile" == full ]]; then
        cat >> "$manifest" <<MANIFEST

[[test]]
name = "optional_capabilities"
path = "$root/scripts/ci/fixtures/query_consumer_full.rs"
MANIFEST
    fi
    cp workspaces/worth-query/Cargo.lock "$fixture/$profile/Cargo.lock"
    graph=$(cargo tree --offline --manifest-path "$manifest" -e normal,build --prefix none -f '{p}')
    if [[ "$profile" == full ]]; then
        awk '$1 == "worth-query-package-archive" {found=1} END {exit !found}' <<< "$graph"
    else
        awk '$1 == "worth-query-package-archive" {exit 1}' <<< "$graph"
    fi
    echo "Testing Query consumer profile: $profile"
    cargo nextest run --offline --locked --manifest-path "$manifest" -j 4 "$@"
done
