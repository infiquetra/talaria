# Workspace test determinism

Talaria's ten default-parallel workspace runs all failed on Linux at commit `7d28926fcbec82a757dcad9ae6eb0c28c6c11ecd`. Three test binaries accounted for all ten stops. Coverage also failed independently when a killed smoke-test helper left a partially written raw profile. Git 2.43.0 exposed a separate user-visible defect in the workflow save report. [Exploration #794](https://github.com/infiquetra/talaria/issues/794)

### Post-merge acceptance

| Check on the measured commit | Result |
| --- | --- |
| `cargo tree -i rustls-pemfile` and `cargo tree -i chrono` | Both exited 101 with `did not match any packages`. `cargo deny check advisories` exited 0 with `advisories ok`. |
| `cargo nextest run -p talaria-tui status_command` | 13 passed, 986 skipped, zero `LEAK` lines. |
| `tools/prepush.sh` | Exit 100 in coverage. Format and Clippy passed, the keystroke budget passed 1/1, and doctests passed 9/9. Of the 47 coverage-test failures, 38 were in workflow integration (37 runner tests and one skill-install test), one in the workflow save unit test, five in smoke integration, and one each in Hermes client redaction, app integration and terminal UI integration. The runner errors came from the fixture's 10-second condition wait and 12-second completion wait. [Runner fixture](../../crates/talaria-workflow/tests/integration/runner_execute.rs#L595) |
| Checks after the script stopped | The Clippy ban canary passed 1/1 when run separately. The base revision passed the whitespace and conflict-marker checks. The strict coverage merge and diagnostic percentage are recorded in section 2. |

## 1. Which tests failed across the ten runs?

The checkout matched the fetched `origin/main`. The Cargo target directory was empty at setup and reserved for this revision. Rust and Cargo were 1.98.1, Git was 2.43.0, cargo-nextest was 0.9.146 and cargo-llvm-cov was 0.9.1. The host had 24 logical CPUs available. The 1-, 5- and 15-minute load averages were **2.41 / 2.51 / 3.90** immediately before run 1 (06:57:04 UTC, uptime 5 days 13:21) and **8.51 / 7.85 / 6.92** after run 10 (07:13:40 UTC, uptime 5 days 13:38), on December 2, 2026. No other build or acceptance job was scheduled alongside the census.

To reproduce, point `CARGO_TARGET_DIR` at a fresh directory outside the checkout. The following loop records ten observations and continues after each failure. Keep the original exit status for every run.

```sh
logs=$(mktemp -d)
export CARGO_TARGET_DIR="$logs/target"
uptime
for n in $(seq -w 1 10); do
    rc=0
    cargo test --workspace >"$logs/workspace-$n.log" 2>&1 || rc=$?
    printf '%s %s\n' "$n" "$rc"
done
uptime
```

All exits were 101. Counts sum Cargo's final result for each executable reached. Cargo stops at the first failed executable. For example, the five runs that reached the app integration binary all passed its 25 `worktree_git` and eight `voice_client_transport` tests. None reached the command-line client's `flight_capture` binary or the workflow save test. [Cargo test execution](https://doc.rust-lang.org/cargo/commands/cargo-test.html#test-options)

| Run | Passed | Failed | Ignored | First failed binary | Failed tests |
| --- | ---: | ---: | ---: | --- | --- |
| 1 | 450 | 1 | 25 | `hermes-client --test redaction_properties` | Recorder flush |
| 2 | 420 | 4 | 6 | `hermes-client --test integration` | Audio size, speak, child session and provider count |
| 3 | 2,349 | 1 | 48 | `talaria-app --test integration` | Recovered turn, child assertion |
| 4 | 2,349 | 1 | 48 | `talaria-app --test integration` | Recovered turn, parent deadline |
| 5 | 2,349 | 1 | 48 | `talaria-app --test integration` | Recovered turn, parent deadline |
| 6 | 422 | 2 | 6 | `hermes-client --test integration` | Speak and child session |
| 7 | 2,349 | 1 | 48 | `talaria-app --test integration` | Recovered turn, parent deadline |
| 8 | 450 | 1 | 25 | `hermes-client --test redaction_properties` | Recorder flush |
| 9 | 422 | 2 | 6 | `hermes-client --test integration` | Speak and child session after refresh |
| 10 | 2,349 | 1 | 48 | `talaria-app --test integration` | Recovered turn, parent deadline |

The command above reproduces the census conditions. Each exact test can also be selected with `cargo test -p <package> --test <binary> -- <full-name> --exact`. These are the observed assertions and their immediate causes.

| Test | Evidence and fixture behavior |
| --- | --- |
| `secrets_tickets_and_url_bearer_paths_never_reach_flight_sink` | Runs 1 and 8 failed `assertion failed: writer.flush_within(Duration::from_secs(2))` before inspecting the recording. Each of 32 generated WebSocket calls writes through a real recorder to one private temporary directory. The fixture ties redaction correctness to a two-second queue and filesystem acknowledgement. A false result can also mean writer failure. Neither failure log preserves that distinction. [Assertion](../../crates/hermes-client/tests/redaction_properties.rs#L50) · [pinned writer's acknowledgement](https://github.com/infiquetra/flight-recorder/blob/b5ab2e81002a5010e08b92eea8284cd5c26eb5cc/crates/flight-recorder/src/writer.rs#L368) |
| `audio_relay::local_audio_accepts_requests_larger_than_the_normal_json_limit` | Run 2 failed `request.len() > 8 * 1024 * 1024`, followed by `"audio relay request failed"` at line 271. The fake server treats the first connection as the upload. Its reader accepts a complete header with no body when there is no content length. [Reader](../../crates/hermes-client/tests/integration/audio_relay.rs#L37) · [first connection](../../crates/hermes-client/tests/integration/audio_relay.rs#L259) |
| `audio_relay::remote_authenticates_refreshes_and_redacts_errors` | In runs 2 and 6 the first request failed `req.starts_with("POST /prefix/api/audio/speak?profile=p%2Fq ")` and the token stayed at its old fixture value (line 147). Run 9 reached the third connection but failed the refreshed authorization-header assertion at line 139 and the peer join at line 151. The fixture advances its script on each accept. [Request sequence](../../crates/hermes-client/tests/integration/audio_relay.rs#L123) |
| `audio_relay::remote_reads_a_child_session_with_the_selected_profile_after_refresh` | Runs 2 and 6 failed `request.starts_with(route)` on the first connection (line 174). Run 9 failed the same assertion on the third (line 187). The client then reported `could not complete the remote operation` at line 203. [Child-session sequence](../../crates/hermes-client/tests/integration/audio_relay.rs#L170) |
| `concurrency_probe::engine::offline::provider_counts_concurrency` | Run 2 saw `unexpected_routes: 2` with 0 expected before the fixture sent its invalid route. Two turn requests and one auxiliary request were counted as expected. Any other nonempty request can increment the shared counter for that listener. [Assertion](../../crates/hermes-client/tests/concurrency_probe/offline.rs#L462) · [routing and counter](../../crates/hermes-client/tests/concurrency_probe/provider.rs#L115) |
| `acp_wire::failed_tool_then_recovery_stays_working_until_end` | Run 3's isolated child reported `timed out waiting for recovered turn completion` at line 36, propagated at `acp_harness.rs:100`. Runs 4, 5, 7 and 10 reported `ACP_TRACE_INCOMPLETE timeout` and `isolated test timed out` at line 71. The child gives the Agent Client Protocol (ACP) row five seconds to become done. The parent kills the isolated child at 20 seconds. Both mock and app synchronously create and sync a file per trace event on the measured protocol path. In run 3, the mock recorded its eleventh event (`mock_write_begin`) at 14,992,228 microseconds without its corresponding flush completion. The last app event was an update, before the prompt response. The trace identifies the observation gap but cannot establish what the app would do after the deadline. [Child wait](../../crates/talaria-app/tests/integration/acp_wire.rs#L328) · [parent deadline](../../crates/talaria-app/tests/support/acp_harness.rs#L60) · [trace file sync](../../crates/talaria-app/src/acp/fixture_trace.rs#L17) · [mock write sequence](../../crates/talaria-app/src/bin/mock_acp_agent.rs#L30) |

## 2. Which smoke helper wrote which coverage files?

The default workspace coverage command ran **5,739 tests across 77 binaries**. It passed 5,692, failed 47 and skipped 153. A separate strict merge of those same profiles also failed. Merging the readable profiles for diagnosis yielded **83.70% line coverage** (215,158 lines, 35,061 missed). The strict gate produced no percentage. Local and CI coverage use the same 80% floor. [Pre-push command](../../tools/prepush.sh#L39) · [CI command](../../.github/workflows/ci.yml#L150)

- **Truncated file in the coverage directory.** The actual collection pattern ended in `794-%p-%24m.profraw`. LLVM expands the process ID and the executable's merge signature; each observed child had a distinct filename. A normally exiting `fake-hc` wrote 3,792 readable bytes. The baseline had 47 such files, two empty files and one 3,456-byte file of the same signature. `llvm-profdata show` rejected the latter with `invalid instrumentation profile data (file header is corrupt)`. [LLVM profile naming](https://clang.llvm.org/docs/SourceBasedCodeCoverage.html#running-the-instrumented-program)
- **How the file gets cut short.** The rejection fixture launches four private `fake-hc connect` children. On a rejected hello or attach reply, the parent calls `kill()` and waits while the helper can already be returning from `main`. A system-call trace of the exact instrumented test showed three `SIGKILL` deliveries and matching wait statuses. Two killed children left empty files and one left no file. The fourth exited and left a readable 3,792-byte profile. All three children in the successful framed-input control wrote readable profiles. Killing a separate helper blocked on its next input frame produced exit by signal 9 and no file. These controls distinguish interruption before profile creation from interruption during the exit handler's write. [Rejection fixture](../../tools/smoke/tests/integration/hc_cli.rs#L625) · [parent cleanup](../../tools/smoke/src/terminal.rs#L425) · [helper returns](../../tools/smoke/tests/support/fake_hc.rs#L190)
- **Two valid files under `tools/smoke/`.** Both were 2,520 bytes. Their symbols identified `fake_tmux`. The test `tmux_cli::session_exists_follows_the_exit_status_for_both_error_texts` calls a wrapper twice with `env_clear()` and inherits the package working directory. Tracing it showed two relative `openat(AT_FDCWD, "default_…profraw", …)` calls. Clearing `LLVM_PROFILE_FILE` activates the instrumented Rust binary's fallback filename. The selector fixture also clears the variable but explicitly changes into its private directory. The existing `child_profile` checks for the literal substring `%m` and chooses its private fallback for this run's `%24m`. [Two wrapper calls](../../tools/smoke/tests/integration/tmux_cli.rs#L119) · [environment clearing](../../tools/smoke/tests/integration/tmux_cli.rs#L16) · [wrapper executable](../../tools/smoke/tests/support/tmux_fake.rs#L28) · [selector directory](../../tools/smoke/tests/integration/selector.rs#L29) · [profile helper](../../tools/smoke/tests/support/mod.rs#L1475) · [Cargo working directory](https://doc.rust-lang.org/cargo/commands/cargo-test.html#working-directory-of-tests)

A worktree-wide search also found 64 package-relative profiles under `crates/talaria-cli/` and 22 under `tools/bench/`. Their timestamps fell within the baseline gate. A sample of each signature decoded to the Talaria executable and the benchmark's `fake_tui`, respectively. The command-line fixture's warm-up clears its environment in its inherited directory. The benchmark also launches a fake terminal executable. All 86 were removed along with the two baseline and two traced tmux profiles. A final physical search found zero raw profiles anywhere in the checkout. [Warm-up](../../crates/talaria-cli/tests/support/mod.rs#L33) · [benchmark fixture](../../tools/bench/tests/integration/harness.rs#L71)

A second coverage run restricted to the framed-rejection case passed 1/1 (683 skipped) and merged successfully. Which point the signal interrupts during exit determines whether that invocation leaves a bad file. The workspace gate still failed.

To reproduce the profile attribution after the workspace coverage run, inspect the `*.profraw` in its `llvm-cov-target` with the pinned toolchain's `llvm-profdata show --all-functions`. Run the instrumented smoke integration binary from `tools/smoke`, with `LLVM_PROFILE_FILE` pointing at an empty directory and ending in `%p-%24m.profraw`. Select the named rejection, successful framed-input, and tmux tests individually with `--exact`. On Linux, `strace -f -e trace=execve,openat,kill,wait4` correlates the child, signal and destination. The baseline and tracing controls were inventoried separately. Git ignores raw profiles, so cleanliness requires a physical file search as well as Git status. [Ignore rule](../../.gitignore#L49)

## 3. What changes between Git versions?

The workflow snapshot saves the same files on Git 2.43.0 and 2.56.1. On 2.43.0 Talaria can report a successful save without naming an embedded repository that it skipped. An embedded repository is *unborn* when it has been initialized but has no commit.

This Linux fixture uses a fresh repository with one committed file. Set `GIT` to the absolute path of the binary under test.

```sh
root=$(mktemp -d)
"$GIT" init -q "$root/repo"
cd "$root/repo"
touch seed
"$GIT" add seed
"$GIT" -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm seed
"$GIT" init -q nested
export GIT_INDEX_FILE="$root/probe.index"
"$GIT" read-tree HEAD
LC_ALL=C "$GIT" add --all --ignore-errors -- :/
echo "$?"
"$GIT" write-tree
"$GIT" rev-parse 'HEAD^{tree}'
touch work.txt
LC_ALL=C "$GIT" add --all --ignore-errors -- :/
"$GIT" ls-tree -r --name-only "$("$GIT" write-tree)"
unset GIT_INDEX_FILE
"$GIT" diff --cached --exit-code
```

| Observation | Git 2.43.0 | Git 2.56.1 |
| --- | --- | --- |
| Exit status of `add --ignore-errors` | 1 | 1 |
| Diagnostic for the unborn repository | `error: 'nested/' does not have a commit checked out` | Same first line, then `error: unable to index file 'nested/'` |
| Only `nested/` present | Written tree equals the original tree | Same |
| Readable change alongside `nested/` | Tree contains `seed` and `work.txt`. Original index has no staged change. | Same |

Git introduced the extra diagnostic in 2.53. The upstream change moved the check for the nested commit and updated Git's own test to expect the second line. The 2.55 source includes the change. The two binaries exercised here were 2.43.0 and 2.56.1. [Upstream Git change and regression test](https://github.com/git/git/commit/6fe288bfbcbbabc3d399dd71f876dccf71affff0)

- **Workflow saves.** Talaria sets the C locale and accepts exit 1 so that it can still write a partial snapshot. Its parser recognizes the second diagnostic and a directory permission warning. The first diagnostic alone yields no entry for `nested`. This affects the returned skipped list, the commit body and the journal note, including when nothing readable changed and no branch was made. [Parser](../../crates/talaria-workflow/src/worktree/git/save.rs#L120) · [temporary index and commit message](../../crates/talaria-workflow/src/worktree/git/save.rs#L216) · [journal consumer](../../crates/talaria-workflow/src/journal/durable.rs#L297)
- **Affected assertions.** In `a_path_git_cannot_read_is_left_out_and_everything_else_is_saved`, line 576 compares the skipped paths, lines 578–589 check the commit and note, and line 597 checks the nested-only case. The file membership assertions at lines 568–574 and the absence of a branch at line 596 are portable. The parser unit test supplies both diagnostic lines in one string, which cannot detect the 2.43 case. [Real Git assertions](../../crates/talaria-workflow/src/worktree/git/save.rs#L568) · [synthetic input](../../crates/talaria-workflow/src/worktree/git/save.rs#L601)
- **App worktree creation.** `name_race_retries_once` checks the suffixed branch. The production retry depends on Git writing `already exists`. Both binaries returned 128 for a claimed nonempty directory, 255 for an existing branch and 0 for the suffixed retry. Check `git worktree list --porcelain`, `git show-ref --verify` and the original directory's contents. Both versions created the originally requested branch before rejecting the occupied directory, despite the comment at line 527. [Retry decision](../../crates/talaria-app/src/worktree/prepare.rs#L524) · [test](../../crates/talaria-app/tests/integration/worktree_git.rs#L442)
- **Other worktree error checks.** The workflow non-repository test derives its expected suffix from the installed Git. Both versions returned 128. Testing the failed operation, absence of its worktree and sidecar, and Talaria's own context makes that check independent of Git's prose. The app fetch and workflow recovery tests check messages Talaria supplies. [Non-repository fixture](../../crates/talaria-workflow/tests/integration/worktree_isolation.rs#L180) · [fetch](../../crates/talaria-app/tests/integration/worktree_git.rs#L119) · [recovery](../../crates/talaria-workflow/tests/integration/worktree_recovery.rs#L154)

## 4. Which results cross into product behavior?

The Git skipped-path result is a confirmed product reporting defect. The focused workflow save test exited 101 on Git 2.43.0 and passed on 2.56.1 using the same checkout and target. The occupied-directory branch described above is a second product effect on both versions. Neither depends on simultaneous Rust tests.

The repeated test failures expose three fixture boundaries.

- **Loopback network.** A disposable listener on `127.0.0.1:0` with no client of its own accepted two unsolicited `GET / HTTP/1.1` requests from loopback in 85 seconds. A separate `strace -f -yy -s 24 -e trace=accept4,recvfrom,recvmsg cargo test -p hermes-client --test integration` run saw that same request on the threads of three failing channel tests. Two panicked at the server's WebSocket handshake. That run had 338 passed, five failed and six ignored. The original audio fixtures discarded the offending request or asserted only on its size, so the census cannot identify those particular senders. The observed traffic suffices to break a fixture that grants the first accepted connection the role of its client. [First accepted WebSocket](../../crates/hermes-client/tests/support/peer.rs#L111) · [audio peer](../../crates/hermes-client/tests/integration/audio_relay.rs#L123)
- **Trace writes.** The recovered-turn test uses private directories and processes. With the exact test selected after the census, the default filesystem passed in 4.62 seconds and a memory-backed temporary directory passed in 0.90 seconds. In a controlled run of the same binary, delaying each file synchronization by 700 ms still passed both variants. At 1,500 ms it reproduced the parent's 20-second timeout. All 21 observed file synchronization calls in that run targeted fixture trace files. Trace latency alone can therefore produce this failure. The original traces are incomplete. The application would need to receive and publish the terminal response before a contradictory state could be attributed to it. [Application receipt and publication](../../crates/talaria-app/src/acp/service.rs#L724) · [prior investigation](../engineering-journal/LEARNINGS.md#L2448)
- **Recorder flush.** The redaction property passed alone with a fixed generator seed of 794 on both disk-backed and memory-backed temporary directories (0.22 and 0.20 seconds). Its census failures establish a missed acknowledgement. They provide no evidence of a credential in the recording or of another test sharing the writer. The underlying cause of the missed acknowledgement remains unresolved. [Test and final reader](../../crates/hermes-client/tests/redaction_properties.rs#L109)

The focused app worktree and voice transport modules passed 25/25 and 8/8 after the census. The command-line flight capture binary passed 10/10. These controls cover the tests that earlier failures prevented Cargo from reaching. The redaction and ACP comparisons each changed only the temporary storage location within their pair.


The earlier verification also recorded three classes worth distinguishing from the ten-run sample. [Original verification](https://github.com/infiquetra/talaria/pull/793)

| Earlier observation | What the fixtures establish | What would identify the cause |
| --- | --- | --- |
| `talaria-app --test integration`, `worktree_git::launch_git_fsmonitor_override_ignores_positional_pair` panicked with `one status`. | Each test has a private repository and wrapper log. The test discards the result of running Git before searching that log. The shell writes argument files under its own fixture. The error identifies a missing invocation and discards the reason. [Fixture](../../crates/talaria-app/tests/integration/worktree_git.rs#L775) · [log writer and assertion](../../crates/talaria-app/tests/integration/worktree_git.rs#L1007) | Preserve the result or operating-system error before checking the arguments. Failure to execute a recently written wrapper is one candidate. The GitHub CLI runner already handles Linux's `ETXTBSY` (text file busy) in that situation. [Git spawn](../../crates/talaria-app/src/worktree/git.rs#L193) · [comparison](../../crates/talaria-app/src/review/gh.rs#L309) |
| Same binary, `voice_client_transport::remote_worker_refuses_before_starting_helper_or_contacting_relay` failed the 100 ms `listener.accept()` timeout assertion. | The listener stays bound to its own loopback port. The worker refuses synchronously before starting a helper or relay task. The assertion conflates an incoming connection with an accept error. Other fixtures release a port before asking a client to connect to it. [Voice fixture](../../crates/talaria-app/tests/integration/voice_client_transport.rs#L32) · [worker guard](../../crates/talaria-app/src/voice/relay.rs#L109) · [connector fixture](../../crates/talaria-app/tests/integration/connectors_service.rs#L34) · [settings fixture](../../crates/talaria-app/tests/integration/settings_service.rs#L163) | Capture the accepted peer and request, or the operating-system error. The old log contains neither. Address reuse is a plausible mechanism, with no identified caller in that run. |
| `talaria-cli --test flight_capture`: the masked-input and leading-space draft cases counted 0 events instead of 2. The idle case counted 7 cast rows instead of 6. | Each child gets a private home, gateway, pseudo-terminal and flight directory. The idle helper watches terminal bytes, while the recorder publishes queued rows separately. The masked/mark assertions read disk after signal exit 143. Signal shutdown gives the writer 250 ms and discards its completion result. [Fixture and exit](../../crates/talaria-cli/tests/flight_capture.rs#L18) · [assertions at 139](../../crates/talaria-cli/tests/flight_capture.rs#L139), [214](../../crates/talaria-cli/tests/flight_capture.rs#L214), [300](../../crates/talaria-cli/tests/flight_capture.rs#L300) · [terminal settling](../../crates/talaria-cli/tests/support/mod.rs#L439) · [signal shutdown](../../crates/talaria-cli/src/args.rs#L73) | Match the extra cast row to its frame. For missing events, retain the writer's completion result and compare orderly quit against signal shutdown after the same input. The existing mark test waits for the persisted mark. [Draw and enqueue](../../crates/talaria-cli/src/run.rs#L4897) · [mark control](../../crates/talaria-cli/tests/flight_capture.rs#L230) |

## 5. Which defects can ship independently?

These are issue drafts for operator review. Each verification keeps normal test parallelism and reports the first failure.

### [DEFECT] Report unborn nested repositories in workflow saves on Git 2.43

Fix `unreadable_paths` to recognize the complete C-locale diagnostic `error: '<path>/' does not have a commit checked out`. Preserve embedded quotes and newlines, strip the directory suffix, and deduplicate when Git emits both lines. Keep accepting the partial `git add` exit status. Add parser cases for old-only and paired diagnostics. Run the existing save test on Git 2.43.0 and 2.56.1. Both must save readable changes, preserve the original index and HEAD, and name the skipped path exactly once in the result, commit message and note. With only an unborn repository present, expect the path and no new branch. [Implementation](../../crates/talaria-workflow/src/worktree/git/save.rs#L120) · [regression test](../../crates/talaria-workflow/src/worktree/git/save.rs#L545)

### [DEFECT] Keep a claimed worktree directory from leaving an unused branch

The app's single retry can succeed with a suffix while the failed `git worktree add -b` leaves the original branch behind. Add the claimed-directory and already-owned-branch cases to `name_race_retries_once`. First add a detached worktree at the requested path and base commit. After that succeeds, create the branch inside the owned worktree. On a branch collision, remove only the newly created detached worktree, then apply the existing single suffix retry. Preserve any competing branch and its tip. Verify the original directory contents, any competing branch tip, `git show-ref` and `git worktree list --porcelain` after each race on both Git versions. A successful retry must leave exactly the intended new branch and worktree. [Retry and cleanup](../../crates/talaria-app/src/worktree/prepare.rs#L498) · [race fixture](../../crates/talaria-app/tests/support/git_fixture.rs#L139) · [assertion](../../crates/talaria-app/tests/integration/worktree_git.rs#L442)

### [DEFECT] Keep deliberately killed fake-hc processes out of the coverage merge

Give just the framed-rejection fixture's subprocesses a private absolute `LLVM_PROFILE_FILE` pattern under their owned temporary directory. Keep production kill/wait behavior and coverage of the parent error path. Keep successful fake-hc children on the collector's pattern. Add a control that rejects hello or attach, checks the returned error and child termination, and independently checks that every profile left in the collector passes `llvm-profdata show`. Run the focused rejection and successful framed-input cases under `cargo llvm-cov nextest -p smoke`, then perform the ordinary strict workspace merge. No invalid input may enter the collector. [Wrapper builder](../../tools/smoke/tests/integration/hc_cli.rs#L57) · [negative cases](../../tools/smoke/tests/integration/hc_cli.rs#L623) · [child termination](../../tools/smoke/src/terminal.rs#L425)

### [DEFECT] Route scrubbed smoke-helper coverage away from the package directory

Pass the parent's absolute, process-specific coverage pattern through the two direct tmux invocations. Use a pattern in the fixture's own directory when no usable parent pattern exists. Extend the existing helper to recognize the actual numbered merge specifier (`%24m`) as well as `%m`; keep escaped percent signs literal. Use the same helper for selector subprocesses that clear their environment. Test valid numbered patterns, absent or relative paths, and escaped specifiers. Start with an empty package directory, run the tmux error-text and selector cases under coverage, verify helper symbols in a readable profile, and physically search `tools/smoke` for raw profiles. Expect zero. [Scrubbed invocation](../../tools/smoke/tests/integration/tmux_cli.rs#L17) · [selector](../../tools/smoke/tests/integration/selector.rs#L27) · [shared helper](../../tools/smoke/tests/support/mod.rs#L1475)

### [DEFECT] Identify the intended loopback client before advancing scripted replies

Give the audio and channel fixtures an explicit connection identity. Where both endpoints are constructed by the test, pair the accepted socket to the originating socket. For HTTP fixtures, reject an unrelated root request without consuming an expected reply; keep validating the method, route, body, authentication and order of the actual client. In the provider test, count unsupported requests belonging to the fixture independently of ambient root probes. For the voice refusal assertion, check whether the designated relay received a call and report accept errors separately. Add a deterministic case that sends an unrelated root GET before and during the scripted exchange. The real refresh, child-session read and large upload must succeed, and the provider's deliberately invalid request must still increment the expected counter. Run the two integration binaries with default parallelism. [Audio fixtures](../../crates/hermes-client/tests/integration/audio_relay.rs#L123) · [WebSocket pair](../../crates/hermes-client/tests/support/peer.rs#L111) · [provider assertion](../../crates/hermes-client/tests/concurrency_probe/offline.rs#L462) · [voice refusal](../../crates/talaria-app/tests/integration/voice_client_transport.rs#L59)

### [DEFECT] Remove synchronous diagnostic file writes from ACP protocol timing

The recovery test writes a separate file and waits for filesystem synchronization inside each mock write and application update. Buffer the bounded per-process trace in memory and publish it outside the measured protocol exchange. Preserve event order, the existing event allowlist, and explicit reporting when a child exits before publishing. Keep both failure/recovery variants and the existing completion deadlines. Verify the failed tool leaves the row working until the terminal response, that the row reaches done after that response, and that an incomplete trace stays visibly incomplete. Exercise both the exact test and the whole app integration binary on ordinary temporary storage. [Writer](../../crates/talaria-app/src/acp/fixture_trace.rs#L17) · [mock](../../crates/talaria-app/src/bin/mock_acp_agent.rs#L30) · [variants and assertions](../../crates/talaria-app/tests/integration/acp_wire.rs#L307)

### [DEFECT] Verify persisted redaction cases after recorder completion

The redaction property can fail before reading a single recorded value. Retain the 32 generated request/reply cases, collect their identities and forbidden values, close the client and call the writer's normal fallible `finish(0)`. Check the completed bundle contains each expected pair and the visible control text, and scan its events and blobs for every forbidden value. Preserve the existing HTTP and private-method checks. A missing pair, an injected recording error or an unredacted fixture value must each fail for its own reason. Run the named integration target and default-parallel workspace tests; keep the recorder's bounded-shutdown contract in its own tests. [Per-case deadline](../../crates/hermes-client/tests/redaction_properties.rs#L56) · [normal completion](../../crates/hermes-client/tests/redaction_properties.rs#L109) · [writer contract](https://github.com/infiquetra/flight-recorder/blob/b5ab2e81002a5010e08b92eea8284cd5c26eb5cc/crates/flight-recorder/src/writer.rs#L397)
