#!/usr/bin/env python3
"""Static cost and read throughput of each workspace method.

usage: static.py FIXTURE WORK_ROOT OUT_CSV [rebuild]
Measures, for a copy graft (reflink backend on a filesystem without
reflinks), a lazy (FUSE) graft and a git worktree:
  create_ms   median of three fresh creates
  disk_bytes  bytes the workspace added where it is stored
  inodes      files and directories the workspace added there
  seq_mib_s   reading every file in the tree once, best of three
  rand_mib_s  random 4 KiB preads over a fifth of the tree
  walk_ms     `find -type f`, best of three
"""
import os
import random
import shutil
import subprocess
import sys
import time

GRAFT = "/workspace/graft/target/release/graft"
FIXTURE, WORK, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
METHODS = ["copy", "fuse", "worktree"]
REPS = 3
BLOCK = 4096


def run(cmd, cwd=None, env=None):
    return subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)


def du_bytes(path):
    total = 0
    for dirpath, dirnames, filenames in os.walk(path):
        for name in dirnames + filenames:
            try:
                st = os.lstat(os.path.join(dirpath, name))
            except OSError:
                continue
            total += st.st_blocks * 512
    return total


def count(path):
    n = 0
    for _, dirnames, filenames in os.walk(path):
        n += len(dirnames) + len(filenames)
    return n


def files(path):
    out = []
    for dirpath, _, filenames in os.walk(path):
        for name in filenames:
            p = os.path.join(dirpath, name)
            try:
                st = os.lstat(p)
            except OSError:
                continue
            if os.path.stat.S_ISREG(st.st_mode):
                out.append((p, st.st_size))
    out.sort()
    return out


def sequential(tree, listed):
    best = (1e9, 0)
    for _ in range(3):
        start = time.perf_counter()
        total = 0
        for path, _ in listed:
            try:
                with open(path, "rb") as f:
                    while chunk := f.read(1 << 20):
                        total += len(chunk)
            except OSError:
                continue
        took = time.perf_counter() - start
        if took < best[0]:
            best = (took, total)
    return best


def random_reads(listed):
    big = [(p, s) for p, s in listed if s >= BLOCK]
    if not big:
        return (0.0, 0)
    rng = random.Random(1234)
    plan = []
    for _ in range(max(1, len(big) // 5)):
        path, size = rng.choice(big)
        plan.append((path, rng.randrange(0, max(1, size - BLOCK))))
    total = 0
    start = time.perf_counter()
    for path, off in plan:
        try:
            fd = os.open(path, os.O_RDONLY)
        except OSError:
            continue
        try:
            total += len(os.pread(fd, BLOCK, off))
        finally:
            os.close(fd)
    return (time.perf_counter() - start, total)


def walk(path):
    best = 1e9
    for _ in range(3):
        start = time.perf_counter()
        subprocess.run(["find", path, "-type", "f"], capture_output=True)
        best = min(best, time.perf_counter() - start)
    return best


rows = []
for method in METHODS:
    home = os.path.join(WORK, f"home-{method}")
    ws = os.path.join(WORK, f"ws-{method}")
    shutil.rmtree(home, ignore_errors=True)
    shutil.rmtree(ws, ignore_errors=True)
    os.makedirs(ws, exist_ok=True)
    env = dict(os.environ)

    if method == "worktree":
        storage = os.path.join(ws, "wt")
        creates = []
        for i in range(REPS):
            shutil.rmtree(storage, ignore_errors=True)
            run(["git", "worktree", "prune"], cwd=FIXTURE)
            start = time.perf_counter()
            run(["git", "worktree", "add", "--detach", storage], cwd=FIXTURE)
            creates.append((time.perf_counter() - start) * 1000)
        path = storage
        disk = du_bytes(storage)
        inodes = count(storage)
    else:
        env["GRAFT_HOME"] = home
        run([GRAFT, "init"], cwd=FIXTURE, env=env)
        run([GRAFT, "trust"], cwd=FIXTURE, env=env)
        backend = "reflink" if method == "copy" else "fuse"
        creates = []
        for i in range(REPS):
            run([GRAFT, "prune", f"w{i}", "--force"], cwd=FIXTURE, env=env)
            start = time.perf_counter()
            run([GRAFT, "new", f"w{i}", "--backend", backend], cwd=FIXTURE, env=env)
            creates.append((time.perf_counter() - start) * 1000)
        path = run([GRAFT, "path", f"w{REPS - 1}"], cwd=FIXTURE, env=env).stdout.strip()
        storage = home
        disk = du_bytes(home)
        inodes = count(home)

    listed = files(path)
    seq_s, seq_bytes = sequential(path, listed)
    rand_s, rand_bytes = random_reads(listed)
    walk_s = walk(path)
    creates.sort()
    row = {
        "method": method,
        "create_ms": round(creates[REPS // 2], 1),
        "disk_bytes": disk,
        "inodes": inodes,
        "seq_mib_s": round(seq_bytes / seq_s / (1 << 20), 1) if seq_s else 0,
        "rand_mib_s": round(rand_bytes / rand_s / (1 << 20), 1) if rand_s else 0,
        "walk_ms": round(walk_s * 1000, 1),
    }
    rows.append(row)
    print(row, flush=True)

os.makedirs(os.path.dirname(OUT) or ".", exist_ok=True)
keys = ["method", "create_ms", "disk_bytes", "inodes", "seq_mib_s", "rand_mib_s", "walk_ms"]
with open(OUT, "w") as f:
    f.write(",".join(keys) + "\n")
    for row in rows:
        f.write(",".join(str(row[k]) for k in keys) + "\n")

# Clean up.
for method in METHODS:
    env = dict(os.environ)
    if method == "worktree":
        run(["git", "worktree", "remove", "--force", os.path.join(WORK, "ws-worktree", "wt")], cwd=FIXTURE)
        run(["git", "worktree", "prune"], cwd=FIXTURE)
    else:
        env["GRAFT_HOME"] = os.path.join(WORK, f"home-{method}")
        for i in range(REPS):
            run([GRAFT, "prune", f"w{i}", "--force"], cwd=FIXTURE, env=env)
