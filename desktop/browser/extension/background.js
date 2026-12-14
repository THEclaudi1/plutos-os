// Counts requests Firefox's tracking protection blocked, per tab, in memory.
// Nothing is stored, logged or sent anywhere.
"use strict";

const blocked = new Map();
const ALL = { urls: ["<all_urls>"] };

browser.webRequest.onBeforeRequest.addListener(
  (details) => {
    // A new page load in the top frame starts a fresh count.
    if (details.tabId >= 0 && details.type === "main_frame") {
      blocked.set(details.tabId, 0);
    }
  },
  { urls: ["<all_urls>"], types: ["main_frame"] }
);

browser.webRequest.onErrorOccurred.addListener((details) => {
  if (details.tabId < 0 || details.error !== "NS_ERROR_TRACKING_URI") return;
  blocked.set(details.tabId, (blocked.get(details.tabId) || 0) + 1);
}, ALL);

browser.tabs.onRemoved.addListener((tabId) => blocked.delete(tabId));

browser.runtime.onMessage.addListener((msg, sender) => {
  if (sender.id !== browser.runtime.id) return undefined;
  if (msg && msg.type === "blocked" && Number.isInteger(msg.tabId)) {
    return Promise.resolve({ count: blocked.get(msg.tabId) || 0 });
  }
  return undefined;
});
