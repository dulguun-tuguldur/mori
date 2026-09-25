#!/bin/sh
# ABOUTME: Exports NetBox virtual machines as mori import JSON (key, name, ip, role tag).
# ABOUTME: Uses curl and jq; needs NETBOX_URL and NETBOX_TOKEN. Import with --update-only.
#
# Usage:
#   export NETBOX_URL=https://netbox.example.com NETBOX_TOKEN=...
#   exporters/netbox.sh > netbox.json
#   mori import netbox.json --source netbox --update-only
set -eu

here=$(cd "$(dirname "$0")" && pwd)

for tool in curl jq; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "netbox.sh: $tool not found" >&2
    exit 1
  fi
done
: "${NETBOX_URL:?netbox.sh: set NETBOX_URL, e.g. https://netbox.example.com}"
: "${NETBOX_TOKEN:?netbox.sh: set NETBOX_TOKEN (NetBox > User > API Tokens)}"

# NetBox 4.5+ v2 tokens (nbt_...) are sent as Bearer; older tokens as Token.
case "$NETBOX_TOKEN" in
  nbt_*) auth="Bearer $NETBOX_TOKEN" ;;
  *) auth="Token $NETBOX_TOKEN" ;;
esac

tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT

url="${NETBOX_URL%/}/api/virtualization/virtual-machines/?limit=200"
while [ -n "$url" ]; do
  # The header goes through stdin so the token never shows up in `ps`.
  if ! page=$(printf 'Authorization: %s\n' "$auth" |
    curl -sSf -H @- -H "Accept: application/json" "$url"); then
    echo "netbox.sh: request failed: $url" >&2
    exit 1
  fi
  printf '%s\n' "$page" | jq -c '.results[]' >>"$tmp"
  url=$(printf '%s\n' "$page" | jq -r '.next // empty')
done

records=$(jq -s -f "$here/netbox.jq" "$tmp")
count=$(printf '%s\n' "$records" | jq length)
if [ "$count" -eq 0 ]; then
  echo "netbox.sh: no virtual machines found" >&2
  exit 1
fi
printf '%s\n' "$records"
echo "netbox.sh: exported $count virtual machines" >&2
