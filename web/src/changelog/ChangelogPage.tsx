import { Fragment, useEffect, useState } from "react";
import { Flora, type FloraKind } from "../components/Flora";
import { Footer } from "../components/Footer";
import { GraftLogo } from "../components/GraftLogo";
import { Nav } from "../components/Nav";
import "../styles.css";
import "./changelog.css";

const PR = "https://github.com/404khai/graft/pull/";

type Entry = {
  /** the release that shipped it */
  release: string;
  date: string; // ISO
  title: string;
  tag: "Feature" | "Performance" | "Platform" | "Foundation";
  lede: string;
  /** `by` credits a contributor by GitHub login. */
  items: { title: string; body: string; pr: number; by?: string }[];
  art?: FloraKind;
};

/** Newest first. Dates are when each release was tagged. */
const RELEASES = [
  { version: "0.5.0", date: "2026-12-25" },
  { version: "0.4.0", date: "2026-12-16" },
  { version: "0.3.0", date: "2026-12-16" },
  { version: "0.2.1", date: "2026-11-29" },
  { version: "0.2.0", date: "2026-11-19" },
  { version: "0.1.1", date: "2026-11-15" },
  { version: "0.1.0", date: "2026-11-14" },
];

// From the merged PRs on main.
const ENTRIES: Entry[] = [
  {
    release: "0.5.0",
    date: "2026-12-25",
    title: "A loop an agent can run without a shell",
    tag: "Feature",
    lede: "MCP gains the three calls a Captain repeats — baseline, compare, land — plus materialize and ports. A refusal tells you what state it is in, and what to run next.",
    items: [
      { title: "graft_ref, graft_compare, graft_land over MCP", body: "An orchestrating agent gets a pristine baseline, the verdict on a failure and the landing over MCP instead of shelling out, with the CLI's safety checks, coded refusals whose hints name MCP arguments, and confirm always required for push.", pr: 172 },
      { title: "Ten more tools over MCP", body: "graft_root, graft_env, graft_log, graft_claim, graft_claims, graft_queue, graft_rebase, graft_import, graft_trust and graft_gc join the server, and existing tools carry the new fields: savings, copy cost, land target and its source, last use, space, claim scope and dry_run. A test fails when a CLI command has neither an MCP tool nor a written reason to stay CLI-only.", pr: 178 },
      { title: "A verdict is a successful call", body: "graft_compare returns {verdict, graft, ref, only_graft, only_ref, normalised} and treats yours or different as success; graft_land reports the failing request's code such as root_not_clean or conflict rather than the CLI's coarse landing_failed.", pr: 172 },
      { title: "Claims cover directories", body: "A claim keeps a scope: a claim on a directory covers every path at or under it, including files created later, and graft claim and graft claims say which was recorded. A new file under another graft's directory claim is refused as it is created, leaving no empty placeholder.", pr: 177 },
      { title: "On-disk format 26, schema v14", body: "The on-disk format moves from 25 to 26 and schema from v13 to v14 with claim scope. A 0.4.0 Root migrates itself on first use, one way; an older graft meeting a v14 Root refuses and names the version that wrote it.", pr: 177 },
    ],
    art: "branch",
  },
  {
    release: "0.5.0",
    date: "2026-12-25",
    title: "Every refusal names the state it is in",
    tag: "Feature",
    lede: "A command run in the wrong place says where you are and one next step. Radar warns past other Roots, prune can answer without deleting, and doctor accounts for the space a prune would free.",
    items: [
      { title: "The state, then the one next step", body: "A refusal outside a Root names the directory's state — in no repository, below several Roots, never registered — and one next step, on the CLI and over MCP. An unknown graft name in a Root with no grafts names graft new <name>.", pr: 164 },
      { title: "graft ls outside a Root lists the Roots", body: "graft ls from anywhere lists the Roots registered on this machine and exits 0, with ROOT and SCHEMA columns or --json {roots, version}. Where it ran goes to stderr, and no database is opened or migrated.", pr: 166 },
      { title: "Radar names Roots it did not search", body: "When another Root of the same repository exists, radar says so, naming each Root, its path and why it is there, and scopes its green line to this Root. --forecast carries the same warning.", pr: 175 },
      { title: "graft prune --dry-run", body: "Prune decides each named graft, or every graft with --all, through the same code as the real prune. It prints the decision, the facts of any refusal and the space pruning frees beside the bytes Root and the layer cache keep, and writes nothing.", pr: 168 },
      { title: "Space and last use, per graft", body: "graft doctor accounts for space per Root and per graft: occupied, freeing and shared bytes, largest first, with --no-space to skip it. graft ls gains BRANCH and LAST USE columns, and --json names the source of each.", pr: 165 },
    ],
    art: "leaf1",
  },
  {
    release: "0.5.0",
    date: "2026-12-25",
    title: "What a graft will cost before it costs you",
    tag: "Feature",
    lede: "Init shows a starter graft.toml and the cost of a copy, new warns before the tree is made, land names what chose its target, and a name that cannot be a graft name gets one that can.",
    items: [
      { title: "A starter graft.toml from graft init", body: "Init writes every table Graft reads as commented, with the detected radar test for the project type shown in place. An existing graft.toml is never touched, --no-template opts out, and init reports the filesystem and what a full copy of Root's HEAD costs on it.", pr: 173 },
      { title: "A copy is announced before it starts", body: "On a filesystem without reflinks, graft new probes the filesystem and sizes the base tree from the object store before creating anything, then prints the copy warning with its file and byte counts; --json carries copy {reason, files, bytes}, and a copying graft no longer attempts a reflink per file.", pr: 177 },
      { title: "Land names its target, ls names its saving", body: "graft land prints the target branch and what chose it — onto, [integrate] branch or Root's checked-out branch — with target_source in --json. graft ls adds a SAVES column: the share of a full copy the graft does not use, 0% included.", pr: 173 },
      { title: "A name that cannot be fixed gets a fix", body: "graft new release-v0.1.0 is refused with the valid slug release-v0-1-0 and one clause saying a dot becomes a hyphen; graft adopt names the --name to pass. Help and quickstart name materialize --branch --push as the command that finishes a graft.", pr: 177 },
      { title: "A layer lock held twice over", body: "A forked child could hold a layer key open, so a second build in the same process was sometimes refused or delayed. Keys are now held by a process registry as well as on disk, and install and remove refuse a lock taken for another key.", pr: 176 },
      { title: "A ref graft taken twice is one graft", body: "Two graft ref calls that cross leave one ref graft instead of one failing with already exists: the call that lost the insert race serves the graft the other made, and refuses name_taken only for a different graft.", pr: 174 },
    ],
    art: "leaf2",
  },
  {
    release: "0.5.0",
    date: "2026-12-25",
    title: "Why Graft, in plain terms",
    tag: "Platform",
    lede: "The home page features are one tab per capability with hand-drawn scenes, the original worktree grid and See Graft at work are restored, and the benchmark tables moved to their own page.",
    items: [
      { title: "The Why Graft showcase", body: "Six tabs — Root, delta, layers, radar, landing, confinement — each with a hand-drawn SVG scene that is prerendered, moves only while on screen, and renders complete under reduced motion. Tabs advance on a timer until the person shows interest once.", pr: 171 },
      { title: "[01] and See Graft at work restored", body: "The worktree feature grid and the See Graft at work band are back beneath the showcase, and the Root, Delta, Radar and Confinement scenes were redrawn as schematics on one square-cornered vocabulary.", pr: 171 },
      { title: "A page for the benchmarks", body: "The home page's results tables now live on /benchmarks, prerendered and built from one table definition each, so no number is typed twice. A check script fails when a cited run directory is missing or a table row is the wrong width.", pr: 167 },
      { title: "Stepped cards for the plain-terms section", body: "The four plain-terms points became wide stepped cards with dithered panels and real graft output, CSS only and no layout shift, before the showcase took the section's place.", pr: 169 },
      { title: "Mount time bounded by ratio", body: "The mount-time test compares a 200-file and a 10,000-file tree in one process and bounds their ratio with a stall guard, instead of failing an absolute one-second bound when a shared runner stalls.", pr: 163 },
    ],
    art: "graft",
  },
  {
    release: "0.4.0",
    date: "2026-12-16",
    title: "A baseline to blame, and an answer for every graft",
    tag: "Feature",
    lede: "Serve any revision read-only, run a command in both it and your graft to say whose failure it is, and ask the fleet which graft holds a port, which lines a sibling touched, or what a landing will actually write.",
    items: [
      { title: "graft ref", body: "graft ref <rev> serves a branch, tag or sha as a read-only graft keyed by its commit and prints the path on one line, so B=\"$(graft ref origin/main)\" composes. Every write is refused by the kernel and claim, run, bud, ring, materialize, import, rebase, integrate and land refuse it by name.", pr: 152 },
      { title: "graft compare", body: "graft compare <name> -- <cmd> runs a command in a graft and in a disposable writable copy of the ref graft, and reports one of five verdicts: pre-existing, yours, fixed, both pass, or different. Timings, paths, addresses, dates and test line numbers are normalised first.", pr: 152 },
      { title: "graft ports", body: "graft ports names the graft behind every listening TCP port, with the pid and command, and --json reports it per graft. graft ports --free prints the lowest port nothing holds, for PORT=\"$(graft ports --free)\" — a reading of this moment, not a reservation.", pr: 148 },
      { title: "Radar hunk detail", body: "Every path and symbol overlap now carries each graft's line ranges and a verdict — disjoint, overlaps, identical or binary — so two edits at line 247 and lines 14 and 200–215 read as no collision. --diff prints the hunks, --json adds them to each row.", pr: 149 },
      { title: "Landings that say what they wrote", body: "graft land, integrate and materialize report 12 paths (8 added, 3 modified, 1 deleted) from the diff the landing made in Root, and materialize --dry-run predicts that same set writing nothing at all.", pr: 150 },
      { title: "Names and Roots from anywhere", body: "path, status, diff, run, prune, materialize and import find a graft by name from any directory, refusing an ambiguous one until --root picks it; graft run --cwd starts a command in a monorepo subdirectory; and graft root and graft doctor report each Root's schema and the graft that wrote it.", pr: 151 },
      { title: "Prune refuses a graft in use", body: "graft prune names the pid, command and path of every process working inside a graft instead of deleting the files under a dev server, and --discard overrides it.", pr: 145 },
    ],
    art: "branch",
  },
  {
    release: "0.4.0",
    date: "2026-12-16",
    title: "Virtual graft writes 3× faster, and a second landing 30% faster",
    tag: "Performance",
    lede: "Writing 10 000 small files through a virtual graft was 40× the native cost and is now about 20×, and the landing every agent repeats no longer resets a checkout it already has.",
    items: [
      { title: "10 000 small writes: 16.75 s → 5.46 s", body: "Every written file opened a SQLite store and ran two queries to admit it. One connection now stays open and the claim view is re-read at most once per 512 writes, answered in memory. Median of five alternating rounds, no overlap; the op log and every durability guarantee are untouched, and two tests fail if anyone batches them.", pr: 139 },
      { title: "A second landing reuses the bay", body: "A landing records the commit its checkout holds, so the next one at the same head skips git reset --hard: 602–810 ms against 1053–1343 ms over seven alternating rounds. The first landing into a Root is unchanged.", pr: 137 },
      { title: "A comparison that flatters nothing", body: "The gate marks a create that installs a layer against one that does not as not like-for-like, instead of counting the largest loss in every report as a 4.84× cost nobody pays.", pr: 138 },
      { title: "Rounds that pay their own way", body: "The landing benchmark ran every repeat of one method before the next began, so the second method paid for the first one's footprint — 70–120 ms of a landing, enough to decide a close comparison the wrong way. Rounds now interleave and reverse each round.", pr: 136 },
    ],
    art: "leaf2",
  },
  {
    release: "0.4.0",
    date: "2026-12-16",
    title: "Fixes for reads that came back wrong",
    tag: "Feature",
    lede: "A build in a virtual graft could read a file that holds bytes as zero bytes long. That is fixed, along with pnpm purging a cloned tree and a sandbox denial going unreported.",
    items: [
      { title: "Listings answer from the delta", body: "A virtual graft's listing reported a file's attributes from the snapshot it was cut from rather than from its delta, so a Rust workspace built in four graft-fuse workspaces died in the link, in Exec format error on a binary it had just written, and in a zero-length memory map. Reproduced in 2 of every 3–4 rounds before the fix.", pr: 147 },
      { title: "pnpm trusts a cloned tree again", body: "A graft often lives on another volume from $HOME, where pnpm's recorded store and the store it resolves disagree and it purges the clone, aborting with ERR_PNPM_ABORTED_REMOVE_MODULES_DIR_NO_TTY. Runs name the store the marker names, without rewriting it, and graft doctor gained a deps line for each dependency tree.", pr: 153 },
      { title: "A refusal is named only once the log has caught up", body: "logd stores a kernel report seconds late, so a run whose write was refused was reported refusal-free 1 time in 12. The check now waits for the log to hold a denial made after the run, and says when the log could not see instead of reporting an empty list.", pr: 135 },
    ],
    art: "leaf1",
  },
  {
    release: "0.4.0",
    date: "2026-12-16",
    title: "One repository, one root, and a release that names what it ships",
    tag: "Platform",
    lede: "A repository registered from a moved checkout used to become a second Root with deltas that could never be integrated. It is now named, with a way out. Delivery gets the same treatment.",
    items: [
      { title: "graft forget, and second roots named", body: "graft root prints the repository's common directory and lists the Roots that share it; root, ls, status --json and a fresh init warn with the command that removes one; and graft forget deletes a Root's directory under $GRAFT_HOME, refusing while it holds an unpruned graft.", pr: 143 },
      { title: "A base that is not the default branch says so", body: "graft new names the ref, the commit and the distance when Root's HEAD is not the default branch's tip, and offers --from or new.from. The base ref is recorded and reported in graft new --json and graft ls --json.", pr: 144 },
      { title: "One run per push", body: "Bench, profile and release trigger on their label alone instead of running to be skipped on every push, and every workflow declares a concurrency group, so a superseded 340-minute benchmark run is replaced rather than stacked on. The NFS job moved to macos-15-intel, which started in 96 s where macos-latest was still queued 20 minutes later.", pr: 155 },
      { title: "Nothing waits forever on a macOS runner", body: "A rescue sweep every 15 minutes cancels a run whose macOS jobs have sat queued 30 minutes per attempt with every other job finished, and requeues only the never-started jobs, redoing no green Linux job.", pr: 154 },
      { title: "The release job cannot pass on a placeholder", body: "v0.3.0's draft landed under untagged-c06f7709a3f2568ff049 because the runner's shallow checkout had no tag ref. The job now checks out the full history, names the tag's commit with --target, and asserts a draft exists under the tag's own name.", pr: 133 },
    ],
    art: "graft",
  },
  {
    release: "0.3.0",
    date: "2026-12-16",
    title: "Land, adopt and reopen a graft",
    tag: "Feature",
    lede: "One command takes a graft onto the branch you have checked out and pushes it. Checkouts agents made by hand join the queue, and a landed graft can be opened again for a review round.",
    items: [
      { title: "graft land", body: "graft land integrates onto the branch Root has checked out, makes sure that branch holds the landing as a commit, and pushes it, reporting each step. --no-push stops before the network, --dry-run changes nothing.", pr: 112 },
      { title: "Adopt an existing checkout", body: "graft adopt registers a worktree, a copy or a clone an agent already made as a live graft, without moving or rewriting its files.", pr: 104 },
      { title: "Reopen a landed graft", body: "graft reopen returns a landed graft to live on the branch it landed on, so a review round lands on top of what already landed. Until then path, run and exec refuse it and status reports it as landed.", pr: 104 },
      { title: "Forecast a landing", body: "graft radar --forecast a b c replays the set onto the target's head in memory, in the order they would land, and names every file two of them would have to resolve by hand.", pr: 99 },
      { title: "A queue you can clear", body: "graft queue --prune removes the requests that can never run again, and integrate --allow-dirty lands while another thread's work sits in Root, as long as none of it is in the files being landed.", pr: 100 },
      { title: "Landings that say less that is wrong", body: "A conflict is reported only when the change really conflicts, a deletion loses to a change instead of stopping the queue and takes its sidecar files with it, and a landing that drops newer work names it.", pr: 102 },
      { title: "Gates and setup in a shell of their own", body: "The test gate, the resolver, Radar's checks, layer builds and blueprint setup run under bash when it is available, with a writable home and temp directory that never reach the commit.", pr: 103 },
    ],
    art: "branch",
  },
  {
    release: "0.3.0",
    date: "2026-12-16",
    title: "Faster to create and to land than a worktree",
    tag: "Performance",
    lede: "A 10 000-file tree creates in 297 ms where git worktree add takes 781 ms, and the landing every agent runs costs about half what it did.",
    items: [
      { title: "Create beats a worktree at 10 000 files and up", body: "On a 4-vCPU XFS volume: 10 000 files in 297 ms against 781 ms, and 5.5 MiB against 84.4 MiB of disk; 100 000 files in 4.20 s against 7.24 s. Without reflinks, copying at 100 000 files went 4.3 s → 2.4 s and is quicker than a worktree too.", pr: 118 },
      { title: "graft integrate ≈2× faster", body: "One landing checkout per Root, and everything else proportional to the change: 2.78 s → 1.52 s on the 10 000-file tree, a first landing in a fresh Root 4.31 s → 2.21 s, and a later landing 0.57 s.", pr: 115 },
      { title: "materialize writes objects, not a checkout", body: "graft materialize --branch --push writes only the changed blobs and their trees: 2.7 s → 0.37 s on the 10 000-file tree, quicker than git worktree add plus git add, commit and push.", pr: 116 },
      { title: "Virtual grafts read through Root", body: "Unchanged files are served from Root's working tree once they are proven to hold the base commit's bytes. rg 1 140 ms → 309 ms, ls -R 1 330 ms → 322 ms, a cold cargo build 3.86 s → 1.91 s on a 20 000-file tree.", pr: 110 },
    ],
    art: "leaf2",
  },
  {
    release: "0.3.0",
    date: "2026-12-16",
    title: "Fixes for work that was going missing",
    tag: "Feature",
    lede: "Three ways a write could disappear, a gate edit that did not land, and a prune that could have thrown work away.",
    items: [
      { title: "Lost writes", body: "A close that reached graftd while its write was still landing, a journal sync taking the handle a write was landing through, and a landing that read a graft before the NFS client wrote it back are all fixed.", pr: 114 },
      { title: "Gate edits always land", body: "A test gate's rewrite lands even when it restores the file's mtime, including on APFS, where git's own stat check skipped it.", pr: 129 },
      { title: "Prune refuses work it would discard", body: "graft prune names the files a landed graft's stale tree still holds and offers graft reopen, or --discard before anything is deleted.", pr: 113 },
      { title: "Files under changed attributes", body: "A graft and an integrate checkout no longer clone a file Root converted under different .gitattributes.", pr: 92 },
      { title: "Quiet on a closed pipe", body: "graft <cmd> | head exits with status 141 instead of reporting a broken pipe.", pr: 95 },
    ],
    art: "leaf1",
  },
  {
    release: "0.2.1",
    date: "2026-11-29",
    title: "Take a graft from command to pull request",
    tag: "Feature",
    lede: "Run a command in a graft without changing directories, publish the work as a branch, and prune the graft once the branch holds its contents.",
    items: [
      { title: "One-shot commands", body: "graft exec <name> -- <command> runs a command in an existing graft without changing directories or confining writes.", pr: 75 },
      { title: "Materialize, push, and prune", body: "graft materialize can write, append, and push a commit for review. graft prune recognizes work already saved on a branch.", pr: 84 },
      { title: "Denials on a successful exit", body: "graft run surfaces recorded sandbox denials even if the command exits successfully.", pr: 83 },
    ],
    art: "graft",
  },
  {
    release: "0.2.1",
    date: "2026-11-29",
    title: "Linux compatibility and safer integration",
    tag: "Platform",
    lede: "Prebuilt Linux binaries run on glibc 2.35 and newer. Integrate preserves commits and respects the target's Git filters.",
    items: [
      { title: "Linux binaries on Ubuntu 22.04", body: "Both Linux architectures are built against glibc 2.35 instead of requiring glibc 2.39.", pr: 70 },
      { title: "Published bases and private deltas", body: "Graft commands distinguish the most recent published base from each graft's private changes.", pr: 76 },
      { title: "Keep graft commits", body: "Integrate replays the graft's commits instead of flattening them by default.", pr: 77 },
      { title: "Clone ignored layer paths", body: "Graft creation honors --clone-ignored on layer paths and surfaces grafts that are still being created.", pr: 78 },
      { title: "Land with the target's Git filters", body: "Integrate applies the target's clean and smudge rules instead of landing the graft's smudged working files.", pr: 79 },
    ],
    art: "branch",
  },
  {
    release: "0.2.0",
    date: "2026-11-19",
    title: "Rings on reflink grafts, and ~/.graft on macOS",
    tag: "Feature",
    lede: "Rings and rewind now work on the default backend, and new macOS installs keep grafts at a path with no space in it.",
    items: [
      { title: "Rings on reflink grafts", body: "graft ring commits the working tree, tracked and untracked, under a per-worktree ref; graft rewind rings the current state as undo-<n> first. Ignored files such as build outputs and layers are never touched.", pr: 64 },
      { title: "~/.graft on macOS", body: "New installs use ~/.graft instead of ~/Library/Application Support/graft, so scripts and prompts no longer quote graft paths. An existing home stays where it is, and graft doctor says which default applies.", pr: 63 },
      { title: "Rereads in FUSE grafts ≈2× faster", body: "Read-only opens of files unchanged from the base keep the kernel's page cache. Reading a 20k-file tree again: 5.9 s → 3.1 s; rg 1.5–2.1 s → 1.2–1.4 s. A written file still drops it, so no reader sees stale data.", pr: 66 },
    ],
    art: "leaf1",
  },
  {
    release: "0.2.0",
    date: "2026-11-18",
    title: "Start agents inside their graft",
    tag: "Feature",
    lede: "From the Turborepo field report: one command to create a graft and start an agent in it, confined, and grafts every git tool can see.",
    items: [
      { title: "graft new <name> -- <command>", body: "Creates the graft, then runs the command in it through graft run, confined and with GRAFT_NAME set. graft run <name> with no command starts a confined shell.", pr: 61 },
      { title: "Grafts as git worktrees", body: "Opt in with [git] worktrees in config.toml and grafts are registered as git worktrees of Root, on their own graft-live/<name>/live branch, so editors and git clients list them. A confined run can write only its own branch.", pr: 39, by: "Kaloyanes" },
      { title: "Radar warns before landing", body: "graft integrate prints a warning for each overlap Radar has recorded with the grafts it lands. It does not block; --json and graft_integrate return them as radar.", pr: 62 },
      { title: "A starter graft.toml", body: "examples/rust-pnpm/ shares Cargo's target/ across grafts and installs a pnpm workspace offline from the shared store.", pr: 60 },
      { title: "No stale graftd after an upgrade", body: "An old graftd serving no mounts is restarted automatically. graft ring's help now says --list lists rings.", pr: 56 },
    ],
    art: "graft",
  },
  {
    release: "0.2.0",
    date: "2026-11-18",
    title: "A first git status in 1 s, and a steadier graftd",
    tag: "Performance",
    lede: "Fixes for the waits and flakes agents hit right after creating or restarting a graft.",
    items: [
      { title: "First git status in NFS grafts", body: "An NFS graft starts building its .git as soon as it is mounted. On a 10k-file repo the first git status after graft new went from 5.5 s to 1.15 s.", pr: 55 },
      { title: "One graftd at a time", body: "graft daemon stop now returns once graftd has exited, and a new graftd waits for a stopping one. This ends an intermittent \"not a git repository\" in remounted grafts.", pr: 65 },
    ],
    art: "leaf2",
  },
  {
    release: "0.2.0",
    date: "2026-11-17",
    title: "See inside Graft when something goes wrong",
    tag: "Feature",
    lede: "Diagnostics for bug reports, each also available to agents over MCP.",
    items: [
      { title: "graft doctor --report", body: "One JSON file with doctor's findings, config, each Root's schema and integrity, graftd's log tail and recent crash files, with secrets redacted. graft_doctor hands an agent its path.", pr: 48 },
      { title: "graft fsck", body: "Read-only checks that each virtual graft's op log replays to its delta, that blobs exist and match their hashes, and that layers and mounts are in order.", pr: 50 },
      { title: "graft stats", body: "Counts and latencies for every FUSE and NFS request, and content-cache hits, from graftd. Also graft_stats.", pr: 51 },
      { title: "Request ids", body: "Every command and MCP call carries a request id into graftd's log, which now rotates at 8 MiB.", pr: 49 },
      { title: "Opt-in telemetry", body: "Off unless you run graft telemetry on, and sent only to an endpoint you configure: one anonymous count per command. DO_NOT_TRACK turns it off.", pr: 52 },
    ],
    art: "branch",
  },
  {
    release: "0.2.0",
    date: "2026-11-16",
    title: "Fixes from the Astrid field report",
    tag: "Feature",
    lede: "An agent built a large Rust and Swift project in grafts over MCP. These are the changes it asked for.",
    items: [
      { title: "graft_init and graft_path", body: "graft mcp starts in any git repository, and an agent can register the Root itself and ask for a graft's path.", pr: 42 },
      { title: "Integrate to a new branch, with your own gate", body: "--create-branch creates a missing target; --test COMMAND gates just this call, with no commit to graft.toml first.", pr: 43 },
      { title: "Clone Root's build outputs", body: "graft new --clone-ignored target,web/node_modules reflinks ignored directories from Root into a new graft, with no build.", pr: 45 },
      { title: "List and prune in milliseconds", body: "graft ls measures disk on 8 threads (or not at all with --no-disk), and prune frees the name at once and deletes in the background: 0.45 s → 0.01 s with a 1.9 GB target/.", pr: 44 },
      { title: "Refused writes named", body: "A failed graft run on macOS names the paths the sandbox refused; --dev-caches makes toolchain caches writable for the run.", pr: 46 },
      { title: "Modes that match git checkout", body: "Files in virtual grafts follow the umask, so ls -l matches Root under umask 002.", pr: 41 },
    ],
    art: "leaf3",
  },
  {
    release: "0.1.1",
    date: "2026-11-15",
    title: "Every MCP tool answers in JSON",
    tag: "Feature",
    lede: "After the first complete agent session over MCP, every safety check held. These changes make every result machine-readable.",
    items: [
      { title: "Exit codes from graft_run", body: "Each run returns exit_code, signal, stdout, stderr, duration_ms and timed_out, with stdout and stderr kept apart.", pr: 35 },
      { title: "Specific refusal codes", body: "work_would_be_lost, checkout_would_fall_behind and a code for each integrate request, with hints that name MCP parameters.", pr: 35 },
      { title: "Dry runs that predict", body: "A dry run now applies the checked-out-branch rule, so a passing dry run means the real one will land.", pr: 35 },
      { title: "Results that name the Root", body: "graft_list, graft_status and the server instructions say which Root and version they serve.", pr: 35 },
      { title: "Plans that drop nothing", body: "graft_plan expands directories into their files and lists what it could not place yet, such as new files.", pr: 35 },
    ],
    art: "leaf1",
  },
  {
    release: "0.1.1",
    date: "2026-11-15",
    title: "Clearer answers for agents over MCP",
    tag: "Feature",
    lede: "From the first agent session driving Graft over MCP: failures an agent can act on, and every tool answering in JSON.",
    items: [
      { title: "Coded errors", body: "A failed call returns {code, message, hint, output}, with codes like not_found, layer_build_failed and confirm_required, so agents don't parse English.", pr: 34 },
      { title: "Hints in MCP terms", body: "Next steps name MCP tools (graft_list, graft_new), not CLI commands an agent can't run.", pr: 34 },
      { title: "graft_rewind", body: "Rings made with graft_ring can now be restored over MCP, and every rewind can itself be undone.", pr: 34 },
      { title: "JSON everywhere", body: "graft_list and graft_status return JSON, like plan and radar; graft ls --json and graft status --json do the same on the CLI.", pr: 34 },
      { title: "No stray daemon", body: "A virtual graft that fails to create no longer leaves graftd running.", pr: 34 },
    ],
    art: "graft",
  },
  {
    release: "0.1.1",
    date: "2026-11-14",
    title: "Faster landing and NFS builds on macOS",
    tag: "Performance",
    lede: "Fixes from a real benchmark against git worktrees on an Apple M3, with every correctness suite unchanged.",
    items: [
      { title: "graft integrate ≈2.6× faster", body: "One scratch checkout serves the whole queue when no test gate or resolver runs, and layers are cloned only when one does: 4 grafts land in 1.6 s instead of 4.3 s.", pr: 33 },
      { title: "tsc in NFS grafts ≈30% faster", body: "Overwrites are journaled once with no copy-up, and macOS no longer retries AppleDouble files: 18.8 s instead of 27.4 s, measured side by side.", pr: 33 },
      { title: "Quieter graft new", body: "A layer build prints one line and keeps its output in a log; --verbose streams it, and a failed build shows it.", pr: 33 },
      { title: "Clearer integrate and doctor", body: "graft integrate says when no test gate ran, and graft doctor explains how to quote graft paths that contain a space.", pr: 33 },
      { title: "Reflink grafts match worktrees", body: "The reported 5–10× gap inside reflink grafts on macOS did not reproduce in interleaved runs: git, rg, find and tsc are within noise of a worktree.", pr: 33 },
    ],
    art: "leaf2",
  },
  {
    release: "0.1.0",
    date: "2026-11-12",
    title: "Agents drive Graft over MCP",
    tag: "Feature",
    lede: "graft mcp serves the whole graft lifecycle to Claude Code, Codex, Cursor and any other MCP client over stdio.",
    items: [
      { title: "Lifecycle tools", body: "Agents create grafts, run commands in them, watch Radar, integrate and prune, with no human at the terminal.", pr: 27 },
      { title: "Confirmation for destructive calls", body: "Forced prunes and integrating into Root refuse to run without confirm: true.", pr: 27 },
    ],
    art: "graft",
  },
  {
    release: "0.1.0",
    date: "2026-11-11",
    title: "Scheduler: split work so agents rarely collide",
    tag: "Feature",
    lede: "graft plan reads a task, partitions it along the code's dependency graph and creates grafts that hold claims on their files.",
    items: [
      { title: "Plans by dependency cohesion", body: "Tightly coupled files stay in one node; changes to shared hub files go first, in a contract node.", pr: 26 },
      { title: "Claims", body: "A graft that writes into another graft's claims is refused, and the holder is named.", pr: 26 },
    ],
    art: "branch",
  },
  {
    release: "0.1.0",
    date: "2026-11-07",
    title: "Integrate, Radar, Blueprints and sandboxed runs",
    tag: "Feature",
    lede: "Everything a worktree leaves to you, in one week: a private runtime per graft, live overlap detection, confinement and a tested merge queue.",
    items: [
      { title: "Integrate", body: "Land grafts into Root through a queue: rebase, structural merge with Mergiraf, a test gate, then a plain git commit.", pr: 25 },
      { title: "Radar", body: "Path, symbol and behaviour-level overlaps across live grafts, driven by the op log.", pr: 24 },
      { title: "Blueprints", body: "Ports, Postgres databases, Docker volumes and .env per graft, declared in graft.toml.", pr: 23 },
      { title: "graft run", body: "Confine an agent to its graft: Landlock on Linux, Seatbelt on macOS.", pr: 22 },
      { title: "Bud, Ring and Rewind", body: "Fork, checkpoint and rewind virtual grafts as metadata operations.", pr: 21 },
    ],
    art: "leaf1",
  },
  {
    release: "0.1.0",
    date: "2026-11-06",
    title: "Faster reflink grafts",
    tag: "Performance",
    lede: "Two cuts to graft new on large trees, with every correctness suite unchanged.",
    items: [
      { title: "Cache tree in every graft index", body: "Grafts get the cache tree a worktree index has, so git status skips unchanged directories.", pr: 19 },
      { title: "Parallel layer cloning", body: "Layer trees such as node_modules are cloned on several threads.", pr: 16 },
    ],
  },
  {
    release: "0.1.0",
    date: "2026-11-05",
    title: "Virtual grafts on macOS",
    tag: "Platform",
    lede: "An NFS loopback backend brings virtual grafts to macOS with no kernel or system extension.",
    items: [
      { title: "NFS backend", body: "The same FsBackend trait, delta store and op log as FUSE on Linux.", pr: 10 },
      { title: "Create in milliseconds", body: "On the 200k-file fixture, 4 NFS grafts create in 49 ms where 4 worktrees take 24 s.", pr: 10 },
    ],
    art: "leaf2",
  },
  {
    release: "0.1.0",
    date: "2026-11-04",
    title: "Grafts accept writes",
    tag: "Feature",
    lede: "Writes in a virtual graft are copied up into a content-addressed delta and journaled in an append-only op log.",
    items: [
      { title: "Delta and op log", body: "Replaying the op log reproduces the delta exactly, and a kill -9 of graftd loses at most the in-flight write.", pr: 9 },
      { title: "status, diff and log from the delta", body: "No tree scans: graft status matches git status, read straight from the delta.", pr: 9 },
    ],
  },
  {
    release: "0.1.0",
    date: "2026-11-03",
    title: "Lazy virtual grafts on Linux",
    tag: "Platform",
    lede: "graftd mounts grafts over FUSE and serves files on demand from Root's git object store.",
    items: [
      { title: "graftd", body: "A daemon that owns mounts, speaks JSON-RPC over a Unix socket and remounts on restart.", pr: 7 },
      { title: "Constant-time create", body: "Creating a graft writes metadata only, whatever the size of the repo.", pr: 7 },
    ],
    art: "leaf3",
  },
  {
    release: "0.1.0",
    date: "2026-11-01",
    title: "A benchmark against worktrees",
    tag: "Foundation",
    lede: "One command measures create time, disk, time to first passing test and prune time for grafts, worktrees and clones.",
    items: [{ title: "bench/", body: "Three fixtures from 1k to 200k files and 1 to 16 agents, with CSV and Markdown results.", pr: 6 }],
  },
  {
    release: "0.1.0",
    date: "2026-10-31",
    title: "The first grafts",
    tag: "Foundation",
    lede: "Graft goes from an empty workspace to reflink grafts with shared dependency layers in a day.",
    items: [
      { title: "Layer cache", body: "node_modules and friends are built once per lockfile and reflinked into every graft.", pr: 5 },
      { title: "Reflink grafts", body: "graft new, ls, path, status, diff and prune, with unchanged files sharing disk blocks with Root.", pr: 3 },
      { title: "Root registry", body: "graft init registers a repository; graft records live in a per-Root SQLite store.", pr: 2 },
      { title: "Workspace and CLI", body: "Crates, lint policy, CI on Linux and macOS, and graft doctor.", pr: 1 },
    ],
    art: "tree",
  },
];

const fmt = (iso: string, opts: Intl.DateTimeFormatOptions) =>
  new Date(`${iso}T12:00:00Z`).toLocaleDateString("en-US", { ...opts, timeZone: "UTC" });
const monthKey = (iso: string) => iso.slice(0, 7);
const releaseId = (v: string) => `v${v.replaceAll(".", "-")}`;
const MONTHS = [...new Set(ENTRIES.map((e) => monthKey(e.date)))];

export function Changelog() {
  const [month, setMonth] = useState(MONTHS[0]);
  useEffect(() => {
    const onScroll = () => {
      let current = MONTHS[0];
      for (const el of document.querySelectorAll<HTMLElement>("[data-month]")) {
        if (el.getBoundingClientRect().top < window.innerHeight * 0.3) current = el.dataset.month!;
      }
      setMonth(current);
    };
    onScroll();
    window.addEventListener("scroll", onScroll, { passive: true });
    return () => window.removeEventListener("scroll", onScroll);
  }, []);

  return (
    <div className="rails">
      <Nav current="Changelog" />
      <header className="cl-head">
        <div className="cl-head-art" aria-hidden="true">
          <GraftLogo className="cl-head-logo" title="" />
          <Flora kind="leaf1" className="cl-h-leaf1" style={{ "--r": "-30deg" }} />
          <Flora kind="leaf2" className="cl-h-leaf2" style={{ "--r": "160deg", "--d": "-3s" }} />
        </div>
        <div className="cl-head-copy">
          <h1>What's new?</h1>
          <p>Everything that has landed in Graft, newest first.</p>
        </div>
        <Flora kind="tree" className="cl-h-tree" />
      </header>

      <div className="cl-body">
        <nav className="cl-months" aria-label="Months">
          <b>2026</b>
          {MONTHS.map((m) => (
            <a key={m} href={`#${m}`} aria-current={m === month ? "true" : undefined}>
              <i />
              {fmt(`${m}-01`, { month: "long" })}
            </a>
          ))}
          <b className="cl-releases-head">Releases</b>
          {RELEASES.map((r) => (
            <a key={r.version} href={`#${releaseId(r.version)}`}>
              <i />
              {r.version}
            </a>
          ))}
        </nav>

        <main className="cl-entries">
          {ENTRIES.map((e, i) => {
            const firstOfMonth = ENTRIES.findIndex((x) => monthKey(x.date) === monthKey(e.date)) === i;
            const release = ENTRIES.findIndex((x) => x.release === e.release) === i
              ? RELEASES.find((r) => r.version === e.release)
              : undefined;
            // Entries from the same day share one date and no divider.
            const sameDay = i > 0 && ENTRIES[i - 1].date === e.date;
            const continues = ENTRIES[i + 1]?.date === e.date;
            const cls = ["cl-entry", sameDay && "same-day", continues && "continues"]
              .filter(Boolean)
              .join(" ");
            return (
              <Fragment key={e.title}>
              {release && (
                <div className="cl-release" id={releaseId(release.version)}>
                  <h2>Graft {release.version}</h2>
                  <span>Released {fmt(release.date, { month: "long", day: "numeric", year: "numeric" })}</span>
                </div>
              )}
              <article
                className={cls}
                id={firstOfMonth ? monthKey(e.date) : undefined}
                data-month={firstOfMonth ? monthKey(e.date) : undefined}
              >
                {e.art && (
                  <Flora
                    kind={e.art === "graft" ? "leaf3" : e.art}
                    className={`cl-peek ${i % 2 ? "left" : "right"}`}
                    style={{ "--r": i % 2 ? "24deg" : "-24deg", "--d": `-${i}s` }}
                  />
                )}
                {!sameDay && (
                  <time dateTime={e.date}>{fmt(e.date, { month: "long", day: "numeric", year: "numeric" })}</time>
                )}
                <h2>{e.title}</h2>
                <span className={`cl-tag tag-${e.tag.toLowerCase()}`}>{e.tag}</span>
                <span className="cl-tag tag-release">{e.release}</span>
                <p className="cl-lede">{e.lede}</p>
                <div className="cl-items">
                  {e.items.map((it) => (
                    <div key={it.title} className="cl-item">
                      <h3>{it.title}</h3>
                      <p>{it.body}</p>
                      <p className="cl-shipped">
                        <a href={`${PR}${it.pr}`}>Shipped in <span>#{it.pr}</span></a>
                        {it.by && <> by <a href={`https://github.com/${it.by}`}><span>{it.by}</span></a></>}
                      </p>
                    </div>
                  ))}
                </div>
              </article>
              </Fragment>
            );
          })}
        </main>
      </div>
      <Footer />
    </div>
  );
}
