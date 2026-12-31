# Keybindings

These are the built-in bindings. Configure them in [configuration](configuration.md); contexts keep the same key available for different actions.

Press **F3** in the conversation to open the key sheet: every action below with the key it
has now, read from your key map, so a rebound action shows its new key and an action with no
key says `unbound`. What has the keyboard comes first: the composer's keys, or the help for a
prompt card, the message queue, Vim editing or a model confirmation, followed by the keys of
the composer (of the queue, for a queued message). The other sections follow in the order of
this page, and the last one lists Talaria's own slash commands.

In the sheet, type to filter by what a key does, by a key such as `alt+w`, or by a
configuration name. Backspace edits the filter. Up, Down, PageUp, PageDown, Home and End move
the selection. Esc clears the filter, and Esc with an empty filter closes the sheet and
returns to the same focus, including a card that had the keyboard; F3 closes it too. While
the sheet is open it takes every key, so nothing reaches a prompt card or the draft; Ctrl+C
still interrupts the turn and Ctrl+Z still suspends Talaria, as they do from every overlay.
The sheet shows bindings and does not change them.

The lines under the list show the selected action in full: its configuration name, every key
and the whole description. On a narrow screen a row has room for the first key and a count
such as `Shift+Enter +2`; the lines under the list name them all, and take the rows they need
from the list. When even that is not enough, the last line ends in `…` and Left and Right
move through the rest.

A key listed here may never reach Talaria ([below](#keys-that-do-not-reach-talaria)). The
sheet lists such a key after the action's other keys, as in `Ctrl+E, F2`, and says so in the
lines under the list.

To change the help key, set `focus_help` in the keymap. The keys the sheet uses itself keep
their meaning inside it: with `focus_help = ["esc"]`, Esc opens the sheet, then clears the
filter, then closes it. A help key the sheet uses for something else, such as Backspace or
PageDown, opens the sheet and leaves closing it to Esc.

### How keys are written

A letter is written as you type it, here and in every hint: `x` is the key alone, and `X` or `Shift+X` is the key with
Shift. With Ctrl or Alt the letter is a capital, as in `Ctrl+X`, and needs no Shift. In `[keys]` of the configuration a capital
means Shift there too, so write `ctrl+x`.

## Workflow progress keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Workflow up | Up | Move the selection up. | `workflow_up` |
| Workflow down | Down | Move the selection down. | `workflow_down` |
| Workflow collapse | Left | Fold the selected branch or move to its parent. | `workflow_collapse` |
| Workflow expand | Right | Unfold the selected branch or move to its first child. | `workflow_expand` |
| Workflow open | Enter | Open the selected agent's transcript. | `workflow_open` |
| Workflow steer | s | Steer the selected agent. | `workflow_steer` |
| Workflow note | n | Write a note to the swarm. It is read in the next turn of the selected member. | `workflow_note` |
| Workflow raise | b | Raise the tokens, the money or the turns that the swarm may use. It asks first. | `workflow_raise` |
| Workflow step | m | Move the selected piece to a stronger or weaker model, from its next turn. It asks first. | `workflow_step` |
| Workflow model | u | Let the workers, the coordinator or the verifier use one more model. It asks first. | `workflow_model` |
| Workflow stop agent | x | Ask to stop the selected agent; x or y confirms. The run then waits for an answer (`talaria workflow resolve`). | `workflow_stop_agent` |
| Workflow restart | r | Restart the selected item. | `workflow_restart` |
| Workflow pause | p | Pause or resume the run. | `workflow_pause` |
| Workflow stop run | Shift+X | Ask to stop the workflow run. | `workflow_stop_run` |
| Workflow filter | f | Filter the list. | `workflow_filter` |
| Workflow next attention | a | Jump to the next agent that needs attention, expanding its branch. | `workflow_next_attention` |
| Workflow details | d | Open the selected agent’s saved report or details. Up and Down scroll, and Esc returns to the structure. | `workflow_details` |
| Workflow result | v | Read the workflow’s saved verdict and evidence. Esc returns to the same selection. | `workflow_view_result` |
| Workflow results | l | Open the results of the run: every agent branch with what it holds, to compare, review or apply. | `workflow_results` |
| Workflow close | Esc | Close this view. | `workflow_close` |
| Workflow confirm | y | Confirm the pending action. | `workflow_confirm` |

## Workflow swarm

A run with a [swarm](workflows/swarms.md#watch-it) opens on a honeycomb of its members, with a map of its pieces, its
team and its board behind it. The keys above work there too. Steer means the agent of what is selected.
Stop agent stops the [selected piece](workflows/swarms.md#stop-one-piece) for good, or the turn of the coordinator.
Filter works on the board, and shows only the lines about the same member, then the same piece, then of the same kind,
then all. A turn of a swarm cannot be restarted. The keys below are fixed. A key that you bind to a workflow action
above keeps that meaning.

| Key | What it does |
|---|---|
| Tab | Go to the next of Swarm, Map, Team and Board. Agents follows when the run has agents outside the swarm or with subagents, or when the board cannot be read. |
| [, ] | Look at the round before, or the one after. |
| Home, End | Go to the start, or to the newest pieces. On the board: to the first line, or to the newest. On a page: to its top or its end. |
| Page Up, Page Down | Scroll a page ten rows, or move ten rows on the team and the board. |
| Space | On the honeycomb: go to the next piece of the selected member. On the map: fold or unfold what came from the selected card. On the team: show or hide the pieces of the selected member. |
| r | On the honeycomb: replay the rounds from the start. Any key stops it. Not when you have bound r to something else than restart. |
| o | Open the session of the selected agent. |
| i | Hide or show the inspector. |

## Swarm charter

The screen that [`/swarm`](workflows/swarms.md#write-a-charter-with-swarm) opens. Its keys are fixed. The keys for the
selected row are at the bottom of the screen.

| Key | What it does |
|---|---|
| Up, Down | Move between the rows, or between the drafts of the list. |
| Enter | Change the row, open a role, add a criterion on "Done means", or copy a command. In a list: open the draft, or the screen of the swarm that runs. |
| Left, Right | Less or more of a number or of an effort. On a model, when a role has several: move it to an earlier or a later place, also into another step. |
| 0 to 9 | Type a number. |
| Space | On the tools of a role: take or leave a tool. |
| Ctrl+N | Add a criterion. In the list of drafts: start a new draft. |
| Ctrl+D | Ask to remove the selected criterion or model. Enter confirms. |
| Ctrl+E | Open the text in your editor. |
| d | Ask to have a model [write the goal](workflows/swarms.md#let-a-model-write-the-goal). The screen shows the price first, and Enter sends it. An Enter that comes too soon after another key does nothing. When the goal is there: look at it, and Enter puts it into the draft. |
| Tab | While you write the goal or a list of files: apply it. In the list of models: choose for this role or for both. |
| Ctrl+A | Show what you approve. Enter on that screen starts the swarm, once all of it was on the screen. An Enter that comes too soon after another key does nothing, and the screen says so. If a row still needs you, go there. While your [yes for this session](workflows/session-yes.md) covers the charter, Ctrl+A starts the swarm at once. |
| s | On the screen that Ctrl+A opens, once all of it was on the screen: say yes for this whole session. It asks for the token limit of each later plan, and Enter starts the swarm. |
| t | Show the two commands that check the charter and start it from a shell. |
| ? | Show all keys. |
| Esc | Leave the text or the page, and at last go back to the chat. What you applied is saved. A first goal that you did not apply is thrown away only by a second Esc. A start that is under way goes on. |

## Workflow results screen

`l` in the run view, or on a run in the run list that `/workflows` opens, shows that run's
results: one row for each agent worktree branch and one for each branch that holds work
saved from a worktree. `workflow_results` above is the key that opens the screen and can be
bound to another key. The keys inside the screen are fixed.

| Key | What it does |
|---|---|
| Up, Down | Move the selection, or scroll the diff one row. |
| Page Up, Page Down | Move ten rows, or scroll the diff one page. |
| Space | Mark or unmark the selected row. Two rows can be marked; a third replaces the older. |
| c | Compare the two marked rows: a read-only diff from the first marked to the second. |
| Enter | Open a read-only review of the selected worktree's folder. Not offered for a saved branch or when the folder is gone. |
| a | Ask to apply the selected branch to the checkout the run was started from. |
| y | On the card that asks: apply. Taken only while the window shows the whole card. |
| n | On the card that asks: cancel. Nothing is applied. |
| r | Read the rows again. |
| Esc | Close the card, the diff or the screen. |

While the run view takes a steering message, shows a report or waits for a confirmation,
`l` is not taken as this key. Enter on the card that asks does not apply; only `y` does, and
only while the whole card is in the window: every row of it, none cut at the right, with
at least 52 columns so that the commit id is on one row. `n` and Esc cancel. The diff scrolls
by the rows it is drawn in, so a long line that wraps takes as many presses as it has rows.

The review that Enter opens is read-only. Of the [review keys](#review-keys) it takes the
ones that move, show a diff, change the scope, read again and close. The keys that stage,
unstage, discard, commit, push or open a pull request are refused there, and its last line
names only the keys it takes. [Workflow worktrees](workflows/worktrees.md#the-results-screen)
says what each row shows and what an apply does.

## Agent session keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Workflow agent back | Left | Go back to the session you came from and open the run view again with that agent selected. | `workflow_agent_back` |

The key acts only in a workflow agent's session opened from the run view, with an empty draft and nothing else open.

## Doctor keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Doctor up | Up, k | Move the selection up. | `doctor_up` |
| Doctor down | Down, j | Move the selection down. | `doctor_down` |
| Doctor toggle | Enter | Toggle the selected option. | `doctor_toggle` |
| Doctor rerun | r | Run the checks again. | `doctor_rerun` |
| Doctor restart | Shift+R | Request a gateway restart. | `doctor_restart` |
| Doctor close | Esc, q | Close this view. | `doctor_close` |
| Doctor yes | y | Confirm. | `doctor_yes` |
| Doctor no | n | Decline. | `doctor_no` |
| Doctor tab | Tab | Move to the next doctor control. | `doctor_tab` |
| Doctor left | Left | Move left. | `doctor_left` |
| Doctor right | Right | Move right. | `doctor_right` |

## Composer keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Submit | Enter | Submit the draft. | `submit` |
| Mark flight | Alt+M | Bookmark and keep the local flight. Use `/mark [note]` to include a note. | `flight_mark` |
| Newline | Shift+Enter, Alt+Enter, Ctrl+J | Insert a newline. | `newline` |
| Interrupt | Esc | Interrupt the running turn. Press it twice within two seconds; Cancel interrupts on one press. | `interrupt` |
| Cancel | Ctrl+C | In the composer, clear the draft, interrupt, or exit on a second press. In an overlay, interrupt the foreground turn and keep the current field open. | `cancel` |
| Open editor | Ctrl+G, Alt+G | Edit the draft in an external editor. | `open_editor` |
| History search | Ctrl+R | Search saved prompt history. | `history_search` |
| Suspend | Ctrl+Z | Suspend Talaria to the shell. | `suspend` |
| Attach clipboard image | Ctrl+V, Alt+V | Attach an image from the clipboard. | `attach_clipboard_image` |
| Transcript open | Ctrl+O | Open or close the transcript pager, where reasoning shows in full. | `transcript_open` |
| Toggle tasks | Ctrl+T | Show or hide the task checklist. | `toggle_tasks` |
| Focus help | F3 | Open the key sheet: every action with its current key, searchable by typing. Esc returns to the same focus. | `focus_help` |
| Layout panel | Alt+D | Toggle the work panel, or reopen its dismissed overlay. | `layout_panel` |
| Toggle menu bar | Alt+I | Toggle and focus the menu bar. | `toggle_menu_bar` |
| Approvals toggle | Shift+Tab | Toggle this session’s approval bypass. | `approvals_toggle` |
| Queue select | Alt+Up | Select the newest queued prompt. | `queue_select` |
| Composer send now | Ctrl+Enter | Stop the current turn and send the draft immediately. | `composer_send_now` |
| Composer steer | Alt+K | Steer the active turn with the draft. | `composer_steer` |
| Session picker open | none | Open the session picker. | `session_picker_open` |
| Fleet view open | Alt+L | List live sessions and keep the current draft. | `fleet_view_open` |
| Agents panel | Alt+S | Open the subagent panel. | `agents_panel` |
| Workflow view | Alt+W | Open the latest workflow run this window saw start after a Hyper-routed prompt in the foreground session, or the run list when it saw none. | `workflow_view` |
| Session yes off | Alt+Y | Take back your yes for this session, also over another screen and while a turn runs. Talaria asks before each workflow and swarm again. | `session_yes_off` |
| Attention next | Alt+A | Start with the oldest waiting background request. | `attention_next` |
| Voice record | Alt+R | Start or stop push-to-talk; in fleet view, record for the selected row and press Enter to send. | `voice_record` |
| Session health | F4 | Open the session's startup health card. | `session_health` |
| Suggestion accept | Tab | Put the grey suggested prompt into the empty message box, to edit or send. | `suggestion_accept` |
| Toggle Vim editing | none | Turn Vim editing on or off in the composer. | `toggle_vim` |
| Move left | Left | Move the caret left. | `move_left` |
| Move right | Right | Move the caret right. | `move_right` |
| Move up | Up | Move the caret up. On the first row, recall an older prompt. | `move_up` |
| Move down | Down | Move the caret down. | `move_down` |
| Line start | Home, Ctrl+A | Move to the start of the line. | `line_start` |
| Line end | End, Ctrl+E | Move to the end of the line. | `line_end` |
| Buffer start | Ctrl+Home | Move to the start of the draft. | `buffer_start` |
| Buffer end | Ctrl+End | Move to the end of the draft. | `buffer_end` |
| Word left | Alt+Left, Ctrl+Left, Alt+B | Move left by a word. | `word_left` |
| Word right | Alt+Right, Ctrl+Right, Alt+F | Move right by a word. | `word_right` |
| Delete backward | Backspace, Ctrl+H | Delete the preceding character. | `delete_backward` |
| Delete forward | Delete | Delete the following character. | `delete_forward` |
| Delete word backward | Ctrl+W, Alt+Backspace | Delete the preceding word. | `delete_word_backward` |
| Kill to line end | Ctrl+K | Cut to the end of the line. | `kill_to_line_end` |
| Kill to line start | Ctrl+U | Cut to the start of the line. | `kill_to_line_start` |
| Yank | Ctrl+Y | Insert the last cut text. | `yank` |

Alt+P opens the model picker, as `/model` does. Its config name is `model_picker`, in the same section.

Interrupt takes two presses within two seconds: the first press only asks for confirmation, and the turn is interrupted a moment (110 ms) after the second press if no further press follows, so holding the key does not interrupt (a hold that starts within two seconds of a tap counts as that tap's second press). Cancel (Ctrl+C) interrupts on one press.

While Talaria records, the voice key works in every view, and `Esc` ends the recording and does nothing else with that press.

The keys that move the caret and delete text come last in the table, as they do in the key sheet.

When the terminal confirms both Kitty keyboard disambiguation (`CSI u`) and bracketed paste at startup, fast typing and immediate `Enter` bypass the legacy paste-burst fallback by default (`[terminal] paste_burst = "auto"`). See [configuration](configuration.md#terminal) to force the heuristic on (`"always"`) or off (`"off"`).

## Menu keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Menu left | Left | Move to the previous menu. | `menu_left` |
| Menu right | Right | Move to the next menu. | `menu_right` |
| Menu up | Up | Move to the previous item. | `menu_up` |
| Menu down | Down | Open the dropdown or move to the next item. | `menu_down` |
| Menu open | none | Open the dropdown. | `menu_open` |
| Menu activate | Enter | Open the dropdown or activate the selected item. | `menu_activate` |
| Menu next | Tab | Move to the next menu. | `menu_next` |
| Menu prev | Shift+Tab | Move to the previous menu. | `menu_prev` |
| Menu close | Esc | Close the dropdown or return to the composer. | `menu_close` |

## Completion keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Completion next | Down, Ctrl+N | Move to the next item. | `completion_next` |
| Completion prev | Up, Ctrl+P | Move to the previous item. | `completion_prev` |
| Completion accept | Tab | Accept the selected completion. | `completion_accept` |
| Completion close | Esc | Close this view. | `completion_close` |

## Recalling earlier prompts

With an empty draft, Up on the first row steps back through every saved line and Down steps forward again. Type the start of an earlier prompt first and Up steps back only through the saved lines that start with that text. The match is exact: upper and lower case count, and the whole draft is compared, spaces included. What you typed is fixed when you first press Up, so a recalled prompt never becomes the new thing to look for. Down steps forward through the same prompts and brings your typed text back past the newest one. When no saved line starts with the text, or nothing is saved yet, Up changes nothing: the draft and the caret stay where they are. An edit to a recalled prompt is kept while you keep walking, and when Down brings your draft back and you press Up again without changing it. Change the draft first and Up starts a new walk that shows each prompt as it was saved.

A draft of several lines walks every saved line. So does a draft that starts with `/` when Up reaches history; while the slash list is open, the list takes Up. Set `[history] up_walk = "prompts"` in the [configuration](configuration.md) to leave slash commands out of the walk. Ctrl+R still searches every saved line. A prompt picked with Ctrl+R is not typed text: until you edit it, Up from it walks every saved line, newest first. In Vim editing these rules apply in insert mode; in normal mode `k`, `j`, Up and Down move the caret and do not recall.

## Slash command palette

Typing `/` in the composer opens the slash command palette under the composer. A one-line slash command opens it too. A draft with a newline does not. A caret inside a word that starts with `@` does not. A slash command recalled from history with Up or Down does not open it until you edit the text, so Up and Down keep walking history. Down and Ctrl+N move to the next row. Up and Ctrl+P move to the previous row. Tab accepts the selected row. Esc closes the palette. Those four chords are the Completion keys above (`completion_next`, `completion_prev`, `completion_accept`, `completion_close`). Ctrl+P is the previous row. It does not open a command palette. The top menu is a different surface. Alt+I toggles and focuses it (`toggle_menu_bar`).

The same keys work in the list of skills that opens for a name [inside a prompt](terminal-ui.md#a-skill-inside-a-prompt), with one difference: there Enter does not take the selected row. It sends the prompt as it stands. Only Tab puts a name in. In the slash list, Enter on a [setting of Hermes](terminal-ui.md#settings-in-the-slash-list) opens `/config` on that row.

## Pager keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Pager line up | Up, k | Scroll up one line. | `pager_line_up` |
| Pager line down | Down, j | Scroll down one line. | `pager_line_down` |
| Pager page up | PageUp, b | Move up one page. | `pager_page_up` |
| Pager page down | PageDown, Space | Move down one page. | `pager_page_down` |
| Pager half up | Ctrl+U | Move up half a page. | `pager_half_up` |
| Pager half down | Ctrl+D | Move down half a page. | `pager_half_down` |
| Pager top | g, Home | Go to the beginning. | `pager_top` |
| Pager bottom | Shift+G, End | Go to the end. | `pager_bottom` |
| Pager prev prompt | { | Move to the previous prompt. | `pager_prev_prompt` |
| Pager next prompt | } | Move to the next prompt. | `pager_next_prompt` |
| Pager search | / | Start a transcript search. | `pager_search` |
| Pager next match | n | Go to the next match. | `pager_next_match` |
| Pager prev match | Shift+N | Go to the previous match. | `pager_prev_match` |
| Pager details | t | Switch between expanded and compact cells. | `pager_details` |
| Pager close | q | Close the transcript. | `pager_close` |
| Pager copy | y | Copy the finished reply at or below the top of the pager. | `pager_copy` |

## Queue selection keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Queue edit | Enter, e | Edit the selected queued prompt. | `queue_edit` |
| Queue remove | d, Delete, Ctrl+X | Remove the selected queued prompt. | `queue_remove` |
| Queue steer | s | Steer with the selected prompt. | `queue_steer` |
| Queue send now | n | Send the selected prompt now. | `queue_send_now` |
| Queue move up | Shift+K, Shift+Up | Move the selected prompt earlier. | `queue_move_up` |
| Queue move down | Shift+J, Shift+Down | Move the selected prompt later. | `queue_move_down` |
| Queue leave | Esc | Leave queue selection. | `queue_leave` |
| Queue resume | r | Resume a held queue. | `queue_resume` |

On Hermes 1.0.0 or newer, Stop holds the queue until you press Alt+Up then `r`, type
`/queue resume`, or send a new message (held prompts run first).

While a prompt [waits for Hermes to come back](guide.md#when-hermes-restarts), Alt+Up and Esc take the newest one
back into the empty composer.

## Session picker keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Picker up | Up, k | Move the selection up. | `picker_up` |
| Picker down | Down, j | Move the selection down. | `picker_down` |
| Picker page up | PageUp | Move up one page. | `picker_page_up` |
| Picker page down | PageDown | Move down one page. | `picker_page_down` |
| Picker top | Home, g | Go to the first item. | `picker_top` |
| Picker bottom | End, Shift+G | Go to the last item. | `picker_bottom` |
| Picker open | Enter | Open the selected item. | `picker_open` |
| Picker rename | r | Rename the selected session. | `picker_rename` |
| Picker branch | b | Branch the current session. | `picker_branch` |
| Picker export | e | Open the export dialog for the selected session. | `picker_export` |
| Picker search | / | Search the list. | `picker_search` |
| Picker profile next | Tab | Move to the next item. | `picker_profile_next` |
| Picker profile prev | Shift+Tab | Move to the previous item. | `picker_profile_prev` |
| Picker refresh | Ctrl+R | Refresh the view. | `picker_refresh` |
| Picker source | s | Switch between Hermes, Claude Code and Codex. | `picker_source` |
| Picker open copy | o | Open the copy that exists already. | `picker_open_copy` |
| Picker end | Shift+X | End the selected session, after a question. | `picker_end` |
| Picker archive | Shift+A | Archive the selected conversation after a question, or take an archived one back. | `picker_archive` |
| Picker archived | a | Show the archived conversations, or the sessions again. | `picker_archived` |
| Picker undo | u | Take back the conversation that was just archived. | `picker_undo` |
| Picker close | q | Close this view. | `picker_close` |

When Hermes supports folder filtering, Right shows all folders and Left returns to this folder. These keys are fixed in the list and search views. With paging available, Down or PageDown past the last row loads the next page.

With the conversations of [Claude Code or Codex](coming-from-other-agents.md#go-on-with-an-old-conversation) in front, Enter reads the end of one, the movement keys scroll it, and Tab chooses the profile that a copy goes into. The question before a copy takes Enter or `y` for yes and Esc or `n` for no. An Enter that is held, or that comes at once after another key, does not count. Rename, branch, export and search work on Hermes sessions only.

The question before a session [ends or is archived](terminal-ui.md#end-or-archive-a-session) takes `y` or Enter for yes and `n` or Esc for no. It takes them only when all of it is on the screen and a quarter of a second has passed, so a key that was meant for something else does not count. These keys are fixed, and they are the same in the fleet.

## Session picker export keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Picker format markdown | m | Export as Markdown. | `picker_format_markdown` |
| Picker format json | j | Export as JSON. | `picker_format_json` |
| Picker format html | h | Export as HTML. | `picker_format_html` |
| Picker toggle redact | x | Switch secret redaction for the export. | `picker_toggle_redact` |

## Fleet keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Fleet up | Up, k | Move the selection up. | `fleet_up` |
| Fleet down | Down, j | Move the selection down. | `fleet_down` |
| Fleet page up | PageUp | Move up one page. | `fleet_page_up` |
| Fleet page down | PageDown | Move down one page. | `fleet_page_down` |
| Fleet top | Home, g | Go to the first item. | `fleet_top` |
| Fleet bottom | End, Shift+G | Go to the last item. | `fleet_bottom` |
| Fleet open | Enter | Open the selected item. | `fleet_open` |
| Fleet open in pane | o | Open the selected session in another pane. | `fleet_open_in_pane` |
| Fleet peek | Space | Peek at the selected session. | `fleet_peek` |
| Fleet reply | r | Reply to the selected session. | `fleet_reply` |
| Fleet steer | Alt+K | In the reply line: hand the text to the running turn. | `fleet_steer` |
| Fleet stop | x | Request that the selected session stop. | `fleet_stop` |
| Fleet end | Shift+X | End the selected session, after a question. | `fleet_end` |
| Fleet archive | Shift+A | Archive the selected session, after a question. | `fleet_archive` |
| Fleet undo | u | Take back the session that was just archived. | `fleet_undo` |
| Fleet answer | a | Answer the selected session’s prompt. | `fleet_answer` |
| Fleet filter | / | Filter the list. | `fleet_filter` |
| Fleet profile next | Tab | Move to the next item. | `fleet_profile_next` |
| Fleet profile prev | Shift+Tab | Move to the previous item. | `fleet_profile_prev` |
| Fleet new | n | Create a background session. | `fleet_new` |
| Fleet new worktree | w | Create a background session in a worktree. | `fleet_new_worktree` |
| Fleet review | v | Review the selected session’s changes. | `fleet_review` |

The question before a stop takes the stop key once more as its yes and any other key as its no, after a quarter of a second as well.

During a triage pass started with Alt+A (or `a` in the fleet list when no card is ready), PageDown skips the current background request for this pass and Esc returns to the list.

On a local workflow row, Enter opens the run in the Alt+W view. On a parked agent’s
triage card, press `f` to fail the call or `u` to use the next reply from a stopped
agent. Press `r` to rerun or `a` to abort, then `y` to confirm the named action.
Any other key cancels the confirmation.

## Agents keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Agents up | Up, k | Move the selection up. | `agents_up` |
| Agents down | Down, j | Move the selection down. | `agents_down` |
| Agents tail | Enter | Open the tail view for the selected row. | `agents_tail` |
| Agents transcript | t | Open the stored transcript for the selected row. | `agents_transcript` |
| Agents detail | d, Right | Open the detail view for the selected row. | `agents_detail` |
| Agents back | Esc, Left | Return to the previous view. | `agents_back` |
| Agents close | q | Close this view. | `agents_close` |
| Agents steer | e | Steer the selected row. | `agents_steer` |
| Agents stop | x | Stop the selected operation. | `agents_stop` |
| Agents stop all | Shift+X | Stop every running row, after a confirmation. | `agents_stop_all` |
| Agents pause | p | Pause spawning, or resume when paused. | `agents_pause` |
| Agents next session | Tab | Move the panel to the next attached session. | `agents_next_session` |
| Agents page up | PageUp | Move up one page. | `agents_page_up` |
| Agents page down | PageDown | Move down one page. | `agents_page_down` |
| Agents top | g, Home | Go to the first item. | `agents_top` |
| Agents bottom | Shift+G, End | Go to the last item. | `agents_bottom` |
| Agents open in pane | o | Open the selected row's session in another pane. | `agents_open_in_pane` |

In **Alt+S** or `/agents`, select a running or finished sub-agent and press
**t** to read its stored transcript. The shortcut appears when Hermes
offers stored transcripts. After a new turn starts, the panel keeps the
last 32 finished children available while their parent stays attached.
**Enter** on a live row still opens its live tail.

The transcript opens on the latest page. Use **Up** and **Down** to move
between entries. Move up past the first entry to load older messages.
**PageUp** and **PageDown** scroll long entries. **Enter** expands or
collapses the selected tool call, including any output Hermes stored.
Compaction dividers mark summaries and `truncated` marks shortened rows.
**Esc** returns to the panel. The transcript is read-only. **Ctrl+C**
still interrupts the foreground turn and **Ctrl+Z** suspends Talaria.

## Review keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Review up | Up, k | Move the selection up; in the diff, to the previous hunk. | `review_up` |
| Review down | Down, j | Move the selection down; in the diff, to the next hunk. | `review_down` |
| Review top | Home, g | Go to the first item. | `review_top` |
| Review bottom | End, Shift+G | Go to the last item. | `review_bottom` |
| Review show diff | Enter | Show the selected file's diff, where a single hunk can be chosen. | `review_show_diff` |
| Review open file | e | Open the selected changed file in the editor at the next changed line and return to review. | `review_open_file` |
| Review diff page up | PageUp | Scroll the diff up one page. | `review_diff_page_up` |
| Review diff page down | PageDown | Scroll the diff down one page. | `review_diff_page_down` |
| Review scope | Tab | Switch between the Uncommitted and Branch scopes. | `review_scope` |
| Review stage | Space | Stage or unstage the selected file, or the chosen hunk in the diff. | `review_stage` |
| Review stage all | a | Stage every file. | `review_stage_all` |
| Review unstage all | Shift+A | Unstage every file. | `review_unstage_all` |
| Review discard | Shift+X | Discard the selected file's changes or the chosen hunk, after a second press. | `review_discard` |
| Review commit | c | Open the commit message editor. | `review_commit` |
| Review push | p | Push the branch. | `review_push` |
| Review pull request | Shift+P | Open a draft pull request. | `review_pull_request` |
| Review open pr | o | Open the known pull request in the browser. | `review_open_pr` |
| Review refresh | r | Refresh the view. | `review_refresh` |

## Commit message keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Commit submit | Ctrl+S | Submit the commit message. | `commit_submit` |
| Commit draft | Ctrl+D | Draft a commit message with the session model. | `commit_draft` |

## Profiles keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Profiles up | Up | Move the selection up. | `profiles_up` |
| Profiles down | Down | Move the selection down. | `profiles_down` |
| Profiles page up | PageUp | Move up one page. | `profiles_page_up` |
| Profiles page down | PageDown | Move down one page. | `profiles_page_down` |
| Profiles first | Home | Go to the first profile. | `profiles_first` |
| Profiles last | End | Go to the last profile. | `profiles_last` |
| Profiles open | Enter | Open the selected profile's models page, as m does; in a narrow window the first press shows the profile's details. | `profiles_open` |
| Profiles filter | / | Filter the list. | `profiles_filter` |
| Profiles refresh | r | Refresh the view. | `profiles_refresh` |
| Profiles rescan | Shift+R | Rescan profiles, after a confirmation. | `profiles_rescan` |
| Profiles new | n | Open the form that creates a profile. | `profiles_new` |
| Profiles delete | d | Delete the selected profile after you type its name. | `profiles_delete` |
| Profiles rename | Shift+N | Rename the selected profile. | `profiles_rename` |
| Profiles description | e | Edit the selected profile's description. | `profiles_description` |
| Profiles soul | s | Edit the selected profile's soul. | `profiles_soul` |
| Profiles models | m | Open the selected profile's models page; Enter does the same. | `profiles_models` |
| Profiles connect | c | Start a session on the selected profile, after a confirmation. | `profiles_connect` |
| Profiles set default | Shift+D | Set or clear the selected profile as the startup default. | `profiles_set_default` |
| Profiles back | Esc | Return to the previous view. | `profiles_back` |

## Hosts keys

Open `/hosts` or `/remotes` to manage gateways. Enter confirms an action or saves a form.
Use Tab and Shift+Tab to move between fields and Ctrl+U to clear the current field. Esc always
cancels an active sign-in, even if you rebind `hosts_back`.

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Hosts up | Up | Move the selection up. | `hosts_up` |
| Hosts down | Down | Move the selection down. | `hosts_down` |
| Hosts filter | / | Filter hosts by name. | `hosts_filter` |
| Hosts refresh | r | Check the selected gateway and identity. | `hosts_refresh` |
| Hosts connect | c | Start a session on the selected host. | `hosts_connect` |
| Hosts new | n | Add a remote gateway. | `hosts_new` |
| Hosts edit | e | Edit the URL, provider or startup profile. | `hosts_edit` |
| Hosts login | l | Sign in to the selected gateway. | `hosts_login` |
| Hosts logout | Shift+L | Sign out of the selected gateway after confirmation. | `hosts_logout` |
| Hosts set default | Shift+D | Set or clear the startup host. | `hosts_set_default` |
| Hosts remove | d | Remove the selected gateway after confirmation. | `hosts_remove` |
| Hosts back | Esc | Cancel the current action or close the host list. | `hosts_back` |

## Providers keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Providers next tab | Tab | Switch to the next providers tab. | `providers_next_tab` |
| Providers prev tab | Shift+Tab | Switch to the previous providers tab. | `providers_prev_tab` |
| Providers reload | Ctrl+R | Reload the current data. | `providers_reload` |
| Providers remove | Ctrl+D | Remove the selected item. | `providers_remove` |
| Providers test | Ctrl+T | Check the endpoint's address and key before saving it. | `providers_test` |
| Providers save | Ctrl+S | Save the provider form. | `providers_save` |
| Providers clear key | Ctrl+X | Clear the saved API key on the endpoint form. | `providers_clear_key` |
| Providers open link | o | Open the sign-in link in the browser. | `providers_open_link` |
| Providers copy | c | Copy the sign-in code or the setup command. | `providers_copy` |
| Providers details | F2, Ctrl+E | Open full provider details. | `providers_details` |

## Mcp keys

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Mcp next tab | Tab | Next field of a form, or the other tab when Hermes has a catalogue. | `mcp_next_tab` |
| Mcp prev tab | Shift+Tab | Previous field of a form, or the other tab when Hermes has a catalogue. | `mcp_prev_tab` |
| Mcp reload | Ctrl+R | Reload the server list, and the catalogue on that tab, from Hermes. | `mcp_reload` |
| Mcp add | Ctrl+N | Open the form to add a remote or local MCP server. | `mcp_add` |
| Mcp test | Ctrl+T | Test the selected server's connection and list its tools. | `mcp_test` |
| Mcp toggle | Ctrl+E | Switch the selected server on or off, or the selected tool on a server's page. | `mcp_toggle` |
| Mcp tools all | Ctrl+A | Switch all shown tools of a server on, or all off, before a save. | `mcp_tools_all` |
| Mcp set key | Ctrl+K | Save an API key or environment value for the selected server. | `mcp_set_key` |
| Mcp sign in | Ctrl+O | Start browser sign-in for the selected OAuth server. | `mcp_sign_in` |
| Mcp remove | Ctrl+D | Remove the selected server, after asking. | `mcp_remove` |
| Mcp apply | Ctrl+Y | Apply saved MCP changes to the current session, after a warning. | `mcp_apply` |
| Mcp save | Ctrl+S | Save the switched tools, the new server form or the key being entered. | `mcp_save` |
| Mcp open link | o | Open the sign-in link in the browser. | `mcp_open_link` |
| Mcp copy | c | Copy the sign-in link, login command or install command. | `mcp_copy` |
| Mcp paste redirect | p | Paste the browser's redirect address to finish a remote sign-in. | `mcp_paste_redirect` |

On the page of a server, Space switches the selected tool too, as long as the filter is empty.

## Turn failure card

With an empty draft, press `Tab` to focus the current failure card. After the
quarter-second key guard, press `w` for **What happened?** when local recording
is enabled. Up and Down scroll the recording. PageUp and PageDown move a page,
and Home and End jump to either end. `Esc` returns to the card. A second `Esc`
dismisses it. Ctrl+C interrupts the foreground turn and Ctrl+Z suspends Talaria
where the shell supports job control.

## Approval card controls

On a file approval with a diff, press `d` from the choices to read it full screen.
Use `Up`, `Down`, `Page Up`, `Page Down`, `Home` and `End` to scroll.
`Esc` returns to the approval without answering.

When a command approval card has focus (with an empty composer draft and after its 250 ms accidental-keypress guard), `Up` and `Down` move the highlight across the offered scoped options, `Enter` confirms the highlighted choice, digits `1`–`9` answer at once with the numbered option, without `Enter` (with the last displayed row opening the correction editor when `deny` is offered on the main conversation stack), `Tab` toggles the optional follow-up note or opens the correction editor when highlighted, `Esc` backs out of the note or correction editor, sends `deny` when Hermes offered it, or dismisses the card locally without sending an answer when `deny` is not offered, and `Ctrl+C` interrupts the turn immediately without waiting for the guard. Wire decision values sent to Hermes (`once`, `session`, `always`, `deny`) are unchanged, and the permanent `always` choice is never the default selection (a card whose sole offered choice is `always` starts unselected until you select it explicitly).

An `Enter` within three quarters of a second after such a digit does nothing, so one pressed out of habit does not reach what is behind the card.

While your answer is on its way to Hermes, the card shows `sending once…` and takes no more answers. What you type then goes to the message box: letters and pasted text at once, and digits and spaces as soon as you have begun a text. `Enter` and `Esc` do nothing until Hermes has the answer, so you cannot answer the next card or send an unfinished message by accident. If a card that asks for a password follows, `Enter` does not send the text you have begun, as it may be that password: clear it, then type the password at the card. That card can take a moment to come. Until then the first `Enter` sends nothing and tells you so; press it again to send the text as a message.

## Playing a recording

`talaria flight replay` has keys of its own. They cannot be changed in the settings.

- `Space` pauses and plays. At the end it starts again.
- `Left` and `Right` step to the screen before and after, and pause.
- `+` and `-` change the speed, from a quarter to 32 times.
- `e`, `a` and `m` jump to the next error, approval and mark, and pause. Without a further one, a sentence says so.
- `Home` and `End` go to the beginning and the end.
- `q`, `Esc` and `Ctrl+C` end it.

## Per-screen bindings

The key sheet also lists the keys of capabilities, scheduled jobs, shell hooks, group chats, connectors, settings,
model roles, the route picker, memory, configure and the model picker, each with what it
does and the key it has now. See the [key settings](configuration.md#keys) for the action
names and their default bindings.

### What Hermes has learned

These keys work on the tab [Learned](terminal-ui.md#what-hermes-has-learned) of `/memory-settings`.
The keys that move, open, reload, copy, save and close are the `memory_*` keys of the tab beside it.
The two tabs are never shown together, so a key can do one thing on each.

- `e` (`learned_edit`) corrects the skill or memory in your editor.
- `d` (`learned_delete`) discards a pending change, removes a memory or archives a skill, after asking.
- `a` (`learned_approve`) approves one pending memory change after asking.
- On a pending row, `A` (`learned_approve_all`) approves all listed changes and `D`
  (`learned_discard_all`) discards them. Both ask first.

In a long text, `PageUp`, `PageDown`, `Space`, `Home` and `End` scroll. Tab switches between the two
tabs. A question takes `Left`, `Right`, `Tab`, `Enter` and `Esc`. These are fixed.

### Capabilities

These keys remove and update in [`/capabilities`](terminal-ui.md#capabilities). Each of them asks before it changes
anything, and only `y` says yes.

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Capabilities remove | x | Remove the selected skill from the hub or plugin you installed, after asking. | `capabilities_remove` |
| Capabilities update | u | Look for updates in the Skills or Plugins tab. On a row with an update: update it, after asking. | `capabilities_update` |
| Capabilities source | s | In the Skill hub, choose the source that a search goes to. | `capabilities_source` |
| Capabilities confirm | y | Say yes to a question. | `capabilities_confirm` |

While a question is open, the arrow and page keys scroll it when it is longer than the screen. Any other key keeps
everything as it is.

In the [providers of a toolset](terminal-ui.md#choose-the-provider-of-a-toolset-and-enter-its-key), the browse keys
work as in the lists: `Up` and `Down` choose, `Enter` opens a provider or does what the row says, `r` reads again.
While the field for a key is open, every character goes into it. There `Enter` sends it, `Ctrl+U` clears it and `Esc`
leaves it. These are fixed.

### Webhooks

The page of [webhooks](terminal-ui.md#webhooks) uses the keys of `/messaging`: `Space` (`connectors_toggle`) switches the
chosen one, `x` (`connectors_remove`) removes it after asking, `c` (`connectors_reconnect_or_copy`) copies the command for
a new one, and `Ctrl+R` (`connectors_reload`) reads again. In the question, `y` (`connectors_confirm`) removes, `n`
(`connectors_cancel`) keeps, and the arrow keys scroll it when it is longer than the screen. A held `Space` switches once.

### Scheduled jobs

These keys work in the list of `/cron` and in the details of a job. Tab in the list switches to the
[Inbox](terminal-ui.md#finished-runs-in-the-inbox) and back. In the form, Ctrl+Left and
Ctrl+Right (or with Alt) move the cursor by a word, and Tab goes to the next field.

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Cron new | Ctrl+N | Open the form for a new job. | `cron_new` |
| Cron edit | Ctrl+G | Edit the selected job. | `cron_edit` |
| Cron run now | Ctrl+T | Run the selected job now, after asking. | `cron_run_now` |
| Cron stop run | Ctrl+X | Stop the running attempt of the selected job, after asking. | `cron_stop_run` |
| Cron toggle pause | Ctrl+E | Pause or resume the selected job. | `cron_toggle_pause` |
| Cron remove | Ctrl+D | Remove the selected job, after asking. | `cron_remove` |
| Cron reload | Ctrl+R | Reload the list, the Inbox and the run history. | `cron_reload` |
| Cron save | Ctrl+S | Save the form. | `cron_save` |
| Cron open run | o | Open the session of the selected finished run. | `cron_open_run` |
| Cron mark unread | Ctrl+U | In the Inbox, mark the selected run as unread. | `cron_mark_unread` |

### Shell hooks

These keys work in the list of [`/hooks`](terminal-ui.md#shell-hooks). `Up` and `Down` choose, `Enter` shows one hook in
full, and `Ctrl+D` works there too.

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Hooks add | Ctrl+N | Add a hook, after asking. | `hooks_add` |
| Hooks remove | Ctrl+D | Remove the selected hook, after asking. | `hooks_remove` |
| Hooks reload | Ctrl+R | Read the list again. | `hooks_reload` |

In the form of a new hook, every character goes into the field with the cursor. `Enter` goes to the next field and from
the last one to the question, `Up`, `Down` and `Tab` move between the fields, and `Ctrl+U` clears one. In a question,
`Left`, `Right` and `Tab` choose the answer, `Up`, `Down`, `PgUp` and `PgDn` scroll, and `Enter` confirms. `Esc` goes back
one step, and `Ctrl+C` closes the page. These are fixed.

### Group chats

These keys work in [`/rooms`](terminal-ui.md#group-chats).

| Action | Default keys | What it does | Config name |
|---|---|---|---|
| Rooms reload | Ctrl+R | Read the list or the room again. | `rooms_reload` |
| Rooms details | F2, Ctrl+E | In a room, show a waiting command in full, and the facts about the room. | `rooms_details` |
| Rooms stop | Ctrl+X | In a room, stop the members, after asking. | `rooms_stop` |
| Rooms continue | Ctrl+T | In a room, let a paused discussion go on. | `rooms_continue` |

In the list, `Up` and `Down` choose and `Enter` opens. In a room, every character goes into the box below the messages, and
the keys for editing, `submit` and `newline` work there as in the [message box](#composer-keys). While the box is empty, `Up` and `Down` scroll the
messages, `Home` goes to the oldest one that is loaded and `End` to the newest one. With a text they move in it, and `Up` in its first
row and `Down` in its last one scroll. `PgUp`, `PgDn` and the mouse wheel always scroll. A key in the table that also edits, such as
`Ctrl+E`, edits while there is a text; `F2` always shows the details. In the question before a stop, `Enter` or `y` stops the members and `Esc` or `n` does not.
`Esc` goes back one step, and `Ctrl+C` closes the page. These are fixed. The key of `attention_next`, `Alt+A` by default, goes to the approval that waits.

## Keys that do not reach Talaria

If Option plus a letter types a character on macOS, Talaria receives that
character as text. In Terminal, open Settings → Profiles, select the active
profile, then open Keyboard and enable **Use Option as Meta key**. To keep
composing characters, rebind the fleet shortcut under the
[`[keys]` table](configuration.md#keys), for example with
`fleet_view_open = ["f12"]`, or use `/fleet`.

On macOS, F1 and F2 may be taken by the system. Nested Herdr can take Ctrl+B, and terminal flow control can take Ctrl+S. Three existing form and commit bindings use Ctrl+S; rebind them if the terminal intercepts it.

Zellij keeps many keys for itself, Alt+P, Alt+L, Ctrl+O and Ctrl+T among them. [Zellij](terminal-ui.md#zellij) has the list and two ways out.

Shift+Enter needs the keyboard enhancement protocol. Otherwise use Alt+Enter or Ctrl+J for a newline.
