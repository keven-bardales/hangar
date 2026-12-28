// A Hangar phone API in memory, for tests and for developing the app without a real Hangar.
// `handle` is a function from a request to a reply, like `answer` in phone.rs, so tests call
// it directly and `server.js` puts it behind a socket. No dependencies.

const data = require('./data');

const ok = (body) => ({ status: 200, body });
const fail = (status, error) => ({ status, body: { error } });

function hash(text) {
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619) >>> 0;
  }
  return h.toString(16).padStart(16, '0');
}

function param(query, name) {
  for (const pair of (query || '').split('&')) {
    const at = pair.indexOf('=');
    if (at >= 0 && pair.slice(0, at) === name) {
      return decodeURIComponent(pair.slice(at + 1).replace(/\+/g, ' '));
    }
  }
  return null;
}

const KEYS = ['enter', 'esc', 'up', 'down', 'left', 'right', 'tab', 'shift-tab', 'ctrl-c', 'space'];
const isSecret = (name) => /^\.env(\.|$)/.test(name) && !/\.(example|sample)$/.test(name);

/**
 * A mock Hangar. `codes` are the pairing codes it accepts once each; `token` is a legacy token
 * that always works, like the one in config.json.
 */
function createMock(options = {}) {
  const now = options.now || (() => Date.now());
  const state = {
    sessions: data.sessions(),
    chats: { s1: data.turns(now()), s2: data.drawnTurns(now()) },
    files: { ...data.files },
    notices: data.notices(now()),
    freeChats: data.chats.map((c) => ({ ...c })),
    codes: new Map((options.codes || ['123456']).map((code) => [code, now() + 5 * 60 * 1000])),
    tries: 0,
    devices: [],
    push: [],
    computer: null,
    grants: 0,
    legacy: options.token || 'f'.repeat(64),
    log: [],
  };

  function deviceFor(token) {
    return state.devices.find((d) => d.token === token);
  }

  function authorized(token) {
    if (!token) return false;
    if (token === state.legacy) return true;
    const device = deviceFor(token);
    if (device) device.last_seen = Math.floor(now() / 1000);
    return !!device;
  }

  function pair(body) {
    state.tries += 1;
    if (state.tries > 20) return fail(429, 'demasiados intentos');
    const code = String((body && body.code) || '');
    const until = state.codes.get(code);
    if (until === undefined) return fail(401, 'código inválido');
    state.codes.delete(code);
    if (until < now()) return fail(410, 'el código venció');
    const token = Array.from({ length: 64 }, (_, i) => ((i * 7 + state.devices.length) % 16).toString(16)).join('');
    const device = {
      id: 'd' + (state.devices.length + 1),
      name: String((body && body.name) || 'phone'),
      created: Math.floor(now() / 1000),
      last_seen: Math.floor(now() / 1000),
      token,
    };
    state.devices.push(device);
    return ok({ token, device: device.id });
  }

  /** The mock never holds a request: like an older Hangar, it answers `?wait=` at once. */
  function sessionsReply(query) {
    const group = (title, keep) => ({ title, ids: state.sessions.filter(keep).map((s) => s.id) });
    const body = {
      sessions: state.sessions,
      notices: state.notices.filter((n) => !n.read).length,
      views: data.views,
      desktop: [
        group('Te necesitan', (s) => s.state === 'needs-you'),
        group('Trabajando', (s) => s.state === 'working'),
        group('Listas', (s) => s.state === 'done' || s.state === 'paused'),
      ],
    };
    body.computer = state.computer;
    const version = hash(JSON.stringify(body));
    if (param(query, 'known') === version) return ok({ same: true, version });
    return ok({ ...body, version });
  }

  /** Takes any answer to its challenge: the real server checks the signature (`unlock.rs`). */
  function lock(method, device, open, body) {
    if (method === 'GET') return ok({ on: !!(device && device.lock), unlocked: !device || !device.lock || open, credential: (device && device.lock) || null });
    if (!device) return fail(403, 'este teléfono entró con el enlace viejo: emparejalo de nuevo con un código');
    const grant = () => {
      device.grant = 'g' + (state.grants += 1);
      return ok({ grant: device.grant });
    };
    switch (body.do) {
      case 'challenge':
        device.challenge = 'Y2hhbGxlbmdl';
        return ok({ challenge: device.challenge, device: device.id });
      case 'on':
        if (device.lock && !open) return fail(423, 'Hangar está bloqueado en este teléfono');
        if (!device.challenge || !body.credential || !body.authData) return fail(403, 'no pude comprobar que sos vos, probá de nuevo');
        device.challenge = null;
        device.lock = body.credential;
        return grant();
      case 'open':
        if (!device.challenge || body.credential !== device.lock || !body.signature) return fail(403, 'no pude comprobar que sos vos, probá de nuevo');
        device.challenge = null;
        return grant();
      case 'close':
        device.grant = undefined;
        return ok({ unlocked: false });
      case 'off':
        if (device.lock && !open) return fail(423, 'Hangar está bloqueado en este teléfono');
        device.lock = undefined;
        device.grant = undefined;
        return ok({ on: false });
      default:
        return fail(400, 'pedido desconocido');
    }
  }

  function chatOf(session, query) {
    const n = Math.max(1, Math.min(400, Number(param(query, 'n')) || 60));
    const turns = (state.chats[session.id] || []).slice(-n);
    const body = {
      id: session.id,
      title: session.title,
      project: session.project,
      branch: session.branch,
      state: session.state,
      asleep: session.asleep,
      screen: session.screen,
      account: session.account,
      links: session.links,
      pr: session.pr,
      question: session.question || null,
      turns,
      note: session.hasChat ? '' : 'esta sesión todavía no reportó su id de Claude Code',
    };
    const version = hash(JSON.stringify(body));
    if (param(query, 'known') === version) return ok({ same: true, version });
    return ok({ ...body, version });
  }

  function say(session, text) {
    const turns = (state.chats[session.id] = state.chats[session.id] || []);
    turns.push({ who: 'user', at: new Date(now()).toISOString(), text, steps: [] });
    turns.push({ who: 'agent', at: new Date(now() + 1000).toISOString(), text: 'Recibido (mock): ' + text.slice(0, 80), steps: [] });
    session.hasChat = true;
    const waking = session.asleep;
    session.asleep = false;
    return ok({ sent: !waking, waking });
  }

  function tree(query) {
    const asked = (param(query, 'path') || '').replace(/^\/+|\/+$/g, '');
    const prefix = asked ? asked + '/' : '';
    const names = new Map();
    for (const path of Object.keys(state.files)) {
      if (!path.startsWith(prefix)) continue;
      const rest = path.slice(prefix.length);
      const [head, ...tail] = rest.split('/');
      names.set(head, tail.length > 0);
    }
    if (asked && !names.size) return fail(404, 'esa ruta no está en el worktree');
    const changed = new Map(data.changes.map((c) => [c.path, c.status]));
    const entries = [...names]
      .sort(([a, ad], [b, bd]) => Number(bd) - Number(ad) || a.localeCompare(b))
      .map(([name, dir]) => ({
        name,
        dir,
        path: prefix + name,
        change: changed.get(prefix + name) || (dir && [...changed.keys()].some((p) => p.startsWith(prefix + name + '/')) ? 'M' : ''),
        secret: !dir && isSecret(name),
      }));
    return ok({ root: '/home/alex/code/shop-web-checkout', path: asked, entries });
  }

  function file(query) {
    const path = (param(query, 'path') || '').replace(/^\/+/, '');
    const name = path.split('/').pop();
    if (isSecret(name)) return fail(403, 'ese archivo guarda secretos');
    const text = state.files[path];
    if (text === undefined) return fail(404, 'esa ruta no está en el worktree');
    return ok({ path, name, lines: text.split('\n').length, stamp: 'st-' + hash(text), writable: true, text });
  }

  function save(body) {
    const path = String(body.path || '');
    if (isSecret(path.split('/').pop())) return fail(403, 'ese archivo guarda secretos');
    const text = state.files[path];
    if (text === undefined) return fail(400, 'eso no es un archivo');
    if (typeof body.text !== 'string') return fail(400, 'no hay texto que guardar');
    if (!body.stamp) return fail(400, 'falta el sello del archivo');
    const onDisk = 'st-' + hash(text);
    if (body.stamp !== onDisk) return { status: 409, body: { error: 'el archivo cambió en disco', stamp: onDisk } };
    state.files[path] = body.text;
    return ok({ saved: true, stamp: 'st-' + hash(body.text) });
  }

  function sessionRoute(method, id, action, query, body) {
    const session = state.sessions.find((s) => s.id === id);
    if (!session) return fail(404, 'no hay una sesión con ese id');
    const key = method + ' ' + action;
    switch (key) {
      case 'GET chat':
        return chatOf(session, query);
      case 'POST say':
        if (!body.text || !String(body.text).trim()) return fail(400, 'no hay nada que enviar');
        return say(session, String(body.text));
      case 'POST choose': {
        const option = session.question && session.question.options.find((o) => o.digit === body.digit && o.label === body.label);
        if (!option) return fail(409, 'la pregunta ya cambió');
        session.question = null;
        session.state = 'working';
        return ok({ sent: option.label });
      }
      case 'GET evidence':
        if (session.id === state.computer) return ok({ files: [], downloads: [data.document], artifacts: [] });
        return ok(session.id === 's1' ? data.evidence : { files: [], artifacts: [] });
      case 'GET download':
        if (session.id !== state.computer || param(query, 'path') !== data.document.path) return fail(404, 'ese archivo no es de esta sesión');
        return { status: 200, body: '%PDF-1.4 mock', file: true };
      case 'GET media':
        return { status: 200, body: null, picture: true };
      case 'POST wake':
        session.asleep = false;
        return ok({ waking: true });
      case 'POST unread':
        session.unread = !!body.unread;
        return ok({ unread: session.unread });
      case 'POST pause':
        session.state = body.paused ? 'paused' : 'done';
        return ok({ paused: !!body.paused });
      case 'POST rename':
        if (String(body.name || '').length > 200) return fail(400, 'ese nombre es muy largo');
        session.title = String(body.name || '').trim() || session.project;
        return ok({ name: String(body.name || '').trim() });
      case 'POST close':
        state.sessions = state.sessions.filter((s) => s.id !== id);
        return ok({ closed: true });
      case 'POST key': {
        if (!KEYS.includes(body.key)) return fail(400, 'esa tecla no está permitida');
        if (session.asleep) return fail(409, 'la sesión está dormida');
        if (session.account && (body.key === 'enter')) {
          session.account = false;
          session.screen = '';
        }
        return ok({ sent: body.key });
      }
      case 'GET agent':
        return ok({
          asleep: session.asleep,
          model: session.model || null,
          mode: session.question ? null : session.mode || 'default',
          modes: data.modes,
          accounts: ['personal', 'trabajo'],
          fork: session.hasChat,
        });
      case 'POST mode':
        if (session.question) return fail(409, 'primero respondé lo que pregunta');
        if (body.mode === 'bypassPermissions') return fail(409, 'este agente no ofrece ese modo');
        session.mode = body.mode;
        return ok({ mode: body.mode });
      case 'POST fork': {
        if (!session.hasChat) return fail(409, 'esta sesión todavía no tiene conversación para bifurcar');
        const made = addSession(session.title + ' (bifurcada)', session.project, session.branch, session.cwd, '');
        state.chats[made.id] = [...(state.chats[id] || [])];
        return ok({ session: made.id });
      }
      case 'POST account':
        if (!['personal', 'trabajo'].includes(body.account)) return fail(400, 'no conozco esa cuenta');
        return ok({ session: addSession(session.project, session.project, session.branch, session.cwd, '').id });
      case 'POST image':
      case 'POST upload': {
        if (typeof body.data !== 'string' || !body.data) return fail(400, 'no pude leer el archivo');
        const image = action === 'image';
        const path = '/home/alex/.local/state/hangar/phone-' + (image ? 'images/' : 'uploads/') + now() + (image ? '.jpeg' : '-' + (body.name || 'archivo'));
        const caption = String(body.text || '').trim();
        const text = caption ? caption + '\n\n' + (image ? 'Imagen adjunta: ' : 'Archivo adjunto: ') + path : (image ? 'Mirá esta imagen que te mando desde el teléfono: ' : 'Te mando un archivo desde el teléfono: ') + path;
        const reply = say(session, text);
        return ok({ ...reply.body, path });
      }
      case 'GET commands':
        return ok({ commands: data.commands });
      case 'GET find': {
        const needle = (param(query, 'q') || '').toLowerCase();
        return ok({ files: Object.keys(state.files).filter((p) => needle && p.toLowerCase().includes(needle) && !isSecret(p.split('/').pop())).map((path) => ({ path })) });
      }
      case 'GET grep': {
        const needle = param(query, 'q') || '';
        const hits = [];
        if (needle.trim()) {
          for (const [path, text] of Object.entries(state.files)) {
            if (isSecret(path.split('/').pop())) continue;
            text.split('\n').forEach((line, i) => {
              if (line.includes(needle)) hits.push({ path, line: i + 1, text: line.trimEnd() });
            });
          }
        }
        return ok({ hits, truncated: false });
      }
      case 'GET define': {
        const name = (param(query, 'name') || '').trim();
        const definitions = [];
        for (const [path, text] of Object.entries(state.files)) {
          text.split('\n').forEach((line, i) => {
            if (new RegExp('(function|const|class|interface|type)\\s+' + name.replace(/\W/g, '') + '\\b').test(line)) {
              definitions.push({ path, line: i + 1, kind: 'function', signature: line.trim(), doc: '' });
            }
          });
        }
        return ok({ name, definitions: name ? definitions : [] });
      }
      case 'GET live': {
        const shown = session.asleep ? { lines: [] } : session.shell ? data.shellScreen(session.typed) : data.agentScreen(session.typed || '');
        const reply = { ...shown, asleep: session.asleep, shell: !!session.shell, fg: '#d4d4d8', bg: '#141518' };
        const version = hash(JSON.stringify(reply));
        return ok(param(query, 'known') === version ? { same: true } : { ...reply, version });
      }
      case 'POST type':
        if (!body.text) return fail(400, 'no hay nada que escribir');
        session.typed = (session.typed || '') + body.text;
        return ok({ typed: true });
      case 'POST fit':
        session.fitted = [body.cols, body.rows];
        return ok({ fitted: !!session.shell });
      case 'GET screen': {
        const rows = Math.max(1, Math.min(400, Number(param(query, 'n')) || 120));
        return ok({ session: id, rows, asleep: session.asleep, ready: !session.asleep, text: session.asleep ? '' : session.screen || data.terminal });
      }
      case 'GET tree':
        return tree(query);
      case 'GET file':
        return file(query);
      case 'POST save':
        return save(body);
      case 'GET picture':
        return { status: 200, body: null, picture: true };
      case 'GET changes':
        return ok({ branch: session.branch, files: data.changes });
      case 'GET commits': {
        const sha = param(query, 'sha');
        if (sha) {
          const commit = data.commits.find((c) => c.sha === sha) || data.commits[0];
          return ok({ sha, subject: commit.subject, author: commit.author, when: commit.when, files: data.changes.slice(0, 1) });
        }
        return ok({ branch: session.branch, commits: data.commits });
      }
      case 'GET patch': {
        const path = param(query, 'path') || '';
        if (isSecret(path.split('/').pop())) return fail(403, 'ese archivo guarda secretos');
        return ok({ path, patch: path === 'src/checkout/handler.ts' ? data.patch : '', truncated: false });
      }
      default:
        return { status: 404, body: 'no existe', text: true };
    }
  }

  /** One request: `{ method, path, query, token, body }`, body already parsed. */
  function handle({ method, path, query = '', token = null, unlock = null, body = {} }) {
    state.log.push(method + ' ' + path);
    if (method === 'POST' && path === '/api/pair') return pair(body);
    if (!path.startsWith('/api/')) return { status: 404, body: 'no existe', text: true };
    const offered = token || param(query, 't');
    if (!authorized(offered)) return fail(401, 'token inválido');
    const rest = path.slice('/api/'.length);
    const route = method + ' ' + rest;
    const device = deviceFor(offered);
    const open = !!device && device.grant === (unlock || param(query, 'u') || 'none');
    if (rest === 'lock') return lock(method, device, open, body);
    if (device && device.lock && !open && route !== 'DELETE devices/' + device.id) return fail(423, 'Hangar está bloqueado en este teléfono');
    if (/^POST (terminals|sessions\/[^/]+\/(type|fit))$/.test(route) && !(device && device.lock)) return fail(403, 'para escribir en la terminal activá Face ID en Ajustes');
    switch (route) {
      case 'GET info':
        return ok({ version: '0.0.0-mock', api: 1, host: 'mock-machine', dictation: true });
      case 'POST dictate':
        return typeof body.data === 'string' && body.data ? ok({ text: 'subí el límite a diez segundos' }) : fail(400, 'no pude leer la grabación');
      case 'GET devices':
        return ok(state.devices.map((d) => ({ id: d.id, name: d.name, created: d.created, last_seen: d.last_seen, current: d.token === offered })));
      case 'GET push': {
        const held = state.push.find((p) => p.endpoint === param(query, 'endpoint'));
        return ok({ key: data.pushKey, on: !!held, all: !!(held && held.all) });
      }
      case 'POST push':
        if (body.do === 'test') return state.push.some((p) => p.endpoint === body.endpoint) ? ok({ asked: true }) : fail(409, 'este teléfono no tiene los avisos activados');
        state.push = state.push.filter((p) => p.endpoint !== body.endpoint);
        if (body.do === 'on') state.push.push(body);
        return ok({ on: body.do === 'on' });
      case 'GET agents': {
        const all = data.agents();
        const only = param(query, 'session');
        return ok({ ...all, agents: all.agents.filter((a) => !only || a.session === only) });
      }
      case 'GET sessions':
        return sessionsReply(query);
      case 'POST terminals': {
        const from = state.sessions.find((s) => s.id === body.session);
        const cwd = from ? from.cwd : '/home/alex';
        const made = addSession(cwd.split('/').pop(), from ? from.project : '', from ? from.branch : '', cwd, '');
        Object.assign(made, { shell: true, asleep: false, state: 'done', typed: '' });
        return ok({ session: made.id });
      }
      case 'POST computer': {
        const prompt = String(body.prompt || '').trim();
        if (!state.computer) {
          const made = addSession('Mi computadora', '', '', '/home/alex', '');
          state.computer = made.id;
          made.state = 'done';
          state.chats[made.id] = data.computerTurns(now(), prompt);
        } else if (prompt) say(state.sessions.find((s) => s.id === state.computer), prompt);
        return ok({ session: state.computer, asked: !!prompt });
      }
      case 'GET notices':
        return ok({ notices: state.notices, unread: state.notices.filter((n) => !n.read).length });
      case 'POST notices':
        if (body.do === 'read') state.notices.forEach((n) => (n.read = true));
        else if (body.do === 'clear') state.notices = [];
        else return fail(400, 'pedí `read` o `clear`');
        return ok({ asked: body.do });
      case 'GET worktrees':
        return ok({ worktrees: data.worktrees });
      case 'POST sessions': {
        const tree = data.worktrees.find((t) => t.path === body.worktree);
        if (!tree) return fail(404, 'ese worktree no está en la lista');
        addSession(tree.dir, tree.repo, tree.branch, tree.path, body.prompt);
        return ok({ opening: tree.path, asked: !!body.prompt });
      }
      case 'POST worktrees': {
        const branch = String(body.branch || '').trim();
        if (!branch) return fail(400, 'falta el nombre de la rama');
        if (branch.startsWith('-') || branch.includes('..') || /\s/.test(branch)) return fail(400, 'ese nombre de rama no sirve');
        const tree = data.worktrees.find((t) => t.repoPath === body.repo);
        if (!tree) return fail(404, 'ese repo no está en la lista');
        addSession(tree.repo + ': ' + branch, tree.repo, branch, tree.repoPath + '-' + branch.replace(/\W+/g, '-'), body.prompt);
        return ok({ creating: branch, repo: tree.repo, asked: !!body.prompt });
      }
      case 'GET chats':
        return ok({ chats: state.freeChats });
      case 'POST chats': {
        const name = String(body.name || '').trim();
        if (!/[a-z0-9]/i.test(name)) return fail(400, 'falta un nombre con letras');
        if (state.freeChats.some((c) => c.name === name.toLowerCase())) return fail(409, 'ya existe un chat con ese nombre');
        const chat = { name: name.toLowerCase(), title: name, path: '/home/alex/hangar-chats/' + name.toLowerCase(), taken: true };
        state.freeChats.push(chat);
        addSession(name, 'chat', '', chat.path, body.prompt);
        return ok({ creating: name, asked: !!body.prompt });
      }
      case 'POST chats/open': {
        const chat = state.freeChats.find((c) => c.path === body.path);
        if (!chat) return fail(404, 'ese chat no está en la lista');
        if (!chat.taken) addSession(chat.title, 'chat', '', chat.path);
        chat.taken = true;
        return ok({ opening: chat.path });
      }
      default:
        break;
    }
    if (method === 'DELETE' && rest.startsWith('devices/')) {
      const id = rest.slice('devices/'.length);
      const before = state.devices.length;
      state.devices = state.devices.filter((d) => d.id !== id);
      return before === state.devices.length ? fail(404, 'no hay un dispositivo con ese id') : ok({ revoked: id });
    }
    const match = /^sessions\/([^/]+)\/([^/]+)$/.exec(rest);
    if (match) return sessionRoute(method, decodeURIComponent(match[1]), match[2], query, body || {});
    return { status: 404, body: 'no existe', text: true };
  }

  function addSession(title, project, branch, cwd, prompt) {
    const session = {
      ...data.sessions()[2],
      id: 's' + (state.sessions.length + 10),
      title,
      project,
      branch,
      cwd,
      state: 'working',
      asleep: false,
      idleMs: 0,
      main: false,
      inHand: true,
    };
    state.sessions.push(session);
    if (prompt) say(session, prompt);
    return session;
  }

  /** A `fetch` for tests: the same requests the app sends, answered in memory. */
  function fetch(input, init = {}) {
    const url = String(input);
    const match = /^https?:\/\/[^/]+(\/[^?]*)(?:\?(.*))?$/.exec(url);
    const path = match ? match[1] : url;
    const query = match && match[2] ? match[2] : '';
    const headers = init.headers || {};
    const token = headers['X-Hangar-Token'] || null;
    const unlock = headers['X-Hangar-Unlock'] || null;
    let body = {};
    try {
      body = init.body ? JSON.parse(init.body) : {};
    } catch {
      body = {};
    }
    const reply = handle({ method: init.method || 'GET', path, query, token, unlock, body });
    const text = reply.text || reply.file ? String(reply.body) : JSON.stringify(reply.body);
    return Promise.resolve({
      ok: reply.status >= 200 && reply.status < 300,
      status: reply.status,
      json: async () => JSON.parse(text),
      text: async () => text,
      blob: async () => new Blob([text]),
    });
  }

  return { handle, fetch, state };
}

module.exports = { createMock };
