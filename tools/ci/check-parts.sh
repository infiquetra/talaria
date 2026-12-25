#!/bin/sh
# Check that the parts of the test suite add up to the whole suite, on the build in place.
# Usage: check-parts.sh <number of parts> [documents]
# One test is in no part. The `checks` job runs it by name.
# With `documents`, each part runs the tests that read documents apart from the others.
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
  if [ "${2:-}" = documents ]; then
    documents=$(python3 -I "$(dirname "$0")/documents.py" filter)
    list -E "$documents" --partition "slice:$part/$parts" > "$lists/$part-documents.json"
    list -E "not (test(=$elsewhere) | $documents)" --partition "slice:$part/$parts" \
      > "$lists/$part.json"
  else
    list -E "not test(=$elsewhere)" --partition "slice:$part/$parts" > "$lists/$part.json"
  fi
  part=$((part + 1))
done
python3 -I "$(dirname "$0")/check_parts.py" "hermes-client::integration $elsewhere" "$lists"/*.json
