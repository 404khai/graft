import { Fragment, type ReactNode } from "react";
import type { FloraKind } from "../components/Flora";
import { CLI_COMMANDS, CLI_HELP } from "../generated/cli";
import { BRAND_SECTIONS } from "./brand";

export const GH = "https://github.com/404khai/graft";

export function Code({ children, lang = "sh" }: { children: string; lang?: string }) {
  return (
    <pre className="doc-code" data-lang={lang}>
      <code>
        {children.split("\n").map((line, i) => {
          const comment = line.indexOf("  #");
          const [cmd, note] = comment >= 0 ? [line.slice(0, comment), line.slice(comment)] : [line, ""];
          return (
            <span key={i} className="doc-code-line">
              {lang === "sh" && cmd.trim() && <span className="prompt">$ </span>}
              {cmd}
              {note && <span className="doc-code-note">{note}</span>}
              {"\n"}
            </span>
          );
        })}
      </code>
    </pre>
  );
}

export type DocSection = { title: string; body: ReactNode };
export type DocPage = {
  id: string;
  title: string;
  group: "Get started" | "Concepts" | "Reference" | "Brand";
  summary: string;
  art: FloraKind;
  sections: DocSection[];
};

export const PAGES: DocPage[] = [
  {
    id: "quickstart",
    title: "Quickstart",
    group: "Get started",
    summary: "Install Graft, register a Root and create your first graft in a minute.",
    art: "tree",
    sections: [
      {
        title: "Install",
        body: (
          <>
            <p>
              Prebuilt binaries cover Linux x86_64 and aarch64 (glibc 2.34+) and macOS arm64.
              Homebrew is one way to install Graft, not the way: on Linux this one line is the whole
              install, and it needs no package manager. It downloads the archive for your platform,
              checks its SHA-256, and puts <code>graft</code> and <code>graftd</code> in{" "}
              <code>~/.local/bin</code>.
            </p>
            <Code>{`curl -fsSL https://raw.githubusercontent.com/404khai/graft/main/scripts/install.sh | sh`}</Code>
            <p>
              The archives are also on the <a href={`${GH}/releases`}>releases</a> page, one per
              platform with a <code>.sha256</code> beside it:{" "}
              <code>graft-&lt;version&gt;-x86_64-unknown-linux-gnu.tar.gz</code>,{" "}
              <code>graft-&lt;version&gt;-aarch64-unknown-linux-gnu.tar.gz</code> and{" "}
              <code>graft-&lt;version&gt;-aarch64-apple-darwin.tar.gz</code>. Each holds a{" "}
              <code>graft-&lt;version&gt;-&lt;target&gt;/</code> directory with the two binaries. Or
              install both with Homebrew:
            </p>
            <Code>{`brew install 404khai/graft/graft`}</Code>
            <p>To verify a downloaded archive:</p>
            <Code>{`gh attestation verify <archive> --repo 404khai/graft`}</Code>
            <p>Or build from source:</p>
            <Code>{`cargo install --locked --git https://github.com/404khai/graft graft-cli graft-daemon`}</Code>
          </>
        ),
      },
      {
        title: "Check your machine",
        body: (
          <>
            <p>
              <code>graft doctor</code> reports the platform, the filesystem your repository is on,
              whether it supports reflinks (tested by cloning a scratch file), where{" "}
              <code>$GRAFT_HOME</code> is, and whether FUSE and NFS are available. The home is{" "}
              <code>~/.local/share/graft</code> on Linux and <code>~/.graft</code> on macOS; an
              install older than 0.2.0 keeps <code>~/Library/Application Support/graft</code>, whose
              path contains a space, so quote it in a script or set <code>GRAFT_HOME</code> to a path
              without one.
            </p>
            <Code>{`graft doctor`}</Code>
          </>
        ),
      },
      {
        title: "Your first graft",
        body: (
          <>
            <Code>{`graft init                # register this repository as a Root
graft new auth            # a graft checked out at HEAD
cd "$(graft path auth)"   # work in it like any git checkout
graft ls                  # name, base, state, changed files, unshared disk
graft status auth         # what changed since the base
graft diff auth           # as a unified diff
graft materialize auth --branch feat/auth --push   # its work, on a branch, pushed
graft prune auth          # refuses if work would be lost; --force to discard`}</Code>
            <p>
              A graft is anonymous: it never takes a branch lock, so Root and every graft can have{" "}
              <code>main</code> checked out at once. A graft is done when its work is on a branch, and{" "}
              <code>graft materialize &lt;name&gt; --branch &lt;branch&gt; --push</code> is the command
              that puts it there: a commit on the graft's base, then the push a pull request is opened
              from. <code>--dry-run</code> prints the paths it would write and writes nothing.
            </p>
          </>
        ),
      },
    ],
  },
  {
    id: "agent-loop",
    title: "The agent loop",
    group: "Get started",
    summary: "From a running agent to a pull request: the five commands each step actually runs, with their flags.",
    art: "branch",
    sections: [
      {
        title: "Register the repository once",
        body: (
          <>
            <p>
              <code>graft init</code> registers the repository you are in as a <b>Root</b>, and is
              safe to run again. Pass a path to register a repository you are not standing in. It
              prints the Root id and suggests a <code>[radar] test</code> for the project type:{" "}
              <code>--radar</code> detects one, <code>--radar=&lt;command&gt;</code> takes yours, and{" "}
              <code>graft radar --check</code> runs it once the command is approved with{" "}
              <code>graft trust</code>.
            </p>
            <Code>{`graft init
graft init --radar        # also write a [radar] test to graft.toml`}</Code>
          </>
        ),
      },
      {
        title: "Give the agent a workspace",
        body: (
          <>
            <p>
              One graft per agent, named for the work. <code>--from</code> starts it at another
              revision, <code>--backend</code> picks the filesystem (<code>reflink</code> by default,{" "}
              <code>fuse</code> on Linux, <code>nfs</code> on macOS), <code>--blueprint</code>{" "}
              provisions ports, services and env from <code>graft.toml</code>, and{" "}
              <code>--clone-ignored</code> reflinks build outputs from Root so the agent starts with
              them already there.
            </p>
            <Code>{`graft new auth                    # a workspace checked out at Root's HEAD
graft new api --from main~3       # from another revision
graft new docs --backend fuse     # virtual: constant-time create, served by graftd`}</Code>
            <p>
              Dependencies are not reinstalled per graft: a layer such as <code>node_modules</code> or{" "}
              <code>target/</code> is built once per lockfile and shared by every graft.
            </p>
          </>
        ),
      },
      {
        title: "Run the agent in it",
        body: (
          <>
            <p>
              <code>graft run</code> confines the process to its own graft (Landlock on Linux,
              Seatbelt on macOS), so a write outside it is refused and two agents cannot edit each
              other's tree. With no command it starts your shell, confined.
            </p>
            <Code>{`graft new auth -- claude          # create the graft and start the agent in it
graft run auth -- npm test        # one command, confined
graft run auth                    # a confined shell, for a longer loop
graft run auth --cwd web -- npm test   # a monorepo package, no sh -c cd`}</Code>
            <p>
              <code>--cwd</code> starts the command in a subdirectory of the graft (a path outside
              it is refused); <code>--write /abs/path</code> allows one more path for that run only;{" "}
              <code>--dev-caches</code> allows the toolchain caches a compiler needs outside the graft
              (<code>~/.cache</code> on Linux, clang and SwiftPM caches on macOS). Use{" "}
              <code>graft exec</code> instead when you want the working directory and no confinement.
            </p>
          </>
        ),
      },
      {
        title: "See what it did, without entering it",
        body: (
          <>
            <Code>{`graft status auth        # changed files against the base commit
graft diff auth          # as a unified diff; --stat for a summary
graft log auth           # every write, rename and delete, in order
graft radar              # overlapping work across every live graft`}</Code>
            <p>
              All four read Graft's own journal, so none of them walks the working tree or needs the
              graft mounted in your shell.
            </p>
          </>
        ),
      },
      {
        title: "Turn it into a pull request",
        body: (
          <>
            <p>
              Two paths for two kinds of change. <b>land</b> integrates the graft onto the branch Root
              has checked out, commits it there and pushes that branch:
            </p>
            <Code>{`graft land auth                     # integrate, commit, push
graft land auth api --no-push       # stop before the network
graft land auth -m "feat: auth" --dry-run`}</Code>
            <p>
              It needs an upstream branch to push to; with none nothing is landed and the message says
              how to set one. <code>--onto &lt;branch&gt;</code> chooses the branch, which must be the one
              Root has checked out, and <code>--prune</code> removes each graft once it has landed.
            </p>
            <p>
              <b>materialize</b> writes the graft's files as a branch of their own and pushes it, which
              is what you want when the pull request is not Root's current branch:
            </p>
            <Code>{`graft materialize auth --branch feat/auth --push
graft materialize auth --branch feat/auth --append --push   # next round, same branch`}</Code>
            <p>
              Both write ordinary commits, so CI, code review and GitHub keep working unchanged; the
              benchmark suite checks that each path produces the same tree from the same change.
            </p>
          </>
        ),
      },
      {
        title: "Clean up, or open a review round",
        body: (
          <>
            <Code>{`graft prune auth          # remove the graft; refuses if work would be lost
graft prune auth --wait   # delete before returning, not in the background
graft reopen auth         # a landed graft, live again on the branch it landed on`}</Code>
            <p>
              Prune refuses when the graft holds changes in no commit or commits Root does not have;{" "}
              <code>--discard</code> (also <code>--force</code>) throws that work away.{" "}
              <code>graft reopen</code> is the way back from a landed graft: the next round lands as a
              new commit on top of what already landed.
            </p>
          </>
        ),
      },
      {
        title: "Keep going",
        body: (
          <>
            <p>
              The flags above are the ones you reach for, not all of them: the{" "}
              <a href="/docs/reference">command reference</a> has every command and flag, generated from{" "}
              <code>graft --help</code>, and <code>graft &lt;command&gt; --help</code> prints the same
              text. To drive this loop from an agent rather than a shell, see{" "}
              <a href="/docs/mcp">MCP</a>. To reproduce the numbers on this site, run{" "}
              <a href={`${GH}/blob/main/bench/run.sh`}>bench/run.sh</a>; the method is in{" "}
              <a href={`${GH}/blob/main/bench/README.md`}>bench/README.md</a>.
            </p>
          </>
        ),
      },
    ],
  },
  {
    id: "concepts",
    title: "Concepts",
    group: "Concepts",
    summary: "Root, grafts, deltas, layers and the op log: the words the rest of the docs use.",
    art: "graft",
    sections: [
      {
        title: "Root and grafts",
        body: (
          <dl className="doc-terms">
            <dt>Root</dt>
            <dd>The main repository: its git object store plus Graft's layer cache.</dd>
            <dt>Graft</dt>
            <dd>One agent workspace: a base snapshot, a private delta, a Blueprint and a sandbox policy, mounted as a directory.</dd>
            <dt>Delta</dt>
            <dd>The files a graft has changed relative to its base. A graft costs only this.</dd>
            <dt>Op log</dt>
            <dd>An append-only journal of every write, rename and delete in a graft.</dd>
            <dt>Layer</dt>
            <dd>A shared, read-only, content-addressed tree such as <code>node_modules</code>, built once per input hash.</dd>
          </dl>
        ),
      },
      {
        title: "Backends",
        body: (
          <>
            <p>
              A <b>reflink</b> graft is a real checkout whose unchanged files share disk blocks with
              Root (APFS, btrfs, XFS; a plain copy with one warning on ext4). A <b>virtual</b> graft
              writes only metadata and serves files lazily from Root's object store: FUSE on Linux,
              an NFS loopback server on macOS, with no kernel extension.
            </p>
            <Code>{`graft new api --backend fuse   # Linux
graft new api --backend nfs    # macOS`}</Code>
          </>
        ),
      },
      {
        title: "Bud and Ring",
        body: (
          <>
            <p>Virtual grafts fork and checkpoint as metadata operations.</p>
            <Code>{`graft bud auth auth-alt               # fork: same base, a copy of the delta
graft ring auth before-refactor       # checkpoint; graft ring auth --list
graft rewind auth before-refactor     # go back; prints how to undo it`}</Code>
          </>
        ),
      },
    ],
  },
  {
    id: "commands",
    title: "Commands",
    group: "Reference",
    summary: "Every graft command, what it does and the flags you'll reach for.",
    art: "branch",
    sections: [
      {
        title: "Workspaces",
        body: (
          <table className="doc-table">
            <tbody>
              {[
                ["graft init", "Register the current repository as a Root. Idempotent. Suggests a [radar] test for the project type; --radar writes it to graft.toml."],
                ["graft new <name> [--from <ref>]", "Create a graft. --backend, --blueprint."],
                ["graft adopt <path>", "Register an existing checkout, worktree or copy as a live graft."],
                ["graft ls", "Grafts with base, state, changed files and unshared disk."],
                ["graft path <name>", "Print a graft's directory."],
                ["graft status / diff <name>", "What changed since the base; diff --stat summarises."],
                ["graft exec <name> -- <cmd>", "Run one command in a graft without changing directories."],
                ["graft log <name>", "The graft's op log."],
                ["graft prune <name> [--force]", "Remove a graft; refuses to lose work."],
              ].map(([c, d]) => (
                <tr key={c}><td><code>{c}</code></td><td>{d}</td></tr>
              ))}
            </tbody>
          </table>
        ),
      },
      {
        title: "Running agents",
        body: (
          <table className="doc-table">
            <tbody>
              {[
                ["graft run <name> -- <cmd>", "Run a command confined to the graft."],
                ["graft env <name>", "Print the graft's resolved environment."],
                ["graft radar [--watch]", "Overlapping work across live grafts."],
                ["graft radar --forecast a b", "Which of these would conflict if integrated."],
                ["graft radar --diff", "The hunks each overlapping graft changes in a shared file."],
                ["graft plan <task.md> [--apply]", "Split a task into grafts along the dependency graph."],
              ].map(([c, d]) => (
                <tr key={c}><td><code>{c}</code></td><td>{d}</td></tr>
              ))}
            </tbody>
          </table>
        ),
      },
      {
        title: "Landing work",
        body: (
          <table className="doc-table">
            <tbody>
              {[
                ["graft land <name>", "Integrate onto the branch Root has checked out, commit it and push it; --no-push, --dry-run."],
                ["graft integrate <name...> [--dry-run]", "Land grafts into Root through the queue; --allow-dirty, --commit, --push."],
                ["graft queue [--prune]", "What landed, and why anything stopped; --prune clears requests that cannot run again."],
                ["graft rebase <name>", "Bring a live graft up to Root's head."],
                ["graft reopen <name>", "Return a landed graft to live on the branch it landed on."],
                ["graft gc", "Remove layers no graft uses."],
                ["graft doctor", "What this machine supports."],
              ].map(([c, d]) => (
                <tr key={c}><td><code>{c}</code></td><td>{d}</td></tr>
              ))}
            </tbody>
          </table>
        ),
      },
      {
        title: "Every command and flag",
        body: (
          <p>
            These are the commands you reach for, not all of them. The{" "}
            <a href="/docs/reference">command reference</a> lists all of them with the flags the
            binary accepts, generated from <code>graft --help</code>; the step-by-step path from a
            running agent to a pull request is on <a href="/docs/agent-loop">the agent loop</a>.
          </p>
        ),
      },
    ],
  },
  {
    id: "reference",
    title: "Command reference",
    group: "Reference",
    summary: "Every graft command and flag, generated from the binary's own --help so it cannot drift.",
    art: "branch",
    sections: [
      {
        title: "How this page is made",
        body: (
          <>
            <p>
              Everything below is the output of <code>graft --help</code> and{" "}
              <code>graft &lt;command&gt; --help</code>, captured from the build on main by{" "}
              <a href={`${GH}/blob/main/web/scripts/build-cli-reference.mjs`}>
                web/scripts/build-cli-reference.mjs
              </a>
              . CI regenerates it and fails when the committed copy differs, so a new flag cannot go
              missing here. After changing a command, run <code>npm run cli</code> in <code>web/</code>.
            </p>
            <pre className="doc-code doc-help">
              <code>{CLI_HELP}</code>
            </pre>
          </>
        ),
      },
      {
        title: "Commands",
        body: (
          <>
            <table className="doc-table">
              <tbody>
                {CLI_COMMANDS.map((c) => (
                  <tr key={c.name}>
                    <td>
                      <a href={`#cli-${c.name}`}>
                        <code>graft {c.name}</code>
                      </a>
                    </td>
                    <td>{c.about}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {CLI_COMMANDS.map((c) => (
              <Fragment key={c.name}>
                <h3 id={`cli-${c.name}`}>
                  graft {c.name}
                </h3>
                <p>{c.about}</p>
                <pre className="doc-code doc-help">
                  <code>{c.help}</code>
                </pre>
              </Fragment>
            ))}
          </>
        ),
      },
    ],
  },
  {
    id: "blueprints",
    title: "Blueprints",
    group: "Concepts",
    summary: "Give every graft its own ports, database, volumes and .env with graft.toml.",
    art: "leaf1",
    sections: [
      {
        title: "A private runtime",
        body: (
          <>
            <p>
              A Blueprint in <code>graft.toml</code> gives every graft its own ports, Postgres
              database, Docker volumes and <code>.env</code> files, so two agents can run the same app
              and its tests side by side.
            </p>
            <Code lang="toml">{`[blueprint.web]
layers = ["node_modules"]
setup = ["npm run db:migrate"]
env_files = [".env.example"]

[blueprint.web.env]
DATABASE_URL = "postgres://localhost:{{port.db}}/{{graft.name}}"

[[blueprint.web.port]]
name = "app"
container_port = 3000`}</Code>
            <Code>{`graft new a --blueprint web
graft env a`}</Code>
          </>
        ),
      },
      {
        title: "Shared layers",
        body: (
          <>
            <p>
              Declare dependency trees as layers, approve the build command once with{" "}
              <code>graft trust</code>, and every graft after the first gets <code>node_modules</code>{" "}
              (or <code>target/</code>) as a reflink in milliseconds.
            </p>
            <Code lang="toml">{`[[layer]]
path = "node_modules"
inputs = ["package-lock.json"]
build = "npm ci"`}</Code>
          </>
        ),
      },
    ],
  },
  {
    id: "radar",
    title: "Radar",
    group: "Concepts",
    summary: "See overlapping edits between live grafts while agents work.",
    art: "leaf2",
    sections: [
      {
        title: "Three levels",
        body: (
          <>
            <p>
              <b>Path</b>: two grafts changed the same file. <b>Symbol</b>: the same function, type or
              export (tree-sitter: Rust, TypeScript, Python, Go). <b>Behaviour</b>: with a{" "}
              <code>[radar] test</code> command, Graft merges overlapping grafts in scratch checkouts and
              reports tests that fail only when combined.
            </p>
            <Code>{`graft radar           # overlaps by severity
graft radar --watch   # keep it current`}</Code>
          </>
        ),
      },
      {
        title: "Where they meet",
        body: (
          <>
            <p>
              A path overlap says two grafts changed the same file, not that they changed the same
              lines. Every overlap names the base lines each graft rewrites — <code>disjoint:
              no-orbs 1 (247–248); studio-eyes 2 (14, 201–203)</code> — and says{" "}
              <code>overlaps</code> only when those hunks meet, so a shared file edited in
              different regions reads as no collision. A file only one side has a base version of
              (added, deleted, renamed in) meets every change; two sides that wrote the same bytes
              are <code>identical</code>; a binary file says <code>binary</code>, with no lines.
            </p>
            <Code>{`graft radar --diff   # the hunks themselves, as graft diff prints them
graft radar --json   # each row gains hunks: {verdict, grafts: [{graft, count, ranges}]}`}</Code>
          </>
        ),
      },
      {
        title: "Forecast a batch",
        body: (
          <>
            <p>
              Path and symbol overlaps are guesses; before integrating a batch,{" "}
              <code>graft radar --forecast a b c</code> merges that set onto the target's head in
              memory, in the order given, with the same line-then-Mergiraf merge integrate uses, and
              names every file that would conflict — between two grafts, or with Root if Root has
              moved. It needs no <code>[radar] test</code> or <code>graft trust</code>, writes
              nothing, and answers in about the time a plain scan takes.
            </p>
            <Code>{`graft radar --forecast            # every live graft, by name
graft radar --forecast a b c      # this order
graft radar --forecast --json     # {target, order, conflicts, overlaps}`}</Code>
          </>
        ),
      },
    ],
  },
  {
    id: "integrate",
    title: "Integrate",
    group: "Concepts",
    summary: "Land finished grafts in Root through a tested queue, as plain git history.",
    art: "leaf3",
    sections: [
      {
        title: "The queue",
        body: (
          <>
            <p>
              <code>graft integrate</code> merges each graft onto the target's head in a scratch
              checkout (a line merge, then <a href="https://mergiraf.org">Mergiraf</a> when it is
              installed), runs the <code>[integrate] test</code> gate, and commits only if it passes.
              A failed gate returns the graft to Live with the output attached.
            </p>
            <Code>{`graft integrate auth api
graft queue
graft rebase billing`}</Code>
          </>
        ),
      },
      {
        title: "The test gate",
        body: (
          <>
            <p>
              The gate is <code>test</code> in the <code>[integrate]</code> table of{" "}
              <code>graft.toml</code>: nothing lands until it exits 0. With none set, grafts land
              untested and <code>graft integrate</code> says so and names the setting.{" "}
              <code>graft integrate --help</code> shows the same snippet.
            </p>
            <Code lang="toml">{`[integrate]
test = "cargo test -q"      # a failing run keeps the graft live
timeout_secs = 900`}</Code>
            <p>
              Commit the file, then approve the command once with <code>graft trust</code>;{" "}
              <code>graft integrate --test "cmd"</code> uses a gate for one call instead.
            </p>
          </>
        ),
      },
    ],
  },
  {
    id: "mcp",
    title: "MCP server",
    group: "Reference",
    summary: "Let Claude Code, Codex, Cursor and other agents drive Graft directly.",
    art: "graft",
    sections: [
      {
        title: "Serve Graft to agents",
        body: (
          <>
            <p>
              <code>graft mcp</code> serves Graft to any MCP client over stdio: agents create grafts,
              run commands in them, watch Radar and integrate. Destructive calls need{" "}
              <code>confirm: true</code>. Register the Root once with <code>graft init</code>, then
              point your client at it.
            </p>
          </>
        ),
      },
      {
        title: "Clients",
        body: (
          <>
            <p><b>Claude Code</b></p>
            <Code>{`claude mcp add graft -- graft mcp --root /path/to/repo`}</Code>
            <p><b>Codex</b>, in <code>~/.codex/config.toml</code></p>
            <Code lang="toml">{`[mcp_servers.graft]
command = "graft"
args = ["mcp", "--root", "/path/to/repo"]`}</Code>
            <p><b>Cursor</b>, in <code>.cursor/mcp.json</code></p>
            <Code lang="json">{`{ "mcpServers": { "graft": { "command": "graft", "args": ["mcp", "--root", "/path/to/repo"] } } }`}</Code>
          </>
        ),
      },
    ],
  },
  {
    id: "brand",
    title: "Brand guidelines",
    group: "Brand",
    summary: "The mark, colour, dithered trees, posters, type and illustrations that make Graft look like Graft.",
    art: "graft",
    sections: BRAND_SECTIONS,
  },
];
