# Say yes once for a whole session

Talaria asks before each [Hyper plan](hyper.md) and each [swarm](swarms.md) from `/swarm`. If you start many of them, you
can answer once for the session you are in. Later ones then start without a question, as long as nothing about them is
unclear. **Talaria itself never approves or starts anything without a person's yes**, and this yes is yours: only keys that
you press in this window give it.

## Give it

There are three ways:

- On the approval screen of a plan or of a swarm, press **S**. The screen asks for the [limit](#the-limit-of-a-plan), and Enter
  starts what you looked at. Nothing is selected in advance: Enter alone still approves one run.
- When a plan waits in the chat, type `yes for this session`. A limit can follow: `yes for this session 900000`. A plain `yes`
  approves one run.
- Type `/session-yes on`. Talaria lists what the yes covers and what still asks. Type it a second time within 30 seconds to
  confirm. `/session-yes on 900k` names another limit. This starts nothing, and a plan that waits for you goes on waiting.

`/session-yes` alone says how it stands: whether it is on, the limit, and the checks that you approved.

Type the words yourself. A `yes for this session` or a first `/session-yes on` that you pasted, took from the history, picked in
the command palette, took over from the grey suggestion or dictated gives nothing, and Talaria says so. The same goes for a
prompt that waits in the queue. There is no option, no setting and no variable for it, and `talaria -p`, background sessions and
editors that run Talaria as their agent can't give it.

## What starts without a question

A **plan** starts when all of this is true:

- You typed, pasted or recalled the prompt for it in this window, and Hermes names exactly that prompt for the turn that wrote it.
- The turn is finished, and nothing else runs in the session.
- The file is complete, names this session, and has not changed since Talaria read it.
- It has no [check command](hyper.md#the-work-at-the-end-on-one-branch), or one that you approved in this session: the same words,
  in the same folder.
- Its own estimate is not over your limit.
- There is no run of this plan yet, whoever started it. The same work in another file is the same plan.

A **swarm** starts when you press Ctrl+A on its screen, no row needs you, you approved its checks before in this session, and no
run was started from this charter yet.

Talaria starts the run itself. The agent does not have to do anything, and it hears only of this one plan: that you approved this
revision, which run it is, and at how many tokens it stops. It is told that the next plan needs its own approval, and it is never
told that a yes stands. If Hermes doesn't take that message, the run goes on, Talaria says that the agent may not know of it, and
nothing is put into the composer. While the run works, Talaria refuses a second start of the same plan by command.

## What still asks

In all other cases Talaria asks as before, and one line says why:

- a check command that you have not approved in this session;
- a plan from a file (`/hyper from-plan`), also after the agent changed it in the chat;
- a prompt that a model wrote (the grey suggestion) or that you dictated;
- a turn that nobody started here: a scheduled job, a message from another program, a goal that goes on by itself, the notice
  that a run has ended. When the agent writes a follow-up plan in such a turn, Talaria names it in one line, and `/hyper plan`
  opens it for your approval;
- a prompt that Hermes joined with others that waited, or that got another message while the agent worked on it;
- a plan that another window asked for, also with the same words;
- a plan that got ready while you were in another session, if the agent worked on anything else after it: that turn can have
  changed the file;
- an estimate over your limit;
- a swarm that runs already or that was started before;
- a plan that has a run already, for example because the agent typed the start command itself in the turn in which it wrote the
  plan. Your yes doesn't cover such a run. It has the limit that the agent gave it, or none. Talaria names the run, says when it
  has no limit, and says how to stop it.

Talaria waits for the plan of your last prompt only. If you send another prompt while the agent still works on a plan, the earlier
plan doesn't start and isn't shown.

These always ask, whatever you said:

- raising the limits of a swarm, moving a piece to another model, answers that a run waits for;
- resuming or restarting a run, joining work, removing folders, posting to GitHub, `/second-opinion`;
- workflow scripts and [built-in workflows](builtins.md): the agent asks for them in the chat. Talaria sees neither the script nor
  its limits before it starts;
- everything on a [remote gateway](../remote-gateways.md): Talaria can't start workflows on another machine, so it does not offer
  the yes there.

## The limit of a plan

A charter names its tokens. A plan has no field for that, so your yes comes with a number: the most tokens that each later plan may
use. When a run reaches it, it stops, as with [any other token budget](staffing.md).

Talaria proposes a number and says where it comes from: 500,000 as for a new swarm, or 100,000 for each agent of the plan you look
at, or ten times its estimate, whichever is most. An estimate counts one turn for each agent, and agents take many. Type another
number, for example `300000` or `900k`, or press Enter to take it. A lower `budget.tokens` in `staffing.toml` holds as well. To
change the limit later, run `/session-yes on <tokens>` twice.

The limit counts for each plan and not for all of them together.

## See what was started

The status line shows **session yes** as long as it is on, also in a narrow window and after `/hyper off`.

Each start leaves one notice in the conversation:

```text
Started under your yes for this session: the plan fix-parser (run 01JB2X9Q4M8Z7K3T5V6W8Y0A1C)
2 agents: small-model on provider-one · at most 500,000 tokens
Check: cargo test --workspace
The plan is …/.talaria/drafts/5d2c….plan.json
/workflows opens the run, and Shift+X stops it there.
```

The [run view](progress-view.md) says "started under your yes for this session" on its frame, and so does the run's own
`manifest.json`, under `approval_policy.session_yes`, with the revision and the limit. The run that you approved together with
the yes says it too. Only the Talaria that started the run writes that. A run that the agent or a script started is never shown as
covered by your yes.

## Take it back

Press **Alt+Y** (`session_yes_off` under [`[keys]`](../keybindings.md)) or type `/session-yes off`. Both work at once, also while a
turn runs, and the key also works over another screen.

- A plan that was about to start waits for you instead. If its start is already under way, Talaria says so. Stop it with Shift+X in
  `/workflows` once it runs.
- Runs that work go on.

## How long it holds

It is only in the memory of this window, for one session of one profile. No file has it.

| What happens | The yes |
|---|---|
| You close Talaria, or resume the session later | Off |
| `/clear`, or the copy that `/branch` makes | Off there |
| Another window with the same session | Off there. It gives its own. |
| A session that a scheduled job opened | Off, until you give it there. The next scheduled run doesn't have it. |
| You switch to another session and come back | On again when you are back. Meanwhile nothing starts under it. A plan that got ready is looked at when you return. |
| The conversation is compacted, the connection drops and comes back, or you rewind | Still on |
| You connect to another gateway | Off |

## What it can't hold back

- **A text can shape a plan.** When the agent reads a file, a web page or the output of a tool, words in it can end up in the plan
  that you asked for. Talaria can't see that. Such a text can't turn the yes on, bring in a new check, raise the limit or start a
  run in a turn that you did not ask for. If the agent reads things that you don't trust, leave the yes off.
- **Somebody else can have a say in your turn.** Another window or program on the same session can send a message into the turn that
  answers your prompt, and the agent may change the plan because of it. Hermes sends no event for that. Talaria finds the message at
  the end of the turn, because Hermes then names one more prompt, and asks. It can't see it when another window answers a question of
  the agent, or sends a message to a helper that the agent started: a plan that comes out of such a turn counts as yours and starts.
  If others can write to the session, leave the yes off.
- **A program with your account can do what you can.** It can start a run, edit the files of a run or type into your terminal. That
  is so with and without this yes.
