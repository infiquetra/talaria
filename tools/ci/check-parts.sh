#!/bin/sh
# Check that the parts of the test suite add up to the whole suite, on the build in place.
# Usage: check-parts.sh <number of parts>
set -eu
parts=$1
lists=$(mktemp -d)
trap 'rm -rf "$lists"' EXIT
list() {
  cargo nextest list --workspace --message-format json "$@"
}
list > "$lists/0-whole.json"
part=1
while [ "$part" -le "$parts" ]; do
  list --partition "slice:$part/$parts" > "$lists/$part.json"
  part=$((part + 1))
done
python3 -I "$(dirname "$0")/check_parts.py" "$lists"/*.json
