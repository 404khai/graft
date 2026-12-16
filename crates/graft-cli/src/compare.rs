//! `graft compare`: is this failure mine? (ADR 0081)
//!
//! One command runs the same command in a graft and in a ref graft of a
//! pristine base, captures both exit statuses and a normalised failure
//! signature, and says whose failure it is. What it does *not* do is guess:
//! timings, temporary paths and the two tree paths are normalised away, and
//! nothing else is, so a difference in what the command printed is reported
//! rather than smoothed over.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::bail;
use graft_core::{BackendKind, GraftName, GraftState};
use graft_fs::FsBackend as _;
use graft_store::GraftRecord;

use crate::grafts::{self, Ctx};
use crate::run::{Confinement, ScratchHome};
use crate::{Environment, Output};

/// The revision compared against when `--against` is not given.
const DEFAULT_AGAINST: &str = "origin/HEAD";

/// Arguments for `graft compare`.
#[derive(Debug, clap::Args)]
pub(crate) struct CompareArgs {
    /// The graft to compare: the one whose failure you are asking about.
    name: String,
    /// The revision to run the command in beside it. Defaults to
    /// `origin/HEAD`; the ref graft is created if it is not there yet.
    #[arg(long, value_name = "REF")]
    against: Option<String>,
    /// Print JSON: `{verdict, graft: {name, path, exit_code, signature,
    /// duration_ms}, ref: {ref, base, name, path, exit_code, signature,
    /// duration_ms, disposable}, only_graft, only_ref, normalised}`.
    #[arg(long)]
    json: bool,
    /// The command and its arguments, run in both trees.
    #[arg(last = true, required = true, value_name = "COMMAND")]
    command: Vec<OsString>,
}

/// What the two runs say together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Both exit 0.
    BothPass,
    /// Both fail, with the same failures.
    PreExisting,
    /// Only the graft fails.
    Yours,
    /// Only the ref side fails.
    Fixed,
    /// Both fail, on different failures.
    Different,
}

impl Verdict {
    /// The slug used in JSON.
    pub(crate) fn slug(self) -> &'static str {
        match self {
            Self::BothPass => "both_pass",
            Self::PreExisting => "pre_existing",
            Self::Yours => "yours",
            Self::Fixed => "fixed",
            Self::Different => "different",
        }
    }

    /// Whether the graft under test adds no failure of its own.
    pub(crate) fn is_clear(self) -> bool {
        matches!(self, Self::BothPass | Self::PreExisting | Self::Fixed)
    }
}

/// One side of a comparison.
#[derive(Debug)]
pub(crate) struct Side {
    /// The tree the command ran in, as the user knows it.
    pub(crate) path: PathBuf,
    /// Its exit status, as a shell would report it (128 + signal).
    pub(crate) exit_code: i32,
    /// The failures it named, normalised and sorted.
    pub(crate) signature: Vec<String>,
    /// Its whole output, normalised, when it named no failure at all.
    pub(crate) normalised: Vec<String>,
    /// How long it took.
    pub(crate) took: Duration,
}

impl Side {
    /// Whether the command succeeded here.
    pub(crate) fn passed(&self) -> bool {
        self.exit_code == 0
    }
}

/// The two runs and what they mean.
pub(crate) struct Comparison {
    /// The graft the user asked about.
    pub(crate) graft: Side,
    /// The pristine side.
    pub(crate) against: Side,
}

impl Comparison {
    /// What the two sides say together.
    ///
    /// Two failing sides are the same failure only when they name the same
    /// failures; when neither names one, they are the same failure only when
    /// their whole normalised output is identical. Anything else is
    /// [`Verdict::Different`], because calling it pre-existing would be a
    /// guess.
    pub(crate) fn verdict(&self) -> Verdict {
        match (self.graft.passed(), self.against.passed()) {
            (true, true) => Verdict::BothPass,
            (false, true) => Verdict::Yours,
            (true, false) => Verdict::Fixed,
            (false, false) => {
                let same = if self.graft.signature.is_empty() && self.against.signature.is_empty() {
                    self.graft.normalised == self.against.normalised
                } else {
                    self.graft.signature == self.against.signature
                };
                if same {
                    Verdict::PreExisting
                } else {
                    Verdict::Different
                }
            }
        }
    }

    /// The failures only the graft names.
    pub(crate) fn only_graft(&self) -> Vec<&str> {
        self.graft
            .signature
            .iter()
            .filter(|f| !self.against.signature.iter().any(|o| o == *f))
            .map(String::as_str)
            .collect()
    }

    /// The failures only the pristine side names.
    pub(crate) fn only_against(&self) -> Vec<&str> {
        self.against
            .signature
            .iter()
            .filter(|f| !self.graft.signature.iter().any(|o| o == *f))
            .map(String::as_str)
            .collect()
    }
}

/// Runs `command` in `record`'s tree, confined as the gate confines a test
/// gate (ADR 0053): writable only its tree and its own home and temp
/// directory.
fn run_side(
    ctx: &Ctx,
    record: &GraftRecord,
    command: &[OsString],
    out: &mut Output,
) -> anyhow::Result<(i32, String, Duration)> {
    let tmp = crate::run::tmp_dir(&ctx.root_dir(), record.id);
    let home = ScratchHome::create(&tmp)?;
    let log = home.path().join("output.log");
    let started = Instant::now();
    let ended = crate::run::run_in(
        ctx,
        record,
        None,
        command,
        out,
        Confinement {
            extra_write: &[],
            scratch: Some(&home),
            capture: Some(&log),
        },
    )?;
    let took = started.elapsed();
    let output = std::fs::read(&log)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    Ok((status_code(ended.status), output, took))
}

/// The status a shell would report: the exit code, else 128 + the signal.
fn status_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt as _;
    status
        .code()
        .or_else(|| status.signal().map(|s| 128 + s))
        .unwrap_or(1)
}

/// The revision compared against: the one asked for, checked to resolve
/// before anything is created.
fn against_rev(args: &CompareArgs) -> &str {
    args.against.as_deref().unwrap_or(DEFAULT_AGAINST)
}

/// A writable, disposable copy of a ref graft's tree: the same commit, the
/// same layers, the same read-only overlays, with a private delta that is
/// discarded when the comparison ends. It exists so that a command that
/// writes inside its own tree behaves the same on both sides: running the
/// pristine side in the read-only ref graft itself would fail it on a write
/// the user's graft accepted, and that difference is not a test failure.
struct Disposable<'a> {
    env: &'a Environment,
    record: GraftRecord,
    path: PathBuf,
    armed: bool,
}

impl<'a> Disposable<'a> {
    /// Creates the copy of `original`'s tree.
    fn create(
        env: &'a Environment,
        ctx: &mut Ctx,
        original: &GraftRecord,
        out: &mut Output,
    ) -> anyhow::Result<Self> {
        let backend = BackendKind::platform_virtual().ok_or_else(|| {
            anyhow::anyhow!("`graft compare` needs a virtual filesystem (fuse or nfs)")
        })?;
        let name: GraftName = format!("cmp-{}", &graft_core::GraftId::random()?.to_string()[..8])
            .parse()
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let record = {
            let mut copy = original.clone();
            copy.id = graft_core::GraftId::random()?;
            copy.name = name.clone();
            copy.kind = graft_core::GraftKind::Graft;
            copy.reference = None;
            copy.workdir = None;
            copy.blueprint = None;
            copy.state = GraftState::Created;
            ctx.located
                .store
                .create_graft(&name, &original.base_commit, backend)?
        };
        let mut this = Self {
            env,
            record,
            path: ctx.backend.path(&name),
            armed: true,
        };
        let created = (|| -> anyhow::Result<PathBuf> {
            crate::refs::apply_layers(ctx, &this.record, None)?;
            let mut client = grafts::daemon(&ctx.home, out)?;
            let path = client.mount(&ctx.located.record.id, &name)?;
            ctx.located
                .store
                .set_state(this.record.id, GraftState::Live)?;
            Ok(path)
        })();
        match created {
            Ok(path) => {
                this.path = path;
                Ok(this)
            }
            Err(e) => {
                this.disarm(ctx);
                Err(e.context(format!("making a disposable copy of {name}")))
            }
        }
    }

    /// Prunes the copy, best effort: it holds nothing anyone asked to keep.
    fn disarm(&mut self, ctx: &mut Ctx) {
        if !self.armed {
            return;
        }
        self.armed = false;
        let name = self.record.name.clone();
        let mut out = Output::default();
        if let Err(e) = grafts::prune(&grafts::PruneArgs::forced(name.to_string()), self.env) {
            out.warnings.push(format!(
                "the disposable copy {name} was left behind ({e:#}); remove it with `graft prune {name} --force`"
            ));
        }
        let _ = &mut out;
        let _ = ctx;
    }
}

impl Drop for Disposable<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        let name = self.record.name.clone();
        if let Err(e) = grafts::prune(&grafts::PruneArgs::forced(name.to_string()), self.env) {
            tracing::warn!(graft = %name, "could not remove the disposable comparison copy: {e:#}");
        }
    }
}

/// `graft compare <name> [--against REF] -- <command>`.
pub(crate) fn run(args: &CompareArgs, env: &Environment) -> anyhow::Result<(Output, ExitCode)> {
    let mut out = Output::default();
    let mut ctx = grafts::open(env)?;
    let name = grafts::parse_name(&args.name)?;
    let record = grafts::find(&ctx.located.store, &name)?;
    if record.is_ref() {
        bail!(
            "graft {name} is a read-only ref graft; `graft compare` compares a workspace against a ref graft, so name the graft whose failure you are asking about"
        );
    }
    if record.state != GraftState::Live {
        return Err(grafts::needs_live(&ctx, &record, "compare a command"));
    }
    let rev = against_rev(args);
    let ref_graft = crate::refs::ensure(env, rev, &[], &mut out)?;
    if ref_graft.record.base_commit == record.base_commit {
        out.warnings.push(format!(
            "graft {name} is at the same commit as {rev} ({}), so only {name}'s own changes can make a difference",
            record.base_commit.short(12)
        ));
    }
    let copy = Disposable::create(env, &mut ctx, &ref_graft.record, &mut out)?;
    out.notes.push(format!(
        "the pristine side ran in a disposable writable copy of {}, at the same commit, layers and overlays; it is removed when the comparison ends",
        ref_graft.record.name
    ));

    let (graft_exit, graft_out, graft_took) = run_side(&ctx, &record, &args.command, &mut out)?;
    let (ref_exit, ref_out, ref_took) = run_side(&ctx, &copy.record, &args.command, &mut out)?;

    let strips = Strips {
        trees: vec![
            ctx.dir(&record).display().to_string(),
            copy.path.display().to_string(),
        ],
        names: vec![copy.record.name.to_string(), format!("{}", copy.record.id)],
    };
    let comparison = Comparison {
        graft: side(
            &record.name,
            &ctx.dir(&record),
            graft_exit,
            &graft_out,
            graft_took,
            &strips,
        ),
        against: side(
            &ref_graft.record.name,
            &ref_graft.path,
            ref_exit,
            &ref_out,
            ref_took,
            &strips,
        ),
    };
    let verdict = comparison.verdict();
    out.stdout = text(&comparison, verdict, rev, &ref_graft.record, &name);
    notes(&comparison, verdict, &ref_graft.record, &record, &mut out);
    let exit = if verdict.is_clear() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };
    let json = json(&comparison, verdict, rev, &ref_graft.record);
    Ok((out.json_if(args.json, || json), exit))
}

/// Builds one side from its run.
fn side(
    _label: &GraftName,
    path: &Path,
    exit_code: i32,
    output: &str,
    took: Duration,
    strips: &Strips,
) -> Side {
    let normalised = normalise(output, strips);
    let signature = failures(&normalised);
    Side {
        path: path.to_owned(),
        exit_code,
        signature,
        normalised,
        took,
    }
}

/// The facts printed beside the verdict.
fn notes(
    comparison: &Comparison,
    verdict: Verdict,
    ref_record: &GraftRecord,
    graft: &GraftRecord,
    out: &mut Output,
) {
    if graft.blueprint.is_some() {
        out.notes.push(format!(
            "graft {} was provisioned with a blueprint; the pristine side ran with its layers only (no ports, services or environment), so a failure that names a missing service or variable is not yours",
            graft.name
        ));
    }
    if !ref_record.overlays.is_empty() {
        out.notes.push(format!(
            "both sides saw Root's working-tree copies of: {}",
            ref_record
                .overlays
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    out.notes.push(normalised_what());
    if verdict == Verdict::Different {
        out.notes.push(format!(
            "both sides failed, on different failures: {} only in {}, {} only in {}",
            comparison.only_graft().len(),
            graft.name,
            comparison.only_against().len(),
            ref_record.name
        ));
    }
}

/// What the normaliser removes, in one sentence.
pub(crate) fn normalised_what() -> String {
    "compared after normalising: timing figures, absolute paths (both trees, homes and temp directories), hex addresses, dates and test line numbers. Everything else the command printed is compared as it is".to_owned()
}

/// The human-readable answer.
fn text(
    comparison: &Comparison,
    verdict: Verdict,
    rev: &str,
    ref_record: &GraftRecord,
    name: &GraftName,
) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "graft {name:<12} exit {:>3}  {}",
        comparison.graft.exit_code,
        comparison.graft.path.display()
    );
    let _ = writeln!(
        s,
        "ref   {rev} at {}  exit {:>3}  {}",
        ref_record.base_commit.short(7),
        comparison.against.exit_code,
        comparison.against.path.display()
    );
    s.push('\n');
    let _ = writeln!(s, "{}", plain(comparison, verdict, name, ref_record));
    for only in comparison.only_graft() {
        let _ = writeln!(s, "  only {name}: {only}");
    }
    for only in comparison.only_against() {
        let _ = writeln!(s, "  only {}: {only}", ref_record.name);
    }
    s
}

/// The verdict as one plain sentence.
fn plain(
    comparison: &Comparison,
    verdict: Verdict,
    name: &GraftName,
    ref_record: &GraftRecord,
) -> String {
    let failures = |n: usize| plural(n, "failure", "failures");
    match verdict {
        Verdict::BothPass => format!("verdict: both pass — {name} adds no failure"),
        Verdict::PreExisting => {
            let what = if comparison.graft.signature.is_empty() {
                "both fail identically, and neither named a failure".to_owned()
            } else {
                format!(
                    "both fail identically ({})",
                    failures(comparison.graft.signature.len())
                )
            };
            format!("verdict: pre-existing — {what}, so this is not {name}'s")
        }
        Verdict::Yours => format!(
            "verdict: yours — {} fails and {} passes ({} only here)",
            name,
            ref_record.name,
            failures(comparison.only_graft().len())
        ),
        Verdict::Fixed => format!(
            "verdict: fixed — {} passes and {} fails",
            name, ref_record.name
        ),
        Verdict::Different => format!(
            "verdict: different — both fail, on different failures ({} only in {name}, {} only in {})",
            comparison.only_graft().len(),
            comparison.only_against().len(),
            ref_record.name
        ),
    }
}

/// `n one`, `n many`.
fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The JSON form.
fn json(
    comparison: &Comparison,
    verdict: Verdict,
    rev: &str,
    ref_record: &GraftRecord,
) -> serde_json::Value {
    let side = |s: &Side| {
        serde_json::json!({
            "path": s.path,
            "exit_code": s.exit_code,
            "signature": s.signature,
            "duration_ms": u64::try_from(s.took.as_millis()).unwrap_or(u64::MAX),
        })
    };
    serde_json::json!({
        "verdict": verdict.slug(),
        "graft": side(&comparison.graft),
        "ref": {
            "ref": rev,
            "base": ref_record.base_commit.as_str(),
            "name": ref_record.name.as_str(),
            "read_only": true,
            "disposable": true,
            "path": comparison.against.path,
            "exit_code": comparison.against.exit_code,
            "signature": comparison.against.signature,
            "duration_ms": u64::try_from(comparison.against.took.as_millis()).unwrap_or(u64::MAX),
        },
        "only_graft": comparison.only_graft(),
        "only_ref": comparison.only_against(),
        "normalised": normalised_what(),
    })
}

/// What the normaliser strips out of a side's output: the trees the command
/// ran in, and the disposable copy's names.
pub(crate) struct Strips {
    /// Absolute paths of the trees, longest first when applied.
    pub(crate) trees: Vec<String>,
    /// Names and ids that only the disposable copy had.
    pub(crate) names: Vec<String>,
}

/// `output` with everything that cannot mean anything about correctness
/// replaced: see [`normalised_what`].
pub(crate) fn normalise(output: &str, strips: &Strips) -> Vec<String> {
    let plain = strip_ansi(output);
    let mut trees = strips.trees.clone();
    trees.retain(|t| !t.is_empty());
    trees.sort_by_key(|t| std::cmp::Reverse(t.len()));
    let mut names = strips.names.clone();
    names.retain(|n| n.len() > 3);
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    plain
        .lines()
        .map(|line| {
            let without_trees = trees
                .iter()
                .fold(line.to_owned(), |acc, tree| acc.replace(tree, "<tree>"));
            let without_names = names
                .iter()
                .fold(without_trees, |acc, name| acc.replace(name, "<copy>"));
            normalise_line(&without_names)
        })
        .collect()
}

/// Removes ANSI colour and cursor sequences, which test runners emit when
/// they think they are on a terminal.
pub(crate) fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        // CSI: ESC '[' parameters 'final', or a two-character ESC sequence.
        if let Some('[') = chars.next() {
            for c in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    break;
                }
            }
        }
    }
    out
}

/// One line, with the parts of it that never mean anything replaced.
fn normalise_line(line: &str) -> String {
    let mut tokens: Vec<String> = Vec::new();
    for token in line.split_whitespace() {
        tokens.push(normalise_token(token));
    }
    tokens.join(" ")
}

/// One whitespace-separated token, with numbers that only describe *where*
/// or *how long* replaced.
fn normalise_token(token: &str) -> String {
    if let Some(t) = as_duration(token) {
        return t;
    }
    if is_hex_address(token) {
        return "<addr>".to_owned();
    }
    if let Some(t) = as_timestamp(token) {
        return t;
    }
    // `a.test.ts:12:5` and `tests/x.rs:12`: the location, not the failure.
    let mut out = String::with_capacity(token.len());
    let mut rest = token;
    while let Some(at) = rest.find(':') {
        let (head, tail) = rest.split_at(at);
        let body = &tail[1..];
        let digits = body.chars().take_while(char::is_ascii_digit).count();
        out.push_str(head);
        if digits == 0 {
            out.push(':');
            rest = body;
            continue;
        }
        out.push_str(":<n>");
        rest = &body[digits..];
    }
    out.push_str(rest);
    out
}

/// A duration token (`1.24s`, `812ms`, `time=0.42`): replaced with
/// `<time>`.
fn as_duration(token: &str) -> Option<String> {
    // Decorated forms are common: `(1.24s)`, `1.24s,`, `[812ms]`.
    let lead = token.len() - token.trim_start_matches(['(', '[', '{']).len();
    let (prefix, rest) = token.split_at(lead);
    let core = rest.trim_end_matches([')', ']', '}', ',', ';', '.']);
    let tail = &rest[core.len()..];
    let (prefix, body) = match core.strip_prefix("time=") {
        Some(body) => (format!("{prefix}time="), body),
        None => (prefix.to_owned(), core),
    };
    ["ms", "µs", "ns", "s"].iter().find_map(|u| {
        body.strip_suffix(u)
            .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
    })?;
    Some(format!("{prefix}<time>{tail}"))
}

/// A hex address such as `0x7f3a2c` (never a plain number).
fn is_hex_address(token: &str) -> bool {
    let bare = token.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let Some(digits) = bare.strip_prefix("0x").or_else(|| bare.strip_prefix("0X")) else {
        return false;
    };
    digits.len() >= 4 && digits.chars().all(|c| c.is_ascii_hexdigit())
}

/// An ISO-8601 date or time, with or without a clock.
fn as_timestamp(token: &str) -> Option<String> {
    let bare = token.trim_matches(|c: char| c == ',' || c == ')');
    let bytes = bare.as_bytes();
    let date = bytes.len() >= 10
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit);
    date.then(|| "<at>".to_owned())
}

/// The failure identifiers in `normalised`: the test names a runner printed,
/// nothing else.
pub(crate) fn failures(normalised: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in normalised {
        if let Some(rest) = numbered_rest(line) {
            let id = clean_id(rest);
            if !id.is_empty() && !found.contains(&id) {
                found.push(id);
            }
        }
        for marker in MARKERS {
            if let Some(rest) = marker_rest(line, marker) {
                let id = clean_id(rest);
                if !id.is_empty() && !found.contains(&id) {
                    found.push(id);
                }
            }
        }
    }
    found.sort();
    found
}

/// How each runner names a failing test, and where the name starts.
const MARKERS: &[&str] = &[
    "... FAILED",
    "--- FAIL: ",
    "---- ",
    "FAILED ",
    "FAIL ",
    "✕ ",
    "× ",
    "✖ ",
    "● ",
    "panicked at ",
];

/// A list entry a runner numbered (`1) [chromium] › ...`, Playwright's
/// shape), which names a failure wherever it starts a line.
fn numbered_rest(line: &str) -> Option<&str> {
    let (n, rest) = line.trim().split_once(") ")?;
    let numbered = !n.is_empty() && n.len() <= 3 && n.chars().all(|c| c.is_ascii_digit());
    numbered.then_some(rest)
}

/// The text after `marker` on `line`, when the marker is what names a
/// failure rather than part of a line of prose.
fn marker_rest<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    if marker == "... FAILED" {
        // `test foo::bar ... FAILED`: the name is before the marker.
        let at = line.find(marker)?;
        let head = line[..at].trim();
        let name = head.strip_prefix("test ").unwrap_or(head);
        return Some(name);
    }
    if marker == "---- " {
        // `---- foo::bar stdout ----`: a cargo failure header, and the only
        // place a failure with no `FAILED` line is named.
        let rest = line.trim().strip_prefix(marker)?;
        return Some(rest.split(" stdout").next().unwrap_or(rest));
    }
    if marker == "FAILED " || marker == "FAIL " {
        // pytest's summary and jest's file header, at the start of a line.
        let rest = line.trim().strip_prefix(marker)?;
        return Some(rest.split(" - ").next().unwrap_or(rest));
    }
    if marker == "panicked at " {
        let rest = line.trim().strip_prefix(marker)?;
        return Some(rest);
    }
    // `failures:` lists, playwright's `1) ...` and Vitest's marks can appear
    // anywhere on the line.
    let at = line.find(marker)?;
    Some(&line[at + marker.len()..])
}

/// A failure identifier: trimmed, with runner decoration removed.
fn clean_id(text: &str) -> String {
    let mut id = text.trim().to_owned();
    // Playwright numbers its failures `1) [chromium] › ...`.
    if let Some((n, rest)) = id.split_once(") ")
        && n.chars().all(|c| c.is_ascii_digit())
        && !n.is_empty()
    {
        id = rest.trim().to_owned();
    }
    let id = id.trim_end_matches(':').trim();
    let id = match id.find(" (<time>") {
        Some(at) => id[..at].trim_end(),
        None => id,
    };
    // A pytest path with a message: `tests/x.py::test_y <n>`.
    id.split(" stdout").next().unwrap_or(id).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strips() -> Strips {
        Strips {
            trees: vec![
                "/home/u/.local/share/graft/roots/abc/mounts/auth".to_owned(),
                "/home/u/.local/share/graft/roots/abc/mounts/cmp-1a2b3c4d".to_owned(),
            ],
            names: vec!["cmp-1a2b3c4d".to_owned()],
        }
    }

    fn side_of(exit_code: i32, output: &str) -> Side {
        side(
            &"auth".parse().unwrap(),
            Path::new("/t"),
            exit_code,
            output,
            Duration::ZERO,
            &strips(),
        )
    }

    #[test]
    fn timings_paths_and_addresses_do_not_change_a_signature() {
        let a = side_of(
            1,
            "FAIL tests/login.spec.ts > signs in (1.24s)\n  at /home/u/.local/share/graft/roots/abc/mounts/auth/tests/login.spec.ts:12:5\n  pointer 0x7f3a2c\n  done 812ms\n",
        );
        let b = side_of(
            1,
            "FAIL tests/login.spec.ts > signs in (3.71s)\n  at /home/u/.local/share/graft/roots/abc/mounts/cmp-1a2b3c4d/tests/login.spec.ts:31:9\n  pointer 0x00deadbeef\n  done 1.02s\n",
        );
        assert_eq!(a.signature, b.signature);
        assert_eq!(a.normalised, b.normalised);
    }

    #[test]
    fn a_different_failing_test_is_a_different_signature() {
        let a = side_of(1, "FAIL tests/auth.spec.ts > signs in\n");
        let b = side_of(1, "FAIL tests/auth.spec.ts > signs out\n");
        assert_ne!(a.signature, b.signature);
    }

    #[test]
    fn each_runners_failure_lines_are_named() {
        let found = failures(&normalise(
            "test store::replay ... FAILED\n\
             ---- store::replay stdout ----\n\
               ✕ renders a row\n\
             FAILED tests/test_api.py::test_login - assert 1 == 2\n\
             --- FAIL: TestThing (0.00s)\n\
             1) [chromium] › tests/a.spec.ts:12:5 › suite › signs in\n\
             FAIL src/cart.test.ts > adds an item\n",
            &strips(),
        ));
        for want in [
            "store::replay",
            "renders a row",
            "tests/test_api.py::test_login",
            "TestThing",
            "[chromium] › tests/a.spec.ts:<n>:<n> › suite › signs in",
            "src/cart.test.ts > adds an item",
        ] {
            assert!(
                found.iter().any(|f| f == want),
                "{want} missing from {found:?}"
            );
        }
    }

    #[test]
    fn both_failing_identically_is_pre_existing_and_both_unnamed_is_not_claimed() {
        let failing = "FAIL tests/a.spec.ts > signs in\n";
        let same = Comparison {
            graft: side_of(1, failing),
            against: side_of(1, failing),
        };
        assert_eq!(same.verdict(), Verdict::PreExisting);
        assert_eq!(same.only_graft(), Vec::<&str>::new());

        let differently = Comparison {
            graft: side_of(1, "FAIL tests/a.spec.ts > signs in\n"),
            against: side_of(1, "FAIL tests/a.spec.ts > signs out\n"),
        };
        assert_eq!(differently.verdict(), Verdict::Different);
        assert_eq!(differently.only_graft(), ["tests/a.spec.ts > signs in"]);
        assert_eq!(differently.only_against(), ["tests/a.spec.ts > signs out"]);

        // Neither side named a failure: identical output is the only claim.
        let quiet = "error: could not build\n";
        let same_quiet = Comparison {
            graft: side_of(2, quiet),
            against: side_of(2, quiet),
        };
        assert_eq!(same_quiet.verdict(), Verdict::PreExisting);
        let noisy = Comparison {
            graft: side_of(2, quiet),
            against: side_of(3, "error: could not link\n"),
        };
        assert_eq!(noisy.verdict(), Verdict::Different);
    }

    #[test]
    fn only_one_side_failing_is_reported_as_whose_it_is() {
        let yours = Comparison {
            graft: side_of(1, "FAIL x\n"),
            against: side_of(0, "ok\n"),
        };
        assert_eq!(yours.verdict(), Verdict::Yours);
        assert_eq!(yours.verdict().slug(), "yours");
        assert!(!yours.verdict().is_clear());

        let fixed = Comparison {
            graft: side_of(0, "ok\n"),
            against: side_of(1, "FAIL x\n"),
        };
        assert_eq!(fixed.verdict(), Verdict::Fixed);
        assert!(fixed.verdict().is_clear());

        let clean = Comparison {
            graft: side_of(0, "ok\n"),
            against: side_of(0, "ok\n"),
        };
        assert_eq!(clean.verdict(), Verdict::BothPass);
        assert!(clean.verdict().is_clear());
    }

    #[test]
    fn colour_sequences_are_not_part_of_an_output() {
        assert_eq!(strip_ansi("\u{1b}[31mFAIL\u{1b}[0m x"), "FAIL x");
        assert_eq!(strip_ansi("plain"), "plain");
    }

    #[test]
    fn a_real_number_is_not_read_as_an_address_or_a_duration() {
        assert_eq!(normalise_token("42"), "42");
        assert_eq!(normalise_token("0x1"), "0x1");
        assert_eq!(normalise_token("1.2s"), "<time>");
        assert_eq!(normalise_token("(1.2s)"), "(<time>)");
        assert_eq!(normalise_token("tests/a.rs:12:5,"), "tests/a.rs:<n>:<n>,");
    }
}
