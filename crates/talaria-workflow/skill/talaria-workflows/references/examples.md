# Complete workflow examples

## Hyper planner

For a routed Hyper request with a plan file, read the roster. Break the objective into
assignments with verifiable results. Identify the input each assignment needs, the files it owns
and which assignments can proceed independently. Choose a model, provider and reasoning effort
for each subagent from the available roster. Use the least expensive suitable assignment.
Include implementation, tests or independent review when the objective calls for them.
Give file readers explicit read-only instructions. Workers that change files must commit, and return
their commit and branch. The worktree of a dependent worker starts with the committed work of those
it depends on, and its first message names what is missing. So do not tell it to fetch or merge that
work. Keep all work within the operator's request.

Every assignment works in a worktree of its own, so two that change the same file clash only when
their branches are joined. Never let two assignments change one file unless one depends on the
other, directly or through others. This includes files that every part seems to need: a module
list, a route table, a package manifest, a changelog. Give such a file to one assignment, or to a
last one that joins the parts. End the prompt of every assignment with file or terminal tools with
one line that names what it changes, by path from the repository root, a folder with a final slash:
`Files to change: src/parser.rs, tests/parser/`. Write `Files to change: none` for a reader.
`workflow check` compares these lines and warns with kind `files`. Fix the plan before you present
it, or tell the operator why the overlap is intended.

When the last assignment is done, Talaria joins the commits of all assignments into one new branch.
Only commits are joined, so tell every worker that changes files to commit. A plan may have a
`check`: one shell command on one line that runs once on the joined work, as the operator, in a new
checkout of the committed files. Nothing that Git ignores is there: no `target/`, `node_modules` or
`.env`, so the command must work without them or install what it needs. Use the project's own test
command when it has one. Leave `check` out when the repository has none; no check is a fair answer,
and Talaria tells the operator that nothing tests the result. The operator approves the command with
the plan: show it in your summary, or say that there is none. It stands beside `nodes`, for example
`"check":"cargo test --workspace"`. Do not add an assignment that only merges the others' branches.

The run's `joined_work` says what became of it: `branch` and `commit`, the `check` (`command`,
`passed`, `exit`, `log`), `set_aside` and `left_out` for work that is not in the branch and why,
`notes` on what else may be missing, and `problem` with `join_later` when nothing could be joined.
After a failed check, `find_failing` has the `command` that finds the work that fails and joins the
rest, and what it `takes`: many more checks, so ask the operator before you run it.
Tell the operator the branch, whether the check passed, failed or did not run, or that nothing
tested it, and everything that is not in it. Never merge the branch without their yes.

Write a complete JSON draft to the file named by Talaria. Each id stays stable across revisions.
Use a unique phase title per node. The name is a short filename-safe workflow name.
For example:

```json
{"name":"review-parser","description":"Check parser compatibility","nodes":[
  {"id":"survey","title":"Survey the parser","prompt":"Read the parser and existing tests without editing files. Identify the accepted input forms. Files to change: none","expected_result":"List each input form and its source location.","model":"<roster model>","provider":"<roster provider>","effort":"low","toolsets":["file"],"depends_on":[]},
  {"id":"assess","title":"Assess compatibility","prompt":"Use the survey to identify compatibility risks.","expected_result":"A finding and supporting evidence for each risk.","model":"<roster model>","provider":"<roster provider>","effort":"high","toolsets":["todo"],"depends_on":["survey"]}
]}
```

Use actual model and provider names. Choose tools from file, terminal, web and todo. Each node
receives the results from its dependencies. Check the draft with `workflow check <plan-path> --json`
and keep the returned `plan_revision`.
Present the complete assignment and staffing summary. Offer to handle planning in chat or open
the populated planner. Either path needs explicit approval for execution. Return from the turn
so Talaria can present the draft.

For a chat revision, reread the file first to pick up operator edits. Preserve unaffected fields
and ids, validate the revised graph, and present it for fresh approval. A question about a plan
only needs an answer. When the operator approves a specific revision, pass that exact digest with
`workflow run <plan-path> --plan-revision <digest>` using the profile, budget, and background
execution rules in the main skill. For approval in chat, include the SHA-256 hash of the draft's
exact bytes in the proposal and retain it for the run. A changed draft requires a new review.
Checking the draft or computing its hash does not count as approval. Never supply a revision
the operator has not approved, substitute a script for a plan, or reuse an earlier approval.

Use tiers only after roster validation. Each reader is told not to edit, and every code worker gets a separate worktree. A null result means that agent failed: name it in the final result or retry it, and never drop it silently. Any schema field a script tests or branches on lists its allowed words with `enum`, and the prompt names the same words (see "Status words" in script-api.md). Leave `maxTurns` out of every call. A new project folder outside a git repository first needs one unisolated agent that runs `git init` and an initial commit; see "New project" in script-api.md.

## Review through three lenses

```js
export const meta = {name:'three-lens-review',description:'Review through independent lenses, verify findings, and synthesize'};
const input = args ?? {};
const findingSchema = {type:'object',properties:{findings:{type:'array',items:{type:'object',properties:{id:{type:'string'},file:{type:'string'},line:{type:'integer'},title:{type:'string'}},required:['id','file','line','title']}}},required:['findings']};
phase('Review');
const lenses = ['correctness','security','simplicity'];
const reviews = await parallel(lenses.map(lens => () => agent(`Review ${input.target ?? 'the change'} for ${lens}. Do not edit files.`,{label:`review:${lens}`,tier:'survey',schema:findingSchema,toolsets:['file'],isolation:'worktree'})));
const failedLenses = lenses.filter((_, i) => reviews[i] == null);
const findings = reviews.flatMap(result => Array.isArray(result?.findings) ? result.findings : []);
phase('Verify');
const verified = await pipeline(findings, finding => agent(`Verify this finding without editing files: ${JSON.stringify(finding)}. Answer verdict with exactly one of: confirmed, rejected.`,{label:`verify:${finding.id}`,tier:'judge',schema:{type:'object',properties:{verdict:{enum:['confirmed','rejected']},reason:{type:'string'}},required:['verdict','reason']},toolsets:['file'],isolation:'worktree'}));
phase('Synthesize');
return await agent(`Summarize the findings and verification results, and say plainly which lenses failed (${JSON.stringify(failedLenses)}) and which verifications are null: ${JSON.stringify({findings,verified})}`,{label:'synthesize',tier:'judge',schema:{type:'object',properties:{summary:{type:'string'}},required:['summary']},toolsets:['todo']});
```

## Research and deduplicate leads

```js
export const meta = {name:'research-sweep',description:'Search independently and read each distinct lead once'};
const input = args ?? {};
phase('Search');
const searches = await parallel([1,2,3].map(i => () => agent(`Research ${input.topic ?? 'the requested topic'} from angle ${i}.`,{label:`search:${i}`,tier:'survey',schema:{type:'object',properties:{leads:{type:'array',items:{type:'object',properties:{ref:{type:'string'},why:{type:'string'}},required:['ref','why']}}},required:['leads']},toolsets:['web']})));
const leads = new Map();
for (const result of searches) for (const lead of Array.isArray(result?.leads) ? result.leads : []) if (typeof lead.ref === 'string') leads.set(lead.ref,lead);
phase('Read');
const reading = await pipeline([...leads.values()], lead => agent(`Read ${lead.ref} and explain its evidence for ${input.topic ?? 'the topic'}.`,{label:`read:${lead.ref}`,tier:'survey',schema:{type:'object',properties:{summary:{type:'string'}},required:['summary']},toolsets:['web']}));
return await agent(`Synthesize these research notes, preserving uncertainty: ${JSON.stringify(reading)}`,{label:'synthesize',tier:'judge',schema:{type:'object',properties:{summary:{type:'string'}},required:['summary']},toolsets:['todo']});
```

## Plan, build independently, and review

```js
export const meta = {name:'implementation-fanout',description:'Plan independent tasks, build them on branches, then review'};
const input = args ?? {};
phase('Plan');
const plan = await agent(`Plan independent tasks for ${input.goal ?? 'the requested change'}.`,{label:'plan',tier:'judge',schema:{type:'object',properties:{tasks:{type:'array',items:{type:'object',properties:{id:{type:'string'},goal:{type:'string'}},required:['id','goal']}}},required:['tasks']},toolsets:['todo']});
phase('Build');
const builds = await pipeline(Array.isArray(plan?.tasks) ? plan.tasks : [], task => agent(`Implement ${task.goal}. Run the tests and commit on your branch. Report your commit; do not merge other branches. Answer status with exactly one of: done, blocked.`,{label:`build:${task.id}`,tier:'builder',schema:{type:'object',properties:{status:{enum:['done','blocked']},commit:{type:'string'}},required:['status','commit']},toolsets:['file','terminal'],isolation:'worktree'}));
const blocked = builds.filter(b => b?.status === 'blocked');
const failedBuilds = builds.filter(b => b == null).length;
phase('Review');
return await agent(`Review these branch results without editing files (a null entry is a build that failed; ${failedBuilds} failed, ${blocked.length} reported blocked; name each): ${JSON.stringify(builds)}. Identify what still needs integration.`,{label:'review',tier:'judge',schema:{type:'object',properties:{summary:{type:'string'}},required:['summary']},toolsets:['file'],isolation:'worktree'});
```
