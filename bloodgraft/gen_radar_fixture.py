#!/usr/bin/env python3
"""Generate a git repo of parseable source files for the radar symbol scan.

Usage: gen_radar_fixture.py <dir> <file-count> [seed]
Same layout for both sides: mixed rs/ts/tsx/py/go files, 8 units each.
"""
import os, random, subprocess, sys

def rust(i, k):
    out = []
    for j in range(8):
        out.append(f"pub fn f{j}(x: u32) -> u32 {{\n    let y = x + {i + j + k};\n    y * 2\n}}\n")
    out.append(f"pub struct S{i} {{ pub x: u32, pub y: u32 }}\n")
    out.append(f"impl S{i} {{\n    pub fn m(&self) -> u32 {{ self.x + self.y + {k} }}\n}}\n")
    return "\n".join(out)

def ts(i, k, tsx=False):
    out = []
    for j in range(8):
        out.append(f"export function f{j}(x: number): number {{\n  const y = x + {i + j + k};\n  return y * 2;\n}}\n")
    out.append(f"export const c{i} = (x: number) => x + {i + k};\n")
    out.append(f"export class C{i} {{\n  m(x: number): number {{ return x + {i + k}; }}\n}}\n")
    if tsx:
        out.append("export const V = () => <div>ok</div>;\n")
    return "\n".join(out)

def py(i, k):
    out = []
    for j in range(8):
        out.append(f"def f{j}(x):\n    y = x + {i + j + k}\n    return y * 2\n")
    out.append(f"class K{i}:\n    def m(self, x):\n        return x + {i + k}\n")
    return "\n".join(out)

def go(i, k):
    out = ["package p", ""]
    for j in range(8):
        out.append(f"func F{j}(x int) int {{\n\treturn x + {i + j + k}\n}}\n")
    out.append(f"type S{i} struct{{ x int }}\n")
    out.append(f"func (s *S{i}) M() int {{\n\treturn s.x + {i + k}\n}}\n")
    return "\n".join(out)

def main():
    root = sys.argv[1]
    count = int(sys.argv[2])
    seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
    rnd = random.Random(seed)
    os.makedirs(root, exist_ok=True)
    exts = ["rs"] * 40 + ["ts"] * 15 + ["tsx"] * 10 + ["py"] * 20 + ["go"] * 15
    for i in range(count):
        ext = exts[rnd.randrange(len(exts))]
        d = os.path.join(root, "src", f"d{i // 100:05d}")
        os.makedirs(d, exist_ok=True)
        k = rnd.randrange(100)
        if ext == "rs": body = rust(i, k)
        elif ext == "ts": body = ts(i, k)
        elif ext == "tsx": body = ts(i, k, True)
        elif ext == "py": body = py(i, k)
        else: body = go(i, k)
        with open(os.path.join(d, f"m{i:06d}.{ext}"), "w") as f:
            f.write(body)
    subprocess.run(["git", "init", "-q", "-b", "main"], cwd=root, check=True)
    subprocess.run(["git", "add", "-A"], cwd=root, check=True)
    subprocess.run(["git", "-c", "user.name=bench", "-c", "user.email=b@e", "commit", "-q", "-m", "fixture"], cwd=root, check=True)

if __name__ == "__main__":
    main()
