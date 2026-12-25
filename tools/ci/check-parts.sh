#!/bin/sh
# Check that the parts of the test suite add up to the whole suite, on the build in place.
# Usage: check-parts.sh <number of parts>
# One test is in no part. The `checks` job runs it by name.
set -eu
parts=$1
elsewhere=native_method::legacy_session_compress_is_not_a_native_method
lists=$(mktemp -d)
trap 'rm -rf "$lists"' EXIT
list() {
  cargo nextest list --workspace --message-format json "$@"
}
list > "$lists/0-whole.json"
part=1
while [ "$part" -le "$parts" ]; do
  list -E "not test(=$elsewhere)" --partition "slice:$part/$parts" > "$lists/$part.json"
  part=$((part + 1))
done
python3 -I "$(dirname "$0")/check_parts.py" "hermes-client::integration $elsewhere" "$lists"/*.json
