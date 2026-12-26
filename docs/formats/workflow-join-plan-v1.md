# Workflow join plan

`talaria workflow join --json <run-id>` prints one object on standard output. It says which
commits a finished run's agents left and what their folders hold. See
[Joining a run's work](../workflows/joining.md) for how the commits are found.

```json
{
  "format": "talaria.workflow-join-plan.v1",
  "run_id": "01JB2X9Q4M8Z7K3T5V6W8Y0A1C",
  "run_status": "completed",
  "source_checkout": "/work/project",
  "starting_commits": ["8ee27f60d82385e68b4ddf81a2287df8474c475a"],
  "commits": {"to_join": 1, "saved": 0, "on_no_branch": 0},
  "agents": [
    {
      "agent": "parser",
      "call": "5f0c…-0",
      "ending": "completed",
      "starting_commit": "8ee27f60d82385e68b4ddf81a2287df8474c475a",
      "sources": [
        {
          "use": "join",
          "saved_because": null,
          "branch": "talaria/wf/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/5f0c…-0",
          "tip": "53747948bec7455646a3ead9565a18c08356f1c2",
          "commits": [
            {"id": "53747948bec7455646a3ead9565a18c08356f1c2", "subject": "add the parser"}
          ],
          "in_starting_commits": [],
          "counted_elsewhere": 0
        }
      ],
      "on_no_branch": [],
      "maker_unknown": [],
      "from_incomplete_agents": [],
      "folder": {
        "path": "/work/runs/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/worktrees/5f0c…-0",
        "exists": true,
        "changed": [],
        "untracked": [],
        "ignored": [],
        "build_output": ["__pycache__/"],
        "not_examined": []
      },
      "problem": null
    }
  ],
  "notes": [],
  "complete": true
}
```

| Field | Meaning |
| --- | --- |
| `format` | Always `talaria.workflow-join-plan.v1`. |
| `run_id`, `run_status` | The run and how it ended: `completed`, `completed_with_failures`, `budget_exhausted`, `failed` or `aborted`. |
| `source_checkout` | The checkout the run was started from. |
| `starting_commits` | The distinct commits the agents started from, first agent first. |
| `commits` | How many distinct commits are to join, how many are saved, and how many are on no branch. |
| `agents` | One entry per agent with a worktree of its own, in the order they finished. Agents without a recorded end come last. |
| `notes` | Sentences about work or agents that no entry covers, about commits to join that a failed agent made, and about a run so old that Git may have deleted some of its commits. |
| `complete` | `false` when Git cannot tell of all the work, so that some may be missing. The agents' `problem` fields and `notes` say why. The command then exits with 1. |

In an agent's entry:

| Field | Meaning |
| --- | --- |
| `agent` | The agent's label, or `null` when it has none. Two agents can have the same label. |
| `call` | The name of the agent's worktree, unique in the run. |
| `ending` | `completed`, `cut_short`, `failed`, `stopped`, `skipped` or `unfinished`. `null` when the journal does not know the agent. |
| `starting_commit` | The commit its work began at: the one its worktree was made from or, with a `start`, the one where the work it stands on began. |
| `start` | What its worktree started with of the [work of others](../workflows/worktrees.md#start-from-the-work-of-others). Left out for an agent that did not start from any. |
| `sources` | The branches and checkouts that hold its commits. Empty when it added none. |
| `on_no_branch` | Its other commits: no branch, tag or remote branch holds them, and no agent's folder has them checked out, other than as the commit it started from. Usually older versions of commits in `sources`, but nothing checks that. |
| `maker_unknown` | The ids of its commits, in `sources` or `on_no_branch`, whose maker no agent's log shows. The agent made them in a way its log does not tell of, took them over, or had them checked out or on its branch. A commit in `from_incomplete_agents` is not repeated here. |
| `from_incomplete_agents` | The commits of a completed agent, in `sources` or `on_no_branch`, that an agent made which did not complete. One object each: the `commit`, and the label (`agent`), `call` and `ending` of the agent that made it. Its own work is built on them, or it took them over and still has them. `notes` names those to join. |
| `folder` | What its folder holds beside its commits. `untracked` and `ignored` leave out what `build_output` lists. `not_examined` names the submodules and other repositories inside it that hold files. All lists are empty when `exists` is `false` or `problem` says that the folder could not be read. |
| `problem` | What could not be read, or `null`. |

In a `start`, where empty lists other than `from` are left out:

| Field | Meaning |
| --- | --- |
| `original` | The same as `starting_commit`. |
| `stands_on` | The agents it depends on and those that they stand on, one object each: its `label`, its `call_id` with `digest` and `occurrence`, and as `incomplete` how it ended when it did not complete. |
| `from` | The names of those whose commits are in the start. |
| `merges` | The commits Talaria made to join them. They are nobody's work and stand in no source. |
| `without` | What the start does not have, one object each: the name of the `agent`, `lacks`, `why`, and the `branches` it is on. `lacks` is `does not have commits of`, `does not have uncommitted files of`, `has nothing of` for an agent that ended before it had a folder, or `may lack work of` when Talaria could not look. `lacks`, `agent` and `why` make a sentence. |

In a source:

| Field | Meaning |
| --- | --- |
| `use` | `join` for the work of an agent that completed, `saved` for work that is kept and not joined. |
| `saved_because` | `agent_did_not_complete` or `uncommitted_work` (Talaria saved it; the agent may have completed); `null` for `join`. |
| `branch` | A branch that holds `tip`, or `null` when only an agent's folder has it checked out. When only a tag or a remote branch does, it is named as `tags/…` or `remotes/…`. |
| `tip` | The newest commit. |
| `commits` | Oldest first. Each commit of the run appears once, in one source or one `on_no_branch`. |
| `in_starting_commits` | Commits of this source that another agent started from and that are not listed again: one object for each such `starting_commit`, with the number of `commits` it holds. |
| `counted_elsewhere` | How many more commits this source has that are listed, or counted in a starting commit, under another source. |

Control and formatting characters in names and subjects are written as `\u` escapes, so the
line is safe to print. A name that is not UTF-8 is shown with replacement characters.

Errors go to standard error and print no object. The [exit codes](exit-codes.md) are 0 for a
complete plan, 1 for an incomplete plan or a run that cannot be read, and 2 for a run that is
not finished or does not exist.
