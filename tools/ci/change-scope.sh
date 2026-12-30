#!/bin/sh
# Decide whether a pull request changes only documents, so that the tests that read documents
# are enough for it.
# Usage: change-scope.sh <base-ref>    prints `documents_only=true` or `documents_only=false`
#        change-scope.sh --documents   prints every tracked document, one on a line
# Any doubt answers false and everything runs: an unreadable base, an empty change, one path
# that is no document, or one that is or was anything but an ordinary file.
set -u

# A document is a Markdown page that no build reads. tools/ci/documents.py fails the full run
# when Rust code embeds a page that this still calls a document.
is_document() {
  case $1 in
    docs/agents/patterns.md | \
      docs/configuration.md | \
      docs/keybindings.md | \
      docs/formats/doctor-v1.md | \
      docs/formats/exit-codes.md | \
      docs/formats/status-line.md | \
      docs/workflows/script-api.md) return 1 ;;
    docs/fixtures/*) return 1 ;;
    docs/*.md | platform-specs/*.md) return 0 ;;
    AGENTS.md | CHANGELOG.md | CLAUDE.md | CONTRIBUTING.md | README.md | SECURITY.md) return 0 ;;
  esac
  return 1
}

if [ "${1:-}" = --documents ]; then
  git ls-files | while IFS= read -r path; do
    if is_document "$path"; then printf '%s\n' "$path"; fi
  done
  exit
fi

base=${1:-}
tab=$(printf '\t')
answer=false
# The remote base can advance while the candidate waits for a runner. Only its original
# first parent describes the merge we checked out. A shared ancestor is not enough.
if [ -n "$base" ] && base_sha=$(git rev-parse -q --verify "$base^{commit}") &&
  parent=$(git rev-parse -q --verify HEAD^1) && [ "$base_sha" = "$parent" ]; then
  # --no-renames lists both sides of a move, so a file that moves in or out of the documents
  # still shows its other place. Git puts an unusual name in quotes, and then no pattern fits.
  if changes=$(git diff --raw --no-renames "$base_sha" HEAD 2> /dev/null) && [ -n "$changes" ]; then
    answer=true
    while IFS=$tab read -r modes path; do
      case $modes in
        ':000000 100644 '* | ':100644 100644 '* | ':100644 000000 '*) ;;
        *) answer=false ;;
      esac
      is_document "$path" || answer=false
    done << EOF
$changes
EOF
  fi
fi
printf 'documents_only=%s\n' "$answer"
