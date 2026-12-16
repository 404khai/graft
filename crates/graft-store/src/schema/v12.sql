-- Graft metadata schema, version 12: the ref each graft was based on.
--
-- Never edit this file once released: add a new migration instead. See
-- docs/on-disk-format.md and ADR 0073.

-- What `graft new` was told to base the graft on, as written: the branch
-- Root's HEAD was on, the `--from` ref, or `[new] from` in config.toml
-- (ADR 0073). NULL for grafts recorded before this version, and for a graft
-- whose base a rebase moved, since the ref no longer names its base.
ALTER TABLE grafts ADD COLUMN base_ref TEXT
    CHECK (base_ref IS NULL OR length(base_ref) BETWEEN 1 AND 255);
