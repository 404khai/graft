-- Graft metadata schema, version 11: adopted working trees.
--
-- Never edit this file once released: add a new migration instead. See
-- docs/on-disk-format.md and ADR 0051.

-- An adopted graft's working tree, which `graft adopt` registered where it
-- already was, instead of under $GRAFT_HOME/roots/<id>/mounts/. NULL for a
-- graft whose working tree graft created. BLOB, like roots.path, so any
-- path the filesystem accepts round-trips.
ALTER TABLE grafts ADD COLUMN workdir BLOB
    CHECK (workdir IS NULL OR length(workdir) BETWEEN 1 AND 4096);
