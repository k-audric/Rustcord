// Offline callback contract only: never loads or solves a real provider challenge.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const template = fs.readFileSync(__dirname + "/captcha.js", "utf8");
function page({invisible = false, origin = "https://discord.com", subframe = false, href = origin + "/channels/@me"} = {}) {
  const listeners = {}, messages = [], calls = [];
  const nodes = Object.fromEntries(["status", "verify"].map(id => [id, {addEventListener: (name, cb) => listeners[id + name] = cb}]));
  let params;
  const window = {
    ipc: {postMessage: value => messages.push(value)},
    hcaptcha: {
      render: (_, options) => { params = options; return 7; },
      setData: (widget, data) => calls.push(["data", widget, data.rqdata]),
      execute: widget => calls.push(["execute", widget])
    }
  };
  window.top = subframe ? {} : window;
  const document = {
    addEventListener: (name, cb) => listeners[name] = cb,
    getElementById: id => nodes[id],
    createElement: () => ({}),
    head: {appendChild: script => calls.push(["script", script])}
  };
  const config = {capability: "random-capability:", sitekey: "service-sitekey", rqdata: 'quoted"data', dark: true, invisible};
  vm.runInNewContext(template.replace("__RUSTCORD_CAPTCHA_CONFIG__", JSON.stringify(config)), {window, document, location: {origin, href}});
  listeners.DOMContentLoaded?.();
  window.rustcordCaptchaLoaded?.();
  return {listeners, messages, calls, params};
}
let current = page();
assert.equal(current.params.sitekey, "service-sitekey");
assert.equal(current.params.theme, "dark");
assert.equal(current.params.size, "normal");
assert.equal(current.calls[0][1].src, "https://js.hcaptcha.com/1/api.js?onload=rustcordCaptchaLoaded&render=explicit&recaptchacompat=off");
assert.deepEqual(current.calls[1], ["data", 7, 'quoted"data']);
assert.equal(current.calls.some(call => call[0] === "execute"), false);
current.params.callback("synthetic-passcode");
current.params.callback("duplicate");
assert.deepEqual(current.messages, ["random-capability:verified:synthetic-passcode"]);
current = page({invisible: true});
assert.equal(current.calls.some(call => call[0] === "execute"), false);
current.listeners.verifyclick();
assert.deepEqual(current.calls.at(-1), ["execute", 7]);
for (const callback of ["expired-callback", "chalexpired-callback", "error-callback"]) {
  current = page(); current.params[callback]();
  assert.equal(current.messages.length, 1);
  assert.match(current.messages[0], /:(expired|error):$/);
}
for (const value of ["", "x".repeat(8193), "newline\n", "☃"]) {
  current = page(); current.params.callback(value);
  assert.deepEqual(current.messages, ["random-capability:error:"]);
}
current = page(); current.listeners.keydown({key: "Escape"});
assert.deepEqual(current.messages, ["random-capability:cancelled:"]);
assert.equal(page({subframe: true}).calls.length, 0);
assert.equal(page({href: "https://discord.com/"}).calls.length, 0);
console.log("Offline CAPTCHA callback checks passed.");

assert.equal(page({href: "https://discord.com/channels/@me/other"}).calls.length, 0);

{
  const cap = "a".repeat(64) + ":";
  const bridge = fs.readFileSync(__dirname + "/captcha-linux-bridge.js", "utf8")
    .replace("__RUSTCORD_CAPTCHA_CAPABILITY__", cap);
  function linuxBridge({ href = "https://discord.com/channels/@me", subframe = false } = {}) {
    const wakes = [];
    let now = 0;
    const context = {
      location: { href },
      Date: { now: () => now },
      webkit: { messageHandlers: { rustcordCaptcha: { postMessage: value => wakes.push(value) } } },
    };
    context.window = context;
    context.top = subframe ? {} : context;
    vm.runInNewContext(bridge, context);
    return {
      context,
      wakes,
      expire: () => { now = 300001; },
      take: () => context["__rustcord_captcha_take_" + cap.slice(0, -1)](),
    };
  }
  const live = linuxBridge();
  for (const bad of [null, "wrong:verified:x", cap + "x".repeat(8271), cap + "bad\nvalue"]) {
    live.context.ipc.postMessage(bad);
  }
  assert.equal(live.wakes.length, 0);
  assert.equal(live.take(), null);
  live.context.ipc.postMessage(cap + "verified:synthetic-passcode");
  live.context.ipc.postMessage(cap + "verified:duplicate");
  assert.deepEqual(live.wakes, [true]);
  assert.equal(live.take(), cap + "verified:synthetic-passcode");
  assert.equal(live.take(), null);
  for (const blocked of [{ subframe: true }, { href: "https://discord.com/" }]) {
    const ctx = linuxBridge(blocked);
    assert.equal(ctx.context.ipc, undefined);
    assert.equal(ctx.context["__rustcord_captcha_take_" + cap.slice(0, -1)], undefined);
  }
  const timedOut = linuxBridge();
  timedOut.context.ipc.postMessage(cap + "verified:expired");
  timedOut.expire();
  assert.equal(timedOut.take(), null);
  const navigated = linuxBridge();
  navigated.context.ipc.postMessage(cap + "verified:navigated");
  navigated.context.location.href = "https://evil.test/";
  assert.equal(navigated.take(), null);
  navigated.context.ipc.postMessage(cap + "verified:after-nav");
  assert.deepEqual(navigated.wakes, [true]);
}
