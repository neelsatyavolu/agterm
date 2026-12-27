-- Sign in with Xanom, and connecting your own computers without a pairing code.
-- SQLite can't change a CHECK in place, so the two tables that gain a value are rebuilt.
CREATE TABLE identities_new (
    provider          TEXT NOT NULL CHECK (provider IN ('github', 'google', 'xanom')),
    provider_user_id  TEXT NOT NULL,
    user_id           TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at        TEXT NOT NULL,
    -- Verified by the provider, as of the last sign-in with it.
    email             TEXT,
    PRIMARY KEY (provider, provider_user_id)
);
INSERT INTO identities_new
    SELECT i.provider, i.provider_user_id, i.user_id, i.created_at, u.email FROM identities i LEFT JOIN users u ON u.id = i.user_id;
DROP TABLE identities;
ALTER TABLE identities_new RENAME TO identities;
CREATE INDEX IF NOT EXISTS idx_identities_user ON identities(user_id);
CREATE INDEX IF NOT EXISTS idx_identities_email ON identities(email COLLATE NOCASE);

CREATE TABLE my_session_requests_new (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    from_device_id TEXT NOT NULL,
    from_machine TEXT NOT NULL,
    to_device_id TEXT NOT NULL,
    session_key TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('ask', 'message', 'link')),
    body TEXT NOT NULL,
    effort TEXT,
    status TEXT NOT NULL CHECK (status IN ('pending', 'claimed', 'answered', 'failed')),
    answer TEXT,
    error TEXT,
    created_at INTEGER NOT NULL,
    claimed_at INTEGER,
    finished_at INTEGER
);
INSERT INTO my_session_requests_new
    SELECT id, user_id, from_device_id, from_machine, to_device_id, session_key, kind, body, effort,
           status, answer, error, created_at, claimed_at, finished_at FROM my_session_requests;
DROP TABLE my_session_requests;
ALTER TABLE my_session_requests_new RENAME TO my_session_requests;
CREATE INDEX IF NOT EXISTS idx_my_session_requests_inbox ON my_session_requests(user_id, to_device_id, status);
CREATE INDEX IF NOT EXISTS idx_my_session_requests_from ON my_session_requests(user_id, from_device_id, status);

-- A user's computers that can be asked to connect (docs/my-machines.md).
CREATE TABLE IF NOT EXISTS my_computers (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    device_id TEXT NOT NULL,
    public_id TEXT NOT NULL,
    system TEXT NOT NULL CHECK (system IN ('mac', 'windows')),
    reported_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, device_id)
);
