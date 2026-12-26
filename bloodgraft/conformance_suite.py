#!/usr/bin/env python3
"""Backend conformance suite (AGENTS.md §6), ported from crates/graft-fs/tests/conformance.

Fixture-driven: creates a Root fixture with README.md, src/lib.rs and an 8 MiB
large.bin, makes a graft (or uses a mounted one with --path), then exercises
the checks through the ordinary filesystem API and compares graft status
changes against the expected delta.

The fuse and nfs seams can run it against their servers:

  bloodgraft/conformance.sh --backend fuse --bin build/bloodgraft
  bloodgraft/conformance.sh --backend nfs  --bin build/bloodgraft \
      --mount-cmd 'build/bloodgraft nfs {name}' --unmount-cmd 'build/bloodgraft nfs-unmount {name}'
  bloodgraft/conformance.sh --path /mnt/graft --name live

Without --path each case gets a freshly created graft (default backend reflink).
"""
import argparse
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import time

LARGE_BYTES = 8 << 20
SETTLE_SECONDS = 10.0


def run(cmd, cwd=None, env=None, check=True, timeout=60):
    p = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True,
                       text=True, timeout=timeout)
    if check and p.returncode != 0:
        raise RuntimeError(f"{' '.join(cmd)} failed ({p.returncode}): {p.stderr.strip()}")
    return p


def git(repo, *args):
    env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
    run(["git", *args], cwd=repo, env=env)


def make_fixture(root):
    os.makedirs(os.path.join(root, "src"), exist_ok=True)
    git(root, "init", "-q", "-b", "main")
    git(root, "config", "user.email", "test@graft.invalid")
    git(root, "config", "user.name", "Graft Test")
    with open(os.path.join(root, "README.md"), "w") as f:
        f.write("hello\n")
    with open(os.path.join(root, "src", "lib.rs"), "w") as f:
        f.write("pub fn a() {}\n")
    block = bytes(range(251))
    with open(os.path.join(root, "large.bin"), "wb") as f:
        f.write((block * (LARGE_BYTES // len(block) + 1))[:LARGE_BYTES])
    git(root, "add", "-A")
    git(root, "commit", "-qm", "base")
    return run(["git", "rev-parse", "HEAD"], cwd=root).stdout.strip()


def changes(binp, repo, env, name):
    p = subprocess.run([binp, "status", name, "--json"], cwd=repo, env=env,
                       capture_output=True, text=True, timeout=30)
    if p.returncode != 0:
        return None, p
    try:
        obj = json.loads(p.stdout)
        g = obj["grafts"][0]
        return {c["path"]: c["kind"] for c in g.get("changes", [])}, p
    except Exception:
        return None, p


def wait_changes(binp, repo, env, name, want, exact):
    deadline = time.time() + SETTLE_SECONDS
    last = None
    while True:
        got, p = changes(binp, repo, env, name)
        last = got
        if got is not None:
            ok = all(got.get(k) == v for k, v in want.items())
            if exact:
                ok = ok and set(got.keys()) == set(want.keys())
            if ok:
                return True, got
        if time.time() >= deadline:
            return False, last


class Runner:
    def __init__(self, args):
        self.args = args
        self.bin = os.path.abspath(args.bin)
        self.results = []
        self.env = None
        self.repo = None
        self.name = args.name

    def setup(self):
        self.work = tempfile.mkdtemp(prefix="bg-conformance-")
        self.repo = os.path.join(self.work, "repo")
        os.makedirs(self.repo)
        self.base = make_fixture(self.repo)
        self.home = os.path.join(self.work, "home")
        self.env = dict(os.environ, GRAFT_HOME=self.home, PWD=self.repo,
                        GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
        run([self.bin, "init"], cwd=self.repo, env=self.env)

    def new_graft(self, name):
        argv = [self.bin, "new", name]
        if self.args.backend:
            argv += ["--backend", self.args.backend]
        p = subprocess.run(argv, cwd=self.repo, env=self.env,
                           capture_output=True, text=True, timeout=120)
        if p.returncode != 0:
            raise RuntimeError(f"graft new {name} failed: {p.stderr.strip()}")
        if self.args.mount_cmd:
            mc = self.args.mount_cmd.replace("{name}", name)
            p = subprocess.run(mc, shell=True, cwd=self.repo, env=self.env,
                               capture_output=True, text=True, timeout=120)
            if p.returncode != 0:
                raise RuntimeError(f"mount-cmd failed: {p.stderr.strip()}")
        if self.args.path:
            return self.args.path
        path = run([self.bin, "path", name], cwd=self.repo, env=self.env).stdout.strip()
        return path

    def unmount(self, name, path):
        if self.args.mount_cmd and self.args.unmount_cmd:
            uc = self.args.unmount_cmd.replace("{name}", name)
            subprocess.run(uc, shell=True, cwd=self.repo, env=self.env,
                           capture_output=True, text=True, timeout=60)
        if self.args.path:
            return
        subprocess.run([self.bin, "prune", name, "--force"], cwd=self.repo,
                       env=self.env, capture_output=True, text=True, timeout=120)

    def add(self, name, ok, msg=""):
        self.results.append((name, ok, msg))
        print(f"  {'ok  ' if ok else 'FAIL'} {name}" + (f"  {msg}" if msg else ""), flush=True)

    def case(self, label, fn, fresh=True):
        name = self.name if (not fresh and self.args.path) else f"c-{label}"
        path = self.new_graft(name)
        try:
            fn(name, path)
        except Exception as e:
            self.add(label, False, str(e))
        finally:
            self.unmount(name, path)

    # ---- checks ---------------------------------------------------------
    def check_reads_match_root(self):
        def body(name, path):
            for rel in ("README.md", "src/lib.rs", "large.bin"):
                with open(os.path.join(path, rel), "rb") as f:
                    got = f.read()
                with open(os.path.join(self.repo, rel), "rb") as f:
                    want = f.read()
                if got != want:
                    raise AssertionError(f"{rel} differs")
            self.add("reads_match_root", True)
        self.case("reads", body)

    def check_create_and_write(self):
        def body(name, path):
            with open(os.path.join(path, "src", "new.rs"), "w") as f:
                f.write("new\n")
            with open(os.path.join(path, "README.md"), "w") as f:
                f.write("changed\n")
            if open(os.path.join(path, "README.md")).read() != "changed\n":
                raise AssertionError("read back changed failed")
            if open(os.path.join(self.repo, "README.md")).read() != "hello\n":
                raise AssertionError("write leaked into Root")
            ok, got = wait_changes(self.bin, self.repo, self.env, name,
                                   {"README.md": "M", "src/new.rs": "A"}, True)
            if not ok:
                raise AssertionError(f"delta {got}")
            self.add("create_and_write", True)
        self.case("write", body)

    def check_rename_and_unlink(self):
        def body(name, path):
            os.rename(os.path.join(path, "src", "lib.rs"), os.path.join(path, "src", "moved.rs"))
            os.remove(os.path.join(path, "README.md"))
            if not os.path.exists(os.path.join(self.repo, "README.md")):
                raise AssertionError("unlink reached Root")
            want = {"README.md": "D", "src/lib.rs": "D", "src/moved.rs": "A"}
            ok, got = wait_changes(self.bin, self.repo, self.env, name, want, True)
            if not ok:
                raise AssertionError(f"delta {got}")
            self.add("rename_and_unlink", True)
        self.case("rename", body)

    def check_symlinks(self):
        def body(name, path):
            os.symlink("README.md", os.path.join(path, "link"))
            if open(os.path.join(path, "link")).read() != "hello\n":
                raise AssertionError("symlink read failed")
            ok, got = wait_changes(self.bin, self.repo, self.env, name, {"link": "A"}, True)
            if not ok:
                raise AssertionError(f"delta {got}")
            self.add("symlinks", True)
        self.case("symlink", body)

    def check_permissions(self):
        def body(name, path):
            p = os.path.join(path, "README.md")
            os.chmod(p, 0o755)
            mode = stat.S_IMODE(os.stat(p).st_mode)
            if mode != 0o755:
                raise AssertionError(f"mode {oct(mode)}")
            root_mode = stat.S_IMODE(os.stat(os.path.join(self.repo, "README.md")).st_mode)
            if root_mode & 0o111:
                raise AssertionError("chmod reached Root")
            ok, got = wait_changes(self.bin, self.repo, self.env, name, {"README.md": "M"}, True)
            if not ok:
                raise AssertionError(f"delta {got}")
            self.add("permissions", True)
        self.case("perms", body)

    def check_large_files(self):
        def body(name, path):
            p = os.path.join(path, "large.bin")
            mid = LARGE_BYTES // 2
            with open(p, "r+b") as f:
                f.seek(mid)
                f.write(b"graft")
            with open(p, "rb") as f:
                data = f.read()
            if len(data) != LARGE_BYTES or data[mid:mid + 5] != b"graft":
                raise AssertionError("large file read back mismatch")
            with open(os.path.join(self.repo, "large.bin"), "rb") as f:
                root = f.read()
            if root[mid:mid + 5] == b"graft":
                raise AssertionError("large write reached Root")
            ok, got = wait_changes(self.bin, self.repo, self.env, name,
                                   {"large.bin": "M"}, True)
            if not ok:
                raise AssertionError(f"delta {got}")
            self.add("large_files", True)
        self.case("large", body)

    def check_many_files(self):
        def body(name, path):
            d = os.path.join(path, "gen")
            os.mkdir(d)
            for i in range(2000):
                with open(os.path.join(d, f"f{i:04}.txt"), "w") as f:
                    f.write(str(i))
            if len(os.listdir(d)) != 2000:
                raise AssertionError("file count mismatch")
            want = {f"gen/f{i:04}.txt": "A" for i in range(2000)}
            ok, got = wait_changes(self.bin, self.repo, self.env, name, want, True)
            if not ok:
                raise AssertionError(f"delta has {len(got or {})} entries")
            self.add("many_files", True)
        self.case("many", body)

    def check_concurrent_writers(self):
        def body(name, path):
            threads, files = 8, 50
            errs = []
            def writer(t):
                try:
                    for i in range(files):
                        with open(os.path.join(path, f"t{t}-{i}.txt"), "w") as f:
                            f.write(f"{t}:{i}")
                    with open(os.path.join(path, "README.md"), "w") as f:
                        f.write(f"writer {t}\n")
                except Exception as e:
                    errs.append(e)
            ts = [threading.Thread(target=writer, args=(t,)) for t in range(threads)]
            for t in ts:
                t.start()
            for t in ts:
                t.join()
            if errs:
                raise errs[0]
            for t in range(threads):
                for i in range(files):
                    with open(os.path.join(path, f"t{t}-{i}.txt")) as f:
                        if f.read() != f"{t}:{i}":
                            raise AssertionError(f"t{t}-{i}.txt content")
            if not open(os.path.join(path, "README.md")).read().startswith("writer "):
                raise AssertionError("README shared write")
            want = {f"t{t}-{i}.txt": "A" for t in range(threads) for i in range(files)}
            want["README.md"] = "M"
            ok, got = wait_changes(self.bin, self.repo, self.env, name, want, True)
            if not ok:
                raise AssertionError(f"delta has {len(got or {})} entries")
            self.add("concurrent_writers", True)
        self.case("concurrent", body)

    def check_independent_grafts(self):
        if self.args.path:
            self.add("independent_grafts", True, "skipped against a single mounted path")
            return
        a = self.new_graft("c-ind-a")
        b = self.new_graft("c-ind-b")
        try:
            with open(os.path.join(a, "README.md"), "w") as f:
                f.write("from a\n")
            with open(os.path.join(b, "only-b.txt"), "w") as f:
                f.write("b\n")
            if open(os.path.join(b, "README.md")).read() != "hello\n":
                raise AssertionError("b saw a's write")
            if os.path.exists(os.path.join(a, "only-b.txt")):
                raise AssertionError("a saw b's write")
            for nm, want in (("c-ind-a", {"README.md": "M"}),
                             ("c-ind-b", {"only-b.txt": "A"})):
                ok, got = wait_changes(self.bin, self.repo, self.env, nm, want, True)
                if not ok:
                    raise AssertionError(f"{nm} delta {got}")
            self.add("independent_grafts", True)
        finally:
            self.unmount("c-ind-a", a)
            if os.path.exists(os.path.join(b, "only-b.txt")):
                self.add("independent_grafts_prune_isolation", True)
            else:
                self.add("independent_grafts_prune_isolation", False, "pruning a touched b")
            self.unmount("c-ind-b", b)

    def check_prune_leaves_nothing(self):
        if self.args.path:
            self.add("prune_leaves_nothing", True, "skipped against a single mounted path")
            return
        name = "c-prune"
        p = self.new_graft(name)
        with open(os.path.join(p, "x"), "w") as f:
            f.write("x")
        ro = os.path.join(p, "ro")
        os.mkdir(ro)
        with open(os.path.join(ro, "f"), "w") as f:
            f.write("f")
        os.chmod(ro, 0o555)
        os.symlink(self.repo, os.path.join(p, "escape"))
        self.unmount(name, p)
        left = os.path.exists(p)
        root_ok = os.path.exists(os.path.join(self.repo, "README.md"))
        self.add("prune_leaves_nothing", (not left) and root_ok,
                 "" if (not left and root_ok) else
                 ("left files behind" if left else "prune touched Root"))

    def check_refuses_existing_path(self):
        if self.args.path:
            self.add("refuses_existing_path", True, "skipped against a single mounted path")
            return
        name = "c-taken"
        self.new_graft(name)
        try:
            argv = [self.bin, "new", name]
            if self.args.backend:
                argv += ["--backend", self.args.backend]
            p = subprocess.run(argv, cwd=self.repo, env=self.env,
                               capture_output=True, text=True, timeout=60)
            ok = p.returncode != 0
            self.add("refuses_existing_path", ok, "" if ok else "second create succeeded")
        finally:
            self.unmount(name, os.path.join(self.home, "unused"))

    def run_cases(self):
        selected = self.args.cases.split(",") if self.args.cases else None
        table = [
            ("reads_match_root", self.check_reads_match_root),
            ("create_and_write", self.check_create_and_write),
            ("rename_and_unlink", self.check_rename_and_unlink),
            ("symlinks", self.check_symlinks),
            ("permissions", self.check_permissions),
            ("large_files", self.check_large_files),
            ("many_files", self.check_many_files),
            ("concurrent_writers", self.check_concurrent_writers),
            ("independent_grafts", self.check_independent_grafts),
            ("prune_leaves_nothing", self.check_prune_leaves_nothing),
            ("refuses_existing_path", self.check_refuses_existing_path),
        ]
        for label, fn in table:
            if selected is not None and label not in selected:
                continue
            try:
                fn()
            except Exception as e:
                self.add(label, False, str(e))

    def cleanup(self):
        try:
            if getattr(self, "home", None) and os.path.exists(self.home):
                shutil.rmtree(self.home, ignore_errors=True)
            if getattr(self, "work", None) and os.path.exists(self.work):
                shutil.rmtree(self.work, ignore_errors=True)
        except Exception:
            pass


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", default=os.path.join(os.path.dirname(__file__), "build", "bloodgraft"))
    ap.add_argument("--backend", default="reflink", choices=["reflink", "fuse", "nfs"])
    ap.add_argument("--path", default=None, help="existing mounted graft directory")
    ap.add_argument("--name", default="conf")
    ap.add_argument("--mount-cmd", default=None)
    ap.add_argument("--unmount-cmd", default=None)
    ap.add_argument("--cases", default=None)
    ap.add_argument("--keep", action="store_true")
    args = ap.parse_args()
    if not os.path.exists(args.bin):
        sys.exit(f"conformance: binary missing: {args.bin}")
    r = Runner(args)
    passed = failed = 0
    try:
        r.setup()
        r.run_cases()
        passed = sum(1 for _, ok, _ in r.results if ok)
        failed = sum(1 for _, ok, _ in r.results if not ok)
    except Exception as e:
        print(f"conformance setup failed: {e}", file=sys.stderr)
        failed += 1
    finally:
        if not args.keep:
            r.cleanup()
        else:
            print(f"work kept at {getattr(r, 'work', '?')}")
    print(f"== conformance: {passed} passed, {failed} failed ==")
    sys.exit(0 if failed == 0 else 1)


if __name__ == "__main__":
    main()
