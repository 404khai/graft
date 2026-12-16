-- Graft metadata schema, version 12: ref grafts (ADR 0073).
--
-- Never edit this file once released: add a new migration instead. See
-- docs/on-disk-format.md and ADR 0073.

-- What a workspace exists for: an agent's own work ('graft'), or a
-- read-only view of one resolved revision ('ref'). A ref graft holds no
-- delta, claims nothing, and never counts as a live graft.
ALTER TABLE grafts ADD COLUMN kind TEXT NOT NULL DEFAULT 'graft'
    CHECK (kind IN ('graft', 'ref'));

-- The revision a ref graft serves, as it was typed (`origin/main`, a tag, a
-- sha). Informative: the identity of a ref graft is its base_commit, and
-- the graft re-resolves the name on the next `graft ref`. NULL for a graft.
ALTER TABLE grafts ADD COLUMN ref TEXT
    CHECK (ref IS NULL OR length(ref) BETWEEN 1 AND 1024);

-- Git-ignored directories of Root's working tree that a ref graft serves
-- read-only (the `--clone-ignored` of `graft ref`): their repository-
-- relative paths, in order, NUL-separated in one BLOB like roots.path, so
-- any path the filesystem accepts round-trips. NULL when there are none.
ALTER TABLE grafts ADD COLUMN overlays BLOB
    CHECK (overlays IS NULL OR length(overlays) BETWEEN 1 AND 65536);
