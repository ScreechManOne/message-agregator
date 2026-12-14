#!/bin/sh
# Runs once, on first start of an empty PostgreSQL volume.
# One database and one role per service, so a bug in one bridge cannot touch the others.
set -eu

create_db() {
  name="$1"
  pass="$2"
  if [ -z "$pass" ]; then
    echo "init-databases: password for $name is empty, skipping" >&2
    return 0
  fi
  psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname postgres -v pass="$pass" <<SQL
CREATE ROLE "$name" LOGIN PASSWORD :'pass';
CREATE DATABASE "$name" OWNER "$name" ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'C' TEMPLATE template0;
SQL
}

create_db mautrix_telegram "${PG_TELEGRAM_PASSWORD:-}"
create_db mautrix_whatsapp "${PG_WHATSAPP_PASSWORD:-}"
create_db mautrix_discord "${PG_DISCORD_PASSWORD:-}"
create_db mautrix_slack "${PG_SLACK_PASSWORD:-}"
create_db most "${PG_MOST_PASSWORD:-}"
create_db most_email "${PG_EMAIL_PASSWORD:-}"
