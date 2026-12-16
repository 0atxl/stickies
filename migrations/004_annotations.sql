-- Keep the four original marks readable by schema 4 clients.
ALTER TABLE notes ADD COLUMN annotations TEXT NOT NULL DEFAULT '[]';

-- An older client can edit the body without updating annotation offsets.
-- Current saves clear the column first and write the new spans in the same transaction.
CREATE TRIGGER clear_stale_annotations AFTER UPDATE OF body ON notes
WHEN NEW.body <> OLD.body AND NEW.annotations <> '[]'
BEGIN
    UPDATE notes SET annotations = '[]' WHERE id = NEW.id;
END;
