-- My machines: a user's own computers (any mix of Macs and Windows PCs signed in to the
-- same account) list their live agent sessions to each other, and their agents can ask a
-- read-only copy of one or message one. Scoped to the user, not a team. Like team
-- sessions, questions and answers are held only until they are delivered and read.
CREATE TABLE IF NOT EXISTS my_live_sessions (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    device_id TEXT NOT NULL,
    session_key TEXT NOT NULL,
    public_id TEXT NOT NULL,
    machine TEXT NOT NULL,
    agent TEXT NOT NULL,
    title TEXT,
    project TEXT,
    branch TEXT,
    status TEXT NOT NULL,
    can_ask INTEGER NOT NULL DEFAULT 0 CHECK (can_ask IN (0, 1)),
    reported_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, device_id, session_key)
);
CREATE INDEX IF NOT EXISTS idx_my_live_sessions_public ON my_live_sessions(user_id, public_id);

CREATE TABLE IF NOT EXISTS my_session_requests (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    from_device_id TEXT NOT NULL,
    from_machine TEXT NOT NULL,
    to_device_id TEXT NOT NULL,
    session_key TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('ask', 'message')),
    body TEXT NOT NULL,
    effort TEXT,
    status TEXT NOT NULL CHECK (status IN ('pending', 'claimed', 'answered', 'failed')),
    answer TEXT,
    error TEXT,
    created_at INTEGER NOT NULL,
    claimed_at INTEGER,
    finished_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_my_session_requests_inbox ON my_session_requests(user_id, to_device_id, status);
CREATE INDEX IF NOT EXISTS idx_my_session_requests_from ON my_session_requests(user_id, from_device_id, status);
