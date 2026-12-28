// Hands passkey requests from websites to yaho, and its answers back. It decides nothing and
// sees no page: the browser gives it only the request itself.
const HOST = "org.yaho.passkey";
const PAUSE = "pause"; // while this alarm waits, the browser's own dialog is in charge
const proxy = chrome.webAuthenticationProxy;
const open = new Map(); // requests that yaho is showing right now

async function attach() {
  if (await chrome.alarms.get(PAUSE)) return;
  await proxy.attach().catch(() => {}); // already attached
}

async function pause(minutes) {
  await chrome.alarms.create(PAUSE, { delayInMinutes: minutes });
  await proxy.detach().catch(() => {});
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
    await pause(2);
  } else if (answer.error) {
    await refuse(answer.error.name, answer.error.message);
  } else {
    // yaho is not installed or broken: don't stand in the way of the browser
    console.error("yaho:", answer.lost);
    await refuse("NotAllowedError", "yaho is not reachable. Try again to use the browser's own dialog");
    await pause(5);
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

chrome.alarms.onAlarm.addListener(attach);
chrome.runtime.onInstalled.addListener(attach);
chrome.runtime.onStartup.addListener(attach);
attach();
