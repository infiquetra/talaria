# Configuration

Talaria reads `~/.talaria/config.toml` once at start; restart it to apply a change. A missing file
is fine, and copying this default file changes nothing. There is no repository-level file.

See [Privacy and data](privacy.md) to control recording and prompt history.
To report a vulnerability privately, follow the [security policy](../SECURITY.md).

```toml
[keys]
# toggle_vim = ["ctrl+alt+v"]
doctor_up = ["up", "k"]
doctor_down = ["down", "j"]
doctor_toggle = ["enter"]
doctor_rerun = ["r"]
doctor_restart = ["shift+r"]
doctor_close = ["esc", "q"]
doctor_yes = ["y"]
doctor_no = ["n"]
doctor_tab = ["tab"]
doctor_left = ["left"]
doctor_right = ["right"]
voice_record = ["alt+r"]
workflow_agent_back = ["left"]
submit = ["enter"]
newline = ["shift+enter", "alt+enter", "ctrl+j"]
interrupt = ["esc"]
cancel = ["ctrl+c"]
move_left = ["left"]
move_right = ["right"]
move_up = ["up"]
move_down = ["down"]
line_start = ["home", "ctrl+a"]
line_end = ["end", "ctrl+e"]
buffer_start = ["ctrl+home"]
buffer_end = ["ctrl+end"]
word_left = ["alt+left", "ctrl+left", "alt+b"]
word_right = ["alt+right", "ctrl+right", "alt+f"]
delete_backward = ["backspace", "ctrl+h"]
delete_forward = ["delete"]
delete_word_backward = ["ctrl+w", "alt+backspace"]
kill_to_line_end = ["ctrl+k"]
kill_to_line_start = ["ctrl+u"]
yank = ["ctrl+y"]
open_editor = ["ctrl+g", "alt+g"]
history_search = ["ctrl+r"]
suspend = ["ctrl+z"]
completion_next = ["down", "ctrl+n"]
completion_prev = ["up", "ctrl+p"]
completion_accept = ["tab"]
suggestion_accept = ["tab"]
completion_close = ["esc"]
attach_clipboard_image = ["ctrl+v", "alt+v"]
transcript_open = ["ctrl+o"]
layout_panel = ["alt+d"]
toggle_menu_bar = ["alt+i"]
menu_left = ["left"]
menu_right = ["right"]
menu_up = ["up"]
menu_down = ["down"]
menu_open = []
menu_activate = ["enter"]
menu_next = ["tab"]
menu_prev = ["shift+tab"]
menu_close = ["esc"]
pager_line_up = ["up", "k"]
pager_line_down = ["down", "j"]
pager_page_up = ["pageup", "b"]
pager_page_down = ["pagedown", "space"]
pager_half_up = ["ctrl+u"]
pager_half_down = ["ctrl+d"]
pager_top = ["g", "home"]
pager_bottom = ["shift+g", "end"]
pager_prev_prompt = ["{"]
pager_next_prompt = ["}"]
pager_search = ["/"]
pager_next_match = ["n"]
pager_prev_match = ["shift+n"]
pager_details = ["t"]
pager_close = ["q"]
pager_copy = ["y"]
toggle_tasks = ["ctrl+t"]
approvals_toggle = ["shift+tab"]
queue_select = ["alt+up"]
queue_edit = ["enter", "e"]
queue_remove = ["d", "delete", "ctrl+x"]
queue_steer = ["s"]
queue_send_now = ["n"]
queue_move_up = ["K", "shift+up"]
queue_move_down = ["J", "shift+down"]
queue_leave = ["esc"]
composer_send_now = ["ctrl+enter"]
composer_steer = ["alt+k"]
session_picker_open = []
picker_up = ["up", "k"]
picker_down = ["down", "j"]
picker_page_up = ["pageup"]
picker_page_down = ["pagedown"]
picker_top = ["home", "g"]
picker_bottom = ["end", "G"]
picker_open = ["enter"]
picker_rename = ["r"]
picker_branch = ["b"]
picker_export = ["e"]
picker_search = ["/"]
picker_profile_next = ["tab"]
picker_profile_prev = ["shift+tab"]
picker_refresh = ["ctrl+r"]
picker_source = ["s"]
picker_open_copy = ["o"]
picker_end = ["X"]
picker_archive = ["A"]
picker_archived = ["a"]
picker_undo = ["u"]
picker_close = ["q"]
picker_format_markdown = ["m"]
picker_format_json = ["j"]
picker_format_html = ["h"]
picker_toggle_redact = ["x"]
fleet_view_open = ["alt+l"]
fleet_up = ["up", "k"]
fleet_down = ["down", "j"]
fleet_page_up = ["pageup"]
fleet_page_down = ["pagedown"]
fleet_top = ["home", "g"]
fleet_bottom = ["end", "shift+g"]
fleet_open = ["enter"]
fleet_open_in_pane = ["o"]
fleet_peek = ["space"]
fleet_reply = ["r"]
fleet_steer = ["alt+k"]
fleet_stop = ["x"]
fleet_end = ["shift+x"]
fleet_archive = ["shift+a"]
fleet_undo = ["u"]
fleet_answer = ["a"]
providers_next_tab = ["tab"]
providers_prev_tab = ["shift+tab"]
providers_reload = ["ctrl+r"]
providers_remove = ["ctrl+d"]
providers_test = ["ctrl+t"]
providers_save = ['ctrl+s']
providers_clear_key = ["ctrl+x"]
providers_open_link = ["o"]
providers_copy = ["c"]
providers_details = ["f2", "ctrl+e"]
fleet_filter = ["/"]
fleet_profile_next = ["tab"]
fleet_profile_prev = ["shift+tab"]
agents_panel = ["alt+s"]
agents_open_in_pane = ["o"]
agents_up = ["up", "k"]
agents_down = ["down", "j"]
agents_tail = ["enter"]
agents_detail = ["d", "right"]
agents_back = ["esc", "left"]
agents_close = ["q"]
agents_steer = ["e"]
agents_stop = ["x"]
agents_stop_all = ["shift+x"]
agents_pause = ["p"]
agents_next_session = ["tab"]
agents_page_up = ["pageup"]
agents_page_down = ["pagedown"]
agents_top = ["g", "home"]
agents_bottom = ["shift+g", "end"]
fleet_new = ["n"]
fleet_new_worktree = ["w"]
attention_next = ["alt+a"]
workflow_view = ["alt+w"]
session_yes_off = ["alt+y"]
fleet_review = ["v"]
review_up = ["up", "k"]
review_down = ["down", "j"]
review_top = ["home", "g"]
review_bottom = ["end", "shift+g"]
review_show_diff = ["enter"]
review_open_file = ["e"]
review_diff_page_up = ["pageup"]
review_diff_page_down = ["pagedown"]
review_scope = ["tab"]
review_stage = ["space"]
review_stage_all = ["a"]
review_unstage_all = ["shift+a"]
review_discard = ["shift+x"]
review_commit = ["c"]
review_push = ["p"]
review_pull_request = ["shift+p"]
review_open_pr = ["o"]
review_refresh = ["r"]
commit_submit = ['ctrl+s']
commit_draft = ["ctrl+d"]
settings_up = ["up"]
settings_down = ["down"]
settings_page_up = ["pageup"]
settings_page_down = ["pagedown"]
settings_prev_category = ["left"]
settings_next_category = ["right"]
settings_edit = ["enter"]
settings_toggle = ["space"]
settings_filter = ["/"]
settings_default = ["d"]
settings_undo_field = ["u"]
settings_reveal = ["r"]
settings_review = ["a"]
settings_reload = ["ctrl+r"]
settings_help = ["?"]
settings_close = ["esc"]
profiles_up = ["up"]
profiles_down = ["down"]
profiles_page_up = ["pageup"]
profiles_page_down = ["pagedown"]
profiles_first = ["home"]
profiles_last = ["end"]
profiles_open = ["enter"]
profiles_filter = ["/"]
profiles_refresh = ["r"]
profiles_rescan = ["R"]
profiles_new = ["n"]
profiles_delete = ["d"]
profiles_rename = ["N"]
profiles_description = ["e"]
profiles_soul = ["s"]
profiles_models = ["m"]
profiles_connect = ["c"]
profiles_set_default = ["D"]
profiles_back = ["esc"]
hosts_up = ["up"]
hosts_down = ["down"]
hosts_filter = ["/"]
hosts_refresh = ["r"]
hosts_connect = ["c"]
hosts_new = ["n"]
hosts_edit = ["e"]
hosts_login = ["l"]
hosts_logout = ["L"]
hosts_set_default = ["D"]
hosts_remove = ["d"]
hosts_back = ["esc"]
model_roles_section_main = ["1"]
model_roles_section_fallbacks = ["2"]
model_roles_section_helpers = ["3"]
model_roles_section_subagents = ["4"]
model_roles_section_moa = ["5"]
model_roles_next_section = ["tab"]
model_roles_prev_section = ["shift+tab"]
model_roles_up = ["up"]
model_roles_down = ["down"]
model_roles_home = ["home"]
model_roles_end = ["end"]
model_roles_page_up = ["pageup"]
model_roles_page_down = ["pagedown"]
model_roles_left = ["left"]
model_roles_right = ["right"]
model_roles_enter = ["enter"]
model_roles_effort = ["e"]
model_roles_context = ["c"]
model_roles_inherit = ["i"]
model_roles_add = ["a"]
model_roles_remove = ["x", "delete"]
model_roles_move_up = ["K", "alt+up"]
model_roles_move_down = ["J", "alt+down"]
model_roles_toggle = ["space"]
model_roles_make_default = ["D"]
model_roles_chain_mode = ["m"]
model_roles_reset_stale = ["R"]
model_roles_review = ['ctrl+s']
model_roles_discard = ["u"]
model_roles_reload = ["ctrl+r"]
model_roles_close = ["esc"]
model_roles_help = ["?"]
route_picker_up = ["up"]
route_picker_down = ["down"]
route_picker_page_up = ["pageup"]
route_picker_page_down = ["pagedown"]
route_picker_home = ["home"]
route_picker_end = ["end"]
route_picker_choose = ["enter"]
route_picker_refresh = ["ctrl+r"]
route_picker_cancel = ["esc"]
mcp_next_tab = ["tab"]
mcp_prev_tab = ["shift+tab"]
mcp_reload = ["ctrl+r"]
mcp_add = ["ctrl+n"]
mcp_test = ["ctrl+t"]
mcp_toggle = ["ctrl+e"]
mcp_tools_all = ["ctrl+a"]
mcp_set_key = ["ctrl+k"]
mcp_sign_in = ["ctrl+o"]
mcp_remove = ["ctrl+d"]
mcp_apply = ["ctrl+y"]
mcp_save = ['ctrl+s']
mcp_open_link = ["o"]
mcp_copy = ["c"]
mcp_paste_redirect = ["p"]
capabilities_next_tab = ["tab"]
capabilities_prev_tab = ["shift+tab"]
capabilities_skills = ["1"]
capabilities_hub = ["2"]
capabilities_toolsets = ["3"]
capabilities_plugins = ["4"]
capabilities_up = ["up"]
capabilities_down = ["down"]
capabilities_page_up = ["pageup"]
capabilities_page_down = ["pagedown"]
capabilities_home = ["home"]
capabilities_end = ["end"]
capabilities_enter = ["enter"]
capabilities_toggle = ["space"]
capabilities_filter = ["/"]
capabilities_next_page = ["n"]
capabilities_prev_page = ["p"]
capabilities_install = ["i"]
capabilities_catalog = ["c"]
capabilities_remove = ["x"]
capabilities_update = ["u"]
capabilities_source = ["s"]
capabilities_show_all = ["a"]
capabilities_refresh = ["r"]
capabilities_confirm = ["y"]
capabilities_cancel = ["esc"]
memory_up = ["up"]
memory_down = ["down"]
memory_open = ["enter"]
memory_use = ["u"]
memory_delete = ["d"]
memory_delete_both = ["D"]
memory_pause = ["p"]
memory_run = ["R"]
memory_settings = ["s"]
memory_curator_settings = ["k"]
memory_reload = ["ctrl+r"]
memory_copy = ["c"]
memory_save = ['ctrl+s']
memory_close = ["esc"]
learned_edit = ["e"]
learned_delete = ["d"]
learned_approve = ["a"]
learned_approve_all = ["A"]
learned_discard_all = ["D"]
cron_new = ["ctrl+n"]
cron_edit = ["ctrl+g"]
cron_run_now = ["ctrl+t"]
cron_stop_run = ["ctrl+x"]
cron_toggle_pause = ["ctrl+e"]
cron_remove = ["ctrl+d"]
cron_reload = ["ctrl+r"]
cron_save = ['ctrl+s']
cron_open_run = ["o"]
cron_mark_unread = ["ctrl+u"]
connectors_next_tab = ["tab"]
connectors_prev_tab = ["shift+tab"]
connectors_up = ["up", "k"]
connectors_down = ["down", "j"]
connectors_open = ["enter"]
connectors_toggle = ["space"]
connectors_filter = ["/"]
connectors_reload = ["ctrl+r"]
connectors_add = ["a"]
connectors_rename = ["r"]
connectors_reconnect_or_copy = ["c"]
connectors_remove = ["x"]
connectors_tools_or_test = ["t"]
connectors_retired = ["h"]
connectors_open_link = ["o"]
connectors_wake = ["w"]
messaging_clear_field = ["d"]
messaging_advanced = ["shift+a"]
messaging_approve = ["p"]
connectors_save = ['ctrl+s']
connectors_doctor = ["shift+r"]
connectors_confirm = ["y"]
connectors_cancel = ["n"]
connectors_close = ["esc"]

configure_up = ["up"]
configure_down = ["down"]
configure_page_up = ["pageup"]
configure_page_down = ["pagedown"]
configure_home = ["home"]
configure_end = ["end"]
configure_toggle = ["space"]
configure_apply = ["a"]
configure_refine = ["r"]
configure_detail = ["d"]
configure_yes = ["y"]
configure_no = ["n"]
configure_open_next = ["1", "2", "3", "4", "5", "6", "7", "8", "9"]
configure_close = ["esc"]
hooks_add = ["ctrl+n"]
hooks_remove = ["ctrl+d"]
hooks_reload = ["ctrl+r"]
rooms_reload = ["ctrl+r"]
rooms_details = ["f2", "ctrl+e"]
rooms_stop = ["ctrl+x"]
rooms_continue = ["ctrl+t"]
[editor]
command = ""
open_command = ""
[history]
save = true
up_walk = "all"
[notifications]
bell = ["needs_you", "failed"]
desktop = ["needs_you", "done", "failed"]
speech = []
done_after_seconds = 20
fleet_needs_you = "all"
fleet_finished = "watched"
when = "always"
[herdr]
report_state = true
allow_hc_slash_commands = true
[composer]
vim = false
paste_collapse_lines = 5
paste_collapse_chars = 2000
[status]
# command = "~/.talaria/status.sh"
interval_seconds = 5
[environment]
allowlist = []
[theme]
mode = "auto"
follow_hermes_skin = true
colors = "auto"
# file = "quiet-amber"
# [theme.profiles."fixture"]
# file = "quiet-amber"
[ui]
reduced_motion = false
work_panel = false
menu_bar = false
mouse = false
reasoning = "collapsed"
tool_verbosity = "compact"
startup_header = "full"
fold_read_only = true
fold_repeated_calls = true
[fleet]
enabled = true
hot_poll_ms = 2000
cold_poll_ms = 4000
backstop_s = 30
quiet_after_s = 600
[subagents]
poll_s = 5
tail_poll_ms = 2000
dock_rows = 3
[panes]
multiplexer = "auto"
direction = "auto"
focus = false

[configure]
# Set both provider and model to use a specific configuration assistant model.
# provider = "example-provider"
# model = "example-model"

[voice]
backend = "hermes-gateway"
read_aloud = false
speak_max_chars = 1500
remote_audio = false
client_submit_mode = "draft"
render_mode = "strip"
# capture_command and playback_command are not configured by default.

[flight]
mode = "full"
# dir = "~/.talaria/flights"
max_bytes = 536870912
max_age_days = 14
max_pinned_bytes = 1073741824
cast = true
snapshots = true

[hermes]
# binary = "~/.local/bin/hermes"
# home = "~/.hermes"
# default_remote = "work"
# default_profile = "fixture"

[terminal]
paste_burst = "auto"
semantic_prompts = true
```

## Settings

For scripts, check the [exit codes by command](formats/exit-codes.md) before
reading output. [Print](formats/print-result-v1.md), [stream](formats/stream-v1.md)
and [background](formats/bg-result-v1.md) modes each describe a different
stage of a prompt's life. A background launch can succeed before the turn ends.

Use `talaria update --check` to check for a new release. Its
[exit code](formats/exit-codes.md) tells you whether the check ran. The
[update result](formats/update-v1.md) tells you whether an update is available.

`[keys] <action>` takes a key or a list; `[]` leaves the action unbound. Ctrl+G edits the draft in
`editor.command`, `$VISUAL`, `$EDITOR` or a fallback (graphical editors need a wait flag); Ctrl+R
searches saved prompts; Ctrl+Z suspends to the shell until `fg`. History is kept owner-only in `~/.talaria/history.jsonl`; a leading space or over 100,000 characters
keeps a prompt in memory only, and `[history] save = false` stops reading and writing it. A command picked from the slash palette is saved as the line that ran. Type the start of an earlier prompt and press Up to step through only the saved lines that start with it; `[history] up_walk = "prompts"` also leaves slash commands out of the Up and Down walk. A blank line or a bare `/` is never saved, a bare `/` already in the file is skipped, and a repeat of the previous prompt is not written to the file again. Notification kinds are `needs_you`, `done` and `failed`; the bell and desktop
lists choose channels separately, and `done` waits for `done_after_seconds` (0 to 86400).
`[herdr] report_state` (default true) sends `idle`, `working`, `blocked`, `done` and
`error` as an `OSC 7501` status record to a terminal that answered the startup probe and writes
the owner-private [seat sidecar file](formats/herdr-seat-v1.md) at `~/.talaria/seats/<id>.json`
when `HC_TERMINAL_ID` is set. `report_state = false` writes neither. `[herdr] allow_hc_slash_commands`
(default true) unwraps leading slash commands from local terminal bracketed pastes wrapped in
`<hc from="...">...</hc>`; setting it to false submits unwrapped bodies as plain prompt text.
See [running Talaria as a Herdr seat](herdr-seat.md).

The legacy `talaria herdr panes` command and pre-`hc` polling keys (`enabled`, `binary`,
`poll_interval_ms`, `workspace_filter`) are retired. Running `talaria herdr panes` exits 2
without starting a subprocess and points to `hc ls --json`; setting any of the four retired
keys in `config.toml` emits a non-fatal notice and is ignored.
See the [Herdr exit code](formats/exit-codes.md).

`status.command` runs without a shell every `status.interval_seconds` (1 to 3600) and sees the default-deny environment described below plus `environment.allowlist`. It gets the state of the session as [one JSON document](formats/status-line.md#what-the-command-receives), with the cost of the last turn, the plan's allowance, the cache and the context. `theme.mode` is `auto`, `light` or `dark`
and supplies the default background. `theme.follow_hermes_skin = false` keeps Talaria's colours. `theme.colors` accepts `auto`, `truecolor`, `256`, `16` or `none`.
`theme.file` selects `themes/<id>.toml` beside `config.toml`; `[theme.profiles."<profile-id>"] file`
overrides it for that profile. Choosing a file with Enter or `/theme use <id>` saves an override
for the active profile in `~/.talaria/theme-selection.json`. `/theme use` restores the configured
file. `/theme light` and `/theme dark` also persist for the profile. `/theme auto` clears the
saved background. `/theme reload` rereads the saved selection and theme file.
`ui.reduced_motion` stops timed changes except counters, which change at most once a second. A paste of `paste_collapse_lines` lines or `paste_collapse_chars` characters
becomes a label (0 turns that rule off). `TALARIA_THEME` beats `theme.mode`, `TALARIA_REDUCED_MOTION` beats `ui.reduced_motion`, and a non-empty `NO_COLOR` turns colour
off. See [themes](themes.md).

`[fleet]` runs the background fleet link of an interactive launch (never `-p`): `enabled = false`
turns it off. It polls the liveness of profiles with a waiting or working session every `hot_poll_ms` (1000 to 10000), every other profile every `cold_poll_ms` (2000 to
30000, spread evenly), and rediscovers profiles every `backstop_s` (10 to 300); out-of-range values are clamped with one notice. `talaria fleet list` uses the same
timings and ignores `enabled`; its JSON is [`talaria.fleet.v1`](formats/fleet-list-v1.md).
In the fleet view, a working session whose last activity is older than `quiet_after_s` seconds
(0 to 86400) shows a muted mark such as `quiet 12m`; 0 turns the mark off. The mark is display
only: it changes no session state, no order and no notification.
The [costs](terminal-ui.md#what-the-sessions-have-cost) in the view have no interval: they are read when it opens and after a turn in it has ended.
At the start the link also tells which sessions still work, so that they are not counted among those that [finished while Talaria was closed](terminal-ui.md#what-finished-while-talaria-was-closed). That line and its marks have no setting.
Check the [fleet exit codes](formats/exit-codes.md) to distinguish a missing
gateway from a profile that the gateway does not serve.

`[subagents]` polls this session's children every `poll_s` seconds (2 to 60) while children
are live or the agents panel is open. The open transcript polls every `tail_poll_ms` milliseconds (1000 to 10000). `dock_rows` (0 to 10) limits rows above the composer; 0
hides the dock. Invalid values use the defaults above with one notice. `/agents` and `/tasks`, or `agents_panel` (Alt+S), open the panel. Enter reads a transcript, `d`
shows details, `e` steers, `x` stops one running child, and Shift+X twice within 3 seconds stops this session's running children. `p` asks before pausing new spawns for every
session on the gateway; running children continue. `/agents pause` opens that confirmation; `/agents resume` resumes immediately.

A background session reaches the operator through the same channels as the foreground one: a background request that needs an answer, a finished turn and a failed turn
all use the `bell` and `desktop` lists, and `done_after_seconds` is the shortest finished turn that alerts. `fleet_needs_you` and `fleet_finished` choose which background
rows may alert: `all` is every background row, `watched` is the rows this Talaria has touched (the session it started, one it switched away from, one it peeked or
answered), and `off` is never. A finished turn of an untouched session stays quiet by default, because scheduled runs and other clients finish all day. The first seconds
after the fleet link comes up stay quiet while the fleet lists its rows, so a request that was already waiting does not ring the bell; the counters show what the quiet
window skipped. One rate limit covers every alert, foreground and background: two alerts less than two seconds apart pass only when the second one is more urgent (needs
you, then failed, then done), and a dropped alert is not repeated later.

Background work of a session that you have open alerts by the same lists and the same limit. A background process or a `/bg` task that ends well is `done`, if it ran at
least `done_after_seconds`; one that fails is `failed` at once. The alert says only the program, for example "cargo test ended with 1", and never an option, a value, an address or a
path. Hermes doesn't tell whether a `/bg` task succeeded, so it "ended". There is no alert for a process that was stopped, for one that was over when you opened the
session, and none for an end older than a minute that Talaria only learns of after a reconnect. When Hermes starts a turn to report the end,
that turn does not alert a second time. Talaria reads the processes of the session in front only; those of others alert when you go back within a minute.

`when = "unfocused"` keeps every bell, notification and spoken alert back while the window with Talaria is in front. The counters and marks go on as before. The default, `"always"`,
alerts in both cases. Know the risk: if you leave the desk with the window in front, you hear nothing.
Talaria asks the terminal to report its focus only with this setting, and stops that when it ends, on Ctrl+Z and for an editor. Until the terminal has reported something, alerts
come as with `"always"`; the same holds after Ctrl+Z or an editor. Many terminals report only the next change. In tmux the reports need `set -g focus-events on` in `tmux.conf`; without it nothing is reported and
alerts always come. With it, the pane counts: in front means that Talaria's pane is the active one in the window in front.

`[panes]` controls `o` in `/fleet` and `/agents`: `multiplexer` is `auto`, `herdr`, `tmux`,
`zellij` or `off`. `auto` takes the first of Herdr, tmux and Zellij that Talaria runs inside. Talaria can't see
which one is inside the other, so if you run Zellij inside tmux or Herdr, set `multiplexer = "zellij"`.
`direction` is `auto`, `right`, or `down`; auto splits right
when the pane is at least 120 columns and twice as wide as it is tall, otherwise down.
`focus = false` keeps focus in the current pane. The new pane runs this Talaria binary's
`attach` command in a shell, so an error stays visible. A subagent must have a session id.

The pane starts in the folder of its session, and that of a subagent in the folder of the session it works for. If that folder is
gone or not known, it is the folder that Talaria was started in. A session on a remote gateway is opened with `--remote`, and no folder
is set. Closing the pane doesn't end the session. If no pane could be opened, Talaria says why and shows the whole command, in as many
rows as it needs. A row that ends with `\` goes on in the next one: copy all of them, and the shell takes them as one command.
Zellij has to be 0.46 or newer. More about it is in [Talaria inside Zellij](terminal-ui.md#zellij).

These actions are `fleet_open_in_pane` and `agents_open_in_pane` and can be rebound or unbound.

`talaria attach [--profile <name>] [--no-ensure] [--record <path>] [--] <SESSION>` resumes by
full id, id prefix (at least four characters), or title. Without a profile it searches served
profiles when permitted. Ambiguous matches require a longer id or `--profile`; listing searches
the newest 200 live and stored rows per profile. A full id with `--profile` skips listing.
See [attach exit codes](formats/exit-codes.md) for ambiguous and missing sessions.

### Checking and recovering local settings

Run `talaria config check` to validate `~/.talaria/config.toml` without contacting Hermes,
starting a flight recording or writing any files. Add `--json` for the
[machine-readable report](formats/config-check-v1.md). The command exits 0 for a clean or
missing file, 1 for settings notices and 2 for unreadable files, syntax errors or bad arguments.
A usable backup does not change the exit code. Use `talaria configure` to propose changes to
Hermes settings and `talaria setup --check` to verify the gateway target.
Compare the [exit codes for these checks](formats/exit-codes.md).

Talaria can start with a broken file. A missing file keeps the first-run defaults, including
full recording and saved prompt history, even if a backup exists. Unknown settings produce
notices. An unknown key action is ignored, and a key bound twice stays with one action.
Most invalid settings fall back individually.

If either `flight.mode` or `history.save` is invalid, both settings **fail safe**.
Talaria uses `flight.mode = "metadata"` and `history.save = false`, keeps the other settings
from the file and leaves the backup alone. These same privacy settings apply when the file
cannot be read or parsed and there is no usable backup.

At interactive startup, Talaria saves the exact file it parsed as
`~/.talaria/config.toml.last-good` if both privacy settings are valid. Ordinary notices do
not prevent a backup. Replacement is atomic and the file is readable and writable only by
its owner (mode `0600`). The recorder, gateway selection and screen use the same startup
settings. Edits take effect on the next launch.

If the file is unreadable or has a syntax error, Talaria tries the backup. **An older backup
can turn full recording or saved history back on, or select another gateway.** The startup
notice reports the problem, the backup age, the privacy settings in effect and any gateway
target from the backup. Syntax errors include a line and column when available. To stop
using the backup, delete `~/.talaria/config.toml.last-good`. Repair the main file and run
`talaria config check` before starting again.

### Saved model choices

`~/.talaria/models.json` keeps favourites and per-profile defaults (model, provider, effort) for new
Talaria sessions; model and provider are saved together, and `/effort default --default` removes
saved effort. A malformed file is left untouched and switches them off. `--model` or `--provider`
overrides the saved pair and `--effort` the saved effort; continue and resume ignore saved defaults;
an unavailable saved model is dropped. Hermes's profile default never changes.

## MCP servers

`/mcp` manages servers and sign-in; see the [terminal guide](terminal-ui.md#mcp-servers).

`/memory-settings` opens memory providers and curator controls, and what Hermes has learned; see the [terminal guide](terminal-ui.md#memory-and-curator).
`/connectors` and `/messaging` manage accounts and chat platforms; see the [terminal guide](terminal-ui.md#connectors-and-messaging).

`/configure` reviews proposed changes. `talaria configure --dry-run` previews
them without applying. See the [terminal guide](terminal-ui.md#configure),
[plan and error objects](formats/configure-plan-v1.md) and
[dry-run exit codes](formats/exit-codes.md).

## Keys

Set `[composer] vim = true` to start the composer in NORMAL mode. Press `i` to
insert text, Esc to return to NORMAL, and `v` or `V` for characterwise or
linewise selection. Enter submits in NORMAL or INSERT. Vim mode implements a
fixed subset of Vim commands; unsupported keys do nothing in NORMAL and VISUAL.
NORMAL supports `h`/`j`/`k`/`l`, word and line motions, `gg`/`G`, and character
finds; `d`, `c`, and `y` work with motions or doubled for whole lines. `x`,
`X`, `r`, `s`, `S`, `D`, `C`, `p`, `P`, `u`, Ctrl+R, and `.` edit, put, undo,
redo, and repeat. Counts precede commands. VISUAL supports delete, change,
yank, and put. The optional `toggle_vim` binding above has no default chord.

`talaria capabilities` lists skills, toolsets or plugins. Scripts can use the
[list format](formats/capabilities-v1.md) and [exit codes](formats/exit-codes.md).
In a session, `/capabilities` also offers the skill hub. On a [remote gateway](remote-gateways.md#which-pages-work-remotely)
its Plugins and Skill hub tabs work; Skills and Toolsets show the Hermes on this computer only.
The `capabilities_*` bindings above apply in that overlay. Tab switches tabs, Space
toggles the selected item, and Enter opens its detail. The hub and plugins also offer
installation; review the displayed information and confirm with `y`. `x` removes and `u` updates
what you installed, after a question. While typing a filter,
search or install input, printable keys enter text, Backspace deletes, Enter submits and
Esc cancels. These input keys stay fixed even if overlay commands are rebound.

`/cron` manages scheduled jobs; see the [terminal guide](terminal-ui.md#scheduled-jobs).
`/hooks` lists, adds and removes [shell hooks](terminal-ui.md#shell-hooks).
`/rooms` shows the [group chats of Hermes](terminal-ui.md#group-chats), and you write in them there.

`/config` opens the current Hermes profile's settings. `/config <text>` opens a filter;
each word must match the setting's key, description or category. Left and Right switch
categories, Enter edits, Space toggles a boolean, `d` selects the default, and `u` undoes the
selected field. Changes remain pending until `a` opens the review and Enter applies them.
Talaria checks for outside changes first and reads every save back before reporting success.
An outside change asks whether to keep yours or take theirs. A restart label explains when
a saved value takes effect; most settings may need a gateway restart. The page works with the Hermes on this
computer only, and stays closed on a [remote gateway](remote-gateways.md#which-pages-work-remotely).

`/models` opens the profile's model roles (main model, fallbacks, helpers, subagents and
Mixture of Agents presets); see [Model roles](model-roles.md).

The `settings_*` bindings above apply while browsing. `/` focuses the filter; Enter leaves
it focused on the first matching setting. In an editor, arrows, Home, End, Backspace,
Delete and Ctrl+U edit text; Enter accepts and Esc cancels. Ctrl+R reloads settings, `?`
shows help, and Esc clears the filter before closing. The [slash list](terminal-ui.md#settings-in-the-slash-list)
finds these settings too: type `/bell`, go down to a setting and press Enter.

A setting with a known set of values opens a chooser instead of a text box. Each row names
a value and says in one line what it does; `(current)` marks the value in force and
`(default)` the profile's default, and the chooser opens on the current value. Typing
filters by name or description, Up and Down move and wrap, PgUp and PgDn move ten rows,
Home and End jump to the ends, Enter chooses and Esc cancels. The lists come from the
gateway's schema plus a table built into Talaria for keys the schema types as plain text;
that table also corrects schema lists that name values Hermes does not read, such as
`terminal.modal_mode`. A value set outside the list shows as
`<value> (current, not in the list)`, and Enter on it keeps it unchanged. A stored spelling
Hermes reads as a listed value, such as `priority` for `fast` in `agent.service_tier`, marks
that value's row as `fast (current, saved as priority)`, and Enter on it keeps the stored
spelling. Where Hermes ignores case and spaces, as for `agent.service_tier`,
`browser.engine`, `desktop.disable_gpu` and `display.personality`, so does the chooser; for
`display.language` it also reads `_` as `-` and a regional code such as `de-BE` as its
language, `de`. `display.language` lists the languages Hermes ships, such as `en`, `de` and
`zh-hant`; a language pack's own code goes in `Type a value…`. Where Hermes also
takes values outside the list, such as plugin names or voice names, a last row
`Type a value…` opens a text box that starts with the filter text. The command form below
accepts the same values, and its refusal names them: `Choose one of: auto, managed, direct.`

A setting that takes several values, such as `display.status_bar.fields`,
`display.runtime_footer.fields` or `discord.server_actions`, opens the same list with a tick
box on each row: `[x]` is ticked and `[ ]` is not. Space ticks or unticks the row, Enter keeps
the ticks as they stand, wherever the cursor is, and Esc drops them. Typing still filters.
A first row such as `Default set (empty list)` clears every tick. A listed value that the
list lacks, such as a field name a newer Hermes added, stays ticked as
`<value> (not in the list)` until you untick it. Where the order is the order shown, as in
the runtime footer, a new tick goes last, and `Edit as text…` opens the list as comma
separated text to reorder it. `discord.server_actions` is a string in Hermes, so its ticks
are saved as one comma separated string; the other keys save a list. `toolsets`,
`agent.disabled_toolsets` and `skills.auto_load` tick the profile's own toolsets or skills,
fetched like the lists below, and an `Own entries…` row opens the list as comma separated
text for names the list lacks.

A setting that takes one of a few words or something of your own lists the words and ends
in a row that opens a text box. `agent.tool_use_enforcement`, `agent.execution_guidance` and
`agent.intent_ack_continuation` take `auto`, `true`, `false` or an `Own list…` of model name
parts, saved as a list; `true` and `false` are saved as booleans, not text.
`agent.agent_cache.memory_high_mb` takes `auto`, `off` or a `Number of MB…`, and
`approvals.approvers` takes `*`, `Requester and admins only` (an empty list) or an
`Own list…` of user ids. A list or number already stored shows as `custom: … (current)`, and
`Own list…` opens a text box that starts with it.

A number whose range Hermes states, such as `compression.threshold` (0.0 to 1.0) or
`compression.max_attempts` (1 to 10), shows `range … · step … · unit` above its text box.
Up and Down change it by one step and stop at the ends. Enter refuses a value outside the
range with a line such as `Enter a number from 0.0 to 1.0.`. A setting that Hermes leaves
unset by default and whose blank value means "not set", such as `agent.run_budget_seconds`,
takes a whole number or stays blank; blank is saved as `null`. A number with no stated range
keeps the plain text box, and Talaria adds no range of its own.

Some lists differ per machine or profile: skins, personalities, terminal backends, dashboard
themes, context engines, toolsets, skills and the profile names the kanban keys take. Their choosers show the
built-in names at once with a `Loading the list…` row and add the profile's own names when
the gateway answers. Skins and personalities come from slash completion on the session
connection; backends (with a setup status), themes and context engines come from the
dashboard routes with the profile's own ticket, as do toolsets and skills; profile names are
the ones the gateway serves. Keys that share a list, such as the two kanban keys, share its
answer. If the list cannot be read, the row says
`Could not load the list (<reason>). Showing built-in names. Ctrl+R retries.` and the
chooser stays usable. These hints name the first key bound to `settings_reload` that a chooser takes, and leave
it out when there is none: a plain or Shift character types into the filter instead. Until the list arrives, a current value that no built-in name matches
shows as `<value> (current)`, and the cursor stays on the same value when the list merges. In a chooser, the `settings_reload` binding (Ctrl+R) asks for its list
again instead of reloading every setting. A list is kept while settings stay open.
The `/configure` helper checks each proposed setting against the same lists the chooser
offers, including a list already fetched and the value held now. Pending edits require
confirmation before closing. Ctrl+Z suspends as usual.

Secrets are fully masked. `r` reveals a selected secret once for ten seconds or until the
next key. While editing a secret, Alt+R reveals it once; plain `r` inserts text.
Reviews and saved notices never reveal a secret. Environment references,
values containing secrets, unsupported types, and the keys that the model roles and provider
screens write (the main model and its fallbacks, the provider, model, endpoint, protocol and
reasoning effort of the subagents and helper tasks, the Mixture of Agents presets) are
read-only on this screen. The behaviour keys beside them, such as the subagent limits in
`delegation.*` and the timeouts in `auxiliary.*`, are edited here. A save that holds
`display.language` also asks Hermes to keep the language key, so choosing English is not
dropped as a default. Settings need a terminal at least 60 columns by 12 rows.

`/config display.compact=true display.skin="mono"` prepares multiple changes for review.
Quoted values support escaped quotes and backslashes. Unknown keys or invalid values reject
the whole command. Enter applies; Esc discards and closes. Enter secrets through the form:
commands containing a secret assignment are refused and excluded from prompt history.

`cancel` clears the draft; on an empty draft it stops the running turn; with nothing running, two
presses within 2 seconds exit. The `completion_*` keys apply only while a list is open, and a tab
inside pasted text is kept. `toggle_tasks` shows the task checklist; `attach_clipboard_image`
attaches the clipboard's image. `attention_next` (Alt+A) starts a triage pass through waiting
background requests, oldest first. `workflow_view` (Alt+W) opens the latest workflow run this window saw
start after a Hyper-routed prompt in the foreground session, or the run list when it saw none. The block
leaves out 31 action names. 22 of them are only in [keybindings](keybindings.md), such as `focus_help`
and the keys of the workflow run view. The other 9 are the model picker keys: `model_picker` Alt+P,
`effort_down` and `effort_up` Left and Right, `model_scope` Ctrl+G (also new sessions),
`model_favourite` Ctrl+F, `model_refresh` Ctrl+R, `model_chips_next` Tab,
`model_chips_prev` Shift+Tab, and `model_details` F2 or Ctrl+E. The chips change the list view
(All, Starred, Configured, Needs setup); Ctrl+G still changes whether a choice is saved for new sessions.
Shift+Up and Shift+Down jump between visible groups. Enter on a provider heading expands or
folds it. Shift+Left folds the selected model's provider. Searching includes folded models.
Ctrl+F marks a model in place in the provider list.
These actions resolve before composer keys while the picker is open. The `/effort` selector
uses the same `effort_down`, `effort_up` and `model_scope` keys, so a rebinding applies to both.
Typing always filters,
including letters and digits; Ctrl+U clears. Esc closes full details first, then clears the filter,
then closes the picker. Full details only scroll and never confirm, star or save anything.
macOS may reserve F2, so Ctrl+E is an equivalent, rebindable default. Conflicting bindings produce
a notice. Plain typing, navigation, Enter, Escape, Ctrl+C and Ctrl+U are reserved in this picker;
an override that would take one of those keys is refused with a notice. A confirmation card takes
Enter or `y`, Esc or `n`.

The transcript (`transcript_open`, Ctrl+O, which also closes it) has its own key context: plain
letters there never reach the draft. `transcript_open` is checked before the transcript keys, and
the key names that screen prints are the built-in defaults. Esc leaves the search field, clears
the search, then closes the transcript. Across overlays Ctrl+C interrupts the foreground turn
and keeps the current field or selection. Ctrl+Z suspends to a shell with job control and
`fg` returns to the overlay. The session picker has its own keys (`j` moves down there and picks
JSON in its export dialog); `session_picker_open` has no default; Esc and Ctrl+C are fixed. `picker_source`
changes between Hermes, Claude Code and Codex, and `picker_open_copy` opens the copy that the question
before a [copy](coming-from-other-agents.md#go-on-with-an-old-conversation) names.
`picker_end` ends the selected session and `picker_archive` archives it, each after one question.
`picker_archived` changes to the archived conversations and back; there `picker_archive` takes one
back without a question. `picker_undo` takes back what was archived last, until the next action.

With a local gateway and the fleet enabled, Alt+L (`fleet_view_open`) or `/fleet`
opens the fleet list. Set `fleet_view_open = []` under `[keys]` to remove the
shortcut. The status line shows the `attention_next` key beside the waiting
count when space allows. Set `attention_next = []` to remove that shortcut
and its hint while keeping the count.

The fleet overlay has its own key context.
`fleet_peek` attaches and shows a session (moving the cursor never does), `fleet_reply` queues a
prompt behind its running turn, `fleet_steer` hands the text of the reply line [to that turn](terminal-ui.md#reply-to-a-session-from-the-fleet-or-steer-it), `fleet_stop` asks first and stops on a second press,
`fleet_end` and `fleet_archive` ask first and end or archive the session, `fleet_undo` takes back
what was archived last until the next action,
`fleet_answer` hands keys to the peeked card, and `fleet_open` makes the row the foreground
session. Esc returns from answer focus to the list. Ctrl+C acts on the foreground session.
`fleet_new` opens a dialog that starts a background session (`talaria --bg` from a shell does the
same), and `fleet_new_worktree` starts it in a new git worktree at `.worktrees/talaria-<name>` on
the branch `talaria/<name>`, cut from freshly fetched `origin`. Files listed in `.worktreeinclude`
are copied into the tree, but folders listed there are links to the main checkout's, so edits in
them are shared; uncommitted changes in the main checkout are not carried into the tree. To start from
another branch or a pull request, use [`--base`](guide.md#start-from-another-branch-or-a-pull-request) in a shell.
`fleet_review` (`v`) on a fleet row, or `/changes` for the foreground session, opens a review of
the session's folder: `review_scope` switches between uncommitted changes and the branch's
commits (read-only), `review_stage`, `review_stage_all` and `review_unstage_all` stage
([one hunk at a time](terminal-ui.md#stage-a-single-hunk) in the diff),
`review_discard` discards one file, or one hunk, on a second press, `review_commit` opens a message editor
(`commit_submit` commits, `commit_draft` asks the session's own model for a message),
`review_push` pushes the branch to `origin` (never forced, never the default branch) and
`review_pull_request` opens a draft pull request with `gh`; `review_open_pr` opens it in the
browser and `review_refresh` reloads. Esc backs out of the current editor or review.
Press **e** (`review_open_file`) to open the selected file in your editor.
The editor starts at the first added line at or below the top of the diff.
Past the last addition, it starts at the first addition in the file. With no
new line number available, Talaria uses line 1. Exit the editor to return to
the review. Only local files inside the reviewed checkout can be opened.

A key is modifiers (`ctrl`, `alt`, `shift`, `super`, each once) and one key joined by `+`, in any
case: a character, `enter`, `esc`, `tab`, `backspace`, `delete`, `insert`, arrows, `home`, `end`,
`pageup`, `pagedown`, `space`, `plus` or `f1` to `f24`. A printable key needs `ctrl`, `alt` or
`super`; an uppercase letter means Shift. A key you wrote beats a default; between two you wrote,
the earlier action keeps it and the other gets a notice. Shift+Enter needs the Kitty keyboard
protocol, so Ctrl+J and Alt+Enter are the portable newline keys. No default uses F1 or Ctrl+B.
F2 opens `model_details` or `providers_details`; Ctrl+E is their portable alternative.
Ctrl+S is reserved for `commit_submit` in the review's commit editor,
`providers_save` in an endpoint form and `mcp_save` in an MCP form;
binding them works, with a notice.

## Providers

`/providers` opens All; `/providers keys`, `/providers accounts` and `/providers endpoints`
open those scopes. Tab and Shift+Tab keep the filter while changing scope. The configurable
`providers_details` action opens read-only full details with F2 or Ctrl+E; macOS may reserve F2.
Printable browse keys always filter. Escape closes details, a card, the filter and then the dialog
in that order. Credential previews appear only inside a key card. See the
[terminal guide](terminal-ui.md#providers) for setup steps and returning to the model picker.

## Approvals and working folder

The status line reads `approvals: manual` or `smart` (the profile's mode, bypass off), `off` (the
profile asks for nothing), `off (this session)` (the bypass is on) or `unknown` (a read failed or a
change was not confirmed). `approvals_toggle` (Shift+Tab) switches only this session's bypass and
does nothing while the profile's mode is `off`. Talaria reads both when a session opens, a turn
ends, after a reconnect and after Hermes's `/yolo` or `/approvals`. A mode that is changed anywhere
else, in another window, with `hermes config set` or in the file, shows within seconds. While
Talaria reads it, the line says nothing about approvals. Hermes reports neither a changed bypass
nor a mode that an administrator pins while it runs, so those show after the next turn. A gateway
started with `--yolo` is not visible: the line may say `manual` while Hermes approves everything.

```text
/permissions                    show this session's setting, the profile's mode and the bypass
/permissions rules              list saved rules and review removal of an allowed rule
/permissions manual|smart|off   set the profile's mode, for every session of the profile
/permissions session off        approvals off for this session only
/permissions session default    this session follows the profile's mode again
```

`/permissions off` affects every session of the profile, so it asks first: the same command within
30 seconds sends it, and any other `/permissions`, the toggle, a session change or a reconnect
cancels. `/cd` shows the session's folder; `/cd <folder>` moves the session and keeps the
conversation. `/cd -` moves the session back to the folder it was in before its last move, and
running it again moves it back to the folder it just left, like `cd -` in a shell. If there is
no earlier folder, `/cd -` says there is no previous folder and moves nothing. Like every
`/cd`, it checks the folder exists and is refused while a turn runs. `~` is your home,
`~name` is refused, and a relative path starts from the session's folder. Talaria checks the
folder exists; Hermes decides. `/cd` is refused while a turn runs: wait, or press Esc.
Tab [completes folder names](terminal-ui.md#folder-names-after-cd) after `/cd`.

`/permissions rules` reads the session profile's `command_allowlist` and `approvals.deny`
through the local dashboard. Edit blocked rules in `/config`. Select an allowed rule with
Up or Down and press `x` or Delete to review every exact match. Esc cancels. Enter in
the review checks for changes, writes only `command_allowlist` if it still matches the
reviewed list, then reads it back. See [Saved approval rules](terminal-ui.md#saved-approval-rules).

Removal takes effect immediately for new approvals in every session of the profile.
Each running session keeps any approval it already granted until that session ends.
If another client adds an entry between the last comparison and the write, the write
replaces that entry along with the list. The read-back cannot reveal the loss. Hermes
asks again the next time a command would have used the lost entry.

## Doctor

Use `/doctor` in Talaria or `talaria doctor [--profile NAME] [--json] [--restart [--yes]]`
to check the gateway. The selected profile defaults to `default` on the command line. A restart
requires confirmation; `--yes` provides it for scripts. The [JSON format](formats/doctor-v1.md)
describes the machine-readable report. [Exit codes](formats/exit-codes.md) are 0 for success, 1 for a failed check or
restart, 2 for invalid arguments, 3 when restart confirmation requires a terminal or `--yes`, and 4 when confirmation is declined.
`/doctor` works with the Hermes on this computer only. On a [remote gateway](remote-gateways.md#which-pages-work-remotely)
it names the command that checks the remote, `talaria doctor --remote NAME`.

For a local gateway, **Model** checks the selected profile's model route and credentials.
An explicit failure exits 1. Check `hermes auth` or run `hermes setup` to repair the route.
**MCP servers** reports Model Context Protocol server status. A failing server gives a
warning. Inspect it with `/mcp` or run `hermes mcp test <name>`. Talaria asks for both
checks on the same profile connection without sending a prompt or starting sign-in.
A refused, unavailable or timed-out check is informational.

Even offline, **Talaria settings** reports problems in `~/.talaria/config.toml`. Run
`talaria config check` for details. **Flight recording** shows the effective recording
mode and marks a fail-safe fallback. Use `talaria flight status` to inspect the store.

## Profiles

`/profiles` opens the profile list without changing the foreground session. It joins the installed profile roster with the gateway's served and parked names and the optional host
topology. Labels distinguish served, parked, stopped, own gateway, not served, starting, and
not discovered. Each row gives a next step; Talaria does not run those fix commands. The Profiles entry in `/config` opens the same overlay.

`talaria profiles [--json] [--profile fixture] [NAME...]` lists the same states without creating
a session or starting a gateway. Names are normalized and deduplicated in the order supplied.
The [profile list](formats/profiles-v1.md) always includes a `warnings` array.
A missing gateway exits 1. An unknown requested name exits 2 and prints no table
or JSON. See [profile exit codes](formats/exit-codes.md).

The overlay refreshes when opened, on `r`, and after its own writes. `R` requests a rescan only
after `y` confirms: serving new profiles can also start their messaging bots. `n` creates a
profile after validation and review, `e` edits its description, and `s` opens its soul in the
configured external editor. Soul edits are reviewed and checked against a fresh copy before
saving. A concurrent change keeps the unsaved edit in memory for the next `s`. Skills, toolsets, and Model Context Protocol servers are shown here without edit controls.

Select the served `default` profile and press `N` to edit its display name on a local or
remote gateway, even while connected to it. Enter saves the name and Esc cancels.
To clear the label, press Ctrl+U and then Enter. Talaria removes control and invisible
formatting characters and trims the name before checking the 64-character limit.
The list and details show a custom label such as `Mac Studio Root (default)`. The status
bar shows the connected profile's custom label, falling back to the profile name for
named profiles. An unlabeled `default` takes no space. The folder, startup setting and
`--profile default` stay the same. If the gateway refuses the change, the list stays
open with a warning and keeps the previous label.

`d` deletes the selected profile. The confirmation lists what Hermes removes (config, API keys,
memories, sessions, skills and cron jobs), says that Hermes stops the profile's gateway first,
and sends nothing until you type the profile's name, as `hermes profile delete` asks. `N`
on a named profile renames its folder. The new name passes the same checks as a created one.
Both operations require a local gateway that serves the profile and can issue a ticket
for it through its control socket. Talaria protects the default profile and the connected
profile from deletion and folder renames. Hermes also protects the profile its gateway
started from. When Hermes deletes a folder but still needs to clear the profile's session
identity, the notice shows the command to finish the cleanup.

While Hermes works on a delete or rename, which can take up to a minute, the panel under the
list shows one line such as `Deleting fixture: Hermes is stopping its gateway (12 s).` and the
row reads `deleting` or `renaming`. Until Hermes answers, every key that acts on that row
(models, connect, description, soul, rename, delete) answers with one line such as
`fixture is being deleted. Wait until Hermes answers.` A deleted profile leaves the list at once,
and a renamed one takes its new name and reads `starting` until the gateway serves it, reading the
list again on its own as a create does; a profile that is already gone says so and the list is read
again. In a terminal under 100 columns, the detail of a row still opens during the request and
shows the same line at its top. The create notice drops its `Waiting for the gateway to serve it...` part as soon as the
list shows the new profile served.

Enter or `m` on a served profile opens its `/models` page: the main model, fallbacks, helper
(auxiliary) models, subagents and mixture of agents of that profile, even when Talaria is
connected to another one. Closing that page returns to `/profiles`, and a main model saved there
shows in the list at once. `c` asks first, then starts
a new session on the selected profile in the current folder; the previous session keeps running
in Hermes and `/resume` returns to it. The connection lasts for this run; to start on a
profile next time, launch with `talaria --profile` and the profile's name. Both keys refuse a profile the
gateway does not serve, and `c` refuses the profile Talaria is already connected to. The detail
panel lists these keys and marks the connected profile.

These bindings apply only inside the profiles overlay. Text fields reserve ordinary editing
keys, Tab, Shift+Tab, and Ctrl+U; Esc leaves the innermost panel before closing the overlay.

The default bindings are included in the `[keys]` table above.

## Voice

Without further settings, voice uses the microphone and speaker of the machine that Hermes
runs on. This gateway voice needs a local gateway; Talaria refuses it on a remote one.
[Client voice](#client-voice) uses the devices of your own computer and also works with a
remote gateway if you allow it. [Privacy and data](privacy.md#voice-when-talaria-listens-and-where-the-sound-goes)
says when Talaria listens and where the sound goes.

Enable voice for the current session with `/voice on`, then press `Alt+R` to start or stop
push-to-talk. `/voice off` disables session capture, and `/voice status` reports the
session mode, key binding, and gateway requirements. Configure the key with
`[keys] voice_record`; an empty binding disables the shortcut.

While the microphone is open, every view shows `REC` with the time. In a full-screen view it
stands in a line of its own at the bottom, with the keys that end it. `Esc` ends the recording
and does nothing else: the view, a question that waits for your answer and your draft stay as
they are, and the next `Esc` is theirs again. The record key ends it too, and keeps your words.
`Ctrl+Z` ends the recording before Talaria goes to the background. An external editor does not
open during a recording; Talaria names the key that ends it.

A transcript is sent immediately when the gateway's `voice.submit_mode` is `direct`
and the composer is empty. Otherwise it is appended to the draft. Hermes writes down every
gateway recording, also one you ended with `Esc`; those words go into the draft and are never
sent by themselves.

`/voice read on` and `/voice read off` control spoken replies for the current session.
`/voice stop` ends the reply that is being read and leaves read-aloud on. `/voice read off` and
`/voice off` end it as well, and both turn read-aloud off. With gateway voice, Hermes then ends
all speech on that gateway, also speech another program asked for, so Talaria asks for it only
after it asked the gateway to speak itself. Hermes can take many seconds to confirm. A Hermes
that cannot do it gets you the sentence "Gateway speech cannot be stopped once it has started."

If the connection drops during a gateway recording, Talaria tells Hermes to stop once it is
connected again, unless you left the session. Words that still come go into the draft. When you
leave a session while Hermes records for it, the recording is stopped and its words are not kept.

```text
[voice]
read_aloud = false
speak_max_chars = 1500
```

`read_aloud` is the default for newly attached sessions. `speak_max_chars` accepts
whole numbers from 100 to 10000; longer replies are shortened before being sent for
speech. Invalid values produce a configuration notice and use the defaults. With client voice,
`read_aloud = true` waits for `/voice on`; `/voice read on` reads replies without it.

### Client voice

The client backend owns workstation helpers and uses the selected Hermes profile's
speech services. The architecture is recorded in the
[voice architecture decision](engineering-journal/DECISIONS.md#voice-architecture-workstation-devices-and-hermes-speech-services).

Client voice needs a program that records and one that plays. These commands use FFmpeg with
`ffplay`, which you install yourself, and `bash`. Paste the lines for your system.

macOS:

```text
[voice]
backend = "client-bridge"
capture_command = ["bash", "-c", "exec ffmpeg -loglevel quiet -f avfoundation -i :default -ac 1 -ar 16000 -f wav - < <(read -r _; echo q)"]
playback_command = ["ffplay", "-nodisp", "-autoexit", "-loglevel", "quiet", "-"]
```

- The recorder was tried with a tone on Linux, not on a Mac and not with a real microphone. macOS
  asks once whether your terminal may use the microphone.
- The player was tried on Linux with a sound file and no loudspeaker, not on a Mac.

Linux, with PulseAudio or PipeWire:

```text
[voice]
backend = "client-bridge"
capture_command = ["bash", "-c", "exec ffmpeg -loglevel quiet -f pulse -i default -ac 1 -ar 16000 -f wav - < <(read -r _; echo q)"]
playback_command = ["ffplay", "-nodisp", "-autoexit", "-loglevel", "quiet", "-"]
```

- The recorder was tried with FFmpeg 6.1.1 and a tone, not with a real microphone.
- The player was tried with a sound file and no loudspeaker.

The recorder needs `bash`, not `sh`, and the word `exec`: FFmpeg is then the program that Talaria
started, so nothing is left running when Talaria ends it. For another microphone, replace the
word after `-i`.

You can use other programs. Command settings are argument arrays, executed directly without a shell. The capture
helper writes WAV audio to standard output, accepts `stop` followed by a newline on
standard input, then finalizes the recording and exits with code 0. It has 5 seconds for that
when it has already sent sound, as FFmpeg has, because a sound card can be slow to close. A helper
that has sent nothing yet has 1.5 seconds. The status line shows `transcribing…` meanwhile. After
that Talaria ends the helper and uses the sound that arrived. Capture ends automatically
after 120 seconds, and audio is capped at 16 MiB; both limits are fixed. The playback helper
reads the audio returned by Hermes on standard input and exits at end of file. The device, sample
rate, channels and audio format have no settings of their own: put them into these commands,
as arguments of your helper. Talaria installs no helper and has none built in.

Without `capture_command` the record key starts nothing and names the setting. Without
`playback_command`, or when that program is not there, no text goes to a speech service, because
nobody could hear it; Talaria says so once in a session. After a player has failed, nothing more
is sent until you change the setting or type `/voice read on`. `/voice status` tells a helper that
is `not set` from one that has `failed`.

| `[voice]` key | Default | What it does |
|---|---|---|
| `backend` | `hermes-gateway` | `client-bridge` uses your own helpers and the speech services of the Hermes profile. |
| `capture_command` | empty | The command that records, as an argument array. |
| `playback_command` | empty | The command that plays, as an argument array. |
| `remote_audio` | `false` | `true` lets client voice send recordings to a remote gateway. |
| `client_submit_mode` | `draft` | `draft` puts your words into the message box. `direct` sends them at once if the box is empty. |
| `render_mode` | `strip` | `strip` reads the text of a reply. `digest` reads a short result, without another model call. |
| `read_aloud` | `false` | Read finished replies aloud. |
| `speak_max_chars` | `1500` | The longest text that is read, from 100 to 10000 characters. |

`client_submit_mode` is for client voice only. The gateway backend follows the
`voice.submit_mode` of Hermes. `/voice status` reports the selected backend, observed helper
and relay status, and remote opt-in.

`Esc`, `/voice stop`, `/voice off`, `Ctrl+Z`, a session switch and a lost connection throw a
client recording away. The record key sends it to be written down. When a view covers the chat,
the words go into your draft and a line at the bottom of the view shows them until the next key.

With a remote gateway, the microphone and speaker are still those of your own computer. Connecting
to it does not allow audio by itself: set `remote_audio = true`, then use `/voice on` and
`Alt+R`. Without that setting Talaria does not record there and reads nothing aloud, and the menu
names the setting. When
something fails, Talaria does not change the backend or send the sound anywhere else.

Talaria sends a recording to `POST /api/audio/transcribe` of Hermes and the text to read to
`POST /api/audio/speak`. It uses no streaming routes, never calls a speech provider itself and
stores no speech-provider keys. Choose the provider, model and voice in the Hermes profile.

Client voice can also speak alerts. List the kinds in `[notifications] speech`: `needs_you`,
`done` or `failed`. The list is empty by default. Spoken alerts need client voice switched on and
follow the same rules and quiet windows as the other channels. To hear alerts without replies,
keep `read_aloud = false`, or type `/voice mode alerts` for the current session.

`/voice mode full` reads replies as `strip` does, and `/voice mode summary` as `digest` does.
A mode applies to the current session and changes neither this file nor Hermes. No mode
switches on spoken alerts or read-aloud.

`/voice stop`, `/voice read off`, `/voice off`, `Esc` in the chat and the record key stop what client voice is
reading. Talaria ends the player, drops the text that is still waiting, and starts no recording
until the player is gone. The sound card can play a little longer. If the player does not end,
Talaria says so and does not record.

At recording start, bind the selected queue item, else the selected fleet row,
else the foreground session. A fleet transcript becomes a draft in that row's
reply editor and Enter uses its own Hermes or Agent Client Protocol (ACP)
backend. Permission answers always require Enter. A focus change or stale target
cannot redirect the transcript into another row.

## Coming from 0.6

The `profiles` and `connections` tables, 0.6 settings this release does not know, the `[status]`
column settings and the 0.6 `[keys]` names (`toggle_inspector`, `agents`, `commands`, `models`,
`profiles`, `config`, `follow`, `replay_*`) are ignored with notices. Remove an `interrupt` line
set to Ctrl+S, or Esc stops interrupting. The repository file `./.talaria/config.toml` and the 0.6 `TALARIA_*` overrides are gone.

## External ACP agents

Talaria can start configured Agent Client Protocol (ACP) agents from the fleet view. Each agent
runs as a subprocess of Talaria; Hermes sessions continue to use the Hermes gateway. Sessions
started elsewhere and sessions from earlier Talaria runs are not reopened.
[Other vendors' agents](external-agents.md) has recipes for OpenCode, Claude, Codex, Antigravity,
goose and Gemini CLI.

Add one table per agent to `~/.talaria/config.toml`:

```text
[[acp.agents]]
id = "example"
display_name = "Example Agent"
command = "example-acp"
args = []
# auth_method = "agent-login"
allow_fs = false
allow_terminal = false
```

The `id` is a unique lowercase letter or digit followed by lowercase letters, digits, or hyphens,
up to 32 characters. The first valid entry with an id wins. An omitted or empty display name uses
the id. `command` is an existing executable; `args` is a list of separate arguments. Talaria
executes the configured command directly and never installs it or invokes a shell for it. Do not
put credentials in this configuration. An optional `auth_method` names an agent-advertised,
agent-mediated method; the agent manages its own credentials.

Filesystem and terminal capabilities are off unless enabled for that agent. They do not limit the
tools that an agent [brings itself](external-agents.md#read-this-first). File access is confined
to the selected session directory. Enabled terminal commands use that directory or a directory
inside it, inherit only `PATH`, `HOME`, `TERM`, `LANG`, `LC_ALL`, and `TMPDIR` when present, and
are stopped when the session ends. Agent permission requests appear in the fleet needs-you queue;
Talaria does not answer them until you choose an offered option. Stopping a turn cancels pending
permission requests.

Use `talaria acp agents` to check executable availability, or `talaria acp agents --probe` to also
check the version handshake without creating a session. From the fleet view, start a new session
and choose an `acp:` agent in the profile selector. Set its working directory and an optional first
prompt. Its row shows the agent name, and its peek shows its transcript and permission choices.
See [agent exit codes](formats/exit-codes.md) for probe and configuration failures.

## Configuration tables

The default block above is authoritative for the settings it shows. It does not show every key action; the next section says where the others are. Invalid values use the documented default and produce a notice; the application continues to start.

### `keys`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| action name | string or list of strings | built-in bindings | valid chord names; an empty list unbinds | see [keybindings](keybindings.md) |

`[keys]` accepts 420 action names. The default block holds 385 of them: 384 set to their default
keys and 1 as a comment, `toggle_vim`, which has no default key. They include all 157 names that
belong to a single screen, such as the settings screen or the scheduled jobs screen.

The block leaves out the other 35:

- 9 model picker names. The [Keys](#keys) section names each one with its default keys.
- 26 names that only [keybindings](keybindings.md) lists.

[Keybindings](keybindings.md) lists 254 names, with what each one does. It leaves out the model
picker names and the single-screen names, except for those of the capabilities screen, the scheduled
jobs screen, the page of shell hooks, the group chats and the Learned tab, so the two pages together
cover all 420.

### `editor`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `command` | string | empty | see the section above | empty |
| `open_command` | string | empty | editor command with file and optional line arguments | `code --wait {file}` |

`open_command` applies only to **e** in the changes screen and to
[`/instructions`](terminal-ui.md#instruction-files). Leave it empty
to use the same editor as Ctrl+G. For `vi`, `vim`, `nvim`, `nano`, `emacs`,
`micro`, `hx` and `kak`, Talaria adds a line argument such as `+42` before
the absolute file path. Other editors receive just the path after their
configured arguments.

To override this, set `open_command` to the complete command, for example
`open_command = "code --wait {file}"`. Use `{file}` exactly
once and optionally `{line}`, each as a separate argument. Talaria splits
the command before inserting the path and line number and runs it directly
without a shell. For a graphical editor, include its wait flag so Talaria
resumes when you finish editing.

### `history`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `save` | boolean | true | true or false | true |
| `up_walk` | string | all | all, prompts | prompts |

`up_walk` chooses what Up and Down step through in the composer. `"all"` walks every saved
line. `[history] up_walk = "prompts"` passes over slash commands such as `/model`, and keeps
a prompt that starts with a path, such as `/usr/bin is missing`. Slash commands are still
saved and Ctrl+R still finds them. Any other value is reported at startup and read as
`"all"`; unlike `save`, a bad value here changes nothing else.

### `notifications`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `bell` | list | needs_you, failed | see the section above | needs_you, failed |
| `desktop` | list | needs_you, done, failed | see the section above | needs_you, done, failed |
| `speech` | list | empty | needs_you, done, failed | needs_you |
| `done_after_seconds` | integer | 20 | 0–86400 seconds | 20 |
| `fleet_needs_you` | string | all | see the section above | all |
| `fleet_finished` | string | watched | see the section above | watched |
| `when` | string | always | always, unfocused | unfocused |

### `herdr`

The [exit code for the retired panes command](formats/exit-codes.md) is independent
of the seat settings below.

`[herdr] report_state` (default true) sends `idle`, `working`, `blocked`, `done` and
`error` as a status record to a terminal that answered the startup probe and writes the
owner-private [seat sidecar file](formats/herdr-seat-v1.md) when `HC_TERMINAL_ID` is set.
`report_state = false` writes neither. `[herdr] allow_hc_slash_commands` (default true)
unwraps leading slash commands from local bracketed-paste `<hc from="...">...</hc>` envelopes;
false submits unwrapped bodies as plain prompt text. The retired polling keys (`enabled`,
`binary`, `poll_interval_ms`, `workspace_filter`) produce non-fatal notices and are ignored.

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `report_state` | boolean | true | true or false | true |
| `allow_hc_slash_commands` | boolean | true | true or false | true |

### `composer`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `vim` | boolean | false | true or false | true |
| `paste_collapse_lines` | integer | 5 | non-negative | 5 |
| `paste_collapse_chars` | integer | 2000 | non-negative | 2000 |

### `status`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `command` | string | not set | a program and optional arguments | `status-script` |
| `interval_seconds` | integer | 5 | 1–3600 seconds | 5 |

### `environment`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `allowlist` | list | `[]` | environment variable names | `EDITOR` |

### `theme`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `mode` | string | auto | auto, light, dark | auto |
| `follow_hermes_skin` | boolean | true | true or false | true |
| `colors` | string | auto | auto, truecolor, 256, 16, none | auto |
| `file` | string | unset | A [built-in or custom theme](themes.md). Identifiers start with a lower-case letter or digit and allow up to 64 lower-case letters, digits, underscores or dashes. | homebrew |
| `profiles."<profile-id>".file` | string | unset | same identifier rules; overrides `file` for this profile | quiet-amber |

### `ui`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `reduced_motion` | boolean | false | true or false | false |
| `work_panel` | boolean | false | true or false | false |
| `menu_bar` | boolean | false | true or false | false |
| `mouse` | boolean | false | true or false | true |
| `reasoning` | string | collapsed | collapsed, full | full |
| `tool_verbosity` | string | compact | full, compact, quiet, off | full |
| `startup_header` | string | full | full, compact, off | compact |
| `fold_read_only` | boolean | true | true or false | false |
| `fold_repeated_calls` | boolean | true | true or false | false |

`mouse` enables wheel navigation in the transcript and workflow views. Use
`/layout mouse` to toggle it in a running client. In a run,
click a branch or an agent to select it. Ordinary chat keeps native text selection and scrollback.

`work_panel` enables the optional full-screen workspace at startup. Alt+D
(`layout_panel`) and `/layout panel` change the current view without saving this
file. An invalid value produces one notice and uses false. The optional `menu_bar`
setting controls the startup menu. Alt+I and `/layout bar` toggle it for this view;
`/layout menu` focuses it or opens a temporary menu. See [terminal views](terminal-ui.md#optional-workspace-and-work-panel)
for the docking thresholds and scrollback tradeoff. Set `layout_panel = []` under
`[keys]` to unbind the shortcut, or replace its chord. Conflicts with another
effective binding produce a notice; `/layout panel` remains available.

`reasoning` sets how the main screen and the optional full-screen workspace draw the model's
thinking. `collapsed` draws each
reasoning block as one dim line that names its length and the key that opens the transcript
view, such as `∴ thinking (+34 lines, Ctrl+O to view)`, or
`∴ thought for 12s (+34 lines, Ctrl+O to view)` when Talaria saw the block stream. `full` draws
every line, as earlier versions did. A turn whose only output is its reasoning is drawn in full
either way. `/thinking`, `/thinking collapsed` and `/thinking full` change the current view
without saving this file; scrollback already written keeps its form, while the workspace redraws
every block in the new form. Talaria never asks Hermes
to stop sending reasoning, so the transcript view (Ctrl+O) always holds the full text. An
invalid value produces one notice and uses `collapsed`.

`tool_verbosity` sets how Talaria displays tool calls in the conversation.

| Mode | What appears after a tool succeeds |
|---|---|
| `full` | The tool header and a preview of shell or code output |
| `compact` (default) | A single header for shell or code calls, plus any required approval note |
| `quiet` | A count for consecutive routine successes |
| `off` | No routine successes when approvals are confirmed on. With approvals off, an auto-approved count points to Ctrl+O. Unconfirmed settings keep a count visible. |

Use `/verbose` or `/tools` with a mode, or leave off the argument to cycle through
`full`, `compact`, `quiet`, and `off`. The command changes Talaria's current view and
leaves this startup setting in place. The workspace redraws its history immediately.
In inline mode, the setting applies to live output and future scrollback, and existing
scrollback keeps its display. Failed tools, approval prompts, and specific saved-rule
provenance remain visible in every mode. Ctrl+O opens the full transcript and
`/permissions log` shows the safety audit. An invalid setting produces one notice
and uses `compact`.

When the status bar shows that approvals are off for this session, Talaria leaves
the matching note off individual calls. If the status bar runs out of space, the
note returns on each affected call. Profile warnings and approval notes from
Hermes always stay with the call.

`startup_header` controls the density of the Adaptive Startup Cockpit shown on an empty
conversation in both inline mode and the optional workspace. `full` renders the two-zone
7-row cockpit when the terminal is at least 22 rows by 64 columns, stepping down to the
compact band at 16–21 rows or 20–63 columns and hiding below 16 rows or 20 columns.
`compact` caps the cockpit to the 2–3 row band; `off` hides it completely. An invalid value
produces one notice and uses `full`. See [terminal views](terminal-ui.md) for what the
cockpit shows.

In `compact` or `full`, `fold_read_only` draws each run of two or more consecutive successful read-only tool calls,
such as file reads and searches, as one `Explored` receipt. See
[terminal views](terminal-ui.md#tool-receipts-and-permissions-log) for the receipt and the
calls that never fold. `false` keeps one receipt per call. Either way, while a turn is still
reading, its finished read-only calls wait in the live region and reach scrollback together
when something else happens, so a run never reaches scrollback half folded. An invalid value
produces one notice and uses true.

In `compact` or `full`, `fold_repeated_calls` draws two or more consecutive successful calls of the same tool of a tool server or
connector as one receipt with their number, such as `Lab · echo · 12 calls`. See
[several calls of one tool](terminal-ui.md#several-calls-of-one-tool-of-a-tool-server) for the calls that keep a line of their
own. `false` keeps one receipt per call, and each reaches scrollback as soon as it has finished. The two settings are independent of
each other. An invalid value produces one notice and uses true.

### `fleet`

For `talaria fleet list`, see [exit codes](formats/exit-codes.md).

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `enabled` | boolean | true | true or false | true |
| `hot_poll_ms` | integer | 2000 | 1000–10000 ms | 2000 |
| `cold_poll_ms` | integer | 4000 | 2000–30000 ms | 4000 |
| `backstop_s` | integer | 30 | 10–300 seconds | 30 |
| `quiet_after_s` | integer | 600 | 0–86400 seconds; 0 turns the quiet mark off | 600 |

### `subagents`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `poll_s` | integer | 5 | 2–60 seconds | 5 |
| `tail_poll_ms` | integer | 2000 | 1000–10000 ms | 2000 |
| `dock_rows` | integer | 3 | 0–10 | 3 |

### `panes`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `multiplexer` | string | auto | auto, herdr, tmux, zellij, off | auto |
| `direction` | string | auto | auto, right, down | auto |
| `focus` | boolean | false | true or false | false |

### `configure`

The [dry-run exit codes](formats/exit-codes.md) distinguish a ready change
from an answer with no changes.

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `provider` | string | not set | see the section above | not set |
| `model` | string | not set | see the section above | not set |

### `acp`

See [exit codes](formats/exit-codes.md) for `talaria acp agents` and `talaria acp serve`.

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `agents` | list of tables | `[]` | see the section above | an `[[acp.agents]]` table |

### `acp.agents`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `id` | string | required | unique lowercase letters, digits and hyphens; 1–32 characters, starting with a letter or digit | `example` |
| `display_name` | string | agent id | any string; an empty value uses the id | Example Agent |
| `command` | string | required | non-empty executable name or path | `example-acp` |
| `args` | list of strings | `[]` | separate command arguments | `[]` |
| `auth_method` | string | not set | an agent-advertised authentication method | `agent-login` |
| `allow_fs` | boolean | false | true or false | false |
| `allow_terminal` | boolean | false | true or false | false |

### `hermes`

Check [setup and remote exit codes](formats/exit-codes.md) when changing the
target. For `talaria workflow list --json`, the [exit code](formats/exit-codes.md)
describes the listing. Each [workflow summary](formats/workflow-list-v1.md)
reports the run's own status.

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `binary` | string | not set | absolute path, `~/path`, or bare program name | `~/.local/bin/hermes` |
| `home` | string | not set | absolute path, `~`, or `~/path` | `~/.hermes` |
| `default_remote` | string | not set | remote name from `remotes.toml` (1–32 lowercase letters, digits, or hyphens starting with a letter or digit) | `work` |
| `default_profile` | string | not set | Startup profile on local and remote gateways. Use 1–64 lowercase letters, digits, hyphens or underscores, starting with a letter or digit. | `fixture` |

Talaria reads `[hermes]` only from `~/.talaria/config.toml`. The configured binary and home take precedence over `PATH` and `~/.hermes`. A launch uses `default_remote` unless you pass `--remote <name>`, pass `--local`, or set `HERMES_HOME`. An explicit `--remote` wins over the environment and conflicts with `--local`. For local print, background and worktree launches with a saved remote, use `--local` or set `HERMES_HOME`.

Workflow commands run only on this machine. With a saved remote, run
`talaria workflow --local list` or set `HERMES_HOME` to your local Hermes home.
Passing `--profile` alone leaves the remote selected and the command exits 2.
For example, `talaria workflow --local --profile fixture skill status` checks
the local `fixture` profile. Omit `--profile` to use `[hermes] default_profile`.

Open `/hosts` or `/remotes` to manage saved gateways and switch hosts from chat. Press `D`
(Shift+D) on a remote to save it as `default_remote`. Press `D` again on that remote or press
`D` on `local` to clear the setting. Press `c` to switch for the current launch. The status bar
shows the remote alias next to the active profile, or `@local` when connected locally with saved
remotes. See [Remote gateways](remote-gateways.md#manage-hosts-from-chat) for sign-in and switching.

Talaria chooses the profile after the gateway. The first match wins.

1. `--profile <name>` for this launch, including `--profile default`.
2. The selected remote's `default_profile` in [remotes.toml](remote-gateways.md).
3. The global `[hermes] default_profile`.
4. The Hermes profile `default`.

In `/profiles`, select a served profile and press `D` (Shift+D) to save it for startup. On a local gateway this changes the global setting. On a remote it changes just that remote's override. Press `D` again on the saved row to clear the setting and inherit the next choice. The startup badge marks the saved choice. Press `c` to start a session without saving a preference. Talaria ignores malformed names with a warning. If the gateway no longer serves your saved choice, pass `--profile default` and choose another profile.

Run `talaria setup` to update `[hermes]` safely, or `talaria setup --check` to verify the active target without making changes. Talaria coordinates its writes through `config.lock` and checks for intervening edits before renaming. A simultaneous save from an external editor that ignores the lock can still be overwritten immediately before the rename.

### `terminal`

| Key | Type | Default | Range | Example |
|---|---|---|---|---|
| `paste_burst` | string | auto | auto, always, off | auto |
| `semantic_prompts` | boolean | true | true or false | true |

`paste_burst` controls when the composer applies its 8 ms character-burst and 120 ms Enter-suppression fallback for terminals without bracketed paste. `auto` bypasses those heuristics whenever the terminal confirms both Kitty keyboard disambiguation (`CSI u`) and bracketed paste (`DECRQM ?2004$p`), while retaining them on legacy terminals and multiplexers where support is unknown or absent. `always` keeps the burst fallback on; `off` turns it off.

`semantic_prompts` controls `OSC 133` semantic prompt and output zone markers around committed inline scrollback turns (`A`/`B`/`C`/`D`). Markers are suppressed automatically when `TERM=dumb`, whenever `TMUX` or `STY` is set (or `TERM` names `tmux`/`screen`), while an overlay or the optional full-screen workspace owns the screen, or when `semantic_prompts = false`. Tab progress (`OSC 9;4`) follows discrete foreground turn states (`working`, `blocked`, `error`, and clear on `done`/`idle`, normal exit, and panic restore) and is suppressed under `TERM=dumb` and terminal multiplexers.

## Environment

The client reads `HOME` for its configuration and `HERMES_HOME` for the Hermes home. `NO_COLOR`, `TALARIA_THEME`, and `TALARIA_REDUCED_MOTION` affect presentation; the latter two override the corresponding settings. Multiplexer detection also reads the Herdr and tmux environment.

A status command receives a default-deny environment: `PATH`, `HOME`, `SHELL`, `TERM`, `TMPDIR`, `LANG`, and `LC_*`, plus `TALARIA_CONFIG_DIR`, `TALARIA_GATEWAY_URL` without credentials, `TALARIA_PROFILE`, `TALARIA_LOG_LEVEL`, and `TALARIA_STATUS_INTERVAL` when set, and allowed names from `environment.allowlist`. Credential-like names and known secret variables are never forwarded. `TALARIA_CONFIG_DIR` does not move the Talaria configuration file.

See [migration from 0.6.5](migrating-from-0.6.5.md) for removed and changed settings.

## Local flight recordings

The [flight exit codes](formats/exit-codes.md) cover local commands and
`talaria flight report`. A [report](formats/flight-report-v1.md) can be
written successfully even when it contains a failed diagnostic check.

Talaria records each invocation in `~/.talaria/flights/`. Full mode saves redacted
events, content, terminal playback and milestone screen images. Metadata mode
keeps structural events and timing. Set `mode = "off"` to disable recording, or
pass `--no-flight` for a single invocation. Help, version and diagnostic flight
queries leave the recording directory untouched.

Start a composer draft with a space to keep it private. While editing it,
Talaria withholds the text from flight input events and screen captures. After
you submit it, Talaria also withholds screen and transport content for the rest
of that invocation because later gateway replies can repeat the draft.

Set `flight.dir` to an absolute path, `~`, or a path beginning with `~/`.
Talaria expands `~` using `HOME`. For other relative paths, it reports a
configuration notice and uses the default `~/.talaria/flights/`. Both the
recorder and `talaria flight` resolve the store directory in order:
`--flight-dir` (on `talaria flight`), `TALARIA_FLIGHT_DIR`, `[flight] dir`,
then `~/.talaria/flights`. `talaria flight status` reports the configured
`max_bytes`, `max_age_days`, and `max_pinned_bytes` limits from `[flight]`.
