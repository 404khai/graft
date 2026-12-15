#!/usr/bin/env python3
"""Measure `graft new` against `git worktree add` on a filesystem without
reflinks (ext4), and profile where the time goes.

This is the harness for the "workspace creation without reflinks" work
(reports/GRAF-22.md). It is deliberately separate from `graft-bench` so the
two can be developed without fighting over the same files.

  measure.py gen  --work DIR --files N [--dir NAME]
  measure.py run  --work DIR --files N [--runs 5] [--label NAME] [--csv FILE]
  measure.py syscalls --work DIR --files N [--dir NAME] [--cmd graft|worktree]
  measure.py perf --work DIR --files N [--dir NAME] [--cmd graft|worktree]
"""

import argparse
import json
import os
import random
import shutil
import statistics
import subprocess
import sys
import time

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
GRAFT = os.path.join(REPO, "target", "release", "graft")

# File size mix of a typical source repo: mostly small sources, some
# medium assets, a few large ones. Sizes are exact so two runs of `gen`
# on different machines agree.
SIZE_MIX = [
    (0.60, 512),
    (0.30, 4096),
    (0.08, 32 * 1024),
    (0.02, 256 * 1024),
]


def payload(seed, length):
    rnd = random.Random(seed)
    return bytes(rnd.getrandbits(8) for _ in range(min(length, 4096))) * (length // 4096 + 1)


def size_for(i):
    rnd = random.Random(i * 7919)
    x = rnd.random()
    acc = 0.0
    for share, size in SIZE_MIX:
        acc += share
        if x <= acc:
            return size
    return SIZE_MIX[-1][1]


def git(cwd, *args):
    subprocess.run(["git", *args], cwd=cwd, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def cmd_gen(args):
    path = os.path.join(args.work, args.dir)
    if os.path.exists(path):
        shutil.rmtree(path)
    os.makedirs(path)
    git(path, "init", "-q", "-b", "main")
    git(path, "config", "user.email", "bench@graft.invalid")
    git(path, "config", "user.name", "graft bench")
    git(path, "config", "core.autocrlf", "false")
    git(path, "config", "gc.auto", "0")

    per_dir = 100
    total_bytes = 0
    for i in range(args.files):
        size = size_for(i)
        total_bytes += size
        sub = os.path.join(path, "src", f"m{i // per_dir:04d}")
        os.makedirs(sub, exist_ok=True)
        body = payload(i + 1, size)
        with open(os.path.join(sub, f"f{i:06d}.txt"), "wb") as f:
            f.write(body)
    git(path, "add", "-A")
    git(path, "commit", "-q", "-m", "fixture")
    git(path, "repack", "-a", "-d", "-q")
    # Leave Root's index agreeing with the working tree: `graft new` only
    # copies files whose stat matches the index, so a stale index would
    # measure the write-from-objects path instead of the copy path.
    git(path, "update-index", "--refresh", "-q")
    print(json.dumps({"dir": path, "files": args.files, "bytes": total_bytes}))


def warn(message):
    print(f"warning: {message}", file=sys.stderr)


def env_for(work):
    env = dict(os.environ)
    env["GRAFT_HOME"] = os.path.join(work, "graft-home")
    return env


def free_bytes(path):
    st = os.statvfs(path)
    return st.f_bavail * st.f_frsize


def timed(fn):
    start = time.perf_counter()
    fn()
    return time.perf_counter() - start


def create(graft, name, cwd, env):
    """Runs `graft new` and returns (seconds, copied, written)."""
    start = time.perf_counter()
    out = subprocess.run([graft, "new", name], cwd=cwd, env=env, check=True,
                         capture_output=True, text=True).stdout
    elapsed = time.perf_counter() - start
    copied = written = 0
    for line in out.splitlines():
        parts = line.replace(",", " ").split()
        if "copied" in parts and "written" in parts:
            copied = int(parts[parts.index("copied") - 1])
            written = int(parts[parts.index("written") - 1])
    return elapsed, copied, written


def cmd_run(args):
    graft = args.graft or GRAFT
    fixture = os.path.join(args.work, args.dir)
    env = env_for(args.work)
    rows = []

    subprocess.run([graft, "init"], cwd=fixture, env=env, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    # Warm-up (page cache, graft's index), discarded as in bench/run.sh.
    for name in ("warm-g",):
        create(graft, name, fixture, env)
        subprocess.run([graft, "prune", name, "--force"], cwd=fixture, env=env,
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wt = os.path.join(args.work, "wt-warm")
    git(fixture, "worktree", "add", "--detach", "-q", wt, "HEAD")
    git(fixture, "worktree", "remove", "--force", wt)

    for i in range(args.runs):
        name = f"r{i}"
        os.sync()
        before = free_bytes(args.work)
        elapsed, copied, written = create(graft, name, fixture, env)
        os.sync()
        after = free_bytes(args.work)
        path = os.path.join(env["GRAFT_HOME"], "roots")
        rows.append({"method": "graft", "run": i, "seconds": elapsed,
                     "bytes_added": before - after,
                     "copied": copied, "written": written})
        if written:
            warn(f"run {i}: {written} files were written from objects, not copied")
        subprocess.run([graft, "prune", name, "--force"], cwd=fixture, env=env,
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        del path

        wt = os.path.join(args.work, f"wt-{i}")
        os.sync()
        before = free_bytes(args.work)
        elapsed = timed(lambda: git(fixture, "worktree", "add", "--detach", "-q", wt, "HEAD"))
        os.sync()
        after = free_bytes(args.work)
        rows.append({"method": "worktree", "run": i, "seconds": elapsed,
                     "bytes_added": before - after})
        git(fixture, "worktree", "remove", "--force", wt)

    summary = {}
    for method in ("graft", "worktree"):
        vals = [r for r in rows if r["method"] == method]
        secs = sorted(r["seconds"] for r in vals)
        byts = sorted(r["bytes_added"] for r in vals)
        summary[method] = {
            "median_s": statistics.median(secs),
            "min_s": secs[0],
            "max_s": secs[-1],
            "median_bytes": statistics.median(byts),
            "copied": statistics.median([r.get("copied", 0) for r in vals]),
            "written": statistics.median([r.get("written", 0) for r in vals]),
        }
    label = args.label or f"{args.files}"
    out = {"fixture_files": args.files, "label": label, "runs": args.runs,
           "rows": rows, "summary": summary}
    print(json.dumps(out, indent=2))
    if args.csv:
        new = not os.path.exists(args.csv)
        with open(args.csv, "a") as f:
            if new:
                f.write("label,fixture_files,method,run,seconds,bytes_added,"
                        "copied,written\n")
            for r in rows:
                f.write(f"{label},{args.files},{r['method']},{r['run']},"
                        f"{r['seconds']:.6f},{r['bytes_added']},"
                        f"{r.get('copied', '')},{r.get('written', '')}\n")


def one_create(args, method):
    """Create one workspace, leaving it in place (for the profilers)."""
    fixture = os.path.join(args.work, args.dir)
    env = env_for(args.work)
    if method == "graft":
        subprocess.run([GRAFT, "init"], cwd=fixture, env=env, check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return [GRAFT, "new", "prof"], fixture, env
    wt = os.path.join(args.work, "wt-prof")
    subprocess.run(["git", "worktree", "remove", "--force", wt], cwd=fixture,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return ["git", "worktree", "add", "--detach", "-q", wt, "HEAD"], fixture, env


def cmd_syscalls(args):
    argv, cwd, env = one_create(args, args.method)
    out = os.path.join(args.work, f"strace-{args.method}.txt")
    subprocess.run(["strace", "-f", "-c", "-o", out, *argv], cwd=cwd, env=env,
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with open(out) as f:
        print(f.read())


def cmd_perf(args):
    argv, cwd, env = one_create(args, args.method)
    data = os.path.join(args.work, f"perf-{args.method}.data")
    subprocess.run(["perf", "record", "-g", "-F", "999", "-o", data, "--",
                    *argv], cwd=cwd, env=env, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["perf", "report", "--stdio", "-i", data, "--no-children",
                    "--percent-limit", "1"], check=True)


def main():
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest="action", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--work", required=True)
    g.add_argument("--files", type=int, required=True)
    g.add_argument("--dir")
    r = sub.add_parser("run")
    r.add_argument("--work", required=True)
    r.add_argument("--files", type=int, required=True)
    r.add_argument("--dir")
    r.add_argument("--runs", type=int, default=5)
    r.add_argument("--graft", help="graft binary to measure (default: target/release/graft)")
    r.add_argument("--label")
    r.add_argument("--csv")
    for name in ("syscalls", "perf"):
        s = sub.add_parser(name)
        s.add_argument("--work", required=True)
        s.add_argument("--files", type=int, required=True)
        s.add_argument("--dir")
        s.add_argument("--method", choices=("graft", "worktree"), default="graft")
    args = p.parse_args()
    if getattr(args, "dir", None) is None:
        args.dir = f"fx-{args.files}"
    {"gen": cmd_gen, "run": cmd_run, "syscalls": cmd_syscalls,
     "perf": cmd_perf}[args.action](args)


if __name__ == "__main__":
    main()
