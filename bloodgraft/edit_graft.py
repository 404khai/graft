#!/usr/bin/env python3
"""Append a parseable new definition to every source file in a graft.

Usage: edit_graft.py <graft-dir> <tag>
The tag differs per graft so the shared files all change the same symbol name
with different text, forcing tree-sitter to parse old and new on both sides.
"""
import os, sys

root, tag = sys.argv[1], sys.argv[2]
for dirpath, _, names in os.walk(os.path.join(root, "src")):
    for name in names:
        p = os.path.join(dirpath, name)
        ext = name.rsplit(".", 1)[-1]
        stem = name.rsplit(".", 1)[0]
        if ext == "rs":
            add = f"\npub fn extra_{stem}() -> u32 {{ {tag} }}\n"
        elif ext in ("ts", "tsx"):
            add = f"\nexport function extra_{stem}() {{ return {tag}; }}\n"
        elif ext == "py":
            add = f"\ndef extra_{stem}():\n    return {tag}\n"
        elif ext == "go":
            add = f"\nfunc Extra_{stem}() int {{ return {tag} }}\n"
        else:
            continue
        with open(p, "a") as f:
            f.write(add)
