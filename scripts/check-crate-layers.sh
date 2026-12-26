#!/usr/bin/env bash
# Checks the dependency rules in docs/design/architecture.md.
set -euo pipefail

allowed='{
  "trasker-domain": [],
  "trasker-protocol": ["trasker-domain"],
  "trasker-operations": ["trasker-domain", "trasker-protocol"],
  "trasker-server": ["trasker-domain", "trasker-protocol", "trasker-operations"],
  "trasker": ["trasker-domain", "trasker-protocol", "trasker-operations", "trasker-server"]
}'

violations="$(cargo metadata --format-version 1 --no-deps | jq -r --argjson allowed "$allowed" '
  [.packages[].name] as $members
  | .packages[]
  | .name as $crate
  | if $allowed | has($crate) | not then
      "\($crate) has no entry in scripts/check-crate-layers.sh"
    else
      .dependencies[].name
      | select(. as $dependency | $members | index($dependency))
      | select(. as $dependency | $allowed[$crate] | index($dependency) | not)
      | "\($crate) must not depend on \(.)"
    end
')"

if [ -n "$violations" ]; then
  echo "$violations" >&2
  exit 1
fi
