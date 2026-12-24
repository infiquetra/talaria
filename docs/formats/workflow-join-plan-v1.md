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
  "commits": {"to_join": 1, "saved": 0},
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
          "counted_elsewhere": 0
        }
      ],
      "replaced": [],
      "folder": {
        "path": "/work/runs/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/worktrees/5f0c…-0",
        "exists": true,
        "changed": [],
        "untracked": [],
        "ignored": [],
        "build_output": ["__pycache__/"]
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
| `commits` | How many distinct commits are to join and how many are saved. |
| `agents` | One entry per agent with a worktree of its own, in the order they finished. Agents without a recorded end come last. |
| `notes` | Sentences about work or agents that no entry covers. |
| `complete` | `false` when something could not be read, so that work may be missing. The command then exits with 1. |

In an agent's entry:

| Field | Meaning |
| --- | --- |
| `agent` | The agent's label, or `null` when it has none. Two agents can have the same label. |
| `call` | The name of the agent's worktree, unique in the run. |
| `ending` | `completed`, `cut_short`, `failed`, `stopped`, `skipped` or `unfinished`. `null` when the journal does not know the agent. |
| `starting_commit` | The commit its worktree was made from. |
| `sources` | The branches and checkouts that hold its commits. Empty when it added none. |
| `replaced` | Commits it made and then amended, rebased or dropped. |
| `folder` | What its folder holds beside its commits. `untracked` and `ignored` leave out what `build_output` lists. All four lists are empty when `exists` is `false` or `problem` says that the folder could not be read. |
| `problem` | What could not be read, or `null`. |

In a source:

| Field | Meaning |
| --- | --- |
| `use` | `join` for the work of an agent that completed, `saved` for work that is kept and not joined. |
| `saved_because` | `agent_did_not_complete`, `uncommitted_work` or `on_no_branch`; `null` for `join`. |
| `branch` | The branch, or `null` for commits on no branch. |
| `tip` | The newest commit. |
| `commits` | Oldest first. Each commit of the run appears under one source only. |
| `counted_elsewhere` | How many more commits this source has since the starting commit. They are listed under another source, or a commit that another agent started from holds them. |

Errors go to standard error and print no object. The [exit codes](exit-codes.md) are 0 for a
complete plan, 1 for an incomplete plan or a run that cannot be read, and 2 for a run that is
not finished or does not exist.
