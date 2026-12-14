# Configuration dry run, version 1

`talaria configure --dry-run --json REQUEST` prints a proposal, an explanation
or an error without applying changes. Both object shapes carry
`"format": "talaria.configure-plan.v1"` and the original numeric `"version": 1`.
Readers must tolerate added keys.

## Plan or explanation

```json
{"format":"talaria.configure-plan.v1","version":1,"profile":"fixture","model":"example/sample","kind":"answer","summary":"No change needed","rows":[],"context_rounds":0}
```

- `profile` names the profile. `model` is a string or null.
- `kind` is `proposal`, `answer`, `cannot`, `no_block` or `unreadable`.
  `summary` is a string. `context_rounds` counts requests for more context.
- `rows` is an array of proposed changes. Each row has an operation name
  (`op`), display `text`, a boolean `destructive` flag and a `status` of
  `ready`, `no_change`, `invalid`, `refused` or `hand_off`. The `reason` is a
  string for invalid or refused changes and null otherwise.

A proposal with at least one ready change exits 0. An answer, a refusal or a
proposal without ready changes exits 3. A missing or unreadable proposal
block exits 4. These responses all use the plan shape.

## Error

```json
{"format":"talaria.configure-plan.v1","version":1,"error":"interrupted","exit":130}
```

`error` is a message and `exit` is the numeric process status. Operational
errors use 1 and an interrupt uses 130. Argument errors exit 2 before any
object is printed. See [exit codes](exit-codes.md).
