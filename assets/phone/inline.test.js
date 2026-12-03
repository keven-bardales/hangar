// Checks the page's markdown linkifier against text an agent might write. Not served: the phone
// server only answers for the files it names. Run by `phone::tests` when `node` is on PATH, or
// by hand: `node assets/phone/inline.test.js`.

const fs = require("fs");
const path = require("path");

const page = fs.readFileSync(path.join(__dirname, "index.html"), "utf8");

// The page's own functions, taken from its script so the check runs the shipped code.
function source(name) {
  const start = page.indexOf("function " + name + "(");
  if (start < 0) throw new Error("the page has no function " + name);
  const end = page.indexOf("\n      }\n", start);
  return page.slice(start, end + "\n      }".length);
}
const inline = new Function(
  ["escape", "safeUrl", "namesAFile", "inline"].map(source).join("\n") + "\nreturn inline;"
)();

// Every tag the linkifier writes is one of these two shapes, so no text can add an attribute.
const LINK = /^<a href="[^"<>]*" target="_blank" rel="noreferrer">$/;
const FILE = /^<a class="file" data-file="[^"<>]*">$/;

const failures = [];
function check(text, expected) {
  const out = inline(text);
  for (const tag of out.match(/<a\b[^>]*>/g) || []) {
    if (!LINK.test(tag) && !FILE.test(tag)) failures.push(`${text}\n  wrote the tag ${tag}`);
  }
  if ((out.match(/<a\b/g) || []).length !== (out.match(/<\/a>/g) || []).length) {
    failures.push(`${text}\n  left an anchor open: ${out}`);
  }
  if (expected !== undefined && out !== expected) {
    failures.push(`${text}\n  gave     ${out}\n  expected ${expected}`);
  }
}

const a = (href, text) => `<a href="${href}" target="_blank" rel="noreferrer">${text}</a>`;

check("[x](https://a(https://b/onmouseover=location=name//)");
check('[x](https://a.com/"onmouseover="alert(1))');
check("see https://a(https://b/style=x//) now");
check('https://a.com/"style="x');
check("[x](https://a.com)", a("https://a.com", "x"));
check("see https://a.com/?a=1&b=2 now", "see " + a("https://a.com/?a=1&amp;b=2", "https://a.com/?a=1&amp;b=2") + " now");
check("(https://a.com/x)", "(" + a("https://a.com/x", "https://a.com/x") + ")");
check("[docs](https://a.com/d) and https://b.com", a("https://a.com/d", "docs") + " and " + a("https://b.com", "https://b.com"));
check("**bold** and `src/app.rs`");
check("[x](https://a`evil.js`b)");
check("see https://a`src/app.rs`b now");
check("[x](https://a.com/`x\" onmouseover=\"y`)");

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("inline: ok");
