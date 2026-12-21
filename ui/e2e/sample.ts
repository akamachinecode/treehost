import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { git, write } from "./fixture";

// Made-up projects with branches in every state, for the README's pictures and
// for looking at the interface: a shop that sells mugs (a web app and its API),
// a small blog, and a library with no app.

const CSS = `*{box-sizing:border-box}body{margin:0;background:#fdf6ec;color:#3b2a20;font:16px/1.5 Georgia,serif}
header{display:flex;gap:28px;align-items:center;padding:22px 48px;font-family:system-ui;background:#fff}
header b{font:700 24px Georgia,serif;margin-right:auto}
main{padding:44px 48px;max-width:1180px;margin:auto}
h1{font-size:52px;line-height:1.08;margin:0 0 14px;max-width:14ch}
.hero{display:grid;grid-template-columns:1fr 1fr;gap:40px;align-items:center;background:#f3c98b;border-radius:28px;padding:44px}
.btn{display:inline-block;background:#3b2a20;color:#fff;padding:13px 24px;border-radius:30px;font:600 16px system-ui;border:0}
.grid{display:grid;grid-template-columns:repeat(4,1fr);gap:22px;margin-top:32px;font-family:system-ui}
.item{background:#fff;border-radius:18px;padding:18px}.item svg{width:100%;height:130px}.item p{margin:8px 0 0}
table{width:100%;border-collapse:collapse;font-family:system-ui;background:#fff;border-radius:18px;overflow:hidden}td{padding:18px 22px;border-bottom:1px solid #f1e6d8}
.pay{display:grid;grid-template-columns:1fr 360px;gap:32px;font-family:system-ui}.box{background:#fff;border-radius:18px;padding:26px}
.steps{display:flex;gap:10px;margin:0 0 22px;font-family:system-ui}.steps span{padding:7px 16px;border-radius:20px;background:#f3e2c9}.steps .now{background:#3b2a20;color:#fff}
.gift{margin-top:32px;display:flex;align-items:center;gap:28px;background:#7c2f4b;color:#fff;border-radius:28px;padding:30px 44px;font-size:22px}
.gift .btn{background:#fff;color:#7c2f4b;margin-left:auto}
@media(max-width:700px){header{padding:16px 20px;gap:14px}header a{display:none}main{padding:22px 20px}h1{font-size:36px}.hero,.pay{grid-template-columns:1fr;padding:26px}.grid{grid-template-columns:1fr 1fr}.pay{padding:0}.gift{flex-direction:column;align-items:start;padding:26px;margin-top:22px}.gift .btn{margin:0}}`;

const mug = (c: string) => `<svg viewBox="0 0 120 120"><path d="M28 34h52v46a18 18 0 0 1-18 18H46a18 18 0 0 1-18-18z" fill="${c}"/><path d="M80 46h8a14 14 0 0 1 0 28h-8" fill="none" stroke="${c}" stroke-width="8"/></svg>`;

const PAGES = {
  "index.html": `<section class="hero"><div><h1>Mugs for slow mornings</h1><p>Thrown by hand, glazed in small batches.</p><p><a class="btn" href="/cart">See the new glazes</a></p></div>${mug("#a8472a")}</section>\n<section class="grid"><!--items--></section>`,
  "cart.html": `<h1>Your cart</h1>\n<table><tr><td>Speckled mug</td><td>1</td><td>€24.00</td></tr><tr><td>Tall blue mug</td><td>2</td><td>€52.00</td></tr><tr><td><b>Total</b></td><td></td><td><b>€76.00</b></td></tr></table>\n<p><a class="btn">Check out</a></p>`,
};

const WEB = `import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { price } from "./price.js";

const read = (f) => readFileSync(new URL(f, import.meta.url), "utf8");
const mug = (c) => \`${mug("${c}")}\`;

createServer(async (q, s) => {
  const path = new URL(q.url, "http://x").pathname;
  if (path === "/style.css") return s.setHeader("content-type", "text/css"), s.end(read("style.css"));
  const file = { "/": "pages/index.html", "/cart": "pages/cart.html" }[path];
  if (!file) return (s.statusCode = 404), s.end("Not found");
  const items = await fetch(process.env.API_URL + "/mugs").then((r) => r.json()).catch(() => []);
  s.setHeader("content-type", "text/html; charset=utf-8");
  s.end(\`<!doctype html><meta name=viewport content="width=device-width"><title>Acme Mugs</title><link rel=stylesheet href=/style.css>
<header><b>Acme Mugs</b><a>Shop</a><a>Glazes</a><a>Visit us</a><a>Cart</a></header>
<main>\${read(file).replace("<!--items-->", items.map((m) => \`<div class=item>\${mug(m.colour)}<p>\${m.name}<br><b>\${price(m.cents)}</b></p></div>\`).join(""))}</main>\`);
}).listen(process.env.PORT, "127.0.0.1", () => console.log("  Acme Mugs ready on http://127.0.0.1:" + process.env.PORT));
`;

const API = `import { createServer } from "node:http";

const MUGS = [
  { name: "Speckled mug", cents: 2400, colour: "#c9b79c" },
  { name: "Tall blue mug", cents: 2600, colour: "#3f6f8f" },
  { name: "Ember mug", cents: 2800, colour: "#c4552d" },
  { name: "Moss mug", cents: 2400, colour: "#6d7f4a" },
];

setTimeout(() => createServer((q, s) => { s.setHeader("content-type", "application/json"); s.end(JSON.stringify(q.url === "/mugs" ? MUGS : { ok: true })); })
  .listen(process.env.PORT, "127.0.0.1", () => console.log("api listening on " + process.env.PORT)), 900);
`;

const HOUR = 3600;

/** A commit made some time ago, by a person or by an agent. */
function commit(cwd: string, message: string, ago: number, agent?: string) {
  const at = `${Math.floor(Date.now() / 1000) - ago} +0000`;
  git(cwd, "add", ".");
  execFileSync("git", ["-c", "user.email=sam@example.com", "-c", "user.name=Sam", "commit", "-q", "-m", message, ...(agent ? ["-m", `Co-Authored-By: ${agent} <agent@example.com>`] : [])], {
    cwd,
    stdio: "ignore",
    env: { ...process.env, GIT_AUTHOR_DATE: at, GIT_COMMITTER_DATE: at },
  });
}

const edit = (path: string, from: string, to: string) => write(path, readFileSync(path, "utf8").replace(from, to));

export interface Sample {
  shop: string;
  /** Work an agent does while Treehost watches. */
  later: () => void;
}

export function makeSample(root: string): Sample {
  const shop = join(root, "projects", "acme-shop");
  const pkg = (name: string, scripts: object) => JSON.stringify({ name, type: "module", private: true, scripts }, null, 2);
  write(join(shop, "package.json"), JSON.stringify({ name: "acme-shop", private: true, workspaces: ["apps/*"], scripts: { test: "node scripts/check.mjs", lint: "node scripts/check.mjs lint" } }, null, 2));
  write(join(shop, "scripts/check.mjs"), `if (process.argv[2]) console.log("No problems in 14 files"); else setTimeout(() => console.log("\\n Test Files  6 passed (6)\\n      Tests  48 passed (48)\\n"), 700);\n`);
  write(join(shop, "apps/web/package.json"), pkg("web", { dev: "node server.js", build: "node -e 1" }));
  write(join(shop, "apps/web/server.js"), WEB);
  write(join(shop, "apps/web/price.js"), "export const price = (cents) => `€${(cents / 100).toFixed(2)}`;\n");
  write(join(shop, "apps/web/style.css"), CSS);
  write(join(shop, "apps/web/public/favicon.svg"), `<svg xmlns="http://www.w3.org/2000/svg" viewBox="8 14 104 104"><rect x="8" y="14" width="104" height="104" rx="22" fill="#f3c98b"/>${mug("#a8472a").replace(/<\/?svg[^>]*>/g, "")}</svg>`);
  for (const [f, html] of Object.entries(PAGES)) write(join(shop, "apps/web/pages", f), html);
  write(join(shop, "apps/api/package.json"), pkg("api", { dev: "node server.js" }));
  write(join(shop, "apps/api/server.js"), API);
  git(shop, "init", "-q");
  commit(shop, "The shop: home, cart and API", 40 * 24 * HOUR);

  const branch = (name: string, folder = name.split("/").pop()!) => {
    const at = join(root, "worktrees", folder);
    git(shop, "worktree", "add", "-q", "-b", name, at);
    return at;
  };

  const rounding = branch("fix/price-rounding");
  edit(join(rounding, "apps/web/price.js"), "(cents / 100)", "(Math.round(cents) / 100)");
  commit(rounding, "Round prices before showing them", 6 * 24 * HOUR, "Codex");
  git(shop, "merge", "-q", "--ff-only", "fix/price-rounding");

  const checkout = branch("claude/checkout-in-steps");
  const gifts = branch("feat/gift-cards");
  const search = branch("codex/search-by-glaze");
  const dark = branch("evening-theme");

  edit(join(shop, "apps/web/pages/index.html"), "small batches.", "small batches, near the sea.");
  commit(shop, "Say where the mugs are made", 30 * HOUR);

  edit(join(dark, "apps/web/style.css"), "background:#fdf6ec;color:#3b2a20", "background:#2a2030;color:#f6e9dc");
  edit(join(dark, "apps/web/style.css"), "background:#fff}", "background:#3a2c42}");
  edit(join(dark, "apps/web/style.css"), ".item{background:#fff", ".item{background:#3a2c42");
  edit(join(dark, "apps/web/style.css"), "background:#f3c98b;border-radius:28px", "background:#5b3a5e;border-radius:28px");
  commit(dark, "An evening theme", 4 * 24 * HOUR);

  write(join(search, "apps/web/search.js"), "import { byGlaze } from \"glaze-index\";\nexport const search = (q) => byGlaze(q);\n");
  edit(join(search, "apps/web/server.js"), 'import { price } from "./price.js";', 'import { price } from "./price.js";\nimport { search } from "./search.js";');
  commit(search, "Search mugs by their glaze", 5 * HOUR, "Codex");

  edit(join(gifts, "apps/web/pages/index.html"), "</section>\n", `</section>\n<section class="gift"><div><b>Not sure which one?</b><br>A gift card lets them choose.</div><a class="btn">Give a gift card</a></section>\n`);
  commit(gifts, "Gift cards on the home page", 26 * HOUR, "Claude");

  // Another project, and a library without an app.
  const notes = join(root, "projects", "field-notes");
  write(join(notes, "package.json"), pkg("field-notes", { dev: "node server.js", test: "node -e 1" }));
  write(
    join(notes, "server.js"),
    `import { createServer } from "node:http";
const post = (t, d) => "<article><h2>" + t + "</h2><p>" + d + "</p></article>";
createServer((q, s) => { s.setHeader("content-type", "text/html; charset=utf-8"); s.end("<!doctype html><meta name=viewport content='width=device-width'><title>Field notes</title><style>body{margin:0;background:#eef3f8;color:#14283c;font:20px/1.6 Georgia,serif}main{max-width:720px;margin:auto;padding:70px 24px}h1{font-size:64px;margin:0 0 30px}h2{margin:30px 0 0;color:#1f5fa8}p{margin:4px 0}</style><main><h1>Field notes</h1>" + post("Swifts over the harbour", "Eleven of them, very low, before the rain.") + post("The long way to the lighthouse", "Four hours, two rivers, one lost glove.") + post("What the tide leaves", "A list, in the order I found it.") + "</main>"); })
  .listen(process.env.PORT, "127.0.0.1", () => console.log("field notes on " + process.env.PORT));
`,
  );
  git(notes, "init", "-q");
  commit(notes, "First notes", 60 * 24 * HOUR);
  const rss = join(root, "worktrees", "notes-rss");
  git(notes, "worktree", "add", "-q", "-b", "feat/rss-feed", rss);
  write(join(rss, "feed.js"), "export const feed = () => '<rss/>';\n");
  commit(rss, "Add an RSS feed", 3 * 24 * HOUR, "Cursor");

  const kit = join(root, "projects", "glaze-kit");
  write(join(kit, "README.md"), "# Glaze kit\n\nColours and names of every glaze.\n");
  git(kit, "init", "-q");
  commit(kit, "Colours and names", 90 * 24 * HOUR);

  return {
    shop,
    later: () => {
      edit(join(checkout, "apps/web/pages/cart.html"), PAGES["cart.html"], `<div class="steps"><span>1 Cart</span><span class="now">2 Delivery</span><span>3 Pay</span></div>\n<h1>Where should it go?</h1>\n<div class="pay"><div class="box"><p><b>Name</b><br>Sam Rivers</p><p><b>Address</b><br>12 Harbour Street</p><p><b>When</b><br>Thursday, before noon</p><p><a class="btn">Continue to pay</a></p></div><div class="box"><b>Your mugs</b><p>Speckled mug, €24.00</p><p>2 Tall blue mugs, €52.00</p><p><b>Total €76.00</b></p></div></div>`);
      commit(checkout, "Check out in three steps", 9 * 60, "Claude");
      edit(join(checkout, "apps/web/pages/index.html"), "See the new glazes", "Shop all mugs");
      commit(checkout, "Shorter button on the home page", 4 * 60, "Claude");
      write(join(checkout, "apps/web/pages/done.html"), "<h1>On its way</h1>\n");
    },
  };
}
