// Hands passkey requests from websites to yaho, and its answers back. It decides nothing and
// sees no page: the browser gives it only the request itself.
const HOST = "org.yaho.passkey";
const PAUSE = "pause"; // while this alarm waits, the browser's own dialog is in charge
const proxy = chrome.webAuthenticationProxy;
const open = new Map(); // requests that yaho is showing right now

function show(paused) {
  chrome.action.setIcon({ path: paused ? "asleep.png" : "icon.png" });
  chrome.action.setBadgeText({ text: paused ? "off" : "" });
  chrome.action.setTitle({
    title: paused ? "Your browser handles passkeys for 30 seconds. Click to use yaho now." : "yaho handles your passkeys",
  });
}

async function attach() {
  const paused = Boolean(await chrome.alarms.get(PAUSE));
  show(paused);
  if (!paused) await proxy.attach().catch(() => {}); // already attached
}

async function resume() {
  await chrome.alarms.clear(PAUSE);
  await attach();
}

// Just long enough to press the site's button again. Until then every site goes to the browser.
async function pause() {
  await chrome.alarms.create(PAUSE, { delayInMinutes: 0.5 });
  await proxy.detach().catch(() => {});
  show(true);
}

function ask(kind, request) {
  return new Promise((done) => {
    const port = chrome.runtime.connectNative(HOST);
    open.set(request.requestId, port);
    port.onMessage.addListener(done);
    port.onDisconnect.addListener(() => {
      open.delete(request.requestId);
      // after an answer this changes nothing
      done({ lost: chrome.runtime.lastError?.message ?? "it closed" });
    });
    port.postMessage({ kind, options: request.requestDetailsJson });
  });
}

// Every request gets an answer, or the site would wait for minutes.
async function serve(kind, request, complete) {
  const { requestId } = request;
  const refuse = (name, message) => complete({ requestId, error: { name, message } }).catch(() => {}); // cancelled meanwhile
  const answer = await ask(kind, request);
  if (answer.response) {
    try {
      await complete({ requestId, responseJson: JSON.stringify(answer.response) });
    } catch (e) {
      console.error(e);
      await refuse("UnknownError", "The browser can't read yaho's answer");
    }
  } else if (answer.other) {
    await refuse("NotAllowedError", "Try again to use another device");
    await pause();
  } else if (answer.error) {
    await refuse(answer.error.name, answer.error.message);
  } else {
    // yaho is not installed or broken: don't stand in the way of the browser
    console.error("yaho:", answer.lost);
    await refuse("NotAllowedError", "yaho is not reachable. Try again to use the browser's own dialog");
    await pause();
  }
}

proxy.onCreateRequest.addListener((r) => serve("create", r, (a) => proxy.completeCreateRequest(a)));
proxy.onGetRequest.addListener((r) => serve("get", r, (a) => proxy.completeGetRequest(a)));
proxy.onRequestCanceled.addListener((id) => {
  open.get(id)?.disconnect(); // yaho's window closes
  open.delete(id);
});
// sites ask this before they offer a passkey "on this device"
proxy.onIsUvpaaRequest.addListener((r) => proxy.completeIsUvpaaRequest({ requestId: r.requestId, isUvpaa: true }));

chrome.alarms.onAlarm.addListener(resume);
chrome.action.onClicked.addListener(resume);
chrome.runtime.onInstalled.addListener(attach);
chrome.runtime.onStartup.addListener(attach);
attach();
