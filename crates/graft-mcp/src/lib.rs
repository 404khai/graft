//! MCP server for Graft (ADR 0019).
//!
//! `graft mcp` serves the [`tools()`] over stdio with the official Rust MCP
//! SDK. Each call runs the `graft` binary itself with arguments built from
//! the validated parameters ([`tools::invocation`]), so the tools behave
//! exactly as the CLI does, safety checks included. Destructive calls need
//! `confirm: true`. Radar's overlaps are also resources, `graft://radar`
//! and `graft://radar/<graft>`: a client that subscribes is sent
//! `notifications/resources/updated` whenever they change.

#![forbid(unsafe_code)]

pub mod tools;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    InitializeResult, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult,
    Resource, ResourceContents, ResourceTemplate, ResourceUpdatedNotificationParam,
    ServerCapabilities, ServerConfig, SubscribeRequestParams, UnsubscribeRequestParams,
};
use rmcp::service::{Peer, RequestContext};
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt as _};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::Command;
use tokio::sync::Mutex;

pub use tools::{Invocation, invocation, tools};

/// Set for every `graft` command the server runs: hints then name MCP
/// tools, and failures end with a JSON error line (ADR 0025).
pub const AGENT_ENV: &str = "GRAFT_MCP";

/// The Radar resource for all grafts.
pub const RADAR_URI: &str = "graft://radar";

/// What a Radar resource covers.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Scope {
    /// Every overlap.
    All,
    /// Overlaps involving one graft.
    Graft(String),
}

impl Scope {
    fn graft(&self) -> Option<String> {
        match self {
            Self::All => None,
            Self::Graft(g) => Some(g.clone()),
        }
    }
}

/// The scope of a Radar resource URI, or `None` if it is not one.
fn radar_filter(uri: &str) -> Option<Scope> {
    if uri == RADAR_URI {
        return Some(Scope::All);
    }
    uri.strip_prefix("graft://radar/")
        .filter(|g| !g.is_empty() && !g.starts_with('-') && !g.contains('/'))
        .map(|g| Scope::Graft(g.to_owned()))
}

/// The MCP server: runs `graft` for each tool call.
pub struct GraftServer {
    bin: PathBuf,
    cwd: PathBuf,
    watcher: Mutex<Option<tokio::task::JoinHandle<()>>>,
    subscriptions: Arc<Mutex<BTreeSet<String>>>,
    /// Numbers tool calls, for task files and request IDs.
    next_call: AtomicU64,
}

impl std::fmt::Debug for GraftServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GraftServer")
            .field("bin", &self.bin)
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

/// What running one command produced.
struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
    /// The `$GRAFT_REQUEST_ID` the command ran with (ADR 0031).
    request_id: String,
}

impl GraftServer {
    /// A server running the `graft` binary at `bin` in `cwd` (inside a
    /// registered Root).
    #[must_use]
    pub fn new(bin: PathBuf, cwd: PathBuf) -> Self {
        Self {
            bin,
            cwd,
            watcher: Mutex::new(None),
            subscriptions: Arc::new(Mutex::new(BTreeSet::new())),
            next_call: AtomicU64::new(1),
        }
    }

    async fn run(&self, inv: &Invocation) -> Result<Ran, String> {
        let task_file = match &inv.task_text {
            Some(text) => {
                let n = self.next_call.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir()
                    .join(format!("graft-mcp-task-{}-{n}.md", std::process::id()));
                std::fs::write(&path, text).map_err(|e| format!("writing the task: {e}"))?;
                Some(path)
            }
            None => None,
        };
        let args: Vec<String> = inv
            .args
            .iter()
            .map(|a| match (&task_file, a.as_str()) {
                (Some(p), "{task}") => p.display().to_string(),
                _ => a.clone(),
            })
            .collect();
        let request_id = format!(
            "mcp-{}-{}",
            std::process::id(),
            self.next_call.fetch_add(1, Ordering::Relaxed)
        );
        let started = std::time::Instant::now();
        let child = Command::new(&self.bin)
            .args(&args)
            .env(AGENT_ENV, "1")
            .env(graft_core::REQUEST_ID_ENV, &request_id)
            .current_dir(&self.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("starting {}: {e}", self.bin.display()));
        let result = match child {
            Ok(child) => match tokio::time::timeout(inv.timeout, child.wait_with_output()).await {
                Ok(Ok(out)) => Ok(Ran {
                    ok: out.status.success(),
                    stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                    request_id: request_id.clone(),
                }),
                Ok(Err(e)) => Err(format!("running graft: {e}")),
                Err(_) => Err(format!(
                    "graft {} timed out after {}s",
                    args[0],
                    inv.timeout.as_secs()
                )),
            },
            Err(e) => Err(e),
        };
        if let Some(p) = task_file {
            let _ = std::fs::remove_file(p);
        }
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let ok = matches!(&result, Ok(r) if r.ok);
        tracing::info!(command = %args[0], request = %request_id, ok, ms, "tool call");
        result
    }

    /// Starts watching Radar for subscribers (once per session).
    async fn watch(&self, peer: Peer<RoleServer>) {
        let mut slot = self.watcher.lock().await;
        if slot.as_ref().is_some_and(|h| !h.is_finished()) {
            return;
        }
        let (bin, cwd) = (self.bin.clone(), self.cwd.clone());
        let subs = Arc::clone(&self.subscriptions);
        *slot = Some(tokio::spawn(async move {
            if let Err(e) = forward_radar(&bin, &cwd, &peer, &subs).await {
                tracing::warn!(error = %e, "radar watch stopped");
            }
        }));
    }
}

/// Runs `graft radar --watch --json` and, for each overlap that appears or
/// goes, tells the client that every subscribed Radar resource it concerns
/// has changed.
async fn forward_radar(
    bin: &Path,
    cwd: &Path,
    peer: &Peer<RoleServer>,
    subs: &Mutex<BTreeSet<String>>,
) -> Result<(), String> {
    let mut child = Command::new(bin)
        .args(["radar", "--watch", "--json"])
        .env(AGENT_ENV, "1")
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let mut lines = BufReader::new(stdout).lines();
    while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let grafts: Vec<String> = event["overlap"]["grafts"]
            .as_array()
            .map(|gs| {
                gs.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let targets: Vec<String> = subs
            .lock()
            .await
            .iter()
            .filter(|uri| match radar_filter(uri) {
                Some(Scope::All) => true,
                Some(Scope::Graft(g)) => grafts.contains(&g),
                None => false,
            })
            .cloned()
            .collect();
        for uri in targets {
            if peer
                .notify_resource_updated(ResourceUpdatedNotificationParam::new(uri))
                .await
                .is_err()
            {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// Keeps only the overlaps involving `graft` in `graft radar --json` output.
fn filter_radar(stdout: &str, graft: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(stdout) else {
        return stdout.to_owned();
    };
    if let Some(list) = v["overlaps"].as_array_mut() {
        list.retain(|o| {
            o["grafts"]
                .as_array()
                .is_some_and(|gs| gs.iter().any(|x| x.as_str() == Some(graft)))
        });
    }
    v.to_string() + "\n"
}

fn text_result(text: String, error: bool) -> CallToolResponse {
    let content = vec![ContentBlock::text(text)];
    CallToolResponse::Complete(if error {
        CallToolResult::error(content)
    } else {
        CallToolResult::success(content)
    })
}

/// The error a failed call returns, as JSON text:
/// `{"code", "message", "hint", "output"}`. `graft` reports `code`,
/// `message` and `hint` in its last stderr line; anything else it printed
/// is `output`. A command that ends without that line (a `graft_run`
/// command, or a queue entry that failed its gate) is `failed`.
fn error_result(stdout: &str, stderr: &str, request_id: &str) -> CallToolResponse {
    text_result(error_value(stdout, stderr, request_id).to_string(), true)
}

/// [`error_result`]'s JSON, for a tool that makes the report more precise
/// before returning it (`graft_land`).
fn error_value(stdout: &str, stderr: &str, request_id: &str) -> Value {
    let mut reported: Option<Value> = None;
    let mut rest: Vec<&str> = Vec::new();
    for line in stderr.lines() {
        match serde_json::from_str::<Value>(line) {
            Ok(v) if v.get("error").is_some_and(Value::is_object) => {
                reported = Some(v["error"].clone());
            }
            _ => rest.push(line),
        }
    }
    let mut output = stdout.to_owned();
    // The human copy of the reported error, printed just before the JSON
    // line (and possibly several lines long), is already its message.
    if reported.is_some()
        && let Some(start) = rest
            .iter()
            .rposition(|l| l.starts_with("graft: ") && !l.starts_with("graft: warning:"))
    {
        rest.truncate(start);
    }
    if !rest.is_empty() {
        output.push_str(&rest.join("\n"));
    }
    let mut err = reported.unwrap_or_else(
        || serde_json::json!({"code": "failed", "message": "the command failed", "hint": null}),
    );
    err["output"] = Value::String(output.trim_end().to_owned());
    // Ties the failure to graftd's log, for a bug report (ADR 0031).
    err["request_id"] = Value::String(request_id.to_owned());
    err
}

/// A successful call's text: its stdout, plus what it printed on stderr
/// (warnings, a layer build's notice). A JSON object keeps them as a
/// `warnings` list, so it stays valid JSON; other output gets them
/// appended.
fn with_warnings(stdout: String, stderr: &str) -> String {
    if stderr.trim().is_empty() {
        return stdout;
    }
    match serde_json::from_str::<Value>(&stdout) {
        Ok(Value::Object(mut map)) => {
            let lines: Vec<Value> = stderr
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| Value::String(l.strip_prefix("graft: warning: ").unwrap_or(l).to_owned()))
                .collect();
            map.insert("warnings".to_owned(), Value::Array(lines));
            Value::Object(map).to_string() + "\n"
        }
        _ => format!("{stdout}{stderr}"),
    }
}

/// The error for a command that could not run to the end: `timed_out`
/// when the server killed it at its limit, else `failed`.
fn failure(why: &str) -> CallToolResponse {
    let code = if why.contains(" timed out after ") {
        "timed_out"
    } else {
        "failed"
    };
    text_result(
        serde_json::json!({"code": code, "message": why, "hint": null, "output": ""}).to_string(),
        true,
    )
}

/// `graft_run`'s result: how the command ended (from the `{"run": ...}`
/// line `graft run` writes under `GRAFT_MCP`) with its stdout and stderr
/// kept apart. A failure of `graft` itself (no such graft, ...) is its
/// coded error instead.
fn run_result(ran: &Ran) -> CallToolResponse {
    let mut ended: Option<Value> = None;
    let mut stderr: Vec<&str> = Vec::new();
    for line in ran.stderr.lines() {
        match serde_json::from_str::<Value>(line) {
            Ok(v) if v.get("run").is_some_and(Value::is_object) => ended = Some(v["run"].clone()),
            _ => stderr.push(line),
        }
    }
    let Some(ended) = ended else {
        return error_result(&ran.stdout, &ran.stderr, &ran.request_id);
    };
    let mut result = ended;
    result["stdout"] = Value::String(ran.stdout.clone());
    result["stderr"] = Value::String(stderr.join("\n"));
    result["timed_out"] = Value::Bool(false);
    let exit = result["exit_code"].as_i64();
    if exit == Some(0) {
        return text_result(result.to_string(), false);
    }
    let how = match (exit, result["signal"].as_i64()) {
        (Some(c), _) => format!("exited with {c}"),
        (None, Some(sig)) => format!("was killed by signal {sig}"),
        (None, None) => "failed".to_owned(),
    };
    result["code"] = Value::String("command_failed".to_owned());
    result["message"] = Value::String(format!("the command {how}"));
    // Set when the sandbox refused writes, or for SwiftPM on macOS.
    result["hint"] = result["sandbox"]["hint"].clone();
    result["request_id"] = Value::String(ran.request_id.clone());
    text_result(result.to_string(), true)
}

/// `graft_compare`'s result: the verdict is the answer, and `graft compare`
/// exits non-zero for `yours` and `different`, so the JSON it printed is a
/// success. The evidence is that JSON (each side's exit code and normalised
/// failure signature), never the command's whole output.
fn compare_result(ran: &Ran) -> CallToolResponse {
    let compared =
        serde_json::from_str::<Value>(&ran.stdout).is_ok_and(|v| v.get("verdict").is_some());
    if compared {
        return text_result(with_warnings(ran.stdout.clone(), &ran.stderr), false);
    }
    error_result(&ran.stdout, &ran.stderr, &ran.request_id)
}

/// `graft_land`'s result. Its JSON names what became of each step; on
/// failure the call's code is the failing request's (`root_not_clean`,
/// `conflict`, ...) rather than the coarse `landing_failed`, as
/// `graft_integrate` reports it, and the hint names the argument that gets
/// past the refusal.
fn land_result(ran: &Ran) -> CallToolResponse {
    let landed: Option<Value> = serde_json::from_str(&ran.stdout)
        .ok()
        .filter(|v: &Value| v.get("steps").is_some());
    if ran.ok {
        return text_result(with_warnings(ran.stdout.clone(), &ran.stderr), false);
    }
    let mut err = error_value(&ran.stdout, &ran.stderr, &ran.request_id);
    let Some(landed) = landed else {
        // Refused before any step ran (no upstream, Root on another
        // branch): the CLI's code is the answer, and its hint is ours to
        // restate.
        if let Some(code) = err["code"].as_str().map(str::to_owned)
            && let Some(hint) = land_hint(&code)
        {
            err["hint"] = Value::String(hint.to_owned());
        }
        return text_result(err.to_string(), true);
    };
    let mut code = landed["code"]
        .as_str()
        .unwrap_or("landing_failed")
        .to_owned();
    if code == "landing_failed"
        && let Some(failed) = landed["results"].as_array().and_then(|results| {
            results
                .iter()
                .find(|r| r["state"].as_str() != Some("landed"))
                .and_then(|r| r["code"].as_str())
        })
    {
        failed.clone_into(&mut code);
    }
    if let Some(hint) = land_hint(&code) {
        err["hint"] = Value::String(hint.to_owned());
    }
    err["code"] = Value::String(code);
    text_result(err.to_string(), true)
}

/// What gets past a landing refusal, named as the MCP arguments that do it.
fn land_hint(code: &str) -> Option<&'static str> {
    Some(match code {
        "root_not_clean" => {
            "commit or stash Root's changes, or pass allow_dirty: true when none of those files is one being landed"
        }
        "root_dirty_overlap" => {
            "commit or stash the files it names: allow_dirty: true cannot fast-forward a path the landing writes"
        }
        "not_checked_out" | "checkout_would_fall_behind" => {
            "land on the branch Root has checked out, or use graft_integrate with onto"
        }
        "no_upstream" => {
            "give the branch an upstream with `git push -u <remote> <branch>`, or pass no_push: true"
        }
        "conflict" => {
            "call graft_radar with forecast: true to see the files to resolve, fix the graft, then call graft_land again"
        }
        "gate_failed" => {
            "the [integrate] test gate failed in the merged tree: fix the graft, then call graft_land again"
        }
        "push_rejected" => {
            "the remote has commits this branch does not: reconcile with `git pull --rebase` in Root, then call graft_land again; the landing is committed locally and safe"
        }
        "push_failed" => {
            "the landing is committed in Root but did not reach the remote: check the remote, then call graft_land again"
        }
        _ => return None,
    })
}

/// `graft_claim`'s result: a refused claim exits non-zero, and the JSON it
/// printed is the details, with a coded error and a hint that names the
/// next step.
fn claim_result(ran: &Ran) -> CallToolResponse {
    if ran.ok {
        return text_result(with_warnings(ran.stdout.clone(), &ran.stderr), false);
    }
    if let Ok(v) = serde_json::from_str::<Value>(&ran.stdout)
        && v.get("claims").is_some_and(Value::is_array)
    {
        let err = serde_json::json!({
            "code": "claim_refused",
            "message": "one or more claims were refused because another live graft holds them",
            "hint": "call graft_claims to see the holders, then coordinate or claim another path",
            "output": ran.stdout.trim_end(),
            "request_id": ran.request_id,
        });
        return text_result(err.to_string(), true);
    }
    error_result(&ran.stdout, &ran.stderr, &ran.request_id)
}

/// The error for a call refused before anything ran.
fn refused(why: &str) -> CallToolResponse {
    let code = if why.contains("pass confirm: true") {
        "confirm_required"
    } else {
        "invalid_arguments"
    };
    text_result(
        serde_json::json!({"code": code, "message": why, "hint": null, "output": ""}).to_string(),
        true,
    )
}

fn not_found(uri: &str) -> McpError {
    McpError::resource_not_found(format!("no resource {uri}"), None)
}

// The trait's methods are async; some of ours have nothing to await.
#[allow(clippy::unused_async_trait_impl)]
impl ServerHandler for GraftServer {
    fn get_info(&self) -> ServerConfig {
        InitializeResult::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_resources_subscribe()
                .build(),
        )
        .with_server_info(Implementation::new("graft", env!("CARGO_PKG_VERSION")))
        .with_instructions(format!(
            "This server serves the Root at {} (graft {}). \
             Graft gives each agent its own copy-on-write workspace (a graft) of this repository. \
             Create one with graft_new, work in it with graft_run (confined to the graft), check \
             overlaps with other agents with graft_radar or by subscribing to graft://radar/<graft>, \
             ask whose a failure is with graft_compare, and land it with graft_land (or \
             graft_integrate when the branch is not the one Root has checked out). Failed calls \
             return JSON \
             {{code, message, hint, output}}; codes include not_found, invalid_name, \
             invalid_arguments, confirm_required, not_registered, not_a_repository, \
             layer_build_failed, backend_unsupported, work_would_be_lost, graft_in_use, \
             checkout_would_fall_behind, root_not_clean, bad_revision, push_rejected, \
             claim_refused, command_failed, timed_out and failed.",
            self.cwd.display(),
            env!("CARGO_PKG_VERSION"),
        ))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let args = request.arguments.unwrap_or_default();
        let inv = match invocation(&request.name, &args) {
            Ok(i) => i,
            Err(why) => return Ok(refused(&why)),
        };
        // The three whose stdout is a report of its own: a command's exit
        // status, a verdict, and a landing's steps.
        let special = match request.name.as_ref() {
            "graft_run" => Some(run_result as fn(&Ran) -> CallToolResponse),
            "graft_compare" => Some(compare_result as fn(&Ran) -> CallToolResponse),
            "graft_land" => Some(land_result as fn(&Ran) -> CallToolResponse),
            "graft_claim" => Some(claim_result as fn(&Ran) -> CallToolResponse),
            _ => None,
        };
        if let Some(report) = special {
            return Ok(match self.run(&inv).await {
                Ok(ran) => report(&ran),
                Err(why) => failure(&why),
            });
        }
        Ok(match self.run(&inv).await {
            Ok(ran) if ran.ok => {
                let stdout = match &inv.radar_filter {
                    Some(g) => filter_radar(&ran.stdout, g),
                    None => ran.stdout,
                };
                text_result(with_warnings(stdout, &ran.stderr), false)
            }
            Ok(ran) => error_result(&ran.stdout, &ran.stderr, &ran.request_id),
            Err(why) => failure(&why),
        })
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let mut radar = Resource::new(RADAR_URI, "radar")
            .with_title("Overlaps between live grafts")
            .with_description("Radar's report as JSON. Subscribe to be told when it changes.");
        radar.mime_type = Some("application/json".to_owned());
        Ok(ListResourcesResult::with_all_items(vec![radar]))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        let mut t = ResourceTemplate::new("graft://radar/{graft}", "radar-graft");
        t.description = Some(
            "Radar's overlaps involving one graft, as JSON. Subscribe to be told when they change."
                .to_owned(),
        );
        t.mime_type = Some("application/json".to_owned());
        Ok(ListResourceTemplatesResult::with_all_items(vec![t]))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let filter = radar_filter(&request.uri).ok_or_else(|| not_found(&request.uri))?;
        let inv = Invocation {
            args: vec!["radar".to_owned(), "--json".to_owned()],
            task_text: None,
            timeout: std::time::Duration::from_secs(120),
            radar_filter: filter.graft(),
        };
        let ran = self
            .run(&inv)
            .await
            .map_err(|e| McpError::internal_error(e, None))?;
        if !ran.ok {
            return Err(McpError::internal_error(ran.stderr, None));
        }
        let text = match filter.graft() {
            Some(g) => filter_radar(&ran.stdout, &g),
            None => ran.stdout,
        };
        Ok(ReadResourceResponse::Complete(ReadResourceResult::new(
            vec![ResourceContents::text(text, request.uri)],
        )))
    }

    async fn subscribe(
        &self,
        request: SubscribeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<(), McpError> {
        if radar_filter(&request.uri).is_none() {
            return Err(not_found(&request.uri));
        }
        self.subscriptions.lock().await.insert(request.uri);
        self.watch(context.peer.clone()).await;
        Ok(())
    }

    async fn unsubscribe(
        &self,
        request: UnsubscribeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), McpError> {
        self.subscriptions.lock().await.remove(&request.uri);
        Ok(())
    }
}

/// Serves the tools over stdio until the client disconnects.
///
/// # Errors
///
/// If the runtime cannot start or the transport fails.
pub fn serve_stdio(
    bin: PathBuf,
    cwd: PathBuf,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let service = GraftServer::new(bin, cwd)
            .serve(rmcp::transport::stdio())
            .await?;
        service.waiting().await?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radar_uris() {
        assert_eq!(radar_filter("graft://radar"), Some(Scope::All));
        assert_eq!(
            radar_filter("graft://radar/auth"),
            Some(Scope::Graft("auth".to_owned()))
        );
        assert_eq!(radar_filter("graft://radar/"), None);
        assert_eq!(radar_filter("graft://radar/a/b"), None);
        assert_eq!(radar_filter("file:///etc/passwd"), None);
    }

    #[test]
    fn warnings_stay_inside_json_results() {
        let out = with_warnings(
            "{\"name\":\"a\"}\n".to_owned(),
            "graft: warning: copied 3 files instead of reflinking them\n",
        );
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["name"], "a");
        assert_eq!(
            v["warnings"],
            serde_json::json!(["copied 3 files instead of reflinking them"])
        );
        assert_eq!(with_warnings("text\n".to_owned(), "w\n"), "text\nw\n");
        assert_eq!(with_warnings("{}\n".to_owned(), ""), "{}\n");
    }

    #[test]
    fn radar_output_is_filtered_by_graft() {
        let out = r#"{"overlaps":[{"grafts":["a","b"]},{"grafts":["c","d"]}],"notes":[]}"#;
        assert_eq!(
            filter_radar(out, "a"),
            "{\"notes\":[],\"overlaps\":[{\"grafts\":[\"a\",\"b\"]}]}\n"
        );
    }
}
