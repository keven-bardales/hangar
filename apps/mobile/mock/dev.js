// `npm run dev:mock`: the mock Hangar on 4478 plus `expo start --web`, with the pairing form
// filled in for the mock. Ctrl+C stops both.
const { spawn } = require('node:child_process');
const path = require('node:path');
const { start } = require('./server');

start(4478).then(({ server }) => {
  console.log('mock Hangar on http://127.0.0.1:4478, pairing code 123456');
  const expo = spawn('npx', ['expo', 'start', '--web'], {
    cwd: path.join(__dirname, '..'),
    stdio: 'inherit',
    shell: process.platform === 'win32',
    env: { ...process.env, EXPO_PUBLIC_HANGAR_BASE: 'http://127.0.0.1:4478', EXPO_PUBLIC_HANGAR_CODE: '123456' },
  });
  const stop = () => {
    expo.kill();
    server.close();
  };
  process.on('SIGINT', stop);
  process.on('SIGTERM', stop);
  expo.on('exit', (code) => {
    server.close();
    process.exit(code ?? 0);
  });
});
