#!/usr/bin/env bash
# Applies the chat-import (backfill) settings to bridge configs that already exist.
# New installs get the same values from config/bridges/*.yaml.tmpl; this script brings a running
# server in line without touching tokens, passwords or anything else. Safe to run repeatedly.
#
# Usage: scripts/tune-bridge-config.sh   (from the deploy directory; restart bridges afterwards)
set -euo pipefail
cd "$(dirname "$0")/.."

# yaml_set FILE DOTTED.PATH VALUE: replaces the scalar value of one key, keeps comments and
# every other line. Prints "set"/"same"/"missing".
yaml_set() {
  local file="$1" path="$2" value="$3" tmp
  tmp="$(mktemp)"
  awk -v target="$path" -v value="$value" '
    function trim(s) { sub(/^ +/, "", s); sub(/ +$/, "", s); return s }
    {
      if (match($0, /^ *[A-Za-z0-9_.@-]+:/)) {
        line = $0
        indent = match(line, /[^ ]/) - 1
        key = substr(line, indent + 1)
        sub(/:.*/, "", key)
        while (depth > 0 && ind[depth] >= indent) depth--
        depth++; ind[depth] = indent; keys[depth] = key
        path = keys[1]
        for (i = 2; i <= depth; i++) path = path "." keys[i]
        rest = substr(line, indent + length(key) + 2)
        if (path == target && trim(rest) != "" && substr(trim(rest), 1, 1) != "#") {
          comment = ""
          if (match(rest, / #/)) comment = substr(rest, RSTART)
          print substr(line, 1, indent) key ": " value comment
          found = 1
          next
        }
      }
      print
    }
    END { if (!found) exit 3 }
  ' "$file" > "$tmp" && rc=0 || rc=$?
  if [ "$rc" = 3 ]; then
    echo "  missing: $path"
    rm -f "$tmp"
  elif cmp -s "$tmp" "$file"; then
    rm -f "$tmp"
  else
    cat "$tmp" > "$file"   # in place: the file may be owned by a container
    rm -f "$tmp"
    echo "  set: $path = $value"
  fi
}

backfill_common() {
  yaml_set "$1" backfill.enabled true
  yaml_set "$1" backfill.max_initial_messages 100
  yaml_set "$1" backfill.max_catchup_messages 500
  yaml_set "$1" backfill.unread_hours_threshold 720
}

# Double puppeting: replaces the example secret the bridge writes by default with the real one
# (the appservice token, see registration.yaml.tmpl). Needs MATRIX_DOMAIN and *_AS_TOKEN from .env.
if [ -f .env ]; then
  set -a
  # shellcheck disable=SC1091
  . ./.env
  set +a
fi
double_puppet() { # file TOKEN
  local file="$1" token="$2" domain="${MATRIX_DOMAIN:-}"
  [ -n "$domain" ] && [ -n "$token" ] || { echo "  double puppeting: MATRIX_DOMAIN or token missing in .env"; return; }
  if grep -q "as_token:$token" "$file"; then return; fi
  sed -e "s|^\([[:space:]]*\)example\.com: as_token:foobar.*|\1\"$domain\": \"as_token:$token\"|" \
      -e "s|^\([[:space:]]*\)example\.com: foobar.*|\1\"$domain\": \"as_token:$token\"|" \
      "$file" > "$file.new"
  if cmp -s "$file.new" "$file"; then
    echo "  double puppeting: no example secret line found (add it by hand, see README)"
    rm -f "$file.new"
  else
    cat "$file.new" > "$file"; rm -f "$file.new"
    echo "  set: double puppeting for $domain"
  fi
}

for name in telegram whatsapp slack discord; do
  cfg="data/mautrix-$name/config.yaml"
  [ -s "$cfg" ] || { echo "$name: no config yet, skipped"; continue; }
  echo "$name:"
  up="$(echo "$name" | tr '[:lower:]' '[:upper:]')"
  token_var="${up}_AS_TOKEN"
  double_puppet "$cfg" "${!token_var:-}"
  case "$name" in
    telegram)
      backfill_common "$cfg"
      yaml_set "$cfg" network.sync.update_limit 200
      yaml_set "$cfg" network.sync.create_limit 50
      yaml_set "$cfg" network.sync.login_sync_limit 30
      yaml_set "$cfg" network.contact_names true
      ;;
    whatsapp)
      backfill_common "$cfg"
      yaml_set "$cfg" network.history_sync.max_initial_conversations 100
      yaml_set "$cfg" network.history_sync.request_full_sync true
      ;;
    slack)
      backfill_common "$cfg"
      ;;
    discord)
      yaml_set "$cfg" bridge.startup_private_channel_create_limit 50
      yaml_set "$cfg" bridge.backfill.forward_limits.initial.dm 100
      yaml_set "$cfg" bridge.backfill.forward_limits.initial.channel 50
      yaml_set "$cfg" bridge.backfill.forward_limits.initial.thread 50
      yaml_set "$cfg" bridge.backfill.forward_limits.missed.dm 100
      yaml_set "$cfg" bridge.backfill.forward_limits.missed.channel 50
      yaml_set "$cfg" bridge.backfill.forward_limits.missed.thread 50
      ;;
  esac
done
echo "Done. Restart the bridges to apply: docker compose restart mautrix-telegram mautrix-whatsapp mautrix-discord mautrix-slack"
