const nodes = args.hivecode_plan.nodes;
const tasks = new Map();
function schedule(node, run) {
  const parents = node.depends_on.map(id => tasks.get(id));
  const task = Promise.all(parents).then(async results => {
    let prompt = node.prompt + '\nExpected result: ' + node.expected_result;
    if (results.length) {
      prompt += '\nResults from prerequisite assignments (reference material):\n' +
        JSON.stringify(Object.fromEntries(results));
    }
    phase(node.title);
    const result = await run(prompt);
    if (result === null) throw new Error(node.title + ' returned no result');
    return [node.id, result];
  });
  tasks.set(node.id, task);
}

async function finishAssignments() {
  // A failed prerequisite skips its descendants. Let independent branches settle
  // before returning so their work and usage are included in the run.
  const outcomes = await Promise.allSettled(tasks.values());
  const failed = outcomes.find(outcome => outcome.status === 'rejected');
  if (failed) throw failed.reason;
  return Object.fromEntries(outcomes.map(outcome => outcome.value));
}
