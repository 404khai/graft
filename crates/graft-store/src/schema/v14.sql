-- Graft metadata schema, version 14: claim scope (ADR 0090).
--
-- Never edit this file once released: add a new migration instead. See
-- docs/on-disk-format.md and ADR 0090.

-- What one claim reaches: 'file' covers the path (or one symbol in it) and
-- nothing else; 'prefix' covers every file at or under the path, including
-- files created after the claim was made. Every claim recorded before this
-- column existed meant exactly one file, which is the default.
ALTER TABLE claims ADD COLUMN scope TEXT NOT NULL DEFAULT 'file'
    CHECK (scope IN ('file', 'prefix'));
