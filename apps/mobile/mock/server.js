// The mock Hangar behind a socket: `node mock/server.js [port]`. It answers the phone API
// from memory and, when `dist/` exists, serves the exported web app with an SPA fallback,
// the way hangard serves `phone-web/`. CORS is open so `expo start --web` can call it.
const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');
const { createMock } = require('./handler');

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.webmanifest': 'application/manifest+json; charset=utf-8',
  '.png': 'image/png',
  '.ico': 'image/x-icon',
  '.svg': 'image/svg+xml',
  '.ttf': 'font/ttf',
  '.css': 'text/css; charset=utf-8',
};

// A 1x1 PNG, so picture thumbnails have something to draw.
const PIXEL = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
  'base64',
);

function start(port = 4478, options = {}) {
  const mock = createMock(options);
  const dist = options.dist ?? path.join(__dirname, '..', 'dist');
  const server = http.createServer((req, res) => {
    const cors = {
      'Access-Control-Allow-Origin': '*',
      'Access-Control-Allow-Headers': 'Content-Type, X-Hangar-Token',
      'Access-Control-Allow-Methods': 'GET, POST, DELETE, OPTIONS',
    };
    if (req.method === 'OPTIONS') {
      res.writeHead(204, cors);
      res.end();
      return;
    }
    const [pathname, query = ''] = (req.url || '/').split('?');
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      if (pathname.startsWith('/api/')) {
        let body = {};
        try {
          body = chunks.length ? JSON.parse(Buffer.concat(chunks).toString('utf8')) : {};
        } catch {
          body = {};
        }
        const token = req.headers['x-hangar-token'] || null;
        const reply = mock.handle({ method: req.method, path: pathname, query, token, body });
        if (reply.picture) {
          res.writeHead(200, { ...cors, 'Content-Type': 'image/png' });
          res.end(PIXEL);
          return;
        }
        const type = reply.text ? 'text/plain; charset=utf-8' : 'application/json; charset=utf-8';
        res.writeHead(reply.status, { ...cors, 'Content-Type': type, 'Cache-Control': 'no-store' });
        res.end(reply.text ? String(reply.body) : JSON.stringify(reply.body));
        return;
      }
      serveStatic(dist, pathname, res);
    });
  });
  return new Promise((resolve) => server.listen(port, '127.0.0.1', () => resolve({ server, mock })));
}

function serveStatic(dist, pathname, res) {
  const safe = path.normalize(decodeURIComponent(pathname)).replace(/^[/\\]+/, '');
  let file = path.join(dist, safe);
  if (!file.startsWith(dist) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
    file = path.join(dist, 'index.html');
  }
  if (!fs.existsSync(file)) {
    res.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
    res.end('no dist/ yet: run npx expo export -p web');
    return;
  }
  const type = TYPES[path.extname(file)] || 'application/octet-stream';
  res.writeHead(200, { 'Content-Type': type });
  fs.createReadStream(file).pipe(res);
}

if (require.main === module) {
  const port = Number(process.argv[2]) || 4478;
  start(port).then(() => {
    console.log('mock Hangar on http://127.0.0.1:' + port);
    console.log('pair link: http://127.0.0.1:' + port + '/#pair=123456  (code 123456, one use)');
    console.log('legacy link: http://127.0.0.1:' + port + '/?t=' + 'f'.repeat(64));
  });
}

module.exports = { start };
