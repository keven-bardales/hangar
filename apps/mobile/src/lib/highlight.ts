// Colour by walking the text instead of guessing with regexes: a string that holds a slash and
// a comment that holds a quote both survive, and a block comment or a template literal keeps
// its colour across lines. The same tokenizer as the desktop's phone page.

/** c comment, s string, n number, k keyword, y type, f function call, '' plain. */
export type TokenKind = '' | 'c' | 's' | 'n' | 'k' | 'y' | 'f';

export interface Token {
  k: TokenKind;
  t: string;
}

interface Rules {
  line: string[];
  block: boolean;
  template: boolean;
  words: string;
  types: string;
}

const TS: Rules = {
  line: ['//'],
  block: true,
  template: true,
  words:
    'abstract as async await break case catch class const constructor continue declare default delete do else enum export extends false finally for from function get if implements import in instanceof interface is keyof let new null of private protected public readonly return satisfies set static super switch this throw true try type typeof undefined var void while yield',
  types:
    'string number boolean any unknown never object symbol bigint void Array Promise Record Partial Readonly Pick Omit Map Set Date RegExp Error',
};
const RS: Rules = {
  line: ['//'],
  block: true,
  template: false,
  words:
    'as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while',
  types:
    'String str Vec Option Some None Result Ok Err Box Rc Arc RefCell HashMap PathBuf Path bool u8 u16 u32 u64 usize i8 i16 i32 i64 isize f32 f64',
};
const PY: Rules = {
  line: ['#'],
  block: false,
  template: false,
  words:
    'and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return True try while with yield',
  types: 'int str float bool list dict set tuple bytes object Exception',
};
const SH: Rules = {
  line: ['#'],
  block: false,
  template: false,
  words:
    'if then else elif fi for while do done case esac function return export local source echo cd set unset',
  types: '',
};
const CSS: Rules = { line: [], block: true, template: false, words: '', types: '' };
const JSON_RULES: Rules = { line: [], block: false, template: false, words: 'true false null', types: '' };
const PLAIN: Rules = { line: [], block: false, template: false, words: '', types: '' };

const LANGS: Record<string, Rules> = {
  ts: TS, tsx: TS, js: TS, jsx: TS, mjs: TS, cjs: TS, java: TS, go: TS, c: TS, h: TS, cpp: TS,
  cs: TS, php: TS, typescript: TS, javascript: TS,
  rs: RS, rust: RS,
  py: PY, python: PY,
  sh: SH, bash: SH, zsh: SH, yml: SH, yaml: SH, toml: SH,
  css: CSS, scss: CSS,
  json: JSON_RULES,
};

const SETS = new Map<Rules, { words: Set<string>; types: Set<string> }>();

function setsFor(rules: Rules) {
  let found = SETS.get(rules);
  if (!found) {
    found = {
      words: new Set(rules.words.split(' ').filter(Boolean)),
      types: new Set(rules.types.split(' ').filter(Boolean)),
    };
    SETS.set(rules, found);
  }
  return found;
}

/** The extension or fence language of a path, lower case. */
export function languageOf(path: string): string {
  const name = path.split('/').pop() || '';
  const dot = name.lastIndexOf('.');
  return dot >= 0 ? name.slice(dot + 1).toLowerCase() : '';
}

/** One token list per line. */
export function highlight(text: string, language: string): Token[][] {
  const rules = LANGS[(language || '').toLowerCase()] || PLAIN;
  const sets = setsFor(rules);
  let inBlock = false;
  let inTemplate = false;
  return String(text)
    .split('\n')
    .map((line) => {
      const out: Token[] = [];
      const push = (k: TokenKind, t: string) => {
        if (!t) return;
        const prev = out[out.length - 1];
        if (prev && prev.k === k) prev.t += t;
        else out.push({ k, t });
      };
      let i = 0;
      while (i < line.length) {
        if (inBlock) {
          const end = line.indexOf('*/', i);
          if (end === -1) {
            push('c', line.slice(i));
            i = line.length;
          } else {
            push('c', line.slice(i, end + 2));
            i = end + 2;
            inBlock = false;
          }
          continue;
        }
        if (inTemplate) {
          const end = line.indexOf('`', i);
          if (end === -1) {
            push('s', line.slice(i));
            i = line.length;
          } else {
            push('s', line.slice(i, end + 1));
            i = end + 1;
            inTemplate = false;
          }
          continue;
        }
        const rest = line.slice(i);
        if (rules.line.some((mark) => rest.startsWith(mark))) {
          push('c', rest);
          break;
        }
        if (rules.block && rest.startsWith('/*')) {
          inBlock = true;
          push('c', '/*');
          i += 2;
          continue;
        }
        if (rules.template && rest[0] === '`') {
          inTemplate = true;
          push('s', '`');
          i += 1;
          continue;
        }
        const first = rest[0];
        if (first === '"' || first === "'") {
          let j = 1;
          while (j < rest.length && rest[j] !== first) j += rest[j] === '\\' ? 2 : 1;
          const end = Math.min(j + 1, rest.length);
          push('s', rest.slice(0, end));
          i += end;
          continue;
        }
        if (/[0-9]/.test(first) && !/[\w.]/.test(line[i - 1] || '')) {
          const number = (rest.match(/^[0-9][\w.]*/) as RegExpMatchArray)[0];
          push('n', number);
          i += number.length;
          continue;
        }
        if (/[A-Za-z_$@#]/.test(first)) {
          const word = (rest.match(/^[A-Za-z_$@#][\w$]*/) as RegExpMatchArray)[0];
          const after = rest.slice(word.length);
          const kind: TokenKind = sets.words.has(word)
            ? 'k'
            : sets.types.has(word) || /^[A-Z][a-zA-Z0-9]*$/.test(word)
              ? 'y'
              : after.startsWith('(')
                ? 'f'
                : '';
          // Followable names stay their own token, so a tap on one finds exactly that word.
          if (kind === 'y' || kind === 'f') out.push({ k: kind, t: word });
          else push(kind, word);
          i += word.length;
          continue;
        }
        push('', first);
        i += 1;
      }
      return out;
    });
}
