-- State of the e-mail bridge. One database for the bridge, not shared with other services.

CREATE TABLE logins (
    login_id     TEXT PRIMARY KEY,
    owner        TEXT NOT NULL,
    address      TEXT NOT NULL,
    display_name TEXT,
    imap         JSONB NOT NULL,
    smtp         JSONB NOT NULL,
    auth_kind    TEXT NOT NULL,
    secret       BYTEA NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX logins_owner ON logins (owner);

-- One row per key that leads to a room: the thread key, plus aliases after thread merges.
CREATE TABLE rooms (
    login_id TEXT NOT NULL,
    conv_key TEXT NOT NULL,
    room_id  TEXT NOT NULL,
    subject  TEXT NOT NULL,
    PRIMARY KEY (login_id, conv_key)
);
CREATE INDEX rooms_room ON rooms (room_id);

CREATE TABLE messages (
    login_id   TEXT NOT NULL,
    message_id TEXT NOT NULL,
    room_id    TEXT NOT NULL,
    event_id   TEXT NOT NULL,
    incoming   BOOLEAN NOT NULL,
    meta       JSONB NOT NULL,
    seq        BIGINT GENERATED ALWAYS AS IDENTITY,
    PRIMARY KEY (login_id, message_id)
);
CREATE INDEX messages_event ON messages (room_id, event_id);
CREATE INDEX messages_room_seq ON messages (room_id, seq);

CREATE TABLE handled_events (
    event_id   TEXT PRIMARY KEY,
    handled_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
