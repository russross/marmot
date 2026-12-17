CREATE TABLE IF NOT EXISTS dependent_session (
    token_hash BLOB PRIMARY KEY CHECK(length(token_hash)=32),
    parent BLOB NOT NULL REFERENCES login_session(token_hash) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    administrator INTEGER NOT NULL CHECK(administrator IN (0,1)),
    restricted INTEGER NOT NULL CHECK(restricted IN (0,1)),
    CHECK(NOT (administrator AND restricted))
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS dependent_parent ON dependent_session(parent);
CREATE TABLE IF NOT EXISTS dependent_grant (
    session BLOB NOT NULL REFERENCES dependent_session(token_hash) ON DELETE CASCADE,
    grant_name TEXT NOT NULL REFERENCES scheduling_grant(name) ON UPDATE CASCADE ON DELETE CASCADE,
    PRIMARY KEY(session,grant_name)
) STRICT, WITHOUT ROWID;
