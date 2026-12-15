# Usage report, version 1

`talaria usage --json` writes one object: what the gateway says about the
account, the gateway's token and cost totals for the window, and the workflow
runs on this machine. The command only reads. It asks the gateway over its
contracted methods and never creates, resumes or changes a session.

```json
{
  "format": "talaria.usage.v1",
  "days": 30,
  "target": {"kind": "local", "profile": "default"},
  "gateway": {
    "available": true,
    "unavailable_reason": null,
    "plan": {
      "available": true,
      "name": "Plus",
      "status": "healthy",
      "renews": "Jul 1",
      "spendable": "$14.00",
      "bars": [
        {
          "kind": "plan",
          "percent_used": 30,
          "spent": "$6.00",
          "remaining": "$14.00",
          "total": "$20.00"
        }
      ]
    },
    "account": {
      "session_id": "local-0a11ce",
      "lines": ["Plan limits", "5-hour session: 42% used, resets in 2h"],
      "nous_lines": [],
      "balance": null
    },
    "analytics": {
      "period_days": 30,
      "totals": {
        "input_tokens": 4000,
        "output_tokens": 600,
        "cache_read_tokens": 50,
        "reasoning_tokens": 0,
        "sessions": 3,
        "api_calls": 13,
        "estimated_cost_usd": 0.25,
        "actual_cost_usd": null
      },
      "by_model": [
        {
          "model": "model-b",
          "provider": "provider-b",
          "input_tokens": 3000,
          "output_tokens": 400,
          "cache_read_tokens": null,
          "reasoning_tokens": null,
          "sessions": 1,
          "api_calls": 4,
          "estimated_cost_usd": null,
          "actual_cost_usd": 1.5
        }
      ],
      "models_omitted": 0,
      "daily": [
        {
          "day": "2026-12-14",
          "input_tokens": 3000,
          "output_tokens": 400,
          "cache_read_tokens": 0,
          "reasoning_tokens": 0,
          "sessions": 1,
          "api_calls": 4,
          "estimated_cost_usd": null,
          "actual_cost_usd": null
        }
      ],
      "days_omitted": 0
    }
  },
  "workflow_runs": {
    "available": true,
    "unreadable_runs": 0,
    "totals": {
      "runs": 2,
      "tokens": 2000,
      "cache_read_tokens": 0,
      "estimated_cost_usd": 0.42,
      "actual_cost_usd": null,
      "runs_with_unrecorded_cost": 1
    },
    "runs": [
      {
        "run_id": "00000000000000000000000003",
        "name": "review-branch",
        "profile": "default",
        "started_at_ms": 1797280000000,
        "status": "completed",
        "tokens": 1200,
        "cache_read_tokens": 0,
        "estimated_cost_usd": 0.42,
        "actual_cost_usd": null,
        "calls_without_recorded_cost": 0
      }
    ],
    "runs_omitted": 0
  },
  "notes": [
    "Workflow agents run as gateway sessions, so the gateway totals can already include the workflow runs. Do not add the two."
  ]
}
```

`format` is `talaria.usage.v1`. `days` is the window, from 1 to 365; it is 30
unless `--days` says otherwise. `target.kind` is `local` with a `profile`, or
`remote` with a `remote` name.

## Dollar amounts

Two rules hold for every key that ends in `_cost_usd`.

- **A cost that was not recorded is `null`, never zero.** The gateway's
  dashboard reports a cost nobody recorded as `0`. When tokens were spent, the
  report turns that zero into `null`. A zero stands only where nothing was
  used. For a workflow run, cache reads count as use, and so does a run whose
  tokens are unknown. The rule holds for sums as well: a total over runs that
  used tokens is `null` unless some run recorded an amount. The text form
  prints `not recorded` for the same amounts. A model that is free or covered
  by a plan reads the same way, because nothing reported tells the two apart.
- **An estimated cost and an actual cost are never added.** They stay in
  separate keys at every level. No key holds a combined amount, and Talaria
  holds no price table to fill a gap with.

A workflow run's journal keeps, for each settled turn, the running amount of
the turn's session and what the gateway called it: actual, estimated or
included in a plan. A call whose turns were all called actual counts its last
amount in `actual_cost_usd`. A call whose turns were all called estimated
counts it in `estimated_cost_usd`. Every other call is in neither amount and is
counted in `calls_without_recorded_cost`: the gateway reported no amount for a
turn, a plan covered every turn, or it called the one session's amount actual
on one turn and estimated on another.

Workflow agents run as gateway sessions. The gateway totals can therefore
already include the workflow runs. The two are different views of the spend
and must not be added either.

Amounts are rounded to six decimal places. The keys of `account.balance` end
in `_usd` without `cost`: a balance is what is left to spend.

## The gateway

`gateway.available` is false when the gateway could not be reached or the
sign-in failed. `unavailable_reason` then says why, and `plan`, `account` and
`analytics` are null. The command still exits 0 and reports the workflow runs.

Each of the three parts can be null on its own while the gateway is available.
`notes` says why in each case.

| Key | Source | Null when |
| --- | --- | --- |
| `plan` | The `usage.bars` method. | The gateway refused the request or did not answer it. |
| `account` | The `session.account_usage` method, asked about one open session. | The profile has no open session, the gateway did not confirm which sessions are open, or it refused the request. |
| `analytics` | The dashboard's `GET /api/analytics/usage` route. | The gateway is remote, the route does not exist, or the read failed. |

`plan.available` is false when the profile has no plan to report; `name`,
`status`, `renews` and `spendable` are then null and `bars` is empty. The
amounts in `plan` are strings as the gateway formatted them. Each bar's `kind`
is `plan` or `topup`, and `percent_used` is an integer or null.

`account.lines` and `account.nous_lines` are the limit lines of the provider
that `account.session_id` runs on. Only an open session is asked about, because
reading a stored one would make the gateway restore it. The gateway is asked
for its live sessions, and its answer has to say that it lists live ones. An
answer marked stored, marked anything else or not marked at all leaves
`account` null. Among live sessions, one with a turn running is asked about
first, because the gateway does not retire a session while it works.

One gap stays that only the gateway can close. The gateway retires an idle
session when nothing holds it open. If that happens between the list and the
question, the gateway restores the session to answer. Hermes has no account
read that cannot restore.

`account.balance` is null, or an object with `available`, `status`,
`plan_name`, `renews`, `subscription_remaining_usd`, `topup_remaining_usd`,
`total_spendable_usd` and `bars`. Each of its bars has `kind`, `remaining_usd`
and `total_usd`.

`analytics` is read only from a local gateway, with a single-use ticket for the
profile. A remote gateway's dashboard is never asked. The route is not part of
the gateway's contract, so every field is optional: a count that is missing is
0, `cache_read_tokens` and `reasoning_tokens` are null when the gateway sent no
such count, and a missing `model` or `day` is `unknown`. `by_model` holds the
first 200 rows the gateway sent and `daily` the last 366; `models_omitted` and
`days_omitted` count the rest. `period_days` is the window the gateway reported, or null.

## Workflow runs

`workflow_runs` comes from the run folders on this machine, for every profile,
and needs no gateway. A folder that does not exist holds no runs.

`unreadable_runs` counts the run folders changed in the window whose manifest
or journal could not be read. They are in no total and not in `runs`, and
`notes` says so. A folder whose manifest still shows a start before the window
is not counted.

`available` is false in two cases: the runs folder exists and cannot be listed,
or run folders changed in the window and not one of them could be read. The
second case is not an empty window, so `totals` then holds no amounts. With no
gateway either, the command exits 1.

`totals` covers every readable run that started in the window. `runs` lists
them newest first, at most 500; `runs_omitted` counts the rest. A run's
`status` is one of `running`, `starting`, `parked`, `completed`,
`completed_with_failures`, `budget_exhausted`, `failed`, `aborted` or
`interrupted`. `tokens` leaves cache reads out; `cache_read_tokens` holds them.
Both are null when no turn of the run reported tokens.

`totals.estimated_cost_usd` and `totals.actual_cost_usd` each add the runs'
amounts of that kind. `runs_with_unrecorded_cost` counts the runs that used
tokens and have a call in neither amount, or no amount at all. Read the three
together: an amount beside a count above zero is a part of the spend.

## Text from outside

Names, statuses, limit lines and failure reasons come from the gateway and from
run folders. In both forms they are single lines with control characters and
direction-changing characters shown as visible stand-ins, and they are cut to a
fixed length. `account.lines` and `account.nous_lines` each hold at most 40
lines.

Readers must tolerate added keys. Check the [exit code](exit-codes.md) before
parsing standard output.
