# 0086: `graft ls` outside every Root is a listing of the Roots, not a failure
Status: accepted

## Context

A field report (MONI-1, on graft 0.4.0) ran `graft ls` from `/Users/admin`,
outside every Root, with 14 Roots registered under that directory. It printed
nothing on stdout, exited 1, and put the whole useful answer on stderr
(`not in a git repository and holds 14 registered Roots:` plus the list). With
`--json` it refused before serialising, so the flag that exists for scripts
answered with no JSON at all.

`graft doctor` already reports the same registry from any directory and exits
0, so one binary had two conventions for "tell me what is on this machine". A
script cannot tell the difference between `graft ls` refusing because the
directory is not a Root and `graft ls` failing, and `graft ls` refusing is not
an error: there are no grafts to list wherever there is no Root.

Three directory states reach this: in no repository at all, in a directory
that holds several Roots below it (`AmbiguousRoot`), and in a git repository
that was never registered (`NotRegistered`).

## Options considered

**A. Keep refusing outside a Root.** The message is informative and the exit
code is arguably right for "you are in the wrong place". But it leaves the
`ls`/`doctor` mismatch, and it makes every script wrap `graft ls` in a
fallback that parses stderr.

**B. Refuse only when a repository is present (the `NotRegistered` state) and
list the Roots otherwise.** Defensible on the grounds that a repository is a
workspace candidate; but it keeps two rules for one command and makes the
exit code depend on a detail the caller cannot see.

**C. List the Roots in all three states, and succeed.** One rule: `graft ls`
lists grafts when it is in a Root, and the Roots when it is not. The state
that applies is explained on stderr, which is where context belongs; stdout
stays parseable.

## Decision

C.

1. `graft ls` outside every Root prints the Roots registered under
   `$GRAFT_HOME`: `ROOT` and `SCHEMA` columns, or with `--json`
   `{roots: [{id, path, schema_version, supported_schema_version, standing,
   written_by, written_at, error, database}], version}`. No `grafts` key, so a
   consumer can tell which question was answered.
2. The exit code is 0. An empty registry is a successful listing of no Roots,
   as an empty Root is a successful listing of no grafts.
3. Where the command ran and what would make the directory a Root go to
   stderr: the note `not inside a Root; listing the N Roots registered on this
   machine`, then the same hint the refusal used to carry (`graft init`,
   `graft adopt`, or `--root` for several Roots below).
4. Each Root's database is read without opening it (`inspect_roots`, ADR
   0079), exactly as `graft doctor` does: listing Roots migrates none of them,
   and a Root written by a newer graft still appears, marked `standing: newer`.
5. Nothing but `graft ls` changes. Every other command still refuses with the
   state it is in and its one next step (GRAF-54, #164).

## Consequences

- A script may rely on `graft ls` exiting 0 from any directory and on
  `--json` always printing one JSON object; it distinguishes a Root's grafts
  from the machine's Roots by the `grafts` and `roots` keys.
- The "not a Root" hint for a checkout that shares history with a Root now
  says what `graft init` would create (its own Root, whose grafts can never
  land in the Root it shares history with) and names `graft adopt` only for
  the checkout that reads that Root's object store, because `graft adopt`
  refuses a clone with its own object store and says so.
- The Roots listing does not count grafts per Root: that needs opening each
  database, which this deliberately avoids. `graft doctor` accounts for space
  per Root and per graft.
