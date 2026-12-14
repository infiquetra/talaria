# Profile list, version 1

`talaria profiles --json` writes one object on standard output. With a list of
names, the command normalizes them, drops duplicates and keeps the requested
order. An unknown name exits 2 without printing a partial list.

```json
{"format":"talaria.profiles.v1","profiles":[{"name":"fixture","state":"served","next_step":"talaria --profile fixture"}],"warnings":[]}
```

- `format` is `talaria.profiles.v1`.
- `profiles` is an array. Each row has a `name`, a `state` and a suggested
  `next_step`, all strings. Talaria does not run the suggestion.
- `warnings` is an array of strings. It can describe missing roster or
  topology information even when the command succeeds.

A row's state is `served`, `parked`, `stopped`, `own_gateway`, `not_served`,
`starting`, `not_discovered` or `unknown`. Only `parked` and `not_served` include
a `reason` string. The optional `model` and `provider` strings appear only when
known.

Readers must tolerate added keys. See [exit codes](exit-codes.md) for failures.
