-- Analysis of the games folder: games found on disk, folders that disappeared.
-- origin: 'installed' by GameDweller, or 'scan' (found in the games folder, never tested).
-- missing: the folder was not found during the last analysis (the game is kept).
ALTER TABLE installations ADD COLUMN origin TEXT NOT NULL DEFAULT 'installed'
    CHECK (origin IN ('installed', 'scan'));
ALTER TABLE installations ADD COLUMN missing INTEGER NOT NULL DEFAULT 0;
