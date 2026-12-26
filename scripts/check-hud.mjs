#!/usr/bin/env node
// Plays a room at phone and tablet sizes in a headless Chrome and fails if a
// button or gauge is cut off, covers another, or misses a tap, or if a player
// whose world is still loading, or cannot load, is not told so.
//
//   node scripts/check-hud.mjs [folder for screenshots]
//
// Run it through `just hud`, which builds the page and the server first.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const SHOTS = process.argv[2];
const CHROME =
  process.env.CHROME ??
  ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/google-chrome", "/usr/bin/chromium"].find((p) => fs.existsSync(p));
if (!CHROME) throw new Error("no Chrome found; set CHROME to its path");

const NONE = { top: 0, right: 0, bottom: 0, left: 0 };
const UPRIGHT = { top: 59, right: 0, bottom: 34, left: 0 };
const SIDEWAYS = { top: 0, right: 59, bottom: 21, left: 59 };
const SIZES = [
  [320, 568, NONE],
  [390, 844, NONE],
  [430, 932, UPRIGHT],
  [568, 320, NONE],
  [667, 331, NONE],
  [844, 390, NONE],
  [932, 430, SIDEWAYS],
  [768, 1024, NONE],
  [1024, 768, NONE],
];

const temp = fs.mkdtempSync(path.join(os.tmpdir(), "check-hud-"));
const children = [];
let failures = 0;

function check(ok, what) {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failures += 1;
}

/** Starts a program and resolves with the first match of `ready` in its output. */
function start(command, args, env, ready) {
  const child = spawn(command, args, { cwd: ROOT, env: { ...process.env, ...env } });
  children.push(child);
  return new Promise((resolve, reject) => {
    let out = "";
    const read = (chunk) => {
      out += chunk;
      const found = out.match(ready);
      if (found) resolve(found);
    };
    child.stdout.on("data", read);
    child.stderr.on("data", read);
    child.on("error", reject);
    child.on("exit", () => reject(new Error(`${command} stopped early:\n${out}`)));
  });
}

async function until(what, test) {
  for (const end = Date.now() + 30_000; Date.now() < end; await sleep(100)) if (await test()) return;
  throw new Error(`timed out: ${what}`);
}

/** One Chrome over the DevTools protocol. */
async function connect(url) {
  const socket = new WebSocket(url);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = reject;
  });
  const waiting = new Map();
  let last = 0;
  socket.onmessage = ({ data }) => {
    const { id, result, error } = JSON.parse(data);
    const call = waiting.get(id);
    waiting.delete(id);
    if (error) call?.reject(new Error(error.message));
    else call?.resolve(result);
  };
  return (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      waiting.set(++last, { resolve, reject });
      socket.send(JSON.stringify({ id: last, method, params, sessionId }));
    });
}

// Why a player may have no world to see, and what the page then says.
const UNSEEN = {
  slow: { says: /^Loading the world… [1-9]\d?%$/, prepare: (cdp) => cdp("Fetch.enable", { patterns: ["elves", "figures", "props", "weapons"].map((f) => ({ urlPattern: `*/assets/${f}.bin*` })) }) },
  offline: { says: /^The world did not load\. Check your connection, then try again\.Try again$/, prepare: (cdp) => cdp("Network.setBlockedURLs", { urls: ["*/assets/*"] }) },
  undrawn: {
    says: /^This browser cannot draw the world\. Update it, or open this link in another browser\.Try again$/,
    prepare: (cdp) => cdp("Page.addScriptToEvaluateOnNewDocument", { source: `Object.defineProperty(navigator, "gpu", { value: undefined }); HTMLCanvasElement.prototype.getContext = () => null;` }),
  },
};

/** Opens the room as `name`, in a profile of its own. */
async function player(send, url, name, { draws, prepare }) {
  const { browserContextId } = await send("Target.createBrowserContext");
  const { targetId } = await send("Target.createTarget", { url: "about:blank", browserContextId, newWindow: true });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const cdp = (method, params) => send(method, params, sessionId);
  const run = async (expression) => {
    const { result, exceptionDetails } = await cdp("Runtime.evaluate", { expression, returnByValue: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  await cdp("Page.enable");
  await cdp("Emulation.setFocusEmulationEnabled", { enabled: true });
  await cdp("Network.enable");
  if (prepare) await prepare(cdp);
  else if (!draws) await cdp("Network.setBlockedURLs", { urls: ["*/assets/*"] });
  if (draws) {
    await cdp("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await cdp("Emulation.setEmitTouchEventsForMouse", { enabled: false });
  }
  await cdp("Page.addScriptToEvaluateOnNewDocument", {
    source: `localStorage.setItem("lightandexplore.name", ${JSON.stringify(name)}); localStorage.setItem("lightandexplore.music", "off");`,
  });
  await cdp("Page.navigate", { url });
  const state = () => run("window.__lightandexplore?.state()");
  await until(`${name} enters`, async () => (await state())?.me);
  return { cdp, run, state };
}

/** Runs in the page: what is cut off, covered, or out of a finger's reach. */
function faults(insets) {
  const parts = {
    hero: ".medallion",
    place: ".cartouche",
    objective: ".objective",
    boss: ".boss",
    map: ".minimap",
    players: ".players-toggle",
    list: ".players-list",
    party: ".party-mini",
    request: ".request",
    notice: ".toasts li",
    loading: ".loading",
    fallen: ".downed > *",
    gauge: ".orb",
    slot: ".slot",
    menu: ".menu button",
    fire: ".fire",
    prompt: ".prompt",
  };
  const pane = { title: ".pane h2", tab: ".tabs button", close: ".close", frame: ".pane > svg" };
  const items = Object.entries(document.querySelector(".pane") ? pane : parts).flatMap(([name, query]) =>
    [...document.querySelectorAll(query)].map((el, i) => ({ name: `${name} ${i + 1}`, el, box: el.getBoundingClientRect() })).filter(({ box }) => box.width && box.height),
  );
  const found = [];
  for (const { name, box } of items) {
    if (name.startsWith("frame")) continue;
    if (box.left < insets.left || box.top < insets.top || box.right > innerWidth - insets.right || box.bottom > innerHeight - insets.bottom) found.push(`${name} is cut off`);
  }
  items.forEach((a, i) => {
    for (const b of items.slice(i + 1)) {
      if (a.name.startsWith("frame") && b.name.startsWith("frame")) continue;
      const wide = Math.min(a.box.right, b.box.right) - Math.max(a.box.left, b.box.left);
      const high = Math.min(a.box.bottom, b.box.bottom) - Math.max(a.box.top, b.box.top);
      if (wide > 1 && high > 1) found.push(`${a.name} overlaps ${b.name}`);
    }
  });
  for (const { name, el, box } of items) {
    if (el.tagName !== "BUTTON") continue;
    const least = /^(slot|menu|fire|tab|close)/.test(name) ? 44 : 28;
    if (Math.min(box.width, box.height) < least) found.push(`${name} is smaller than ${least} px`);
  }
  // A plate's or a notice's own parts may lie over it, but not outside it.
  for (const box of document.querySelectorAll(".medallion, .loading")) {
    const all = box.getBoundingClientRect();
    // A long plate scrolls while a request takes the room beside it.
    if (!all.width || box.scrollHeight > box.clientHeight) continue;
    for (const el of box.querySelectorAll("button, .purse > *, p")) {
      const at = el.getBoundingClientRect();
      if (!at.width) continue;
      const name = `"${el.textContent || "the gold"}"`;
      if (at.left < all.left || at.top < all.top || at.right > all.right || at.bottom > all.bottom) found.push(`${name} is cut off`);
      if (el.tagName === "BUTTON" && innerWidth <= 1120 && at.height < 28) found.push(`${name} is smaller than 28 px`);
    }
  }
  const list = document.querySelector(".players-list");
  if (list && list.clientHeight < 60) found.push("the player list is too short to use");
  return found;
}

/** What a check does with a page: size it, look it over, and picture it. */
function eyes(phone) {
  let insets = NONE;

  const shoot = async (name) => {
    if (!SHOTS) return;
    const { data } = await phone.cdp("Page.captureScreenshot");
    fs.writeFileSync(path.join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
  };
  const resize = async (size) => {
    const [width, height] = size;
    insets = size[2];
    await phone.cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
    await phone.cdp("Emulation.setSafeAreaInsetsOverride", { insets });
    await until(`the page is ${width}x${height}`, () => phone.run(`innerWidth === ${width} && innerHeight === ${height}`));
  };
  const look = async (label) => {
    // A pane or a notice may still be sliding in.
    let found;
    for (let tries = 0; tries < 8; tries++) {
      found = await phone.run(`(${faults})(${JSON.stringify(insets)})`);
      if (!found.length) break;
      await sleep(150);
    }
    check(found.length === 0, `${label}${found.length ? `: ${found.join("; ")}` : ""}`);
  };
  return { shoot, resize, look };
}

const sized = ([width, height, insets]) => `${width}x${height}${insets === NONE ? "" : " with a notch"}`;

/** A player with no world to see is told why, at every size. */
async function unseen(send, port, why) {
  const { says, prepare } = UNSEEN[why];
  const phone = await player(send, `http://localhost:${port}/#hud-${why}`, "Ann", { prepare });
  const { shoot, resize, look } = eyes(phone);
  const told = () => phone.run(`(() => { const e = document.querySelector(".loading"); return e?.checkVisibility() ? e.textContent : ""; })()`);
  for (const size of [...SIZES, [1440, 900, NONE]]) {
    await resize(size);
    await until(`${why} is told`, async () => says.test(await told())).catch(() => {});
    const text = await told();
    check(says.test(text), `${sized(size)}, ${why}, the page says "${text}"`);
    await look(`${sized(size)}, ${why}`);
    await shoot(`${why}-${size[0]}x${size[1]}`);
  }
  if (why !== "slow") return;
  await phone.cdp("Fetch.disable");
  await until("the world is drawn", async () => (await phone.state()).gpu === "ready");
  check((await told()) === "", "the notice goes once the world is drawn");
}

/** A room of its own for one way of holding the phone, checked at `sizes`. */
async function hold(send, port, way, sizes) {
  const url = `http://localhost:${port}/#hud-${way}`;
  const phone = await player(send, url, "Ann", { draws: true });
  const ann = (await phone.state()).you;
  const { shoot, resize, look } = eyes(phone);
  const tap = async (query, i = 0) => {
    const at = await phone.run(`(() => { const b = document.querySelectorAll(${JSON.stringify(query)})[${i}]?.getBoundingClientRect(); return b && { x: b.x + b.width / 2, y: b.y + b.height / 2 }; })()`);
    if (!at) return;
    await phone.cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
    await phone.cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await sleep(80);
  };

  // A long play fills the plate, so stand-ins do, in place of what is there.
  const fill = () =>
    phone.run(`(() => {
      const purse = document.querySelector(".purse");
      for (const e of purse.querySelectorAll(":scope > :not(svg)")) e.hidden = true;
      purse.insertAdjacentHTML("beforeend", '<button class="points stand-in">2 points to spend</button><button class="points stand-in">Undo drink Health Potion (U)</button><span class="poisoned stand-in">Poisoned 5s</span><span class="gliding stand-in">Herd the deer to town 12 · 3 of 3</span><button class="points stand-in">Abandon</button>');
    })()`);
  const empty = () => phone.run(`document.querySelectorAll(".purse > .stand-in").forEach((e) => e.remove()); document.querySelectorAll(".purse > [hidden]").forEach((e) => { e.hidden = false; })`);

  await resize(sizes[0]);
  await until("the world is drawn", async () => (await phone.state()).gpu === "ready");
  for (const [n, potion] of ["health", "blood"].entries()) {
    const before = (await phone.state()).me.potions;
    await tap(".potion", n);
    await sleep(500);
    const after = (await phone.state()).me.potions;
    check(after[n] === before[n] - 1, `${way}, a tap drinks a ${potion} potion: ${before[n]} to ${after[n]}`);
  }

  // Four friends join the party and a fifth waits at the door, so every part
  // of the HUD shows at once.
  const ask = JSON.stringify({ Ask: { to: ann, way: "Teleport" } });
  const waiting = `!!document.querySelector('[data-testid="accept"]')`;
  for (const name of ["Benjamin Longfellow", "Cy", "Dee", "Eve", "Flo"]) {
    if (name === "Flo") {
      for (const size of sizes) {
        await resize(size);
        await fill();
        await look(`${sized(size)}, a full name plate`);
        const hidden = await phone.run(`(({ scrollHeight, clientHeight }) => scrollHeight - clientHeight)(document.querySelector(".medallion"))`);
        check(hidden <= 0, `${sized(size)}, a full name plate shows all it holds${hidden > 0 ? `, but for ${hidden} px` : ""}`);
        await shoot(`plate-${size[0]}x${size[1]}`);
        await empty();
      }
    }
    const friend = await player(send, url, name, { draws: false });
    await until(`${name} asks`, async () => {
      await friend.run(`window.__lightandexplore.act(${JSON.stringify(ask)})`);
      return phone.run(waiting);
    });
    if (name === "Flo") break;
    await until(`a tap lets ${name} in`, async () => {
      await tap('[data-testid="accept"]');
      return !(await phone.run(waiting));
    });
  }

  await phone.run(`window.taps = []; addEventListener("click", (e) => { const b = e.target.closest("button"); taps.push(b ? [...document.querySelectorAll(".slot")].indexOf(b) : -1); }, true)`);
  for (const size of sizes) {
    const [width, height] = size;
    const label = sized(size);
    const at = `${width}x${height}`;
    await resize(size);

    await phone.run("taps.length = 0");
    for (let i = 0; i < 7; i++) await tap(".slot", i);
    const hit = await phone.run("taps.join()");
    check(hit === "0,1,2,3,4,5,6", `${label}, taps reach every skill and potion`);
    await look(`${label}, in the world`);
    await shoot(`world-${at}`);

    await tap(".players-toggle");
    // The list is redrawn when a player's line changes, which can drop a tap.
    const picked = () => phone.run(`!!document.querySelector(".player-menu")`);
    for (let tries = 0; tries < 3 && !(await picked()); tries++) await tap(".player-name", 1);
    check(await picked(), `${label}, a tap picks a player`);
    await look(`${label}, player list open`);
    await shoot(`players-${at}`);
    await tap(".players-toggle");

    await fill();
    await look(`${label}, a full name plate and a request`);
    await shoot(`plate-request-${at}`);
    await empty();

    // Only a lost fight brings these up, so stand-ins take their place.
    await phone.run(`document.querySelector(".hud").insertAdjacentHTML("beforeend", '<section class="boss stand-in"><span class="boss-name">Road guardian, level 1</span><div class="boss-bar"></div></section>')`);
    await look(`${label}, a guardian near`);
    await phone.run(`document.querySelector(".hud").insertAdjacentHTML("beforeend", '<section class="downed stand-in"><h2>You have fallen</h2><p>An ally can revive you for 30 more seconds.</p><button>Return to town (R)</button></section>')`);
    await look(`${label}, fallen`);
    await shoot(`fallen-${at}`);
    await phone.run(`document.querySelectorAll(".stand-in").forEach((e) => e.remove())`);

    for (const [i, title] of ["Hero", "Party", "How to play", "Options"].entries()) {
      await tap(".menu button", i);
      const shown = await phone.run('document.querySelector(".pane h2")?.textContent ?? ""');
      check(shown.startsWith(title), `${label}, a tap opens ${title}`);
      if (!shown) continue;
      await look(`${label}, ${title}`);
      await shoot(`${title.toLowerCase().replaceAll(" ", "-")}-${at}`);
      await tap(".close");
      check(!(await phone.run('!!document.querySelector(".pane")')), `${label}, a tap closes ${title}`);
    }
  }
}

async function main() {
  if (SHOTS) fs.mkdirSync(SHOTS, { recursive: true });
  const [[, port], [, devtools]] = await Promise.all([
    start("target/debug/server", [], { PORT: "0" }, /(?:127\.0\.0\.1|0\.0\.0\.0|\[::\]):(\d+)/),
    start(
      CHROME,
      ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${temp}`, "--no-first-run", "--mute-audio", "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows", "--enable-unsafe-webgpu", "about:blank"],
      {},
      /DevTools listening on (ws:\S+)/,
    ),
  ]);
  const send = await connect(devtools);
  await Promise.all([
    hold(send, port, "upright", SIZES.filter(([w, h]) => h > w)),
    hold(send, port, "sideways", SIZES.filter(([w, h]) => w > h)),
    ...Object.keys(UNSEEN).map((why) => unseen(send, port, why)),
  ]);
}

try {
  await main();
} catch (e) {
  console.error(e);
  failures += 1;
} finally {
  for (const child of children) {
    child.removeAllListeners("exit");
    child.kill();
  }
  await sleep(500);
  fs.rmSync(temp, { recursive: true, force: true, maxRetries: 5 });
}
console.log(failures ? `${failures} failed` : "every check passed");
process.exit(failures ? 1 : 0);
