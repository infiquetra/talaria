#!/bin/sh
# Release runner checks. Each case prints one ok line or one failure line.
set -u

HERE=$(CDPATH='' cd -- "$(dirname "$0")" && pwd)
ROOT=$(CDPATH='' cd -- "$HERE/../../.." && pwd)
RC=$ROOT/tools/release/rc.sh
SCAN=$ROOT/tools/release/doc-scan.sh
GATES=$ROOT/tools/release/gates.tsv

NRAN=0
NFAIL=0
CASE=
REPO=
OUT=
EC=
OUTSIDE=

fail() {
  printf 'CASE %s: FAILED: %s\n' "$CASE" "$1"
  NFAIL=$((NFAIL + 1))
}

begin() {
  CASE=$1
  NRAN=$((NRAN + 1))
}

ok() {
  printf 'CASE %s: ok\n' "$CASE"
}

init_repo() {
  REPO=$(mktemp -d)
  git -C "$REPO" init -q
  git -C "$REPO" config user.email test@example.invalid
  git -C "$REPO" config user.name test
  # Test-supplied gate definitions are fixture inputs, not changes made by a gate.
  printf '%s\n' '/tools/release/gates.tsv' >> "$REPO/.git/info/exclude"
  printf 'seed\n' > "$REPO/seed.txt"
  git -C "$REPO" add seed.txt
  git -C "$REPO" commit -q -m seed
}

run_rc() {
  OUT=$(cd "$REPO" && "$RC" "$@" 2>&1)
  EC=$?
}

have() {
  printf '%s\n' "$OUT" | grep -F -q -- "$1"
}

one_line() {
  n=$(printf '%s\n' "$OUT" | grep -c .)
  [ "$n" -eq 1 ]
}

no_gate() {
  ! printf '%s\n' "$OUT" | grep -F -q 'GATE '
}

write_gates() {
  mkdir -p "$REPO/tools/release"
  printf '%s\n' "$1" > "$REPO/tools/release/gates.tsv"
}

pass_row() {
  printf '%s\tyes\t%s\ttrue' "$1" "$2"
}

case_run_all_pass() {
  begin run-all-pass
  init_repo
  write_gates "$(printf '%s\n' \
    "$(pass_row a ci)" \
    "$(pass_row b ci)" \
    "$(pass_row c ci)")"
  run_rc run
  if ! have 'GATE '; then
    fail "no GATE lines"
    return
  fi
  if ! have 'GATE a PASS' || ! have 'GATE b PASS' || ! have 'GATE c PASS'; then
    fail "missing pass lines"
    return
  fi
  if ! have 'RC_RESULT: PASSED (3 of 3 required gates pass'; then
    fail "missing passing result"
    return
  fi
  if [ "$EC" -ne 0 ]; then
    fail "wrong exit code"
    return
  fi
  ok
}

case_run_failure_continues() {
  begin run-failure-continues-and-fails-the-run
  init_repo
  write_gates "$(printf '%s\n' \
    "$(pass_row a ci)" \
    "$(printf 'b\tyes\tci\techo boom; exit 3')" \
    "$(pass_row c ci)")"
  run_rc run
  if ! have 'GATE '; then
    fail "no GATE lines"
    return
  fi
  if ! have 'GATE b FAIL' || ! have '(exit 3)'; then
    fail "missing exit 3 failure"
    return
  fi
  if ! have 'GATE c PASS'; then
    fail "third gate did not run"
    return
  fi
  if ! have 'RC_RESULT: FAILED (2 of 3 required gates pass, 1 failed'; then
    fail "missing failed count"
    return
  fi
  if [ "$EC" -ne 1 ]; then
    fail "wrong exit code"
    return
  fi
  ok
}

case_run_skip() {
  begin run-skip-exit-77-is-not-a-pass
  init_repo
  write_gates "$(printf 's\tyes\tci\techo needs gateway; exit 77')"
  run_rc run
  if ! have 'GATE '; then
    fail "no GATE lines"
    return
  fi
  if ! have 'GATE s SKIP (needs gateway)'; then
    fail "missing skip reason"
    return
  fi
  if ! have '1 skipped'; then
    fail "skip was counted as a pass"
    return
  fi
  if [ "$EC" -ne 1 ]; then
    fail "wrong exit code"
    return
  fi
  ok
}

case_run_informational() {
  begin run-informational-gate-cannot-fail-the-run
  init_repo
  write_gates "$(printf '%s\n' \
    "$(pass_row a ci)" \
    "$(printf 'info\tno\tci\techo bad; exit 1')")"
  run_rc run
  if ! have 'GATE '; then
    fail "no GATE lines"
    return
  fi
  if ! have ' (informational)'; then
    fail "missing informational mark"
    return
  fi
  if ! have 'RC_RESULT: PASSED (1 of 1 required gates pass, 1 informational gates not passing'; then
    fail "informational gate failed the run"
    return
  fi
  if [ "$EC" -ne 0 ]; then
    fail "wrong exit code"
    return
  fi
  ok
}

case_run_words() {
  begin run-result-word-by-selection
  init_repo
  write_gates "$(printf '%s\n' \
    "$(pass_row a ci)" \
    "$(pass_row b live)" \
    "$(pass_row c operator)")"
  run_rc run
  if ! have 'GATE '; then
    fail "no GATE lines"
    return
  fi
  if ! have 'RC_RESULT: PASSED'; then
    fail "missing RC_RESULT word"
    return
  fi
  run_rc run --class ci
  if ! have 'RC_RESULT_CI:'; then
    fail "missing RC_RESULT_CI word"
    return
  fi
  run_rc run --class live
  if ! have 'RC_RESULT_LIVE:'; then
    fail "missing RC_RESULT_LIVE word"
    return
  fi
  run_rc run --class operator
  if ! have 'RC_RESULT_OPERATOR:'; then
    fail "missing RC_RESULT_OPERATOR word"
    return
  fi
  run_rc run --only a
  if ! have 'RC_PARTIAL:'; then
    fail "missing RC_PARTIAL word"
    return
  fi
  copy=$OUTSIDE/gates-copy.tsv
  cp "$REPO/tools/release/gates.tsv" "$copy"
  run_rc run --gates "$copy"
  if ! have 'RC_PARTIAL:'; then
    fail "gates file did not force a partial word"
    return
  fi
  ok
}

case_run_dirty() {
  begin run-refuses-dirty-tree
  init_repo
  write_gates "$(printf 'a\tyes\tci\ttouch marker')"
  printf 'extra\n' > "$REPO/extra.txt"
  run_rc run
  if [ "$EC" -ne 2 ]; then
    fail "wrong exit code"
    return
  fi
  if ! have 'rc.sh: the working tree is not clean; commit or stash first'; then
    fail "missing dirty-tree sentence"
    return
  fi
  if ! no_gate; then
    fail "a gate ran on a dirty tree"
    return
  fi
  if [ -e "$REPO/marker" ]; then
    fail "gate marker exists"
    return
  fi
  rm -f "$REPO/extra.txt"
  printf 'changed\n' >> "$REPO/seed.txt"
  run_rc run
  if [ "$EC" -ne 2 ] || ! have 'rc.sh: the working tree is not clean; commit or stash first'; then
    fail "modified file was not refused"
    return
  fi
  if [ -e "$REPO/marker" ]; then
    fail "gate marker exists"
    return
  fi
  ok
}

case_run_tree_change() {
  begin run-gate-that-changes-the-tree-fails
  init_repo
  printf 'tracked\n' > "$REPO/tracked.txt"
  git -C "$REPO" add tracked.txt
  git -C "$REPO" commit -q -m tracked
  write_gates "$(printf '%s\n' \
    "$(printf 'dirty\tyes\tci\tprintf x >> tracked.txt')" \
    "$(printf 'next\tyes\tci\ttouch marker-next')")"
  run_rc run
  if ! have 'GATE '; then
    fail "no GATE lines"
    return
  fi
  if ! have 'GATE dirty FAIL' || ! have '(changed the working tree)'; then
    fail "missing tree-change failure"
    return
  fi
  if ! have 'rc.sh: gate dirty changed the working tree; stopping'; then
    fail "missing stopping line"
    return
  fi
  if have 'GATE next'; then
    fail "next gate ran after a tree change"
    return
  fi
  if ! have 'RC_RESULT: FAILED' || [ "$EC" -ne 1 ]; then
    fail "wrong exit code"
    return
  fi
  if [ -e "$REPO/marker-next" ]; then
    fail "next gate marker exists"
    return
  fi
  ok
}

expect_usage() {
  want=$1
  why=$2
  if [ "$EC" -ne 2 ]; then
    fail "wrong exit code"
    return 1
  fi
  if ! have "$want"; then
    fail "$why"
    return 1
  fi
  if ! one_line || ! no_gate; then
    fail "usage output was not one plain line"
    return 1
  fi
  return 0
}

case_run_usage() {
  begin run-usage-errors-exit-2
  init_repo
  rm -rf "$REPO/tools"
  run_rc run
  expect_usage 'rc.sh: gates file not found' 'missing gates sentence' || return
  write_gates "$(pass_row a ci)"
  run_rc run --class nosuch
  expect_usage 'rc.sh: unknown class nosuch' 'missing unknown class sentence' || return
  run_rc run --only nosuch
  expect_usage 'rc.sh: unknown gate nosuch' 'missing unknown gate sentence' || return
  write_gates "$(printf 'a\tyes\tci')"
  run_rc run
  expect_usage 'rc.sh: gates file line 1:' 'missing field-count sentence' || return
  write_gates "$(printf '%s\n' "$(pass_row a ci)" "$(pass_row a ci)")"
  run_rc run
  expect_usage 'rc.sh: gates file line 2:' 'missing duplicate sentence' || return
  write_gates "$(printf '%s\n' "$(pass_row a ci)" "$(pass_row b live)")"
  run_rc run --class live --only a
  expect_usage 'rc.sh: no gate selected' 'missing empty selection sentence' || return
  bare=$(mktemp -d)
  OUT=$(cd "$bare" && "$RC" run 2>&1)
  EC=$?
  expect_usage 'rc.sh: not inside a git repository' 'missing outside-git sentence' || return
  init_repo
  write_gates "$(pass_row a ci)"
  mkdir -p "$REPO/inside"
  run_rc run --evidence "$REPO/inside/evidence.md"
  expect_usage 'rc.sh: refusing to write evidence inside the repository' 'missing evidence refusal' || return
  ok
}

case_run_evidence() {
  begin run-evidence-is-scrubbed-and-tailed
  init_repo
  # The gate, rather than this test shell, expands these variables.
  # shellcheck disable=SC2016
  cmd='seq 1 97; pwd; printf "%s\n" "$HOME"; printf "%s\n" "${TMPDIR:-/tmp}"'
  write_gates "$(printf 'g\tyes\tci\t%s' "$cmd")"
  ev=$OUTSIDE/evidence.md
  run_rc run --evidence "$ev"
  if ! have 'GATE '; then
    fail "no GATE lines"
    return
  fi
  if [ ! -f "$ev" ]; then
    fail "evidence was not written"
    return
  fi
  evtext=$(cat "$ev")
  if ! printf '%s\n' "$evtext" | grep -F -x -q '61'; then
    fail "evidence is missing the tailed lines"
    return
  fi
  if ! printf '%s\n' "$evtext" | grep -F -x -q '97'; then
    fail "evidence is missing the tailed lines"
    return
  fi
  if printf '%s\n' "$evtext" | grep -F -x -q '60'; then
    fail "evidence kept a line before the tail"
    return
  fi
  if ! printf '%s\n' "$evtext" | grep -F -q '<repo>' \
    || ! printf '%s\n' "$evtext" | grep -F -q '<home>' \
    || ! printf '%s\n' "$evtext" | grep -F -q '<tmp>'; then
    fail "evidence is missing scrubbed placeholders"
    return
  fi
  home_now=${HOME:-}
  tmp_now=${TMPDIR:-$(printf '/%s' tmp)}
  repo_real=$(cd "$REPO" && pwd -P)
  if [ -n "$home_now" ] && printf '%s\n' "$evtext" | grep -F -q -- "$home_now"; then
    fail "evidence still has a home path"
    return
  fi
  if printf '%s\n' "$evtext" | grep -F -q -- "$REPO" \
    || printf '%s\n' "$evtext" | grep -F -q -- "$repo_real"; then
    fail "evidence still has the repository path"
    return
  fi
  if printf '%s\n' "$evtext" | grep -F -q -- "$tmp_now"; then
    fail "evidence still has the temporary path"
    return
  fi
  for piece in Users home private; do
    prefix=$(printf '/%s' "$piece")
    if printf '%s\n' "$evtext" | grep -F -q -- "$prefix"; then
      fail "evidence still matches a home or private path"
      return
    fi
  done
  folder=$(printf '/%s/%s' var folders)
  if printf '%s\n' "$evtext" | grep -F -q -- "$folder"; then
    fail "evidence still matches a temporary folder"
    return
  fi
  ok
}

case_run_summary() {
  begin run-summary-table
  init_repo
  write_gates "$(printf '%s\n' \
    "$(pass_row a ci)" \
    "$(printf 'b\tyes\tci\techo needs gateway; exit 77')")"
  sum=$OUTSIDE/summary.md
  run_rc run --summary "$sum"
  if ! have 'GATE '; then
    fail "no GATE lines"
    return
  fi
  if [ ! -f "$sum" ]; then
    fail "summary table was not written"
    return
  fi
  if ! grep -F -x -q '| gate | required | class | result | seconds |' "$sum"; then
    fail "summary header is missing"
    return
  fi
  if ! grep -F -x -q '|---|---|---|---|---|' "$sum"; then
    fail "summary separator is missing"
    return
  fi
  rows=$(grep -c '^| ' "$sum")
  if [ "$rows" -ne 3 ]; then
    fail "summary does not have one row per gate"
    return
  fi
  if ! grep -F '| b |' "$sum" | grep -F -q ' - |'; then
    fail "skip row does not show a dash"
    return
  fi
  run_rc run --summary "$sum"
  heads=$(grep -c '| gate | required | class | result | seconds |' "$sum")
  if [ "$heads" -ne 1 ]; then
    fail "summary was appended instead of replaced"
    return
  fi
  ok
}

expect_allowed_ok() {
  text=$1
  if ! have "ALLOWED_DIFF: OK ($text"; then
    fail "missing ALLOWED_DIFF line"
    return 1
  fi
  if [ "$EC" -ne 0 ]; then
    fail "wrong exit code"
    return 1
  fi
  return 0
}

expect_not_allowed() {
  path=$1
  if ! have 'not allowed:'; then
    fail "missing not allowed line"
    return 1
  fi
  if ! have "  $path"; then
    fail "missing refused path"
    return 1
  fi
  if [ "$EC" -ne 1 ]; then
    fail "wrong exit code"
    return 1
  fi
  return 0
}

case_allowed_docs() {
  begin allowed-diff-accepts-documents
  init_repo
  base=$(git -C "$REPO" rev-parse HEAD)
  mkdir -p "$REPO/docs"
  printf 'd\n' > "$REPO/docs/x.md"
  printf 'c\n' > "$REPO/CHANGELOG.md"
  printf 'r\n' > "$REPO/README.md"
  printf 'l\n' > "$REPO/llms.txt"
  git -C "$REPO" add docs/x.md CHANGELOG.md README.md llms.txt
  git -C "$REPO" commit -q -m docs
  tag=$(git -C "$REPO" rev-parse HEAD)
  run_rc allowed-diff "$base" "$tag"
  expect_allowed_ok '4 files)' || return
  ok
}

write_version_tree() {
  ver=$1
  lockver=$2
  mkdir -p "$REPO/crates/a" "$REPO/crates/c"
  cat > "$REPO/Cargo.toml" <<EOF
[workspace]
members = ["crates/a", "crates/c"]

[workspace.package]
version = "$ver"
EOF
  cat > "$REPO/crates/a/Cargo.toml" <<EOF
[package]
name = "a"
version.workspace = true

[dependencies]
b = { path = "../b", version = "$ver" }
EOF
  cat > "$REPO/crates/c/Cargo.toml" <<EOF
[package]
name = "c"
version.workspace = true

[dependencies.b]
path = "../b"
version = "$ver"
EOF
  cat > "$REPO/Cargo.lock" <<EOF
[[package]]
name = "a"
version = "$lockver"

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
EOF
}

case_allowed_versions() {
  begin allowed-diff-accepts-version-lines
  init_repo
  write_version_tree "0.1.0" "0.1.0"
  git -C "$REPO" add Cargo.toml Cargo.lock crates
  git -C "$REPO" commit -q -m base
  base=$(git -C "$REPO" rev-parse HEAD)
  write_version_tree "0.2.0" "0.2.0"
  git -C "$REPO" add Cargo.toml Cargo.lock crates
  git -C "$REPO" commit -q -m bump
  tag=$(git -C "$REPO" rev-parse HEAD)
  run_rc allowed-diff "$base" "$tag"
  expect_allowed_ok '' || return
  ok
}

reject_pair() {
  path=$1
  init_repo
  mkdir -p "$REPO/$(dirname "$path")"
  printf '%s\n' "$2" > "$REPO/$path"
  git -C "$REPO" add -A
  git -C "$REPO" commit -q -m base
  base=$(git -C "$REPO" rev-parse HEAD)
  printf '%s\n' "$3" > "$REPO/$path"
  git -C "$REPO" add -A
  git -C "$REPO" commit -q -m change
  tag=$(git -C "$REPO" rev-parse HEAD)
  run_rc allowed-diff "$base" "$tag"
  expect_not_allowed "$path"
}

case_allowed_rejects_deps() {
  begin allowed-diff-rejects-dependency-changes
  reject_pair crates/a/Cargo.toml \
    "$(printf '%s\n' '[dependencies]' 'serde = "1"')" \
    "$(printf '%s\n' '[dependencies]' 'serde = "2"')" || return
  reject_pair crates/a/Cargo.toml \
    "$(printf '%s\n' '[dependencies.serde]' 'version = "1"')" \
    "$(printf '%s\n' '[dependencies.serde]' 'version = "2"')" || return
  reject_pair Cargo.toml \
    "$(printf '%s\n' '[workspace.dependencies]' 'serde = "1"')" \
    "$(printf '%s\n' '[workspace.dependencies]' 'serde = "2"')" || return
  reject_pair Cargo.toml \
    "$(printf '%s\n' '[package.metadata.dependencies]' 'local = { path = "../local", version = "1" }')" \
    "$(printf '%s\n' '[package.metadata.dependencies]' 'local = { path = "../local", version = "2" }')" || return
  lock_reg='[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"'
  lock_reg2='[[package]]
name = "serde"
version = "2.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"'
  reject_pair Cargo.lock "$lock_reg" "$lock_reg2" || return
  lock_sum='[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"'
  reject_pair Cargo.lock "$lock_reg" "$lock_sum" || return
  lock_two='[[package]]
name = "local"
version = "1"
version = "1"'
  lock_one='[[package]]
name = "local"
version = "2"'
  reject_pair Cargo.lock "$lock_two" "$lock_one" || return
  ok
}

case_allowed_rejects_source() {
  begin allowed-diff-rejects-source-and-workflow-changes
  reject_pair src/main.rs 'fn main() {}' 'fn main() { let _ = 1; }' || return
  reject_pair .github/workflows/x.yml 'name: a' 'name: b' || return
  reject_pair fixtures/a.json '{}' '{ }' || return
  init_repo
  printf '[package]\nversion = "1"\n' > "$REPO/Cargo.toml"
  git -C "$REPO" add Cargo.toml
  git -C "$REPO" commit -q -m manifest
  base=$(git -C "$REPO" rev-parse HEAD)
  chmod +x "$REPO/Cargo.toml"
  git -C "$REPO" add Cargo.toml
  git -C "$REPO" commit -q -m mode
  tag=$(git -C "$REPO" rev-parse HEAD)
  run_rc allowed-diff "$base" "$tag"
  expect_not_allowed Cargo.toml || return
  ok
}

case_allowed_usage() {
  begin allowed-diff-usage-errors-exit-2
  init_repo
  head=$(git -C "$REPO" rev-parse HEAD)
  run_rc allowed-diff not-a-commit "$head"
  if [ "$EC" -ne 2 ]; then
    fail "wrong exit code"
    return
  fi
  if ! have 'rc.sh:' || ! one_line; then
    fail "usage output was not one plain line"
    return
  fi
  printf 'other\n' > "$REPO/other.txt"
  git -C "$REPO" add other.txt
  git -C "$REPO" commit -q -m other
  later=$(git -C "$REPO" rev-parse HEAD)
  run_rc allowed-diff "$later" "$head"
  if [ "$EC" -ne 2 ]; then
    fail "wrong exit code"
    return
  fi
  if ! have 'rc.sh:' || ! one_line; then
    fail "ancestor refusal was not one plain line"
    return
  fi
  ok
}

need_id() {
  id=$1
  if ! awk -F '\t' -v id="$id" 'BEGIN { found = 0 } $1 == id { found = 1 } END { exit found ? 0 : 1 }' "$GATES"; then
    fail "missing gate ids"
    return 1
  fi
  return 0
}

case_gates_shape() {
  begin gates-file-shape
  if [ ! -f "$GATES" ]; then
    fail "missing gate ids"
    return
  fi
  ids='fmt
clippy
tests
release-build
replay-fixtures
repo-scan
doc-scan
contract-check
contract-vendor
contract-pinned-drift
contract-latest-drift
bench
long-session
demo-scenes
no-registry-publish
no-unattended-flag
no-attribution-lines
python-era-removed
release-tooling-tests
smoke-phase1
smoke-phase2a
smoke-phase2b
smoke-phase3
smoke-phase4a
smoke-phase4b
smoke-phase5
live-tests
live-pause'
  oldifs=$IFS
  IFS='
'
  for id in $ids; do
    IFS=$oldifs
    need_id "$id" || return
    IFS='
'
  done
  IFS=$oldifs
  shape=$(awk -F '\t' '
    /^#/ || $0 ~ /^[[:space:]]*$/ { next }
    { n++; if (NF != 4) bad = bad " fields"
      if ($2 != "yes" && $2 != "no") bad = bad " required"
      if ($3 != "ci" && $3 != "live" && $3 != "operator") bad = bad " class"
      if ($4 == "") bad = bad " command"
      if ($0 ~ /\r/) bad = bad " cr"
      if (seen[$1]++) bad = bad " duplicate" }
    END { if (n == 0) bad = bad " empty"; printf "%s", bad }
  ' "$GATES")
  if [ -n "$shape" ]; then
    fail "gates file shape $shape"
    return
  fi
  build=$(awk -F '\t' '$1 == "release-build" { print $4 }' "$GATES")
  if ! printf '%s\n' "$build" | grep -F -q -- '--bins --examples'; then
    fail "release build is missing bins and examples"
    return
  fi
  check=$(awk -F '\t' '$1 == "contract-check" { print $4 }' "$GATES")
  if ! printf '%s\n' "$check" | grep -F -q 'CONTRACT_GEN_REQUIRE_TYPIFY=1'; then
    fail "contract check is missing the typify requirement"
    return
  fi
  locked=$(awk -F '\t' '
    /^#/ || NF != 4 { next }
    { cmd = $4
      n = split(cmd, words, " ")
      i = 1
      while (i <= n) {
        if (words[i] == "cargo" && i < n) {
          subc = words[i + 1]
          if (subc == "build" || subc == "test" || subc == "clippy" || subc == "run" || subc == "metadata") {
            if (index(cmd, "--locked") == 0) print "unlocked"
          }
        }
        i++
      }
    }
  ' "$GATES")
  if [ -n "$locked" ]; then
    fail "a resolving cargo call is missing --locked"
    return
  fi
  live=$(awk -F '\t' '$1 == "live-tests" { print $4 }' "$GATES")
  if ! printf '%s\n' "$live" | grep -F -q 'live_pause_blocks_new_spawns'; then
    fail "live tests do not skip the pause test"
    return
  fi
  pause=$(awk -F '\t' '$1 == "live-pause" { print $4 }' "$GATES")
  if ! printf '%s\n' "$pause" | grep -F -q 'TALARIA_LIVE_PAUSE=1'; then
    fail "live pause does not set its switch"
    return
  fi
  flag=$(awk -F '\t' '$1 == "no-unattended-flag" { print $4 }' "$GATES")
  if ! printf '%s\n' "$flag" | grep -F -q '/**'; then
    fail "flag pathspecs are missing the deep glob"
    return
  fi
  ok
}

case_gates_smoke() {
  begin gates-cover-every-smoke-suite
  for id in smoke-phase1 smoke-phase2a smoke-phase2b smoke-phase3 smoke-phase4a smoke-phase4b smoke-phase5; do
    need_id "$id" || return
  done
  if ! awk -F '\t' '
    $1 ~ /^smoke-phase/ && index($4, "TALARIA_SMOKE_TERMINAL=hc") == 0 { bad = 1 }
    END { exit bad ? 1 : 0 }
  ' "$GATES"; then
    fail "a smoke suite does not select hc"
    return
  fi
  help=$(cd "$ROOT" && cargo run -q --locked -p smoke -- run --help 2>&1)
  suites=$(printf '%s\n' "$help" | grep -oE 'phase[0-9]+[a-z]*' | sort -u)
  if [ -z "$suites" ]; then
    fail "smoke help has no suite list"
    return
  fi
  gates=$(awk -F '\t' '$1 ~ /^smoke-/ { sub(/^smoke-/, "", $1); print $1 }' "$GATES" | sort -u)
  if [ "$suites" != "$gates" ]; then
    fail "smoke suites and gate ids differ"
    return
  fi
  ok
}

case_gates_paths() {
  begin gates-name-real-packages-and-paths
  need_id fmt || return
  meta=$(cd "$ROOT" && cargo metadata --no-deps --format-version 1)
  pkgs=$(printf '%s\n' "$meta" | python3 -I -c 'import json,sys; d=json.load(sys.stdin); print("\n".join(sorted(p["name"] for p in d["packages"])))')
  tests=$(printf '%s\n' "$meta" | python3 -I -c 'import json,sys; d=json.load(sys.stdin); names=set();
[names.add(t["name"]) for p in d["packages"] for t in p.get("targets", []) if "test" in t.get("kind", [])];
print("\n".join(sorted(names)))')
  bins=$(printf '%s\n' "$meta" | python3 -I -c 'import json,sys; d=json.load(sys.stdin); names=set();
[names.add(t["name"]) for p in d["packages"] for t in p.get("targets", []) if "bin" in t.get("kind", [])];
print("\n".join(sorted(names)))')
  cmds=$(awk -F '\t' 'NF == 4 && $1 !~ /^#/ { print $4 }' "$GATES")
  for name in $(printf '%s\n' "$cmds" | grep -oE -- '-p [a-z0-9_-]+' | awk '{ print $2 }' | sort -u); do
    if ! printf '%s\n' "$pkgs" | grep -F -x -q -- "$name"; then
      fail "unknown package $name"
      return
    fi
  done
  for name in $(printf '%s\n' "$cmds" | grep -oE -- '--test [a-z0-9_-]+' | awk '{ print $2 }' | sort -u); do
    if ! printf '%s\n' "$tests" | grep -F -x -q -- "$name"; then
      fail "unknown test target $name"
      return
    fi
  done
  for path in $(printf '%s\n' "$cmds" | grep -oE '(tools|crates)/[A-Za-z0-9_./-]+' | sort -u); do
    if [ ! -e "$ROOT/$path" ]; then
      fail "missing path $path"
      return
    fi
  done
  for bin in $(printf '%s\n' "$cmds" | grep -oE 'target/release/[A-Za-z0-9_-]+' | sed 's#target/release/##' | sort -u); do
    if ! printf '%s\n' "$bins" | grep -F -x -q -- "$bin"; then
      fail "unknown release binary $bin"
      return
    fi
  done
  ok
}

gate_cmd() {
  awk -F '\t' -v id="$1" '$1 == id { print $4 }' "$GATES"
}

case_gate_contract_typify_guard() {
  begin gate-contract-typify-guard
  notice='cargo-typify is not installed'
  guard="command -v cargo-typify > /dev/null 2>&1 || { echo '$notice'; exit 77; }; "
  for id in contract-check contract-pinned-drift contract-latest-drift; do
    case "$(gate_cmd "$id")" in
      "$guard"*) ;;
      *)
        fail "$id is missing the standard cargo-typify guard prefix"
        return
        ;;
    esac
  done
  case "$(gate_cmd contract-vendor)" in
    *cargo-typify*|*'exit 77'*)
      fail "contract-vendor must run without a cargo-typify skip"
      return
      ;;
  esac

  work=$OUTSIDE/contract-typify
  mkdir "$work"
  cat > "$work/python3" <<'EOF'
#!/bin/sh
printf '%s\000' "$@" >> "$PYTHON_CALLS"
EOF
  chmod +x "$work/python3"
  printf '%s\n' "$notice" > "$work/notice"
  for id in contract-pinned-drift contract-latest-drift; do
    cmd=$(gate_cmd "$id")
    calls="$work/$id.calls"
    (cd "$ROOT" && PATH="$work" PYTHON_CALLS="$calls" /bin/sh -c "$cmd") > "$work/output" 2>&1
    EC=$?
    if [ "$EC" -ne 77 ] || ! cmp -s "$work/notice" "$work/output" || [ -e "$calls" ]; then
      fail "$id must exit 77 with the exact missing cargo-typify notice before calling python3"
      return
    fi
  done

  printf '#!/bin/sh\nexit 0\n' > "$work/cargo-typify"
  chmod +x "$work/cargo-typify"
  ln -s "$(command -v sed)" "$work/sed"
  pinned_tag=$(awk -F '=' '$1 == "tag" { print $2 }' "$ROOT/crates/hermes-contract/PINNED")
  if [ -z "$pinned_tag" ]; then
    fail "the Hermes contract record has no pinned tag"
    return
  fi
  for id in contract-pinned-drift contract-latest-drift; do
    cmd=$(gate_cmd "$id")
    calls="$work/$id.calls"
    case "$id" in
      contract-pinned-drift) tag=$pinned_tag ;;
      contract-latest-drift) tag=latest ;;
    esac
    printf '%s\000' -I tools/contract-gen/contract_gen.py drift --tag "$tag" > "$work/expected"
    OUT=$(cd "$ROOT" && PATH="$work" PYTHON_CALLS="$calls" /bin/sh -c "$cmd" 2>&1)
    EC=$?
    if [ "$EC" -ne 0 ] || ! cmp -s "$work/expected" "$calls"; then
      fail "$id must call python3 once with the contract drift arguments for tag $tag and exit 0"
      return
    fi
  done
  ok
}

case_gate_long_session() {
  begin gate-long-session-requires-the-completed-soak
  row=$(awk -F '\t' '$1 == "long-session" { print $2 " " $3 }' "$GATES")
  if [ "$row" != 'yes ci' ]; then
    fail "long-session must be a required ci gate"
    return
  fi
  work=$OUTSIDE/long-session
  mkdir "$work"
  cat > "$work/cargo" <<'EOF'
#!/bin/sh
name=long_session::long_session_survives_faults_within_memory_budget
[ "$#" -eq 12 ] &&
  [ "$*" = "test --release --locked -p talaria-cli --test integration -- --ignored --exact $name --nocapture" ] || exit 98
case $CARGO_RESULT in
  no-output) exit 0 ;;
  no-tests)
    printf 'running 0 tests\n'
    printf 'test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 43 filtered out\n'
    exit 0
    ;;
  ignored)
    printf 'test %s ... ignored\n' "$name"
    printf 'test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 42 filtered out\n'
    exit 0
    ;;
  wrong-test) name=long_session::short_session_survives_faults ;;
esac
printf 'running 1 test\n'
printf 'test %s ... test has been running for over 60 seconds\n' "$name"
printf 'long-session turns=1000 elapsed=61.000000s rss_start_bytes=12000000 rss_mid_bytes=14000000 rss_end_bytes=15000000 rss_peak_bytes=16000000\n'
[ "$CARGO_RESULT" = missing-test ] || printf 'test %s ... ok\n' "$name"
[ "$CARGO_RESULT" != no-summary ] || exit 0
summary='test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 42 filtered out; finished in 61.00s'
printf '%s\n' "$summary"
case $CARGO_RESULT in
  multiple-summaries) printf '%s\n' "$summary" ;;
  skipped) printf 'LONG_SESSION_RESULT: SKIPPED\n' >&2 ;;
  nonzero) exit 101 ;;
  exit-77) exit 77 ;;
esac
EOF
  chmod +x "$work/cargo"
  cmd=$(gate_cmd long-session)
  for result in passed no-output no-tests ignored wrong-test missing-test no-summary multiple-summaries skipped nonzero exit-77; do
    OUT=$(PATH="$work:$PATH" CARGO_RESULT="$result" sh -c "$cmd" 2>&1)
    EC=$?
    if [ "$result" = passed ]; then
      if [ "$EC" -ne 0 ] || ! have 'rss_peak_bytes=16000000'; then
        fail "long-session did not accept and report the completed soak with the requested cargo arguments"
        return
      fi
    elif [ "$EC" -eq 0 ] || [ "$EC" -eq 77 ]; then
      fail "long-session must fail for cargo result $result"
      return
    fi
  done
  ok
}

case_gate_live_remote() {
  begin gate-live-remote-requires-a-completed-round-trip
  row=$(awk -F '\t' '$1 == "live-remote" { print $2 " " $3 }' "$GATES")
  if [ "$row" != 'yes operator' ]; then
    fail "live-remote must be a required operator gate"
    return
  fi
  list_out=$(cd "$ROOT" && sh "$RC" --list) || {
    fail "rc.sh --list failed"
    return
  }
  if ! printf '%s\n' "$list_out" | awk -F '\t' '$1 == "live-remote" { found = 1 } END { exit !found }'; then
    fail "rc.sh --list is missing live-remote"
    return
  fi

  work=$OUTSIDE/live-remote
  mkdir "$work"
  cat > "$work/cargo" <<'EOF'
#!/bin/sh
printf 'called\n' >> "$CARGO_CALLS"
[ "$#" -eq 10 ] &&
  [ "$*" = 'test --locked -p hermes-client --test integration -- --ignored --exact live_remote::live_remote_attach_and_round_trip' ] || exit 98
[ "$TALARIA_LIVE_REQUIRE" = 1 ] && [ "$TALARIA_LIVE_REMOTE" = fixture-remote ] &&
  [ "$TALARIA_LIVE_PROFILE" = release-fixture ] || exit 98
case $CARGO_RESULT in
  no-output) exit 0 ;;
  no-tests) printf 'running 0 tests\n' ;;
  zero-passed) printf 'test result: ok. 0 passed; 0 failed; 0 ignored; 1 filtered out\n' ;;
  ignored)
    printf 'test live_remote::live_remote_attach_and_round_trip ... ignored\n'
    printf 'test result: ok. 0 passed; 0 failed; 1 ignored; 0 filtered out\n'
    ;;
  passed|skipped|nonzero)
    printf 'test live_remote::live_remote_attach_and_round_trip ... ok\n'
    printf 'test result: ok. 1 passed; 0 failed; 0 ignored; 42 filtered out; finished in 0.00s\n'
    if [ "$CARGO_RESULT" = skipped ]; then
      printf 'LIVE_REMOTE_RESULT: SKIPPED (operator precondition missing)\n' >&2
    fi
    if [ "$CARGO_RESULT" = nonzero ]; then
      exit 101
    fi
    ;;
esac
EOF
  chmod +x "$work/cargo"
  cmd=$(gate_cmd live-remote)
  for remote in unset empty; do
    OUT=$(
      unset TALARIA_LIVE_REMOTE
      if [ "$remote" = empty ]; then
        export TALARIA_LIVE_REMOTE=''
      fi
      PATH="$work:$PATH" CARGO_CALLS="$work/calls" sh -c "$cmd" 2>&1
    )
    EC=$?
    if [ "$EC" -ne 77 ] || ! have TALARIA_LIVE_REMOTE || [ -e "$work/calls" ]; then
      fail "live-remote must explain the $remote remote name and exit 77 before running cargo"
      return
    fi
  done

  for result in passed no-output no-tests zero-passed ignored skipped nonzero; do
    OUT=$(PATH="$work:$PATH" CARGO_CALLS="$work/calls" CARGO_RESULT="$result" \
      TALARIA_LIVE_REMOTE=fixture-remote TALARIA_LIVE_PROFILE=release-fixture TALARIA_LIVE_REQUIRE=0 \
      sh -c "$cmd" 2>&1)
    EC=$?
    if [ "$result" = passed ]; then
      if [ "$EC" -ne 0 ]; then
        fail "live-remote did not accept the completed test with the requested cargo arguments and profile"
        return
      fi
    elif [ "$EC" -eq 0 ] || [ "$EC" -eq 77 ]; then
      fail "live-remote must fail for cargo result $result"
      return
    fi
  done
  ok
}

case_gate_publish() {
  begin gate-no-registry-publish-detects-a-crate-without-publish-false
  cmd=$(gate_cmd no-registry-publish)
  if [ -z "$cmd" ]; then
    fail "missing gate ids"
    return
  fi
  work=$(mktemp -d)
  mkdir -p "$work/a" "$work/b"
  cat > "$work/Cargo.toml" <<'EOF'
[workspace]
members = ["a", "b"]
resolver = "2"

[workspace.package]
version = "0.0.0"
edition = "2021"
publish = false
EOF
  cat > "$work/a/Cargo.toml" <<'EOF'
[package]
name = "crate-a"
version.workspace = true
edition.workspace = true
publish.workspace = true
EOF
  printf 'pub fn a() {}\n' > "$work/a/lib.rs"
  printf '[lib]\npath = "lib.rs"\n' >> "$work/a/Cargo.toml"
  cat > "$work/b/Cargo.toml" <<'EOF'
[package]
name = "crate-b"
version.workspace = true
edition.workspace = true
publish = false
EOF
  printf 'pub fn b() {}\n' > "$work/b/lib.rs"
  printf '[lib]\npath = "lib.rs"\n' >> "$work/b/Cargo.toml"
  OUT=$(cd "$work" && sh -c "$cmd" 2>&1)
  EC=$?
  if [ "$EC" -ne 0 ]; then
    fail "inherited publish false did not pass"
    return
  fi
  cat > "$work/b/Cargo.toml" <<'EOF'
[package]
name = "crate-b"
version.workspace = true
edition.workspace = true
EOF
  printf '[lib]\npath = "lib.rs"\n' >> "$work/b/Cargo.toml"
  OUT=$(cd "$work" && sh -c "$cmd" 2>&1)
  EC=$?
  if [ "$EC" -eq 0 ] || ! have 'crate-b'; then
    fail "missing publish key was not named"
    return
  fi
  ok
}

plant_flag() {
  body=$1
  R=$(mktemp -d)
  git -C "$R" init -q
  git -C "$R" config user.email test@example.invalid
  git -C "$R" config user.name test
  mkdir -p "$R/crates/a/src"
  printf '%s\n' "$body" > "$R/crates/a/src/lib.rs"
  git -C "$R" add -A
  git -C "$R" commit -q -m plant
  OUT=$(cd "$R" && sh -c "$cmd" 2>&1)
  EC=$?
}

case_gate_flag() {
  begin gate-no-unattended-flag-detects-a-true-value
  cmd=$(gate_cmd no-unattended-flag)
  if [ -z "$cmd" ]; then
    fail "missing gate ids"
    return
  fi
  flag=$(printf '%s%s' un attended)
  plant_flag "$(printf 'let f = Frame { %s: Some(true) };' "$flag")"
  if [ "$EC" -eq 0 ]; then
    fail "optional true form was accepted"
    return
  fi
  plant_flag "$(printf 'params.%s = true;' "$flag")"
  if [ "$EC" -eq 0 ]; then
    fail "assignment true form was accepted"
    return
  fi
  plant_flag "$(printf 'let p = Params::builder().%s(true);' "$flag")"
  if [ "$EC" -eq 0 ]; then
    fail "builder true form was accepted"
    return
  fi
  plant_flag "$(printf 'json!({"%s": true})' "$flag")"
  if [ "$EC" -eq 0 ]; then
    fail "json true form was accepted"
    return
  fi
  plant_flag "$(printf '    %s: true,' "$flag")"
  if [ "$EC" -eq 0 ]; then
    fail "field true form was accepted"
    return
  fi
  plant_flag "// never send it as true here"
  if [ "$EC" -ne 0 ]; then
    fail "a comment was rejected"
    return
  fi
  plant_flag "$(printf 'assert!(!text.contains("%s"));' "$flag")"
  if [ "$EC" -ne 0 ]; then
    fail "an absence assertion was rejected"
    return
  fi
  plant_flag "$(printf 'let %s = false;' "$flag")"
  if [ "$EC" -ne 0 ]; then
    fail "a false value was rejected"
    return
  fi
  ok
}

case_gate_trailer() {
  begin gate-no-attribution-lines-detects-a-trailer
  cmd=$(gate_cmd no-attribution-lines)
  if [ -z "$cmd" ]; then
    fail "missing gate ids"
    return
  fi
  trailer=$(printf '%s%s: person@example.invalid' 'Co-auth' 'ored-by')
  R=$(mktemp -d)
  git -C "$R" init -q
  git -C "$R" config user.email test@example.invalid
  git -C "$R" config user.name test
  printf 'a\n' > "$R/a.txt"
  git -C "$R" add a.txt
  git -C "$R" commit -q -m base
  git -C "$R" tag -a python-final -m tag
  printf 'b\n' > "$R/b.txt"
  git -C "$R" add b.txt
  git -C "$R" commit -q -m 'feat: x' -m "$trailer"
  OUT=$(cd "$R" && sh -c "$cmd" 2>&1)
  EC=$?
  if [ "$EC" -eq 0 ]; then
    fail "a trailer was accepted"
    return
  fi
  git -C "$R" reset -q --hard HEAD^
  printf 'c\n' > "$R/c.txt"
  git -C "$R" add c.txt
  git -C "$R" commit -q -m 'feat: x'
  OUT=$(cd "$R" && sh -c "$cmd" 2>&1)
  EC=$?
  if [ "$EC" -ne 0 ]; then
    fail "a plain message was rejected"
    return
  fi
  S=$(mktemp -d)
  git -C "$S" init -q
  git -C "$S" config user.email test@example.invalid
  git -C "$S" config user.name test
  printf 'd\n' > "$S/d.txt"
  git -C "$S" add d.txt
  git -C "$S" commit -q -m plain
  OUT=$(cd "$S" && sh -c "$cmd" 2>&1)
  EC=$?
  if [ "$EC" -eq 0 ]; then
    fail "a missing tag was accepted"
    return
  fi
  ok
}

case_gate_scan() {
  begin gate-doc-scan-finds-planted-samples
  clean=$(mktemp -d)
  git -C "$clean" init -q
  git -C "$clean" config user.email test@example.invalid
  git -C "$clean" config user.name test
  mkdir -p "$clean/docs"
  printf 'hello\n' > "$clean/docs/ok.md"
  git -C "$clean" add docs/ok.md
  git -C "$clean" commit -q -m clean
  OUT=$(cd "$clean" && env HOME="$OUTSIDE" USER=scan LOGNAME=scan "$SCAN" 2>&1)
  EC=$?
  if ! have 'DOC_SCAN: OK (1 files)' || [ "$EC" -ne 0 ]; then
    fail "missing DOC_SCAN line"
    return
  fi
  dirty=$(mktemp -d)
  git -C "$dirty" init -q
  git -C "$dirty" config user.email test@example.invalid
  git -C "$dirty" config user.name test
  mkdir -p "$dirty/a/b"
  key=$(printf 'sk-%s' "$(printf 'a%.0s' $(seq 1 24))")
  path=$(printf '/%s/%s/x' Users someone)
  printf '%s\n%s\n' "$key" "$path" > "$dirty/a/b/c.md"
  git -C "$dirty" add a/b/c.md
  git -C "$dirty" commit -q -m dirty
  OUT=$(cd "$dirty" && env HOME="$OUTSIDE" USER=scan LOGNAME=scan "$SCAN" 2>&1)
  EC=$?
  if [ "$EC" -ne 1 ]; then
    fail "planted samples did not fail"
    return
  fi
  if ! have 'a/b/c.md:1 sk-key' || ! have 'a/b/c.md:2 home-path'; then
    fail "missing sample rule lines"
    return
  fi
  if have "$key" || have "$path"; then
    fail "output repeated planted text"
    return
  fi
  ok
}

# ci.yml without the two steps that check the screenshots, each matched by its whole name.
# A step ends at the next line indented no deeper than a step starts, which is the next
# step, named or not, a note above it, or the end of the list.
without_screenshot_steps() {
  awk '
    /[^ ]/ {
      match($0, /^ */)
      if (RLENGTH <= 6) {
        skip = ($0 == "      - name: Decide whether the screenshots need checking" ||
          $0 == "      - name: Check the screenshots against the recorded scenes")
      }
    }
    !skip
  '
}

case_screenshot_steps_only() {
  begin workflow-exempts-only-the-two-screenshot-steps
  # Every line marked keep must come through, and no other.
  given='jobs:
  one:
    steps:
      - name: Before
        run: keep 1
      - name: Decide whether the screenshots need checking
        id: demo
        run: |
          drop
      - name: Check the screenshots against the recorded scenes
        if: drop
        run: drop
      - uses: keep/unnamed@2
        with:
          keep: 3
      - name: Decide whether the screenshots need checking
        run: drop
      # keep 4, a note on the step below
      - name: Unrelated screenshots report
        run: keep 5
      - name: Check the screenshots against the recorded scenes too
        run: keep 6
      - name: Check the screenshots against the recorded scenes
        run: drop
      - run: keep 7
      - name: Decide whether the screenshots need checking
        run: drop
  two:
    steps:
      - name: After
        run: keep 8'
  want='jobs:
  one:
    steps:
      - name: Before
        run: keep 1
      - uses: keep/unnamed@2
        with:
          keep: 3
      # keep 4, a note on the step below
      - name: Unrelated screenshots report
        run: keep 5
      - name: Check the screenshots against the recorded scenes too
        run: keep 6
      - run: keep 7
  two:
    steps:
      - name: After
        run: keep 8'
  got=$(printf '%s\n' "$given" | without_screenshot_steps)
  if [ "$got" != "$want" ]; then
    fail "steps other than the two screenshot steps were left out, or theirs were kept"
    return
  fi
  ok
}

case_gate_demo_scenes() {
  begin gate-demo-scenes-checks-the-screenshots
  row=$(awk -F '\t' '$1 == "demo-scenes" { print $2 " " $3 }' "$GATES")
  if [ "$row" != "yes ci" ]; then
    fail "demo-scenes must be a required ci gate"
    return
  fi
  cmd=$(gate_cmd demo-scenes)
  if [ "$cmd" != "cargo run -q --locked --manifest-path tools/demo/Cargo.toml -- --check" ]; then
    fail "demo-scenes must check the screenshots with the locked demo tool"
    return
  fi
  # The same check runs in ci.yml, decided by a step and never by a trigger filter.
  ci=$ROOT/.github/workflows/ci.yml
  # There it draws with the ordinary binaries the job has already built most of. A release
  # build of its own took the job minutes.
  if ! grep -F -x -q -- "          cargo run --locked --manifest-path tools/demo/Cargo.toml -- --check \\" "$ci" ||
    ! grep -F -x -q -- "            --talaria target/debug/talaria --gateway target/debug/examples/mock_gated_gateway" "$ci" ||
    ! grep -F -x -q -- "          cargo build --locked -p talaria-cli --bin talaria -p hermes-client --example mock_gated_gateway" "$ci"; then
    fail "ci.yml does not run the demo-scenes check on the binaries it builds"
    return
  fi
  if grep -E -q -- '^[[:space:]]*paths(-ignore)?:' "$ci"; then
    fail "ci.yml filters its triggers by path"
    return
  fi
  for place in crates/talaria-tui crates/talaria-cli tools/demo fixtures/frames docs/images; do
    if [ ! -d "$ROOT/$place" ]; then
      fail "missing $place"
      return
    fi
    if ! grep -F -q -- "$place" "$ci"; then
      fail "ci.yml does not check the screenshots when $place changes"
      return
    fi
  done
  # Every scene the tool lists has its picture and its recording in the repository.
  scenes=$(cd "$ROOT" && cargo run -q --locked --manifest-path tools/demo/Cargo.toml -- --list 2> /dev/null)
  count=0
  for row in $(printf '%s\n' "$scenes" | tr '\t' ':'); do
    scene=${row%%:*}
    fixture=${row#*:}
    for file in "docs/images/$scene.svg" "docs/images/$scene.cast" "fixtures/frames/$fixture"; do
      if [ ! -f "$ROOT/$file" ]; then
        fail "missing $file"
        return
      fi
    done
    count=$((count + 1))
  done
  if [ "$count" -lt 3 ]; then
    fail "the demo tool lists fewer than three scenes"
    return
  fi
  ok
}

case_workflow() {
  begin workflow-file-shape
  wf=$ROOT/.github/workflows/release-candidate.yml
  if [ ! -f "$wf" ]; then
    fail "missing workflow"
    return
  fi
  for text in \
    'tools/release/**' \
    '.github/workflows/release-candidate.yml' \
    'workflow_dispatch' \
    'contents: read' \
    'rc-tools:' \
    'rc-linux:' \
    'fetch-depth: 0' \
    'RC_TESTS_BASE' \
    'GH_TOKEN' \
    'if: always()' \
    'timeout-minutes: 90'
  do
    if ! grep -F -q -- "$text" "$wf"; then
      fail "workflow is missing $text"
      return
    fi
  done
  if ! awk '
    /^  rc-tools:/ { mode = "tools" }
    /^  rc-linux:/ { mode = "linux" }
    /^  [A-Za-z0-9_-]+:/ && $0 !~ /^  rc-tools:/ && $0 !~ /^  rc-linux:/ { mode = "" }
    mode == "tools" && /timeout-minutes:/ { tools = 1 }
    mode == "linux" && /timeout-minutes: 90/ { linux = 1 }
    END { exit (tools && linux) ? 0 : 1 }
  ' "$wf"; then
    fail "a job is missing its timeout"
    return
  fi
  # mawk 1.3.4 can panic on {40}. Count the @ and the whole run of hex digits.
  if ! unpinned=$(awk '
    /uses:/ && (!match($0, /@[0-9a-fA-F]+/) || RLENGTH != 41) { print }
  ' "$wf"); then
    fail "awk failed while checking action pins"
    return
  fi
  if [ -n "$unpinned" ]; then
    fail "an action is not pinned to 40 hex"
    return
  fi
  if git -C "$ROOT" rev-parse --git-dir >/dev/null 2>&1; then
    base=${RC_TESTS_BASE:-origin/main}
    if ! git -C "$ROOT" rev-parse -q --verify "$base" >/dev/null 2>&1; then
      fail "set RC_TESTS_BASE"
      return
    fi
    mb=$(git -C "$ROOT" merge-base HEAD "$base")
    # The steps that check the screenshots are the demo-scenes gate's own half of ci.yml,
    # so they may change together with the release tooling. Nothing else may.
    before=$(git -C "$ROOT" show "$mb:.github/workflows/ci.yml" | without_screenshot_steps)
    after=$(without_screenshot_steps < "$ROOT/.github/workflows/ci.yml")
    if [ "$before" != "$after" ]; then
      fail "ci.yml changed since the merge base"
      return
    fi
  else
    # A standalone copy has no history; compare the exact original workflow bytes.
    digest=$(python3 -I -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$ROOT/.github/workflows/ci.yml")
    if [ "$digest" != 89521401838a52f5a61300095a61d2cf94f035d5265235c1c5ede380a52c2fc2 ]; then
      fail "ci.yml differs from the standalone-copy baseline"
      return
    fi
  fi
  ok
}

case_proof_gates_and_acceptance() {
  begin proof_gates_and_acceptance
  list_out=$(sh "$RC" --list 2>&1) || {
    fail "rc.sh --list failed"
    return
  }
  for gate_id in replay-sudo replay-secret live-exact; do
    if ! printf '%s\n' "$list_out" | grep -F -q -- "$gate_id"; then
      fail "rc.sh --list is missing $gate_id"
      return
    fi
  done

  live_exact_cmd=$(awk -F '\t' '$1 == "live-exact" { print $4 }' "$GATES")
  live_tests_cmd=$(awk -F '\t' '$1 == "live-tests" { print $4 }' "$GATES")
  case "$live_exact_cmd" in
    *"TALARIA_LIVE_EXACT=1 TALARIA_LIVE_REQUIRE=1"*) ;;
    *)
      fail "live-exact must set TALARIA_LIVE_EXACT=1 immediately before TALARIA_LIVE_REQUIRE=1"
      return
      ;;
  esac
  case "$live_tests_cmd" in
    *"TALARIA_LIVE_EXACT"*)
      fail "live-tests must not contain TALARIA_LIVE_EXACT"
      return
      ;;
  esac

  for entry in \
    "pin.md:# pin acceptance record" \
    "hermes-sync.md:# hermes-sync acceptance record" \
    "signal.md:# signal acceptance record" \
    "act.md:# act acceptance record" \
    "truth.md:# truth acceptance record" \
    "crew.md:# crew acceptance record" \
    "ship.md:# ship acceptance record"
  do
    name=${entry%%:*}
    title=${entry#*:}
    path="$ROOT/docs/acceptance/v0.9.0/$name"
    if [ ! -f "$path" ]; then
      fail "missing acceptance file $path"
      return
    fi
    first_line=$(head -n 1 "$path")
    if [ "$first_line" != "$title" ]; then
      fail "$name first line mismatch: $first_line"
      return
    fi
    if ! grep -F -q -- "| id | persona | result | evidence | commit |" "$path"; then
      fail "$name is missing table header"
      return
    fi
    if grep -F -q -- "v0.22.4" "$path"; then
      fail "$name must not contain v0.22.4"
      return
    fi
  done

  sh "$RC" run --only not-a-gate >/dev/null 2>&1
  ec=$?
  if [ "$ec" -ne 2 ]; then
    fail "rc.sh run --only not-a-gate exited $ec instead of 2"
    return
  fi
  ok
}

case_live_schedule() {
  begin live-schedule
  wf=$ROOT/.github/workflows/live-schedule.yml
  if [ ! -f "$wf" ]; then
    fail "missing workflow"
    return
  fi
  # Scan before dropping comments so they are held to the same restrictions.
  for forbidden in \
    '17 6 * * 1' '23 7 * * *' ubuntu-latest macos-14 macos-15 \
    smoke-phase2 smoke-phase3 smoke-phase4 smoke-phase5 live-pause live-exact \
    'hermes update' TALARIA_LIVE_EXACT TALARIA_SMOKE_TERMINAL HERMES_HOME PATH \
    model provider 'issues:' '--class ci' '--class all' '--class operator' fetch-depth
  do
    if grep -F -q -- "$forbidden" "$wf"; then
      fail "workflow contains $forbidden"
      return
    fi
  done

  checkout=$(awk '$1 == "uses:" && $2 ~ /^actions\/checkout@/ { print $2; exit }' "$ROOT/.github/workflows/ci.yml")
  if ! printf '%s\n' "$checkout" | grep -E -x -q -- 'actions/checkout@[0-9a-fA-F]{40}'; then
    fail "ci.yml must pin checkout to a 40-hex commit"
    return
  fi

  # Require the small block-style workflow, with each property in its own
  # section or step. Optional step names and comments do not affect the check.
  problem=$(awk -v checkout="$checkout" \
    -v gate='sh tools/release/rc.sh run --class live --only smoke-phase1 --only live-tests --summary "$RUNNER_TEMP/summary.md"' \
    -v summary='test ! -f "$RUNNER_TEMP/summary.md" || cat "$RUNNER_TEMP/summary.md" >> "$GITHUB_STEP_SUMMARY"' '
    BEGIN {
      required["name: Live schedule"] = 1
      required["on:"] = 1
      required["on:/  workflow_dispatch:"] = 1
      required["on:/  schedule:"] = 1
      required["on:/  schedule:/    - cron: 41 9 * * *"] = 1
      required["permissions:"] = 1
      required["permissions:/  contents: read"] = 1
      required["concurrency:"] = 1
      required["concurrency:/  group: ${{ github.workflow }}"] = 1
      required["concurrency:/  cancel-in-progress: false"] = 1
      required["jobs:"] = 1
      required["jobs:/  live-schedule:"] = 1
      job = "jobs:/  live-schedule:/    "
      required[job "if: vars.TALARIA_LIVE_RUNNER == \047true\047"] = 1
      required[job "runs-on: talaria-live"] = 1
      required[job "timeout-minutes: 60"] = 1
      required[job "steps:"] = 1
      required["1/        uses: " checkout] = 1
      required["2/        run: rustup toolchain install"] = 1
      required["3/        run: cargo build --release --workspace --locked --bins --examples"] = 1
      required["4/        run: " gate] = 1
      required["5/        if: always()"] = 1
      required["5/        run: " summary] = 1
    }
    function reject(reason) {
      print reason
      rejected = 1
      exit 1
    }
    function require_entry(entry) {
      if (!(entry in required)) reject("unexpected workflow entry on line " NR ": " entry)
      delete required[entry]
    }
    /^[[:space:]]*(#|$)/ { next }
    {
      sub(/[[:space:]]+#.*/, "")
      sub(/[[:space:]]+$/, "")
      match($0, /^ */)
      indent = RLENGTH
      if (block_command) {
        if (indent != 10) reject("missing command after run block on line " block_command)
        sub(/^          /, "        run: ")
        indent = 8
        block_command = 0
      }
      if (indent <= 4) {
        if (indent == 0) section = $0
        if (indent == 2) subsection = $0
        if ($0 == "    - cron: \04741 9 * * *\047" || $0 == "    - cron: \"41 9 * * *\"") {
          $0 = "    - cron: 41 9 * * *"
        }
        entry = $0
        if (indent == 2) entry = section "/" $0
        if (indent == 4) entry = section "/" subsection "/" $0
        require_entry(entry)
        in_steps = (entry == job "steps:")
        next
      }
      if (!in_steps) reject("unexpected indentation on line " NR)
      if (indent == 6 && sub(/^      - /, "        ")) step++
      else if (indent != 8 || step == 0) reject("expected a step on line " NR)
      if ($0 ~ /^        name: / && !named[step]++) next
      if ($0 ~ /^        run: [|>][-+]?$/) {
        block_command = NR
        next
      }
      require_entry(step "/" $0)
      if ($0 ~ /^        (uses|run): /) command_line[step] = NR
    }
    END {
      if (rejected) exit 1
      if (block_command) reject("missing command after run block on line " block_command)
      if (step != 5) reject("expected five workflow steps")
      for (entry in required) reject("workflow is missing " entry)
      for (i = 2; i <= 5; i++) {
        if (command_line[i - 1] >= command_line[i]) reject("workflow steps are out of order")
      }
    }
  ' "$wf") || {
    fail "$problem"
    return
  }
  ok
}

OUTSIDE=$(mktemp -d)

case_run_all_pass
case_run_failure_continues
case_run_skip
case_run_informational
case_run_words
case_run_dirty
case_run_tree_change
case_run_usage
case_run_evidence
case_run_summary
case_allowed_docs
case_allowed_versions
case_allowed_rejects_deps
case_allowed_rejects_source
case_allowed_usage
case_gates_shape
case_gates_smoke
case_gates_paths
case_gate_contract_typify_guard
case_gate_long_session
case_gate_live_remote
case_gate_publish
case_gate_flag
case_gate_trailer
case_gate_scan
case_gate_demo_scenes
case_screenshot_steps_only
case_workflow
case_proof_gates_and_acceptance
case_live_schedule

if [ "$NRAN" -ne 30 ]; then
  printf 'RC_TESTS: FAILED (%s failed)\n' "$NFAIL"
  exit 1
fi
if [ "$NFAIL" -eq 0 ]; then
  printf 'RC_TESTS: PASSED (30 cases)\n'
  exit 0
fi
printf 'RC_TESTS: FAILED (%s failed)\n' "$NFAIL"
exit 1
