export const meta = { name: 'hunt', description: 'ordinary agents around a swarm' };
const route = { model: 'scripted-model', provider: 'scripted' };
const source = await agent('Read the source.', { label: 'source', ...route });
const [found, history] = await parallel([
  () =>
    swarm({
      charter: { goal: `Find out who draws the footer twice. ${source}`, criteria: ['The cause is named.'] },
      roles: {
        coordinator: { tools: ['file'], ladder: [['strong']] },
        worker: { tools: ['file', 'terminal'], ladder: [['cheap']] },
      },
      budget: { at_once: 3 },
    }),
  () => agent('Read the history.', { label: 'history', ...route }),
]);
const report = await agent(`Write the report. ${found.answer} ${history}`, { label: 'report', ...route });
return { source, found, history, report };
