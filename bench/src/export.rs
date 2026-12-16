//! One machine-readable export per results directory: a JSON document with
//! every measured row, and a dated Markdown report that gathers the three
//! summaries.
//!
//! The CSVs stay the source of truth (they are what `graft-bench summarize`
//! and `gate` read); this is how a result set leaves the harness: one dated
//! file to commit, one JSON to diff or plot.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Context;

use crate::{landing, report, workloads};

/// Writes `<date>-<label>.json` and `<date>-<label>.md` into `dir`.
///
/// Returns both paths.
///
/// # Errors
///
/// If a CSV cannot be read or an output file cannot be written.
pub fn export(dir: &Path, date: &str) -> anyhow::Result<(PathBuf, PathBuf)> {
    let label = dir.file_name().map_or_else(
        || "results".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let results_path = dir.join("results.csv");
    let workloads_path = dir.join("workloads.csv");
    let landing_path = dir.join("landing.csv");
    let results = if results_path.exists() {
        report::read_csv(&results_path)?
    } else {
        Vec::new()
    };
    let inside = if workloads_path.exists() {
        workloads::read_csv(&workloads_path)?
    } else {
        Vec::new()
    };
    let land = if landing_path.exists() {
        landing::read_csv(&landing_path)?
    } else {
        Vec::new()
    };
    if results.is_empty() && inside.is_empty() && land.is_empty() {
        anyhow::bail!(
            "no results.csv, workloads.csv or landing.csv in {}",
            dir.display()
        );
    }
    let header = std::fs::read_to_string(dir.join("header.md")).unwrap_or_default();

    let create: Vec<serde_json::Value> = results.iter().map(create_row).collect();
    let workload_rows: Vec<serde_json::Value> = inside.iter().map(workload_row).collect();
    let landing_rows: Vec<serde_json::Value> = land.iter().map(landing_row).collect();

    let doc = serde_json::json!({
        "label": label,
        "date": date,
        "machine": machine_fields(&header),
        "create": create,
        "workloads": workload_rows,
        "landing": landing_rows,
    });
    let json_path = dir.join(format!("{date}-{label}.json"));
    std::fs::write(&json_path, serde_json::to_string_pretty(&doc)?)
        .with_context(|| format!("writing {}", json_path.display()))?;

    let mut md = String::new();
    let _ = writeln!(md, "# Graft vs git worktrees: {label}, {date}\n");
    let _ = writeln!(
        md,
        "Machine-readable data: [`{date}-{label}.json`]({date}-{label}.json). Raw rows: \
         `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` \
         (landing path). Method: [`bench/README.md`](../../README.md).\n"
    );
    for (text, title) in [
        (
            std::fs::read_to_string(dir.join("summary.md")).unwrap_or_default(),
            "Create matrix: time, disk, inodes and peak RSS",
        ),
        (
            std::fs::read_to_string(dir.join("workloads.md")).unwrap_or_default(),
            "Workloads inside a workspace",
        ),
        (
            std::fs::read_to_string(dir.join("landing.md")).unwrap_or_default(),
            "Landing path",
        ),
    ] {
        if text.trim().is_empty() {
            continue;
        }
        md.push_str("\n---\n\n");
        let body = text
            .lines()
            .map(|l| {
                if l.starts_with("# ") {
                    format!("### {l}")
                } else {
                    l.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let _ = write!(md, "## {title}\n\n{body}\n");
    }
    let md_path = dir.join(format!("{date}-{label}.md"));
    std::fs::write(&md_path, md).with_context(|| format!("writing {}", md_path.display()))?;
    Ok((json_path, md_path))
}

fn create_row(r: &report::Row) -> serde_json::Value {
    match &r.outcome {
        Ok(m) => serde_json::json!({
            "run": r.run,
            "fixture": r.fixture,
            "tracked_files": r.files,
            "method": r.method,
            "agents": r.agents,
            "create_median_s": m.create_median_s,
            "create_p95_s": m.create_p95_s,
            "create_total_s": m.create_total_s,
            "ready_first_s": m.ready_first_s,
            "ready_median_s": m.ready_median_s,
            "disk_added_bytes": m.disk_added_bytes,
            "inodes_added": m.inodes_added,
            "entries_added": m.entries_added,
            "rss_create_bytes": m.rss_create_bytes,
            "rss_prune_bytes": m.rss_prune_bytes,
            "prune_median_s": m.prune_median_s,
            "prune_p95_s": m.prune_p95_s,
        }),
        Err(why) => serde_json::json!({
            "run": r.run,
            "fixture": r.fixture,
            "method": r.method,
            "agents": r.agents,
            "error": why,
        }),
    }
}

fn workload_row(r: &workloads::WorkloadRow) -> serde_json::Value {
    match &r.outcome {
        Ok(s) => serde_json::json!({
            "run": r.run,
            "fixture": r.fixture,
            "method": r.method,
            "workload": r.workload,
            "median_s": s.median_s,
            "p95_s": s.p95_s,
            "min_s": s.min_s,
            "max_s": s.max_s,
            "samples": s.count,
        }),
        Err(why) => serde_json::json!({
            "run": r.run,
            "fixture": r.fixture,
            "method": r.method,
            "workload": r.workload,
            "error": why,
        }),
    }
}

fn landing_row(r: &landing::LandRow) -> serde_json::Value {
    serde_json::json!({
        "run": r.run,
        "fixture": r.fixture,
        "method": r.method,
        "op": r.op,
        "median_s": r.median_s,
        "min_s": r.min_s,
        "max_s": r.max_s,
        "tree": r.tree,
        "status": r.status,
    })
}

/// The `| key | value |` rows of a summary header, as JSON fields.
fn machine_fields(header: &str) -> serde_json::Map<String, serde_json::Value> {
    let mut map = serde_json::Map::new();
    for line in header.lines() {
        let Some(rest) = line.strip_prefix("| ") else {
            continue;
        };
        let cells: Vec<&str> = rest.split('|').map(str::trim).collect();
        if cells.len() >= 2 && !cells[0].is_empty() && cells[0] != "---" {
            map.insert(
                cells[0].to_owned(),
                serde_json::Value::String(cells[1].to_owned()),
            );
        }
    }
    map
}
