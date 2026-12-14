#!/usr/bin/env bash
# Smoke test for a running stack (started with docker-compose.ci.yml, see README).
# Checks: containers healthy, Caddy proxies Matrix, every running bridge is registered in
# Tuwunel and answers, nothing but Caddy is published, PostgreSQL has no published port.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

set -a
# shellcheck disable=SC1091
. ./.env
set +a

COMPOSE=(docker compose -f docker-compose.yml -f docker-compose.ci.yml)
NET="most_backend"
fail=0
ok()   { echo "ok   $*"; }
bad()  { echo "FAIL $*"; fail=1; }

http() { # method url [token] -> prints "<status> <body>"
  local method="$1" url="$2" token="${3:-}"
  local args=(-sS -m 20 -X "$method" -w ' %{http_code}' -H 'Content-Type: application/json')
  [ -n "$token" ] && args+=(-H "Authorization: Bearer $token")
  [ "$method" = POST ] && args+=(-d '{}')
  docker run --rm --network "$NET" curlimages/curl:latest "${args[@]}" "$url"
}
status_of() { echo "${1##* }"; }

# 1. Everything healthy.
unhealthy="$("${COMPOSE[@]}" ps --format json | jq -rs '[.[] | select(.Health != "healthy")] | map(.Service) | join(",")')"
[ -z "$unhealthy" ] && ok "all containers healthy" || bad "not healthy: $unhealthy"

# 2. Caddy -> Tuwunel.
out="$(http GET http://caddy/_matrix/client/versions || true)"
[ "$(status_of "$out")" = 200 ] && ok "caddy proxies /_matrix/client/versions" || bad "caddy proxy: $out"

# 2b. Caddy -> Most API (the prefix /api is removed).
out="$(http GET http://caddy/api/health || true)"
[ "$(status_of "$out")" = 200 ] && ok "caddy proxies /api/health" || bad "caddy api proxy: $out"

# 3. Bridges: registered and answering.
running="$("${COMPOSE[@]}" ps --services --status running)"
for name in telegram whatsapp discord slack; do
  echo "$running" | grep -qx "mautrix-$name" || { echo "skip $name (not running)"; continue; }
  up="$(echo "$name" | tr '[:lower:]' '[:upper:]')"
  as_var="${up}_AS_TOKEN"

  # Homeserver -> bridge: appservice ping (needs the bridge to be reachable and the token to match).
  out="$(http POST "http://tuwunel:6167/_matrix/client/v1/appservice/$name/ping" "${!as_var}" || true)"
  [ "$(status_of "$out")" = 200 ] && ok "$name: appservice ping" || bad "$name: appservice ping: $out"

  # The bridge bot exists on the homeserver (the bridge registered itself on start).
  out="$(http GET "http://tuwunel:6167/_matrix/client/v3/profile/@${name}bot:${MATRIX_DOMAIN}" "${!as_var}" || true)"
  # An unknown user gives an empty profile {}, a registered bot has a displayname.
  { [ "$(status_of "$out")" = 200 ] && [[ "$out" == *displayname* ]]; } && ok "$name: bot user registered" || bad "$name: bot user: $out"
done

# 3b. The e-mail bridge (not a mautrix bridge): same checks, other names.
if echo "$running" | grep -qx "most-email-bridge"; then
  out="$(http POST "http://tuwunel:6167/_matrix/client/v1/appservice/email/ping" "$EMAIL_AS_TOKEN" || true)"
  [ "$(status_of "$out")" = 200 ] && ok "email: appservice ping" || bad "email: appservice ping: $out"

  out="$(http GET "http://tuwunel:6167/_matrix/client/v3/profile/@emailbot:${MATRIX_DOMAIN}" "$EMAIL_AS_TOKEN" || true)"
  { [ "$(status_of "$out")" = 200 ] && [[ "$out" == *displayname* ]]; } && ok "email: bot user registered" || bad "email: bot user: $out"

  # Provisioning API: refused without the secret, answers with it.
  out="$(http GET "http://most-email-bridge:29336/_matrix/provision/v3/login/flows" || true)"
  [ "$(status_of "$out")" = 401 ] && ok "email: provisioning needs the secret" || bad "email: provisioning without secret: $out"
  out="$(http GET "http://most-email-bridge:29336/_matrix/provision/v3/login/flows" "$EMAIL_PROVISIONING_SECRET" || true)"
  { [ "$(status_of "$out")" = 200 ] && [[ "$out" == *app_password* ]]; } && ok "email: login flows" || bad "email: login flows: $out"

  # Only the OAuth redirect is reachable through Caddy, never the provisioning API.
  out="$(http GET "http://caddy/_matrix/provision/v3/login/flows" "$EMAIL_PROVISIONING_SECRET" || true)"
  [ "$(status_of "$out")" != 200 ] && ok "email: provisioning is not behind caddy" || bad "email: provisioning reachable through caddy: $out"
else
  bad "email: most-email-bridge is not running"
fi

# 4. Network exposure.
# Production file only (the CI override drops the ports).
published="$(COMPOSE_FILE=docker-compose.yml docker compose config --format json | jq -r '[.services | to_entries[] | select((.value.ports // []) | length > 0) | .key] | join(",")')"
[ "$published" = "caddy" ] && ok "only caddy publishes ports ($published)" || bad "published ports: $published"
caddy_ports="$(COMPOSE_FILE=docker-compose.yml docker compose config --format json | jq -r '[.services.caddy.ports[].published] | join(",")')"
[ "$caddy_ports" = "443" ] && ok "caddy publishes only 443" || bad "caddy ports: $caddy_ports"
[ "$(docker network inspect most_backend --format '{{.Internal}}')" = true ] && ok "backend network is internal" || bad "backend network is not internal"

exit "$fail"
