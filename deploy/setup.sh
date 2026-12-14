#!/usr/bin/env bash
# One-command setup of the Most server stack.
#
#   ./setup.sh --domain matrix.example.org
#   ./setup.sh --domain matrix.example.org --telegram-api-id 123456 --telegram-api-hash abcdef...
#
# What it does: creates .env, generates secrets, renders bridge configs and appservice
# registrations into ./data, pulls images and starts the stack. It is safe to run again:
# existing secrets and bridge configs are kept.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

START=1
DOMAIN=""
TG_ID=""
TG_HASH=""

usage() {
  cat <<USAGE
Usage: ./setup.sh [options]
  --domain NAME           public domain of the server (required on first run)
  --telegram-api-id N     Telegram api_id (https://my.telegram.org/apps)
  --telegram-api-hash H   Telegram api_hash
  --admin NAME            Matrix user (localpart) with bridge admin rights (default: admin)
  --no-start              only prepare .env and ./data, do not start containers
  -h, --help              this help
USAGE
}

ADMIN=""
while [ $# -gt 0 ]; do
  case "$1" in
    --domain) DOMAIN="${2:?}"; shift 2 ;;
    --telegram-api-id) TG_ID="${2:?}"; shift 2 ;;
    --telegram-api-hash) TG_HASH="${2:?}"; shift 2 ;;
    --admin) ADMIN="${2:?}"; shift 2 ;;
    --no-start) START=0; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
done

die() { echo "setup: $*" >&2; exit 1; }

command -v docker >/dev/null || die "docker is not installed"
docker compose version >/dev/null 2>&1 || die "docker compose plugin is not installed"

random_secret() {
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex 32
  else
    head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n'
  fi
}

# Read VAR from .env (empty if missing).
get_env() { sed -n "s/^$1=//p" .env | head -n1; }

# Write VAR=value into .env (replace or append).
set_env() {
  local key="$1" value="$2" tmp
  tmp="$(mktemp)"
  if grep -q "^${key}=" .env; then
    while IFS= read -r line || [ -n "$line" ]; do
      case "$line" in
        "${key}="*) printf '%s=%s\n' "$key" "$value" ;;
        *) printf '%s\n' "$line" ;;
      esac
    done < .env > "$tmp"
  else
    cat .env > "$tmp"
    printf '%s=%s\n' "$key" "$value" >> "$tmp"
  fi
  cat "$tmp" > .env
  rm -f "$tmp"
}

if [ ! -f .env ]; then
  cp .env.example .env
  chmod 600 .env
  echo "Created .env from .env.example"
fi

if [ -n "$DOMAIN" ]; then
  set_env MATRIX_DOMAIN "$DOMAIN"
  set_env CADDY_SITE_ADDRESS "$DOMAIN"
fi
[ -n "$ADMIN" ] && set_env BRIDGE_ADMIN_USER "$ADMIN"
if [ -n "$TG_ID" ]; then
  case "$TG_ID" in *[!0-9]*) die "--telegram-api-id must be a number" ;; esac
fi
if [ -n "$TG_HASH" ]; then
  case "$TG_HASH" in *[!0-9A-Za-z]*) die "--telegram-api-hash must be letters and digits only" ;; esac
fi
[ -n "$TG_ID" ] && set_env TELEGRAM_API_ID "$TG_ID"
[ -n "$TG_HASH" ] && set_env TELEGRAM_API_HASH "$TG_HASH"

[ "$(get_env MATRIX_DOMAIN)" = "example.com" ] && \
  die "set your domain: ./setup.sh --domain your.domain (it cannot be changed after the first start)"

for v in POSTGRES_PASSWORD REGISTRATION_TOKEN \
  PG_TELEGRAM_PASSWORD PG_WHATSAPP_PASSWORD PG_DISCORD_PASSWORD PG_SLACK_PASSWORD PG_MOST_PASSWORD \
  TELEGRAM_AS_TOKEN TELEGRAM_HS_TOKEN TELEGRAM_PROVISIONING_SECRET \
  WHATSAPP_AS_TOKEN WHATSAPP_HS_TOKEN WHATSAPP_PROVISIONING_SECRET \
  DISCORD_AS_TOKEN DISCORD_HS_TOKEN DISCORD_PROVISIONING_SECRET \
  SLACK_AS_TOKEN SLACK_HS_TOKEN SLACK_PROVISIONING_SECRET \
  PG_EMAIL_PASSWORD EMAIL_AS_TOKEN EMAIL_HS_TOKEN EMAIL_PROVISIONING_SECRET EMAIL_SECRET_KEY; do
  [ -n "$(get_env "$v")" ] || set_env "$v" "$(random_secret)"
done

# Bridge image tags: an .env made by an older setup.sh holds the old default `:latest` (or no
# line at all). Those move to the pinned versions of .env.example. A tag the operator chose
# themselves is never touched, and secrets are not involved.
for v in MAUTRIX_TELEGRAM_IMAGE MAUTRIX_WHATSAPP_IMAGE MAUTRIX_DISCORD_IMAGE MAUTRIX_SLACK_IMAGE; do
  pinned="$(sed -n "s/^$v=//p" .env.example | head -n1)"
  current="$(get_env "$v")"
  case "$current" in
    ""|*:latest) [ -z "$pinned" ] || [ "$current" = "$pinned" ] || set_env "$v" "$pinned" ;;
  esac
done

# Key that encrypts messenger tokens in the Most API database (32 random bytes, base64).
if [ -z "$(get_env MOST_API_SECRET_KEY)" ]; then
  if command -v openssl >/dev/null 2>&1; then
    key="$(openssl rand -base64 32)"
  else
    key="$(head -c 32 /dev/urandom | base64)"
  fi
  set_env MOST_API_SECRET_KEY "$key"
fi

# Telegram bridge starts only with credentials.
if [ -n "$(get_env TELEGRAM_API_ID)" ] && [ -n "$(get_env TELEGRAM_API_HASH)" ]; then
  case ",$(get_env COMPOSE_PROFILES)," in
    *,telegram,*) ;;
    *) p="$(get_env COMPOSE_PROFILES)"; set_env COMPOSE_PROFILES "${p:+$p,}telegram" ;;
  esac
else
  echo "Telegram api_id/api_hash not set: the Telegram bridge will not start (see README)."
fi

set -a
# shellcheck disable=SC1091
. ./.env
set +a

# Replace @@VAR@@ placeholders in a template. Values are used verbatim.
render() {
  local content name value
  content="$(cat "$1")"
  shift
  for pair in "$@"; do
    name="${pair%%=*}"
    value="${pair#*=}"
    content="${content//@@${name}@@/$value}"
  done
  printf '%s\n' "$content"
}

# Write a file in place so that a file already chowned by a container stays writable.
write_file() { # path mode, content on stdin
  if [ -e "$1" ]; then cat > "$1"; else (umask 077; cat > "$1"); fi
  chmod "$2" "$1"
}

mkdir -p data/appservices
chmod 755 data data/appservices
DOMAIN_RE="${MATRIX_DOMAIN//./\\.}"

bridge_port() {
  case "$1" in telegram) echo 29317 ;; whatsapp) echo 29318 ;; discord) echo 29334 ;; slack) echo 29335 ;; esac
}

for name in telegram whatsapp discord slack; do
  up="$(echo "$name" | tr '[:lower:]' '[:upper:]')"
  as_var="${up}_AS_TOKEN"; hs_var="${up}_HS_TOKEN"; pg_var="PG_${up}_PASSWORD"; prov_var="${up}_PROVISIONING_SECRET"
  dir="data/mautrix-$name"
  mkdir -p "$dir"
  chmod 777 "$dir"

  registration="$(render config/bridges/registration.yaml.tmpl \
    "NAME=$name" "PORT=$(bridge_port "$name")" "AS_TOKEN=${!as_var}" "HS_TOKEN=${!hs_var}" \
    "DOMAIN_RE=$DOMAIN_RE")"
  printf '%s\n' "$registration" | write_file "data/appservices/$name.yaml" 644
  printf '%s\n' "$registration" | write_file "$dir/registration.yaml" 666

  if [ ! -s "$dir/config.yaml" ]; then
    render "config/bridges/$name.yaml.tmpl" \
      "MATRIX_DOMAIN=$MATRIX_DOMAIN" "BRIDGE_ADMIN_USER=$BRIDGE_ADMIN_USER" \
      "${up}_AS_TOKEN=${!as_var}" "${up}_HS_TOKEN=${!hs_var}" \
      "PG_${up}_PASSWORD=${!pg_var}" \
      "${up}_PROVISIONING_SECRET=${!prov_var}" \
      "TELEGRAM_API_ID=${TELEGRAM_API_ID:-0}" "TELEGRAM_API_HASH=${TELEGRAM_API_HASH:-}" \
      | write_file "$dir/config.yaml" 666
  fi

  # api_id/api_hash can be supplied after the first run: update them in the existing config
  # in place, keeping every other generated value (tokens, passwords).
  if [ "$name" = telegram ] && [ -n "${TELEGRAM_API_ID:-}" ] && [ -n "${TELEGRAM_API_HASH:-}" ]; then
    sed -e "s|^\([[:space:]]*api_id:\).*|\1 ${TELEGRAM_API_ID}|" \
        -e "s|^\([[:space:]]*api_hash:\).*|\1 \"${TELEGRAM_API_HASH}\"|" \
        "$dir/config.yaml" > "$dir/config.yaml.new"
    if cmp -s "$dir/config.yaml.new" "$dir/config.yaml"; then
      rm -f "$dir/config.yaml.new"
    else
      cat "$dir/config.yaml.new" > "$dir/config.yaml"
      rm -f "$dir/config.yaml.new"
      echo "Updated Telegram api_id/api_hash in $dir/config.yaml"
    fi
  fi
done

# Bring bridge configs that already exist in line with the chat-import settings.
bash scripts/tune-bridge-config.sh

# The e-mail bridge is not a mautrix bridge: it has no config file, only a registration.
# Its settings come from .env through docker-compose.yml.
render config/bridges/email-registration.yaml.tmpl \
  "AS_TOKEN=${EMAIL_AS_TOKEN}" "HS_TOKEN=${EMAIL_HS_TOKEN}" "DOMAIN_RE=$DOMAIN_RE" \
  | write_file "data/appservices/email.yaml" 644

docker compose config -q
echo "Configuration is ready."

# init-databases.sh creates the databases only on the first start of an empty volume. A server
# that was installed before the e-mail bridge existed gets its database here instead. Safe to
# repeat: nothing is created twice and the role password is kept in step with .env.
ensure_database() { # name password
  docker compose up -d --wait postgres
  docker compose exec -T postgres psql -v ON_ERROR_STOP=1 -U postgres -d postgres \
    -v "name=$1" -v "pass=$2" <<'SQL'
SELECT format('CREATE ROLE %I LOGIN PASSWORD %L', :'name', :'pass')
  WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = :'name') \gexec
SELECT format('ALTER ROLE %I PASSWORD %L', :'name', :'pass') \gexec
SELECT format('CREATE DATABASE %I OWNER %I ENCODING ''UTF8'' LC_COLLATE ''C'' LC_CTYPE ''C'' TEMPLATE template0', :'name', :'name')
  WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = :'name') \gexec
SQL
}

if [ "$START" = 1 ]; then
  docker compose pull --ignore-buildable
  ensure_database most_email "$PG_EMAIL_PASSWORD"
  # The database of the Most API (older servers were set up before it existed).
  ensure_database most "$PG_MOST_PASSWORD"
  # The e-mail bridge image is built from this repository (the first build takes a few
  # minutes); with EMAIL_BRIDGE_IMAGE pointing elsewhere it is pulled instead.
  if [ "${EMAIL_BRIDGE_IMAGE:-most-email-bridge:local}" = "most-email-bridge:local" ]; then
    docker compose build most-email-bridge
  else
    docker compose pull most-email-bridge
  fi
  docker compose up -d --wait --wait-timeout 300
  echo
  echo "Server is up: https://${MATRIX_DOMAIN}"
  echo "Next: register the account '${BRIDGE_ADMIN_USER}' with registration token from .env (REGISTRATION_TOKEN),"
  echo "then set ALLOW_REGISTRATION=false in .env and run 'docker compose up -d'."
fi
