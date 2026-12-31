# Archive - Shipped, Rejected, and Superseded Items

> Terminal history for shipped, rejected, and superseded journal items.

## Outcomes of 2026-12-31

### Platform checks for 1.0

The operator's [Linux run](LEARNINGS.md#2026-12-24--interactive-linux-run-of-a-shipped-talaria-binary) and
[inline Zellij run](LEARNINGS.md#2026-12-24--talaria-inside-zellij) are recorded, along with the decision to
[keep Apple notarisation deferred](DECISIONS.md#whether-to-notarize-the-macos-archives) (#615).
Trying the workspace in a personal Zellij layout remains in the queue.

### Hermes v1.1.2

- The [contract](../../crates/hermes-contract/PINNED) was generated from v1.1.2 (#1264). The tested floor remains
  v0.23.0. Talaria accepts newer gateways and warns when a gateway predates the tested floor.
- Live and waiting approvals now show the [change to a file](LEARNINGS.md#2026-12-31--a-file-approval-can-carry-two-different-excerpts).
  Press `d` to expand it. Both views identify an omitted middle (#1265).
- The Learned tab of `/memory-settings` shows pending writes for the selected profile. A
  [bulk decision](LEARNINGS.md#2026-12-31--a-bulk-memory-review-can-succeed-after-another-reviewer-took-an-entry)
  covers only the entries shown to the person (#1267).
- An attached session and `/fleet` use the [start of the running turn](LEARNINGS.md#2026-12-31--a-turn-can-start-before-the-first-frame)
  when Hermes supplies it (#1268).

### Tests on a developer's machine

- Command tests use [private client homes](LEARNINGS.md#2026-12-31--a-test-gateway-has-its-own-home-and-the-client-needs-one-too)
  so their recordings and drafts stay out of the developer's home (#1269).
- The release test checks all 40 hexadecimal digits of an action revision with mawk, gawk and macOS awk.
  It reports [an awk error](LEARNINGS.md#2026-12-31--an-awk-error-looked-like-an-unpinned-action) separately from an invalid pin (#1270).

## Outcomes of 2026-12-30

### A prompt that Hermes loses in the moment of a stop

It [comes back to the person](../guide.md#when-hermes-restarts) with Hermes's reason, and nothing is sent again by itself. The entry
said that a lost prompt and one that ran look the same. The [whole receipt](LEARNINGS.md#2026-12-30--the-result-in-a-receipt-tells-a-lost-prompt-from-one-that-ran)
tells them apart. DECISIONS.md has [the rule](DECISIONS.md#a-prompt-that-hermes-took-comes-back-only-when-its-receipt-proves-that-nothing-ran).

## Outcomes of 2026-12-29

These left QUEUED.md because they are done. DECISIONS.md has the reasons for
[ending and archiving](DECISIONS.md#an-end-is-said-when-the-list-says-it-and-an-archive-sends-two-numbers), for
[folder names](DECISIONS.md#a-folder-after-cd-is-completed-only-when-it-arrives-unchanged), for
[a worktree from a pull request](DECISIONS.md#a-worktree-with-a-pull-request-gets-nothing-that-belongs-to-the-person),
for [instruction files](DECISIONS.md#an-instruction-file-opens-without-a-question-only-when-three-sides-agree), for
[prompts that wait](DECISIONS.md#a-prompt-that-waits-for-hermes-is-sent-at-most-once-and-its-id-decides-it), for
[the time of a message](DECISIONS.md#a-message-shows-a-time-that-is-true-or-none), for
[the older part of a session](DECISIONS.md#older-history-is-put-in-only-where-both-parts-are-known-to-meet), for
[what finished while Talaria was closed](DECISIONS.md#finished-while-talaria-was-closed-is-a-claim-about-hermes-and-about-every-window), for
[words in messages](DECISIONS.md#a-hit-in-the-messages-is-a-message-that-hermes-names), for
[the ways of sub-agents](DECISIONS.md#a-key-stays-with-the-provider-it-was-stored-for-and-the-review-names-what-the-page-does-not-show), for
[panes](DECISIONS.md#a-pane-counts-as-open-when-zellij-lists-it-and-no-shell-reads-the-command), for
[group chats](DECISIONS.md#a-room-is-followed-by-its-numbers-and-every-request-has-a-cause), for
[messages to them](DECISIONS.md#a-message-to-a-room-keeps-its-id-until-the-room-says-where-it-is) and for
[the size of the window](DECISIONS.md#the-reader-of-keys-compares-the-size-of-the-window-itself).

### The prompt of a turn that began in the moment of the attach

A snapshot whose started row has no stored message now shows that prompt above the answer. A stored message says by the ids of its
submissions which prompts it was made of. One without an id counts as the same prompt when it is the newest and has the same words.

### The keys below the list of runs

The list of all runs names the bound keys, as the view of one run does, and now also the key that opens the results.

### I-058. Open a session in a new Zellij pane

[O in `/fleet` and `/agents`](../terminal-ui.md#zellij) opens it. The entry said "off unless chosen". It is on: Herdr and tmux still
come first, so nobody's panes move.

### I-050. Zellij: an automatic test of the full-screen workspace

`workspace_in_zellij_survives_resizes_and_returns_every_line_once` runs a Zellij with folders of its own and no terminal. It needs
Zellij, so it runs only when it is asked for. The look by a person stays in
[QUEUED.md](QUEUED.md#talaria-in-a-zellij-that-a-person-uses).

### Zellij shows the state of the pane (`#213` / `#228`)

Zellij 0.46.0 lists the pane of Talaria as working, blocked with the kind `permission`, done and idle, and as nothing after `/quit`. No
code was needed. After Ctrl+Z it went on saying "working"; Talaria takes the state back now.

### I-130. Comments that call finished code a stub

All five say what the code does.

### I-036. Mark what finished while Talaria was closed

One line at the start [says how many sessions finished](../terminal-ui.md#what-finished-while-talaria-was-closed), and `/resume` and the
fleet view mark them until they are opened. The time of the last end is kept for each gateway and profile, by the clock of Hermes.

### I-088. Choose the provider of a toolset and enter its key

`/capabilities` shows [the providers of a toolset](../terminal-ui.md#choose-the-provider-of-a-toolset-and-enter-its-key), saves the
choice of one and takes its key. DECISIONS.md has [what the page claims](DECISIONS.md#the-page-of-a-toolset-says-only-what-hermes-says)
and [where a typed key may be](DECISIONS.md#a-typed-key-of-a-toolset-is-only-in-the-field-and-in-its-request). It installs nothing, signs in
nowhere and does not choose the models of image tools.

### Write in the group chats of Hermes (the second part of `#885`)

In [`/rooms`](../terminal-ui.md#write-in-a-room) a line says who will answer before a message goes out, and a message is there exactly once, also after a lost answer or a
killed gateway. The members can be stopped, and a paused discussion goes on. Retry, discard and approvals in the room are
[still open](QUEUED.md#retry-discard-and-approvals-in-a-group-chat-the-rest-of-885).

### Read the group chats of Hermes (the first part of `#885`)

[`/rooms`](../terminal-ui.md#group-chats) lists the rooms of all profiles with what needs a person, opens one at its newest messages,
loads the older ones and follows it live. It only read; writing came with the second part.

### A screen for shell hooks (#217)

[`/hooks`](../terminal-ui.md#shell-hooks) shows every shell hook of the profile, says why one doesn't run, and adds or removes one after a
question. DECISIONS.md has [what the question says](DECISIONS.md#a-hook-is-allowed-only-by-a-person-who-has-seen-its-whole-command) and
[why the list is read again after every answer](DECISIONS.md#what-the-page-of-hooks-says-comes-from-the-list-that-is-read-after-the-change).
It changes and tries out no hook.

### I-099. Show webhooks

[Webhooks in `/messaging`](../terminal-ui.md#webhooks): list, switch, and remove after a question. DECISIONS.md has
[what the page says and leaves out](DECISIONS.md#the-page-of-webhooks-says-when-an-address-does-not-answer-and-never-that-it-does).
Making one stays with `hermes webhook subscribe`; the page shows the command.

### I-131. Find a session by words in its messages

The search of `/resume` [also looks at what was said](../terminal-ui.md#find-a-conversation-by-what-was-said-in-it). The conversations
stand below the titles, each with the line that it was found in. What is left of I-131 [waits for Hermes](QUEUED.md#i-131-the-model-beside-each-reply-and-editing-the-task-list).

### I-029. Stage or discard one hunk in `/changes`

A person [stages](../terminal-ui.md#stage-a-single-hunk) and [discards](../terminal-ui.md#discard-a-single-hunk) single hunks.
DECISIONS.md has [how a hunk is told apart](DECISIONS.md#a-hunk-is-one-of-two-diffs-and-it-is-told-apart-by-everything-that-was-read)
and [when a discard is refused](DECISIONS.md#a-hunk-is-discarded-only-when-every-other-byte-of-the-file-stays). `/changes` also opens
[the folder that the session works in](DECISIONS.md#changes-follows-the-folder-that-the-session-works-in-inside-the-repositories-of-the-launch-folder).

### I-159. Post the findings of a review on its pull request

[`talaria workflow post-review`](../workflows/builtins.md#post-the-findings-on-a-pull-request) shows the text and posts it as one comment
review after a typed yes. DECISIONS.md has
[the reasons](DECISIONS.md#nothing-is-posted-at-github-without-a-typed-yes-and-a-run-is-posted-once).

### I-131. One receipt for repeated calls of a tool server

Consecutive successful calls of one tool of a tool server are
[one receipt with their number](../terminal-ui.md#several-calls-of-one-tool-of-a-tool-server). DECISIONS.md has
[what belongs together](DECISIONS.md#calls-of-a-tool-server-share-a-receipt-only-when-they-are-the-same-tool-and-all-succeeded).
What is left of I-131 [waits for Hermes](QUEUED.md#i-131-the-model-beside-each-reply-and-editing-the-task-list).

### I-149. A prompt typed while Hermes restarts

It [waits above the input box](../guide.md#when-hermes-restarts) and is sent once when its session is attached again, also when the
connection broke before Hermes confirmed it. Esc takes it back. After two minutes, and at the end of Talaria, it goes back to the
person. A command that starts with `/` is not repeated. A prompt that Hermes itself loses
[comes back too](#a-prompt-that-hermes-loses-in-the-moment-of-a-stop).

### I-024. The commands that the shared gateway refuses

[The slash list marks them from the start](../terminal-ui.md#commands-that-this-gateway-does-not-run) and shows them after the
others. `/new` starts a new session as `/clear` does.

### I-152, a part. Which program queued a row

[A queued prompt of another program names it](../terminal-ui.md). When it was queued still
[waits for Hermes](QUEUED.md#i-152-when-a-row-was-queued).

### I-131, a part. The time of each message

[The transcript view shows it](../terminal-ui.md#when-each-message-was-written), with the date where the day changes. What is left of
I-131 [waits for Hermes](QUEUED.md#i-131-the-model-beside-each-reply-and-editing-the-task-list).

### Load the older part of a long session

[Going up at the top of the transcript view loads it](../terminal-ui.md#older-history-of-a-long-session), page by page.

### I-077. Attach without loading the whole history

The agents of a workflow, the second read of `talaria -p` and a peek at a session whose history is too large ask Hermes to leave the
messages out. The two entries in DECISIONS.md that said Hermes ignores this are corrected.

### I-106. A recording of `session.resume` after a turn that edited a file

`fixtures/frames/edit-and-resume.jsonl`, from stock Hermes v1.1.1 with a scripted model. The scenario `edit-and-resume` of
`record-fixture` makes it again. `a_reopened_session_looks_like_the_live_one_except_for_these_differences` compares both views of the
session and names what differs.

### A resize that comes together with a key

The reader of keys compares the size itself, so a change is on the screen also when the event library did not report it.

### I-150, and the closing of D-2 and D-8 on #215. End a session, archive a conversation, take it back

[Shift+X and Shift+A](../terminal-ui.md#end-or-archive-a-session) in `/resume` and `/fleet`, each after one question. The archived
conversations have a page in `/resume`. The entry said that a close ends the work. It does not: Hermes answers `detached: true` to an
end while a turn runs, and the turn goes on. So Talaria stops the turn first.

### Part of I-056. Steer a running session from the fleet view

[Alt+K in the reply line](../terminal-ui.md#reply-to-a-session-from-the-fleet-or-steer-it). The entry did not know that Hermes also
accepts words that a stopped turn never reads. They [come back now](DECISIONS.md#a-steer-is-handed-over-until-the-turn-takes-a-step-and-unread-words-come-back),
also those of the composer's own steer.

### The last point of I-131. Task progress of a session in the peek

[One line under the title](../terminal-ui.md#how-far-a-session-is). It is drawn only when every other row of the peek has its place.

### Part of I-056. Cost of sessions that this Talaria did not open

[A column of the fleet view](../terminal-ui.md#what-the-sessions-have-cost), filled from
[the list of the dashboard](DECISIONS.md#a-cost-in-the-fleet-is-shown-only-when-hermes-stands-by-it).

### The rest of I-056. An alert when background work ends

[By the lists of `[notifications]`](../configuration.md#notifications). The signal was there and nobody took it. The work was in
[one alert for one end](DECISIONS.md#one-end-of-background-work-gives-one-alert).

### Part of I-058. Alert only while the window is not in front

[`[notifications] when = "unfocused"`](../configuration.md#notifications). Until the terminal says where its window is,
[alerts come as before](DECISIONS.md#silence-needs-a-report-that-the-window-is-in-front).
### I-143. Folder names after `/cd`

[The folders that fit](../terminal-ui.md#folder-names-after-cd) stand in the list while you type. Tab completes one, Enter moves to
what is typed. `/add-dir`, the other half of the entry, still waits for Hermes.

### I-151. Worktrees from another branch or a pull request

[`--base`](../guide.md#start-from-another-branch-or-a-pull-request) for `-w` and `--bg -w`, a notice for empty submodules, and a
warning when the commands of the session can't reach the worktree. Isolation inside a remote backend still waits for Hermes.

### I-091. Open the instruction files of a session in your editor

[`/instructions`](../terminal-ui.md#instruction-files) lists them with what Hermes did with each, and Enter opens one. `/context` names the
command. The entry said nothing about recordings: they held the full path of each file, and no longer do.

### I-071. Models of delegated tasks

[The section Subagents of `/models`](../model-roles.md#which-way-gives-a-sub-agent-its-model) says which way gives a sub-agent its model and
whether it can run here, and edits named routes and profiles.
[What is kept of a route, and what never moves on](DECISIONS.md#a-key-stays-with-the-provider-it-was-stored-for-and-the-review-names-what-the-page-does-not-show).
The entry named one plugin. The routes of the dashboard also have the way of the profiles, and both are there. Tried with a stand-in for the
plugin, not with `advanced-delegation` itself. Keys of a route and the order of its fallbacks are not edited.

## Outcomes of 2026-12-28

These left QUEUED.md because they are done. DECISIONS.md has the reasons for the
[sign-out](DECISIONS.md#a-sign-out-asks-the-gateway-first-and-never-keeps-the-tokens-because-of-its-answer), for
[scheduled jobs](DECISIONS.md#an-edit-of-a-scheduled-job-looks-at-the-job-again-and-sends-only-what-the-person-changed), for
[the Inbox](DECISIONS.md#the-inbox-a-run-is-read-when-it-is-open-no-timer-and-a-question-before-the-first-reply), for
[voice](DECISIONS.md#voice-one-statement-only-settings-that-work-and-no-100-ms-check), for
[the yes for a session](DECISIONS.md#a-yes-for-the-session-starts-plans-and-swarms-from-talaria-itself), for
[the final answer of a swarm](DECISIONS.md#a-swarm-stops-its-workers-when-only-the-share-for-the-final-answer-is-left), for
[skills inside a prompt](DECISIONS.md#a-skill-inside-a-prompt-is-loaded-by-the-first-word-of-a-second-request), for
[settings in the slash list](DECISIONS.md#the-slash-list-finds-the-settings-of-hermes-and-says-so), for
[removals and updates in `/capabilities`](DECISIONS.md#only-the-list-read-afterwards-says-that-something-was-removed-or-updated), for
[councils](DECISIONS.md#a-council-leaves-one-receipt-at-the-end-of-its-turn), for
[recordings](DECISIONS.md#the-recording-goes-first-and-one-stop-follows-a-reconnect), for
[old conversations](DECISIONS.md#an-old-conversation-goes-on-in-a-copy-and-one-yes-makes-one-copy), for
[another model for a swarm](DECISIONS.md#a-model-is-added-to-a-swarm-beside-its-charter-and-only-by-a-person), for
[theme files and the mark on a model](DECISIONS.md#a-key-press-looks-at-the-theme-file-and-default-is-the-one-mark-beside-a-badge), for
[the tools of a tool server](DECISIONS.md#a-tool-filter-is-read-before-and-after-each-save), for
[the figures of the status command](DECISIONS.md#the-cost-of-a-turn-is-a-difference-that-the-token-counts-prove-or-null), for
[the approval mode](DECISIONS.md#an-event-about-the-approval-mode-is-a-reason-to-read-it-and-no-answer), for
[what Hermes has learned](DECISIONS.md#an-edit-of-a-memory-finds-its-own-entry-again-or-none), for
[folders whose files have landed](DECISIONS.md#a-folder-goes-without---force-when-all-its-files-have-landed) and for
[the joined work of a swarm](DECISIONS.md#a-ref-holds-the-newest-joined-commit-of-a-swarm).

### Four small gaps of swarms and workflows

- The hints and questions below the [agents of a run](../workflows/progress-view.md) name the bound keys at every width.
- A conflict names [who changed the file](../workflows/joining.md#join-the-work), and not who only stands on Talaria's merge of it.
- `worktrees prune` takes a folder with [uncommitted files that have landed](../workflows/worktrees.md#uncommitted-files-that-have-landed).
- The joined work of a swarm [outlives its branch](../workflows/swarms.md#when-a-swarm-changes-files), also after `git gc --prune=now`.

### I-071 and I-166. The approval mode changed somewhere else, and why it can't be changed

The status line [follows a change that was made outside the window](../terminal-ui.md#when-approvals-change-somewhere-else) within
seconds, and a change to `off` is said once in the conversation. A refusal names the administrator who manages the mode. Hermes reports
neither a changed bypass nor a mode that is pinned while it runs: that is in [QUEUED.md](QUEUED.md#i-071-six-more).

### I-011, the rest. "More above" and "more below" in the session picker

The session picker says [which rows are on the screen](../guide.md#your-first-session) when some are hidden, for Hermes, Claude Code and
Codex. It counts sessions, not headings, and a `+` says that there are pages that are not loaded.

### I-022. The saved model in the model picker

Each row of [the model that new sessions start with](../terminal-ui.md#the-model-of-new-sessions) says `default`, and its details say
it in a sentence.

### I-013. A changed theme file shows by itself

[The next key press shows it](../themes.md#when-the-file-changes). There is no watcher and no timer. A start with a disk that does not
answer goes on after two seconds; before, the screen stayed empty.

### Restyle the model-roles route picker with the shared frame

[The picker in `/models`](../model-roles.md#keys) has the filter, the details, the scroll marks and the two lines of keys of the model picker.
Esc now goes back from the models to the providers before it closes.

### I-169. Status command input, version 3

The [document of the status command](../formats/status-line.md) has cache, context, allowance, latency and the cost of the last turn. The session's own total is not in it, because Hermes starts it at zero again with each new agent. The built-in line forgets the allowance of the old provider after a change.

### #854. See, correct and remove what Hermes has learned

The [tab "Learned" of `/memory-settings`](../terminal-ui.md#what-hermes-has-learned) lists the skills and memories of a profile. One can be read in full, corrected in the person's editor, removed or archived. No text of it is recorded. What Hermes cannot do yet is in [QUEUED.md](QUEUED.md#854-a-skill-that-changes-between-the-last-look-and-the-write).

### Another model for a swarm that works

[`u` on the screen of a swarm, or `talaria workflow add-model`](../workflows/swarms.md#add-a-model), lets a role use one more
model after a question. It was written down as "add a route" in the design. More turns for a swarm that is over were declined
on the same day.

### #862. Old conversations of Claude Code and Codex

The session picker [shows them, reads the end of one and copies one into a Hermes session](../coming-from-other-agents.md#go-on-with-an-old-conversation). Hermes imports text only, so tool results are missing. Above 10,000 turns or 5 MiB only the last turns go into the prompt box of a new session.

### I-086. Switch single tools of a tool server

[Enter on a server in `/mcp`](../terminal-ui.md#switch-single-tools-of-a-server) shows all its tools with a mark. Space switches one, Ctrl+S saves, and nothing is sent before. A pattern in the filter is kept and decides its tools alone: Talaria shows it and can't edit it.

### Tool servers from plugins, and the empty Catalogue tab

A server that a plugin brought can be switched in `/mcp`, and its tools too. The tab for Hermes's catalogue shows only when Hermes lists something for it; v1.1 has none. In the form for a new server, Tab moves to the next field, which it did not do before.

### I-085, and a part of I-099. Remove a hub skill, and update plugins and skills

[`x` and `u` in `/capabilities`](../terminal-ui.md#remove-a-skill-or-a-plugin). One skill or plugin at a time, always after a question. What
Hermes does not say about an update [waits for it](QUEUED.md#i-099-what-hermes-does-not-say-about-an-update).

### I-082 and I-084, the part that Talaria can do. One source of the hub, and "loaded"

`s` in the Skill hub narrows a search to a source that Hermes lists. Hermes has no list of providers, so there is no choice of
them. A next page and the reason of a short list
[wait for Hermes](QUEUED.md#i-082-a-next-page-of-a-hub-search).

### Two skills with one name, and the reason of a refused hub skill

From "Small gaps with Hermes 1.1". Hermes v1.1.1 lists equal names with their category, such as `alpha/twin`, and both could be
opened before. For a gateway that lists exactly equal names Talaria now keeps the folder and sends it. A reason under
`error.message` is shown when there is no `detail`.

### A recording is seen and can be ended in every view

[Each full-screen view](../configuration.md#voice) shows `REC` with the time and its keys, and `Esc` ends the recording first. Before, no full-screen view showed it, and the time of client voice stood still.

### I-043. A recipe for the helper programs, and plain notices

The guide has [a recorder and a player to paste](../configuration.md#client-voice) for macOS and for Linux, and a test runs the recorder with a tone. An empty setting is named, and without a player no text goes to a speech service. Nobody has tried the commands with a real microphone or on a Mac.

### I-044. The menu refuses voice on a remote gateway although it works

The menu offers client voice there when `remote_audio` allows it, and names the setting when it does not.

### I-046, and a part of I-071. One stop after a reconnect, and `/voice stop` for speech on the gateway

Both are done. That a gateway recording goes on while the connection is down [waits for Hermes](QUEUED.md#i-046-a-recording-on-the-gateway-after-a-lost-connection).

### I-130. A skill in the middle of a prompt

[Tab puts the name in](../terminal-ui.md#a-skill-inside-a-prompt), and the prompt is sent with the text of the skill. Hermes loads nothing for a name in the middle, so Talaria asks for the text first. Two things stay as they were: the argument of a command or of a skill at the start of the line opens no such list, and bundles of skills work only at the start.

### I-130. Settings in the command palette

The search of the slash list [finds the settings of `/config`](../terminal-ui.md#settings-in-the-slash-list) too. They are Hermes's, and each row says so.

### #888. Read the results of scheduled jobs in Talaria

[The Inbox in `/cron`](../terminal-ui.md#finished-runs-in-the-inbox) lists the finished runs that Hermes keeps, with what is unread, opens them, and offers itself as a delivery target. The first message to a run asks before it turns the run into a chat.

### #852. See what the advisor models said

[A turn that asks advisor models first](../terminal-ui.md#a-turn-that-asks-advisor-models-first) counts them while they work, shows the first lines of each text and keeps one row. Ctrl+O has every text in full for as long as Talaria holds the session. Which model wrote after a fallback, and the advisors of subagents, are not known to a client.

### Signing out of a remote gateway, and a sign-in that ended on the server

From "Small gaps with Hermes 1.1". A [sign-out](../remote-gateways.md#what-a-sign-out-ends) ends the login on the gateway too, or says that nobody confirmed it. A sign-in that has ended says so and names the command.

### I-092, and a part of I-099. Edit a scheduled job in place, and stop a running one

[`/cron`](../terminal-ui.md#edit-a-job) does both. The job keeps its id and its run history. Webhooks stay in QUEUED.md.

### I-041. Voice settings documented as "Deferred to a later release"

The guide lists only voice settings that work. The 13 planned ones were dropped, because the arguments of the helper commands and the other settings cover them. The two sentences that were out of date, about voice on a remote gateway, are corrected too.

### I-045. No measurement that speech stops within 100 ms

The owner dropped the number as a release check. Talaria ends the player and starts no recording until it is gone; the sound card can play a little longer.

### I-048. No single written statement about voice safety

[Privacy and data](../privacy.md#voice-when-talaria-listens-and-where-the-sound-goes) has it, with the owner's yes. Each sentence was compared with the code first.

### I-160. One yes to workflows and swarms for a whole session

[A person can say it once](../workflows/session-yes.md), on the approval of a plan or a swarm, in the chat or with `/session-yes on`. Talaria then starts later Hyper plans and `/swarm` charters itself and asks about everything that is unclear. Scripts, built-in workflows and remote gateways ask as before.

### The final answer of a swarm when its tokens run out

From "What a swarm that changes files spends for nothing". A worker could use up the share that is kept for the final turn, and then nobody said what was left to do. Now it is stopped when only the share is left, and [the coordinator answers](../workflows/swarms.md#when-the-budget-or-the-turns-run-out). The money is still looked at between turns, because Hermes names a price only when a turn has ended.

## Answers of the owner of 2026-12-28

Questions that waited in QUEUED.md. What was approved and has to be built has an entry there now.

### I-028. A dropped PDF stays an ordinary file

Yes. The model reads its text, and nothing changes.

### I-144. `!` commands longer than 30 seconds, with live output and a way to stop them

No. Hermes refuses dangerous commands before it runs them. Talaria would skip that refusal for every command that it runs itself, not only for the long ones, because nobody knows beforehand how long one takes. Ctrl+Z leads to the person's own shell, which has no limit.

### I-056. Background requests in Herdr's pane state

No. `blocked` would make a free seat look taken, and `hc send` would refuse it.

### I-110. The theme screens were never approved in writing

Closed without that approval, which #487 had asked for. The screens of that time were replaced, all 15 themes were reviewed again on 2026-11-24, and tests check their contrast.

### I-158. Four choices of #278, and a dropped connection in `talaria -p`

The four stay as they are shipped: Hermes's names for the records with fields of Talaria's own; the first failed turn ends the run; a closed output ends the turn with 141; reasoning is left out. A turn ends when its connection drops, because one that went on would also outlive a stopped script and go on spending.

### I-043. A built-in recorder and player

No. The guide gets a recipe instead, which has an entry. Talaria adds no library for sound.

### I-093. Sign-in for a memory provider

No, until somebody uses a provider that has one. Keys can be entered in `/memory-settings`.

### I-099. Telegram and WhatsApp set up by scanning a code

No. Both ways exist outside Talaria, and a person does it once.

### I-130. Sign-in tokens in the keychain of the system

No. The file is readable for its owner only, a keychain works differently on each system, and servers often have none.

### More turns for a swarm that is over

No. It would open again what is closed. A new run can start from the swarm's branch.

## Outcomes of the sort of 2026-12-27

Each entry of QUEUED.md was compared with `main` at faae74d3 and with stock Hermes v1.1.1. These left, whole or in part.

### I-011. Restyle the session picker and command palette on the shared frame

The session picker has the look of the others since #940 and #1006, except for the marks of hidden rows, which have an entry. The command palette stays a list under the composer, because it completes the line you type and a frame would hide the conversation.

### I-131. Transcript and checklist extras left out of v0.7.0: message timestamps and model name, regular-expression and cross-session search, collapsing repeated Model Context Protocol (MCP) tool calls, tool-preview sizes, checklist editing and checklists for background sessions

Three of its eight parts end here. *Regular expressions in the search:* plain text with smart case is enough for a conversation, and nobody asked for patterns. *Sizes of tool previews:* `/verbose` has four levels and Ctrl+O opens the full transcript. *The rest* has an entry in QUEUED.md.

### I-141. The model picker has word search and grouping but no fuzzy ranking, no featured-model ordering and no aliases

Decided on #474: Hermes's order and the filter by words stay. `/model <alias>` works, because Hermes resolves the name.

### I-024. Command completion and unread catalogue fields

The completion, the skills and the warnings are there; the entry described the old Python client. What is left has an entry.

### I-029. Hunk-level edit, revert or apply in the review view

Opening the file at the changed line is there (`e`, #1037). Single hunks have an entry.

### I-144. Shell passthrough and side-question limits left out by #225 (! shell commands and /btw side questions): ! output not sent to the agent, no interactive shell, nothing over 30 seconds, unavailable headless

The output of `!` commands never reaches the agent: ruling D-3 of #213. A script that calls `talaria -p` already has a shell. Longer commands and a shell on a remote gateway have an entry.

### I-149. Talaria retries Hermes's restart refusal (runtime_draining) automatically only inside the workflow journal; prompts and slash commands show a message and wait

Slash commands are not repeated by themselves, because that is not safe. Prompts have an entry.

### I-056. Ruling D-8 (a numbered ruling in issue #215) says five gaps were queued; they are not

The entry only said that five gaps were missing from this list. They have entries now.

### I-058. Phase 3 non-goals: focus tracking, OSC 777 (a terminal notification escape sequence), sound effects, notification buttons, pull-request merge, close and comment, GitLab, two sessions per process, other multiplexers

*OSC 777, sounds, buttons in notifications, merging and commenting on pull requests, GitLab:* the bell, OSC 9, speech, the open-in-browser key and `! gh …` cover them. *Two sessions side by side in one process:* ruled out by [ADR-0009](../../platform-specs/04-architecture/adrs/0009-finished-output-lives-in-native-scrollback.md). *WezTerm and kitty panes:* nobody asked. The other two parts have an entry.

### I-152. A queued item's "waiting 27m" age is Talaria's own observation, with no clock time, no origin label and no memory across restarts

Remembering across restarts since when a row waits: possible, but Talaria would only remember when it saw the row first, and that is not when it was queued. The sender and the time have entries.

### I-059. A counter of background alerts skipped by the "watched" rule

The counters of done and failed sessions in the status line already include those whose alert was skipped.

### I-105. Linux is shipped and merge-blocking in CI but never driven interactively

A person used the shipped x86_64 archive on Linux on 2026-12-24, recorded on #615. The ARM archive and the Homebrew package on Linux were not part of it.

### I-043. Client-side voice needs installed helper programs; no platform preset

Talaria records no sound itself (DECISIONS.md, voice helpers). Installing the helpers for you is not worth its risk: it would change your system, and the guide names one command for each. The recipe and the notices have an entry.

### I-044. Remote audio is opt-in, and one documentation sentence reads stale

Remote audio stays off until you allow it: that is the decision, with a test. The refused menu entries have an entry.

### I-046. Gateway audio capture can outlive a client detach

A recording ends when Talaria quits, changes the session or gets a signal, with tests. The other parts have entries.

### I-062. Live acceptance of runner pause, resume, stop and restart

The live run of pause, resume, stop and restart is in [the probe record](../explorations/workflow-runner-live-probe.md) (#795).

### I-063. Kanban adapter partly built; live compile probe outstanding

The adapter ships, and its live compile check passed on 2026-10-29 (#441).

### I-065. A workflow script can catch stack or memory exhaustion

The limits hold: a script that catches its own overflow affects only itself. [The script guide](../workflows/script-api.md) says so.

### I-158. Headless stream-json output (talaria -p) omits several record kinds, and four operator rulings from #278 have no recorded answer

Other kinds of records: Talaria writes more than Hermes's own stream, and nobody has named a need. The four choices, records of the reasoning among them, have an entry.

### I-159. The built-in review workflow cannot post findings to GitHub or apply fixes

`/second-opinion` puts the summary of its review into the composer. An ordinary review run leaves its findings on the screen, and a person can paste what they want to have fixed; one more way is not worth it. Posting findings has an entry.

### I-160. Ultracode toggle is not saved across restarts; no session-wide waiver; no /effort ultracode

Hyper is restored after a restart, and Tab in the `/effort` selector switches it. The yes for a whole session has an entry.

### I-073. Hermes-side requests drafted but never filed

No contributions to Hermes (DECISIONS.md, decision 6). What Talaria misses there is under "Waits for Hermes" in QUEUED.md.

### I-078. Temporary client-side workarounds waiting on Hermes

The workarounds stay (decision 6). The generator of the contract stops when Hermes declares one of the parts written by hand, so each goes at that update.

### I-166. Managed-key and recalled-plugin refusals are not named

All cases name their reason, except one that has an entry.

### I-088. Interactive tools.configure form

Space in Toolsets switches a toolset. Its provider and key have an entry.

### I-099. Phase 4 configuration non-goals (raw YAML, key delete, autosave, undo, profile rename and delete, cron cancel, QR, webhooks and others)

*Renaming and deleting a profile* are there (`N` and `d` in `/profiles`). *Raw YAML* and *taking a line out:* `hermes config edit` and `hermes config unset` do it, and a write of the whole file has no check for changes made meanwhile. *Autosave:* decided against in #216. *Undo:* `u` drops a staged change, and the review comes before saving. The other parts have entries.

### I-101. Status section in --bench-replay

The replay benchmark draws sections of its own, so a status line there would measure an imitation. The release gate with 1,000 turns runs the real client with its status line. This also closes "Include the status section in `--bench-replay`".

### I-102. Show which reasoning effort reached the provider

The status line and the `/effort` selector show the level that Hermes sends (#502).

### I-104. Apple notarization of macOS archives

The owner decided on 2026-12-24 to leave the archives without notarization (#615). Homebrew and downloads on the command line are not affected.

### I-108. Which CI checks are required on main is not recorded

`ci.yml` and DECISIONS.md name the two required checks, and GitHub's setting matches.

### I-109. Performance claims and v0.8.0 acceptance evidence

CI measures the speed limits. The receipt of v0.8.0 on #484 covers its automatic gates; no result was written down for its eight live gates and the one by a person. Later releases replaced v0.8.0, so running them for it now would prove nothing. The gates themselves are in `tools/release/gates.tsv`.

### I-172. Deferred repository tooling (Cargo dependabot, branch coverage, review_tools, micro benchmarks, required benchmark check)

Cargo is in Dependabot and the small benchmarks run in CI. No branch coverage: DECISIONS.md, "80% of lines". `review_tools` helps nobody who uses Talaria. The required check has an entry.

### I-115. Open items in the context library's own queue

That list belongs to another repository and is kept there.

### I-119. DECISIONS gaps and fired revisit triggers

All 368 decisions were read again on 2026-12-27. One condition had come true without an entry: the older part of a long session can be loaded now. It has one. The others are answered by a later entry or had an entry already.

### I-120. Handoff operator decisions 4 to 8

All five are answered in DECISIONS.md, and two have been built since.

### I-125. Bound transcript growth

1,000 turns take about 40 MB, and a tested budget guards that. Nobody asked for a limit.

### I-130. Phase 2 and 6 non-goals and stale stub comments

The other non-goals were the limits of finished work, were built since, or were never asked for. Three ideas and the comments have entries.

### Dedicated sandboxed terminal backend screen (#217)

`/config` lists the terminal backends of the gateway and says for each whether it is ready or what it lacks.

### The honeycomb in a terminal of less than 22 columns

It says that it is too narrow, and the list of agents works there.

### The board of a swarm has no times of its own

The journal beside the board has them, and nobody reads one without the other.

### What a swarm that changes files spends for nothing

The extra runs of a check keep one that fails by chance from blaming good work. The share for the final turn has an entry.

### Six smaller gaps in the work an assignment starts from

*Commits under the agent that stands on them* after a cleanup are marked `maker unknown`, and your checkout has them already. *A commit in a submodule:* Talaria runs no Git in a submodule that an agent worked in, and says that it did not look. *A join that an older version left half done* starts afresh once after an update and loses nothing. *Work on the stash* is named at the end of the run; Git does not say whose entry it is. *Small gaps in what a start says* each need a rare order of steps, and none loses work. *A long chain* takes about a second for each start, and both ways to save it give up a check; the trials are below.

### A join that was killed and then met `git gc --prune=now`

It needs a kill and a cleanup by hand. No work is lost, and the message says how to start over.

The trials with 30 assignments one after the other, from before a start asked less for each of the others:

| Change | Processes | Time |
| --- | --- | --- |
| none | 14,052 | 68 s |
| `git config` read again only after 2 s | 7,775 | 45 s |
| the folder of each finished agent read once in a run | 7,962 | 44 s |
| both | 4,165 | 30 s |

### Terminal interface feedback validated on November 25

All nine items were implemented and checked in the local release build. The project
check passed 5,646 tests with 83.70% line coverage. The previously recorded
status-command shutdown warning recurred. The numbers in parentheses refer to the
original observations.
[Terminal test](../handoff/2026-11-25-tui-test/README.md) ·
[Usability review](../handoff/2026-11-25-tui-usability/README.md)

| Order | Completed change | Verification |
| --- | --- | --- |
| 1 | Slash command search and paging (1, 2, 4) | After connecting to Hermes, `/j` showed `/journey` and `/p5js` once each. Home, End, Page Up and Page Down moved the selection. The name collision hint appears when entering the affected `/plan` command. |
| 2 | Clean menu bar and dropdowns (9) | Switched to the menu layout over a populated transcript, opened a dropdown and closed it. The first frame and subsequent menu paints cleared the underlying cells. |
| 3 | Kanban keyboard and mouse controls (10) | Ctrl+Z suspended Talaria from the board and the shell's `fg` resumed it. Ctrl+C reaches the interrupt action in board, filter and comment focus. The close hint responds to a click. The stream status uses words. |
| 4 | Readable capability errors and model-switch confirmations | Refusals survive unbound keys and remain in session history after closing the overlay. Input and rendering tests cover both sides of the 250-millisecond confirmation guard, including when the instructions appear. |
| 5 | Quiet theme and session pickers (5, 6) | `/theme` opens the picker. `/theme report` prints the full diagnostic. The 100-session limit appears inside `/resume` and disappears when the picker closes. |
| 6 | Readable compact layouts (11, 12, 17) | At 40×16 the chat status showed the abbreviated active model and approvals, slash matches kept descriptions, and the review size warning showed how to exit. Rendering tests cover word wrapping and exit hints in the other affected views. |
| 7 | Plain-language session names, settings and account notices (13–16) | The subagents view used a renamed conversation's title. Backup settings recognized saved booleans, and settings help named the gateway when a restart might be required. Empty `/copy` explained that there was no finished reply. Connector consent reflected the signed-in profile. Tests cover guest, signed-out and unknown states. |
| 8 | Discoverable keyboard help and mouse support | F3 opened help and Escape restored a composer draft containing `?`. A terminal regression test also opened help on a selected multiple-choice answer, returned to that answer and submitted it. Clicking New on the scheduled jobs screen opened the form. Keyboard-only views identify their input method. |
| 9 | OpenRouter credential setup and removal | Hermes 0.23.4 rejected `openrouter` in `model.save_key`. In a disposable profile, a saved test key survived reopening and a refused replacement. After confirmed removal, the environment file had no OpenRouter entry and reopening Providers showed “no key”. |

**Behaviors to preserve and questions still open**

- **OpenRouter in the default profile.** The operator saw “Hermes does not know
  the provider openrouter” after pasting a key on step 1 of Providers. This is
  the error from the key-saving operation described in item 9. The disposable
  profile check covered saving, reopening, a refused replacement and removal.
  The pictured form says “Saved to profile” before confirmation. The updated
  form says “Destination” and identifies the profile and environment variable.
  The outcome of the pictured attempt in the default profile is unverified.
- **Slash drafts and thinking display (3, 8).** Esc clears a lone slash and preserves
  a longer draft. The bare `/thinking` command toggles the display by design. Both have
  regression tests. The command hint now describes the toggle.
  [Slash draft test](../../crates/talaria-core/tests/integration/commands_palette.rs) ·
  [Thinking command test](../../crates/talaria-core/tests/integration/commands_local_layout.rs)
- **Workflow picker (7).** The installed build displayed saved runs in the normal
  folder. With an explicitly empty runs folder it displayed “no runs yet”, instructions
  for starting a run and an Esc hint. The earlier blank frame lacks a reproduction.
- **Interrupt and focus.** Ctrl+C interrupts the turn while an overlay keeps its
  selection or text field. Ctrl+T on a prompt card preserves card focus.
- **Timed notices.** Hermes warnings and errors already reach the transcript when
  their text changes. Talaria retains keyed notices separately and keeps up to 50
  changes to session status. The capabilities overlay now also records refusals in session
  history. [Capabilities dismissal and refusal tests](../../crates/talaria-core/src/capabilities/state.rs) ·
  [Session reducer](../../crates/talaria-core/src/session/reducer.rs)
- **Accessibility.** Reduced motion already has tests for a stationary workflow glyph
  and the activity line. Retain that acceptance check for future motion. Print mode
  handles a single prompt. Screen-reader behavior in an interactive conversation still
  needs an assistive-technology session before defining a defect or choosing a linear
  interaction mode.

The afternoon review also changed how a command collision reaches the transcript,
which Kanban keys respond to a click, and what stays visible on narrow screens.
[Accepted recommendations and regression coverage](../handoff/2026-11-25-tui-recommendations-accepted/README.md)

## Outcomes for the deferred inventory of 2026-11-11

### I-003. Resizing the inline view can leave stale rows or push live rows into scrollback

built in #598

### I-014. Pager, side-cell and checklist theme tokens (#213 ruling C-6)

built in #486

### I-138. No command creates or scaffolds a theme file

built in #606

### I-139. When Hermes's skin-name check is inconclusive, /skin saves the name first and a failed restore can leave an unknown skin saved

built in #601

### I-025. A view listing composer keyboard shortcuts

built in #856

### I-027. Interrupting an Ultracode prompt can overwrite the draft

built in #599

### I-032. Keep a partial reply when a credential fails mid-stream

built in #603

### I-064. Worktree retention policy undecided; the live proof was recorded as missing

built in #819

### I-157. A goal that Talaria first sees already finished gets no completion notice

built in #602

### I-163. Prompts typed by another viewer of the same session never reach Talaria's stream

built in #821

### I-167. Safety-refused turns have no handling

built in #821

### I-096. Frozen status-line doc names Python-era config paths

built in #859

### I-097. Status-line field for the agent's working folder

built in #604

### I-098. Restart needed for config changes; no in-app feedback

built in #605

### I-121. Python-era leftovers

built in #859

### I-173. Python-era hands-on notes never traced in Rust

dropped: the client it describes is gone

## Superseded by ADR-0010

### Decide on the 2026-10-22 next-steps handoff (rewrite against the Hermes gateway)

Superseded by ADR-0010, accepted 2026-10-23.

**Priority.** P0 — every other entry in this file assumes the Python client continues.

**Evidence.** [`docs/handoff/2026-10-22-next-steps/`](../handoff/2026-10-22-next-steps/README.md):
sixteen research reports, a live attach probe, a stack bake-off and two working reference clients.
The recommendation is a Rust rewrite (draft ADR 0010). Talaria 0.6.5 cannot answer
approval prompts against current Hermes, is slow to launch and while streaming, and attaches through a
legacy path; Hermes now offers one gateway per machine, a generated contract, and durable sessions.

**Worth it when.** Now. The operator decided on 2026-10-23; the ADRs are in
platform-specs/04-architecture/adrs/, and the entries below that concern the Python client are still
to move to ARCHIVE.md as superseded.

### Eleven public exports have no production caller — v0.4 accumulated review

Superseded by ADR-0010, accepted 2026-10-23.

**Priority.** P3 — none can hurt anyone; all of them read as live to a future maintainer, which is the
cost.

**Evidence.** A mechanized sweep of all 320 names exported by `__all__` across `talaria/` found 12
with zero production call sites. One was a real defect and is fixed (`truncation_note` — evictions
were silent). The other eleven fall in three groups:

| Group | Names | Why it is not urgent |
| --- | --- | --- |
| Superseded | `decode_identity` | `decode_selection` replaced it; the old 3-part split is tested in isolation only |
| Test-only helpers living in production modules | `apply_frames`, `route_frames`, `stale_for`, `probe_set_is_permitted`, `unprobed_methods` | each has real test callers; the smell is that they are exported, not that they exist |
| Declared and never read | `EXPIRE_EVENT_KINDS`, `GATEWAY_STATUS_WORDS`, `RecordOutcome`, `read_credential_document` | referenced by nothing at all, not even a test |

`sync_queue` is a twelfth zero-caller export and is **correct as-is** — its own docstring says it is
"never called by a reduction here" and explains why.

**Worth it when.** The next change that touches one of these modules for another reason. Deleting
public API surface across five modules is its own change with its own review, and doing it as a
by-product of a review pass would put unrelated churn in a remediation commit.

**The sweep itself is worth keeping.** The script that found this is throwaway, but the check is not:
"which production call site reaches this?" has now found four dead paths across U6, U7 and U8B plus
this one. Consider making it a gate rather than a habit.

### The settled-item bound became live in U8B and nothing measures what it costs

Superseded by ADR-0010, accepted 2026-10-23.

**Priority.** P3 — recorded because U8B is what activated it, not because it is urgent.

**What.** `SETTLED_ITEM_LIMIT` (`talaria/domain/state.py:3938`) caps `settled_items` at 256 newest,
and `settle_queue_item` has kept only that many since it was written. Until 2026-08-19 nothing wrote
to it, so the bound was inert. U8B gave it a production caller, so eviction is now reachable: after
256 further latches, an older tombstone falls off, and if the gateway is *still* listing the approval
that tombstone named — which is exactly the ambiguous-outcome case the latch exists for — the item is
offered again.

**Why it is not blocking.** Re-offering after 256 latches is strictly better than the shipped
behaviour it replaced, which was re-offering immediately, every poll, forever. U8B narrows the window
rather than opening one. The failure needs a single session to answer 256 prompts while one
ambiguously-answered approval stays outstanding on the gateway.

**Worth it when.** A live run produces enough answered prompts for the bound to be reachable, or the
first report of an approval re-appearing after it was answered. The measurement to take first is how
many latches a real working session accumulates in a day — if that is two orders of magnitude below
256, this stays closed.

**Rejected without measuring.** Raising the cap. The bound exists for R3's fixed-size discipline and
guessing a bigger number trades a known bound for an unknown one.

### ~~Pin a runtime alias while a prompt still references it~~ — GATE FAILED 2026-08-18, superseded

Superseded by ADR-0010, accepted 2026-10-23.

**Not taken, and the measurement is why.** The operator gated this on quantifying the new bound —
four slots plus outstanding prompts per row — before any code moved. Twelve ordinary
land-approve-switch-away cycles against ONE durable row:

```
outstanding prompts   : 12
distinct session ids  : 12
row runtime_ids kept  : ('rt-8', 'rt-9', 'rt-10', 'rt-11')
after age-out at 1000x APPROVAL_STALE_AFTER: 11 prompts remain
=> pinned aliases would be : 11
```

Eleven permanent pins after twelve cycles, growing linearly with no ceiling. Pinning would have moved
U3's unbounded growth out of the alias window and into the pin set, which is the one thing the
four-slot bound exists to prevent.

**The root is one level lower than this entry assumed.** A non-focused session's approval has no
clearing path at all: there is no gateway `approval.expire` event (the catalogue carries
`secret.expire`, `sudo.expire`, `clarify.expire` and `terminal.read.expire` only), `age_out_approvals`
is focus-scoped at `talaria/domain/state.py:1454`, answering requires focus because
`respond_to_prompt` refuses a wrong-session answer, `focus_session` deliberately retains `prompts`
per its own docstring, and nothing drops prompts on row retirement or eviction. At a thousand times
the stale threshold the age-out removed exactly one prompt: the focused one.

**Superseded by the lifecycle fix, and then re-asked and declined on the new number.** The split
landed — `age_out_approvals`'s removal is unconditional, its presentation effects stay focus-scoped
(DECISIONS.md, 2026-08-18) — and the same probe was re-run against it:

```
after 12 land/approve/switch-away cycles on ONE durable row:
  outstanding prompts   : 12      (transient peak, unchanged)
  row runtime_ids kept  : 4
  after age-out at 1000x stale: 0 prompts remain
  => pinned aliases would be  : 0
```

**The bound is now statable, which was this entry's own re-ask condition: steady state zero extra
pins, transient at most eight extra aliases (twelve outstanding against a four-slot window) for at
most one 300-second stale window.** The re-ask condition is therefore met, and the operator declined
it anyway on 2026-08-18, for a reason worth keeping: the split converted pinning's purchase from
closing an unbounded leak into shaving a bounded transient, and that no longer justifies reopening
U3's reviewed fixed-size-row decision. Not "still unbounded" — bounded, and no longer worth the
price.

**What would change that.** A workload where many re-lands of one durable session fall inside a
single stale window, making the transient large rather than eight; or U8 answering the keyless-approval
question (see the plan's U8 section) such that the unplaceable fold can be deleted, at which point
pinning and fold-deletion are one purchase rather than two.

### ~~An approval cannot be answered from the keyboard on macOS~~ — CLOSED 2026-08-16

Superseded by ADR-0010, accepted 2026-10-23.

**Closed.** v0.3's card-owns-focus unit removed the mechanism this entry names: `talaria/ui/prompts.py:1172` now reads `if focus_new and card.action_widget is not None`, so a button-backed approval card takes the caret itself when the composer is empty — the `Input`-only restriction is gone, and with it the dependence on the eaten `F1`, whose binding v0.3 removed outright. Confirmed in use by the operator's hands-on drive of v0.3 in a real terminal against a live gateway (attested 2026-08-16, functionally fine). **Still open from the "Related, same root" paragraph below:** the mis-aimed mouse. The v0.3 diagnosis refuted this entry's mixed-height suspect — Talaria maps clicks by entry id, never by line offset, so the mechanism is below Talaria — and the hand-driven capture that would separate the remaining candidates was cut from v0.3 by decision D13 and has not happened.

**Author.** v0.2 hands-on drive, 2026-08-10
**Priority.** P0
**Effort.** Small for the unblock, Medium to do properly
**Worth it when.** Before anything else in v0.3 — this is the answerability spine, shipped one release ago, not working for the only person who uses it.
**Context.** Full write-up and the surrounding nineteen notes: [docs/analysis/2026-08-10-v0-2-hands-on-notes.md](../analysis/2026-08-10-v0-2-hands-on-notes.md).

A prompt card never takes focus when it mounts unless it is input-backed — `talaria/ui/prompts.py:1171` reads `if focus_new and isinstance(card.action_widget, Input)` — and the comment above it states the consequence plainly: every other kind "is reachable exclusively through the jump". An approval card is button-backed. The jump is `F1`, and `F1` does not arrive: it was pressed repeatedly against a live approval and nothing moved. The card meanwhile prints `enter select · esc decline`; both were tested with focus in the composer and neither does anything. The card was answerable only with the mouse.

`F1` is not mis-bound. `talaria/ui/app.py:770` binds it to `jump_to_prompt` with `priority=True`, the identical form used by `F8`, `F9` and `F10` on the three lines below — and `F8`/`F9` were driven successfully in the same session, so function keys as a class reach the application. `F2` is separately confirmed eaten by macOS Mission Control. What claims `F1` is not yet established, and it decides the fix: an alternate binding on a surviving key is nearly free, whereas "the desktop owns our whole hotkey row" is a redesign.

**Related, same root.** The mouse is the only working path to the card, and the mouse is also mis-aimed — a double-click landed several rows above the clicked line, which is separately why the terminal's own select-and-copy never reaches through the Talaria pane. Suspect: the mixed-height widget layout v0.2 introduced. Undiagnosed.

### Decide which Validate jobs are required status checks on `main`

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.2.0 release, 2026-08-11
**Priority.** P1
**Effort.** Small
**Worth it when.** Before the next release, since a release is when the gap costs the most.
**Context.** [LEARNINGS.md](LEARNINGS.md) under 2026-08-11.

Branch protection requires exactly `python-check (3.12)` and `python-check (3.13)`. The Node `check` job and both `install` jobs run but cannot block a merge. `check` failed on a Prettier violation in ADR-0006 and merged red twice — with the block-markdown work (`05ecaa6`) and with the v0.2.0 release merge (`d925891`) — before it was noticed and fixed in `5211a8c`.

The argument for adding them: a job that cannot block will drift again, and it already did, straight through a release. The argument against: `check` covers the TypeScript reference recorder, whose failure mode is narrow. Either answer is defensible. **What is not defensible is leaving it undecided**, which is the state that produced two red merges. Audit with `gh api repos/infiquetra/talaria/branches/main/protection`.

**Re-verified 2026-08-16.** Protection still requires exactly `python-check (3.12)` and `python-check (3.13)`; the decision is still unmade.

### ~~`--resume` reattaches to the session and throws away its entire conversation~~ — CLOSED 2026-08-09

Superseded by ADR-0010, accepted 2026-10-23.

**Closed.** U4 of the v0.2 answerability spine (pull request #45, merge `529928c`) renders the
`session.resume` reply's history as committed transcript entries, names an omitted history via
`messages_omitted`/`message_count`, and was verified live in the U8 acceptance run — leg 6 of
[docs/plans/2026-08-09-u8-live-acceptance-results.md](../plans/2026-08-09-u8-live-acceptance-results.md)
rendered all sixteen prior messages before any live event.

**Priority.** P1 — the flag works and the feature does not. Found 2026-08-07 by the reply-side pass
that closed row 6, then confirmed on screen rather than left as a code reading.

**Evidence, measured.** `talaria --resume` was run against a session that had just held a real
exchange. The gateway's `session.resume` reply carried `message_count = 3`, a `messages` array of
three entries, and `messages_omitted = False` — it withheld nothing. **Talaria rendered an empty
transcript.** Nothing follows the reply on the wire that could carry the history either: the frames
after it are `sessions.changed`, `session.info` and `session.reclaimed`, so the reply's `messages`
array is the history, not a summary of one delivered elsewhere.

**Mechanism.** `TalariaApp._land_session` (`talaria/ui/app.py`) reads exactly one field out of the
reply, `session_id`, and returns. `messages` and `message_count` appear nowhere in the package outside
the compatibility baseline — grep finds two hits, both in `talaria/domain/compat.py`. The transcript
is built from streamed events, and a resume streams no events for messages that already happened.

**Why nothing caught it.** Row 19's acceptance run graded `--resume` **pass** on 2026-08-07, and that
grade is correct for what it measured: which session each startup path lands in, settling KTD7's
precedence chain. Nobody asked whether the conversation appeared. A startup path that lands correctly
and shows nothing passes a landing test.

**The smaller case, worth fixing in the same change.** `messages_omitted` is a `bool` the gateway sets
on all three `session.resume` success paths (`methods_session.py:466`, `:551`, `:712`). When it is
true the gateway sends `messages: []` while `message_count` still reports the real length — "there are
*n* messages and I am not sending them". Talaria reads neither, so once the history renders at all,
a withheld history would render as a complete short one unless the flag is read too. The key was not
in `talaria/domain/compat.py` until this pass added it.

**Effort.** Medium. The history has to be projected into the same transcript state the event stream
feeds, which is where the design question sits — not in the reading of the reply.

**Worth it when.** Before `--resume` or `--session <id>` is recommended to anybody. A resumed session
is exactly where a reader trusts the transcript to be the whole conversation, and right now it is
reliably empty.

### ~~`absent_capability` blames the gateway's version for a mistyped profile name~~ — CLOSED 2026-08-17

Superseded by ADR-0010, accepted 2026-10-23.

**Closed by.** Two units, one rule. v0.4's U4 fixed the reported HTTP case: a 404 carrying a
`profile` parameter is re-probed with a bare GET, and a route that answers 2xx or 405 to the bare
path reclassifies the failure as `unknown_profile`
(`_disambiguate_absent_capability`, `talaria/transport/admin.py`). v0.4's U5 generalized the rule to
the JSON-RPC probe path it had never been applied to: a `-32601` on a request that carried parameters
is re-asked bare before `missing` may be returned, and a bare re-ask that is answered reclassifies
the verdict as `parameter-invalid` (`_reask_bare`, `talaria/transport/compat_check.py`). The same
sentence governs a replayed recording, so a corpus holding only a parameterized failure reproduces
`parameter-invalid` rather than inventing an absence
(`classify_recorded_reply`, `talaria/domain/compat.py`). Pinned by
`test_a_parameterized_failure_is_reasked_bare_before_absence` and
`test_a_recorded_parameterized_method_not_found_is_not_read_as_absence`, both verified to fail with
the re-ask removed. The generalizable rule is in [LEARNINGS.md](LEARNINGS.md), "Absence needs two
calls, not one, wherever one status code does two jobs".

**Priority when open.** P1 — the message actively misdiagnoses, and it fires on the most likely operator error.
Found 2026-08-07 while exercising row 19's absent-capability branch against a live gateway.

**Evidence.** `GET /api/model/options` returns 200; `GET /api/model/options?profile=no-such-profile`
returns **404**. Talaria's admin client maps any 404 on an admin path to `absent_capability` with the
message "this gateway does not serve /api/model/options; it predates the admin model API"
(`talaria/transport/admin.py`, the 404 branch of `_http_error`). Reproduced live: the gateway plainly
does serve the endpoint, because the unparameterized request to it succeeded moments earlier.

**Mechanism.** The 404 is doing two jobs. Hermes returns it both for "this route does not exist" (a
genuinely old gateway) and for "this route exists but that profile does not". The client cannot tell
them apart from the status code alone, and it guessed the rarer one. A version skew is a once-a-release
event; a mistyped or stale profile name is an everyday one.

**Why it matters more than a wording nit.** The message names a cause the operator cannot act on and
hides the one they can. Told the gateway predates the API, the reasonable next move is to upgrade
Hermes — which will not help, because the profile name is still wrong.

**Effort.** Small. The two cases are distinguishable without guessing: a request carrying a `profile`
parameter that 404s should first re-ask without it (or consult `GET /api/profiles`, which the client
already calls) and report "no such profile" when the bare path answers. Only a 404 on the bare path is
evidence of an absent capability.

**Worth it when.** Before the profile picker is used by anyone but its author — U4 makes profile-scoped
requests routine, which makes this the everyday failure rather than a corner case.

### ~~The model picker is a numbered list, not a picker — KTD3's anti-modal decision needs reopening~~ — CLOSED 2026-08-07

Superseded by ADR-0010, accepted 2026-10-23.

**Closed by.** The picker redesign. The operator chose the modal shape; KTD3 is overturned and the
reasoning is recorded in [DECISIONS.md](DECISIONS.md), "The picker is a modal dialog, overturning
KTD3 — a listing is read, a picker is operated". `talaria/ui/dialog.py` is the dialog,
`talaria/domain/selection.py` the pure selection model behind it, and the foldable `PickerRegion` is
removed rather than kept alongside. Arrows move, `enter` selects, typing filters, `escape` clears the
filter then pops a stage then closes; `right` and `left` are second names for select and back. 58 new
tests; the selection rules are asserted without a terminal, the key routing with one.

The operator's first round of feedback landed in the same change: the dialog now opens on the model
in use, tracked by Talaria itself because the gateway does not publish it (see
[LEARNINGS.md](LEARNINGS.md), "The picker marked the wrong model after a switch"), and each row shows
the number `/models <n>` actually takes rather than its position on the stage.

**Two things this closure did not do**, both smaller than the original item and neither blocking:
the dialog is built from the listing held at the moment it opens and a refetch arriving while it is
up does not restock it (a selection against a stale listing is still refused on the epoch check, so
this is a display staleness, not a wrong dial); and `ctrl+p` remains Textual's, see the P2 below.

**Priority.** ~~P0 — the picker is the headline feature of the 2026-08-06 work and it does not do the
thing its name promises. Raised by the operator on 2026-08-07, on first live use.~~

**What was observed.** `/models` renders a read-only list and selection requires typing `/models <n>`.
`talaria/ui/picker.py` has **no key handling at all** — no highlight, no cursor, no navigation — exactly
like `talaria/ui/palette.py`, which it was modelled on. `F6` toggles the region and that is the whole of
the interaction. The operator's words: "I expected it to work like the Hermes TUI. `/models` would open
up a dialog picker of some sort, not just a list I now need to pick a number."

**Why it shipped this way.** KTD3 of the 2026-08-06 plan chose a foldable region over a modal overlay,
citing `talaria/ui/palette.py:1-22`'s rejection of a modal search box on the grounds that it "would put
a second focus owner in front of the composer." That reasoning is sound as far as it goes and it was
applied consistently. What it did not weigh is that the command *listing* is something you read, while a
*picker* is something you operate — the same answer does not serve both.

**The actual obstacle, so nobody re-derives it.** The composer owns `Enter` as "send message"; a picker
wants `Enter` as "select the highlighted row". KTD3 avoided the collision by giving the picker no focus
at all, and the numbered list is the price of that dodge. Hermes does not face this because its picker
is modal — while it is open, nothing else owns the keyboard.

**Two shapes were put to the operator.** A modal dialog (arrows move, `Enter` selects, `Esc` cancels,
typing filters — overturns KTD3 and needs its own recorded decision), or a navigable region where
`Enter` selects only when the composer is empty (keeps KTD3, but the conditional `Enter` is a rule the
operator has to learn). The operator deferred the choice to finish the row-19 acceptance run first, so
**the shape is still open** — do not treat the modal as decided.

**Effort.** Medium. `PickerRegion` already renders providers, models, the current marking and the
unauthenticated/warning states; what is missing is a selection model and key routing. The modal shape
additionally needs a focus owner and a restore-focus-on-close path.

**Worth it when.** Before anyone calls the picker done. Row 19's acceptance run is being completed
against the shipped interface deliberately, with the operator's agreement, so this does not block the
gate — but it does block claiming the feature is finished.

### ~~Run the Textual validation gate~~ — CLOSED 2026-08-03, verdict **pass**

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** Reconsidered language and TUI framework analysis
**Priority.** P0
**Effort.** Medium
**Worth it when.** Before adding product behavior beyond the current TypeScript bootstrap shell.
**Context.** Drive one bounded Textual projection from a framework-neutral Python reducer and the existing frame-log contract. Prove coalesced streaming, bounded transcript mounting, scroll anchoring, deterministic `run_test()` and `Pilot` behavior, selected pseudo-terminal behavior, framework-independent domain state, strict typing and linting, and clean `uv tool install` launch.
**Amended 2026-08-02 by ADR-0004.** The fallback is no longer Go with Bubble Tea. The language is settled as Python, so a framework failure selects a different Python presentation layer — which is why identifying one is now a prerequisite rather than a contingency. Choose the vertical slice from the Hermes terminal UI feature inventory rather than from a generic renderer stress list, so the gate produces a prototype instead of a harness.

**Closed by.** Unit U5 of the [v0.1 prototype plan](../plans/2026-08-02-talaria-v0-1-prototype-plan.md), on the third run of the day. All thirteen threshold checks passed; measurements, corpus identities, the full three-verdict sequence and explicit non-claims are in [Textual validation gate results](../analysis/2026-08-03-textual-validation-gate-results.md), with the machine-readable record at [`evidence/2026-08-03-textual-validation-gate.json`](../analysis/evidence/2026-08-03-textual-validation-gate.json). Re-runnable as `uv run talaria gate --corpus <recording> --deltas 50000`, which exits non-zero on a fail verdict. Headline numbers: 501 mounted line widgets against a ceiling of 600 (peak, not steady state — the pane condenses before it mounts), 44.3 MB resident growth against 300 MB, 15.3 coalescing flushes per second under sustained streaming against 25, and zero content loss across 24 checkpoints. The framework choice is [ADR-0005](../../platform-specs/04-architecture/adrs/0005-textual-is-talarias-presentation-layer.md), `accepted`.

**What the gate did not measure, so it is not mistaken for closed.** Real-terminal behaviour (tmux, a live emulator, IME composition) was not exercised — the run is headless, and those belong to U10's acceptance. The fallback assessment of `prompt_toolkit` stands unretired.
**Refs.** [Reconsidered language and TUI framework analysis](../analysis/2026-08-02-language-and-tui-framework-analysis-reconsideration.md), [ADR-0004](../../platform-specs/04-architecture/adrs/0004-talaria-is-a-python-client.md), [ADR-0005](../../platform-specs/04-architecture/adrs/0005-textual-is-talarias-presentation-layer.md)

### ~~Identify and assess a Python fallback presentation layer~~ — CLOSED 2026-08-02

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** ADR-0004
**Priority.** P0
**Effort.** Small
**Worth it when.** Before the Textual gate runs, so a failure has somewhere to go.
**Context.** Every analysis in the chain evaluated Textual as the only Python candidate; the others were all in other languages. Settling the language on Python therefore leaves the fallback set unevaluated. If Textual fails on transcript cost or pseudo-terminal correctness, nobody has assessed what replaces it. Name at least one alternative and check it against the same gate criteria — enough to know it exists and is plausible, not a full comparative analysis.
**Closed by.** Unit U4 of the [v0.1 prototype plan](../plans/2026-08-02-talaria-v0-1-prototype-plan.md), discharging PC8/KTD12. `prompt_toolkit` is assessed against the gate criteria to plausibility depth (with `urwid` recorded as secondary candidate) in [Python fallback presentation layer](../analysis/2026-08-02-python-fallback-presentation-layer.md), dated before the U5 gate verdict. Verdict: plausible on all five assessed criteria — bounded transcript strategy, streaming coalescing, multi-line editing/bracketed paste, headless test story, install cleanliness.
**Refs.** [ADR-0004](../../platform-specs/04-architecture/adrs/0004-talaria-is-a-python-client.md), [Python fallback presentation layer](../analysis/2026-08-02-python-fallback-presentation-layer.md)

### ~~Prove the Hermes transport seam~~ — CLOSED 2026-08-03

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** Project bootstrap
**Priority.** P0
**Effort.** Medium
**Worth it when.** The prototype shell is ready for the first real integration slice.
**Context.** Talaria needs capability discovery, session lifecycle, prompt streaming, cancellation, and approval handling before UI work can be judged against real Hermes behavior.

**Closed by.** Unit U7 of the [v0.1 prototype plan](../plans/2026-08-02-talaria-v0-1-prototype-plan.md): `talaria/transport/attach.py`, `talaria/transport/rpc.py`, `talaria/transport/credentials.py`, and `LiveSource` in `talaria/transport/source.py`, with the live-submit and interrupt wiring in `talaria/ui/app.py` and `talaria/ui/composer.py`. Evidence is `tests/transport/` (78 tests) plus `tests/ui/test_live_wiring.py`.

**What is proved, and by what.** Each of these runs against a stub gateway that is a *real* WebSocket server on loopback, dialled with the real `websockets` client — not a hand-written double, because a double would prove that Talaria calls a function with a string rather than that a server which only reads the URL query can authenticate the connection.

- **Attach over the authenticated path.** The credential arrives as the `?token=` URL query parameter and nowhere else, matching the pin's `ws.query_params`-only check (`hermes_cli/web_server.py:14443-14524`).
- **Credential acquisition, per dial.** Environment, then a `?token=` already on `TALARIA_GATEWAY_URL`, then `<config_dir>/credentials` (refused unless `0600` or stricter), then a non-echoing prompt — proved against a real pseudo-terminal, and confirmed to fail if the prompt is swapped for `input()`.
- **Prompt streaming.** Identical ordered frames from a file and from a socket produce identical domain state after *every* frame, not merely at the end (AE16 / R31).
- **Cancellation.** `session.interrupt` marks the turn cancelled only on a confirmed reply; an interrupt whose outcome was lost with the transport changes nothing and says so (R4, AE8).
- **Reconnect.** Distinct visible states, a credential re-read on every dial (a rotated token is picked up), no duplicate transcript entries, outstanding prompts re-keyed once, and sub-agent terminal states preserved against a re-announced start (R35, F6).
- **Lost outcomes.** An RPC interrupted by a disconnect resolves to `unknown`, and a reply from a stale connection epoch is counted and discarded rather than resolving a reused request id into a false success (KTD13).
- **Recording.** Both directions now pass the U2 redaction boundary before any frame-log write.

**What is deliberately NOT closed by this, so it is not mistaken for done.**

- **No live attach against a real Hermes gateway was performed.** Every assertion above is against the stub. The plan's verification clause asks for a smoke attach against a harness-launched local gateway; that belongs to U10's acceptance run and is queued below.
- **Capability discovery and session lifecycle** — the two other clauses of this item's original context — are R34 and R2, owned by U10 and U3/U10 respectively. This item closes the *transport seam*; it does not close the startup path that chooses a session, which is why a bare `talaria` run still exits rather than dialling.
- **Approval and the four blocking bridges** are U8.

**Refs.** [Project direction](../analysis/2026-08-01-hermes-tui-project-direction.md), [v0.1 prototype plan](../plans/2026-08-02-talaria-v0-1-prototype-plan.md) unit U7

### R1's environment clause is unmet, and no change to Talaria can meet it

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure)
**Priority.** ~~P0~~ — **closed 2026-08-07**, see the closing block at the end of this entry. It was P0 because it was a security requirement recorded as met nowhere, with a mitigation that was an operator procedure not written down outside this journal and the verdict document. The mitigation is now in `README.md` and the grading question is answered; the underlying platform fact is unchanged and is not what the P0 was about.
**Effort.** Small (a documentation decision), or Medium (removing the environment credential source entirely).
**Worth it when.** Before Talaria is used by anyone other than its author on a shared machine.

**Context.** R1 asks that a running Talaria's command line **and environment** carry no credential. The argv half holds and is now measured across every shipped entry point that can hold a credential — the bare launcher, `talaria record`, and `talaria refresh-credential` — each launched as a real subprocess holding a live credential, showing no token, no `?token=` URL and no endpoint in `ps -ww` / `/proc/<pid>/cmdline`, with every environment entry carrying the credential one the process was launched with, and a classification guard that fails a new subcommand until someone declares whether it belongs on this list (`tests/transport/test_process_surface.py`). **This sentence previously read "The argv half holds and is measured" citing only the bare launcher.** That was an overclaim: the cited test built the launcher alone (`parse_args([])`), so it said nothing about `talaria record`, which at the time took its credential as a `?token=` on its own command line — the exact leak this file's environment half describes, just reached through argv instead. The 2026-08-05 credential-and-bridge-drift remediation plan (`docs/plans/2026-08-05-credential-and-bridge-drift-remediation-plan.md`, units U2–U3) closed both the leak and the narrow probe; this paragraph is corrected rather than left to quietly become true on its own. The environment half cannot hold when the operator uses KTD11's highest-precedence source, `HERMES_DASHBOARD_SESSION_TOKEN`: the kernel snapshots the environment block at `exec` and `/proc/<pid>/environ` serves that snapshot for the life of the process, so `os.environ.pop` changes nothing a reader can see; macOS exposes the same to the owning user through `ps -E`.

The mitigation exists and is measured: KTD11's third level, a `0600` file at `<config_dir>/credentials`, leaves the process environment clean (`::test_the_credential_file_route_keeps_the_environment_clean`).

**Do.** Decide one of two things and write it into the README rather than only here. Either (a) document the credential file as the supported route whenever the process surface matters, and keep the environment variable as a convenience with a stated caveat; or (b) drop the environment variable from the precedence chain, accepting that it is the variable Hermes's own dashboard publishes and that dropping it costs every operator a setup step.

**Decided 2026-08-06 — option (b) — and this entry stays open on a narrower residual.** Unit U3 of the model-picker plan deleted `TOKEN_ENV_VAR`, the `_resolve` branch that read `HERMES_DASHBOARD_SESSION_TOKEN`, and the `"environment"` label from `CredentialSource`; `README.md` now documents the three surviving routes and names the credential file as the one with no environment footprint. The rationale, and the exact limit on how far the daily-driver verdict's row 13 may be re-graded on it, are in `DECISIONS.md` under "`HERMES_DASHBOARD_SESSION_TOKEN` leaves the credential chain, and row 13 may be re-graded exactly one step — not to *met*". **The entry is not retired**, because the decision closed the *question* and not the *requirement*: route 1 — a `token` on `TALARIA_GATEWAY_URL` — survives by explicit design and is an environment variable carrying a credential, and an inherited variable stays readable from `/proc/<pid>/environ` and `ps -E` regardless of what Talaria reads. Removing route 1 needs Hermes to hand a client its session token by some route other than the endpoint URL, which is work in Hermes and out of this repository's scope. Re-scope this entry to that, rather than closing it: the P0 label now attaches to the residual, not to the undecided question.

**Route 1 was removed on 2026-08-07, and the sentence above about it needing work in Hermes was wrong when written.** Hermes had had such a route since 2026-08-04 and this repository was already using it: `talaria refresh-credential` fetches the dashboard index unauthenticated and reads the injected session token out of the page. Nothing in Hermes changed. `resolve_endpoint` now **refuses** a configured endpoint carrying a credential — in `TALARIA_GATEWAY_URL`, in the credential file's `url` key, or on the `talaria record` command line — instead of stripping it, and `LoopbackTokenProvider` has no environment injection point at all. Two routes remain: the `0600` credential file and the interactive prompt. Verified against a live gateway both ways on 2026-08-07: an environment-free configuration (both halves from the file) recorded a `gateway.ready` frame under `env -i`, and an exported credential-bearing endpoint was refused with the value appearing zero times in stderr. Full account and the two false premises in `DECISIONS.md` under "The endpoint URL stops being a credential source, and the decision that kept it is reopened because both its premises measured false".

**What is left of this entry, and it is one thing.** An inherited `HERMES_DASHBOARD_SESSION_TOKEN` stays readable from `/proc/<pid>/environ` and `ps -E` for the life of the process. No code change reaches it: the kernel snapshots the block at `exec`, and re-execing with a scrubbed environment narrows nothing, because the same-user reader who can read Talaria's environment can equally read the launching shell's. The mitigation is an operator procedure — do not export a gateway credential — and it is now documented in `README.md` as the only thing left to do.

**Do, and it is a grading decision rather than code.** Decide whether row 13 grades *Talaria* or *the machine Talaria runs on*. Every other row in that table grades Talaria; this one currently grades a variable Hermes publishes and the operator's shell exports. Re-scoping it with a named, falsifiable condition — the way `terminal.read.respond` was re-scoped out of row 6 — is available and is the operator's call. The alternative is that row 13 never reaches *met*, which is a defensible answer but should be a chosen one.

**Closed 2026-08-07 by that decision: row 13 grades Talaria.** The operator's reasoning was that every other row in the table grades Talaria and this one should too. Row 13 is re-titled from "the environment carries no credential" to "Talaria places no credential in its environment", graded `met`, and the inherited variable is scoped out of it — named, not dropped, with the falsifier and the ruled-out reading in the verdict document under §The inherited variable is out of scope for row 13. That was the last condition on the v0.1 daily-driver gate, so the verdict moved to **READY** in the same edit. The rationale and the alternatives rejected are in `DECISIONS.md` under "Row 13 grades Talaria, not the machine Talaria runs on".

**What did not change, and is the thing to check before quoting this entry.** R1's environment clause is still not met when an operator exports a credential. The inherited variable is still readable from `/proc/<pid>/environ` and `ps -E` for the life of the process. Nothing about the kernel, the platform, or Talaria's reach over its own inherited environment moved — only what row 13 is asking about. The falsifier is four existing tests, checked on every suite run: if any member of `CredentialSource` names an environment variable, if `LoopbackTokenProvider` regains an injection point, if a configured endpoint is read for a credential rather than refused, or if a running Talaria's environment carries a credential name it was not launched with, the exclusion is wrong and the row reopens.

**The operator procedure this entry existed to force into writing is written, and stands.** `README.md` documents the `0600` credential file as the supported route and `talaria refresh-credential` as the way to write it. The one remaining operator job is one line: do not export a gateway credential.

**The cost of option (b) fell sharply on 2026-08-04.** The argument for keeping the environment variable was that the file route costs "every operator a setup step" — and that step was the awkward part, because the dashboard mints its session token at server start and keeps it in memory only, so the file had to be rewritten by hand after every dashboard restart, with the token passing through a shell prompt and into shell history on the way. `talaria refresh-credential` (`talaria/transport/refresh.py`) now writes that file from the page the dashboard already serves its own web UI, at `0600`, preserving the file's other keys, without the value ever reaching a terminal. The recurring step is now one command that prints nothing secret. That does not decide the question — it removes the practical objection to the answer that is better for R1.

**Also relevant:** the environment variable is no longer the only route that survives a restart unattended, which was the other implicit argument for it.

**Do not.** Widen R1's wording so the argv half satisfies it. The failing half is asserted by a test that asserts the *failure*, so if Talaria ever does scrub its inherited environment that test goes red and somebody has to remove it on purpose.

### ~~R2, R3 and the F1/F7 live demonstrations are unmet — the whole live acceptance run~~ — CLOSED 2026-08-16, by operator attestation

Superseded by ADR-0010, accepted 2026-10-23.

**Closed.** The operator has driven the interface by hand in a real terminal against a live Hermes gateway — the v0.2 hands-on drive (2026-08-10) and again on v0.3, attested 2026-08-16: functionally fine, with interface feedback deliberately held for the theming-and-readability work. On that attestation the remaining steps are retired as scheduled work. **What was never produced:** step 1's three-startup-paths capture and step 3's compatibility-check output were not recorded, and `docs/plans/2026-08-06-u6-row19-operator-checklist.md` was never run as written. The v0.1 daily-driver verdict is a dated artifact and is not re-graded by this closure.

**Author.** v0.1 milestone-2, unit U10
**Priority.** P0 — this is the gap that makes the daily-driver verdict *not ready*.
**Effort.** Medium.
**Worth it when.** Immediately; it is the first thing that should happen after this branch lands.

**Context.** U7's queued smoke-attach item above names the transport half. U10's own verification clause names three more, and none of them happened: **R2** (a real attach resolving KTD7's precedence chain against a running gateway and landing in the expected session), **R3** (one prompt streamed to completion through the live path, its transcript compared against replay from the same recorded frames), and the origin's **F1** and **F7** flows demonstrated live in an isolated session.

What U10 *did* build is the path they would exercise. `talaria/cli.py:build_live_app` assembles the live shell, and `TalariaApp.open_session` resolves the selection into `session.create`, or `session.most_recent` followed by `session.resume`, or a direct `session.resume` — all proved against the loopback stub in `tests/transport/test_session_startup.py`, including the order (compatibility probes before the open) and the parameters as the *server* received them. Nothing in it has been answered by Hermes.

**Do.** Run the smoke-attach above and, in the same isolated session: (1) launch bare, with `--resume`, and with `--session <id>`, and record which session each lands in; (2) submit one prompt and let it stream to completion with `--record` on, then run `talaria replay` over that recording and diff the two transcripts; (3) record the compatibility check's real output — how many of the five read-only probes come back `present`, and whether `spawn_tree.list` refuses the fixture. Then update the evidence table and the verdict in `docs/analysis/2026-08-02-v0-1-daily-driver-verdict.md`.

**Recording this is now possible from the client, which it was not when this item was written.** `LiveSource` accepted a recorder and `build_live_app` never passed one, and `talaria record` draws no interface — so step (2)'s "with the recorder on" named something the shipped client could not do. U10's closeout added `talaria --record [PATH]`. Use it; the frame log's header carries the credential-stripped endpoint, and every frame passes the U2 redaction boundary before it is written.

**Step (2) — R3 — is done, 2026-08-04.** A Hermes dashboard on loopback, `talaria --record`, a prompt submitted from the composer, the reply streamed to completion. Replaying the same recording rebuilds a transcript byte-identical to the live screen: three rows, three lines, `interface_shows_everything` true. Corpus cited by digest and frame count rather than path (R29): `talaria-live-v1-32f-5f477fa24fa5`, sha256 `5f477fa24fa50b391d73eee6f455190000281980a8db33c17f4130208d997549`, frame-log v1 recorded 2026-08-04T19:37:35.709Z.

The comparison could not have passed before that run, and the reason was a defect it exposed: a replay could not reconstruct the operator's own line at all, because it is written locally at submit time and `ingest` discarded every outbound frame. Fixed — see the DECISIONS entry "A replay reads one outbound frame". The first attempt at this comparison *did* report zero differences, from a scrolled screen capture whose compared rows happened to exclude that very line; use a turn short enough to fit entirely in view.

**What is still open in this item.** Step (1), the three startup paths — bare has been exercised many times and lands in a session, but neither `--resume` nor `--session <id>` has been run against Hermes, so KTD7's precedence chain is unverified live. Step (3), the compatibility check's real output, is unrecorded. F1 and F7 have not been demonstrated.

**The remaining steps are now a written checklist, and that is all that changed on 2026-08-06.** Unit U6 of the model-picker plan turned them into `docs/plans/2026-08-06-u6-row19-operator-checklist.md` — six steps, each naming what to run, what to capture verbatim, and what to hand back (digest and frame count per recording, no operator profile inventory). It is marked `status: ready-for-operator` and none of it has been run: the recording corpus has gained nothing since 2026-08-04, its newest frame log's header reading `2026-08-04T19:43:17.075Z`. The verdict document *has* now been updated — re-graded 2026-08-06 — and row 19 stays **unmet** on exactly this. Do not read the checklist's existence as progress against this item; the item closes when somebody runs it.

### Audit the egress surfaces as a set, rather than the redactor's call sites

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U7 — proposed by the milestone-1 review agent
**Priority.** P0
**Effort.** Medium
**Worth it when.** Before U8 lands, because U8's four blocking-prompt bridges and U10's live acceptance run each add several more surfaces of exactly these kinds.
**Context.** The same defect has now appeared three times in three different places, and each time it was found by someone tripping over it rather than by looking. Milestone-1's P0 was two call sites and disk. U7's `describe_dial_error` was *zero* call sites and the screen — the operator's session token rendered into a composer notice by a wrong-scheme endpoint typo, and re-leaked on every reconnect. The common root is that `redact_url` is a function invoked where somebody remembered, not a boundary that everything crosses.

Enumerating the redactor's call sites is the wrong direction: it can only find places already thought about. Enumerate the places data *leaves* the process and ask which of them crosses the boundary. From the incidents so far, the kinds worth sweeping are:

- exception stringification (`str(exc)` anywhere a dial target, URL, or credential can be in scope — `talaria/transport/source.py:385` and `:541` are the same shape as the fixed leak, safe today only because those exceptions happen not to carry the endpoint)
- `repr()` and `__str__` on transport objects and anything reachable from them
- retained failure state (`LiveSource.last_failure` and anything like it)
- operator-visible text that formats a dial target — notices, status lines, diagnostics
- log lines and the status payload

**Do.** Build the list of surfaces first and write it down, then check each one, then decide which need the boundary applied. Record the negatives too — `credentials.py`'s `tomllib` parse error was checked across four malformed files and is genuinely safe, and that should not need re-checking. The rule to test against is both halves: the credential is absent **and** the diagnostic survives. A redaction that eats the message it was protecting has already happened twice in this module.

**What U8 added, and what it swept.** The four blocking-prompt bridges are the first path on which Talaria sends an operator-typed *credential*, so this item's "before U8 lands" trigger has now fired. U8 closed the surfaces it created rather than the standing list: the respond value is proven absent from the recorded frame log's raw bytes (over a real socket, not by unit test), from the status document, from every transcript entry, from the composer notice, from `LiveSource.last_failure`, and from the rendered screen via `App.export_screenshot`; the terminal-read failure text goes through `scrub_urls` and is asserted on both halves. It also found a case of the "redaction ate the message" failure this item warns about twice — the failure line was clipped at `SYSTEM_LINE_CLIP` because the constant repeated the exception's own first clause. **Still unaudited:** the list as a *set*, including `repr()` on transport objects generally and log lines.

**Already covered by U7, so start after these.** `describe_dial_error` now scrubs through `scrub_urls` plus a literal pass over the credential in use, and `LiveSource` scrubs `last_failure` on the disconnect and close-error paths (`source.py:385`, `:541`), so the three exception-stringification sites known at the time are closed and pinned by tests that assert both halves. `AttachTarget.safe_url` is the choke point for the endpoint and is credential-free twice over — stripped at construction, then routed through `redact_url` so userinfo is withheld too. The outcome object is swept by `test_the_attach_outcome_carries_no_credential_anywhere`, with one documented exclusion: the live `GatewayConnection`, because `websockets` retains `connection.request.path` including the query and no client library can avoid that. **What remains unaudited** is the rest of the list as a *set* — `repr()` on transport objects generally, log lines, the status payload, and every new surface U8's bridges and U10's acceptance run introduce.

### `pageup` and `home` never scroll — they only stop the view following

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.3 unit B3 document review, 2026-08-11
**Priority.** P1
**Effort.** Small
**Worth it when.** With spine A's mis-aimed-input work, or sooner. The operator's stated way of reading back while a turn streams is to scroll up; the key advertised for that does not move the view, which makes reading back during a live turn a mouse-only operation — the same shape as the approval card that could only be answered with the mouse.

**Evidence.** `talaria/ui/app.py:4314-4315` handles `pageup` and `home` by calling `self.transcript.hold_anchor()`, and that method sets `self.follow = False` and nothing else (`talaria/ui/transcript.py:1714-1715`). Its sibling in the same handler is the contrast that proves the gap: `end` reaches `follow_bottom()`, which calls `scroll_end` (`transcript.py:1717-1719`). The transcript pane declares no page-key bindings of its own, and the handler's own comment at `app.py:4311-4313` states why the keys arrive at the application at all — the composer holds focus, not the transcript — so the framework never scrolls the pane. The only test that presses `pageup`, `test_end_and_pageup_toggle_the_anchor` (`tests/ui/test_transcript_bounds.py:159-169`), asserts only that the flag flipped, so the missing scroll is invisible to the suite.

**Why this was not folded into unit B3.** B3 makes silent keypresses distinguishable from effective ones, and by that standard `pageup` qualifies — pressed at the bottom of a paused replay it does nothing observable, permanently, since no new content will arrive to reveal that the anchor is held. It is excluded deliberately: adding a notice reading "scroll position held" would confirm a keypress whose advertised effect never happens, dressing a broken control as a working one. The repair is to make the key scroll, not to announce that it did not.

**Worth checking at the same time.** Whether `home` should scroll to the top of the transcript rather than merely release the anchor, and whether `F5` is alive at all while scrolled up — an open item on the operator's own checklist that touches the same follow state.

### ~~A replay-gate test counts a legitimately-lagging pane as content loss when the runner is loaded~~ — CLOSED 2026-08-12, on the second attempt

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.3 unit B5 implementation, 2026-08-11
**Closed 2026-08-12, reopened the same day, closed again the same day.** The first closure was wrong
and is recorded below rather than erased, because the way it was wrong is the reusable part. The
second closure carries two separate proofs; see *How this was actually closed* at the end.
**Priority.** P1
**Effort.** Small to medium
**Worth it when.** Now. It has failed three times, the third on a documentation-only pull request, and
the branch it was declared fixed on changed nothing about it. It is worse than an ordinary flaky test
because `content_loss_failures == 0` is also the replay gate's own pass criterion
(`talaria/replay/gate.py:1677`, `:1684`, `:1702`, `:1752`) — the instrument the project uses to decide
whether a release is honest can be failed by runner load.

**Evidence.** `tests/replay/test_gate.py:1381`, `test_reachability_coverage_rides_the_poll_not_the_checkpoint_schedule`, first arm: `assert measurement.content_loss_failures == 0`. Failed `python-check-linux (3.13)` on pull request 64 with `assert 1 == 0`. The same test passes on `main` and passes three runs out of three on the pull request's own branch, at 4.6 seconds each. The change under review cannot reach it: the gate constructs `TalariaApp` at `talaria/replay/gate.py:1217`, `:1433` and `:1454` and passes no startup selection in any of the three, so `begin_live_startup` short-circuits (`talaria/ui/app.py:3053`) and neither `open_session` nor `_land_session` ever runs under the gate — a `grep` for either name across `gate.py` returns nothing.

**Mechanism.** The first arm asserts that a *correct* pane records zero content-loss failures, and it separates correct from broken purely by wall-clock: `CATCHUP_GRACE_SECONDS` is monkeypatched to 0.2, chosen — in the test's own comment — as "comfortably above the pane's 50 ms coalescing flush so a correct, legitimately-lagging pane cannot fail the first arm (the run-9 lesson)". Four times the flush interval is comfortable on an unloaded machine. On a shared runner it is not, and a pane that is behind for ordinary scheduling reasons is counted as having lost content. The test already carries a scar from this exact failure; the margin was widened rather than the dependence removed.

**Repair.** Restored `assert measurement.content_loss_failures == 0`. The previous repair at `097101b` replaced it with `assert content_is_complete(state, transcript_view(state))`; that expression does catch aggregate projection loss — `content_is_complete` renders each entry in isolation at `gate.py:1041` and checks aggregate order, so a dropped or reordered aggregate is caught even though each isolated render is correct — but it drops the two pane-involving branches at `gate.py:1375` (`apply_in_flight` stuck marker, which would have silently excused every mid-stream ownership sample) and `gate.py:1382` (`interface_shows_everything`, the only genuine pane-versus-projection check in the settled chain). The test is named `test_reachability_coverage_rides_the_poll_not_the_checkpoint_schedule` and its correctness arm existed to prove the pane kept up; keeping only the domain branch does not replace it. The poll-versus-checkpoint property is still asserted via `content_loss_checkpoints == 1`, `ownership_checkpoints == 0`, `reachability_checkpoints >= 1` (checkpoint schedule disabled via `RSS_SAMPLE_EVERY = 10**9`). The second arm — stale snapshot counted once per consumed fingerprint via monkeypatched `_snapshot_covers` — is unchanged.

**Why that repair did not fix this, and why it looked like it had.** It restored the assertion the
previous attempt had weakened, which was right, and then claimed the restored assertion was no longer
wall-clock-dependent, which was wrong. The claimed reason was that `gate.py:1367-1371` forces a flush
before the settled check, so the settle is deterministic. The settle is deterministic; the assertion
is not, because `content_loss_failures` does not count only settled failures. It also counts the
mid-stream reachability check at `gate.py:1268`, which is gated on `now - prev_progress_at >=
CATCHUP_GRACE_SECONDS` at `:1261` — wall-clock, unchanged, and the original mechanism. The commit
message read `make two timing-dependent tests deterministic`; the diff to `tests/replay/test_gate.py`
was a removed comment and an added comment, with no behavioural change to this test at all. The other
test in that pull request, `tests/ui/test_transcript_bounds.py`, was genuinely fixed.

**Third occurrence, and the measurement that settles which branch fires.** Failed
`python-check-linux (3.13)` on pull request 70 with `assert 1 == 0` at `content_loss_failures=1`,
`reachability_checkpoints=9`, on a commit whose entire diff is two files under `docs/`. Instrumenting
all five `failures += 1` sites in `gate.py` and sweeping this arm's grace on an unloaded machine:
every failure comes from `midstream:reachability` (`:1268`) and none from any settled branch, at 0.02 s
46 failures, at 0.05 s and above none. So the 0.2 s in the test is roughly a 4x margin over the local
edge, and a loaded runner still crossed it — one failure in nine checks.

**The repair is to stop deciding correctness by elapsed time.** Either drive the sampler's clock deterministically so the grace window is measured in controlled ticks rather than wall-clock seconds, or make the first arm assert against an observed pane state rather than against a deadline. Widening the grace again buys another few months and re-teaches the same lesson.

**A concrete candidate, not yet decided.** Age the progress fingerprint in *applied frames* rather
than in seconds: if the pane has had N further applies since the fingerprint was taken and still does
not cover it, the pane is genuinely behind, and that is a property of the stream rather than of the
runner. This changes what the release gate counts as a failure, so it wants a decision rather than a
patch.

**That candidate was wrong, and the reason generalizes.** Applied frames are the wrong unit because
the pane's catch-up is governed by a *time-based* coalescing timer, so at replay speed many frames
elapse inside one flush interval and a frame-indexed grace expires before the pane has had a single
chance to render. The stress corpus replays roughly 460 frames per second against a 50-millisecond
flush, so about 23 frames pass between flushes; any frame-based grace below that fails a correct pane
by a different route. The constant's own comment in `gate.py` had already recorded this objection —
found independently, then discovered to agree.

**How this was actually closed.** The grace is now counted in `app.render_ticks`, the coalescing
flushes that *actually re-rendered* the interface, with the wall clock retained only as a ceiling for
a pane that has stopped rendering altogether. `_render_tick` returns early when nothing is dirty and
otherwise projects current state, and ingestion sets the dirty flag, so one completed re-render after
a fingerprint is taken already guarantees the pane's snapshot covers it. The threshold is twenty, a
wide margin over a structural guarantee rather than a bet on a clock. Recorded as a decision in
`DECISIONS.md`, dated 2026-08-12, because it changes what four gate pass criteria count as a failure.

**The two proofs, kept separate on purpose.** This entry was closed once already on a repair that
proved neither, so both are stated with their numbers.

- *Teeth.* With `TranscriptPane.apply` mutated to stop recording what it applied — a genuinely lagging
  pane — the repaired check reports eight failures and the assertion goes red. The guard is live.
- *Stability.* Both gates run at the same load in the same session, 96 processes on 24 cores. The
  repaired gate: 30 runs, zero failures. The pre-repair gate: 35 runs, **three failures**, every one
  of them `AssertionError: assert 1 == 0` on `content_loss_failures` at `tests/replay/test_gate.py`,
  with `reachability_checkpoints` at 30 and 32 — the same assertion, on the same counter, as all three
  CI occurrences. This is the first time the failure has been reproduced off a CI runner.

**A measurement that lied first, and the shape it lied in.** The first before/after run reported both
arms clean. Its pre-repair arm was installed with `git stash push`, the shell's command proxy rewrote
that into a form git rejected, the script did not check the exit status, and fifteen more runs of the
*repaired* code were printed under the label `OLD`. Its `No stash entries found` line was reporting the
absence of the thing the run depended on, and read as reassurance. The rerun installs the old arm with
`git show HEAD:<path>` and refuses to run the arm at all unless `git diff --name-only` comes back
empty. Same family as the rest of this file: a failed step whose failure is shaped like success.

### A partial reply was not committed when the credential failed mid-stream — seen once, not reproduced

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.3 orchestration, 2026-08-12
**Priority.** P1 to *diagnose*, because the guarantee it touches is data preservation rather than
tidiness. Not yet P1 to fix, because it is not yet established that there is anything to fix.
**Effort.** Unknown — the first task is reproduction, not repair.
**Worth it when.** On the second occurrence, immediately, and this entry exists so the second
occurrence is recognised rather than re-diagnosed from nothing. Also worth a bounded attempt before
the release ships, because the failing assertion is R6: a credential that stops working mid-stream
must not throw away the text the operator already received.

**Evidence.** `tests/transport/test_source.py::test_auth_failed_mid_stream_commits_the_partial_reply`
failed `python-check (3.13)` — the macOS job, runner path `<home>/runner/...` — on pull request 71 at
commit `513da81`, with `AssertionError: the typed auth_failed cause did not reach the domain commit`
and `assert [] == ['partial reply']`. The transcript held no assistant entry at all where it should
have held the partial reply. That branch changes two files under `docs/engineering-journal/` and one
comment in `tests/replay/test_gate.py`, so it cannot reach this code. The test passes on `main`
locally, and 25 runs of the test plus 8 runs of its whole file, all under deliberate CPU load, did not
reproduce it.

**Mechanism — not known, and one plausible theory already ruled out.** The obvious shape is the one
the other two flakes in this file have: the test waits on a proxy signal rather than on the thing it
asserts. It settles on `app.state.connection == "auth_failed"` and then asserts the transcript
commit, and the commit is gated on the typed *cause*, not on the status — `set_connection` in
`talaria/domain/state.py` runs `_commit_partial_streams` only inside `if cause is not None`. So a
cause-less call that set the status first would satisfy the predicate before the commit existed.

That theory does not survive checking. The transport reaches `auth_failed` only through calls that
carry the cause (`talaria/transport/source.py:544`, `:852`), and the comment at `:626-628` states it
outright: the domain already committed on whichever typed cause put the source in `auth_failed` to
begin with. Whatever this is, it is not that. Do not re-run that reasoning; start somewhere else.

**Where to start.** Reproduce first — this needs a real failing instance before anything is changed.
A GitHub-hosted macOS runner is more contended than a developer machine, so the next attempt should
raise concurrency rather than raw load. If it reproduces, the question to answer first is whether
`streaming_text` was still populated at the moment the causal `set_connection` ran, which separates a
test race from a genuine loss of the operator's text. Resist repairing the test until that is known:
the assertion is currently the only thing standing between a real R6 regression and silence.

### ~~A replay-pause test asserts how fast the runner is, and fails on Linux when it is fast enough~~ — CLOSED 2026-08-12

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.3 orchestration, 2026-08-11
**Closed.** 2026-08-12 — fixed on branch `fix/timing-dependent-tests` alongside the sibling 200 ms-grace flake; see below.
**Priority.** P1

**Evidence.** `tests/ui/test_transcript_bounds.py:313`, `test_the_projection_and_the_domain_transcript_agree_at_every_pause_point`. Failed `python-check-linux (3.12)` on pull request 61 with `assert 2 >= 3`, on a branch whose entire diff is three files under `docs/`. `python-check-linux (3.13)` passed on the identical commit, so the failure is not deterministic.

**Second occurrence — the trigger that fired the Worth-it-when.** Failed `python-check-linux (3.12)` on pull request 65 at commit `750a34c` with the same `assert 2 >= 3`, while `python-check-linux (3.13)` passed on the identical commit. The branch's only change was twelve added lines in `tests/ui/test_agent_rows.py` (the B3 collapsed-flip pin). The first occurrence was pull request 61; this second failure is the one that queued this repair.

**Mechanism.** The test resumes and pauses a replay up to twelve times, breaking early once `app.replay_complete` is set, then asserts `checked >= 3`. That final assertion is not a property of the code under test — it is a claim that the replay takes at least three resume-pause cycles to drain, which depends on how the runner schedules `pilot.pause()` against the replay source. The guarantee the test exists to prove, `content_is_complete` at every pause point, held on both samples it managed to take. Only the did-I-sample-enough guard failed.

**Repair.** The test now controls its sample count: it ingests the stress corpus in deterministic batches of `len(records) // 6` via `app.ingest(record)` and `await app.render_snapshot()`, asserting `content_is_complete` after each. `checked` is `ceil(len(records)/batch_size)` — for the 321-frame stress fixture that is a 53-frame batch and **seven** checks, not six, because integer division floors and the remainder takes a short final batch — impossible to fail due to runner speed. Rejected: feeding more frames (probabilistic mitigation, still flaky, costs wall-clock) and adding a stepping API to `ReplayControls` (`talaria/replay/controls.py:87`) — adds production surface purely for a test when the existing `ingest` path already provides a deterministic drive with no new API. The sibling ingest-driven tests directly above in the same file (`app.ingest(record)` loop asserting `seen == len(frames)`) are the model; this test's unique value — invariant holds at every mid-stream sample — survives because each batch is a genuine mid-stream domain state.

**The fix is not simply lowering the threshold.** Three samples is a real requirement — checking a repeated invariant once is the thing this test was written to stop. The sound repair makes the sample count a property the test controls rather than one it observes: feed enough frames that the replay cannot drain in two cycles, or drive the source deterministically so each resume yields a bounded number of frames. Lowering `3` to `2` keeps the flake and weakens the check at the same time.

### ~~Make the macOS checks required status checks on `main`~~ — CLOSED 2026-08-03

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 scaffold code review, 2026-08-02
**Priority.** P1
**Effort.** Small
**Worth it when.** Before the next unattended run merges anything — this is the only remaining gap between a red check and `main`.
**Context.** `.github/workflows/validate.yml` runs the `python-check` job on macOS arm64 with no `continue-on-error`, so a failure fails the workflow run. That is not the same as blocking a merge, and nothing in a workflow file can be. Verified 2026-08-02: `gh api repos/infiquetra/talaria/branches/main/protection` returns HTTP 404 "Branch not protected" and `gh api repos/infiquetra/talaria/rulesets` returns `[]` — `main` has neither branch protection nor a ruleset, so a pull request with a red check can still be merged.

An earlier version of the workflow carried a `required: true` matrix key, which reads as though it configured this; it only negated `continue-on-error`. That key has been removed, and job names are now free of incidental matrix values so the check names (`python-check (3.12)`, `python-check (3.13)`) stay stable if protection is configured against them.

**Left to the operator deliberately.** Repository governance is not something an unattended run should change on the operator's behalf, and requiring a check name that does not match exactly would deadlock every merge — including the ones the run was authorized to make. Until it is configured, the gate is enforced behaviorally: this run does not merge without observing the required legs green.

**Closed 2026-08-03 on explicit operator instruction**, immediately after PR #11 merged. Classic branch protection on `main` requires exactly `python-check (3.12)` and `python-check (3.13)`, with `enforce_admins: true`, force pushes and deletions denied.

Three choices inside "set the protection" that the instruction did not spell out, recorded so they can be reversed knowingly:

- **`enforce_admins: true`.** The gap this item exists to close is an unattended run merging a red check, and such a run holds the operator's own admin rights. With admins exempt the protection would not constrain the only actor it was queued for. The cost is that the operator has no bypass either; lifting it is one API call.
- **Only the two macOS legs are required.** `python-check-linux` is informational by ADR-0005, and `check` covers the TypeScript bootstrap under `src/`, which is superseded and slated for removal — requiring a check that later stops being reported blocks every merge permanently, which is the deadlock this entry already warned about.
- **`strict: false`.** A branch does not have to be up to date with `main` before merging. This closes the stated gap (red check cannot merge) without forcing a rebase on every merge. It leaves the semantic-merge-conflict hole open, which is a separate concern from this item.

**Verified, not assumed.** `git push origin main` with an empty commit was rejected: `remote: - 2 of 2 required status checks are expected` / `! [remote rejected] main -> main (protected branch hook declined)`. Reading the configuration back would not have proved the hook fires.

### ~~`test_mounted_widgets_stay_under_the_cap` fails intermittently under load~~ — CLOSED 2026-08-03

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U7 — found while running the project check, and fixed rather than queued
**Priority.** P1
**Context.** `tests/ui/test_transcript_bounds.py::test_mounted_widgets_stay_under_the_cap_while_content_stays_reachable` failed intermittently on `pane.rendered_lines == view.lines[pane.condensed_count:]` — **one line of skew**, `'line 38.3' != 'line 38.4'` at index 30. The file already documented the symptom: the `_drain` helper's docstring says the accounting assertions "fail roughly one run in three, and only under whole-suite load", and `_drain` forces a flush specifically to suppress it. Measured with U7 present: 2 failures in 12 paired runs, and 2 failures in 9 whole-suite runs.

**It was not a test bug.** `TalariaApp.render_snapshot` has two kinds of caller — the coalescing timer, which Textual runs on the message pump and never re-enters, and forced flushes (`drain`, and the gate's checkpoints) which run on the *calling* task. Those two were never serialized against each other, and `TranscriptPane.apply` is a read-modify-write over its own window bookkeeping spanning several awaits. Two passes over different projections interleave and leave the pane holding a window the projection does not have. The U5 gate calls `drain` at every checkpoint, so this was live in the gate too.

**Closed by.** An `asyncio.Lock` around `render_snapshot`, uncontended in the ordinary path because Textual's timer never re-enters its own callback. Pinned by `tests/ui/test_transcript_bounds.py::test_two_renders_can_never_reconcile_the_pane_at_the_same_time`, which measures overlap depth: 2 against the unfixed code, 1 with the lock. Rate after the fix: 12 of 12 paired runs clean.

**Author.** v0.1 scaffold code review, 2026-08-02 (rated P2 advisory by the review; carried at P1 here because the trigger is the next milestone)
**Priority.** P1
**Effort.** Small
**Worth it when.** Before U6's status runner executes `status.command` — that is what turns this from a precedence question into an execution path.
**Context.** KTD15 ranks a repo-local `./.talaria/config.toml` above the operator's global `~/.talaria/config.toml`. Nothing in the scaffold executes anything, so there is no vulnerability today. But KTD5 specifies `status.command` is executed on an interval, and the precedence chain is being locked in now: an operator who clones an untrusted repository, `cd`s into it, and runs `talaria` would execute a command supplied by that repository's contents.

The review named two viable resolutions: require a repo-local config file to be explicitly trusted before it is honored, or exclude command-valued keys from the repo-local level while leaving the rest of KTD15's order intact. Either is a change to a key technical decision the plan settled, which is why it is recorded for decision rather than made unilaterally mid-run.
**Refs.** [v0.1 plan KTD15 and KTD5](../plans/2026-08-02-talaria-v0-1-prototype-plan.md)

### A card whose control is on screen and working is titled "answer below — scroll"

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), verification of the fifth adversarial round
**Priority.** P1
**Effort.** Small — the mechanism is identified precisely.
**Worth it when.** Before the reachability marker is presented to anyone as a reliable cue. It is currently right in the dangerous direction and wrong in the safe one.

**Context.** The `answer below — scroll` border title is applied, after an ordinary terminal resize with no operator scroll, to a card whose buttons are drawn on screen and answer a click. Reproduced against the real app: an approval plus a `secret.request` plus a `sudo.request` queued, mounted at 120x40, then `pilot.resize_terminal(60, 20)`. From one `export_screenshot()` the card's title reads `answer below — scroll` while `"once"` is present on the same screen, and `pilot.click("#choice-0")` sends `("approval.respond", {"session_id": "s1", "choice": "once"})`. No card on that screen says `waiting for you`, so the operator's only cue is the false one — and the action it names, scrolling down, moves the working buttons off screen.

It is stale rather than transient: twelve consecutive settle cycles leave the title unchanged, and one direct call to `mark_unreachable_controls()` against the final geometry flips it back.

**Mechanism.** `reveal_actions` (`talaria/ui/prompts.py`) scrolls with `scroll_to_widget(...)` and then schedules the marking with a **single** `call_after_refresh(self.mark_unreachable_controls)`. One deferral is not enough — the marking reads the region's geometry before the scroll has committed, records the pre-scroll answer, and nothing recomputes afterwards. The comment above that line says the deferral exists precisely so the check runs against the post-scroll arrangement; measured, it does not.

**Severity, stated fairly.** This is the *inverse* of the defect the fix was written for, and the inverse is the safer direction: the control is present and clickable, the operator is merely told something untrue about it. A sweep for the original direction — 26 terminal heights at width 120, four approvals plus a clarify mounting into a full region, every scroll position at 80x30, and five other arrangements — found **zero** cards left looking live with an unreachable control. The multi-card fix achieved its safety goal; this is the bill for it.

**Not the same as the hand-scrolled item below.** That one's premise is that resize and re-wrap recompute correctly and only hand-scrolling escapes them. There is no operator scroll in this reproduction: the resize path itself yields the stale label.

### ~~`test_a_card_mounting_into_a_full_region_is_still_recomputed` fails intermittently across full runs~~ — CLOSED 2026-08-03

Superseded by ADR-0010, accepted 2026-10-23.

**Closed by.** Reading the chain rather than re-running until it broke. The marking is **two chained `call_after_refresh` calls** deep — `CommandPanel.Rewrapped` → `reveal_actions` (`talaria/ui/prompts.py:802`) → `mark_unreachable_controls` (`:852`) — while the test's `settle()` helper pumps exactly **two** refresh cycles. That is a margin with no slack, and a machine slow enough to lose one cycle samples the border title before the second deferral lands. The hypothesis recorded below was the right one; this is its confirmation, plus the specific arithmetic that makes it true.

The test now waits for the marking with a bounded budget instead of sampling at a fixed refresh depth. **That is not the "obvious change" this item declined to make.** Polling *the same assertion* with a deadline still fails when the marking never lands — which is exactly what the defect this test exists for produces — and that was verified rather than assumed: deleting `call_after_refresh(self.reveal_actions)` from the `Rewrapped` handler still fails the test with the wait in place. What the wait removes is only the assertion that the marking arrives within a particular number of refresh cycles, which was never the behaviour under test.

**Not reproducible locally, and that stayed true to the end** — 20 runs of the test alone and 6 full-suite runs under six busy loops, all green, all reporting zero extra cycles needed. Both observed failures were on GitHub runners. So the fix rests on the mechanism being legible in the code and on the mutation still killing the test, not on a red run turning green.

**The two P1 items below are untouched by this.** They are about cards that are *never* recomputed, which is a product defect; this was about when a test looked.

### The original entry


**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification
**Priority.** P1 — not because the product symptom is severe, but because a suite that fails intermittently cannot be used as a gate, and this unit's definition of done is a green `uv run pytest`.
**Effort.** Small to make the test deterministic; medium to answer the question underneath it.
**Worth it when.** Before anyone treats a single green `pytest` run as evidence, and before the next unit inherits the habit of re-running until it passes.

**Reproduction.** `uv run pytest -q` from the repository root, repeated. Measured on the U10 closeout tree, macOS 26.5.2 arm64, Python 3.12.11: **thirteen consecutive full runs, twelve green and one with `tests/ui/test_prompts.py::test_a_card_mounting_into_a_full_region_is_still_recomputed` failed** — eight runs during closeout (one red) and five more afterwards during commit verification (all green), so the observed post-closeout rate is roughly one in thirteen and a handful of green runs says very little. The adversarial review measured two failures in five on the pre-closeout tree, with the assertion `assert 'waiting for you' == 'answer below — scroll'` — the border-title assertion at the end of that test, not the geometry assertion before it. It is **not** reproducible in isolation: 20 consecutive runs of that test alone, with four busy loops saturating the machine, all passed. Something about the full-suite ordering is required.

**What is and is not known.** The failing assertion says the card's control is off screen (that assertion passes) and the card is still titled "waiting for you". The marking is reached through two chained deferrals — `CommandPanel.Rewrapped` → `call_after_refresh(reveal_actions)` → `call_after_refresh(mark_unreachable_controls)` — while the test's `settle()` helper awaits two `pilot.pause()` cycles. **Hypothesis, not a measurement:** the test observes the arrangement one refresh before the marking lands. If that is right this is a test-synchronization defect and the product is correct. If it is wrong, it is a third face of the two items below and the product intermittently never marks at all.

**Deliberately not "fixed" at closeout.** The obvious change — poll for the title with a deadline instead of asserting it once — makes the red run green without settling which of those two it is. A red test whose cause is unknown is worth more than a green one that was adjusted until it passed. Resolve the hypothesis first: instrument `mark_unreachable_controls` to record when it runs, run the full suite until it fails, and read whether it ran at all.

### A control-only card mounting into a full prompt region is never recomputed

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth adversarial round — found while fixing the multi-card reveal, queued rather than fixed. Re-priced from P2 to P1 by the round's verification, which disproved the mitigation this item originally claimed.
**Priority.** P1
**Effort.** Small
**Worth it when.** A session queues a clarify, a secret or a sudo behind enough other prompts to fill the region — or before the "answer below — scroll" marker is relied on as a guarantee rather than as a best effort.

**Context.** `PromptRegion` recomputes which cards can reach their control on two triggers: its own `Resize`, and `CommandPanel.Rewrapped`. Instrumented over a run, a card mounting into a region that has already reached `max-height: 70%` fires **only** `Rewrapped` — which is what pins that channel — but `Rewrapped` comes from the command body, and only approvals have one. A clarify, secret or sudo mounting into a full region therefore fires **neither** trigger: measured, `on_resize` and `on_command_panel_rewrapped` both stayed silent, and the new card kept the default `waiting for you` title with its input below the fold.

**This item first said the case was "partly masked" because `PromptRegion.apply` calls `card.focus_answer()` and Textual scrolls a focused widget into view. That mitigation was measured and does not happen — raise the priority accordingly.** Four approvals at 120x40, then a `sudo.request`: `app.focused` is the sudo card's `Input` at region `(2, 49, 115, 1)`, the region's `scrollable_content_region` is `(0, 10, 119, 25)`, and `contains_region` is **False**. Pressing six keys leaves the input's `value` six characters long while the same screenshot contains neither the words `sudo password` nor a single password-mask glyph anywhere.

So the operator types a password into a focused control that draws nothing, with no visual confirmation of any kind. Nothing leaks — R9 holds, the value never reaches the transcript, the screen or a log — but "type your password blind" is a materially worse failure than the stale-title one this item was originally filed under, and it is the reason this is P1 rather than P2.

**Suggested framing.** Schedule the recomputation from `apply` whenever it mounted or removed a card. Note that doing so makes the `Rewrapped` channel redundant for the mount case — check, by deleting it and running `test_a_card_mounting_into_a_full_region_is_still_recomputed`, whether it still has a case of its own before keeping both.

### Validate `environment.allowlist` before constructing the status runner

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** Talaria v0.5.0 code review finding F-6, measured at reviewed revision `122bd918`,
2026-08-31.
**Priority.** P2 — the malformed cases either stop launch or silently produce an ineffective
default-deny allowlist; they do not widen the status child's environment.
**Effort.** Small.

**What.** The configuration normalization pass at `talaria/config.py:267-317` covers only the
`theme`, `ui`, and `status` tables. Values under `environment`, `composer`, and `profiles` therefore
reach their launch consumers unvalidated. At the reviewed revision, `talaria/cli.py:291-295` reads
`environment.allowlist` and iterates it while constructing the status runner. The measured results
with a valid `status.command` are:

- `environment.allowlist = 42` raises `TypeError: 'int' object is not iterable` at launch;
- `environment.allowlist = true` raises `TypeError: 'bool' object is not iterable` at launch; and
- `environment.allowlist = "FOO"` does not raise or produce a notice. It is iterated character by
  character and the runner receives `('F', 'O', 'O')`.

The string result is garbage rather than an expansion: those single-character names match no
ordinary environment variable, so the status command receives an effectively empty allowlist. In
this release, [configuration.md](../configuration.md) was narrowed to describe these outcomes rather
than promising that every optional value receives a visible normalized fallback.

**Why it is not being fixed here.** `environment.allowlist` predates v0.5.0 and no approved child in
issues #104 through #111 owns its validation. Changing the launch consumer during the documentation
repair would expand the release scope. The code and its default-deny direction are unchanged.

**Revisit when.** Whichever comes first: the next release that changes configuration reads in
`talaria/cli.py`, or a second unvalidated table causes an operator-visible launch failure. That work
must cover the integer, Boolean, and non-raising string cases together.

### Extract slash-command dispatch from `TalariaApp` before the next parallel UI release

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** Talaria v0.5.0 code review finding F-24, measured at reviewed revision `122bd918`,
2026-08-31.
**Priority.** P2 — the current class is a coordination bottleneck, not a newly observed behavior or
safety defect.
**Effort.** Medium.

**What.** At the reviewed revision, `TalariaApp` begins at `talaria/ui/app.py:1117` and the file ends
at line 6651: roughly 5,534 lines and 181 methods in one class. All six feature children edited this
shared file, so the run could not parallelize those edits structurally.

**What this release changed.** Against the 6,350-line v0.4.0 base, the file grew by 367 lines and
lost 66, or about 4.7 per cent net. That did not materially worsen the underlying concentration: the
substance of the six features lives in new `inspector.py`, `diff_viewer.py`, `status_bar.py`,
`themes/`, and `domain/changes.py` modules, and those seams held.

**Mitigation, not repair.** The shared-surface lease serialized each child's `app.py` edit and was
the mitigation chosen for v0.5.0. The class size itself remains unaddressed; the lease works only
while a coordinator enforces it. The candidate extraction is the slash-command dispatch table,
which should move into its own module because issues #106 through #109 each added a verb and the
last two releases both grew that axis.

**Revisit when.** Before the next release that plans three or more parallel lanes against
`talaria/ui/app.py`. Make the extraction a separately reviewed refactor before feature lanes need
the shared surface again.

### The shipped block-markdown gate misses its steady-state table-apply ceiling

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** Talaria v0.5.0 candidate gate comparison, 2026-08-31.
**Priority.** P2 — the exceedance is real and predates v0.5.0, but run-to-run variance makes this
metric unsuitable as a release gate or a cross-release comparison.
**Effort.** Small to reproduce and profile; repair size depends on where that profile places the
remaining cost.

**What.** At the gate's designed corpus size, `uv run talaria gate --deltas 50000`, the
`growing-one-column-table` steady-state p99 `TranscriptPane.apply` latency exceeds its 50 ms ceiling,
so `talaria gate` returns `fail`. The exceedance is real: every sample from either tree is above the
ceiling. Every other check in the 32-check gate passes.

| Tree | Measurement | Measured by |
| --- | ---: | --- |
| v0.4.0 baseline, `origin/main` at `5efa19c` | 61.988 ms | Coordinator |
| v0.5.0 candidate | 54.45 ms | Coordinator |
| Same v0.5.0 candidate | 60.229 ms | `talaria-t1` |
| Same v0.5.0 candidate | 68.861 ms | `talaria-t1` |

**Since when.** The exceedance predates v0.5.0. Line 35 of the
[block-markdown gate results](../analysis/2026-08-09-block-markdown-gate-results.md) records the same
metric at 44.0 ms against the same 50 ms ceiling, so it passed on
2026-08-09. The exceedance appeared between that run and v0.4.0, then shipped in v0.4.0 unnoticed
because v0.4 acceptance did not run the gate.

**No comparison between v0.4.0 and v0.5.0 is supportable.** The unchanged v0.5.0 candidate spans
54.45–68.861 ms: a 14.411 ms, roughly 26 per cent run-to-run spread. The lone v0.4.0 sample of
61.988 ms lies inside that range. Same-tree variance therefore exceeds the apparent difference
between the trees, so the evidence supports neither an improvement nor a regression. This is
distinct from the block-phase hitch below: this entry records the steady-state p99.

**This metric cannot be used as a gate in its current form.** A threshold or non-regression check
will flake when the metric's spread approaches its margin over the ceiling. It already blocked a
20-item acceptance run. The acceptance harness now records the result instead of gating on it.

**Why it is not being fixed here.** No approved v0.5.0 child covers `TranscriptPane.apply` latency.
Repairing it in the documentation unit would expand scope into the block-markdown implementation.
The instrument stays honest instead: the 50 ms threshold is not being lowered to make the observed
number pass.

**Revisit when.** Whichever comes first: the next approved release that touches
`TranscriptPane.apply` or the block-markdown path, or an upgrade from Textual 8.2.8. Each condition
changes the measured path and therefore requires rerunning the 50,000-delta measurement before the
work can be called complete. The investigation must collect enough repeated samples from each
unchanged tree to separate signal from run-to-run variance before comparing trees.

### Textual's own command palette is reachable on `ctrl+p` and nothing in Talaria put it there

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** the picker redesign, 2026-08-07 — found by a dialog test, not by looking for it
**Priority.** P2
**Effort.** Small

**What is true.** `App.ENABLE_COMMAND_PALETTE` defaults to `True` and `TalariaApp` never sets it, so
`ctrl+p` opens Textual's built-in palette over whatever is on screen. This is **not** new: it has
been reachable since the first Textual commit and predates the picker work entirely. It surfaced now
because binding `ctrl+p` to "move up" in the picker dialog silently did nothing —
`tests/ui/test_dialog.py::test_ctrl_p_is_not_a_movement_key_because_textual_owns_it` pins the
collision so nobody re-tries it.

**Why it is worth fixing rather than tolerating.** Talaria has its own command listing (R23/AE9, F3
and `/commands`), built to show the *gateway's* catalogue with availability markers. Textual's
palette shows Textual's commands — change theme, save screenshot, toggle dark mode — which are
framework affordances an operator of a Hermes client has no reason to see, and which are not part of
any requirement. Two palettes on two keybindings, one of which nobody chose, is the kind of thing an
operator finds by accident and then has to be told to ignore.

**The fix, and the reason it is not already done here.** `ENABLE_COMMAND_PALETTE = False` on
`TalariaApp`, which also frees `ctrl+p` for emacs-style movement in the dialog. Left out of the
picker change deliberately: it changes a global app affordance rather than the picker, and it wants
its own before/after check that nothing in the test suite was relying on that palette.

**Worth it when.** Anyone touches app-level key bindings, or the dialog wants `ctrl+p`/`ctrl+n`.

### R28's equivalence proof leaves the repository with the TypeScript tree

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** Conformance audit of R1–R40, batch 2, 2026-08-05 — recorded as DRIFT-02 in [the audit's finding register](../analysis/2026-08-05-conformance-audit-drift-findings.md). Found by the independent static pass. Filing this entry *is* that finding's resolution: the defect was a scheduled consequence with no record attached.
**Priority.** P2
**Effort.** Small if the choice is made deliberately; the cost is entirely in making it under time pressure instead
**Worth it when.** The moment anyone proposes removing `src/`. This entry exists to be found then.

**Context.** R28 requires that the TypeScript and Python recorders produce contract-equivalent frame logs. The test proving it runs the **real** TypeScript recorder as a subprocess: `tests/recorder/ts_bridge/run_ts_recorder.mjs` imports `FrameRecorder` directly from `src/record/recorder.js`. That is a direct file import, so deleting `src/` breaks the proof immediately rather than degrading it.

**The existing records anticipate the wrong casualty.** `CLAUDE.md`, this file, and `DECISIONS.md` all reason about `src/` removal in terms of the Node `check` job that runs `npm run check` — correctly predicting that Prettier and that job leave with the tree. R28's harness does not live there. It is a pytest test in the `python-check` job that spawns `tsx`, so it leaves too, and nothing said so.

**Severity is low today and moderate at removal time.** The failure is loud — the bridge import breaks and the test errors — so this cannot leak a credential or pass a false proof. The risk is that the decision gets made by deleting a red test under deadline, which retires R28's evidence without a decision record.

**The choice to make, when the time comes.** Either vendor a frozen copy of the TypeScript reference recorder purely as a test fixture, keeping the equivalence executable; or accept that R28 becomes historical, and record in `DECISIONS.md` that the equivalence relation was proven at a named commit and is no longer re-verified. Either is defensible. Making the choice implicitly, by deleting a failing test, is not.

### `compare_shape` compares the top level only, so a wholly restructured payload reads as "present"

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification
**Priority.** P2
**Effort.** Medium — the comparison is easy; deciding how deep to go and what an *acceptable* nested change looks like is the work.
**Worth it when.** A real gateway has been attached (R2) and the check has been run against at least one Hermes upgrade, so the false-positive cost of going deeper is knowable rather than guessed.

**Context.** The startup compatibility check grades a method `present` when the response's own key set and each value's *kind* match U3's pin. Nothing below that is looked at. Measured: a gateway answering `commands.catalog` with `{"pairs": [{"name": "/status", "desc": "renamed field layout"}]}`, `agents.list` with `{"processes": ["not-an-object-at-all"]}` and `spawn_tree.list` with `{"entries": [{"totally": "different", "from": "the pin"}]}` produced `ready: True`, `0 blocking`, and `commands.catalog: present, top-level response shape matches 7f4d15515`.

This is U3's deliberate v0.1 scope and `talaria/domain/compat.py:343` says so. It is queued rather than left implicit because the word an operator reads is `present`, which sounds like a broader statement than the one being made — every entry in `commands.catalog` could have been restructured and the check would say the catalogue was fine, while the parser that consumes it fell over. The wording now says "top-level response shape" in the code, the report line and the verdict document; the *coverage* is unchanged.

**Suggested framing.** One level deeper for the three methods whose payload Talaria actually parses element by element (`commands.catalog`, `agents.list`, `spawn_tree.list`): compare the kind of the first element of each recorded list. Do not recurse generally — the maintenance cost is what U3 rejected, and that judgement still holds.

### ~~R1's Linux half has never executed — the `/proc` branch is unmeasured~~ — CLOSED 2026-08-03

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification
**Priority.** P2
**Effort.** Small, and it needs a Linux machine or a Linux CI runner.
**Worth it when.** The CI matrix runs the process-surface tests on Linux, or anybody proposes to run Talaria on Linux as a daily driver.

**Closed by.** Pushing the U10 branch, which is the first time this repository's CI had anything to run. On the pull request that carries the daily-driver verdict (GitHub Actions run `30865814553`), `python-check-linux` executed **all five** process-surface tests on `ubuntu-latest` under Python 3.12 and 3.13, and all five passed — so the `/proc/<pid>/cmdline` and `/proc/<pid>/environ` branches have now run against a real process on the platform whose kernel behaviour the R1 argument rests on. Read as this item asked: the job's own output was inspected line by line rather than trusted from a green tick, which matters because the job is `continue-on-error: true`. Its progress line was `tests/transport/test_process_surface.py .....`, five dots and no skip. The same run also executed all fourteen pseudo-terminal teardown tests on Linux with no skips; the seven Linux skips are all the TypeScript equivalence bridge, which needs `node_modules`.

**What this does not close.** Nobody has driven the interface on Linux, and no real terminal emulator has been used on either platform. R1's environment clause remains **unmet** on Linux exactly as on macOS — the measurement confirmed the mechanism rather than removing it. See the item above.

**Context.** `tests/transport/test_process_surface.py::read_surface` has two branches: `/proc/<pid>/cmdline` and `/proc/<pid>/environ` on Linux, `ps -ww` / `ps -Eww` on macOS. Only the macOS branch has ever run. The Linux branch is marked `# pragma: no cover - exercised on Linux only` and is exactly that — never exercised. Every R1 measurement in this build is a macOS measurement.

That matters more than a coverage gap usually would, because the *argument* for R1's unmet half is a Linux argument: the kernel snapshots the environment block at `exec` and serves it from `/proc/<pid>/environ` for the life of the process, which is why scrubbing cannot work. The claim is right, and it is reasoned from documentation rather than measured here.

**Suggested framing.** The existing `python-check-linux` job runs the suite on Ubuntu with `continue-on-error: true`. Read its output for these five tests specifically before trusting anything in the R1 section on Linux; a `continue-on-error` job that is never read is not evidence.

### Command entry is a listing, not completion — three catalogue fields go unread

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U9 (slash commands and paste collapse)
**Priority.** P2
**Effort.** Medium
**Worth it when.** Talaria is being used as a daily driver against a gateway whose catalogue runs to ninety-odd commands, at which point reading the list stops being a substitute for finding one.
**Context.** U9's plan entry asks for a "minimal entry affordance", and `talaria/ui/palette.py` is exactly that: a foldable region on F3 listing every command with its availability marker. It is a listing. Typing still means typing the whole name, and three fields the gateway already sends are decoded and then unused:

- **`canon`** *is* used, for alias resolution — this one is wired.
- **`sub`** maps each command to its tab-completable subcommands (`tui_gateway/methods_tools.py:352`). Nothing reads it, so `/goal ` offers nothing after the space.
- **`skills`** carries a per-skill `{usage, origin}` pair, which the gateway assembles specifically so a client can rank the listing — its own comment says "every consumer that renders the catalog also wants to rank it" (`:337-341`). The listing is in catalogue order instead.

The gateway also publishes `complete.command`, `complete.path` and `complete.at` (`tui_gateway/methods_complete.py`), none of which Talaria calls.

**Deliberately deferred, not overlooked.** A completion overlay is a second focus owner in front of the composer, and the composer is the widget the interface is built around — U9's own decision to make the sub-agent interrupt a row action rather than a key binding turned on the same concern. Getting that wrong costs more than the typing it saves.

**Do.** Filter the listing as the composer's text changes, rank skills by `usage`, and read `sub` for a second-word completion, before reaching for an overlay or for the `complete.*` methods.

### The `feed()` fixture's clock is nine days behind the age-out's

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth adversarial round
**Priority.** P2
**Effort.** Small
**Worth it when.** Before any prompt test is given a real `coalesce_interval`, or the next time a prompt test flakes on an empty screen.

**Context.** `tests/ui/test_prompts.py`'s `feed()` stamps frames at `1_785_000_000 + seq`, roughly nine days behind wall clock, while the live age-out reads `time.time()`. Every approval fed that way is already stale by nine days. Nothing fails today only because `live_app` parks the coalesce timer at 3600 s, so the tick that would withdraw them never runs — roughly thirty prompt tests are one `coalesce_interval=` argument away from silently asserting against an empty screen. The two round-5 age-out tests avoid it by ingesting a `FrameRecord` stamped from the real clock.

**Product behaviour is unaffected, and this was checked rather than assumed.** `LiveSource` stamps frames from its own clock, defaulting to `time.time` (`talaria/transport/source.py:37,181,517`), so a live approval's `opened_at` and the age-out's `now` come from the same clock.

**Suggested framing.** Either stamp `feed()` from the real clock, or make `live_app` refuse a real coalesce interval unless the test opts in explicitly — the second is the stronger version, because it makes the trap loud at the moment a test walks into it.

### ~~Range-validate the integer configuration settings~~ — CLOSED 2026-08-31

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 scaffold code review (delta re-review), 2026-08-03
**Closed by.** Talaria v0.5.0 validates the remaining status interval and the three new status-bar
width caps after precedence resolution. `status.interval_seconds` accepts 1–3600; the caps accept
their documented inclusive ranges. Every invalid winner uses a bounded default and contributes a
visible startup notice. The paste half was already resolved deliberately: a non-positive line or
byte threshold disables that half rather than becoming an invalid interval-like value. The runtime
defaults and fallback paths are pinned in `tests/test_config.py`.
**Priority.** P2
**Effort.** Small
**Worth it when.** U6 builds the status runner and U5 the composer — those units know what a valid bound is, and this module does not.
**Context.** `talaria/config.py` type-checks integer settings but does not bound them. Verified 2026-08-03: `TALARIA_STATUS_INTERVAL_SECONDS=-5` resolves to `-5`, and `TALARIA_COMPOSER_PASTE_COLLAPSE_LINES=0` resolves to `0`. KTD16 defines the paste thresholds as "6 or more lines, or 512 or more bytes", so a threshold of `0` collapses every paste including a one-line one; a negative interval hands U6's status runner a negative sleep.

Deliberately not fixed in the scaffold. The bound is a semantic property of the consuming unit, and inventing minimums in the config loader mid-run would be this session guessing at values the plan does not specify. The class predates the scaffold's coercion rewrite — the old code accepted these values too — but the rewrite is the natural place bounds will land.

**Half-resolved by U9, 2026-08-03 — the paste half only.** The consuming unit arrived and answered its own question: `PasteThreshold` treats a non-positive bound as "this half is off", re-encoding the shipping client's `pasteCollapseLines > 0 && …` guard (`ui-tui/src/app/useComposerState.ts:277-280` at `7f4d15515`). So `TALARIA_COMPOSER_PASTE_COLLAPSE_LINES=0` no longer collapses every one-word paste; it disables the line bound and leaves the byte bound working. `talaria/cli.py:_build_paste_threshold` also falls back to the KTD16 defaults for a non-integer value rather than raising, because a malformed paste setting should not stop the client from starting. Pinned by `tests/domain/test_commands.py::test_a_non_positive_line_bound_switches_that_half_off` and `::test_both_bounds_off_collapses_nothing`, both watched to fail with the `> 0` clause removed.

**Reach closed by U10, 2026-08-03.** `talaria/cli.py:build_live_app` now assembles the live shell — transport, credential provider, status runner, startup selection — and passes `_build_paste_threshold(cfg)` into it, so a bare `talaria` run reaches the configured thresholds in the one mode where a paste is ever collapsed. Pinned by `tests/test_cli.py::test_the_configured_paste_thresholds_reach_the_live_app`, which compares a configured launcher against a default one so it asserts the configuration was *read* rather than that a threshold exists, and was watched to fail with the `paste_threshold=` argument removed from `build_live_app`. **Reach is not the same as live proof:** no paste has been collapsed by a Hermes gateway, because none has been attached — see the daily-driver verdict, `docs/analysis/2026-08-02-v0-1-daily-driver-verdict.md`.

**Still open: `status.interval_seconds`.** `TALARIA_STATUS_INTERVAL_SECONDS=-5` still resolves to `-5` and still hands U6's status runner a negative sleep. There is no equivalent Hermes reading of a negative interval to re-encode, so the bound is a decision the status runner has to make, and it was out of U9's scope. Nothing in this update changes that path.

### ~~`test_the_status_command_runs_and_renders_under_replay` flakes under load~~ — EXPLAINED and fixed 2026-08-03

Superseded by ADR-0010, accepted 2026-10-23.

**Priority.** P3 — reported as an unexplained CI flake; root cause found by reproducing it locally under CPU load.

Not a race in the KTD5 overlap guard. `TalariaApp` starts a background status loop as soon as it runs (`talaria/ui/app.py:154`), and that loop ticks *before* its first sleep — so the app has a tick in flight almost immediately. The test then fired a second tick explicitly and asserted `outcome == "ok"`. When the app's own tick was still awaiting its Python subprocess, the guard correctly returned `overlapped_skip`, which is the guard doing exactly what R21 specifies.

It is load-sensitive because the window is the duration of an interpreter spawn: slow under CI load, near-instant on an idle developer machine. Reproduced deliberately by giving the status child a 0.6s sleep, which makes the first attempt `overlapped_skip` **every** time; the fixed test retries and reaches `ok` after 11 attempts.

**The family, not just the instance.** This is the third load-sensitive assertion in this suite — an earlier one asserted an overlap count against a 0.3s timeout that left 0.1s for an interpreter spawn. Tests that spawn real subprocesses and assert exact outcomes are betting on machine speed. Worth a sweep if another appears.

**Still unexplained, and deliberately not claimed as fixed:** the CI failure at `3231803` was `test_overlap_at_most_one_child_ever` reporting zero successful invocations of three — a *different* test with its own runner and no app involved. Same family (load-sensitive, spawns real interpreters), but the mechanism above does not explain it, and it has not recurred.

### Status child can escape the process group with setsid, and stdout EOF is not child exit

Superseded by ADR-0010, accepted 2026-10-23.

**Priority.** P2 — found by adversarial review of the status runner, 2026-08-03; not fixed in milestone 1.

Two residual defects in `talaria/status/runner.py`, both bounded in blast radius but real:

- A descendant that calls `setsid()` leaves the group, so `_kill_process_group` does not reach it. It survives the tick and, if it inherited the pipes, holds them open — which costs a second timeout budget before the runner gives up. Measured at 4.01s against a configured `timeout_seconds` of 2.0.
- Output is read until stdout reaches EOF, not until the child exits. A command that backgrounds anything inheriting stdout (`worker & echo ok`) therefore reports `timeout` and discards output the direct child already produced correctly.

Both need the same thing to fix properly: wait on child exit and treat the streams as separately terminable, rather than treating stdout EOF as the completion signal. Deferred because it changes the completion semantics of every tick and milestone 1 is closing; the memory, orphan and descriptor-leak defects found alongside these were fixed because they were unbounded.

### The withdrawn-approval hedge does not retire when the screen shows the agent working

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), verification of the fifth adversarial round
**Priority.** P2
**Effort.** Small
**Worth it when.** Alongside any other work on the clearing rule. The line is stale rather than false, which is why it is not P1.

**Context.** `_clear_withdrawal_on_progress` (`talaria/domain/state.py`) clears the withdrawn count only when `_turn_progress` — `(turn, turn_index, streaming_text, segments)` — moves. `_on_tool_start`, `_on_tool_complete`, `_on_status_update` and `_on_session_info` all only call `_append`, which touches none of those four fields.

Reproduced with `APPROVAL_STALE_AFTER` patched to 0.05s: after a withdrawal, feeding `tool.complete {name: "bash", summary: "denied by timeout"}` — exactly the event the default-configuration case produces, the gateway's own fail-closed timeout coming back through the tool — leaves `withdrawn_approvals` at 1, and one screenshot contains both `bash ✓ denied by timeout` and `1 approval withdrawn — whether the agent is still blocked is unknown`. Unchanged after `tool.start`, `status.update` and `session.info` too. The hedge survives an unbounded number of tool calls and only ends on a `message.delta` or a turn-phase change.

This contradicts the clearing rule's own docstring: *"The moment the agent produces a token or the turn changes phase, it is no longer unknown — it is observed."* A tool completing is such an observation.

**Severity, stated fairly.** The sentence is a hedge about Talaria's knowledge, so a stale one is a screen contradicting itself rather than a screen lying about the session being busy — and it never reinstates `working…`, which is the failure R8 actually forbids.

**Suggested framing.** Widen `_turn_progress` to include tool activity, but do it narrowly and pin both directions: the case that must *not* clear is the bad one, where the gateway still holds the approval and the agent is blocked inside a tool call producing nothing. A tool *completing* is progress; a tool *starting* may not be.

### ~~`focus_session` does not clear `withdrawn_approvals`~~ — CLOSED 2026-08-17

Superseded by ADR-0010, accepted 2026-10-23.

**Closed.** Fixed in the v0.2 answerability spine and verified again while v0.4's unit U4 was written: `focus_session` (`talaria/domain/state.py`) now sets `withdrawn_approvals=0` in its own `replace(...)` call, and its docstring states why — the count is about approvals *this* session had withdrawn from under it, so carrying it into the next session makes that session's screen hedge about a withdrawal that never happened there. Pinned by `tests/domain/test_prompt_registry.py::test_a_switch_clears_the_withdrawal_count_it_cannot_speak_for`, which fails when the reset is removed, and now also by `tests/ui/test_focus_churn.py::test_a_withdrawal_hedge_does_not_follow_a_switch` at the operator-visible level. Note for anyone re-checking this by mutation: there are **two** places the count is cleared, in different functions and for different reasons — `focus_session`'s reset, which this entry is about, and `_clear_withdrawal_on_progress`, which ends the hedge when the agent is observed working and is pinned by `tests/ui/test_prompts.py`. Mutating the second and concluding this citation is wrong is a mistake a review of this file has already made once. The paragraphs below describe the pre-repair tree and are kept as the record of what the defect was.

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), verification of the fifth adversarial round
**Priority.** P2
**Effort.** Trivial — one field, one assertion.
**Worth it when.** Before anything calls `focus_session`. There is still no production caller, which is the only reason this is latent.

**Context.** `focus_session`'s docstring says it exists to stop "session A's state bleeding into session B", and it clears `prompts`, `answering`, `approvals_seen`, `flushed_prompt_ids`, `turn`, `segments` and `streaming_text`. Round 5 added `withdrawn_approvals` and did not add it to the reset. Measured: `focus_session(SessionState(withdrawn_approvals=3, approvals_seen=5), "s2")` returns `approvals_seen=0` and **`withdrawn_approvals=3`**.

A screen consequence was attempted and could not be built: `focus_session` sets `turn="idle"`, and any later event that makes the turn stream also trips the clearing rule. So this is a genuinely broken invariant on a reset function, latent rather than visible, and unpinned. It belongs beside the existing `focus_session` item rather than separately from it.

### ~~Nothing on screen says where the caret is when it is not in the composer~~ — CLOSED 2026-08-31

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** First operator-supervised live run, 2026-08-04.
**Closed by.** Talaria v0.5.0 changes only cells that already exist. The composer's fixed border
switches between `compose [*] caret here` and `compose [ ] caret elsewhere`, and focused rows use
their reserved `>` gutter. `tests/ui/test_focus_indication.py::test_focus_cues_change_text_and_colour_without_any_geometry_delta`
asserts the composer, transcript viewport, and footer geometry do not move while the cue changes.
**Priority.** P2
**Effort.** Small, but it reopens a settled layout decision.
**Worth it when.** The next time the composer's border or the focus styling is touched, or the first time an operator reports typing into a dead interface after the `CaretReleased` fix has shipped.

**Context.** Talaria silently stopped accepting typed text mid-session. The root cause — the caret landing on a scroll region that discards keys — is fixed (`talaria/ui/focus.py`, and the decision beside it in `DECISIONS.md`). This item is the *second* half of what made that defect so hard to see, and it survives the fix.

When the caret is not in the composer, the interface looks exactly the same as when it is. The composer shows its placeholder whenever it is empty, focused or not, so the one widget an operator would check reports nothing. `AgentRow.-interruptible:focus` has a background tint, but the two scroll regions and the composer have no focus styling at all, deliberately: `talaria/ui/composer.py:181-189` records that a `&:focus` border made the composer one row taller while focused, so the whole interface above it jumped by two rows every time the caret moved — including on a mouse press on a prompt button. The fix was to stop depending on focus for styling entirely.

So the requirement is narrow and real: **an indication of where the caret is that does not change any widget's height.** Candidates that satisfy it — a border *colour* change with the border always present, a caret glyph or colour shift in the placeholder row, or a marker in the status line. What must not come back is anything that adds or removes a row.

**Why it is still worth doing with the bug fixed.** The `CaretReleased` rule covers the three transitions known today, and its own `DECISIONS.md` entry names the condition under which a fourth appears. A focus indicator is the thing that would let an operator *see* the fourth one in the second it happens, rather than reporting it as "the app stopped responding" a session later.

### ~~Block-level markdown: headings, fenced code, lists, tables, block quotes~~ — CLOSED 2026-08-31 (shipped in v0.2)

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** First operator-supervised live run, 2026-08-04.
**Closed by.** This queue entry was stale. Talaria v0.2 shipped committed and progressively
streaming block markdown behind accepted
[ADR-0006](../../platform-specs/04-architecture/adrs/0006-block-rendering-is-bounded-by-work-and-height.md).
The 24-of-24 gate and its explicit bounds are recorded in the
[block-markdown gate results](../analysis/2026-08-09-block-markdown-gate-results.md). The remaining
streaming-table hitch and transient-mount cases are separate, still-open entries below; closing this
feature request does not close them.
**Priority.** P2 — **operator has asked for this explicitly**, to be taken up once the defects found in the core build are cleared.
**Effort.** Large, and it reopens U5's measured gate results.
**Worth it when.** The core-build defect list is empty. That is the operator's stated sequencing, recorded here so the next session does not have to re-derive it.

**What already exists.** The *inline* half shipped on 2026-08-04: `talaria/ui/markdown.py` renders emphasis (`**strong**`, `*emphasis*`) and backtick code spans on assistant and reasoning lines, and the decision beside it in `DECISIONS.md` explains why it stops there. This item is the rest: constructs whose unit is a **block** rather than a line.

**Why this is not simply "more of the same".** [R6](../brainstorms/2026-08-02-talaria-v0-1-prototype-requirements.md) puts markdown presentation out of scope for v0.1 while requiring that content is never dropped, so implementing this is a **requirement change**, not a bug fix. The obligation R6 does impose is enforced by `tests/domain/test_projection.py::test_every_transcript_entry_survives_into_the_line_buffer`, and it must keep passing.

**The architectural collision, concretely.** `TranscriptPane` is line-indexed by construction, and four separate mechanisms depend on one line meaning one widget:

- `_lines: tuple[str, ...]` with a stable-prefix diff (`_common_prefix`), so a streaming delta churns one widget rather than the whole block.
- `DEFAULT_MOUNT_CAP = 500` — KTD14's ceiling is stated in *widgets*, and `mounted_count` reads `len(self.children)` precisely so the pane cannot self-report.
- `_top` as an absolute line index, plus `CONDENSED_TEMPLATE`'s "N earlier lines condensed" and the `condensed_count + mounted == total` identity the gate checks.
- `_restore_anchor`, which subtracts the *measured height* of evicted widgets to hold a reader's scroll position.

A fenced code block or a table is one renderable spanning many lines. Every one of those four has to be restated in terms a variable-height widget can satisfy, and `interface_shows_everything` in `talaria/replay/gate.py` — which compares the pane's mounted lines against the projection window position by position — needs a replacement claim before it can be trusted again.

**The streaming problem, which is separate and harder.** A code fence arrives one delta at a time, so for as long as the closing fence is missing the correct rendering is genuinely ambiguous: render eagerly and the screen flickers between "literal text" and "code block" on every delta; wait for the closer and a truncated turn never renders at all. Hermes's own controller carries markdown and diff de-duplication machinery for exactly this class of problem — that machinery is worth reading before designing, not after.

**Suggested shape, not a decision.** Render blocks only on **committed** entries (the projection already publishes `committed_lines`, and committed entries are immutable), leaving the provisional streaming tail as inline-rendered lines. That confines variable-height widgets to the region that never changes, which is also the region the diff already skips. It does not solve the mount-cap accounting; it makes it tractable.

**Do not start by writing widgets.** Start by deciding what replaces "one line, one widget" as the bounded-rendering claim, and get that into an ADR. The rest follows from it.

### `answer_terminal_read`'s unavailable-projection path leaves the prompt registered

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth adversarial round
**Priority.** P3 — **latent**; the code is correct today and the invariant it depends on is not enforced.
**Effort.** Small
**Worth it when.** Before anything else can make `transcript_view_for_read()` return `None`.

**Context.** `talaria/ui/app.py:1201-1215` discards the request id from `_answering` and writes a note, but leaves the prompt registered. `_answer_unattended_prompts`'s docstring now depends on the opposite: "this dispatches on sight, so the bound is that every outcome settles the prompt". Proven **unreachable as a loop today** — the only trigger is `transcript_view_for_read()` returning `None`, which happens only during teardown or before the first render, and both of those stop the render tick that would re-dispatch.

**Frame it as making the code honour the invariant its docstring depends on**, not as fixing a loop. The one-line change is to settle the prompt on that path as every other outcome does; the reason it needs a moment's thought is deciding whether a read that could not be answered should leave any trace in the registry at all.

### ~~`focus_session` disarms the in-flight bookkeeping the prompt registry depends on~~ — CLOSED 2026-08-17

Superseded by ADR-0010, accepted 2026-10-23.

**Closed.** Both halves are repaired, and the function has had production callers since v0.2 — every landing reaches it through `land_session`, which the `/sessions` switcher, `--resume` and startup all go through. What the current contract does (`talaria/domain/state.py`, `focus_session`): `prompts` and `flushed_prompt_ids` **survive** a switch, so neither an outstanding control is orphaned nor a closed one resurrected; `answering` is emptied, which is safe only because a switch is refused outright while an answer is on the wire (`switch_refusal`), so the tuple is already empty by the time the clear runs — the invariant is stated in the code beside the clear; and `approvals_seen` survives too, which is what keeps a synthesized approval id from colliding with the tombstone of an earlier visit to the same session. Pinned by the 53 tests of `tests/domain/test_prompt_registry.py`, and kept green under the v0.4 registry by `tests/ui/test_focus_churn.py`, which drives three sessions with outstanding prompts through rapid switches and answers each one after its session is refocused. The paragraphs below describe the pre-repair tree.

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fourth adversarial round
**Priority.** P3 — **latent**, and the priority is low only because of that. Fix it before anything calls the function.
**Effort.** Small
**Worth it when.** Before the first production caller. `grep -rn "focus_session" talaria/` finds exactly two hits — the definition and the `__all__` entry — so there is no caller today.

**Context.** `focus_session` (`talaria/domain/state.py:237-260`) clears `prompts`, `answering` and `flushed_prompt_ids`. The last two are precisely what the third round added to make the in-flight answer window safe:

- clearing `answering` re-enters the shipped uncorrelated-approval defect through another door — `outstanding_approvals` searches `answering` so an approval whose answer is travelling still counts, and a focus switch inside that round trip makes it stop counting;
- clearing `flushed_prompt_ids` removes the latch that stops `restore_prompt` resurrecting a prompt the gateway has already closed, and `prompt_view` (`talaria/domain/projection.py:321`) applies no session filter, so a resurrected foreign-session prompt renders.

Reproduced at the domain level.

**Its own docstring is currently false**, and that is worth fixing whichever way this goes: it says "the caller here is reconnect, not a UI control", describing a caller that does not exist. Reconnect does not call it today.

**Decide, don't patch.** Either the reconnect path should call it (in which case the in-flight sets need a considered policy — probably settle rather than drop), or the function should not survive to v0.1 with no caller.

### The terminal-read bridge serves un-defanged bytes, and the screen it claims to describe is defanged

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fourth adversarial round — found while fixing the bidi/zero-width defect, queued rather than fixed.
**Priority.** P3
**Effort.** Small, once the boundary is decided.
**Worth it when.** An agent is observed acting on terminal-read output rather than treating it as prose, or the defang set changes again.

**Context.** `defang` now replaces bidirectional-override and zero-width characters as well as C0 controls, and it runs at *render* time — `literal_text` is the one door onto a widget. So the card, the command panel and the transcript pane are all clean, and the stored `TranscriptEntry.text` deliberately keeps the gateway's bytes as the audit record.

`terminal_read` (`talaria/domain/projection.py:446`) serves `TranscriptView.lines`, which are built straight from those stored entries. So the buffer the agent receives is **not** the buffer the operator sees whenever a defanged character is present: the agent gets `‮`, the screen shows `�`. The bridge's contract is "what is on screen".

**Not fixed now** because the fix has to choose a boundary and the choice is not obvious. Defanging in `transcript_view` would put the terminal layer's rule into `talaria.domain`, which ADR-0002 forbids; defanging in `answer_terminal_read` puts it on the UI side of the seam but then the projection's own tests describe a buffer nobody is served. Neither is a five-line change, and the divergence is currently cosmetic — an LLM reading JSON does not perform bidi reordering.

### Ask for the `talaria` name on the Python Package Index

Superseded by ADR-0010, accepted 2026-10-23.

**Author.** the v0.1.0 release, step S5 — deferred 2026-08-08
**Priority.** Maybe
**Effort.** Small to send; slow to resolve
**Worth it when.** The name is settled — no rename under consideration — **and** there is an actual intent to publish. Either one alone is not the trigger.

The research is done and both drafts are written in [docs/plans/2026-08-08-pypi-name-request.md](../plans/2026-08-08-pypi-name-request.md); neither was sent. The name belongs to an unrelated content management system, last uploaded **2010-06-19**, whose own metadata carries `Development Status :: 7 - Inactive` — but whose author is active and reachable, which is why the first step is a letter rather than a PEP 541 form. Reasoning and the reopen condition are in [DECISIONS.md](DECISIONS.md#the-talaria-name-on-the-python-package-index-is-not-asked-for-yet-because-the-project-cannot-yet-promise-it-will-keep-it).

**Two things a repository cannot supply:** the letter has to be sent by a person under their own name, and the PEP 541 form validates a PyPI username that is not derivable from here.

## Closed before this rewrite

### Make the ordinary theme report short enough to read in chat — closed November 25

Opening `/theme` now shows the picker. Use `/theme report` for the detailed source and
contrast report. See item 5 in the November 25 table above.

### ~~Identify bundled themes correctly in the selection confirmation~~ — CLOSED 2026-12-02
**Closed by.** PR #804 (commit `af0228ca`, closes #798): explicit `ThemeSource` provenance (`BuiltIn` vs `File`) on `load_selection`, `ThemeFileSession`, and `ThemeFileReport`.

With an empty user themes folder, `/theme use homebrew` now prints `Theme: homebrew (built-in).`, on-disk custom themes and curated overrides keep `Theme file: themes/<id>.toml.`, reserved-name collisions (`terminal`, `ember`, `paper`) keep the reserved notice, and `/theme report` distinguishes built-in themes from on-disk files.

### ~~Investigate the status-command shutdown test's leak warning~~ — CLOSED 2026-12-02
**Closed by.** PR #801 (commit `7d28926f`, closes #797): pre-spawn stopping check, bounded post-`SIGKILL` child reap and group `ESRCH` polling in `stop_politely`, timed-out pipe task abort in `drain`, and `Stdio::null()` plus process-group teardown on the test bystander.

All 13 `status_command` tests pass under `cargo nextest` with zero `LEAK` warnings and across 20 consecutive `cargo test` iterations.

### ~~Bind the completed picker surfaces to the theme catalogue~~ — CLOSED 2026-11-05
**Closed by.** `t::PICKER_BACKGROUND` in `crates/talaria-tui/src/picker_frame/mod.rs`.

**Priority.** Existing view colour work (#486), after both picker cards.
**Evidence.** The model and Providers frames now settle `picker.*` names in the
decisions ledger. Theme files are in the tree, and the picker frame reads t::PICKER_BACKGROUND.
**Worth it when.** The theme mechanism and both picker cards are integrated. Bind the shared
elements and the three provider additions once, preserving their textual statuses and masking.

### ~~Open `@` path completion inside `/` slash-command argument drafts (`#213` C-5)~~ — CLOSED 2026-12-02
**Closed by.** PR #805 (commit `b8287d49`, closes #799): centralized `slash_allows_mentions` predicate in `talaria-core` and updated all five slash guards across `talaria-core`, `talaria-app`, and `talaria-cli`.

**Priority.** P2.

**Evidence.** Parent issue 213 (`Settled C-5`), issue 223 (`REQ-15`), issue 224 (`REQ-6`), and PR #805. Non-local Hermes, skill, user, and plugin commands plus prompt-forwarding local commands (`/btw`, `/queue`/`/q`, `/steer`/`/s`) now open `@` completion after the command token while fixed-argument local commands and command-token `@` stay closed; submitted `@file:` tokens pass through verbatim so Hermes expands them on prompt turns.

### ~~Map active skin tokens into `PagerTheme`, `SideTheme`, and `ChecklistStyle` (`#213` C-6)~~ — CLOSED 2026-11-05
**Closed by.** `ViewStyles::pager_theme`, `ViewStyles::side_theme`, and `ViewStyles::checklist_style` in `crates/talaria-tui/src/theme/legacy.rs`.

**Priority.** P2.

**Evidence.** Parent issue 213 (`Settled C-6`) and issue 227 (`REQ-4`). Phase 2a skin switching themes five primary chrome surfaces (`TranscriptTheme`, `ComposerTheme`, `StatusTheme`, `PromptTheme`, and `ToolTheme`), and ViewStyles::pager_theme, ViewStyles::side_theme, and ViewStyles::checklist_style overlay theme tokens.

**Worth it when.** Custom skins need distinct accent tokens for the full-screen transcript pager, `/btw` and `!` side cells, or the live task checklist drawer.

### ~~Sort the rest of the v0.2 hands-on findings into v0.3~~ — CLOSED 2026-08-16

**Closed.** The triage happened at v0.3 planning, 2026-08-11: the orchestration charter and the decision register under `docs/plans/` are the sort, the "Talaria confirms what it just did" theme this entry flagged became v0.3's release theme, and the `F4` half-description it names was corrected forward in v0.3's changelog. Closed now rather than then only because nobody swept this file after the release.

**Author.** v0.2 hands-on drive, 2026-08-10
**Priority.** P0 to triage, the items themselves range P1–P3
**Effort.** Small to triage
**Worth it when.** At the start of v0.3 planning, before scope is chosen.
**Context.** [docs/analysis/2026-08-10-v0-2-hands-on-notes.md](../analysis/2026-08-10-v0-2-hands-on-notes.md) closes with a sorted candidate list — what passed, seven defects, four undiagnosed items, six design questions, and three findings that are not Talaria's to fix. It is deliberately not scheduled.

Two things in it are worth carrying into planning rather than triaging item by item. First, a theme: four findings that look unrelated — a status row nobody can interpret, a number without its scope, a card advertising keys that do nothing, and a keypress indistinguishable from a dead one — are all one problem, which is that Talaria does not confirm what it just did. That is a tighter release theme than "readability" and absorbs most of it. Second, one defect is in the shipped release notes themselves: both `docs/releases/v0.2.0.md:21` and `CHANGELOG.md:26` say `F4` "sweeps the answerable set", omitting that it first interrupts the in-flight turn (`app.py:776` → `action_interrupt` → the sweep at `:1666`). The omitted half is the destructive one.

### ~~The v0.2.0 release has no wheel and no source distribution attached~~ — CLOSED 2026-08-11

**Author.** v0.2.0 release, 2026-08-11
**Closed.** 2026-08-11, same day, on the operator's explicit go-ahead.
**Context.** [The v0.3 handoff](../plans/2026-08-11-v0-3-session-handoff.md), *Loose ends*; mechanism in [LEARNINGS.md](LEARNINGS.md) under 2026-08-11.

The release was created by hand with `gh release create` about a minute before the tag-triggered `release.yml` reached its final step, which then failed with "a release with the same tag name already exists". Steps 1–15 of that run passed on the tagged tree, so the release was fully validated and merely undelivered.

Repaired by deleting the GitHub release — never the tag, which stayed at `465649e4` throughout — and re-running the failed workflow run. `v0.2.0` now carries `talaria-0.2.0-py3-none-any.whl` and `talaria-0.2.0.tar.gz`, built by continuous integration from the tagged tree, matching how `v0.1.0` got its assets. The recreated release was verified byte-for-byte against a backup taken before the delete: identical body hash, title, and prerelease flag.

**The rule that outlives it:** push the tag and let `release.yml` publish; never create the release by hand. After any release, check the assets rather than the release page — a validated-but-undelivered release looks entirely normal from the outside.

### ~~ADR-0006 is `proposed` and its own acceptance condition has been met~~ — CLOSED 2026-08-16

**Closed.** The disagreement this entry warned about is gone: the record was flipped to `accepted` during the v0.3 run (commit `c32424c`, "flip ADR-0006 to accepted — U6 replay gate passed 24/24"), and the file reads `Status: accepted`, verified 2026-08-16 by reading it.

**Author.** v0.2.0 release, 2026-08-11
**Priority.** P2
**Effort.** Trivial to flip, small if the answer is to hold it open with a reason
**Worth it when.** Next time anyone touches the transcript pane, at the latest.

[ADR-0006](../../platform-specs/04-architecture/adrs/0006-block-rendering-is-bounded-by-work-and-height.md) states its condition in its own opening note: `proposed` rather than `accepted` "until that gate runs green under the restated claim". The gate ran green, 24 of 24, confirmed across three runs ending at `2e96324` and published in [the gate results](../analysis/2026-08-09-block-markdown-gate-results.md). Either flip the status or record why it is being held open. A record whose stated condition is satisfied while its status disagrees is worse than either state alone, because a reader cannot tell which one is stale.

### ~~The shipped `F4` description omits the destructive half~~ — CLOSED 2026-08-16

**Closed.** The decision this entry insisted on was made and shipped with v0.3: correct forward, leave the shipped notes as published. The correction of record is the v0.3 changelog's Fixed entry and the v0.3 release notes' "One correction to the v0.2.0 notes" section; `docs/releases/v0.2.0.md` deliberately stays as it was.

**Author.** v0.2 hands-on drive, 2026-08-10
**Priority.** P2
**Effort.** Trivial either way; the decision is the work
**Worth it when.** Whenever v0.3's changelog entry is written, at the latest.

Both `docs/releases/v0.2.0.md:21` and `CHANGELOG.md:26` say `F4` "sweeps the answerable set". It first interrupts the in-flight turn — `app.py:776` binds it to `action_interrupt`, which sweeps at `:1666` only after the interrupt is confirmed. An operator following the release notes would stop a running turn expecting to answer a prompt; this nearly happened during the hands-on drive, from an instruction that quoted the notes faithfully.

Both files are published. Decide deliberately between correcting them in place, which edits a shipped release's notes, and correcting forward in v0.3's changelog. No position is taken here beyond insisting the choice be made rather than forgotten.

### ~~A blocking prompt cannot be answered without guessing how many times to press `tab`~~ — CLOSED 2026-08-09

**Closed.** The v0.2 answerability spine (pull request #45, merge `529928c`) shipped the F1 jump
(U1), per-card hint lines (U2), and the card-level focus tint (U3); all three were verified live in
the U8 acceptance run — legs 1 and 2 of
[docs/plans/2026-08-09-u8-live-acceptance-results.md](../plans/2026-08-09-u8-live-acceptance-results.md).
The "two smaller things" below also shipped: a confirmed `F4` now sweeps outstanding prompts
(leg 4), and every card names its operating keys.

**Priority.** P0 — an approval that cannot be answered in time is an approval that expires, and the
same invisible focus put a value meant for a hidden credential field into the visible message box.
Found 2026-08-07 driving F2 through F6 live for row 6; full write-up in
[docs/plans/2026-08-07-row6-live-evidence-results.md](../plans/2026-08-07-row6-live-evidence-results.md).

**Evidence, all from one session.** An approval expired while its answer was being aimed — the reply
came back "the gateway had no approval waiting — nothing was resolved" — and it happened twice, once
for a single approval and once for `deny all` across three. One `tab` from the sudo card put focus on
the composer, and the typed answer appeared in plain text where a chat message goes; it was a canary,
but a real sudo password would have been one `enter` from the transcript. Two other typed answers
were absorbed by whatever held focus and went nowhere. The tab distance to a control varied between
**3 and 7** in the same session, because it depends on what else is on screen.

**Why the existing styling does not solve it.** The focus styles exist —
`AgentRow.-interruptible:focus` sets a 20% accent background, `Button` takes reverse video — and they
are only legible once you already know which row to look at. Locating a control took an ANSI-level
dump of the screen.

**Worth it when.** Before F2 is claimed to work for anybody but its author. This is the same shape as
the picker defect: the machine does the right thing when driven correctly and nothing tells the
operator what correct is.

**Two smaller things from the same run**, neither blocking and both worth their own entry if they are
not fixed alongside: an outstanding blocking prompt survives `F4`, so the next submission queues
behind a card the operator may think they cancelled; and nothing on a prompt card names the keys that
reach it, unlike the picker dialog's hint line, which names every key that does something.

### ~~TranscriptPane.reconcile desynchronizes from the projection~~ — CLOSED 2026-08-03

**Priority.** P0 — this is what the repaired validation gate failed on, 2026-08-03. It blocked ADR-0005 and the milestone-1 merge.

`TranscriptPane.apply` finds the common prefix between the last snapshot and the new one, drops the changed tail, mounts what is new, and stores the divergence point as a floor the next scan starts from. Storing that floor was the defect: the floor could land *inside* the provisional streaming block, above lines that were about to move, and nothing ever looked at them again.

Measured on the recorded 5,773-frame corpus at the settled checkpoint, after forced flushes: **274 lines rendered against 275 projected**, first misalignment at index 251, and one line of real conversation text rendered nowhere at all — neither mounted nor condensed. The operator silently loses a line.

**The mechanism recorded here on 2026-08-03 was wrong, and the correction is the useful part of this entry.** It said a *transient notice line appears mid-transcript and later disappears*. No line ever disappears: the domain transcript is strictly append-only and entry text is immutable, which a replay of the stress corpus confirms — 15 below-floor incidents, all of one class, zero committed lines ever changed. What actually moves is the **provisional streaming block**, which the projection places *after* the committed lines. Committing an entry while a turn is still streaming pushes every provisional line down by the length of that entry. Two consecutive snapshots then agree on a provisional line whenever the streaming text did not change between them — which multi-line streaming makes constant, since each delta only rewrites the last line — and the floor advanced on that coincidence. First occurrence in the stress corpus is frame 31, where the floor reached line 1 while **zero** entries had been committed: the floor was entirely inside the streaming block.

Both remedies proposed here followed from the wrong mechanism and neither would have worked. Reconciling the full window each tick costs O(transcript) per 50ms tick, which is the cost KTD14 exists to bound. Making notice lines non-transient fixes nothing, because the notice lines were never transient — they are ordinary committed entries, and it is the streaming block that moves past them.

**Closed by.** `TranscriptView` now publishes `committed_lines`, the boundary a consumer cannot compute for itself, and the pane clamps its stored floor to it: `self._stable = min(stable, view.committed_lines)`. Truncation still uses the true divergence point, so a streaming delta churns one widget rather than the whole block. Pinned at unit size by `tests/ui/test_transcript_bounds.py::test_an_entry_committed_mid_stream_shifts_the_provisional_block_correctly` (the symptom) and `::test_the_stable_floor_never_advances_into_the_provisional_block` (the invariant); both verified to fail against the pre-fix implementation.

**That fix alone did not turn the gate green, and the reason is worth keeping.** With the floor corrected the pane began re-deriving the provisional block — real work it had been skipping — and two further defects surfaced on checks that had been *passing* while the bug suppressed them. `condensed_count` was a cumulative eviction tally doubling as the window's start index, and reached **7,493 on a transcript of 4,454 lines**, so the pane rendered a wrong slice of a correct projection; it is now derived from an explicitly tracked position. And the mount cap was enforced *after* the mount, so a tick that re-derived the whole block transiently held **667 widgets against KTD14's ceiling of 600**; the pane now condenses from the top before mounting, and the bound is `mount_cap + 1` at every instant. The gate passed on the third run with all thirteen checks green.

### ~~Smoke-attach the transport against a real local Hermes gateway~~ — CLOSED 2026-08-16, by operator attestation

**Closed.** Live attaches against a real gateway have happened repeatedly since this was queued: the recorded 2026-08-04 live run (R3's corpus), the 2026-08-07 live credential verification both ways, the v0.2 hands-on drive, and the operator's own hands-on drive of v0.3 against a live gateway, attested 2026-08-16 as functionally fine. On that attestation the operator retired this as scheduled work. **What this closure does not claim:** the itemized captures below — the auth-failure close shape, a live frame log diffed against the AE3 sweep, the real catalogue's entry count and categories, a real `paste.collapse` file, what a real slash worker prints — were never individually recorded. They stand as open observations for whenever one of those seams misbehaves, not as gates.

**Author.** v0.1 milestone-2, unit U7
**Priority.** P0
**Effort.** Small
**Worth it when.** U10's acceptance run, which already launches a dedicated loopback gateway instance with an injected token and a scratch session.
**Context.** U7's whole evidence base is a stub server that reads the URL query the way the pin says Hermes does. That settles the *client* side, and it cannot settle one thing: whether a real Hermes accepts what Talaria sends. Two specific unknowns are worth naming rather than assuming away.

1. **How an authentication failure reaches the client is unverified.** `gateway_ws` calls `await ws.close(code=4401)` *before* accepting the upgrade (`hermes_cli/web_server.py:15615-15617`), and whether the client observes that as a WebSocket close with code 4401 or as an HTTP handshake rejection is decided by the ASGI server, not by Hermes. `classify_dial_error` handles both shapes deliberately; a live run would say which one actually occurs, and whether the HTTP status is 401 or 403.
2. **The frame log recorded live has never been checked against a real corpus.** The redaction assertions are against frames this repository wrote.

**Do.** Attach, submit one prompt, interrupt it, drop the socket, confirm the reconnect, and diff the resulting frame log's redaction markers against the AE3 sweep.

**Extended by U9, 2026-08-03.** U9's own verification clause — "a live isolated run dispatches one real catalogue command of each available shape and one collapse round-trip" — is unmet for the same reason and belongs on this run rather than on a second one. **No Hermes gateway was attached at any point in the U9 session.** Everything U9 asserts is against `tests/transport/conftest.py`'s loopback stub, whose reply bodies are transcribed from the pinned handlers; that settles Talaria's side of each contract and settles nothing about what a real gateway sends. Five specific unknowns:

1. **Which result shape each real command actually returns is unverified.** The stub returns the shape the test asked for. A live run would say what `/model`, `/status`, a real skill command and a real bundle answer with, and whether any of them carries a field combination the three-destination routing reads differently from intended.
2. **Whether a real `commands.catalog` decodes cleanly is unverified.** The stub serves eight entries in the documented shape. A real one carries the full registry plus quick commands plus a skills scan, and its `canon` map is the thing alias resolution depends on.
3. **Three client-local entries have never been seen in a real catalogue.** The name-plus-category rule is derived from the pinned source, not observed. One live `commands.catalog` settles whether `/density`, `/logs` and `/mouse` arrive under category `TUI` as the source says. `/sessions` is **not** among them and is not an open question: the registry defines `CommandDef("sessions", …, "Session")` (`hermes_cli/commands.py:180` at `7f4d15515`), so the catalogue builder's dedup guard drops the `TUI` extra of that name and serves it as an ordinary dispatchable command. Talaria treats it as one.
4. **`paste.collapse` has never written a real file.** The placeholder text Talaria inserts is the gateway's, so its exact shape — and whether the path in it is one an operator can open — is unobserved.
5. **The `slash.exec` / `command.dispatch` split has never been exercised against a real worker.** The pinned source is unambiguous about which handler serves what, and Talaria now calls `slash.exec` first and falls back exactly as Hermes's own client does. What a stub cannot show is what a real slash worker *prints* — whether a command's output arrives as one block, whether a warning accompanies it, and how long the first call takes while the worker subprocess is spawned on demand (`methods_tools.py:1177-1194`).

**Do, additionally.** With the session from the smoke-attach: fetch the catalogue and record its entry count and category names; dispatch one command of each shape the catalogue actually offers; paste 400 lines and confirm the placeholder and the file it names.

### ~~The install job and the CI matrix are declared but have never run~~ — CLOSED 2026-08-16, long since stale

**Closed.** The branch was pushed with v0.1.0 and `validate.yml` has run on every pull request since — the 2026-08-11 branch-protection entry above attests the install jobs run (they merely cannot block), and every release since v0.1.0 built its wheel in continuous integration. The verdict document's matrix rows were corrected as this entry asked: `docs/analysis/2026-08-02-v0-1-daily-driver-verdict.md:588` records the rows moving off *declared, not observed* once the push happened. Verified 2026-08-16.

**Author.** v0.1 milestone-2, unit U10
**Priority.** P1
**Effort.** Small — it is a push.
**Worth it when.** As soon as this branch is pushed.

**Context.** `.github/workflows/validate.yml` gained an `install` job that installs the wheel with `uv tool install` into a fresh prefix and runs the console script under `env -i`. AE10 asks that this pass in CI. It has not, because this work is uncommitted. The same is true of the two existing Python legs for this change. The equivalent was run by hand on macOS and passed; the verdict document's platform matrix marks the CI rows *declared, not observed* and must be corrected once they have run.

**Do.** Push, read the run, and correct the matrix rows in the verdict document from the actual result — including a failure, if that is what happens.

### ~~Read Hermes's turn controller and complete the reconciliation-rule catalogue~~ — CLOSED 2026-08-02

**Author.** ADR-0003
**Priority.** P1
**Effort.** Small
**Worth it when.** Before the normalization layer is written, since a rule discovered afterwards is a defect found in production.
**Context.** The 2026-08-02 read covered `ui-tui/src/app/createGatewayEventHandler.ts` and found its reusable content is a set of short rules rather than portable machinery. That handler delegates to `ui-tui/src/app/turnController.ts` (1,092 lines) at more than twenty call sites, and only its call surface has been read. The rule catalogue ADR-0003 depends on is incomplete until the controller is read at a pinned revision.
**Closed by.** Unit U3 of the [v0.1 prototype plan](../plans/2026-08-02-talaria-v0-1-prototype-plan.md), discharging R37. `turnController.ts` is now read in full at `7f4d15515` and the catalogue is [Hermes reconciliation-rule catalogue](../analysis/2026-08-02-hermes-reconciliation-rules.md): 38 rules, each with an explicit verdict (re-encode / re-encode with a change / drop) and a named test under `tests/domain/`. `tests/domain/test_reconciliation.py::test_every_catalogued_rule_names_a_test_that_exists` parses the document and fails if any rule names a test that does not exist, so the catalogue cannot rot quietly — which is the failure mode ADR-0003 names.

**What the controller read settled.** ADR-0003 left open whether the controller's engine would recover part of the reuse argument. It does not: its density is streaming *presentation* — segment assembly, tool-shelf coalescing, reasoning pulse timers, notice TTL machinery, markdown and diff de-duplication — none of which transfers to a plain-text client. Nine of the thirty-eight rules come only from the controller, and each is one to four lines. The catalogue recovers; the reuse argument does not.

**Two gaps found in Hermes rather than rules taken from it**, both recorded as catalogue entries RR-27 and RR-28: the gateway emits `.expire` for all four blocking bridges but the shipping terminal UI handles only two of them, and `approval.request` carries no `request_id` at all, so R8's keyed registry needs a synthesized key for approvals.
**Refs.** [ADR-0003](../../platform-specs/04-architecture/adrs/0003-talaria-re-encodes-hermes-tui-behavior.md), [Hermes reconciliation-rule catalogue](../analysis/2026-08-02-hermes-reconciliation-rules.md), [LEARNINGS](LEARNINGS.md)

### ~~Add the sub-agent monitor~~ — CLOSED 2026-10-26
**Closed by.** `/agents` in `crates/talaria-core/src/commands/local.rs`.

**Author.** Project bootstrap
**Priority.** P1
**Effort.** Medium
**Worth it when.** The gateway advertises enough delegation or spawn-tree state to make the pane meaningful.
**Context.** Sub-agent visibility is a primary UX goal.

### ~~Attach to a remote (gated) gateway~~ — CLOSED 2026-10-30
**Closed by.** `talaria --remote` in `docs/remote-gateways.md`.

**Author.** v0.1 prototype plan doc review, 2026-08-02
**Priority.** P1
**Effort.** Medium
**Worth it when.** The operator wants Talaria pointed at a Hermes running on another host. v0.1 is loopback-only by decision, not by limitation.
**Context.** Whether the gateway's auth gate is active is decided entirely by its bind host: `should_require_auth` (`hermes_cli/web_server.py:437-460` at `7f4d15515`) returns true for anything that is not `localhost`, `127.0.0.1`, or `::1`, and RFC1918 addresses count as public. The legacy `--insecure` escape hatch is accepted but **ignored** since the June 2026 `hermes-0day` campaign, so a remote bind cannot be un-gated — the gated path must be implemented.

It is fully reachable for a client that dials a gateway it did not launch, which the v0.1 plan initially doubted. The complete RFC 8252 native-app flow, verified at the pin: `GET /auth/native/authorize` (`hermes_cli/dashboard_auth/routes.py:289`) runs PKCE against a loopback redirect; `POST /auth/native/token` (`:841`) exchanges the code for `{access_token, refresh_token, token_type: "Bearer"}` explicitly intended for OS-keychain storage; `POST /api/auth/ws-ticket` (`:799`) turns that session into `{ticket, ttl_seconds: 30}`; the ticket goes on the `/api/ws` upgrade URL as `?ticket=`; `POST /auth/native/refresh` (`:894`) rotates. Tickets are single-use with a 30-second TTL (`hermes_cli/dashboard_auth/ws_tickets.py:42`).

**The transport seam for this now exists, in code — updated 2026-08-03 by unit U7.** `talaria/transport/credentials.py` defines `CredentialProvider.acquire()`, and `LiveSource._dial` calls it on **every** dial including every reconnect; `tests/transport/test_reconnect.py::test_the_provider_is_invoked_once_per_dial_and_again_on_reconnect` fails if a credential is cached across a reconnect, and `::test_a_credential_rotated_between_attach_and_reconnect_is_picked_up` fails if the re-read does not reach the wire. `redact_url` already denies `ticket` and `internal` by name (KTD6's Python-only superset) and `AttachTarget` strips all three credential forms from an endpoint, so the recording and hygiene boundaries are ready too.

So this work is a new `GatedTicketProvider` returning `("ticket", <single-use value>)`, plus keychain storage and the PKCE loopback listener. Nothing in `LiveSource`, `RpcCorrelator`, or the UI should need to change — and if it does, that is the signal the seam was drawn in the wrong place, which is worth reporting rather than working around.
**Refs.** [v0.1 plan KTD11](../plans/2026-08-02-talaria-v0-1-prototype-plan.md), [ADR-0001](../../platform-specs/04-architecture/adrs/0001-talaria-is-a-standalone-client.md)

### ~~A Talaria-authored delivery note is longer than the transcript's own line clip~~ — CLOSED 2026-08-04

**Closed by.** Splitting the one 120-character clip into two bounds by destination — `DETAIL_LINE_CLIP` (120, for a sub-agent row's single screen line) and `TRANSCRIPT_LINE_CLIP` (2000, for the scrolling transcript). The 146-character deny-all line and the 143-character single-answer line now land whole, and `tests/ui/test_prompts.py` asserts the deny-all sentence by equality rather than as a prefix.

**This entry asked the right question and the answer turned out to be simpler than either option it weighed.** It framed the choice as "which half survives the clip" and proposed moving the note to its own transcript entry. Neither was needed: the clip itself was misapplied. It had been re-encoded from Hermes's `gateway.stderr` bound, which exists so a runaway line cannot own a **one-row activity region** — a constraint Talaria's scrolling transcript does not have. The closing note the entry itself flagged as "worth checking at the same time" — *whether `record_local_note` should clip at all* — is what the fix acted on.

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), third adversarial round
**Priority.** P1 — raised from P2 in the fourth round.
**Effort.** Small
**Worth it when.** Before a live run leans on the transcript as the record of what happened to an unconfirmed answer — or sooner, if an operator reports being told to "send it again" with the sentence cut off.

**Context.** `record_local_note` bounds an entry at `SYSTEM_LINE_CLIP` (120 characters) and marks the cut with an ellipsis, which is correct for text the gateway wrote. `DELIVERY_NOTES["not_sent"]` is **121 characters on its own**, so every line that prefixes it loses its tail — `"…send it again when the connection is bac…"`. Measured: `"2 approvals not denied — " + DELIVERY_NOTES["not_sent"]` is 146 characters, and the single-answer path's `"sudo not answered — …"` is 143.

**Correction to this entry's own wording, fourth round.** It described the defect as "pre-existing and not introduced by the deny-all fix". That is misleading in a public journal: U8 is *entirely uncommitted*, so nothing in it is pre-existing relative to `main`, and "pre-existing" reads as "inherited from a shipped release". What is true is narrower — it predates this **round**, not this unit. The deny-all path made it visible by putting the same note on a second path; both paths arrived in U8.

The clip is not the wrong behaviour — a bound on transcript entries is deliberate — but *which half survives* it should be a decision, not an accident. `record_submission` already solves this for a submitted message by writing the note as its own transcript entry rather than as a suffix, and that is the obvious shape here too.

**Not fixed now** because the change touches the wording shared with the submit path and the combined-line assertions in four existing tests, which is a wider blast radius than the defects each round was scoped to. The deny-all line was arranged so the operative clause ("delivery unconfirmed", "not sent") lands well inside the bound and only the explanatory tail is cut.

**Partly mitigated, fourth round, on a different surface.** The composer notice bar is one row with no wrap, and a long note used to stop mid-clause with nothing marking the cut. It now carries `text-wrap: nowrap` plus `text-overflow: ellipsis`, so the *screen* marks its own truncation the way the transcript already did. That is the marker, not the length — the notes are still longer than either surface.

**Worth checking at the same time.** Whether `record_local_note` should clip at all for a Talaria-authored constant, or whether the clip belongs only on the paths that embed gateway text (`outcome.notice` does).

### ~~A malformed `status.command` turns the status line off without saying so~~ — CLOSED 2026-08-31

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification
**Closed by.** Talaria v0.5.0 normalizes the winning value once, disables only the optional command,
and passes the resulting notice into the already-mounted `StatusRegion`. The same visible fallback
path covers empty, non-string, and shell-split failures in live and replay. It is pinned by
`tests/ui/test_status_region.py::test_a_malformed_command_notice_is_visible_without_a_status_runner`
and the configuration normalization tests.
**Priority.** P3
**Effort.** Small for a stderr line; medium for an in-interface notice, which is the version worth having.
**Worth it when.** A second configuration setting acquires the same silent-fallback behaviour, or an operator reports that their status line "just stopped working".

**Context.** `status.command = ["sh", "-c", "date"]` in `config.toml` — a TOML array, the obvious guess for an argv — used to raise `AttributeError` out of `shlex.split`. Once U10 put `_build_status_runner` on the bare-`talaria` launch path that became a full traceback and exit 1 with no interface at all: a whole client refusing to start over an optional status line. `parse_command` now returns `None` for any non-string, matching the policy `cli._build_paste_threshold` already documents for its own malformed input.

The client starts, and nothing tells the operator why their status line is missing. That is the right trade against crashing and the wrong end state.

**Suggested framing.** `build_live_app` and `run_replay` both already assemble configuration before the app exists. Collect the settings that fell back, hand them to `TalariaApp` as startup notes, and record them as local transcript entries at mount — the same surface the compatibility check's blocking rows use, which exists and is already read by tests.

### ~~Package Talaria as an independently installable distribution~~ — CLOSED 2026-08-08

**Author.** Project bootstrap
**Priority.** Maybe
**Effort.** Medium
**Worth it when.** The client can launch against both local and remote Hermes instances with a stable compatibility story.

**Closed by v0.1.0**, which builds a wheel and a source distribution in continuous integration and attaches both to the GitHub Release. `uv tool install git+https://github.com/infiquetra/talaria@v0.1.0` was verified end to end into a clean prefix, run under a scrubbed environment, and reports its version.

**Its trigger was not met — the release went out anyway, with the gap stated instead.** Nobody has driven the interface against a remote Hermes, and the compatibility story is checked at the top level of each response only. Those are written into the release notes and the v0.1 verdict rather than treated as satisfied. What this entry actually asked for was a *distribution*, and that exists; what remains is publishing it to an index, which is the item below and a different question.
