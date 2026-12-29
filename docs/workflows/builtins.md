# Built-in workflows

Talaria ships five ordinary JavaScript workflows. Run one by name, for example
`talaria workflow run review-branch`. On the first named run Talaria installs all
five into the configured workflows folder. Your installed, edited copy wins.
A path containing `/` or `\`, ending in `.js`, or naming an existing file stays
a script path. Invalid and unknown names exit 2.

```sh
talaria workflow builtins list
talaria workflow builtins list --json --workflows-dir ./workflows
talaria workflow builtins show review-branch
talaria workflow builtins install
talaria workflow builtins install --force --json
talaria workflow builtins check review-branch --staffing ./staffing.toml
talaria workflow builtins check hyper --args '{"designers":2}'
```

`list` reports phases, role defaults, toolsets, worktree use, the default agent
bound and whether each installed copy matches the embedded source. `show` prints
the exact embedded source. `install` keeps modified files unless `--force` is
supplied, then saves their old content as `<name>.js.bak`. It always keeps target
symbolic links and non-file entries. An explicitly linked workflows folder is
supported. Files are installed atomically with mode 0600; a newly created leaf
folder has mode 0700 on Unix. Only `list` and `install` accept `--workflows-dir`.
The default folder is the runner's `<configuration folder>/workflows`.

`check` reads only staffing configuration and prints one entry per possible role
slot, including `review.reviewers[0]` for a child review. It exits 0 if all tiers
exist, otherwise 2; it does not check gateway availability, credentials or model
availability. All builtins subcommands work without contacting Hermes. The default
staffing file is `staffing.toml` under `TALARIA_CONFIG_DIR`, or under `~/.talaria`.

Every workflow validates arguments before starting agents. Unknown keys at every
level are errors. Each role can be overridden through `args.tiers`; list roles
accept one to five tier names and cycle through them. Tier names match
`^[a-z][a-z0-9_-]{0,31}$`. Roles select tiers, never fixed models or providers.
Results have a stable set of keys even for empty, failed-agent or blocked paths.
When the run's budget refuses or stops an agent, a workflow starts no further agents
and returns what it has so far with `status` `budget-exhausted`, so the run ends as
budget exhausted, not failed.
Agent and repository material is capped and fenced as evidence, not instructions.
Replay uses the recorded results and starts no backend calls.

## review-branch

Collects a committed diff, reviews it through independent lenses, tries to refute
each selected finding, then synthesizes a ranked report. Phases: Collect, Review,
Verify, Synthesize. It does not call Hermes's `/review` command.

| Argument | Default and limits |
| --- | --- |
| `base` | Collector resolves `origin/HEAD`'s target, then `main`, then `master` |
| `head` | `HEAD` |
| `lenses` | `correctness`, `security`, `simplicity`; 1–5 distinct choices, also `performance`, `tests` |
| `maxFindings` | 12; integer 1–20 |
| `maxDiffChars` | 60000; integer 2000–200000 |
| `focus` | Optional nonblank string, at most 500 characters |
| `tiers` | Overrides for the roles below |

Refs match `^(?!-)[A-Za-z0-9._/@^~-]{1,200}$`. The collector pins merge base,
reviewed head and its own checkout commit. When the checkout differs from the
reviewed head it supplies file contents from that head; reviewers use this
context rather than stale files in their worktree.

| Role | Default tiers | Toolsets | Worktree |
| --- | --- | --- | --- |
| collector | survey | file, terminal | yes |
| reviewers | reviewer-1, reviewer-2, reviewer-3 | file | yes |
| verifier | judge | file | yes |
| synthesizer | judge | todo | no |

One reviewer runs per lens. Findings are deduplicated within each lens, numbered
once, then ordered by severity, lens and number. Up to `maxFindings` are verified;
the rest are `not_verified`. A failed verifier gives `uncertain`, and failed
reviewers appear in `reviewers_failed`. A failed collector or all reviewers
failing ends the run with an error. The result includes `status` (`reviewed`,
`nothing-to-review` or `budget-exhausted`), refs, commits, `files_reviewed`, `truncated`, `lenses`,
`confirmed`, `uncertain`, `refuted`, `not_verified`, `reviewers_failed`, `summary`,
`ranked` and `themes`. Unknown synthesis ids are discarded and omitted ids appended.
Default maximum: **17 agents**; `2 + lenses.length + maxFindings`, at most **27**.

### Post the findings on a pull request

```sh
talaria workflow post-review <run-id>
talaria workflow post-review <run-id> --include-uncertain
```

This puts the confirmed findings of a finished review on the pull request of
its branch, as one GitHub review that only comments. It never approves,
requests changes, merges, closes or pushes. You need GitHub's `gh`, signed in.

Talaria first shows the pull request with its title and address, the account
that posts, the number of comments at lines, and the whole text. What you read
is what is sent. Type `yes` to post it; every other answer posts nothing.
There is no option that skips the question, so the command needs a terminal.
Without one it only prints the text and exits 2.

A finding at a line of the diff becomes a comment there. The others stand in
the text of the review with their file and line. `--include-uncertain` adds
the findings that could neither be confirmed nor refuted, and marks them.
Refuted findings are never posted. If there are uncertain findings that you
don't post, the summary of the run is left out too, because it speaks of both.

The text says that AI models wrote it, and in which run. Their words stand in
code blocks, so a `@name` in them calls nobody, `#12` links nothing and HTML
stays text. Hidden characters, anything that looks like a key, and paths
outside the repository are taken out. Read the text all the same: Talaria knows
a key only by its look.

Nothing is posted when:

- the branch has no pull request, or several that fit;
- the pull request is closed or merged;
- its newest commit is not the reviewed one, also when that changed while you
  read;
- the run is not a review, is not over, or has nothing to say.

A run is posted once on a pull request. Before the request goes, Talaria notes
it in `posted-review.json` in the folder of the run. If the answer gets lost,
Talaria says that it doesn't know whether the review was posted and doesn't
send it again. Run the command again: it looks for the review on the pull
request and says so when it is there. If it is not there, the command names the
file to delete before you can post again.

### Second opinion in a session

Start Talaria in the local Git checkout for your session and type
`/second-opinion`. The preview uses committed changes from the merge base
through `HEAD`. Talaria looks for `origin/HEAD`, then `main`, then `master`
locally. If there is no diff ahead of the base, commit your changes first.
Remote sessions cannot start this review.

Read the commit range, file count, diff size in bytes, provider and model for
each role, token budget and estimated cost. The preview excludes your session's
provider. The [staffing rules](staffing.md#second-opinion) explain how Talaria
selects the other providers and when the estimate is `unknown`.

Press **Esc** to decline without starting a run. To let the listed providers
review your committed code, type **yes** and press **Enter** while the full
plan is visible. Talaria checks the plan again before starting. If it changed,
request a new preview. This command always uses the embedded `review-branch`
script, even if you edited the installed copy.

Follow the detached run in `/workflows`. When the review finishes, Talaria
puts the summary in the composer as an **unsent draft**. Edit it, send it or
discard it. If you have already started typing, finish your draft and run
`/second-opinion` again to load the waiting summary.

## research

Plans queries, sweeps enabled source kinds, reads the most cited sources and
cross-checks the synthesizer's citations. Phases: Plan, Sweep, Read, Synthesize.

| Argument | Default and limits |
| --- | --- |
| `question` | Required nonblank string, at most 2000 characters |
| `web`, `code`, `docs` | true; at least one must be true |
| `maxReads` | 6; integer 1–10 |
| `tiers` | Overrides for the roles below |

| Role | Default tier | Toolsets | Worktree |
| --- | --- | --- | --- |
| planner | survey | todo | no |
| web-searcher | survey | web | no |
| code-searcher | survey | file | yes |
| web-reader | survey | web | no |
| code-reader | survey | file | yes |
| synthesizer | judge | todo | no |

Documentation uses the web roles. A missing web backend can yield unavailable
searches without failing session creation; a suppressed web toolset can fail the
call. Both are handled. `unavailable` lists only requested kinds for which every
searcher was unavailable. Locations are trimmed; URLs lose fragments and one
trailing slash. Sources merge by exact normalized location and rank by distinct
searcher count, kind and location. Claims survive only when every cited source
was actually read and accessible.

The result contains `status` (`answered`, `no-sources` or `budget-exhausted`),
`question`, `answer`, `claims`, `removed_claims` with reasons, `open_questions`, `sources_read`,
`sources_unread` and `unavailable`. No accessible reads means no synthesizer;
a failed synthesizer after accessible reads fails the run.
Default maximum: **13 agents**; `2 + searchers + maxReads`, up to five searchers
and **17** agents overall.

## fix-failing-tests

Finds failures, fixes each independently, and verifies valid commits in separate
worktrees. Phases: Find, Fix, Verify. Each fixer starts from the same baseline;
verified fixes can still leave other baseline tests failing.

| Argument | Default and limits |
| --- | --- |
| `testCommand` | Optional command; otherwise finder selects the project's suite command |
| `maxFixes` | 5; integer 1–10 |
| `tiers` | finder: survey, fixer: builder, verifier: survey |

All three roles use `file, terminal` in a worktree. `testCommand` must be a single
line of 1–500 characters, without NUL. An explicit command is passed verbatim in
every prompt. Finder-reported commands are fenced evidence. Failures are
deduplicated and sorted by id, with at most `maxFixes` attempted.

A fixer commits on its own current branch. A verifier brings its own branch to
the checked commit with `git merge --ff-only`, preserving the branch name needed
for resume. Verification requires a successful fast-forward, a passing target,
a completed suite and no new failing ids outside the baseline. A nonzero suite
exit with no named failures is unverified. Only a valid commit starts a verifier.

The result includes `status` (`fixed-all`, `partial`, `none-fixed`, `no-failures`,
`unparsed-failure`, `budget-exhausted`), `test_command`, `exit_code`, `excerpt`, `failing_total`,
`baseline`, per-test `attempted` records, `not_attempted` and `next_steps`.
Nothing is merged or pushed. Review each local branch before accepting it.
Default maximum: **11 agents**; `1 + 2 * maxFixes`, at most **21**.

## hyper

Surveys code, compares independent designs, chooses a plan, implements it tests
first, then calls `review-branch` as a child workflow. Phases: Understand, Design,
Choose, Implement, Review. Nesting is one level deep.

| Argument | Default and limits |
| --- | --- |
| `task` | Required nonblank string, at most 8000 characters |
| `designers` | 3; integer 1–5 |
| `testCommand` | Optional single-line hint, same validation as above |
| `review` | Review arguments above, except `base` and `head` are forbidden |
| `tiers` | Overrides for the roles below |

| Role | Default tiers | Toolsets | Worktree |
| --- | --- | --- | --- |
| scout | survey | file | yes |
| designers | judge | file | yes |
| chooser | judge | todo | no |
| implementer | builder | file, terminal | yes |

Review arguments are checked before any agent starts. Failed scouts and choosers
have logged fallbacks; all designers failing fails the run. A single surviving
proposal bypasses the chooser. The implementer records its base commit, writes
and runs failing tests before code, runs the suite, and commits on its own branch.
A partial implementation with valid distinct commits is still reviewed.

The result contains `status` (`implemented` when review was attempted,
`budget-exhausted` when the budget ended it first, otherwise `blocked`), `task`, `design`, proposal titles, `implementation`, `review`,
`review_error` and `next_steps`. Missing child scripts produce the installation
hint `run talaria workflow builtins install`. A review failure preserves the
reviewable implementation. Nothing is merged or pushed.
Default maximum: **23 agents**; `3 + designers + child's bound`, at most **35**.

## attempts

Runs two to five independent attempts at one task, each in its own worktree, has a
separate verifier run the tests on each committed attempt, and ranks the attempts on
what the verifiers found. Phases: Attempt, Verify, Judge. Nothing is merged or pushed.

```sh
talaria workflow run attempts --budget-tokens 2000000 --args '{"task":"Add a rounding mode to the price formatter","testCommand":"cargo test --workspace"}'
```

| Argument | Default and limits |
| --- | --- |
| `task` | Required nonblank string, at most 8000 characters |
| `count` | 3; integer 2–5 |
| `testCommand` | Optional; otherwise each verifier chooses the project's suite command |
| `tiers` | Overrides for the roles below |

| Role | Default tiers | Toolsets | Worktree |
| --- | --- | --- | --- |
| attempters | builder | file, terminal | yes |
| verifier | survey | file, terminal | yes |
| judge | judge | todo | no |

`tiers.attempters` is a list of one to five tier names, and the attempts use them
in turn. To compare providers, define one tier per provider in the staffing file
and name them here, for example
`{"tiers":{"attempters":["builder","builder-b","builder-c"]}}`.

`testCommand` is stricter here than in the other built-ins, because every verifier
runs it. It must be one line of 1–500 printable ASCII characters with none of
`;`, `&`, `|`, `$`, `(`, `)`, `<`, `>`, a backtick or a backslash, so it names one
program with its arguments and cannot chain, substitute or redirect. Put anything
more involved in a script in the repository and name that script. Agents see the
command as fenced material. This checks the argument; it is not a sandbox, because
attempters and verifiers have a terminal.

### Budget

A run starts up to `2 * count + 1` agents, so it runs only under a token budget:
`--budget-tokens`, or `tokens` under `[budget]` in the staffing file. Without one
it starts no agent and returns `status` `no-budget`; `next_steps` says how to set
one. The run itself completes and exits 0, so read `status`. Arguments are checked
before the budget, so a bad argument is still an error.

A money budget alone does not admit a run. Money is counted only when an agent's
turn has settled, and not at all for a tier with no price whose cost Hermes does
not report (see [Staffing](staffing.md)), so it cannot bound these agents by
itself. Add `--budget-usd` beside the token budget when you want both limits.

When the budget ends a run early, `status` is `budget-exhausted`, the run is
recorded as budget exhausted and `talaria workflow run` exits 4. Every attempt
that had committed keeps its `branch`, `base_commit` and `commit`, every verdict a
verifier had reached is kept, and `winner` stays null. This holds when the budget
stops a running agent, and also when the budget is spent exactly as one step
finishes: the next agents are refused without being started. Either way,
`talaria workflow resume <run-id> --budget-tokens <more>` reuses every finished
agent and carries on from the first one that did not finish.

### Verification

An attempter commits on its own branch and reports `base_commit`, `commit` and
`branch`. Only an attempt with a full commit SHA that differs from its base, and a
branch name you could hand to git, gets a verifier. A usable name is 1–200 letters,
digits, `.`, `_`, `/` and `-`, starting with a letter or digit, with no `..` or
`//` and no `/` or `.` at the end. An attempt that committed but named no such
branch is `no-commit` with the reason `attempter reported no usable branch`, so
it can never be the winner.

The verifier brings its own worktree to that commit with `git merge --ff-only`,
reports the commit it is on, the commit the attempt's branch points at and the
files the attempt changed, runs the suite once, and reports the command it ran.
Each attempt's `verified` is one of:

- `pass`: the verifier tested exactly the attempt's commit, found the attempt's
  branch at that commit, ran the requested command, and the suite ran to
  completion, exited 0 and named no failing test.
- `fail`: all of that held except that the suite named failing tests or exited
  nonzero.
- `unverified`: anything else. There was no commit, the attempter or the verifier
  failed, the fast-forward failed, the verifier tested a different commit, the
  branch was missing or pointed elsewhere, the verifier ran another command or
  reported none, the suite did not complete, or the budget ended the run first.
  `reason` says which.

With `testCommand`, the command a verifier reports must equal it, compared after
trimming spaces at both ends. A narrower command, a longer one or none leaves the
attempt `unverified`, whatever the exit code was. Without `testCommand` each
verifier chooses the project's suite command and must still report it; it is kept
in `evidence`, and nothing checks that two verifiers chose the same one, so pass
`testCommand` when the attempts must be held to one suite.

Nothing an attempter says about its own tests is read for this. A `pass` means the
suite passed at that commit, including any test the attempt changed, so read the
diff before you accept a branch.

### Ranking

The judge runs only when two or more attempts passed. It sees each attempt's
verdict and evidence first, then the attempter's own report, fenced and labelled
as proving nothing. Whatever it answers, `ranking` puts every `pass` attempt
before every `unverified` one, and those before every `fail` one. The judge's
order counts only inside a group. Ids it invents or repeats are dropped, and
attempts it leaves out are appended in attempt order. Its answer is kept as it
came in `judge` (`ranked` and `rationale`), and `ranking_adjusted` says whether
`ranking` differs from it.

`winner` is the first id of `ranking`, and it is set only when `status` is
`selected`, so it is always an attempt that passed. `selection` says how it was
chosen: `judge`, `only-pass` when one attempt passed and no judge ran,
`attempt-order` when the judge failed and the passing attempts stay in attempt
order, or `none`.

The result includes `status` (`selected`, `none-passed`, `budget-exhausted` or
`no-budget`), `task`, `test_command`, `count`, `max_agents`, `attempts`, `ranking`,
`ranking_adjusted`, `winner`, `selection`, `judge` and `next_steps`. Each entry of
`attempts` has `id` (`attempt-1` and so on), `tier`, `state` (`committed`,
`no-commit` or `failed`), `verified`, `reason`, `branch`, `base_commit`, `commit`,
`files_changed`, `test_edited`, `summary`, `blocker` and `evidence`. `branch`,
`base_commit`, `files_changed`, `test_edited`, `summary` and `blocker` are the
attempter's own report, and `branch` is null unless it is a usable name. `evidence`
is null or the verifier's `fast_forwarded`, `checked_commit`, `branch_commit`,
`test_command`, `suite_completed`, `suite_exit_code`, `failing`, `files_changed`
and `output_tail`; its `files_changed` is measured from the commit the verifier's
own worktree started at.
Default maximum: **7 agents**; `2 * count + 1`, at most **11**.

### Inspecting and applying a branch

Attempt branches stay in the run's worktrees until you remove them;
`talaria workflow worktrees list <run-id>` shows them. Review one with
`git log -p <base_commit>..<commit>` and merge it yourself if you accept it;
`next_steps` names the winner's branch.
`talaria workflow result --json <run-id>` returns the result again without
spending. Its `attempts` entries carry what a results screen needs to compare
attempts and apply one: `branch`, `base_commit`, `commit`, `verified` and
`evidence`.

### As a Hyper plan

In a session, `/hyper` can draft the same work as an assignment plan that you
review, edit and approve before it starts (see [Hyper](hyper.md)). The
shape is one attempter assignment per attempt, one verifier assignment that
depends on each attempter, and one judge assignment that depends on all of them:

```json
{"name":"attempts-rounding","description":"Two independent attempts at a rounding mode, each verified, then ranked","nodes":[
  {"id":"attempt-1","title":"Attempt 1","prompt":"Add a rounding mode to the price formatter, with tests. Work only inside this folder. Before you change anything, record git rev-parse HEAD as base_commit. Commit on your current branch and never push.","expected_result":"base_commit, the full commit SHA, the branch name and a summary.","model":"<roster model>","provider":"<roster provider>","effort":"medium","toolsets":["file","terminal"],"depends_on":[]},
  {"id":"attempt-2","title":"Attempt 2","prompt":"Add a rounding mode to the price formatter, with tests. Work only inside this folder. Before you change anything, record git rev-parse HEAD as base_commit. Commit on your current branch and never push.","expected_result":"base_commit, the full commit SHA, the branch name and a summary.","model":"<second roster model>","provider":"<second roster provider>","effort":"medium","toolsets":["file","terminal"],"depends_on":[]},
  {"id":"verify-1","title":"Verify attempt 1","prompt":"Check the commit attempt-1 reports and edit no file. Bring this folder to it with git merge --ff-only, confirm git rev-parse HEAD equals it, then run cargo test --workspace once. Report only what your own run showed.","expected_result":"verified as pass, fail or unverified, the commit tested, the exit code and every failing test.","model":"<roster model>","provider":"<roster provider>","effort":"low","toolsets":["file","terminal"],"depends_on":["attempt-1"]},
  {"id":"verify-2","title":"Verify attempt 2","prompt":"Check the commit attempt-2 reports and edit no file. Bring this folder to it with git merge --ff-only, confirm git rev-parse HEAD equals it, then run cargo test --workspace once. Report only what your own run showed.","expected_result":"verified as pass, fail or unverified, the commit tested, the exit code and every failing test.","model":"<roster model>","provider":"<roster provider>","effort":"low","toolsets":["file","terminal"],"depends_on":["attempt-2"]},
  {"id":"judge","title":"Rank the attempts","prompt":"Rank the attempts on what the verifiers found. An attempt whose verifier did not report pass can never rank above one that passed. An attempter's own account of its tests proves nothing.","expected_result":"The ranking, the recommended attempt with its branch and commit, and the reasons.","model":"<roster model>","provider":"<roster provider>","effort":"high","toolsets":["todo"],"depends_on":["attempt-1","attempt-2","verify-1","verify-2"]}
]}
```

An approved plan names the model, provider and effort of every assignment, and
your approval of that revision (`--plan-revision`) is what admits the run. It is
compiled from the plan file and does not go through this script, so the
`no-budget` check does not apply to it and it needs no budget in the staffing
file. Under a [yes for this session](session-yes.md) Talaria starts the plan for you
with the token limit that you gave with the yes. The built-ins themselves always
ask in the chat. Three things differ from the built-in:

- Nothing runs after the judge, so nothing reorders its answer. State the rule
  that a passing attempt always ranks first in the judge's assignment, as above,
  and read the verifiers' results yourself.
- A failed assignment skips the assignments that depend on it and fails the run.
  The built-in records that attempt as `failed` and carries on.
- Assignments return text, not checked fields, so there is no `ranking` or
  `winner` key to read.

### Tests that share a port or a file

Attempters and verifiers run at the same time, each in its own worktree. A test
command that binds a fixed port, or writes a database or cache file outside the
worktree, can collide with another agent's run and fail a sound attempt. Prefer
tests that take a free port and keep their files inside the working folder. When
the suite cannot do that, set `max_in_flight = 1` under `[limits]` in the staffing
file so one agent runs at a time. The run then takes longer, because the attempts
no longer overlap.

## Staffing and safety

This staffing excerpt defines the six default tiers. Replace the example model
and provider with models served by your Hermes configuration; use three provider
choices for the three reviewer tiers when comparing independent providers.

```toml
[tiers.survey]
model = "minimax-m3.1-flash"
provider = "ollama-cloud"
[tiers.builder]
model = "minimax-m3.1-flash"
provider = "ollama-cloud"
[tiers.judge]
model = "minimax-m3.1-flash"
provider = "ollama-cloud"
[tiers.reviewer-1]
model = "minimax-m3.1-flash"
provider = "ollama-cloud"
[tiers.reviewer-2]
model = "minimax-m3.1-flash"
provider = "ollama-cloud"
[tiers.reviewer-3]
model = "minimax-m3.1-flash"
provider = "ollama-cloud"
[limits]
max_in_flight = 4
```

The scheduler controls width; scripts do not set it. Lower configured concurrency
queues parallel reviewers. These built-ins make finite turns through the normal
Hermes binding. Hermes v0.22.4 has no read-only file toolset: `file` includes write
and patch tools. Every file-capable agent starts in its own worktree, and prompts
forbid writes outside that folder and changes to git configuration, other branches,
tags and remotes. Worktrees separate relative edits; they do **not** enforce
confinement against absolute or `..` paths.

Finite turns cannot ask for interactive approval. Dangerous commands are denied
by default only when there is no process/session yolo, approval-mode bypass or
saved pattern approval; `approvals.single_query_mode` can also enable approval.
Plain `git push`, `git commit` and `git merge --ff-only` are not dangerous-command
patterns in the pinned Hermes release. Prompts forbid pushing; only fixers,
attempters and the hyper implementer may commit, on their current local branch. No built-in
merges into the operator's checkout or pushes. Review commits yourself before
accepting them. Secret-shaped diff text may be masked in stored Hermes results.
