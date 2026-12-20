import tomllib

from worth_app_guard.cases import Case
from worth_app_guard.rules.clippy_policy import POLICY

FULL = POLICY.read_text()
PATHS = len(tomllib.loads(FULL)["disallowed-methods"])  # a shadowing config misses each
DENY = "\n[lints]\nworkspace = true\n"
WORKSPACE = """[workspace]
members = ["crates/app"]

[workspace.lints.clippy]
disallowed_methods = "{level}"
"""
APP = '[package]\nname = "app"\nversion = "0.1.0"\n'


def tree(level: str, member: str, clippy: str, **more: str) -> dict[str, str]:
    return {"Cargo.toml": WORKSPACE.format(level=level), "crates/app/Cargo.toml": member,
            "crates/app/src/lib.rs": "pub fn f() {}\n", "clippy.toml": clippy, **more}


ON = {"clippy_toml": "clippy.toml"}
CASES = [
    Case("a policy path dropped from the workspace config", tree(
        "deny", APP + DENY, FULL.replace('  { path = "std::thread::spawn"', '  # { path = "std::thread::spawn"')),
        errors=1, manifest=ON),
    Case("the lint left at warn, and a member that does not inherit", tree("warn", APP, FULL),
         errors=2, manifest=ON),
    Case("a nested clippy.toml shadows the workspace policy", tree(
        "deny", APP + DENY, FULL, **{"crates/app/clippy.toml": "too-many-arguments-threshold = 9\n"}),
        errors=PATHS, manifest=ON),
    Case("the full policy, denied and inherited, composed with app paths", tree(
        "deny", APP + DENY, FULL.replace("disallowed-methods = [",
                                         'disallowed-methods = [\n  "my_app::legacy::open",')),
        manifest=ON),
    Case("no clippy_toml declared: the policy is not checked", tree("warn", APP, ""), manifest={}),
    Case("a config Clippy never discovers does not count", {
        **{k: v for k, v in tree("deny", APP + DENY, "").items() if k != "clippy.toml"}, "conf/worth.toml": FULL},
        errors=2, manifest={"clippy_toml": "conf/worth.toml"}),  # the file itself, and the package left without one
    Case("a hidden .clippy.toml at the workspace root is discovered", {
        **{k: v for k, v in tree("deny", APP + DENY, "").items() if k != "clippy.toml"}, ".clippy.toml": FULL},
        manifest={"clippy_toml": ".clippy.toml"}),
]
