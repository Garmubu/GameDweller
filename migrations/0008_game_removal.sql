-- What an incomplete removal of a game from the computer left (JSON: files that could not
-- be deleted, torrents still in the client). Empty when the game is not being removed.
ALTER TABLE games ADD COLUMN removal TEXT;
