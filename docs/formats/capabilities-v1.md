# Capability lists, version 1

`talaria capabilities skills --json`, `talaria capabilities toolsets --json`
and `talaria capabilities plugins --json` each write one object. The requested
list supplies the array key. An empty list is an empty array.

```json
{"format":"talaria.capabilities.v1","profile":"fixture","toolsets":[]}
```

`format` is `talaria.capabilities.v1` and `profile` names the profile that
supplied the list. Each row has a string `name`. The other fields depend on
the list.

| List | Other row fields |
| --- | --- |
| `skills` | `enabled` is a boolean. `usage` is a nonnegative integer. `provenance` and `description` are strings. `category` is a string or null. |
| `toolsets` | `label` and `platform` are strings. `enabled` and `configured` are booleans. `tools` is an array of names. |
| `plugins` | `key` is a string or null. `version`, `source`, `status` and `description` are strings. A missing version is an empty string. |

Readers must tolerate added keys. A failed request writes no list. Check
the [exit code](exit-codes.md) before parsing standard output.
