// Sample data for the mock Hangar server, shaped exactly like the JSON the routes in
// `crates/hangar-core/src/phone.rs` send. Neutral names only.

const minute = 60 * 1000;

function sessions() {
  return [
    {
      id: 's1',
      title: 'shop-web: checkout timeout',
      project: 'shop-web',
      branch: 'alex/checkout-timeout',
      state: 'needs-you',
      unread: true,
      asleep: false,
      idleMs: 40 * 1000,
      hasChat: true,
      cwd: '/home/alex/code/shop-web-checkout',
      screen: '',
      account: false,
      main: false,
      waiting: 'asked',
      waitingRank: 0,
      inHand: true,
      quietMs: 40 * 1000,
      pr: { number: 12, state: 'pr-open', label: 'abierto', url: 'https://example.com/shop-web/pull/12', title: 'Give large carts time to check out', review: 'review-required', checks: { passing: 6, failing: 1, running: 1, failed: ['e2e / checkout'] } },
      question: { text: 'Raise the timeout to 10 seconds?', options: [{ digit: 1, label: 'Yes, raise it' }, { digit: 2, label: 'No, page the query' }] },
      need: 'approve the new timeout',
      line: 'cause found, fix ready',
      model: 'Opus',
      context: 41,
      links: [
        { label: 'SHOP-42', url: 'https://example.com/tickets/SHOP-42' },
        { label: 'PR #12', url: 'https://example.com/shop-web/pull/12' },
        { label: 'repo', url: 'https://example.com/shop-web' },
      ],
    },
    {
      id: 's2',
      title: 'api: rate limits',
      project: 'api',
      branch: 'alex/rate-limits',
      state: 'working',
      unread: false,
      asleep: false,
      idleMs: 3 * 1000,
      hasChat: true,
      agents: { running: 3, sinceMs: Date.now() - 187 * minute, quiet: 1 },
      cwd: '/home/alex/code/api-rate-limits',
      screen: '',
      account: false,
      main: false,
      waiting: null,
      waitingRank: 9,
      inHand: true,
      quietMs: 3 * 1000,
      pr: { number: 7, state: 'pr-draft', label: 'borrador', url: 'https://example.com/api/pull/7' },
      line: 'Writing the limiter tests',
      model: 'Sonnet',
      context: 86,
      links: [],
    },
    {
      id: 's3',
      title: 'docs',
      project: 'docs',
      branch: 'main',
      state: 'done',
      unread: false,
      asleep: true,
      idleMs: 3 * 60 * minute,
      hasChat: false,
      cwd: '/home/alex/code/docs',
      screen: '',
      account: false,
      main: true,
      waiting: null,
      waitingRank: 9,
      inHand: false,
      quietMs: null,
      pr: null,
      links: [],
    },
    {
      id: 's4',
      title: 'api: new session',
      project: 'api',
      branch: 'alex/metrics',
      state: 'needs-you',
      unread: false,
      asleep: false,
      idleMs: 12 * 1000,
      hasChat: false,
      cwd: '/home/alex/code/api-metrics',
      screen:
        '+-- Claude account --------------------------------\n| account : personal [personal]\n| config  : default (~/.claude)\n+--------------------------------------------------\n[Enter] = personal   |  1) personal  2) work   |  n = cancel\nAccount?',
      account: true,
      main: false,
      waiting: 'asked',
      waitingRank: 0,
      inHand: true,
      quietMs: null,
      pr: null,
      links: [],
    },
  ];
}

const views = [
  { name: 'api work', states: [], unread: false, project: 'api', hideMain: true, hideDetached: false },
];

function turns(now) {
  const at = (ago) => new Date(now - ago).toISOString();
  return [
    { who: 'user', at: at(30 * minute), text: 'Checkout times out on large carts. Can you find out why?', steps: [] },
    {
      who: 'agent',
      at: at(29 * minute),
      text: '',
      steps: [
        { kind: 'thinking', text: 'Start with the checkout handler and its timeouts.\nThen the cart query.' },
        {
          kind: 'tool',
          name: 'Bash',
          summary: 'Bash(rg -n timeout src/checkout)',
          input: '{\n  "command": "rg -n timeout src/checkout"\n}',
          result: 'src/checkout/handler.ts:41:  timeout: 3000,',
          failed: false,
        },
      ],
    },
    {
      who: 'agent',
      at: at(28 * minute),
      text: '',
      steps: [
        {
          kind: 'tool',
          name: 'Read',
          summary: 'Read(src/checkout/handler.ts)',
          input: '{\n  "file_path": "src/checkout/handler.ts"\n}',
          result: 'export const config = {\n  timeout: 3000,\n};',
          failed: false,
        },
      ],
    },
    {
      who: 'agent',
      at: at(27 * minute),
      text:
        '## Cause\n\nCheckout fails because **the handler gives up after 3 seconds** and a 200-item cart takes 4.\n\n' +
        '- **Where:** `src/checkout/handler.ts:41` sets `timeout: 3000`.\n' +
        '- **Fix:** raise it to 10 seconds and page the cart query.\n\n' +
        '| File | Change |\n| --- | --- |\n| `src/checkout/handler.ts` | timeout 10000 |\n\n' +
        '```ts\nexport const config = {\n  timeout: 10000, // large carts take 4 s\n};\n```\n\n' +
        'Screenshot of the failing request: /home/alex/.local/state/hangar/phone-images/1700000000000.png\n\n' +
        'See [the ticket](https://example.com/tickets/SHOP-42).\n\n' +
        '📍 Estado: cause found, fix ready\n⏭️ Te necesito para: approve the new timeout',
      steps: [],
    },
  ];
}

const block = (value) => '```hangar\n' + JSON.stringify(value) + '\n```\n\n';

/** A conversation with an answer to finished background work and the blocks an agent draws. */
function drawnTurns(now) {
  const at = (ago) => new Date(now - ago).toISOString();
  return [
    { who: 'user', at: at(20 * minute), text: 'How do we limit requests?', steps: [] },
    { who: 'agent', at: at(18 * minute), text: '✅ The load test passed: 1,200 requests a second.', notice: { title: 'load test', failed: false }, steps: [] },
    {
      who: 'agent',
      at: at(10 * minute),
      text:
        'Two ways to do it:\n\n' +
        block({ type: 'options', title: 'Where the limit lives', options: [
          { name: 'Redis', summary: 'One counter for every server', pros: ['Exact'], cons: ['One more service'], cost: '2 days', recommended: true },
          { name: 'In memory', summary: 'One counter per server', pros: ['Nothing to run'], cons: ['Counts apart'] },
        ] }) +
        block({ type: 'stats', items: [{ label: 'Requests a second', value: 1200, delta: '+12%' }, { label: 'Errors', value: 3, delta: '-2', tone: 'ok' }] }) +
        block({ type: 'chart', title: 'Latency', kind: 'line', labels: ['Mon', 'Tue', 'Wed', 'Thu', 'Fri'], unit: 'ms', series: [{ name: 'Before', values: [120, 180, 160, 210, 190] }, { name: 'After', values: [80, 90, 70, 95, 85] }] }) +
        block({ type: 'chart', title: 'Requests', kind: 'bar', labels: ['Mon', 'Tue', 'Wed'], series: [{ name: 'Allowed', values: [30, 42, 38] }, { name: 'Refused', values: [4, 9, 2] }] }) +
        block({ type: 'flow', title: 'A request', nodes: [{ id: 'a', label: 'Phone' }, { id: 'b', label: 'Limit', tone: 'warn' }, { id: 'c', label: 'API', tone: 'ok' }], edges: [{ from: 'a', to: 'b', label: 'asks' }, { from: 'b', to: 'c', label: 'under 100' }] }) +
        block({ type: 'steps', title: 'Plan', steps: [{ label: 'Measure', status: 'done' }, { label: 'Add the counter', status: 'doing', detail: 'src/limit.ts' }, { label: 'Try it', status: 'todo' }] }) +
        block({ type: 'progress', items: [{ label: 'Coverage', value: 30, max: 40 }] }) +
        block({ type: 'diff', path: 'src/limit.ts', before: 'const max = 10;', after: 'const max = 100;' }) +
        block({ type: 'callout', tone: 'warn', text: 'The migration locks the table for 2 seconds.' }) +
        '📍 Estado: plan ready\n⏭️ Te necesito para: pick one',
      steps: [],
    },
  ];
}

const files = {
  'README.md': '# shop-web\n\nThe storefront.\n',
  'package.json': '{\n  "name": "shop-web",\n  "private": true\n}\n',
  'src/checkout/handler.ts':
    "import { pageCart } from './cart';\n\n/* Large carts take 4 s. */\nexport const config = {\n  timeout: 3000,\n};\n\nexport function checkout(id: string): Promise<void> {\n  return pageCart(id, config.timeout);\n}\n",
  'src/checkout/cart.ts':
    'export async function pageCart(id: string, timeout: number): Promise<void> {\n  // pages of 50 items\n  void id;\n  void timeout;\n}\n',
  '.env': 'SECRET=never-served\n',
};

const changes = [
  { path: 'src/checkout/handler.ts', status: 'M', untracked: false, added: 1, removed: 1 },
  { path: 'src/checkout/notes.md', status: '?', untracked: true, added: 4, removed: 0 },
];

const shots = '/home/alex/code/shop-web-checkout/evidence/';
const evidence = {
  files: [
    { path: shots + 'cart-200-items.png', name: 'cart-200-items.png', kind: 'image', atMs: 1700000000000 },
    { path: shots + 'checkout-done.png', name: 'checkout-done.png', kind: 'image', atMs: 1699999990000 },
    { path: shots + 'report.pdf', name: 'report.pdf', kind: 'pdf', atMs: 1699999980000 },
  ],
  artifacts: [{ label: 'Checkout timings', url: 'https://example.com/artifacts/timings' }],
};

const document = { path: '/home/alex/Documentos/CV Alex 2026.pdf', name: 'CV Alex 2026.pdf', bytes: 184320, atMs: 1699999980000 };

const computerTurns = (now, prompt) => [
  { who: 'user', at: new Date(now).toISOString(), text: prompt, steps: [] },
  {
    who: 'agent',
    at: new Date(now + 9000).toISOString(),
    text: 'Lo encontré en Documentos, es la versión de octubre:\n\n`' + document.path + '`\n\nTe lo dejo abajo para que lo descargues.',
    steps: [],
  },
];

const commits = [
  { sha: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678', short: 'a1b2c3d', subject: 'fix: raise the checkout timeout', author: 'alex', when: 'hace 20 minutos' },
  { sha: 'b2c3d4e5f60718293a4b5c6d7e8f901234567890', short: 'b2c3d4e', subject: 'test: cover large carts', author: 'alex', when: 'hace 2 horas' },
];

const patch =
  'diff --git a/src/checkout/handler.ts b/src/checkout/handler.ts\nindex 1111111..2222222 100644\n--- a/src/checkout/handler.ts\n+++ b/src/checkout/handler.ts\n@@ -3,5 +3,5 @@\n /* Large carts take 4 s. */\n export const config = {\n-  timeout: 3000,\n+  timeout: 10000,\n };\n';

function notices(now) {
  return [
    { session: 's1', summary: 'Te necesita: shop-web', project: 'shop-web', state: 'needs-you', atMs: now - 40 * 1000, read: false },
    { session: 's2', summary: 'Terminó: api', project: 'api', state: 'done', atMs: now - 50 * minute, read: true },
  ];
}

const worktrees = [
  { repo: 'shop-web', repoPath: '/home/alex/code/shop-web', dir: 'shop-web', branch: 'main', path: '/home/alex/code/shop-web', main: true, taken: false },
  { repo: 'shop-web', repoPath: '/home/alex/code/shop-web', dir: 'shop-web-checkout', branch: 'alex/checkout-timeout', path: '/home/alex/code/shop-web-checkout', main: false, taken: true },
  { repo: 'api', repoPath: '/home/alex/code/api', dir: 'api', branch: 'main', path: '/home/alex/code/api', main: true, taken: false },
];

const chats = [
  { name: 'ideas', title: 'ideas', path: '/home/alex/hangar-chats/ideas', taken: false },
];

const commands = [
  { name: '/review', what: 'Review the current diff', where: 'claude' },
  { name: '/ship', what: 'Commit, push and open a pull request', where: 'skill' },
];

const terminal =
  '$ npm test\n\n> shop-web@1.0.0 test\n> jest\n\n PASS  src/checkout/handler.test.ts\n  ✓ large carts finish (812 ms)\n\nTests: 1 passed, 1 total\n';

// The example key of RFC 8291, so a browser accepts it and nothing can be sent with it.
const pushKey = 'BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8';

/** An agent's screen as `GET live` draws it: Claude Code's own colours, with a box to type in. */
const agentScreen = (typed) => ({
  cols: 80,
  lines: [
    [['● ', '#7ee787', null, 0], 'Leí ', ['src/checkout/total.ts', '#79c0ff', null, 0], ' y el redondeo se hace dos veces.'],
    [],
    [['● ', '#7ee787', null, 0], ['Update', null, null, 1], '(src/checkout/total.ts)'],
    [['  ⎿  Updated with 2 additions and 1 removal', '#8b949e', null, 0]],
    [['     41 -  return round(round(sum) * rate);', '#ffdcd7', '#5d1f1a', 0]],
    [['     41 +  const total = sum * rate;', '#aff5b4', '#1b4721', 0]],
    [['     42 +  return round(total);', '#aff5b4', '#1b4721', 0]],
    [],
    [['✻ ', '#d2a8ff', null, 0], ['Corriendo las pruebas…', '#d2a8ff', null, 2], ['  (12s · esc to interrupt)', '#8b949e', null, 0]],
    [],
    [['─'.repeat(78), '#484f58', null, 0]],
    ['> ' + typed.replace(/[\r\n]/g, '')],
    [['─'.repeat(78), '#484f58', null, 0]],
    [['  ⏵⏵ accept edits on', '#d2a8ff', null, 0], ['  (shift+tab to cycle)', '#8b949e', null, 0]],
  ],
  cursor: [11, 2 + typed.length],
});

/** An empty terminal after what was typed into it, with an answer to `ls`. */
const shellScreen = (typed) => {
  const prompt = [['alex@mock-machine', '#7ee787', null, 1], ':', ['~/code/shop-web', '#79c0ff', null, 1], '$ '];
  const width = 'alex@mock-machine:~/code/shop-web$ '.length;
  const commands = typed.split(/\r\n|\r|\n/);
  const lines = commands.flatMap((command, i) => {
    const line = [[...prompt, command]];
    if (i === commands.length - 1) return line;
    if (command === 'ls') return [...line, [['apps', '#79c0ff', null, 1], '  ', ['packages', '#79c0ff', null, 1], '  package.json  README.md']];
    return command ? [...line, [command + ': hecho (mock)']] : line;
  });
  return { cols: 57, lines, cursor: [lines.length - 1, width + commands[commands.length - 1].length] };
};

const modes = ['default', 'acceptEdits', 'plan', 'auto', 'bypassPermissions'];

function agents() {
  const now = Date.now();
  const one = (id, name, more) => ({
    session: 's2', id, name, kind: 'general-purpose', state: 'running', doing: null, tools: 12,
    startedMs: now - 34 * minute, lastMs: now - 5000, parent: null, waiting: false, quiet: false, ...more,
  });
  return {
    nowMs: now,
    agents: [
      one('a1', 'Load test the limiter', { kind: 'Explore', parent: 'a2', doing: 'Bash \u00b7 npm run load -- --rate 200' }),
      one('a2', 'Limiter on every public route', { waiting: true, doing: 'Agent \u00b7 Load test the limiter', tools: 88 }),
      one('a3', 'Rewrite the retry docs', { startedMs: now - 187 * minute, lastMs: now - 42 * minute, quiet: true, doing: 'Bash \u00b7 git push', tools: 140 }),
      one('a4', 'Find who calls the old client', { kind: 'Explore', state: 'finished', startedMs: now - 70 * minute, lastMs: now - 58 * minute, doing: 'Nine files still call it.' }),
      one('a5', 'Try Redis for the counters', { state: 'stopped', startedMs: now - 200 * minute, lastMs: now - 170 * minute, doing: 'Bash \u00b7 docker compose up redis' }),
    ],
  };
}

module.exports = { agents, modes, agentScreen, shellScreen, pushKey, document, computerTurns, sessions, views, turns, drawnTurns, files, changes, evidence, commits, patch, notices, worktrees, chats, commands, terminal };
