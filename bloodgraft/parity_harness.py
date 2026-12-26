#!/usr/bin/env python3
"""Parity harness: graft 0.5.0 (Rust) vs bloodgraft (Blood).

Runs a scripted session of every graft 0.5.0 CLI verb (and the MCP handshake)
against both binaries on identical fixtures at the same path, then compares
exit status, JSON key-path shape and the files left behind.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_RUST = os.path.join(ROOT, "target", "release", "graft")
DEFAULT_BLOOD = os.path.join(ROOT, "bloodgraft", "build", "bloodgraft")

# (verb, argv, json) -- argv is relative to the fixture repo dir; "STEP" is
# handled in Python (fixture edit or MCP handshake).
STEPS = [
    ("init", ["init"], False),
    ("root", ["root", "--json"], True),
    ("new", ["new", "auth"], False),
    ("new", ["new", "api"], False),
    ("ls", ["ls", "--json"], True),
    ("path", ["path", "auth"], False),
    ("status", ["status", "auth", "--json"], True),
    ("STEP:edit", ["STEP:edit"], False),
    ("status", ["status", "auth", "--json"], True),
    ("diff", ["diff", "auth"], False),
    ("diff", ["diff", "auth", "--stat"], False),
    ("log", ["log", "auth"], False),
    ("env", ["env", "auth"], False),
    ("exec", ["exec", "auth", "--", "sh", "-c", "pwd"], False),
    ("radar", ["radar", "--json"], True),
    ("claim", ["claim", "auth", "src/lib.rs", "--json"], True),
    ("claims", ["claims", "--json"], True),
    ("ports", ["ports", "--json"], True),
    ("plan", ["plan", "change src/lib.rs", "--json"], True),
    ("bud", ["bud", "auth", "auth-bud"], False),
    ("ring", ["ring", "auth", "--list"], False),
    ("rewind", ["rewind", "auth", "ring-1"], False),
    ("trust", ["trust", "--json"], True),
    ("materialize", ["materialize", "auth", "--branch", "feat/parity"], False),
    ("import", ["import", "api", "--branch", "feat/parity"], False),
    ("adopt", ["adopt", "../adopted"], False),
    ("ref", ["ref", "HEAD", "--json"], True),
    ("compare", ["compare", "auth", "--against", "HEAD", "--", "true"], False),
    ("run", ["run", "auth", "--", "true"], False),
    ("integrate", ["integrate", "api", "--dry-run", "--test", "true"], False),
    ("queue", ["queue", "--json"], True),
    ("land", ["land", "api", "--dry-run"], False),
    ("rebase", ["rebase", "api"], False),
    ("reopen", ["reopen", "auth"], False),
    ("gc", ["gc", "--dry-run", "--json"], True),
    ("fsck", ["fsck", "--json"], True),
    ("doctor", ["doctor", "--json"], True),
    ("stats", ["stats", "--json"], True),
    ("daemon", ["daemon", "status"], False),
    ("telemetry", ["telemetry", "status", "--json"], True),
    ("mcp", ["STEP:mcp"], True),
    ("prune", ["prune", "api", "--force"], False),
    ("prune", ["prune", "auth", "--force"], False),
    ("prune", ["prune", "adopted", "--force"], False),
    ("STEP:cleanup", ["STEP:cleanup"], False),
    ("ls", ["ls", "--json"], True),
    ("forget", ["forget", "--json"], True),
]

VOLATILE_HOME = re.compile(
    r"(^|/)(run|logs|tmp|crashes|reports|telemetry)(/|$)"
    r"|graft\.db(-wal|-shm)?$|\.sock$|graftd\.lock$|graftd\.log(\.\d+)?$"
)


def sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()


def repo_snapshot(repo):
    out = {}
    if not os.path.isdir(repo):
        return out
    for base, dirs, files in os.walk(repo):
        dirs[:] = [d for d in dirs if d != ".git"]
        for f in files:
            p = os.path.join(base, f)
            if os.path.islink(p):
                out[os.path.relpath(p, repo)] = "link:" + os.readlink(p)
            else:
                try:
                    out[os.path.relpath(p, repo)] = sha(p)
                except OSError:
                    pass
    return out


def home_snapshot(home):
    out = set()
    if not os.path.isdir(home):
        return out
    for base, dirs, files in os.walk(home):
        for f in files:
            rel = os.path.relpath(os.path.join(base, f), home)
            if VOLATILE_HOME.search(rel):
                continue
            out.add(normalize_id(rel))
        for d in list(dirs):
            rel = os.path.relpath(os.path.join(base, d), home)
            if VOLATILE_HOME.search(rel):
                dirs.remove(d)
                continue
            out.add(normalize_id(rel) + "/")
    return out


def normalize_id(rel):
    """Graft ids are random per side; compare a graft's private directory by
    its path relative to that id, not by the id itself."""
    return re.sub(r"(^|/)grafts/[0-9a-f]{32}(?=/|$)", r"\1grafts/<id>", rel)


def settle_trash(home, timeout=5.0):
    """Prune retires a graft's tree to mounts/.trash-<id> and deletes it in a
    background process (ADR 0028), so the home right after the CLI returns is a
    race. Wait for the trash to drain before snapshotting; a tree that never
    goes away still shows up and fails the comparison."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        pending = False
        for base, dirs, _ in os.walk(home):
            if any(d.startswith(".trash-") for d in dirs):
                pending = True
                break
        if not pending:
            return
        time.sleep(0.01)


def git_refs(repo):
    out = {}
    r = subprocess.run(
        ["git", "for-each-ref", "--format=%(refname)"],
        cwd=repo, capture_output=True, text=True)
    for ref in sorted(r.stdout.splitlines()):
        if not ref:
            continue
        tree = subprocess.run(
            ["git", "rev-parse", ref + "^{tree}"], cwd=repo,
            capture_output=True, text=True).stdout.strip()
        subj = subprocess.run(
            ["git", "log", "-1", "--format=%s", ref], cwd=repo,
            capture_output=True, text=True).stdout.strip()
        # Graft ids are random per side; compare the pin by what it points at.
        key = re.sub(r"^refs/graft/[0-9a-f]{32}$", "refs/graft/<id>", ref)
        out[key] = [tree, subj]
    return out


def shape(v, prefix="$", acc=None):
    """Sorted dotted key paths plus value kinds; array elements are folded."""
    if acc is None:
        acc = set()
    if isinstance(v, dict):
        for k in sorted(v.keys()):
            p = f"{prefix}.{k}"
            acc.add(p + ":object")
            shape(v[k], p, acc)
    elif isinstance(v, list):
        acc.add(prefix + "[]:array")
        for item in v:
            if isinstance(item, (dict, list)):
                shape(item, prefix + "[]", acc)
            else:
                acc.add(prefix + "[]:" + type(item).__name__)
    elif v is None:
        acc.add(prefix + ":null")
    elif isinstance(v, bool):
        acc.add(prefix + ":bool")
    elif isinstance(v, (int, float)):
        acc.add(prefix + ":number")
    else:
        acc.add(prefix + ":string")
    return acc


def parse_json(text):
    try:
        return json.loads(text)
    except Exception:
        return None


def json_shape(text):
    # JSON output may be preceded by warning lines on stdout in one binary.
    obj = parse_json(text.strip())
    if obj is None:
        for line in text.splitlines():
            line = line.strip()
            if line.startswith("{") or line.startswith("["):
                obj = parse_json(line)
                if obj is not None:
                    break
    if obj is None:
        return None
    return shape(obj)


def normalize_text(s, work, home):
    s = s.replace(home, "$HOME").replace(work, "$WORK")
    s = re.sub(r"\b[0-9a-f]{32}\b", "<id32>", s)
    s = re.sub(r"\b[0-9a-f]{40}\b", "<sha40>", s)
    s = re.sub(r"\b[0-9a-f]{64}\b", "<sha64>", s)
    s = re.sub(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z", "<ts>", s)
    s = re.sub(r"\d+(\.\d+)?\s*(ms|us|s|B|KB|MB|GiB|MiB)\b", "<measure>", s)
    return s


def make_base(base):
    os.makedirs(os.path.join(base, "src"), exist_ok=True)
    env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
    def git(*a):
        subprocess.run(["git", *a], cwd=base, env=env, check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    git("init", "-q", "-b", "main")
    git("config", "user.email", "a@b.c")
    git("config", "user.name", "t")
    with open(os.path.join(base, "README.md"), "w") as f:
        f.write("hello\n")
    with open(os.path.join(base, "src", "lib.rs"), "w") as f:
        f.write("pub fn a() -> u8 { 1 }\npub fn b() -> u8 { 2 }\n")
    with open(os.path.join(base, "src", "app.ts"), "w") as f:
        f.write("export function f(x: number): number {\n  return x;\n}\n")
    with open(os.path.join(base, "src", "tool.py"), "w") as f:
        f.write("def g(x):\n    return x\n")
    with open(os.path.join(base, "src", "main.go"), "w") as f:
        f.write("package main\nfunc main() {}\n")
    git("add", "-A")
    git("commit", "-qm", "init")


def run_mcp(bin_path, cwd, env):
    lines = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize",
         "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                    "clientInfo": {"name": "parity", "version": "1"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
        {"jsonrpc": "2.0", "id": 3, "method": "resources/list", "params": {}},
    ]
    inp = "\n".join(json.dumps(x) for x in lines) + "\n"
    try:
        p = subprocess.run([bin_path, "mcp"], cwd=cwd, env=env, input=inp,
                           capture_output=True, text=True, timeout=20)
        responses = []
        for line in p.stdout.splitlines():
            line = line.strip()
            if line.startswith("{"):
                obj = parse_json(line)
                if obj is not None:
                    responses.append(obj)
        tools = []
        resources = []
        for r in responses:
            res = r.get("result") or {}
            if isinstance(res, dict) and "tools" in res:
                tools = sorted(t.get("name", "") for t in res["tools"])
            if isinstance(res, dict) and "resources" in res:
                resources = sorted(t.get("uri", "") for t in res["resources"])
        summary = {
            "exit_code": p.returncode,
            "tool_count": len(tools),
            "resource_count": len(resources),
            "tools": tools,
            "resources": resources,
        }
        return summary, p.stderr
    except Exception as e:
        return {"exit_code": -1, "error": str(e), "tools": [], "resources": []}, ""


def run_side(bin_path, side, work, base):
    repo = os.path.join(work, "repo")
    home = os.path.join(work, "home-" + side)
    adopted = os.path.join(work, "adopted")
    for p in (repo, home, adopted):
        if os.path.exists(p):
            shutil.rmtree(p, ignore_errors=True)
    shutil.copytree(base, repo)
    os.makedirs(adopted)
    # A directory to adopt: a copy of Root's working tree without its own
    # .git, so `graft adopt ../adopted` recognises it as a checkout of Root.
    shutil.copy2(os.path.join(base, "README.md"), os.path.join(adopted, "README.md"))
    shutil.copytree(os.path.join(base, "src"), os.path.join(adopted, "src"))
    env = dict(os.environ, GRAFT_HOME=home, GIT_CONFIG_GLOBAL="/dev/null",
               GIT_CONFIG_NOSYSTEM="1", GRAFT_FS="reflink", PWD=repo)

    results = []
    for i, (verb, argv, is_json) in enumerate(STEPS):
        before_repo = repo_snapshot(repo)
        before_home = home_snapshot(home)
        before_refs = git_refs(repo)
        before_adopted = repo_snapshot(adopted)
        stderr = ""
        if argv == ["STEP:edit"]:
            pp = subprocess.run([bin_path, "path", "auth"], cwd=repo, env=env,
                                capture_output=True, text=True, timeout=20)
            gp = pp.stdout.strip()
            if pp.returncode == 0 and gp and os.path.isdir(gp):
                with open(os.path.join(gp, "src", "lib.rs"), "a") as f:
                    f.write("pub fn c() -> u8 { 3 }\n")
                with open(os.path.join(gp, "README.md"), "a") as f:
                    f.write("changed\n")
                with open(os.path.join(gp, "extra.txt"), "w") as f:
                    f.write("new file\n")
            stdout, code = "", 0
        elif argv == ["STEP:cleanup"]:
            lp = subprocess.run([bin_path, "ls", "--json"], cwd=repo, env=env,
                                capture_output=True, text=True, timeout=20)
            names = []
            try:
                obj = parse_json(lp.stdout.strip()) or {}
                names = [g.get("name") for g in obj.get("grafts", []) if g.get("name")]
                names += [r.get("name") for r in obj.get("refs", []) if r.get("name")]
            except Exception:
                pass
            for name in names:
                subprocess.run([bin_path, "prune", name, "--force"], cwd=repo, env=env,
                               capture_output=True, text=True, timeout=20)
            stdout, code = "", 0
        elif argv == ["STEP:mcp"]:
            summary, stderr = run_mcp(bin_path, repo, env)
            stdout = json.dumps(summary)
            code = summary.get("exit_code", -1)
        else:
            try:
                p = subprocess.run([bin_path, *argv], cwd=repo, env=env,
                                   capture_output=True, text=True, timeout=30)
                stdout, stderr, code = p.stdout, p.stderr, p.returncode
            except subprocess.TimeoutExpired:
                stdout, stderr, code = "", "TIMEOUT", -9
        after_repo = repo_snapshot(repo)
        settle_trash(home)
        after_home = home_snapshot(home)
        after_refs = git_refs(repo)
        after_adopted = repo_snapshot(adopted)

        def changes(a, b):
            return sorted(set(b) - set(a)) + [k for k in sorted(a) if k in b and a[k] != b[k]]

        repo_changes = changes(before_repo, after_repo)
        home_added = sorted(after_home - before_home)
        home_removed = sorted(before_home - after_home)
        ref_changes = {k: after_refs[k] for k in after_refs if before_refs.get(k) != after_refs[k]}
        adopted_changes = changes(before_adopted, after_adopted)
        results.append({
            "verb": verb,
            "argv": argv,
            "exit": code,
            "stdout": stdout,
            "stderr": stderr,
            "json_shape": json_shape(stdout) if is_json or "--json" in argv else None,
            "json_parse": parse_json(stdout.strip()) is not None if (is_json or "--json" in argv) else None,
            "repo_changes": repo_changes,
            "home_added": home_added,
            "home_removed": home_removed,
            "ref_changes": ref_changes,
            "adopted_changes": adopted_changes,
            "repo_after": after_repo,
        })
    # stop any daemon the side may have started
    subprocess.run([bin_path, "daemon", "stop"], cwd=repo, env=env,
                   capture_output=True, text=True, timeout=10)
    return results, home, repo


GAP_MARKERS = (
    "unknown command", "not yet", "not ported", "not available",
    "backend_unsupported", "need a virtual graft", "unimplemented",
)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--rust", default=DEFAULT_RUST)
    ap.add_argument("--blood", default=DEFAULT_BLOOD)
    args = ap.parse_args()
    if not os.path.exists(args.rust):
        sys.exit(f"parity: Rust binary missing: {args.rust} (cargo build --release -p graft-cli -p graft-daemon -p graft-bench)")
    if not os.path.exists(args.blood):
        sys.exit(f"parity: Blood binary missing: {args.blood} (cd bloodgraft && blood load . && blood build bloodgraft.main -o build/bloodgraft)")
    work = tempfile.mkdtemp(prefix="bg-parity-")
    base = os.path.join(work, "base")
    make_base(base)
    rust, rust_home, rust_repo = run_side(args.rust, "rust", work, base)
    # Reset the shared fixture path before the Blood side.
    subprocess.run(["git", "config", "user.email", "a@b.c"], cwd=base)
    blood, blood_home, blood_repo = run_side(args.blood, "blood", work, base)

    rows = []
    verbs = {}
    for rr, rb in zip(rust, blood):
        verb = rr["verb"]
        verbs.setdefault(verb, {"steps": 0, "pass": 0, "gap": 0, "fail": 0, "notes": []})
        verbs[verb]["steps"] += 1
        notes = []
        exit_ok = rr["exit"] == rb["exit"]
        if rr["json_shape"] is None and rb["json_shape"] is None:
            shape_ok = True
        elif rr["json_parse"] is not None and not bb_parse_ok(rb):
            shape_ok = False
        else:
            shape_ok = rr["json_shape"] == rb["json_shape"]
        files_ok = (
            rr["repo_changes"] == rb["repo_changes"]
            and rr["home_added"] == rb["home_added"]
            and rr["home_removed"] == rb["home_removed"]
            and rr["ref_changes"] == rb["ref_changes"]
            and rr["adopted_changes"] == rb["adopted_changes"]
        )
        if rr["repo_changes"] != rb["repo_changes"]:
            notes.append("repo")
        if rr["home_added"] != rb["home_added"] or rr["home_removed"] != rb["home_removed"]:
            notes.append("home")
        if rr["ref_changes"] != rb["ref_changes"]:
            notes.append("refs")
        if rr["adopted_changes"] != rb["adopted_changes"]:
            notes.append("adopted")
        if rr["json_shape"] != rb["json_shape"]:
            missing = sorted(rr["json_shape"] - rb["json_shape"]) if rr["json_shape"] and rb["json_shape"] else []
            extra = sorted(rb["json_shape"] - rr["json_shape"]) if rr["json_shape"] and rb["json_shape"] else []
            if missing:
                notes.append("missing:" + ",".join(missing[:3]) + ("…" if len(missing) > 3 else ""))
            if extra:
                notes.append("extra:" + ",".join(extra[:3]) + ("…" if len(extra) > 3 else ""))
        blood_text = (rb["stderr"] or "") + (rb["stdout"] or "")
        is_gap = (not exit_ok) and rr["exit"] == 0 and any(m in blood_text.lower() for m in GAP_MARKERS)
        if exit_ok and shape_ok and files_ok:
            verdict = "PASS"
            verbs[verb]["pass"] += 1
        elif is_gap:
            verdict = "GAP"
            verbs[verb]["gap"] += 1
            notes.append("unported")
        else:
            verdict = "FAIL"
            verbs[verb]["fail"] += 1
        if not exit_ok:
            snippet = (rb["stderr"] or rb["stdout"] or "").strip().splitlines()
            tail = snippet[-1][:60] if snippet else ""
            notes.insert(0, f"exit {rr['exit']}/{rb['exit']} blood={tail}")
        if verb == "diff" and not rr["argv"] == ["diff", "auth"]:
            pass
        rows.append((verb, " ".join(rr["argv"]) or "(fixture edit)", verdict,
                     "=" if exit_ok else "≠",
                     "=" if shape_ok else "≠",
                     "=" if files_ok else "≠",
                     "; ".join(notes)))

    # exact checks that matter beyond shape
    def by_verb(data, verb, argv=None):
        for r in data:
            if r["verb"] == verb and (argv is None or r["argv"] == argv):
                return r
        return None
    extra = []
    rr_diff = by_verb(rust, "diff", ["diff", "auth"])
    rb_diff = by_verb(blood, "diff", ["diff", "auth"])
    if rr_diff and rb_diff:
        extra.append(("diff output byte-identical", rr_diff["stdout"] == rb_diff["stdout"]))
    rr_root = by_verb(rust, "root", ["root", "--json"])
    rb_root = by_verb(blood, "root", ["root", "--json"])
    if rr_root and rb_root:
        try:
            a = json.loads(rr_root["stdout"]).get("root")
            b = json.loads(rb_root["stdout"]).get("root")
            extra.append((f"RootId identical ({a})", a == b))
        except Exception:
            extra.append(("RootId identical", False))
    rr_mat = by_verb(rust, "materialize")
    rb_mat = by_verb(blood, "materialize")
    if rr_mat and rb_mat:
        extra.append(("materialize branch refs identical",
                      rr_mat["ref_changes"] == rb_mat["ref_changes"]))
    rp = by_verb(rust, "prune", ["prune", "api", "--force"])
    bp = by_verb(blood, "prune", ["prune", "api", "--force"])
    if rp and bp:
        extra.append(("final prune exit matches", rp["exit"] == bp["exit"]))

    widest = max([len(r[0]) for r in rows] + [4])
    print("== graft 0.5.0 CLI parity: Rust vs Blood ==")
    print(f"{'verb':<{widest}}  {'exit':<4} {'shape':<5} {'files':<5} {'verdict':<7} command / notes")
    print("-" * (widest + 36))
    for verb, cmd, verdict, ex, sh, fi, notes in rows:
        line = f"{verb:<{widest}}  {ex:<4} {sh:<5} {fi:<5} {verdict:<7} {cmd}"
        if notes:
            line += "  [" + notes + "]"
        print(line)
    print()
    print("== exact checks ==")
    for name, ok in extra:
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")

    total = sum(1 for _ in rows)
    passed = sum(1 for r in rows if r[2] == "PASS")
    gaps = sum(1 for r in rows if r[2] == "GAP")
    fails = sum(1 for r in rows if r[2] == "FAIL")
    print()
    print(f"== step summary: {total} steps, {passed} pass, {gaps} gap (unported), {fails} fail ==")
    all_verbs = sorted(set(verbs.keys()) - {"STEP:edit", "STEP:cleanup"})
    skip = {"STEP:edit", "STEP:cleanup"}
    fully_pass = sorted(v for v, s in verbs.items() if v not in skip and s["fail"] == 0 and s["gap"] == 0)
    gap_verbs = sorted(v for v, s in verbs.items() if v not in skip and s["gap"] > 0)
    fail_verbs = sorted(v for v, s in verbs.items() if v not in skip and s["fail"] > 0)
    print(f"verbs reached: {len(all_verbs)} ({', '.join(all_verbs)})")
    print(f"verbs with a clean pass: {len(fully_pass)} ({', '.join(fully_pass)})")
    print(f"verbs with a gap: {len(gap_verbs)} ({', '.join(gap_verbs)})")
    print(f"verbs with a failure: {len(fail_verbs)} ({', '.join(fail_verbs)})")
    mcp_r = by_verb(rust, "mcp")
    mcp_b = by_verb(blood, "mcp")
    if mcp_r and mcp_b:
        rs = json.loads(mcp_r["stdout"])
        bs = json.loads(mcp_b["stdout"])
        common = sorted(set(rs.get("tools", [])) & set(bs.get("tools", [])))
        print(f"MCP: Rust lists {rs.get('tool_count', 0)} tools / {rs.get('resource_count', 0)} resources; "
              f"Blood lists {bs.get('tool_count', 0)} / {bs.get('resource_count', 0)}; "
              f"common tool names: {len(common)}")
        if rs.get("resources") or bs.get("resources"):
            print(f"MCP resources Rust={rs.get('resources')} Blood={bs.get('resources')}")
    unverified = sorted(set(["init", "root", "forget", "new", "adopt", "ls", "path", "exec", "env",
                             "status", "diff", "log", "ref", "compare", "prune", "materialize",
                             "import", "bud", "ring", "rewind", "plan", "claim", "claims", "ports",
                             "radar", "run", "integrate", "land", "queue", "rebase", "reopen", "trust",
                             "gc", "daemon", "mcp", "doctor", "stats", "telemetry", "fsck"]) - set(all_verbs))
    if unverified:
        print("verbs not reached: " + ", ".join(unverified))

    if not args.keep:
        shutil.rmtree(work, ignore_errors=True)
    else:
        print(f"fixtures kept at {work}")
    checks_fail = sum(1 for _, ok in extra if not ok)
    sys.exit(0 if (fails == 0 and checks_fail == 0) else 1)


def bb_parse_ok(rb):
    return rb["json_parse"] is not False


if __name__ == "__main__":
    main()
