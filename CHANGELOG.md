# Changelog

What is different for you, release by release. The [engineering
journal](docs/engineering-journal/) answers the other question — why a thing was
done the way it was — and is written for whoever maintains this.

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Versioning follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html),
with the usual caveat that a `0.x` line may break anything between releases.

## [Unreleased]

### Added

- [Write in the group chats of Hermes](docs/terminal-ui.md#write-in-a-room). While you type, a line says how many members will answer and who, because each one is a turn on a model; where that can't be known, it says so. A message is in the room exactly once, also when its answer was lost or Hermes was killed meanwhile. One that can't go out comes back into the box with the reason, and a draft waits for you when you leave the room. Ctrl+X [stops the members](docs/terminal-ui.md#stop-the-members-and-let-a-discussion-go-on), after a question that says what that ends, and Ctrl+T lets a paused discussion go on.
- [Read the group chats of Hermes](docs/terminal-ui.md#group-chats) with `/rooms`. The list has the rooms of all profiles and says which one needs an approval from you or is stuck. A room opens at its newest messages, loads the older ones when you go up, and goes on live; while you read further up, nothing moves, and a line counts what is new. Above the messages you see who is answering and which command waits for a yes, and Alt+A goes to it. There and in `/fleet` the session of a member has the name of its room, such as `Group: Plans · ada`, not its id. You make a room with Hermes Desktop.
- [Give sub-agents different models by name](docs/model-roles.md#which-way-gives-a-sub-agent-its-model), in the section Subagents of `/models`. It says which way is in force and whether it can run here, and you add, change and remove named routes or choose profiles, each with a sentence that tells the agent when to use it. A save keeps what the page does not show, such as a key or fallbacks, and the review names it. A key never goes to another provider. Named routes need a plugin of Hermes.
- [Open a session in a new Zellij pane](docs/terminal-ui.md#zellij) with `o` in `/fleet` and `/agents`, as in Herdr and tmux. `[panes] multiplexer = "zellij"` chooses it when Zellij runs inside one of them. Needs Zellij 0.46 or newer. The guide lists the keys that Zellij keeps for itself, and two ways out.
- [See what finished while Talaria was closed](docs/terminal-ui.md#what-finished-while-talaria-was-closed). One line at the start says how many sessions finished since you closed it, and how many of them are in this folder. `/resume` marks them with `✓` and "finished", and `/fleet` says Done or Failed with the time from Hermes, until you open them. No bell, and no line when there is nothing.
- [One line for several calls of the same tool of a tool server](docs/terminal-ui.md#several-calls-of-one-tool-of-a-tool-server), such as `Lab · echo · 12 calls`, instead of twelve lines. A call that failed, was stopped or carries a note about an approval keeps its own line. The transcript view still has every call. `[ui] fold_repeated_calls = false` turns it off.
- [See, add and remove the commands that Hermes runs by itself](docs/terminal-ui.md#shell-hooks) with `/hooks`. Each shell hook has its event, its command and whether it runs, or why not. Before one is added you see the whole command, and that it will run with your own rights and without asking again. Before one is removed you see everything that goes with it. Afterwards the page says what Hermes really holds, also when the answer was lost.
- [See, switch and remove the webhooks of a profile](docs/terminal-ui.md#webhooks) in `/messaging`, under Webhooks. Each one has its name, its address, its target and whether it is on. The first line says when none of them can answer, for example because the webhook part of Hermes is off. A switch counts at once, and removing asks first. Afterwards the page says what Hermes really has, also when the answer was lost. The secret is never shown. A new one is made with a command that the page tells and copies.
- [Choose the provider of a toolset and enter its key](docs/terminal-ui.md#choose-the-provider-of-a-toolset-and-enter-its-key) in `/capabilities`: Enter on web search, images or voice shows which provider lacks what, what Hermes says about its costs, and which one is in use. The key is typed into a field that shows only dots, goes to your Hermes and is in no file of Talaria. Afterwards the page shows what Hermes really holds.
- [Find a conversation by what was said in it](docs/terminal-ui.md#find-a-conversation-by-what-was-said-in-it). Press `/` in `/resume` and type words that you remember: below the titles come the conversations that have them in a message, archived ones too, each with the line they were found in. The titles are as quick as before. A line that does not have all your words says so, and what looks like a credential is hidden.
- [Steer a session from the fleet view](docs/terminal-ui.md#reply-to-a-session-from-the-fleet-or-steer-it): in the reply line, Alt+K hands your text to the turn that runs, and Enter queues it as before. If the turn ends before the agent has read it, the text comes back into the line and Enter sends it as a new prompt. The key is `fleet_steer` under `[keys]`.
- The peek of a session in `/fleet` says [how far its plan is](docs/terminal-ui.md#how-far-a-session-is): `Plan: 1 of 3 done · Write the tests`.
- `/fleet` shows [what every session has cost](docs/terminal-ui.md#what-the-sessions-have-cost), also those that another program opened, as far as Hermes knows it. `incl.` stands for a plan, and nothing for a cost that is not known.
- [An alert when background work ends](docs/configuration.md#notifications): a background process or a `/bg` task that ends well counts as `done`, one that fails as `failed`. The alert names the program and nothing else of the command line.
- `[notifications] when = "unfocused"` keeps [alerts back while the window is in front](docs/configuration.md#notifications). It needs a terminal that reports its focus, and in tmux `focus-events on`.
- [Post what a review found on its pull request](docs/workflows/builtins.md#post-the-findings-on-a-pull-request) with `talaria workflow post-review <run-id>`: one review that only comments, with comments at the lines of the diff. You see the pull request, the account and the whole text first, and nothing is posted before you type `yes`. A run is posted only once. A `@name` in the findings calls nobody, and keys and paths outside the repository are taken out.
- [Discard a single hunk in `/changes`](docs/terminal-ui.md#discard-a-single-hunk) with X, after a question that names the file and the lines. Every other byte of the file stays. When Talaria can't promise that, for example because an agent wrote the file meanwhile, it discards nothing and says why. A key that is held down no longer answers the question, also for whole files.
- [Stage a single hunk in `/changes`](docs/terminal-ui.md#stage-a-single-hunk): press Enter on a file, choose a hunk with the arrows and press Space. Each hunk says whether it is staged, a file that is staged in part has its own mark in the list, and Space there stages the rest. If the file changed since you read the diff, nothing is staged and you see the new diff.
- [See when each message was written](docs/terminal-ui.md#when-each-message-was-written). The transcript view (Ctrl+O) shows the local time beside each prompt and each reply, and the date where the day changes. In a session that you reopen these are the times that Hermes stored. Copies, search and exports stay as they were.
- [Read a long session from its first prompt](docs/terminal-ui.md#older-history-of-a-long-session). Hermes leaves the oldest messages out when it opens a long session. Go up at the top of the transcript view (Ctrl+O), and Talaria loads them in pieces and puts them in their place, with their times and with the summaries of the compactions. The lines that you are reading stay where they are. Nothing is loaded before you go up.
- Peek at a session in `/fleet` whose history is too large for one message: you see its last messages, and can answer and stop it. `talaria -p --resume` and `--continue` work with such a session too. The agents of a workflow are attached without loading their whole history each time.
- [Go on typing while Hermes restarts](docs/guide.md#when-hermes-restarts). A prompt that Hermes can't take now waits above the input box, and Talaria sends it once when its session is connected again. Esc takes it back. After two minutes, and when you quit, it goes back to you and is not sent later.
- The slash list says from the start [which commands this gateway does not run](docs/terminal-ui.md#commands-that-this-gateway-does-not-run), and shows them after the others. `/new` starts a new session, as `/clear` does.
- A queued prompt that another program or another Talaria window sent names it, such as `from build-bot`.
- [End a session, or archive a conversation](docs/terminal-ui.md#end-or-archive-a-session), from `/resume` and `/fleet`. Shift+X ends the selected session: a running turn is stopped, and the session stays in `/resume`. Shift+A archives it: it leaves both lists, `u` takes it back, and `a` in `/resume` shows all archived conversations, where Shift+A takes one back days later. Each asks once and names what would be lost. Talaria says "Ended" only when Hermes no longer lists the session, and it archives no session that works or waits for you. Nothing is deleted.
- [See what Hermes has learned, and correct it](docs/terminal-ui.md#what-hermes-has-learned): the new tab "Learned" in `/memory-settings` lists the skills and memories that Hermes keeps, newest first. Enter shows one in full, `e` opens it in your editor, and `d` removes a memory or archives a skill after asking. If a background review changed the entry meanwhile, nothing is sent: you see both versions, or that the entry is gone, and your text is kept. No text of this tab is recorded. After a background review, a line in the chat names the tab.
- Your own status command now gets [the cost of the last turn, your plan's allowance, the cache, the context and how long the model's calls take](docs/formats/status-line.md#what-the-command-receives). The cost says whether it is an estimate, and it is `null` when it is not known, never 0. The document has version 3. The older fields stay as they were, so a command that accepts "2 or higher" needs no change, and one that accepts only 2 has to accept 3. Talaria asks Hermes for the cost once after each turn, only while a status command is set, and nothing waits for the answer.
- [Go on with an old conversation of Claude Code or Codex](docs/coming-from-other-agents.md#go-on-with-an-old-conversation): press `s` in the session picker to see them, read the end of one, and copy the whole conversation into a new Hermes session. Talaria asks once and shows the number of turns, the size, the folder and the profile first. No prompt is sent. When you write to a conversation that Hermes imported read-only, your message stays in the prompt box and Talaria offers the same way on. Needs a gateway with import.
- [Say yes to workflows and swarms once for a whole session](docs/workflows/session-yes.md): press `s` on the approval of a Hyper plan or a swarm, type `yes for this session` when a plan waits in the chat, or run `/session-yes on` twice. Later plans that you ask for in this window, and swarms from your `/swarm` screen, then start without a question. Each plan gets a token limit that you see and can change first. A new check command, a plan from a file, a follow-up run and everything unclear still ask, and one line says why. The status line shows `session yes` while it is on. Alt+Y or `/session-yes off` takes it back at once. It is never saved, and it ends when you close Talaria.
- `talaria workflow result --wait <run-id>` waits until a run has ended and then prints its result. It starts nothing.
- `/cd -` takes this session back to the folder it was in before its last move; running it again returns to the folder it just left. With no earlier folder it says so and moves nothing.
- [Folder names after `/cd`](docs/terminal-ui.md#folder-names-after-cd): the list shows the folders that fit, and Tab completes them, also with spaces and quotes in their names. Enter still moves to exactly what you typed. Nothing is listed for a session on another machine.
- [Start a worktree from another branch or from a pull request](docs/guide.md#start-from-another-branch-or-a-pull-request): `talaria -w --base release-2` or `--base '#123'`, also with `--bg`. For a pull request Talaria says that it is somebody else's code and keeps what `.worktreeinclude` lists out of it. A name that `origin` does not have makes nothing.
- A new worktree says when its submodules are empty, and when the commands of its session run somewhere they can't reach it: over ssh, in a cloud sandbox, or in Docker without the folder.
- [`/instructions`](docs/terminal-ui.md#instruction-files) lists the instruction files that Hermes read for this session, says what became of each, and opens one in your editor. If the project has none, it offers to create `AGENTS.md`.
- Flight recordings no longer hold the paths of instruction files, which `/context` left in them.
- Workflow scripts can start a [swarm](docs/workflows/swarms.md) with `swarm()`: a coordinator cuts a question into pieces, hands them to workers it names, reads what comes back and decides what to do next, until it has an answer. It only investigates, unless its charter names files that it may change. Each turn works in its own copy of the project, and a copy that nobody changed is removed when the turn ends.
- A workflow run with a swarm opens on a honeycomb: the coordinator and the goal in the middle, and a cell for each member with what it does now. New work and results travel between them, and `r` replays the rounds. Tab shows a map of the pieces that grows with each round. Enter opens a page that starts with the answer, a piece's result or what the coordinator said last, and `[` and `]` look at earlier rounds. A run that ended without an answer says why, and the page of the goal has the whole command that lets a stopped run go on ([guide](docs/workflows/swarms.md#watch-it)).
- Run `talaria workflow join <run-id>` to see what a finished run's agents left: every commit once, in the order the agents finished, which commits come from agents that did not complete, and what each agent's folder still holds. Without further options it prints a plan and changes nothing. When Git cannot tell of all the work, the plan says that it is incomplete and why, and the command exits with 1.
- Start a [swarm](docs/workflows/swarms.md#start-one-from-a-charter) from a `.charter.json` file that you approve first. `talaria workflow check` shows everything in it, in full, with a revision, and `talaria workflow run --charter-revision` starts exactly that. Of a charter that is not finished, the check shows what is still missing. The file names every model, provider and effort, so editing `staffing.toml` later changes no route. All agents work on the commit that your folder is at when the run starts, whatever you commit meanwhile. A resume can go on with another token budget and shows it beside the approved one.
- A swarm's coordinator is told in each turn how many turns and tokens are left and how many more turns fit. The last 15% of the budget are kept for a [final turn](docs/workflows/swarms.md#when-the-budget-or-the-turns-run-out), in which it gives the best answer it has. The run shows that answer and what is still open, also when it ends because the budget or the turns are used up, and a larger budget goes on from there. Set `budget.turns` and `budget.held_back` to change the limits; `talaria workflow check` shows them for a charter.
- A swarm whose tokens run out in the middle of the work [still ends with the coordinator's answer](docs/workflows/swarms.md#when-the-budget-or-the-turns-run-out). Workers go on until only the part that is kept for that answer is left, and are then stopped. What they did is kept, the answer names their pieces as not finished, and a resume with a larger budget goes on with them. If one request uses up that part too, the run says in one sentence why there is no answer. Your limit is never raised for one.
- A swarm that [goes in circles](docs/workflows/swarms.md#when-it-goes-in-circles) asks you. After four rounds in which no question was closed and no criterion was met, the run waits, and you decide with Alt+A or `talaria workflow resolve`: go on, end the swarm with what it has, or stop the run. Set `budget.stall` to change the number of rounds.
- A role of a swarm can list [several models](docs/workflows/swarms.md#when-a-model-cannot-go-on). When a usage limit or a missing sign-in stops one, the same piece goes on with the next, which is told where the work so far is. The board says which model took over and why, and the preferred one is used again once its limit has ended. If [none is open](docs/workflows/swarms.md#when-no-model-is-open), the coordinator can work around it, and then the swarm asks you. It goes on by itself when a limit ends. Before a charter starts, Talaria also checks that Hermes' own `fallback_providers` has no model that you did not approve.
- A [swarm can change files](docs/workflows/swarms.md#when-a-swarm-changes-files) that its charter names. Each piece gets the files it may change, no two pieces work on the same file at once, and work that touches a file it may not have is kept on its branch and not joined. Finished work is joined at once, on a new branch. Your folder and your branches stay as they are.
- [Edit a scheduled job in place](docs/terminal-ui.md#edit-a-job) with Ctrl+G in `/cron`: its name, schedule, prompt, repeat or delivery. The form opens with the whole prompt, and only what you change is saved. The job keeps its id, its run history and its other settings, and the next run moves only when you change the schedule. If somebody else changed the job meanwhile, you see what before anything is overwritten. Needs Hermes's dashboard routes.
- [Read what your scheduled jobs found](docs/terminal-ui.md#finished-runs-in-the-inbox) in `/cron`. Tab shows Hermes's Inbox: the finished runs, which of them are unread, and how each one begins. Enter opens a run, and Ctrl+U marks it as unread again. Choose "Inbox" as the delivery of a job to have its runs there. When a run opens, Talaria says whether Hermes answers messages in it. On a gateway that you signed in to, the first message turns the run into an ordinary chat, so Talaria asks before it sends it. Needs Hermes 1.0.
- [Stop a scheduled job that is running](docs/terminal-ui.md#stop-a-run) with Ctrl+X in `/cron`. Its schedule stays as it is. The list now says "running now" for every job that runs, also when the run was not started in Talaria.
- When Hermes 1.1 proposes several scheduled jobs at once, take away the tick of those you do not want. An allow saves the others, and the card says how many.
- An approval card says why Hermes asks and where the command would run, when that is not simply the computer Hermes runs on: your own computer, an SSH host, a container with its folders and its network, or a cloud sandbox. An editor that runs Talaria as its agent gets the same text. Needs Hermes 1.1.
- A paused goal says how to continue it: its row near the input box starts with `/goal resume`, and the empty box shows that command in grey. Press Tab and Enter to continue. When the goal waits for something that you have to do, the row says that a reply is enough.
- Name one or two [commands that test the work of a swarm](docs/workflows/swarms.md#checks-on-the-joined-work), such as `cargo test`. The quick one runs after every join. When it fails, Talaria finds the piece that breaks it, takes that out again and gives it back to its worker with what the check printed; all other work stays. The last one decides whether the swarm is done. Both run on your computer, as you, with code that the agents wrote, so the approval shows them word for word.
- A worker of a swarm can [take a file that its work turns out to need](docs/workflows/swarms.md#when-a-swarm-changes-files), such as a test that calls what it changes, if you allowed the swarm to change it and nobody else has it.
- Give the workers of a swarm [stronger models for harder work](docs/workflows/swarms.md#stronger-models-for-harder-work). A piece starts on the first step and moves up when the check has failed twice with it, or when the coordinator says why its result is not good enough. A usage limit moves nothing up. The board says what moved, who wanted it and why.
- Let a [verifier](docs/workflows/swarms.md#somebody-else-judges-the-work) judge the work of a swarm: an agent that did none of it. When the coordinator says that the work is done, it judges each criterion, and the swarm is done only when all of them are met. After it has said no twice, the swarm asks you, and you can take the work as it is. It has its own row in the team, its own cell on the honeycomb and a page with each of its turns, and the page of the goal names the model and the effort that judged.
- [Tell a swarm something while it runs](docs/workflows/swarms.md#tell-it-something-while-it-runs), with `n` on its screen or `talaria workflow note <run> "text"`: the coordinator, one worker or everybody. It is read at the start of their next turn and interrupts nobody. The board says who has read it, and Talaria says at once when nobody can. A swarm is not done while a note for its coordinator waits.
- [Stop one piece of a swarm](docs/workflows/swarms.md#stop-one-piece) and let the rest go on, with `x` on its screen or `talaria workflow stop-piece <run> <piece>`. What the agent has changed so far is kept on a branch. A stopped piece is no failure: no other model takes it over, and the coordinator hears that it was you.
- [Raise the limits of a swarm](docs/workflows/swarms.md#raise-its-limits) while it works, with `b` on its screen or `talaria workflow raise <run>`: its tokens, its money and its turns. You see what the extra can cost before you say yes. The screen says when little is left. After a run has ended for its budget, the next resume uses what you raised.
- [Move a piece of a swarm](docs/workflows/swarms.md#move-a-piece-to-another-step) to a stronger or weaker step of its models while the swarm works, with `m` on its screen or `talaria workflow step <run> <piece> <step>`. It counts from the next turn of the piece, and you see what the models cost first.
- [Let a swarm use one more model](docs/workflows/swarms.md#add-a-model) while it works, with `u` on its screen or `talaria workflow add-model <run>`. When every model that a role has is at its limit, the screen says so, and the work goes on with the new one as soon as you say yes. You see the price first, and the limits stay as they are. What you approved at the start stays readable, with each addition beside it.
- When the check of a swarm fails with a piece, its worker is told [which files other pieces changed](docs/workflows/swarms.md#checks-on-the-joined-work) since that work began, the likely ones first.
- Hyper warns when two assignments that can run at the same time may both change the same file. The warning names the file and the assignments, on the approval screen, in the chat review and in `talaria workflow check`. It never stops a plan. Run `/hyper reinstall` so that the lead also learns to name the files of each assignment, which makes the warning much more reliable.
- Run `talaria workflow join <run-id> --check '<command>'` to turn the work of a run's agents into one new branch that has passed your own check. Work that conflicts is set aside, with the files and the agent that changed them too, and the rest is joined. The report says where every commit is. Talaria asks before it starts, because the check runs code the agents wrote. It never pushes, and your checkout and branches stay as they are. A join that was interrupted goes on where it was. When the check fails, Talaria can look for the work that makes it fail: it asks in a terminal, or say `--find-failing`. It runs the check on parts of the work, about 10 times for one failing agent among 30, sets that work aside, says how sure that is, and joins the rest. Work that failed only because it needed work that came later gets a second try and is joined after all. `--include` and `--skip` choose agents, and `--no-check` joins without a check. See [Joining a run's work](docs/workflows/joining.md#join-the-work).
- An approved Hyper plan now ends with one branch. When the last assignment is done, Talaria joins the work of all of them, and runs the plan's check on it if it has one, such as `cargo test`. You see the command before you approve the plan, on the approval screen, in the chat review and in `talaria workflow check`, and you can edit it in the planner. The end of the run names the branch, says whether the check passed, and lists all work that is not in it. When work conflicts or the check fails, the run has completed with failures. After a failed check the end also names the command that looks for the work that makes it fail and joins the rest. Nothing is pushed or merged, and your checkout stays as it is. Run `/hyper reinstall` so that the lead learns to propose a check. See [Hyper workflows](docs/workflows/hyper.md#the-work-at-the-end-on-one-branch).
- The view of a workflow run with a swarm has two more tabs. Team shows for each member what it works on, its model, provider and effort, its turns, its tokens and its cost. Board lists in plain words everything that happened, in order, and `f` narrows it to a member, a piece or a kind. You can steer and stop the selected agent on every tab ([guide](docs/workflows/swarms.md#watch-it)).
- Type `/swarm` and what you want to find out, and Talaria [writes a whole charter for a swarm](docs/workflows/swarms.md#write-a-charter-with-swarm) from it, without asking a model. You change it on a screen: the goal, when it is done, the model, effort and tools of both roles, and the limits. What is missing is said at its row, also a model that Hermes itself would go on with, and the screen says how many changed files the swarm will not see. Every change is saved at once. `/swarm` alone lists your drafts.
- Start that swarm without a second terminal: Ctrl+A shows on one screen what you approve, with the models, the limits, the folder, its commit and what the tokens can cost, and says if a swarm of this charter runs already. Enter starts it. Talaria starts exactly the file that you approved, or says why not, at the row that is in the way. The swarm runs by itself and its screen opens; Alt+W or `/swarm` in the chat leads back to it. T shows the two commands for a shell.
- Let a model write the goal of that swarm. A swarm does not see your chat, so press `d` on the charter: the model reads the chat and your draft, and writes [a goal and when it is done](docs/workflows/swarms.md#let-a-model-write-the-goal). The screen says what it will cost before Enter sends it. Nothing in your draft changes until you have read the new goal and put it in, and `d` brings back what was there before.
- Say on the same screen [what the swarm may change](docs/workflows/swarms.md#write-a-charter-with-swarm) and what is off limits, which commands check the joined work, and which stronger models the workers get for harder pieces. The border of the box names each row as it is called in the file.
- The empty input box shows in grey what you may want to ask next, when Hermes 1.1 suggests something. Tab puts it into the box, where you can change it, and nothing is sent until you press Enter. To turn it off, set `display.prompt_suggestions` to false with `/config`.
- [See what the advisor models said](docs/terminal-ui.md#a-turn-that-asks-advisor-models-first) when you use a Mixture of Agents preset. While you wait, the working row says how many have finished. Then the first lines of each text appear, and one row stays: `council: 2 of 3 answered, written by …`. An advisor that failed is never counted as an answer. Ctrl+O shows every text in full.
- [Use a skill in the middle of a prompt](docs/terminal-ui.md#a-skill-inside-a-prompt), such as `rewrite this page with /hum`. The list shows the skills that match, Tab puts the name in, and Hermes gets the text of the skill with your prompt. When the turn starts, the conversation says which skill was loaded. Enter always sends your text as it stands, and paths, dates, code and pasted text open no list. If a skill cannot be loaded, nothing is sent and the prompt comes back.
- The slash list [finds settings of Hermes](docs/terminal-ui.md#settings-in-the-slash-list) too: `/bell` shows the matching rows of `/config` below the commands, each marked as a Hermes setting. Go down to one and press Enter to open `/config` there; Esc leads back to the conversation. The first row and what Enter does with it are as before.
- Watch a recorded session again with [`talaria flight replay`](docs/guide.md#when-something-goes-wrong): the screens as you saw them, in the order they came. Start at a time, at the first error or at one of your marks with `--at`, `--error` and `--mark`. Space pauses, Left and Right step, `+` and `-` change the speed, and `e`, `a` and `m` jump to the next error, approval and mark. Long pauses are shortened.
- Cut a moment out of a recording with `talaria flight clip --error --out moment.cast`, to show somebody what happened. Talaria shows how long the clip is, every line in it and every note, and writes the file only after you say yes. It plays by itself, in Talaria and in other players for asciicast files. Only credentials are removed, and nothing is uploaded.
- An assignment of a Hyper plan that depends on others now starts with their committed work in its folder. Before, it started from your checkout and had to fetch that work by itself. With several prerequisites, Talaria joins their work first. When some of it is missing, because it conflicts, was not finished or was not committed, the assignment is told so, and the end of the run names it. The approval, the chat review and the map say whose work an assignment starts from. In scripts of your own, `agent()` has the option `startFrom`. Run `/hyper reinstall` so that the lead no longer tells agents to fetch that work. An older Talaria cannot go on with such a run. See [Hyper workflows](docs/workflows/hyper.md#what-an-assignment-starts-from).
- Talaria tells you in the conversation when your sign-in to a model provider has stopped working, and when it works again. Needs Hermes 1.1, which watches the sign-ins to OpenAI Codex, Anthropic and Nous. API keys are not watched.
- [Setup recipes](docs/external-agents.md) for coding agents of other vendors in the fleet view: OpenCode, Claude, Codex, Antigravity, goose and Gemini CLI. The page says how to sign in, what each agent does without asking you, and what it cannot do in Talaria. Talaria started each of the six programs on Linux and got its name. It did not sign in or open a session with them: what the page says about that comes from the vendors' own pages.
- Paste a [recorder and a player](docs/configuration.md#client-voice) for client voice from the guide, one of each for macOS and for Linux, with a sentence on what was tried. Without a recorder or a player, Talaria names the setting that is empty, and `/voice status` tells "not set" from "failed".
- `/voice stop` ends the reply that Hermes is reading aloud, and read-aloud stays on. `/voice read off` and `/voice off` end it too. Before, a reply could not be stopped once it had started. A Hermes that cannot do it gets you one plain sentence.
- [Switch single tools of a tool server](docs/terminal-ui.md#switch-single-tools-of-a-server) on and off in `/mcp`. Enter opens a server with all its tools, also those that are off. Space switches one, Ctrl+A all of them, and Ctrl+S saves; before that nothing is sent. Patterns in the filter stay as they are, and when somebody else changed it meanwhile, you see how before anything is saved. A server that a plugin brought can be switched too, and so can its tools.

### Fixed

- A newer Hermes can use words that this version of Talaria does not know. Before, one such word kept a session from opening, for example when a prompt was waiting in it. Now everything else is read, and the word is shown as Hermes wrote it, or nothing is said about it. It never counts as "done", "allowed" or "on".
- Approvals of a new kind, such as Hermes asking before it spends money, are shown with their kind, the price and all that Hermes says. Only you answer them.
- A turn that Hermes ended in a way that Talaria does not know keeps the agent's reply. Before, it was called failed and the reply was gone.

- A prompt that Hermes took in the last moment before a stop, and then did not run, [comes back to you](docs/guide.md#when-hermes-restarts) when Hermes is there again, with Hermes's reason. Before, it was gone without a word. Nothing is sent again by itself, and a prompt that ran never comes back.

- [A letter in a hint is exactly what you type](docs/keybindings.md#how-keys-are-written), on every page: `x remove` is the key alone, `X discard` is the key with Shift. Before, `/messaging`, `/memory-settings`, the key sheet and the hint for opening a file in `/changes` wrote a capital for both, and the planner showed `[C]` where only `c` worked. No key has changed.
- The cards that ask for an approval, a choice or a connection say that a number answers at once. Before, they said "1-4 choose · Enter confirm". An Enter right after such a number no longer reaches what is behind the card, such as the list of `/fleet`.
- When you choose a web provider for search and Hermes takes the same one for reading pages, which it can't do, [`/capabilities` says so](docs/terminal-ui.md#choose-the-provider-of-a-toolset-and-enter-its-key) and names what to choose. "Use it for search and reading pages" now also replaces an earlier choice for one of the two. Before, search silently stayed with the old provider.
- Calls of a tool server that Hermes loads only when they are needed fold into one line again. Before, a line "Routed deferred tool…" stood before each of them.
- The transcript view (Ctrl+O) says when Hermes does not send the output of a call from before you opened the session again. In the short form it no longer says "(+0 lines)".
- `/new` and `/reset` during a turn name themselves in the answer, not `/clear`.
- After a restart of a Hermes on your own computer, Talaria is connected again within about four seconds. Before, the pause between two tries could grow to 30 seconds.
- A waiting prompt names the key that takes it back also in a window of 60 columns.
- The hints at the bottom of `/fleet`, `/messaging` and its webhooks are shown whole or not at all, and Esc always stays. The names of providers in `/capabilities` are no longer cut while there is room for them.
- No part of the page sticks out beside a question in `/models`, and a title that ends with a full stop or a question mark has no second one behind it in the questions of `/resume` and `/fleet`.
- When you open a session just as a queued prompt starts to run, that prompt now stands above its answer. Before, the answer could stand there alone.
- The list of all workflow runs names the keys that you bound, and the key that opens the results of a run.
- After Ctrl+Z, Zellij and Herdr no longer show a stopped Talaria as working. `fg` brings the state back.
- When no pane could be opened, the notice shows the whole command to copy, also in a narrow window, and in tmux and Herdr too.
- A pane that O opens starts in the folder of its session, not in the one that Talaria was started in. For a session on a remote gateway it goes to that gateway.
- Enter in `/providers keys` works right after a start. When you typed a filter before the keys had arrived, it did nothing until you opened the page again.
- What the agent had written no longer disappears from the conversation when you steer during its last answer.
- Words that you gave to a running turn with Alt+K or `/steer` are no longer lost when the turn ends before the agent reads them. The conversation says so, an empty draft has them back, and Enter sends them as a new prompt.
- `/changes` opens the worktree that the session works in: after `talaria -w`, where it said that Hermes had not reported a folder, and after a `/cd` into a worktree, where it showed the main checkout. When it may not open the folder, it now names it and says why.
- A change of the window's size that came together with a key press could stay unseen until the next key. The screen now always takes the new size.
- A prompt sent while the connection to Hermes was gone no longer says that Hermes refused it. A slash command that did not run for that reason is back in the empty input box.
- Two quick presses of `x` in `/fleet` no longer stop a session: the question before a stop takes a key only after a quarter of a second, and it is no longer cut off at the edge of the window.
- `approvals: …` in the status line is true again within seconds when the mode of the profile is [changed somewhere else](docs/terminal-ui.md#when-approvals-change-somewhere-else): in another window, in Hermes Desktop, with `hermes config set` or by hand. Before, it could say `smart` or `manual` until the end of the next turn while Hermes no longer asked. A change to `off` from outside also gives one line in the conversation, and `/permissions log` names each such change.
- When your administrator manages the approval mode, `/permissions` says so. Before, it said that the connection may not change settings.
- The program of `[status] command` may start with `~/`, as [the example in the documentation](docs/configuration.md) always had it. Before, the status line said "command not found". The arguments still stay as you wrote them.
- After you change to a model of another provider, the status line no longer shows the plan of the old one, such as `plan 65%`. It comes back when Hermes sends the new provider's allowance.
- While Talaria was connected to a remote Hermes, many of its pages showed and changed the Hermes on your own computer without a word: `/config`, `/models`, `/memory-settings`, `/doctor`, `/messaging`, `/connectors`, `/kanban`, `/configure`, and parts of `/capabilities`, `/mcp`, `/cron` and `/providers`. You could have switched a skill or a tool server, saved a setting or a model, run or edited a job, moved a task or restarted the gateway there instead of on the remote, and a new API key for the remote was sent to the local Hermes first, to be checked. No page reaches the local Hermes any more while a remote is chosen. A page says what it can't do for the remote and where to do it, and [what worked with the remote](docs/remote-gateways.md#which-pages-work-remotely) still does. If you changed one of these while connected to a remote, look at it on both computers.
- The menu shows the whole mark "(disabled)" on every entry that can't work now, also in a narrow window. Before, long entries such as "Gateway health check" lost its end, and at 60 columns the menu Help showed only the first letters of its entry.
- On a remote, the slash list no longer offers the settings of the local Hermes, and a command that can't work there shows the reason. `/fleet` no longer says that it is switched off in your configuration when the remote is the reason.
- A changed line that is longer than the window keeps every letter where it wraps in the chat. Before, the last letter of each full row was missing, in the short and in the full view of an edit. `/changes` was right.
- A provider's error with several lines keeps them apart in its card, in place of a sign for each line break. A session title that is cut in a notice ends with `…`.
- A key that you set for `session_picker_open` opens the session picker. Before, it was shown at the bottom and did nothing.
- In the overview of a workflow run and in the list of its agents, the hints at the bottom and the questions "stop run?", "restart?" and "stop agent …?" [name the keys that you bound](docs/workflows/progress-view.md). An action without a key has no hint, and a question fits into its line in a narrow window. Before, these places always named the default keys.
- When an agent's work does not fit, the message [names only who changed the file](docs/workflows/joining.md#join-the-work). Before, it could also name an agent that had only started from the work of the others.
- [`talaria workflow worktrees prune`](docs/workflows/worktrees.md#uncommitted-files-that-have-landed) also removes a folder of a swarm whose uncommitted files have all landed, once your project's `HEAD` has the joined commit. The preview names that commit and says that the uncommitted files go. A folder stays as soon as one file differs. `worktrees remove` does the same without `--force`.
- You can delete the branch of a working swarm and clean up Git's store with `git gc --prune=now`: the next work is [joined with everything that was joined before](docs/workflows/swarms.md#when-a-swarm-changes-files). Before, nothing could be joined any more. When the last folder of the run is removed, the branch with the joined work goes too if `HEAD` has it. Branches with saved work stay.
- [Remove a skill that came from the skill hub](docs/terminal-ui.md#remove-a-skill-or-a-plugin) with `x` in `/capabilities`. Talaria asks first, and says "Removed" only when Hermes no longer lists it. The same now holds for plugins.
- [Look for updates of your hub skills and plugins](docs/terminal-ui.md#update-skills-and-plugins) with `u` in `/capabilities`, and update one. When the new version of a plugin wants more rights, or its scan finds something doubtful, you see what Hermes asks and say yes once more. A skill that you changed is left as it is. Where Hermes asks nothing, the question says so.
- Search one source of the skill hub: press `s` in the Skill hub of `/capabilities` and choose it from the list of Hermes.
- The session picker says when there are more sessions than you see, and which ones you see: `Rows 5–20 of 63 · More above · More below`. This works for the sessions of Hermes, Claude Code and Codex.
- The model picker shows [which model new sessions start with](docs/terminal-ui.md#the-model-of-new-sessions): each row of the model you saved says `default`, and its details say it in a sentence. When Hermes no longer lists that model, the picker names it.
- Save your theme file, and [the next key press shows it](docs/themes.md#when-the-file-changes). A file with a mistake changes nothing and is named once. Before, you had to run `/theme reload` each time.

### Fixed

- Two installed skills with the same name can each be read and switched in `/capabilities`, and their rows say which is which.
- `r` in `/capabilities` reads the lists again after the gateway was restarted. Before, only closing and opening the screen did.
- The skill hub says how many skills Hermes has loaded, and no longer calls that number all of them. When Hermes refuses a skill and explains it, you see its reason instead of only "HTTP 422".
- You always [see that Talaria records](docs/configuration.md#voice), and `Esc` ends it. Every full-screen view shows `REC` with the time and the keys in a line at the bottom; before, only the chat showed it, and the time stood still with client voice. `Esc` ends the recording first, in every view and over every question, and nothing else happens with that press. An editor does not open during a recording, and Ctrl+Z ends it first.
- When the connection drops while Hermes records, Talaria tells Hermes to stop as soon as it is connected again. Words that still come go into your draft and are not sent by themselves.
- Client voice sends no text to a speech service when no player is set or the player is not there. Before, it paid for speech that nobody heard. After a failed player it sends nothing more until you change the setting or type `/voice read on`.
- The menu offers voice on a remote gateway when client voice may work there, and names the setting when it may not. Before, both entries were always off there.
- A recording is no longer lost when the sound card needs more than half a second to close.
- A Hyper plan that was finished while you looked at another session is there when you come back. Before, it was dropped without a word.
- A workflow run that you resume after its limit was reached stops the agents that still work in Hermes. Before, it ended and left them running, for example after the runner was killed.
- The screen part of a flight recording now holds the whole screen, so other players for asciicast files show it right too. Before, the finished text above the input area disappeared with each redraw. `talaria flight replay` and `talaria flight clip` put it back in older recordings.
- Signing out of a remote gateway now [ends the login on the gateway](docs/remote-gateways.md#what-a-sign-out-ends) too, with `talaria remote logout`, with `L` in `/hosts` and when you remove a remote. Before, it only deleted the tokens here, and a copy of them still worked. The old login also ends when you sign in again or change the address. If the gateway does not confirm it within five seconds, the tokens here are deleted all the same, and Talaria says that the login may stay valid there until it expires. Other Talaria windows that use the same sign-in lose their connection. Needs Hermes 1.1; a dashboard with the password provider can do it too.
- A sign-in to a remote gateway that has ended says so and names `talaria remote login`. Before, Talaria sometimes only said that it could not refresh the sign-in. If the gateway or its sign-in provider cannot be reached, your sign-in is kept.
- The footer of `/cron` shows the keys that you have bound under `[keys]`. Before, it always showed the default ones. Long hints, errors and notices on that screen are wrapped instead of cut.
- `talaria update` no longer stops on systems whose GitHub CLI is too old to check where a build comes from, such as Ubuntu 24.04. It checks the SHA-256 checksum, says that provenance was not checked and which GitHub CLI you need, and goes on. With `--require-attestation` it still stops.
- A workflow run that has finished no longer hangs, on rare occasions, while it closes its journal. Its result was already saved, but the process stayed behind.
- A run that was stopped by force while it saved an agent's unfinished work no longer leaves a second branch, `…-saved-2`, with the same work when you resume it. No work was ever lost by this.
- With Hermes 1.1, a background result that is answered in the same turn as your prompt is shown as a note from Hermes. Before, it looked like a message you had written.
- A card that asks for a sudo password, a secret or a vault code no longer disappears while Hermes still waits for the answer, and an answered card no longer comes back. This could happen when two requests were handled at the same moment.
- A request for a password, a secret or a vault code that comes while you switch to its session is shown when the session opens. Before, it could be missed, and Hermes waited for an answer nobody was asked for.
- Over a remote connection, a message sent right after another no longer waits for the first to be acknowledged. It arrives one network round trip sooner, for example 80 ms.
- Approving a card that asks to schedule several jobs works with Hermes 1.1, in Talaria and in an editor. Before, only "Deny" worked. The card says first how many jobs an allow saves, and names them.
- A message or a permission answer sent at the very moment an outside agent exits is now refused with "Agent process exited." Before, it could in rare cases wait forever, and no other outside agent could be used until Talaria was restarted.
- With Talaria as the agent of an editor, an approval or a question that comes while a session is being opened or loaded now reaches the editor. Before, it could be lost, and Hermes waited until its own time limit.
- While Talaria shows "reconnecting…" it no longer keeps a processor core busy. The same could happen with a status command set and no session open.
- After a steer, Talaria no longer promises that the agent reads it only after its next tool call. With Hermes 1.1 and a running goal, the agent can read it sooner, and the goal pauses until `/goal resume`.
- An outside agent that stops reading what Talaria sends no longer holds up the other outside agents. After a minute its row says that a message is waiting, and you can cancel the turn.
- When the connection drops during `talaria -p`, Hermes 1.1 stops the turn. Talaria now says so on standard error, prints the text that had arrived and exits 1. Before, it exited 130, as if you had pressed Ctrl+C.
- Three settings offer the choices Hermes 1.1 has, and a tool server that Hermes will not change says why.
- When an editor loads a session in which Hermes already waits for an approval or an answer, the editor now asks it. It also does so when events were lost on the way, for instance after a dropped connection. An editor that cannot show questions gets a notice instead.
- The workflow view no longer freezes the terminal when subagents name each other as parents and a fold or a filter hides the selected one. The selection moves to their agent, or to the nearest row above it that is still shown.
- Text you type while an approval is being sent is no longer lost. It goes to the message box. Enter and Esc still do nothing until Hermes has the answer, and so do digits and spaces until you have begun a text. After that, the first Enter on such a text only tells you that it was not sent, as it may be a password for a card that is still to come; press Enter again to send it.
- Agents in a workflow start in the order the script asks for them when they have to wait for a free place. Now and then a later agent took the place of an earlier one.
- When a paused workflow goes on, its waiting agents start in the order the script asked for them. Now and then a later one could take the place of an earlier one.
- `talaria configure --dry-run` always ends at the first Ctrl+C. Before, an interrupt could be missed while the reply was coming in.
- A workflow run that was killed at the moment when the folder for an agent was being made can be resumed. Before, that agent failed in every resume because its folder "was lost".
- When a workflow run has used up its budget, its output ends with the command that goes on with it, and says where to read what its swarm found so far. Before, it could end with `Result:` and `null`.
- `talaria workflow run` names the estimated cost it prints. When no tier had a price, the line was only the word `unknown`.
- `talaria workflow worktrees prune` and `remove` keep a worktree with work that `git status` does not show, and say what it is: files in the folder of a submodule, files Git was told to overlook, another repository inside the folder, a ref only this worktree has, or a merge or rebase that is not finished. Before, they deleted it without a word. They also keep a worktree in which Git cannot read everything. Commits that no branch holds are named when their worktree goes, and `--force` names everything of this kind that it deletes. When the folder is gone or was moved away, they look at what Git still has of it: a commit that no branch holds or a staged file keeps the worktree and is named.
- When `talaria workflow worktrees prune` is interrupted while it deletes a folder, the next `prune` or `remove` first restores what is missing in it. Before, the missing files looked like files that the agent had deleted, and `talaria workflow join` could take them over. A folder that cannot be put back is named with the reason, also by `remove`, which used to say that it had removed it.
- The command in the run view that lets a stopped run go on also works for a run that is not in the usual runs folder: it then has `--runs-dir`. Before, it did not find the run.
- When an agent has switched its folder to another branch, or to none, a resumed workflow run says so, and gives the command that goes back. Before, it said only that the folder was not the run's. A run that waits for your answer is now described that way by `talaria workflow join` and `talaria workflow worktrees remove`, with what to do.
- A workflow run that is killed at the moment it ends keeps its result. Before, in rare cases, the run counted as finished and `talaria workflow result` had nothing to show. Now `talaria workflow resume` finishes it, and no agent is asked again.
- The session you have in front stays in the fleet list while it works and when it comes to rest, also when no session list from Hermes has named it yet. Before, it could disappear until a list named it.
- In the form for a new tool server, Tab and Shift+Tab move between the fields, as the line below it says. Before, they did nothing.
- `/mcp` no longer shows an empty Catalogue tab. Hermes 1.1 has no catalogue of tool servers; with an older Hermes that has one, the tab is there.
- For a tool server with both an `include` and an `exclude` list, `/mcp` says that Hermes uses `include` alone. Before, it showed both as if both counted.
- The lines and messages of `/mcp` name the keys that you set under `[keys]`, and leave out an action without a key. Before, they always named the default keys.
- Talaria starts also when the disk with your theme files does not answer. After two seconds it shows its default look, and it uses your theme as soon as the disk answers. Before, the screen stayed empty.
- `talaria workflow raise` and `talaria workflow step` show their question before they wait for the answer. Before, a terminal showed it only after you had typed one. With a revision that no longer fits, they say line by line how it stands now, and no longer in one line with `\n` in it.
- The approval of a swarm says when a model that it lists is marked as having no tools, or does not have the effort that you chose. Before, nothing said so.

### Changed

- A workflow runs up to [ten agents at once](docs/workflows/staffing.md) instead of five if your `staffing.toml` does not say otherwise, and a swarm can have up to 20 instead of 16. A new swarm still starts with four. If a provider allows you fewer requests at a time, set `max_in_flight` for it.
- A workflow or swarm with many agents starts them [three at a time](docs/workflows/staffing.md) instead of all in the same instant. With ten agents, half of them have their first answer after 2.2 seconds instead of 3.3, and while they start Hermes answers your other windows about four times faster.
- When several agents add text at the same place of a file, such as an entry in a changelog or a test at the end of a file, joining their work [keeps all of it](docs/workflows/joining.md#text-that-several-agents-added-at-one-place) and says so. Before, only the first agent's work went in and the rest was set aside. In documents it always does that, and in programs when your check passes with it. If the check fails, such places count as conflicts as before, and the check runs once more. This is for `talaria workflow join` and the end of a Hyper run; work that starts from the work of others has it in documents only. Where a line was changed or removed, it stays a conflict.
- Talaria is now tested against Hermes v1.1.1. The oldest supported release stays v0.23.0. On Hermes 1.1 the notices about unknown events are gone, a Talaria without an open session no longer counts as a person at the computer, and the question before an MCP reload fits the keys the card takes.
- When a workflow run ends, Talaria now saves the uncommitted files of every isolated agent to a `-saved` branch, also when the agent finished. New build output such as `__pycache__` or `node_modules` is left out, and a worktree that holds nothing else gets no branch. The run's output names every other new or changed file, or its folder, that the save does not hold.
- [Privacy and data](docs/privacy.md#voice-when-talaria-listens-and-where-the-sound-goes) says in one place when Talaria listens, where the sound goes and what a spoken word can do. The [guide to client voice](docs/configuration.md#client-voice) says how it works with a remote gateway, and no longer lists 13 settings that did nothing.
- The picker in [`/models`](docs/model-roles.md#keys) looks and works like the model picker of a session, with details and with a line that says when rows are hidden. Esc goes back from the models to the providers first; before, it closed the picker. Its bottom lines name the keys that you set.

## [0.9.8] - 2026-12-14

See the [release notes](https://github.com/infiquetra/talaria/blob/v0.9.8/docs/release-notes/v0.9.8.md).

### Added

- Run `talaria update` to check for new releases and install verified archives with checksum, attestation and staged version verification, or delegate Homebrew upgrades cleanly (#935, #946).
- Run `talaria config check` for a read-only local settings check. Broken configuration files fail safely with recovery guidance instead of aborting startup (#844, #937).
- Review and remove saved approval rules from `/permissions rules` with recheck-before-write protection and read-back verification (#842, #941).
- Run `talaria flight report` to preview and save a scrubbed local bug report bundle (#879, #947).
- Search and page Hermes sessions directly in the session picker (#861, #940).
- Triage waiting background fleet requests oldest first with fresh-input guards (#881, #945) and open the fleet list with `Alt+L` showing the attention key (#858, #950).
- Identify CLI JSON report formats consistently and document command exit codes (#877, #951).
- Document the Hermes v1.0.0 remote listener study (#900, #936).

### Changed

- Keep `Up` reserved for composer history and move queue selection to `Alt+Up` and steering to `Alt+K`, with visible active keys, history position and Enter feedback (#872, #939).
- Stopping the foreground turn holds queued prompts safely across compatible gateways and shows how to resume held prompts (#873, #944).
- Fit prompt hints, slash commands and model details to narrow panes at grapheme boundaries (#874, #938).
- Expand `talaria doctor` to check model readiness, MCP servers and local settings, including offline recovery and flight mode status (#876, #942).
- Offer focused recovery keys for failed turns and record five distinct error kinds (#848, #943).
- Show switch progress and summarize branch history when branching or forking sessions (#865, #948).
- Show compact tool receipts with call-time relative paths and one-line refusal reasons (#850, #949).
- Align live smoke queue and doctor checks and wait for process readiness (#952).

### Removed

- None.

## [0.9.7] - 2026-12-12

See the [release notes](https://github.com/infiquetra/talaria/blob/v0.9.7/docs/release-notes/v0.9.7.md).

### Added

- Run `talaria setup` to install Hermes, use an existing local installation or pair a remote gateway. Talaria saves the target under `[hermes]`. Use `talaria setup --check` to check the active target without changing files (#826).
- Tool receipts show why Hermes approved a command when it supplies a reason. Use `/permissions log` to review decisions and mode changes in the current session (#840).
- Hivecode estimates tokens and cost per assignment and for the whole plan. Rerun one assignment and its dependents after Talaria verifies the inputs and outputs of the work you want to reuse (#915).
- Editors can use `talaria acp serve` to connect to Hermes over standard input and output using the Agent Client Protocol (#913).
- Use `talaria flight fork` to try a different continuation, `talaria flight diff` to see where recordings diverge and `talaria flight to-eval` to export evaluation cases (#914).
- Supporting terminals can mark inline turns with Operating System Command 133 (`OSC 133`) and show progress in the tab with `OSC 9;4`. Talaria skips paste burst detection when the terminal confirms both keyboard disambiguation (`CSI u`) and bracketed paste (#912).
- Herdr seats publish a private status file with pending choices. Talaria recognizes complete `hc send` envelopes pasted into an empty composer, shows the sender and respects slash command confirmations (#911).
- A daily Homebrew installation check on macOS and Linux flags a tap that still serves the previous release after 24 hours (#897).

### Changed

- Talaria uses the Hermes v1.0.0 contract and connection handshake. It preserves drafts when Hermes reclaims a session, lets you resume a held queue and handles remote file mentions. Dropping a regular file now works when Hermes stores the upload in a protected directory (#839, #916, #933).
- The Adaptive Startup Cockpit replaces the static opening screen. It shows the gateway, model, working folder and relevant commands, and shrinks to fit smaller terminals (#827).
- Approval cards spell out how long a grant lasts. Permanent grants use warning colors and never start selected (#841).
- Recording, inspection and cleanup now use the configured `flight.dir` and retention limits (#903).
- The guides correct installation, keybinding and gateway details. A new report explains what recorded sessions can tell us about interactive failures (#859, #878).
- Updated the Rust serialization library `serde` to 1.0.230 (#932).

### Removed

- `talaria herdr panes` no longer polls Herdr. Use `hc ls --json` to list terminals and the private seat file to inspect pending choices (#911).

## [0.9.5] - 2026-11-29

See the [release notes](https://github.com/infiquetra/talaria/blob/v0.9.5/docs/release-notes/v0.9.5.md).

### Added

- Talaria records local flights by default, including redacted input, screen snapshots and transport events. Choose metadata-only recording or turn it off in configuration (#783).
- Use `talaria flight` to find a failed turn, inspect the events around it, export a trace or turn a recording into a regression fixture (#782).

### Changed

- On Unix, Talaria gives a running status command and its helpers time to clean up before forcing them to stop (#612).

### Removed

- Recorded non-loopback WebSocket URLs omit the original path, which can contain bearer credentials (#612).

## [0.9.4] — 2026-11-28

Talaria 0.9.4 adds fleet, rewind, pager, status-line and theme features, and
fixes several terminal, session and goal defects.

See the [release notes](https://github.com/infiquetra/talaria/blob/v0.9.4/docs/release-notes/v0.9.4.md).

### Added

- Sub-agent and background-process counts in the fleet peek (#591).
- Fork from a chosen prompt in the rewind picker (#594).
- A usage-limit card on a refused turn (#595).
- A copy key in the transcript pager (#596).
- A status-line field for the agent's working folder (#604).
- Say when a configuration change needs a restart (#605).
- A command that scaffolds a theme file (#606).

### Changed

- Two Talaria processes on one remote gateway stay signed in (#593).
- A theme chosen with /theme use persists across launches (#597).
- A grow larger than the scrollback leaves stale live-view rows on screen (#598).
- A failed Ultracode command can replace a draft typed while it was running (#599).
- A failed skin restore can leave an unknown skin saved (#601).
- A goal first seen already finished gives no completion notice (#602).
- A partial reply is lost when a credential fails mid-stream (#603).
- One-shot talaria fleet list --json leaves outcome null for completed --bg sessions (#710).

### Removed

- Remove old Herdr support from Talaria: the old state reporter and the Herdr-pane fleet backend (#592).

## [0.9.3] — 2026-11-28

Talaria 0.9.3 is the stable release of the workflow recovery, terminal
usability, themes, and security changes staged in [0.9.2]. It also fixes
session search when the picker is still connecting.

See the [release notes](https://github.com/infiquetra/talaria/blob/v0.9.3/docs/release-notes/v0.9.3.md).

### Added

- Stable macOS and Linux packages for the workflow commands and 15 built-in
  themes described under [0.9.2].

### Changed

- Session search stays editable when the picker's connection to Hermes finishes
  in the background. You can keep typing after interrupting the current turn.

### Removed

- None.

## [0.9.2] — 2026-11-28

Talaria 0.9.2 brings the workflow recovery changes from the two prereleases
together with terminal usability, theme and input handling fixes.
The tag was created before the picker fix. Its binary release was cancelled.

See the [release notes](https://github.com/infiquetra/talaria/blob/v0.9.2/docs/release-notes/v0.9.2.md).

### Added

- `talaria doctor`, a one-time notice at session start and the start of `talaria workflow run` now
  warn when the profile's Hermes configuration has `compression.in_place` set to false (workflow
  agents cannot compress their conversations and will overflow) or `agent.max_turns` set to a
  number (sessions stop after that many steps). Each warning names the setting and what to change.
- A workflow agent whose conversation overflows its context is started again in a fresh session
  with its working folder intact, at most three times per agent. Each restart shows in the run
  output and on the agent's row. It does not restart while something else is still running on that
  agent's session.
- A workflow run now ends `completed_with_failures` when its script finished but at least one
  agent failed. The failed agents, with reasons, come before the result in the text and JSON
  output and above the rows in the workflow view. `workflow resume` replays the stored result as
  for a completed run.
- An agent that Hermes stopped at a step cap is marked "cut short" and its reply is kept. Scripts
  can see the mark through a `cutShort()` function and a hidden `cutShort` property on object and
  array replies.
- The run result lists agent working folders that still hold uncommitted changes, and any work
  found on an agent's session that the run did not start.
- Each running agent's row in the workflow view shows its current step.
- `talaria workflow run` warns when its working folder is not inside a git repository, and an
  isolated agent's first message names its working folder.
- `talaria workflow check <script>` checks a workflow script before a run: its header, its syntax
  with line and column, and what the engine would refuse, by running it against stand-in agents.
  It contacts no gateway and spends nothing.
- `talaria workflow worktrees list` shows the worktrees and branches runs have kept, and `talaria
  workflow worktrees remove <run>` removes them. Without `--force` it removes only what holds
  nothing and only for a run that has finished; `--dry-run` shows what would happen.
- When the open session belongs to a workflow agent, a line above the composer names the agent,
  its state and its run, and the first prompt into it asks for a second submit.
- `talaria workflow run --json` ends with one short plain line after the result: the run, the
  outcome, the spend and the command that prints the result again.
- Every `talaria workflow` subcommand has a description in `--help`.
- `/hivecode reinstall` and the first-time install also install any built-in workflow that is
  missing, and `talaria workflow roster` warns when none is installed.
- In a workflow agent's session opened from the workflow view, Left arrow on an empty composer
  returns to the session you came from with the run view open again (`workflow_agent_back`).
- While a workflow run is running, the Workflow line above the composer shows a spinner and the
  time since the run started.

- A workflow agent that someone stops is no longer failed at once. Unless Talaria's runner
  sent the stop itself (stopping the run, or the budget running out), the run waits for you with no time limit and prints the choices: `fail`,
  `rerun`, `abort`, or the new `use-reply`, which takes the agent's next reply in its own Hermes
  session (for example after you type "continue" there) as its result.
- `talaria workflow restart <run> <agent>` (or `--all-failed`) asks for failed agents to run again;
  `talaria workflow resume <run>` then runs them and keeps finished agents without paying twice.
  `talaria workflow result <run>` prints a finished run's stored result without running or
  spending anything, and with `--agent <agent>` one finished agent's kept value. The closing
  line of a run now points at it.
- When an agent working in its own worktree is cut short, fails or is stopped with uncommitted
  changes, Talaria saves them to a branch and names the branch in the result. The worktree is not
  changed. For agents without a worktree, the result lists the folder they ran in:
  anything they changed is already there, and nothing was saved.
- The closing line of `workflow run --json` and the rows of `workflow list` show what a run left
  behind: failed agents, agents cut short, uncommitted edits, declared phases that never started,
  and the script's own status. Failed agents, cut-short agents and uncommitted edits are marked
  `Attention:`; the script's status and the phases that did not start are stated as facts.
- `talaria workflow lessons` and `talaria workflow lessons add --run <run> <text>` keep a notes
  file agents can read and add to, since agents do not edit the workflow skill. The listing shows
  the newest 50 entries; `--all` shows every entry.
- `talaria workflow check` warns when a script sets `maxTurns`, and reports which phases its trial
  run reached instead of listing every declared phase.
- A run's manifest records the commit of the Talaria build that wrote it.
- The appearance picker can preview and save a choice per profile. Talaria
  ships 15 built-in themes, including Homebrew, Catppuccin and Solarized.
- Contextual keyboard help shows the actions available in the current view or prompt.

### Changed

- Talaria no longer treats a newer Hermes gateway as a problem. `talaria doctor` shows one plain
  line, for example "Hermes 0.23.3; this Talaria was tested against v0.23.1", and its overall result
  is unchanged by the gateway's version. The connect notice for a gateway newer than the tested
  release is gone. A gateway older than the oldest tested release still gets one plain note that
  some features may be missing, as a warning instead of a failure.
- `talaria --version` reports "hermes: tested against v0.23.1 (3b421578)" instead of a pin and a
  supported range. The doctor JSON keeps its `hermes_tag` and `hermes_commit` fields.
- The weekly contract drift workflow reports in its run summary and no longer turns the run red
  because a newer Hermes release changes the contract.
- Workflow agents run with no step cap unless the script sets `maxTurns`. Before, a step cap in
  the profile's Hermes configuration applied to every agent.
- The `talaria-workflows` skill text changed: how to start a brand-new project, staying in an
  agent's own working folder, waiting once on a run, the commands Hermes refuses in unattended
  agents, basing a cost estimate on past runs, and reporting failed agents. An installed copy
  reads as changed until `/hivecode reinstall`.
- File tool headers keep the file name: a long path is shortened in the middle, and the line
  counts say "partial" when Hermes cut the preview.
- The workflow token budget and every token total leave cache reads out and report them as their
  own number (`cache_read_tokens`; "N tokens + M cache reads" in text). `spend.tokens` and
  `tokens_spent` change meaning with this. A turn whose cache reads are unknown is counted in
  full, and the output says so.
- A run's status reads "completed with failures" in words in text output, and `workflow run` and
  `workflow resume` exit 5 for that outcome instead of 0. The result is still printed.
- `workflow worktrees remove` deletes an ignored build folder only after a marker on disk confirms
  what it is; a folder that only has the name keeps the worktree, with the reason.
- The notice about locking the installed skill also shows the command to type in a session.
- The interrupt key (Esc) must be pressed twice within 2 seconds to interrupt a running turn; the
  working row says so. Holding the key does not count as a second press. Ctrl+C still interrupts
  at once.
- The background process line for a workflow run is not drawn when the Workflow line already shows
  that run; otherwise it is named after the workflow command and shows a readable event instead of
  raw JSON.

- The stop-agent key (`x`) in the workflow view asks for confirmation, like restart and stop-run.
- A stopped agent's reason names who sent the stop when Talaria knows, says otherwise that
  Talaria's runner did not send it, and says that it was a stop and not a timeout. It used to read "stopped in Hermes (outcome 'interrupted')".
- `talaria workflow worktrees remove` now clears a clean worktree whose agent switched to its own
  branch, once the source checkout contains that work. It deletes only merged branches and never a
  branch that existed before the run. Its closing text names the real reasons folders were kept.
- "Money unknown" now says why: Hermes reported no cost and no turn could be priced, or, for a
  stored run, that only costs Hermes reported are kept. It no longer suggests that setting tiers
  would produce a price.
- The workflow skill tells agents to leave `maxTurns` out, to give every field a script branches
  on a fixed list of allowed words, to estimate from tokens without cache reads, to look at
  leftover edits and ask again before a follow-up run, and that a stopped agent is not a provider
  limit.

### Removed

- The daily `Hermes sync` workflow, which opened an issue and a branch for every Hermes release.
  Talaria does not follow Hermes releases automatically; the contract is regenerated by hand when
  Talaria is next tested against a newer one.

### Fixed

- Terminal menus clear the cells behind them, long rows wrap, and narrow views
  keep the active model or explain what went out of view. Search and page
  navigation work consistently across the slash menu.
- Interrupting a turn from an overlay preserves the active field. Answering a
  prompt or interrupting a turn stays scoped to the session that owns it.
- Pasted credential paths are kept out of attachments. Workflow file readers
  reject oversized or unexpected inputs, and worktree recovery avoids running
  repository-provided Git hooks or filters.
- Resuming a stopped workflow run now runs again the agents whose turn the stop interrupted.
  Before, the resume marked them failed and they ran only on a second resume. This is also the
  recovery after a Hermes gateway restart ends a foreground run.
- Left arrow now goes back from a workflow agent's session to the session you came from. It
  never worked against a real gateway: Talaria did not remember the session, because Hermes
  gives a session the same runtime and stored id.
- A failed workflow agent now shows the reason Hermes gave. Before, the reason was dropped and the
  run said "no reason given".
- The workflow view no longer logs Hermes's `agent.step` event as an unknown event type.
- The staffing report no longer prints an empty price list when a script names its models
  directly.
- The workflow skill installs whatever the length of the Hermes folder path; its size limit is
  measured on the skill text itself.
- The `url` crate is updated to 2.5.9, which fixes a stack overflow in `Url::origin()` on nested
  `blob:` URLs (RUSTSEC-2026-0592).

## [0.9.1] — 2026-11-21

Talaria 0.9.1 is the packaged binary and Homebrew release of 0.9.0 after
PR #757 fixed `tools/package/package.py` `--version` validation and
`brew audit --strict`. There are no Rust runtime behavior changes from 0.9.0.
The v0.9.0 tag remains unchanged.

See the [release notes](https://github.com/infiquetra/talaria/blob/v0.9.1/docs/release-notes/v0.9.1.md)
and the [migration guide](https://github.com/infiquetra/talaria/blob/v0.9.1/docs/migrating-from-0.6.5.md).

### Added

- Prebuilt release archives and a Homebrew formula for the 0.9.0 feature set.

### Changed

- Packaging accepts the Hermes compatibility line in `talaria --version` and
  Homebrew formula tests compare the first line; final releases omit the redundant
  formula `version` declaration (#757).

### Removed

- None.

## [0.9.0] — 2026-11-20

See the [release notes](https://github.com/infiquetra/talaria/blob/v0.9.0/docs/release-notes/v0.9.0.md)
and the [migration guide](https://github.com/infiquetra/talaria/blob/v0.9.0/docs/migrating-from-0.6.5.md).

### Added

- Talaria runs on the latest Hermes release (#544).
- Talaria stays in step with Hermes (#548, #549).
- Talaria launches everywhere and its records match the code (#559, #560, #561, #562, #563, #565, #566, #646).
- Cards and commands do what they say (#569, #571, #572).
- A crew can build through Talaria workflows (#575, #576).
- No Hermes signal that needs the operator is lost (#578, #579, #580, #581, #583, #584, #585).

### Changed

- Talaria is built against Hermes v0.23.1 and needs a gateway at Hermes v0.23.0 or later.

### Removed

- None.

## [0.8.1] — 2026-11-14

Talaria 0.8.1 is a patch release on 0.8.0 that reports seat status to a Herdr terminal. See the [release notes](https://github.com/infiquetra/talaria/blob/v0.8.1/docs/release-notes/v0.8.1.md) and the [migration guide](https://github.com/infiquetra/talaria/blob/v0.8.1/docs/migrating-from-0.6.5.md).

### Added

- Talaria reports seat status when the terminal answers the startup probe. States are idle, working, blocked, done and error. Blocked can name permission, question or auth. No answer means no report, including in tmux and a plain terminal. A long turn stays working until it ends.

### Changed

- `[herdr] report_state`, default true, turns both the new records and `herdr pane report-agent` on or off. No new setting is added.

### Fixed

- Eliminate duplicate composer border lines when resizing an inline or background Herdr seat tab (#641).
- Eliminate redundant ASCII line wrapping, live-section re-wrapping, and replay JSON re-serialization during streaming (#649).
- Align release-gate smoke and live test expectations with v0.8.0 UI and live prompt formatting (#651).

### Removed

- No user-facing feature is removed in this release.

## [0.8.0] — 2026-11-05

Talaria 0.8.0 adds an optional workspace, menu bar, local themes, clearer pickers,
and client-side voice. See the [release notes](https://github.com/infiquetra/talaria/blob/v0.8.0/docs/release-notes/v0.8.0.md)
and the [migration guide](https://github.com/infiquetra/talaria/blob/v0.8.0/docs/migrating-from-0.6.5.md).

### Added

- An opt-in full-screen workspace with a right work panel, session overview, and keyboard-driven menu bar (#480, #481, #482).
- Local theme files, three built-in themes, and theme-aware colours throughout the interface (#485, #486, #487).
- An opt-in client voice backend with local capture and playback helpers, spoken summaries, and fleet-aware voice routing (#424, #426, #427, #428).

### Changed

- The model picker starts with search and a details area, and the providers dialog uses the same frame (#488, #489).
- The status bar distinguishes unsupported reasoning effort and shows when Hermes lowers the requested level (#502).
- Skills now report installed and enabled counts separately; Hub searches request up to 50 items and distinguish shown from fetched counts (#503).

### Removed

- The misleading Hub search footer that presented the returned count as if it were the full result count, and the client-imposed 20-item search limit (#503).

## [0.7.1] — 2026-11-02

Talaria 0.7.1 is a patch release on 0.7.0 that closes the three known issues listed in the 0.7.0 release notes and improves status clarity across goal tracking, model reasoning, `/skin` selection, toolset toggles, Ultracode workflow prerequisites, remote voice safety, and queued-message wait times. See the [v0.7.1 release notes](https://github.com/infiquetra/talaria/blob/v0.7.1/docs/release-notes/v0.7.1.md) and the [migration guide](https://github.com/infiquetra/talaria/blob/v0.7.1/docs/migrating-from-0.6.5.md).

### Added

- Goal completion notices in the session transcript showing the finished goal's verdict, reason, and summary when a goal stops ([#463](https://github.com/infiquetra/talaria/issues/463)).
- Waiting-time suffixes (`· waiting 27m`, `· waiting 1h02m`, with a `+` suffix when discovered from a session snapshot) on queued items after one minute in the queued-message strip above the composer ([#483](https://github.com/infiquetra/talaria/issues/483)).
- Confirmation notice on the Capabilities overlay's Toolsets tab (`new sessions; some on resume or next turn`) after toggling a toolset, plus an `Enter` detail-view hint in the footer ([#467](https://github.com/infiquetra/talaria/issues/467)).
- An inline explanation on the Ultracode screen describing why the `talaria-workflows` skill is required before running or compiling workflows ([#468](https://github.com/infiquetra/talaria/issues/468)).
- Remote-gateway guard for `/voice` and `Alt+R` that refuses voice recording and playback on remote connections with a clear local-gateway explanation ([#476](https://github.com/infiquetra/talaria/issues/476)).

### Changed

- The active goal status row now displays the running turn count (`turn 1 of N`, advancing as turns complete) instead of staying at `0/N turns` while a goal works ([#464](https://github.com/infiquetra/talaria/issues/464)).
- Model reasoning cells now carry a muted `∴ thinking` header label so the block's meaning does not depend on color alone ([#465](https://github.com/infiquetra/talaria/issues/465)).
- `/skin` and `/theme` validate the requested skin name against the Hermes gateway's available skin list before saving and list the valid skin names when a name is omitted or unknown ([#466](https://github.com/infiquetra/talaria/issues/466)).
- Continuous integration reuses isolated Rust build caches (`check-debug`, `coverage-debug`, `bench-release`) and pinned tool binaries (`cargo-llvm-cov`, `cargo-typify`) across workflow runs ([#438](https://github.com/infiquetra/talaria/issues/438), [#461](https://github.com/infiquetra/talaria/pull/461)).

### Removed

- Duplicate integration-test module targets in `talaria-tui`, keeping each shared test suite compiled once ([#432](https://github.com/infiquetra/talaria/issues/432)).
- Unchecked `/skin` persistence of unknown skin names and unguarded remote-gateway `/voice` and `Alt+R` execution ([#466](https://github.com/infiquetra/talaria/issues/466), [#476](https://github.com/infiquetra/talaria/issues/476)).

## [0.7.0] — 2026-11-02

Talaria 0.7.0 is the first release of the Rust client for Hermes. It connects to a running Hermes gateway, keeps finished output in native terminal scrollback, and brings multi-session fleet management, full Hermes configuration, and multi-model workflows into one terminal interface. See the [v0.7.0 release notes](https://github.com/infiquetra/talaria/blob/v0.7.0/docs/release-notes/v0.7.0.md) and the [migration guide](https://github.com/infiquetra/talaria/blob/v0.7.0/docs/migrating-from-0.6.5.md).

### Added

- Release archives for macOS and Linux, verified checksums and provenance, and a Homebrew tap update workflow.
- Sub-16 ms p95 keystroke echo under streaming load, zero idle frames and bytes, and resident memory under the 100 MB budget after a 2,000-cell session.
- Native terminal scrollback for finished transcript cells, with one status line and on-demand overlays for pickers, fleet views, settings, and diff review that close cleanly.
- Interactive coding sessions with streaming replies, tool-call cells, diffs, approval cards, permission and plan modes, queue and steer, file and image attachments, shell escape, slash commands, skills, checkpoints, rewind, Vim composer mode, and headless script modes.
- Per-session, per-subagent, and per-workflow-step model selection across any provider configured on the Hermes gateway without altering the gateway's global default model.
- Session attachment to the always-running Hermes session authority, including canonicalized evolved profile homes (`profiles/.gen/<name>/<generation>`), so closing and reopening Talaria resumes active turns and pending approval prompts without losing output.
- Multi-session fleet view, Kanban board, Agent Client Protocol external-agent sessions, and a unified attention queue that surfaces pending approvals and questions across local and remote gateways.
- Schema-driven Hermes configuration screens for providers, profiles, Model Context Protocol servers, skills, plugins, cron jobs, memory, and voice settings, plus a conversational configuration assistant.
- Deterministic multi-agent workflow execution and natural-language workflow compilation with parallel and pipeline stages, schema-checked outputs, cost limits, and crash-safe resume.
- Generated Hermes protocol bindings and automated contract-drift checks against both the pinned Hermes release and the latest upstream stable release.

### Changed

- Startup configuration reads `~/.talaria/config.toml` and prints explicit notices for retired 0.6.5 settings instead of silently ignoring them.
- Theme selection follows the active Hermes skin (`/skin` and `/theme`), with local light, dark, and reduced-motion overrides in `~/.talaria/config.toml`.
- Status-line commands run without a shell on a two-second timeout with a default-deny environment and accept plain text or version-2 JSON rows.

### Removed

- Removed the Python client, its tests and process records from `main`. The last Python commit is tagged `python-final`; the Rust workspace starts here.
- The old theme picker, marketplace, and Visual Studio Code importer: choose a Hermes skin instead.
- The per-profile gateway map: use the Hermes gateway's served profiles.
- Dashboard-token scraping: use the gateway's supported authentication.
- User-facing replay pacing: use recorded fixtures for development.
- The old repository-level configuration file: edit the user configuration instead.
- The old acceptance-receipt scripts: use the current release checks.

## [0.6.5] — 2026-09-16

Typed schema and env load outcomes, plus `summarize_schema_shape` for
metadata-only diagnosis. The live T3R probe found no-failure-class;
the accepted remount was not rewritten. See the
[v0.6.5 release notes](https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.5.md).

### Added

- Named transport and decode outcomes for schema and env loads. A
  placeholder names the phase and failure class instead of collapsing
  every error into a silent unlabeled state.
- `summarize_schema_shape` reports field/category counts and sorted
  top-level keys only. Non-objects raise `SettingsDecodeError`.

## [0.6.4] — 2026-09-16

Selected `/config` target loads remount that profile's schema and
Environment rows, so Stay / Discard / Save and one-shot Reveal are
reachable after a switch. See the [v0.6.4 release notes](https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.4.md).

### Fixed

- Target selection rebuilds the dynamic Hermes group subtree instead of
  updating only already-mounted row keys. New schema and secret rows
  mount; stale rows from the previous target disappear.
- Target loads use the requested `ConfigTarget` and its connection
  client. Session `current_profile` is not rewritten as a routing trick.
- Reveal stays a one-shot overlay on the remounted Environment row.
  Plaintext is not added to domain state, notices, logs, or recordings.

## [0.6.3] — 2026-09-16

Residual configuration after v0.6.2: live target switching, one-shot reveal,
gated remote composition, and product Start/Stop. See the
[v0.6.3 release notes](https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.3.md).

### Added

- Live `/config` Stay / Save / Discard target switching. Save writes and
  re-reads the old target before the selection changes; a failed Save keeps
  the edits and does not switch.
- A reachable one-shot Reveal on secret rows. The server value is shown once,
  then cleared on close or timeout, and is never added to domain state,
  notices, logs, or recordings.
- Gated connections use a separate origin policy from loopback token refresh:
  HTTPS is accepted for any host; plain HTTP is accepted only for
  `auth="gated"` plus a literal RFC1918 address. Public, hostname, CGNAT,
  link-local, multicast, and unspecified HTTP stay refused.
- Live composition hands a gated inventory row a Bearer admin bundle and a
  `GatedTicketProvider` instead of `LoopbackTokenProvider`.
- Product-owned `StartGateway` / `StopGateway` call
  `POST /api/gateway/start|stop?profile=` and poll `/api/status` for at most
  30 seconds. Wake-word RPC is not a gateway lifecycle substitute.

## [0.6.2] — 2026-09-16

Talaria-owned settings grow to the finite D12 set, writes stay surgical, and
admin HTTP bodies that carry secrets are redacted by route before they can be
recorded. See the [v0.6.2 release notes](https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.2.md).

### Added

- New Talaria-owned preferences: inspector geometry and open-at-start, diff
  side-by-side threshold, transcript timestamps, remaining named app bindings,
  composer attachment cap, and notification transcript-line control. Defaults
  match today's fixed behavior, so an older file changes nothing.
- A `[connections.<id>]` inventory (`url`, `auth`, `label`) that is not keyed
  by profile. `profiles.endpoints` remains a hand-edited compatibility alias.
  Secret material stays in the 0600 credentials file, never beside the URL.
- Generalized `save_settings` table writers: comments, CRLF, and dotted keys
  survive; unsupported inline or interior-comment shapes refuse rather than
  reformat.
- Route-aware HTTP redaction for env write/reveal, provider, vault, OAuth, and
  token/ticket exchanges. Reveal and token responses are not persisted at all.

### Changed

- Key collision and reserved-chord fallback now cover every bindable action,
  not only the inspector and interrupt chords.
- Configuration documentation names which Talaria keys apply live and which
  wait for the next session, and states that host administration is read-only
  status: no Hermes-update, local-model mutation, or gateway-migration action
  is offered.

## [0.6.1] — 2026-09-06

The first published release since v0.5.0. The `0.6.0` line below landed on `main`
but was never tagged or published, so upgrading from v0.5.0 delivers both at once.
See the [v0.6.1 release notes](https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.1.md) for the limits and the
upgrade reasons, and read the `0.6.0` section below alongside them.

### Added

- A slash-command palette that makes a large command inventory discoverable, with
  provenance taken from the catalogue's own wire-backed category rather than inferred
  from a command's name.
- File and image attachments in the composer, by slash command and by paste, with
  honest refusals for missing, unreadable, unsupported and oversize files.
- A richer Mixture of Agents presentation — progress, references, phases and
  aggregation — that falls back honestly when a session carries no rich events.
- Configuration views inside the client boundary: effective values and their sources,
  restart-required labelling, refusal of invalid input, and a live theme picker.
- A session-scoped launch directory. Talaria asks the gateway to start the session in
  the launch directory and reports honestly whether that request was adopted, rather
  than claiming an adoption that never happened.

### Fixed

- A mid-stream credential failure could silently discard assistant text you had already
  received. A non-terminal dial published the terminal status without its cause, so a
  teardown landing in that window dropped the partial reply with no notice.
- An attachment that failed to transfer did report itself — for about a third of a
  second. The reconnect that followed cleared the notice line unconditionally, erasing
  the explanation before it could be read.
- The slash-command palette drew duplicate headings when two rebuilds of the listing
  raced each other, mounting both lists into one container.
- A render tick arriving after teardown had begun raised instead of stopping quietly.

## [0.6.0] — 2026-09-04

Talaria v0.6.0 is a configurable daily-driver follow-up to v0.5.0, answering ten
manual-test findings against the v0.5 implementation. See the
[v0.6.0 release notes](https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.0.md) for the limits, the upgrade
reasons, and the findings-to-evidence map.

### Added

- **Honest gateway compatibility reporting.** `/model` and slash dispatch report what the
  connected gateway actually supports, with drift surfacing loudly instead of failing quietly.
- **Herdr-safe keyboard defaults.** Configurable `Ctrl+O` inspector chord and `Ctrl+S`
  cancel-turn default with an honest footer, safe under nested terminal capture.
- **Single-Enter picker dispatch.** Slash commands execute directly from the picker through
  the same funnel as typed input, exactly once, with picked-vs-typed parity.
- **Inspector-housed diagnostics.** Operational seam rows live in the inspector with an
  honest-empty state; the status region keeps only the actionable subset.
- **Script-driven multirow bottom bar.** Versioned script-document intake renders true-bottom
  rows with safe colors, bounds, refresh pickup without restart, and last-good fallback.
- **Marketplace theme import with explicit Reload.** Bounded `theme import` plus `/theme reload`
  that repaints the live screen, with trust-as-configured source policy.
- **Configurable appearance.** Themes resolve through sparse inheritance — shared defaults, an
  explicitly passed host terminal palette (flat chrome only; transcript, diff, and syntax stay
  Talaria-owned), per-category transcript groups, then individual overrides — with unreadable
  combinations held to the measured contrast floors instead of rendered. `TranscriptPane` can
  reclaim its left-edge offset for content width. Fifth built-in theme `homebrew`, a restrained
  green-black palette; the startup default is still Refined Default.
- **Status-script credential hardening.** Provider credentials are denied over an allowlist
  with guarded scalar handling, and gateway URLs are sanitized before display.

## [0.5.0] — 2026-09-01

Talaria v0.5.0 makes the terminal interface themeable and adds persistent bottom-of-screen
context, an inspector, and a bounded read-only view of session-reported changes. The
[v0.5.0 acceptance run](https://github.com/infiquetra/talaria/blob/python-final/docs/acceptance/2026-08-30-talaria-v0-5-0-live-acceptance-results.md) was
executed on 2026-08-31. **BLOCKED**: 43 of 43 expected checklist/tester slots are covered. The
evidence set separately contains 44 current receipts (42 item and 2 install). The one-receipt overlap
is checklist item 1 for talaria-t2, which has both an item receipt and an install receipt. Item
verdicts are 41 pass, 1 blocked, and 0 fail. Item 24 is the only blocker and is terminally
unreachable because the gateway always assigns a request identifier.

### Added

- **Four built-in themes and 58 semantic tokens.** Refined Default, Dark Green Terminal, Neutral
  Dark, and Accessible High Contrast cover the application, transcript identities, status bar,
  inspector, diff, and syntax classes. `/theme` previews without writing, `Escape` restores the
  prior theme, `Enter` selects for the process, and `/theme save [user|repository]` explicitly
  persists a selection by changing only `[theme]`.
- **A bounded Visual Studio Code theme importer.**
  `talaria theme import FILE [--name NAME] [--json]` accepts a documented allowlist of workbench
  colors and syntax scopes, reports unsupported input and Refined Default fallbacks, atomically
  replaces a deterministic user-theme JSON file, and writes nothing on malformed or empty input.
  `--json` writes one versioned machine-readable report to standard output; its fields are defined
  in the [Visual Studio Code theme import format](docs/formats/vscode-theme-import.md).
- **A configurable true-bottom status bar.** Seven reorderable/hideable segments show launch
  directory and branch, held agent/context/task state, connection, and version in one non-wrapping
  row. Fixed breakpoints shorten and drop lower-priority segments while retaining a literal
  connection glyph. `/bar` toggles segments for the process without writing configuration.
- **A right inspector from held session state.** `Ctrl+B` and `/inspector` expose Tasks, Context,
  Changed files, and Operation details. It docks from 120 columns, becomes a non-reflowing overlay
  below that width, preserves the requested state across resize, and renders honest empty sections.
- **A full-terminal, read-only diff viewer.** `/diffs` or `Enter` on an inspector file opens
  session-reported unified diff text. Side-by-side mode requires 112 columns and falls back to
  unified without losing the preference; file/hunk navigation, syntax treatment, intraline spans,
  long lines, and rendered work are bounded. No working-tree mutation path exists.
- **Configuration for the new surfaces.** `theme.name`, status-bar segment/cap rows, and
  `ui.reduced_motion` join the additive startup snapshot with visible fallback notices and no
  external-file live reload.

### Changed

- **The interface uses semantic theme colors throughout.** Six transcript groups retain literal
  labels and fixed gutters as well as their own fills, so identity does not depend on color.
  Connection, queue, approval, agent, selection, and diff states likewise keep words or glyphs.
- **Focus no longer changes screen height.** The composer changes its existing border title and
  color, and other controls use reserved gutters or fixed borders. Moving focus cannot add a row or
  move the transcript viewport.
- **The needs-you summary now feeds `task_progress`.** The queue count remains visible in the
  default bottom bar while `/needs` continues to provide the full detail.
- **Reduced motion and stable scroll are explicit policies.** `ui.reduced_motion = true` freezes
  decorative frames and makes routed scrolling immediate. Layout, status, theme, inspector, and
  streaming updates preserve an unpinned reader's held transcript anchor; `End` or `F5` follows the
  bottom again.

### Fixed

- Invalid status intervals, width caps, segment lists, and commands now produce visible startup
  notices and bounded fallbacks instead of handing bad values to the runner or silently removing
  the status-command region.

### Known limitations

- The [v0.5.0 acceptance verdict](https://github.com/infiquetra/talaria/blob/python-final/docs/acceptance/2026-08-30-talaria-v0-5-0-live-acceptance-results.md)
  is **BLOCKED** on item 24 alone. The gateway always assigns a request identifier, so the keyless
  approval state required by that item is terminally unreachable without simulation.
- The `growing-one-column-table` steady-state p99 `TranscriptPane.apply` latency exceeds its 50 ms
  ceiling. Its run-to-run spread makes it unsuitable as a release gate; the measured debt and revisit
  condition are recorded in [QUEUED.md](docs/engineering-journal/QUEUED.md#the-shipped-block-markdown-gate-misses-its-steady-state-table-apply-ceiling).
- The v0.4.0 limitations remain unchanged: no person has driven Talaria on Linux; no run has used a
  real terminal emulator; gateway compatibility checks only top-level response shapes;
  `terminal.read.respond` has no runtime evidence; and the intermittent full-suite failure remains
  under investigation.

## [0.4.0] — 2026-08-19

Talaria becomes a fleet client. One running instance now dials every
configured profile, tracks every session those gateways can see, and keeps
one queue that answers the operator's standing question: what is waiting on
me? The scope comes out of driving v0.3 across several concurrent
workstreams, where a terminal showing one session answers the wrong
question. Twelve pull requests: eight code units, a live-gateway analysis
that preceded them, a mid-turn replan that slotted the foreign-wait slice,
a closing review-and-QA pass over the whole release, and the acceptance
record. The deepest unit — the needs-you queue — took twelve adversarial
review rounds plus a bounded confirmation, and its hardest finding
corrected the project's own review rules. The unit-by-unit record is in
[the fleet-turn plan](https://github.com/infiquetra/talaria/blob/python-final/docs/plans/2026-08-16-talaria-v0-4-fleet-turn-plan.md);
the live-acceptance record is in
[the acceptance results](https://github.com/infiquetra/talaria/blob/python-final/docs/plans/2026-08-19-v0-4-live-acceptance-results.md).

### Added

- **The fleet.** `build_live_app` assembles a `ConnectionSet` — one
  connection per configured profile endpoint, plus the credential file's
  own gateway — and hands it to the app as frame source, ensurer and
  fleet. Each connection carries its own credential, correlator, epoch,
  reconnect schedule and probe state, and every frame is routed by the
  connection it crossed. Failure is per connection: one gateway down never
  stalls another's dial or frame flow.
- **A registry of every session the fleet can see.** A background event
  updates its own row instead of being discarded, an event from an unknown
  session creates one, and the focused transcript does not move. Rows
  seeded from the roster enter never-observed — named as such, never faked
  as idle or aged zero — and ages render as "waiting at least the observed
  span" rather than inventing a start. A row is retired only when both
  roster sweeps of the same epoch omit it and it is not focused, queued or
  holding an in-flight answer. A 256-row per-connection bound evicts
  oldest-first among unprotected rows, and the eviction is named on a
  visible notice, never a silent drop.
- **The needs-you queue.** Every outstanding human-facing blocking prompt
  from every registry session becomes one typed item in one flat,
  wait-age-ordered queue — fed by events where Talaria drives and by polls
  where it does not, with one identity per wait so attaching mid-wait
  never doubles an item. The queue is derived on every read, never stored,
  so an expiry removes the prompt and its item in the same reduction. An
  item the queue declines to carry is named on its row; an empty queue on
  a fleet that could not be fully asked says so instead of saying "none".
- **One reserved summary row, and `/needs`.** The summary occupies a
  single screen row reserved from first mount and cannot grow; it names
  the count, then the oldest item's source, age and session. `/needs`
  opens a drill-down that navigates across connections and answers
  approvals inline through the same function the prompt card uses.
  Answering is a descent into named choices — never an empty choice,
  because the gateway reads any resolved non-deny answer, an empty one
  included, as approved.
- **Foreign waits reach the queue.** A session someone else owns, waiting
  on an approval on a gateway Talaria is merely connected to, appears —
  fed by a per-connection `approval.pending` poll on a wall-clock cadence
  with change-hint coalescing. On a gateway that does not register the
  method, the queue names the disabled feature rather than going silent.
- **Confirm before steal.** Moving focus to a session another live client
  is driving asks first, in a dedicated two-row modal rather than the
  picker — the picker gives every printable key to its filter, and a
  stray keystroke must not answer a question about taking somebody's
  session. The confirmation fires only for a row the latest roster sweep
  saw live elsewhere; everything else resumes dialog-free.
- **Seam probes, per connection.** Startup asks each gateway what its
  install can do, and absence is proved rather than inferred: a
  method-not-found on a parameterized call is re-asked bare, and only a
  second refusal claims absence. Every named absence names the feature it
  turns off. `approval.pending` is probed with no session id at all, so
  the probe can never warm a session's agent build.
- **Fleet recording and replay.** A multi-connection `--record` run writes
  a version-2 frame log — its connections in the header, a profile on
  every frame — and the reader stops on a version it does not know rather
  than misreading it. Replay reproduces registry, queue and focused
  projection deterministically, ages included, and the validation gate
  gains seven fleet checkpoints at two speeds. A single-connection
  recording stays byte-identical version 1.
- **Per-profile credentials.** A named profile resolves its own
  `[profiles.<name>].token` and nothing else, and
  `refresh-credential --profile <name>` writes it. Two profiles whose
  endpoints parse equal
  share a connection only when their tokens are byte-identical; otherwise
  the launch refuses loudly and names both.

### Changed

- **`/profiles` ensures instead of drop-switching.** Selecting a profile
  brings its connection up and makes it the home for the next create or
  resume, leaving every other socket alone. Since v0.1 it had dialed the
  selected gateway in place of the current one.
- **Stale is named with its span.** Every derived value renders stale-since
  with its source and age. Ages come from the frame clock and freeze when
  frames stop rather than drifting with the wall clock, and an item whose
  connection broke reports its age as a floor measured to the break, with
  the blind span named separately.

### Fixed

- **`refresh-credential` verifies its edit instead of trusting its
  scanner.** Adversarial review found four distinct ways a line-wise TOML
  editor misreads structure — a table header carrying a trailing comment,
  an array-of-tables header, a quoted key containing a bracket, and a
  header-shaped line inside a multi-line string — each able to destroy one
  profile's token or leave a stale one authoritative while the command
  reported success. The guarantee is now a verification gate: parse the
  document before and after, require the result to equal the original with
  exactly one key set, and otherwise refuse with the file untouched. Two
  exotic shapes the old writer handled are now refused by design — a
  refusal that names the problem is a strictly better failure than a
  silent write.

## [0.3.0] — 2026-08-13

Talaria confirms what it just did. The release comes out of driving v0.2 by
hand and finding that four defects which looked unrelated were all the same
problem: a keypress that did nothing looked exactly like a keypress that
worked. Alongside that, the composer gains the two conventions every
comparable interface already has — history on `Up`, and a slash-command
palette. Nine units; two shipped clean, three needed one repair round, and
four needed a further round after an independent check found the first
report had claimed more than the work delivered. The session-by-session
record is in [the decision register](https://github.com/infiquetra/talaria/blob/python-final/docs/plans/2026-08-11-v0-3-decision-log.md).

### Added

- **`Up` recalls what you sent.** An in-memory composer history bounded at
  100 entries. `Down` walks back toward the newest and then restores the
  draft you were part-way through typing, caret at the end. A multi-line
  draft recalls only at the caret boundary you are moving through, so
  editing a paragraph still works. Slash commands and lines the gateway
  failed to deliver are held; empty lines and refused submissions are not.
  Never written to disk.
- **`/` opens a filterable command palette** over Talaria's own eight
  commands and the gateway's, Talaria's first. Filtering is by prefix,
  case-insensitively. `Up` and `Down` move the selection and scroll it into
  view, `Enter` inserts the canonical name with a trailing space and sends
  nothing, `Escape` closes it and keeps what you typed, and moving the caret
  closes it too. `F3` still browses the whole list.
- **An outstanding prompt card takes the caret by itself** when the composer
  is empty, so the answerable thing is where your hands already are. The
  first card of a batch takes focus; a later card in the same batch does not
  steal it from the one you are answering.
- **A resumed session names itself on arrival**, by its durable id, placed so
  it survives the transcript clear and introduces the history it precedes. A
  reply carrying no durable id names the runtime id and says so.
- **Four silent keypresses now confirm themselves** on the composer notice,
  each at the site of its silence — re-following when already at the bottom
  among them.
- **Typing where text cannot go says typing is paused**, names the region,
  and leads with the way back so the sentence survives 80 columns. Latched
  per focus-hold, cleared when the caret leaves the region. The keystroke is
  still discarded; the silence is what changed.
- **`/agents`** — a slash primary for the sub-agent rows, which had only a
  function key before.

### Changed

- **Every action the desktop can eat has a non-function-key primary.**
  `ctrl+g` toggles sub-agent rows, `ctrl+c` interrupts, `end` re-follows the
  newest line. `F2`, `F4` and `F5` remain as aliases where the desktop
  delivers them; `F3`, `F6` and `F7` remain beside their slash primaries;
  `F8`, `F9` and `F10` stay primary for replay pacing. The help footer is
  scoped to the running mode, so a live session no longer advertises replay
  keys.
- **The fallback banner reports what is hidden, not what is retained.** It
  printed a retained line count under the word "clipped" — a number a reader
  takes as a loss, visibly falling as more was hidden. It now names the
  hidden count and the total in one clause, at a named scope, so the banner
  and the condensed marker count the same quantity.
- **An unknown gateway event announces once per type, per connection**, with
  repeats counted rather than reprinted, and an unknown event belonging to a
  background session no longer writes into the foreground transcript.

### Removed

- **`F1`'s jump to the newest unanswered prompt**, with its action and
  constants. The card owns focus now, so the jump has no job. On macOS the
  key never reached Talaria at all: the desktop ate it, and an eaten key
  sends no bytes, so the program could not report the loss.
- **The caret status row**, with its slot, its CSS and the walk that fed it.
  It named where the caret was — unreadably in the one case that mattered,
  redundantly everywhere else. The discard notice above covers the case the
  row existed for.

### Fixed

- **`F4`'s published description was missing its destructive half, and this
  corrects it forward.** Both [the v0.2.0 release notes](https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.2.0.md)
  and the v0.2.0 entry below say `F4` "sweeps the answerable set" and stop
  there. What `F4` is actually bound to is `interrupt` — it **cancels the
  in-flight turn**, and only _then_, and only when the gateway confirms the
  cancellation, does it decline that turn's outstanding prompts. An interrupt
  whose outcome is unknown declines nothing, deliberately, because the turn may
  still be alive.

  So the omitted half is the one that destroys work, and a reader who pressed
  `F4` expecting a sweep would have stopped their own turn. **The shipped v0.2.0
  notes are left as they were published** — a released artifact says what it
  said — and this entry is the correction of record.

## [0.2.0] — 2026-08-10

The interface becomes answerable, `--resume` means what it says, and the
transcript renders real markdown. Two legs, each merged behind its own
measured gate: the answerability spine (41 external-review findings fixed,
every fix pinned by a revert-checked test) and the block-markdown build
(a 24-of-24 full-scale replay gate, its figures published in
[the gate results](docs/analysis/2026-08-09-block-markdown-gate-results.md)).

### Added

- **Answerable prompts.** `F1` jumps to the newest unanswered prompt
  (modal-aware), every prompt kind carries its own hint line and focus tint,
  `Escape` declines per kind — an approval sends an explicit `deny`, because
  the gateway treats any resolved non-deny choice, an empty one included, as
  approved — and `F4` sweeps the answerable set. Typed text survives a
  refused decline.
- **A caret slot** — a dedicated status-region row that always names where
  the caret went, geometry-invariant across states.
- **`--resume` renders history.** A resumed session's prior conversation is
  decoded and on screen, content-preserving: a row the decoder cannot read
  surfaces as unreadable rather than vanishing, and history the gateway
  withheld is named, counted where possible, never silently blank.
- **`/sessions`** — a picker over the gateway's sessions; selecting one
  switches the running interface to it, with the outgoing session's
  transcript cleanly replaced, not merged.
- **Block-level markdown.** A committed assistant or reasoning entry renders
  as a real markdown document — headings, fenced code, lists, tables, block
  quotes — while both in-flight streams render progressively in their own
  live documents at the same 50 ms cadence as before. Every other kind keeps
  line rendering, now with per-kind visual differentiation. Degenerate
  content (a 100,000-character line, a 601-column table, a 10,000-line
  fence) falls back to bounded, clipped line rendering behind a one-row
  banner instead of stalling the interface.

### Changed

- **v0.1's "markdown presentation is out of scope" rule (R6) is amended**:
  presentation is now in scope; the guarantee that content is never dropped
  is unchanged and still pinned by the same projection test.
- **The bounded-rendering claim is restated** for a block-rendering pane:
  [ADR-0006](platform-specs/04-architecture/adrs/0006-block-rendering-is-bounded-by-work-and-height.md)
  bounds rendering by work and height (two-tier widget ceilings, a
  steady-state 50 ms p99 apply-latency ceiling) in place of v0.1's
  one-line-one-widget claim, and the replay gate proves the restated claim
  at full scale — 24 checks, mid-stream ownership and progressive
  reachability included.
- **A profile-carrying 404 is disambiguated honestly** — a bare probe that
  refuses redirects and never lets the credential leave the origin — instead
  of being read optimistically.
- **An ambiguous approval outcome settles and latches** rather than
  restoring the card: the wire carries no request id, so a restored card
  could be a zombie no keystroke can kill; over-latching self-heals through
  gateway expiry. Recorded in the engineering journal with its revisit
  condition.

## [0.1.0] — 2026-08-08

The first release. Talaria dials a Hermes gateway it did not launch, runs a
session in a terminal interface, and can record and replay everything it saw.

**Read the limits before relying on it.** They are listed in the [release
notes](https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.1.0.md) and set out row by row in
[the v0.1 daily-driver verdict](docs/analysis/2026-08-02-v0-1-daily-driver-verdict.md).
The short version: nobody has driven the interface on Linux, and no run on
either platform has used a real terminal emulator rather than a bare
pseudo-terminal.

### Added

- **A live session.** A bare `talaria` dials the configured gateway, opens a
  session and streams turns to completion. `--session <id>` attaches to a
  specific session, `--resume` picks up the most recent one, and asking for both
  is a usage error raised before anything is dialed.
- **Sub-agent visibility.** Delegated work renders as its own rows rather than
  being flattened into the transcript. `F2` folds them, `F5` re-follows the
  newest line.
- **`/models`** — a picker over the models the connected Hermes offers. With no
  argument it opens or closes; with an index it switches the running session;
  with `<n> default` it writes that model as the connected profile's default
  instead, behind a confirmation for an expensive model.
- **`/profiles`** — a picker over the profiles the gateway knows about, showing
  each one's configured model and whether its gateway is running. Selecting one
  dials that profile's gateway. It never rewrites Hermes's own active-profile
  setting, which by Hermes's documentation would not move the session in front
  of you anyway.
- **Recording.** `--record` on a live session, or `talaria record` with no
  interface at all, writes every frame to a frame log with credentials redacted
  on the way out.
- **Replay.** `talaria replay <recording>` drives the entire interface from a
  frame log with no socket open anywhere in the process. `F8` pauses, `F9`/`F10`
  change speed. Controls that would change something on a gateway are visibly
  inert.
- **`talaria refresh-credential`** — rewrites the credential file from a running
  Hermes dashboard's session token, which the dashboard mints at start-up and
  keeps in memory. Needed again after every dashboard restart. The token is
  never printed.
- **`talaria gate`** — re-runs the framework validation gate against a recording
  and prints its measurements as JSON. Exits non-zero on a fail verdict.
- **`talaria --version`**, reporting the same string the distribution metadata
  carries.
- **A status line** driven by a configured command, and paste collapsing with
  configurable byte and line thresholds.

### Security

- A credential is never written to a frame log, a transcript export, a
  diagnostic record or a status payload, and never appears in Talaria's own
  command line or environment. The Python recorder's redaction is asserted
  equivalent to a frozen TypeScript reference implementation on every run.
- An endpoint carrying a credential in its query string, userinfo or fragment is
  **refused** rather than quietly stripped, whether it arrives on the command
  line or in `TALARIA_GATEWAY_URL`.
- The credential file is written `0600`.
- **Not fixed, and not fixable by Talaria:** a credential exported into the
  environment by your shell before Talaria starts is inherited and stays
  readable for the life of the process. Use the credential file.

### Known limitations

- No person has driven the interface on Linux. The suite runs there in
  continuous integration; nobody has used it there.
- No run on either platform has used a real terminal emulator. Every measurement
  behind the v0.1 verdict was taken against a bare pseudo-terminal.
- Gateway method compatibility is checked at the top level of each response
  only — the key set and each value's kind, not nested payloads.
- `terminal.read.respond` has no runtime evidence at all.
- The test suite fails intermittently, undiagnosed: twelve runs green in
  thirteen.

### Not published to the Python Package Index

Install from a release tag. The name `talaria` on PyPI belongs to an unrelated
content management system whose last upload was 2010-06-19, so
`uv tool install talaria` gets you that project rather than this one.

[Unreleased]: https://github.com/infiquetra/talaria/compare/v0.9.8...HEAD
[0.9.8]: https://github.com/infiquetra/talaria/releases/tag/v0.9.8
[0.9.7]: https://github.com/infiquetra/talaria/releases/tag/v0.9.7
[0.9.5]: https://github.com/infiquetra/talaria/releases/tag/v0.9.5
[0.9.4]: https://github.com/infiquetra/talaria/releases/tag/v0.9.4
[0.9.3]: https://github.com/infiquetra/talaria/releases/tag/v0.9.3
[0.9.2]: https://github.com/infiquetra/talaria/tree/v0.9.2
[0.9.1]: https://github.com/infiquetra/talaria/releases/tag/v0.9.1
[0.9.0]: https://github.com/infiquetra/talaria/releases/tag/v0.9.0
[0.8.1]: https://github.com/infiquetra/talaria/releases/tag/v0.8.1
[0.8.0]: https://github.com/infiquetra/talaria/releases/tag/v0.8.0
[0.7.1]: https://github.com/infiquetra/talaria/releases/tag/v0.7.1
[0.7.0]: https://github.com/infiquetra/talaria/releases/tag/v0.7.0
[0.6.5]: https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.5.md
[0.6.4]: https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.4.md
[0.6.3]: https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.3.md
[0.6.2]: https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.2.md
[0.6.1]: https://github.com/infiquetra/talaria/releases/tag/v0.6.1
[0.6.0]: https://github.com/infiquetra/talaria/blob/python-final/docs/releases/v0.6.0.md
[0.5.0]: https://github.com/infiquetra/talaria/releases/tag/v0.5.0
[0.4.0]: https://github.com/infiquetra/talaria/releases/tag/v0.4.0
[0.3.0]: https://github.com/infiquetra/talaria/releases/tag/v0.3.0
[0.2.0]: https://github.com/infiquetra/talaria/releases/tag/v0.2.0
[0.1.0]: https://github.com/infiquetra/talaria/releases/tag/v0.1.0
