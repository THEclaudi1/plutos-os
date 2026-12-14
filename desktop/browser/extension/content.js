// Hands over the page's visible text only when the popup asks for it
// (the person pressed "Summarise this page"). Sends nothing by itself.
"use strict";

browser.runtime.onMessage.addListener((msg, sender) => {
  if (sender.id !== browser.runtime.id) return undefined;
  if (!msg || msg.type !== "page-text") return undefined;
  const body = document.body;
  const text = body ? body.innerText || "" : "";
  return Promise.resolve({ title: document.title || "", text });
});
