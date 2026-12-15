#!/usr/bin/env python3
"""Generates the tiny-file fixture: N files of 160 bytes each.

Same shape as `graft-bench`'s large fixture (a source tree of many small
files), so the per-file metadata cost can be measured without a 1 GB write.

  gen-tiny.py DIR FILES
"""

import os
import subprocess
import sys


def git(cwd, *args):
    subprocess.run(["git", *args], cwd=cwd, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def main():
    path, files = sys.argv[1], int(sys.argv[2])
    os.makedirs(path, exist_ok=True)
    git(path, "init", "-q", "-b", "main")
    git(path, "config", "user.email", "bench@graft.invalid")
    git(path, "config", "user.name", "graft bench")
    git(path, "config", "gc.auto", "0")
    body = b"x" * 160
    for i in range(files):
        d = os.path.join(path, "src", f"m{i // 100:04d}")
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, f"f{i:06d}.txt"), "wb") as f:
            f.write(body)
    git(path, "add", "-A")
    git(path, "commit", "-q", "-m", "fixture")
    git(path, "repack", "-a", "-d", "-q")
    git(path, "update-index", "--refresh", "-q")
    print(path)


if __name__ == "__main__":
    main()
