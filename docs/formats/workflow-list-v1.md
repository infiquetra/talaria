# Workflow list, version 1

`talaria workflow list --json` writes a bare array of run summaries on one
line. An empty list is `[]`. There is no enclosing object or `format` key.
Adding an identifier would change the top-level type, so an identifier can
arrive only with version 2. Readers must tolerate added keys on each summary.

| Keys | Meaning |
| --- | --- |
| `run_id`, `name`, `profile`, `run_dir` | Run identifier, workflow name, profile and run directory as strings. |
| `started_at_ms` | Start time in milliseconds since the Unix epoch. |
| `status` | `starting`, `running`, `parked`, `completed`, `completed_with_failures`, `budget_exhausted`, `failed`, `aborted`, `interrupted` or `unreadable`. |
| `gate` | `open`, `paused`, `unknown` or null when no runner holds the run. |
| `agents_finished`, `agents_total_known`, `parked` | Agent counts. |
| `tokens_spent`, `cache_read_tokens`, `money_spent_usd` | Budgeted tokens, reported cache reads and cost in US dollars. Each can be null. |
| `cache_unknown_turns` | Turns whose cache reads were unknown. Their tokens count toward the budget. |
| `warning` | A message or null. |
| `failed_agents`, `cut_short_agents`, `uncommitted_edits`, `saved_branches`, `phases_not_started` | Counts of findings after the run. |

A summary can also include `phases_not_started_names` (titles), `script_status`
(the script's own status string), `guardrail_halts` (objects with `label` and
`reason`) and `recovered_reports` (objects with `label`, `key` and `path`).
The [exit code](exit-codes.md) describes the listing operation. Read each
row's `status` to determine how that run ended.
