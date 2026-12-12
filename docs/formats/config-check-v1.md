# Local settings check

`talaria config check --json` prints one JSON object followed by a newline. It checks
Talaria's local settings without contacting a gateway, recording a flight or writing a backup.

```json
{
  "format": "talaria.config_check.v1",
  "status": "clean",
  "exit": 0,
  "notices": [],
  "problem": null,
  "last_good": { "present": true, "usable": true, "age_seconds": 5400 },
  "effective": { "source": "file", "flight_mode": "full", "history_save": true, "fail_safe": false }
}
```

The status and exit code describe the settings file, even when startup would recover.

| `status` | `exit` | Meaning |
| --- | --- | --- |
| `clean` | 0 | The file parsed without notices. |
| `missing` | 0 | First-run defaults apply. |
| `notices` | 1 | The file parsed with one or more notices. |
| `unreadable` | 2 | Talaria could not read a regular text file. |
| `syntax_error` | 2 | The file contains a syntax error. |

Invalid arguments also exit 2 and print usage instead of a report.

- `notices` contains plain sentences. Treat the wording as display text.
- `problem` is null for missing or clean files and ordinary notices. Otherwise its `kind`
  is `unreadable`, `syntax` or `invalid_privacy_value`. A syntax problem includes one-based
  `line` and `column` numbers, or null when unavailable.
- `last_good` describes the backup. `present` and `usable` are booleans. A backup must be
  readable, parse successfully and have valid privacy settings. `age_seconds` counts whole
  seconds since modification, or is null when unknown.
- `effective.source` is `missing`, `file`, `last_good` or `defaults`. The other fields show
  the recording mode (`off`, `metadata` or `full`), whether Talaria saves prompt history and
  whether it forced metadata recording and disabled saved history. A backup can restore more
  permissive settings. See [settings recovery](../configuration.md#checking-and-recovering-local-settings).
