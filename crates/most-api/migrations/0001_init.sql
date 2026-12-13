-- Most API: accounts, device sessions, connections, events.
-- All timestamps are milliseconds since the Unix epoch (bigint), same as `TimestampMs`.

create table users (
    id            text primary key,
    email         text not null unique,
    password_hash text not null,
    plan          text not null default 'free' check (plan in ('free', 'business')),
    created_at_ms bigint not null
);

-- One row per signed-in device. Only the SHA-256 of the bearer token is stored.
create table sessions (
    id              text primary key,
    user_id         text not null references users (id) on delete cascade,
    token_hash      bytea not null unique,
    device_name     text not null,
    created_at_ms   bigint not null,
    last_seen_at_ms bigint not null,
    expires_at_ms   bigint not null,
    revoked_at_ms   bigint
);
create index sessions_user_idx on sessions (user_id);

-- One row per connected messenger or mailbox account. `secret_enc` holds the service
-- token encrypted with a key that never lives in the database (see `crypto`).
create table connections (
    id              text primary key,
    user_id         text not null references users (id) on delete cascade,
    service         text not null,
    label           text not null,
    state           text not null,
    secret_enc      bytea,
    connected_at_ms bigint not null,
    updated_at_ms   bigint not null
);
create index connections_user_idx on connections (user_id);

-- Asks the core/bridge side to delete the stored history of a disconnected account.
create table history_purge_requests (
    id              bigserial primary key,
    user_id         text not null references users (id) on delete cascade,
    account_id      text not null,
    service         text not null,
    requested_at_ms bigint not null,
    done_at_ms      bigint
);

-- Domain events (concept 4.8). Append only, metadata only: there is no column for text.
create table events (
    id              text primary key,
    ts_ms           bigint not null,
    kind            text not null,
    service         text,
    account_id      text,
    conversation_id text,
    actor           text,
    meta            jsonb not null default '{}'::jsonb
);
create index events_ts_idx on events (ts_ms);
create index events_kind_ts_idx on events (kind, ts_ms);

create function events_append_only() returns trigger language plpgsql as $$
begin
    raise exception 'events is append-only';
end;
$$;

create trigger events_no_update_delete
    before update or delete on events
    for each row execute function events_append_only();
