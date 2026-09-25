#!/bin/sh
# ABOUTME: Exports vSphere VMs as mori import JSON (key, name, ip, fqdn, folder, tags).
# ABOUTME: Uses govc (GOVC_URL, GOVC_USERNAME, GOVC_PASSWORD, GOVC_INSECURE) and jq.
#
# Usage:
#   export GOVC_URL=https://vcenter.example.com/sdk GOVC_USERNAME=you@vsphere.local
#   exporters/vsphere.sh [inventory-path] > vms.json    # prompts for the password
#   mori import vms.json --source vsphere
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=${1:-/}

for tool in govc jq; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "vsphere.sh: $tool not found (brew install $tool)" >&2
    exit 1
  fi
done
: "${GOVC_URL:?vsphere.sh: set GOVC_URL, e.g. https://vcenter.example.com/sdk}"

if [ -n "${GOVC_USERNAME:-}" ] && [ -z "${GOVC_PASSWORD:-}" ] && [ -t 0 ]; then
  printf 'vCenter password for %s: ' "$GOVC_USERNAME" >&2
  stty -echo
  IFS= read -r GOVC_PASSWORD || true
  stty echo
  printf '\n' >&2
  export GOVC_PASSWORD
fi

if ! paths=$(govc find "$root" -type m); then
  echo "vsphere.sh: govc find failed" >&2
  exit 1
fi
if [ -z "$paths" ]; then
  echo "vsphere.sh: no VMs found under $root" >&2
  exit 1
fi
echo "vsphere.sh: reading $(printf '%s\n' "$paths" | wc -l | tr -d ' ') VMs..." >&2

tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT

# vm.info doesn't report a VM's folder, so it is read per path and paired with it.
# govc's output is captured first: piping it straight into jq would hide a failure.
if ! printf '%s\n' "$paths" | while IFS= read -r path; do
  info=$(govc vm.info -json "$path") || exit 1
  printf '%s\n' "$info" | jq -c --arg path "$path" '{path: $path, vm: .virtualMachines[0]}'
done >"$tmp"; then
  echo "vsphere.sh: reading VM details failed" >&2
  exit 1
fi

records=$(jq -s -f "$here/vsphere.jq" "$tmp")
count=$(printf '%s\n' "$records" | jq length)
if [ "$count" -eq 0 ]; then
  echo "vsphere.sh: nothing to export (only templates?)" >&2
  exit 1
fi
printf '%s\n' "$records"
echo "vsphere.sh: exported $count VMs" >&2
