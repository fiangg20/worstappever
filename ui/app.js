"use strict";

const main = document.getElementById("main");
const pending = new Map();
const cache = new Map();
let sequence = 0;
let account = { signedIn: false };
let route = "";
let generation = 0;
let observer = null;

const post = (method, params = {}, id = 0) => window.ipc.postMessage(JSON.stringify({ id, method, params }));

const call = (method, params) => new Promise((resolve, reject) => {
  const id = ++sequence;
  pending.set(id, { resolve, reject });
  post(method, params, id);
});

const store = {
  get(key) { try { return localStorage.getItem(key); } catch { return null; } },
  set(key, value) { try { localStorage.setItem(key, value); } catch {} },
};

function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else if (key === "class") node.className = value;
    else node.setAttribute(key, value);
  }
  node.append(...children.filter((c) => c !== null && c !== undefined && c !== ""));
  return node;
}

const join = (...parts) => parts.filter(Boolean).join(" · ");

function card(video) {
  const watch = "#/watch/" + encodeURIComponent(video.id);
  return el("article", { class: "card" },
    el("a", { class: "thumb", href: watch, tabindex: "-1", "aria-hidden": "true" },
      el("img", { src: video.thumbnail, alt: "", loading: "lazy" }),
      video.duration ? el("span", { class: "length" }, video.duration) : null),
    el("div", {},
      el("a", { href: watch }, el("h3", { title: video.title }, video.title)),
      video.channel
        ? el(video.channelId ? "a" : "span", video.channelId ? { class: "meta", href: "#/channel/" + encodeURIComponent(video.channelId) } : { class: "meta" }, video.channel)
        : null,
      el("div", { class: "meta" }, join(video.views, video.published))));
}

function status(text, ...extra) {
  return el("div", { class: "status" }, el("div", {}, text), ...extra);
}

function failure(error, retry) {
  return status(error, el("button", { class: "button", onclick: retry }, "Try again"));
}

function toast(text) {
  const node = document.getElementById("toast");
  node.textContent = text;
  node.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { node.hidden = true; }, 4000);
}

function paged(container, state, method, params) {
  const sentinel = el("div", { class: "sentinel" });
  const mine = generation;
  container.after(sentinel);
  const watcher = new IntersectionObserver(async (entries) => {
    if (!entries[0].isIntersecting || state.busy || !state.next) return;
    state.busy = true;
    try {
      const page = await call(method, { ...params, token: state.next });
      if (mine !== generation) return;
      const known = new Set(state.videos.map((v) => v.id));
      const fresh = page.videos.filter((v) => !known.has(v.id));
      state.videos.push(...fresh);
      state.next = page.next;
      container.append(...fresh.map(card));
      watcher.unobserve(sentinel);
      watcher.observe(sentinel);
    } catch (error) {
      toast(error);
    } finally {
      state.busy = false;
    }
  }, { root: main, rootMargin: "600px" });
  watcher.observe(sentinel);
  return watcher;
}

const topics = ["Music", "Gaming", "Programming", "Science", "News"];

const topicLinks = () => el("div", { class: "topics" },
  ...topics.map((t) => el("a", { href: "#/search/" + encodeURIComponent(t) }, t)));

const signInButton = () => el("button", { class: "button primary", onclick: () => post("signIn") }, "Sign in with Google");

async function feedPage(title, method, params, options = {}) {
  const mine = generation;
  const key = route;
  const body = el("div", { class: options.list ? "list" : "grid" });
  main.replaceChildren(title ? el("h1", { class: "heading" }, title) : "", body);
  let state = cache.get(key);
  if (!state) {
    const loading = status("Loading…");
    main.append(loading);
    try {
      state = await call(method, params);
    } catch (error) {
      if (mine === generation) loading.replaceWith(failure(error, render));
      return;
    }
    if (mine !== generation) return;
    loading.remove();
    cache.set(key, state);
  }
  state.busy = false;
  if (method === "channel" && state.title) {
    main.prepend(el("div", { class: "channel" },
      state.avatar ? el("img", { class: "avatar", src: state.avatar, alt: "" }) : null,
      el("div", {}, el("h1", {}, state.title), el("p", { class: "meta" }, state.description || ""))));
  }
  body.append(...state.videos.map(card));
  if (!state.videos.length) {
    main.append(options.home && !account.signedIn
      ? status("Sign in to get your own feed, or start with a topic.", signInButton(), topicLinks())
      : status(options.empty || "Nothing here yet."));
  }
  if (state.next) observer = paged(body, state, method, params);
  main.scrollTop = state.scroll || 0;
}

function lockedPage(title) {
  main.replaceChildren(el("h1", { class: "heading" }, title), status("Sign in to see this page.", signInButton()));
}

function rateButtons(id, data) {
  let rating = data.rating;
  const like = el("button", { class: "button" });
  const dislike = el("button", { class: "button" }, "Dislike");
  const paint = () => {
    like.textContent = join(rating === "LIKE" ? "Liked" : "Like", data.likes);
    like.classList.toggle("on", rating === "LIKE");
    dislike.classList.toggle("on", rating === "DISLIKE");
    like.setAttribute("aria-pressed", rating === "LIKE");
    dislike.setAttribute("aria-pressed", rating === "DISLIKE");
  };
  const choose = async (wanted) => {
    if (!account.signedIn) return post("signIn");
    const before = rating;
    rating = rating === wanted ? "INDIFFERENT" : wanted;
    paint();
    like.disabled = dislike.disabled = true;
    try {
      await call("rate", { id, rating });
      data.rating = rating;
      cache.delete("#/liked");
    } catch (error) {
      rating = before;
      paint();
      toast(error);
    }
    like.disabled = dislike.disabled = false;
  };
  like.addEventListener("click", () => choose("LIKE"));
  dislike.addEventListener("click", () => choose("DISLIKE"));
  paint();
  return [like, dislike];
}

function subscribeButton(data) {
  if (!data.channelId) return null;
  let on = data.subscribed;
  const button = el("button", { class: "button" });
  const paint = () => {
    button.textContent = on ? "Subscribed" : "Subscribe";
    button.classList.toggle("primary", !on);
  };
  button.addEventListener("click", async () => {
    if (!account.signedIn) return post("signIn");
    button.disabled = true;
    try {
      await call("subscribe", { id: data.channelId, on: !on });
      on = !on;
      data.subscribed = on;
      cache.delete("#/subscriptions");
      paint();
    } catch (error) {
      toast(error);
    }
    button.disabled = false;
  });
  paint();
  return button;
}

async function loadComments(box, token) {
  const mine = generation;
  const more = el("button", { class: "button" }, "Show more comments");
  box.append(more);
  const load = async () => {
    more.disabled = true;
    try {
      const page = await call("comments", { token });
      if (mine !== generation) return;
      for (const c of page.comments) {
        more.before(el("div", { class: c.reply ? "comment reply" : "comment" },
          c.avatar ? el("img", { class: "avatar", src: c.avatar, alt: "", loading: "lazy" }) : null,
          el("div", {},
            el("strong", {}, c.author), " ", el("span", { class: "meta" }, c.published),
            el("p", {}, c.text),
            c.likes ? el("span", { class: "meta" }, c.likes + " likes") : null)));
      }
      token = page.next;
      if (!token) more.remove();
      more.disabled = false;
    } catch (error) {
      more.disabled = false;
      toast(error);
    }
  };
  more.addEventListener("click", load);
  await load();
}

async function watchPage(id) {
  const mine = generation;
  const player = el("div", { class: "player" },
    el("iframe", {
      src: "https://www.youtube.com/embed/" + encodeURIComponent(id) + "?autoplay=1&rel=0&playsinline=1",
      allow: "autoplay; encrypted-media; fullscreen; picture-in-picture",
      allowfullscreen: "",
      referrerpolicy: "strict-origin-when-cross-origin",
      title: "Video player",
    }));
  const info = el("div", {}, status("Loading…"));
  const side = el("aside", { class: "next" });
  main.replaceChildren(el("div", { class: "watch" }, el("div", {}, player, info), side));
  main.scrollTop = 0;
  let data;
  try {
    data = await call("watch", { id });
  } catch (error) {
    if (mine === generation) info.replaceChildren(failure(error, render));
    return;
  }
  if (mine !== generation) return;
  document.title = data.title ? data.title + " - Tayang" : "Tayang";
  const description = el("pre", {}, data.description);
  const about = el("div", { class: "about" },
    el("strong", {}, join(data.views, data.date)), description,
    data.description ? el("button", { onclick: (e) => { e.target.textContent = about.classList.toggle("open") ? "Show less" : "Show more"; } }, "Show more") : null);
  const channelHref = "#/channel/" + encodeURIComponent(data.channelId);
  const comments = el("section", { class: "comments" }, el("h2", {}, "Comments"));
  info.replaceChildren(
    el("h1", {}, data.title),
    el("div", { class: "bar" },
      el("div", { class: "who" },
        data.avatar ? el("img", { class: "avatar", src: data.avatar, alt: "" }) : null,
        el("a", data.channelId ? { href: channelHref } : {}, el("strong", {}, data.channel), el("span", { class: "meta" }, data.subscribers)),
        subscribeButton(data)),
      el("div", { class: "actions" },
        ...rateButtons(id, data),
        el("button", { class: "button", onclick: () => post("openInBrowser", { id }) }, "Open in browser"))),
    about,
    comments);
  const list = el("div", { class: "list" }, ...data.related.map(card));
  side.replaceChildren(el("h2", {}, "Up next"), list);
  if (data.relatedNext) observer = paged(list, { videos: data.related, next: data.relatedNext }, "related", {});
  if (data.comments) loadComments(comments, data.comments);
  else comments.append(el("p", { class: "meta" }, "Comments are turned off."));
}

function render() {
  if (observer) observer.disconnect();
  observer = null;
  const previous = cache.get(route);
  if (previous) previous.scroll = main.scrollTop;
  generation++;
  route = location.hash || "#/home";
  const [, page = "home", raw = ""] = route.split("/");
  let value = "";
  try { value = decodeURIComponent(raw); } catch {}
  document.title = "Tayang";
  if (page !== "search") document.getElementById("query").value = "";
  document.querySelectorAll("[data-nav]").forEach((a) => a.classList.toggle("active", a.dataset.nav === page));
  if (page === "watch" && value) return watchPage(value);
  if (page === "search" && value) {
    document.getElementById("query").value = value;
    return feedPage("", "search", { query: value }, { list: true, empty: "No videos found." });
  }
  if (page === "channel" && value) return feedPage("", "channel", { id: value });
  const library = {
    subscriptions: ["Subscriptions", "FEsubscriptions", false],
    history: ["History", "FEhistory", true],
    later: ["Watch later", "VLWL", true],
    liked: ["Liked videos", "VLLL", true],
  }[page];
  if (library) {
    const [title, id, list] = library;
    return account.signedIn ? feedPage(title, "browse", { id }, { list }) : lockedPage(title);
  }
  return feedPage("", "browse", { id: "FEwhat_to_watch" }, { home: true });
}

async function refreshAccount() {
  const button = document.getElementById("account");
  try {
    account = await call("account", {});
  } catch (error) {
    account = { signedIn: false };
    toast(error);
  }
  if (account.signedIn) {
    button.className = "button";
    button.title = "Sign out";
    button.replaceChildren(account.avatar ? el("img", { src: account.avatar, alt: "" }) : "", "Sign out");
  } else {
    button.className = "button primary";
    button.title = "Sign in with Google";
    button.replaceChildren("Sign in");
  }
  cache.clear();
  route = "";
}

window.tayang = {
  reply(id, data, error) {
    const request = pending.get(id);
    if (!request) return;
    pending.delete(id);
    if (error) request.reject(error);
    else request.resolve(data);
  },
  async accountChanged() {
    await refreshAccount();
    render();
  },
  toast,
};

document.getElementById("account").addEventListener("click", () => post(account.signedIn ? "signOut" : "signIn"));
document.getElementById("menu").addEventListener("click", () => {
  store.set("narrow", document.body.classList.toggle("narrow") ? "1" : "");
});
document.getElementById("theme").addEventListener("click", () => {
  const next = document.documentElement.dataset.theme === "light" ? "dark" : "light";
  document.documentElement.dataset.theme = next;
  store.set("theme", next);
});
document.getElementById("search").addEventListener("submit", (event) => {
  event.preventDefault();
  const value = document.getElementById("query").value.trim();
  if (!value) return;
  const next = "#/search/" + encodeURIComponent(value);
  cache.delete(next);
  if (location.hash === next) { route = ""; render(); }
  else location.hash = next;
});
document.addEventListener("keydown", (event) => {
  if (event.key === "/" && document.activeElement.tagName !== "INPUT") {
    event.preventDefault();
    document.getElementById("query").focus();
  }
});
document.addEventListener("fullscreenchange", () => post("fullscreen", { on: !!document.fullscreenElement }));
window.addEventListener("hashchange", render);

document.documentElement.dataset.theme = store.get("theme") || "dark";
if (store.get("narrow") || window.innerWidth < 1000) document.body.classList.add("narrow");
refreshAccount().then(render);
