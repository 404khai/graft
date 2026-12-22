//! The `graft.toml` that `graft init` leaves for a new Root: every table
//! Graft reads, commented out and explained where it sits.
//!
//! The file is a template, not a setting. Every line that would configure
//! something is commented out, so writing it changes what Radar, Integrate,
//! layers, `graft run` and `graft trust` do in no way until someone
//! uncomments a table and commits it. `graft init` never overwrites a
//! `graft.toml` that already exists (ADR 0088).

/// What the template says about `[radar] test`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadarHint<'a> {
    /// A commented `test = "..."` with this command, detected from the
    /// project type.
    Suggested(&'a str),
    /// A commented `test` line for the operator to fill in: no project type
    /// was detected.
    Placeholder,
    /// No `[radar]` block at all, because a live one is being written
    /// instead (`graft init --radar`).
    Omitted,
}

const HEADER: &str = "\
# graft.toml — the Blueprint: what every graft of this repository gets that a
# plain git checkout cannot. `graft init` wrote this file with every setting
# commented out, so nothing in it changes anything until you uncomment a line
# and commit. Full reference: docs/blueprint.md.
#
# Uncomment one table at a time. A table that adds a command is run only after
# `graft trust` approves that exact text, so a change here is visible to you
# and approved by you before it runs.
";

const LAYERS: &str = "
# ── Layers ──────────────────────────────────────────────────────────────────
# A dependency or build tree (node_modules, target, .venv) built once from the
# files that determine it, then shared by every graft of this Root: the first
# graft pays for the build, later ones point at the same tree.
#
# [[layer]]
# path = \"node_modules\"
# inputs = [\"package.json\", \"package-lock.json\"]
# build = \"npm ci\"
# toolchain = \"node --version\"
";

const INTEGRATE: &str = "
# ── Integrate: landing grafts into Root ─────────────────────────────────────
# The gate a graft passes before it lands. Without it grafts land untested and
# `graft integrate` says so.
#
# [integrate]
# test = \"cargo test -q\"
# mode = \"commit\"        # commit, branch (graft/<name> in Root) or push
# branch = \"main\"        # the branch grafts land on; `graft land --onto` overrides it
# remote = \"origin\"      # the remote `mode = \"push\"` pushes to
# timeout_secs = 300
";

const SANDBOX: &str = "
# ── Sandbox: what `graft run` may write ─────────────────────────────────────
# Commands graft runs are confined to the graft; these are the extra paths,
# beyond it, they may write, such as a shared tool cache.
#
# [sandbox]
# write = [\"~/.cargo\", \"~/.npm\"]
";

const SHELL: &str = "
# ── Shell: the program every repository command runs under ──────────────────
# Layer builds, blueprint setup, the Integrate gate and Radar's test all run
# under it. Defaults to bash when it is on PATH, otherwise sh.
#
# [shell]
# program = \"bash\"
";

const BLUEPRINTS: &str = "
# ── Blueprints: a graft's own runtime ───────────────────────────────────────
# Ports, databases, volumes, env files and environment for a graft, so two
# grafts of this repository never share a socket, a database or a .env.
#
# [blueprint.default]
# setup = [\"npm ci\"]
# env_files = [\".env.example\"]
#
# [blueprint.default.env]
# DATABASE_URL = \"postgres://localhost/{{service.db.database}}\"
#
# [[blueprint.default.port]]
# name = \"web\"
#
# [[blueprint.default.service]]
# name = \"db\"
# kind = \"postgres-template\"
# template = \"myapp\"
";

const ELSEWHERE: &str = "
# ── Settings that are not in this file ──────────────────────────────────────
# These are per machine, not per repository, and live in config.toml under
# `graft home` (its path is the `config` line of `graft doctor`):
#
#   [fs] backend = \"reflink\"   # reflink, fuse or nfs: how grafts are materialised
#   [new] from = \"origin/main\" # the ref `graft new` starts from when given no --from
";

/// The `[radar]` section, or nothing when a live table is written instead.
fn radar_section(hint: RadarHint<'_>) -> String {
    let (test, note) = match hint {
        RadarHint::Omitted => return String::new(),
        RadarHint::Suggested(test) => (test, "            # detected for this project"),
        RadarHint::Placeholder => ("<fast command that covers the whole tree>", ""),
    };
    format!(
        "
# ── Radar: behaviour checks ─────────────────────────────────────────────────
# `graft radar --check` merges two grafts' changes in a scratch checkout and
# runs this command to answer whether they still work together. It must be
# fast and cover the whole tree (a test suite, a type check) because it runs
# once per overlapping pair, and its only verdicts are \"passes\" and \"fails\".
#
# [radar]
# test = \"{test}\"{note}
"
    )
}

/// The text of the `graft.toml` template.
#[must_use]
pub fn init_template(radar: RadarHint<'_>) -> String {
    let mut out = HEADER.to_owned();
    for section in [
        LAYERS.to_owned(),
        radar_section(radar),
        INTEGRATE.to_owned(),
        SANDBOX.to_owned(),
        SHELL.to_owned(),
        BLUEPRINTS.to_owned(),
        ELSEWHERE.to_owned(),
    ] {
        out.push_str(&section);
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{
        RadarHint, init_template, parse_blueprints, parse_integrate, parse_layers, parse_radar,
    };

    #[test]
    fn every_hint_parses_and_declares_nothing() {
        for radar in [
            RadarHint::Suggested("cargo test -q"),
            RadarHint::Placeholder,
            RadarHint::Omitted,
        ] {
            let text = init_template(radar);
            let file = "graft.toml";
            assert!(
                parse_layers(&text, file).unwrap().is_empty(),
                "the template declares no layer"
            );
            assert_eq!(parse_integrate(&text, file).unwrap().test, None);
            assert_eq!(parse_radar(&text, file).unwrap().test, None);
            assert!(parse_blueprints(&text, file).unwrap().is_empty());
        }
    }

    #[test]
    fn a_suggested_test_is_shown_but_commented() {
        let text = init_template(RadarHint::Suggested("cargo test -q"));
        assert!(text.contains("# test = \"cargo test -q\""), "{text}");
        let no_radar = init_template(RadarHint::Omitted);
        assert!(!no_radar.contains("[radar]"), "{no_radar}");
    }

    #[test]
    fn the_placeholder_names_no_command() {
        let text = init_template(RadarHint::Placeholder);
        assert!(text.contains("# test = \"<fast command"), "{text}");
    }
}
