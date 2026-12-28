// The mock Hangar behind a socket: `node mock/server.js [port]`. It answers the phone API
// from memory and, when `dist/` exists, serves the exported web app with an SPA fallback,
// the way hangard serves `phone-web/`. CORS is open so `expo start --web` can call it.
const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');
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

/** Text goes compressed to whoever takes it, as hangard sends it. */
function send(req, res, status, headers, body) {
  const data = Buffer.from(body);
  const text = /^(text|application)\/|svg|ttf/.test(headers['Content-Type']);
  if (text && data.length >= 1024 && /\bgzip\b/.test(req.headers['accept-encoding'] || '')) {
    res.writeHead(status, { ...headers, 'Content-Encoding': 'gzip', Vary: 'Accept-Encoding' });
    res.end(zlib.gzipSync(data, { level: 5 }));
    return;
  }
  res.writeHead(status, headers);
  res.end(data);
}

function start(port = 4478, options = {}) {
  const mock = createMock(options);
  const dist = options.dist ?? path.join(__dirname, '..', 'dist');
  const server = http.createServer((req, res) => {
    const cors = {
      'Access-Control-Allow-Origin': '*',
      'Access-Control-Allow-Headers': 'Content-Type, X-Hangar-Token, X-Hangar-Unlock',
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
        const unlock = req.headers['x-hangar-unlock'] || null;
        const reply = mock.handle({ method: req.method, path: pathname, query, token, unlock, body });
        if (reply.picture) {
          res.writeHead(200, { ...cors, 'Content-Type': 'image/png' });
          res.end(PIXEL);
          return;
        }
        if (reply.file) {
          res.writeHead(200, { ...cors, 'Content-Type': 'application/octet-stream' });
          res.end(String(reply.body));
          return;
        }
        const type = reply.text ? 'text/plain; charset=utf-8' : 'application/json; charset=utf-8';
        const headers = { ...cors, 'Content-Type': type, 'Cache-Control': 'no-store' };
        send(req, res, reply.status, headers, reply.text ? String(reply.body) : JSON.stringify(reply.body));
        return;
      }
      serveStatic(dist, pathname, req, res);
    });
  });
  return new Promise((resolve) => server.listen(port, '127.0.0.1', () => resolve({ server, mock })));
}

function serveStatic(dist, pathname, req, res) {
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
  send(req, res, 200, { 'Content-Type': type }, fs.readFileSync(file));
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
