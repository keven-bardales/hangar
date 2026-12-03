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
      pr: { number: 12, state: 'pr-open', label: 'abierto', url: 'https://example.com/shop-web/pull/12' },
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
      cwd: '/home/alex/code/api-rate-limits',
      screen: '',
      account: false,
      main: false,
      waiting: null,
      waitingRank: 9,
      inHand: true,
      quietMs: 3 * 1000,
      pr: { number: 7, state: 'pr-draft', label: 'borrador', url: 'https://example.com/api/pull/7' },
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
  { path: 'src/checkout/handler.ts', status: 'M', untracked: false },
  { path: 'src/checkout/notes.md', status: '?', untracked: true },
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

module.exports = { sessions, views, turns, files, changes, commits, patch, notices, worktrees, chats, commands, terminal };
