// Injected into every page loaded in a Browser-Hell tab.
(() => {
  if (window.__hellLoaded) return;
  window.__hellLoaded = true;

  const send = (o) => {
    try { window.ipc.postMessage(JSON.stringify(o)); } catch (e) {}
  };

  // ------------------------------------------------------------- scrollbars
  const SCROLL_CSS = `
::-webkit-scrollbar{width:12px;height:12px}
::-webkit-scrollbar-track{background:transparent}
::-webkit-scrollbar-thumb{background:rgba(148,155,175,.36);border:3px solid transparent;background-clip:content-box;border-radius:99px;min-height:34px}
::-webkit-scrollbar-thumb:hover{background:rgba(170,178,200,.6);border:3px solid transparent;background-clip:content-box}
::-webkit-scrollbar-corner{background:transparent}`;
  const applyScrollCss = () => {
    const root = document.head || document.documentElement;
    if (!root || document.getElementById("__hell_scroll")) return;
    const style = document.createElement("style");
    style.id = "__hell_scroll";
    style.textContent = SCROLL_CSS;
    root.appendChild(style);
  };
  applyScrollCss();
  document.addEventListener("DOMContentLoaded", applyScrollCss, { once: true });

  // ---------------------------------------------------------------- favicon
  let lastIcon = "";
  let iconObserver = null;
  let iconTimer = 0;
  const stopIconWatch = () => {
    if (iconObserver) {
      iconObserver.disconnect();
      iconObserver = null;
    }
    if (iconTimer) {
      clearTimeout(iconTimer);
      iconTimer = 0;
    }
  };
  const reportIcon = () => {
    let href = "";
    const icons = document.querySelectorAll('link[rel~="icon"]');
    for (const link of icons) {
      if (link.href && !link.href.startsWith("data:")) { href = link.href; break; }
    }
    if (!href) {
      const apple = document.querySelector('link[rel="apple-touch-icon"]');
      if (apple && apple.href) href = apple.href;
    }
    if (!href && /^https?:/.test(location.protocol)) {
      href = location.origin + "/favicon.ico";
    }
    if (href !== lastIcon) {
      lastIcon = href;
      send({ t: "favicon", href });
    }
    if (href) stopIconWatch();
  };

  // Coalesce DOM churn in <head> into at most one lookup every 400 ms, and
  // stop watching completely as soon as an icon is known.
  const watchHead = () => {
    reportIcon();
    if (iconObserver || lastIcon) return;
    const head = document.head || document.documentElement;
    if (!head) return;
    iconObserver = new MutationObserver(() => {
      if (iconTimer) return;
      iconTimer = setTimeout(() => {
        iconTimer = 0;
        reportIcon();
      }, 400);
    });
    iconObserver.observe(head, { childList: true, subtree: true, attributes: true, attributeFilter: ["href", "rel"] });
    setTimeout(stopIconWatch, 12000);
  };

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", watchHead, { once: true });
  } else {
    watchHead();
  }
  setTimeout(reportIcon, 1200);
  setTimeout(reportIcon, 4000);

  // ------------------------------------------------------------- url changes
  let lastUrl = location.href;
  const reportUrl = () => {
    if (location.href !== lastUrl) {
      lastUrl = location.href;
      send({ t: "url", url: location.href });
      setTimeout(reportIcon, 150);
    }
  };
  try {
    for (const name of ["pushState", "replaceState"]) {
      const original = history[name];
      if (typeof original === "function") {
        history[name] = function () {
          const result = original.apply(this, arguments);
          setTimeout(reportUrl, 0);
          return result;
        };
      }
    }
  } catch (e) {}
  window.addEventListener("popstate", reportUrl);
  window.addEventListener("hashchange", reportUrl);

  // ------------------------------------------------------------- new windows
  const realOpen = window.open;
  window.open = function (url, target, features) {
    if (url) {
      send({ t: "openurl", url: String(url), newTab: true, background: false });
      return null;
    }
    return realOpen ? realOpen.call(window, url, target, features) : null;
  };

  document.addEventListener("click", (event) => {
    const anchor = event.target && event.target.closest ? event.target.closest("a[href]") : null;
    if (!anchor) return;
    const href = anchor.href;
    if (!href || href.startsWith("javascript:") || href.startsWith("blob:")) return;
    if (event.button === 0 && (event.ctrlKey || event.metaKey || event.shiftKey)) {
      event.preventDefault();
      event.stopPropagation();
      send({ t: "openurl", url: href, newTab: true, background: event.shiftKey && !event.ctrlKey });
    }
  }, true);

  document.addEventListener("auxclick", (event) => {
    if (event.button !== 1) return;
    const anchor = event.target && event.target.closest ? event.target.closest("a[href]") : null;
    if (!anchor) return;
    event.preventDefault();
    send({ t: "openurl", url: anchor.href, newTab: true, background: true });
  }, true);

  // -------------------------------------------------------------- shortcuts
  const isEditable = (node) => {
    if (!node) return false;
    const tag = (node.tagName || "").toLowerCase();
    return tag === "input" && !["checkbox", "radio", "button", "submit"].includes((node.type || "").toLowerCase())
      || tag === "textarea"
      || (node.isContentEditable === true);
  };

  window.addEventListener("keydown", (event) => {
    const ctrl = event.ctrlKey || event.metaKey;
    const key = (event.key || "").toLowerCase();
    const editable = isEditable(event.target);

    const fire = (action, hard) => {
      event.preventDefault();
      event.stopPropagation();
      send({ t: "shortcut", a: action, hard: !!hard });
    };

    if (ctrl && !event.altKey && (key === "l" || key === "k")) { fire("palette"); return; }
    if (event.altKey && key === "d") { fire("palette"); return; }
    if (ctrl && event.shiftKey && key === "t") { fire("reopen"); return; }
    if (ctrl && !event.shiftKey && key === "t") { fire("newtab"); return; }
    if (ctrl && key === "w") { fire("closetab"); return; }
    if (ctrl && key === "r") { fire(event.shiftKey ? "hardreload" : "reload"); return; }
    if (ctrl && key === "tab") { fire(event.shiftKey ? "prevtab" : "nexttab"); return; }
    if (ctrl && !event.shiftKey && key === "h") { fire("history"); return; }
    if (ctrl && !event.shiftKey && key === "j") { fire("downloads"); return; }
    if (ctrl && event.shiftKey && key === "o") { fire("bookmarks"); return; }
    if (ctrl && key === ",") { fire("settings"); return; }
    if (ctrl && event.shiftKey && (key === "i" || key === "c")) { fire("devtools"); return; }
    if (event.key === "F12") { fire("devtools"); return; }
    if (event.key === "F11") { fire("fullscreen"); return; }
    if (ctrl && (key === "=" || key === "+")) { fire("zoom.in"); return; }
    if (ctrl && key === "-") { fire("zoom.out"); return; }
    if (ctrl && key === "0") { fire("zoom.reset"); return; }
    if (event.altKey && event.key === "ArrowLeft") { fire("back"); return; }
    if (event.altKey && event.key === "ArrowRight") { fire("forward"); return; }
    if (ctrl && /^[1-8]$/.test(key)) { fire("tab." + key); return; }
    if (ctrl && key === "9") { fire("tab.last"); return; }
    if (!ctrl && !event.altKey && key === "escape" && editable) {
      if (event.target && event.target.blur) event.target.blur();
    }
  }, true);

  // Avoid native drag-and-drop navigating the tab to a local file.
  window.addEventListener("dragover", (event) => event.preventDefault());
  window.addEventListener("drop", (event) => event.preventDefault());
})();
