"use strict";

// The web page of MiSTerStation. No library and no request to anything but
// this server. Every text of the library goes in the page as text
// (textContent), never as HTML. Nothing is asked again and again but what
// is on the screen, and only while the page is seen.

const main = document.getElementById("main");
const statusLine = document.getElementById("status");
const VIEWS = { grid: "Grid", list: "List", details: "Details", gallery: "Gallery", carousel: "Carousel" };
const LIMIT = 60;

let state = {};
let systems = null;
let timer = 0;
let statusTimer = 0;
/** Increased when another page is shown: answers to the old one are dropped. */
let visit = 0;
/** What the keys do on the page shown. */
let onKey = null;

// Helpers ---------------------------------------------------------------------

/** An element: properties (`class`, `on...`, attributes), then children. */
function el(tag, props, ...children) {
  const e = document.createElement(tag);
  for (const [key, value] of Object.entries(props || {})) {
    if (value === undefined || value === null || value === false) continue;
    if (key.startsWith("on")) e.addEventListener(key.slice(2), value);
    else if (key === "class") e.className = value;
    else if (key === "value" || key === "checked" || key === "disabled") e[key] = value;
    else e.setAttribute(key, value === true ? "" : value);
  }
  e.append(...children.flat(Infinity).filter((c) => c !== undefined && c !== null && c !== false));
  return e;
}

const button = (label, onclick, props) => el("button", { type: "button", onclick, ...props }, label);

function option(value, label, selected) {
  const o = el("option", { value }, label);
  o.selected = Boolean(selected);
  return o;
}

function field(label, input, wide) {
  return el("label", { class: wide ? "field wide" : "field" }, el("span", {}, label), input);
}

function check(label, checked, onchange) {
  return el("label", { class: "check" }, el("input", { type: "checkbox", checked, onchange }), label);
}

function say(text, good) {
  clearTimeout(statusTimer);
  statusLine.textContent = text;
  statusLine.className = good ? "good" : "";
  if (good) statusTimer = setTimeout(() => say(""), 4000);
}

function stored(key, fallback) {
  try { return localStorage.getItem(key) || fallback; } catch { return fallback; }
}

function store(key, value) {
  try { localStorage.setItem(key, value); } catch { /* private window */ }
}

const query = (params) => new URLSearchParams(
  Object.entries(params).filter(([, v]) => v !== "" && v !== undefined && v !== null)).toString();

const gameUrl = (game) => `/systems/${encodeURIComponent(game.system)}/games/${encodeURIComponent(game.id)}`;
const gameLink = (game) => `#/game?${query({ system: game.system, id: game.id })}`;

class Refused extends Error {
  constructor(status, text) {
    super(text);
    this.status = status;
  }
}

/** A request; its answer read as JSON when it is some. */
async function call(method, url, body, type) {
  let answer;
  try {
    const headers = {};
    if (body !== undefined) headers["Content-Type"] = type || "text/plain";
    answer = await fetch(url, { method, body, headers });
  } catch {
    lost();
    throw new Refused(0, "MiSTerStation does not answer. This page tries again by itself.");
  }
  if (answer.status === 401) {
    location.reload();
    throw new Refused(401, "Sign in again.");
  }
  const text = await answer.text();
  if (answer.status === 503) {
    throw new Refused(503, "A game is running, or MiSTerStation is busy: the library waits.");
  }
  if (!answer.ok) throw new Refused(answer.status, text.replace(/^\d{3}\s*(-\s*)?/, ""));
  return (answer.headers.get("Content-Type") || "").startsWith("application/json") && text
    ? JSON.parse(text) : text;
}

const get = (url) => call("GET", url);
const send = (url, body) => (typeof body === "object"
  ? call("POST", url, JSON.stringify(body), "application/json")
  : call("POST", url, body));

/** Runs an action of the user, then says `done`. */
async function act(action, done) {
  try {
    say("");
    const result = await action();
    if (done) say(done, true);
    return result === undefined ? true : result;
  } catch (error) {
    if (!(error instanceof Refused)) console.error(error);
    say(error.message);
    return null;
  }
}

/** The connection is gone: asks every 5 s, while the page is seen, until it
    is back. Nothing of what the user did is sent again. */
let waiting = false;
function lost() {
  if (waiting) return;
  waiting = true;
  const retry = async () => {
    if (!document.hidden) {
      try {
        const answer = await fetch("/web/state");
        if (answer.status === 401) return location.reload();
        if (answer.ok) {
          waiting = false;
          say("Connected again.", true);
          systems = null;
          return show();
        }
      } catch { /* not yet */ }
    }
    setTimeout(retry, 5000);
  };
  setTimeout(retry, 5000);
}

/** Runs `f` now, then every `ms` while this page is shown and seen. */
function every(ms, f) {
  const here = visit;
  const run = async () => {
    if (here !== visit) return;
    if (!document.hidden) await f();
    if (here === visit) timer = setTimeout(run, ms);
  };
  return run();
}

async function allSystems() {
  if (!systems) systems = await get("/systems");
  return systems;
}

function systemName(name) {
  const system = (systems || []).find((s) => s.name === name);
  return system ? system.fullname : name;
}

/** A picture, or the first letters of `name`. */
function art(url, name) {
  const box = el("div", { class: "art" });
  const none = () => box.replaceChildren(el("span", { "aria-hidden": "true" }, (name || "?").slice(0, 2)));
  if (url) box.append(el("img", { src: url, alt: "", loading: "lazy", onerror: none }));
  else none();
  return box;
}

// Library -----------------------------------------------------------------------

async function libraryPage() {
  const list = (await allSystems()).filter((s) => s.visible === "true");
  const tile = (system) => el("li", {}, el("a", { href: `#/list?${query({ system: system.name })}` },
    system.logo
      ? el("img", { src: system.logo, alt: system.fullname, loading: "lazy",
        onerror: (e) => e.target.replaceWith(system.fullname) })
      : system.fullname,
    el("small", {}, `${system.visibleGames} ${system.visibleGames === 1 ? "game" : "games"}`)));
  const group = (title, some) => some.length > 0 && [el("h2", {}, title), el("ul", { class: "systems" }, some.map(tile))];
  const isSet = (s) => s.collection === "true" || s.gamesystem !== "true";
  return [
    el("h1", {}, "Library"),
    el("div", { class: "bar" },
      searchForm({}),
      button("Random game", () => randomGame({})),
      el("a", { href: `#/list?${query({ favorites: 1 })}` }, "Favorites"),
      el("a", { href: `#/list?${query({ played: "yes", sort: "lastplayed", order: "desc" })}` }, "Last played"),
      state.home && state.edit && el("a", { href: "#/home" }, "Organize the home")),
    group("Collections", list.filter(isSet)),
    group("Systems", list.filter((s) => !isSet(s))),
  ];
}

function searchForm(params) {
  const input = el("input", { type: "search", name: "search", value: params.search || "",
    placeholder: "Search for a game", "aria-label": "Search for a game", class: "grow" });
  return el("form", { class: "bar grow", role: "search", onsubmit: (e) => {
    e.preventDefault();
    go("list", { ...params, search: input.value.trim(), offset: "" });
  } }, input, el("button", { type: "submit" }, "Search"));
}

async function randomGame(params) {
  const { offset, sort, order, ...scope } = params;
  const found = await act(() => get(`/web/random?${query(scope)}`));
  if (!found) return;
  if (found.rows.length === 0) say("No game matches.");
  else location.hash = gameLink(found.rows[0]);
}

// Lists ---------------------------------------------------------------------------

function go(page, params) {
  const hash = `#/${page}?${query(params)}`;
  if (location.hash === hash) show();
  else location.hash = hash;
}

async function listPage(params) {
  await allSystems();
  const data = await get(`/web/games?${query({ limit: LIMIT, ...params })}`);
  const { total, offset } = data.page;
  const change = (more) => go("list", { ...params, offset: "", ...more });
  const view = stored("view", "grid");
  const here = data.crumbs.slice(0, -1).map((c) => [
    " / ", el("a", { href: `#/list?${query({ system: params.system, folder: c.folder })}` }, c.name)]);

  const sorts = { "": "Default order", name: "Name", "lastplayed-desc": "Last played", "playcount-desc": "Most played",
    "rating-desc": "Best rated", "releasedate": "Oldest first", "releasedate-desc": "Newest first" };
  const sort = (params.sort || "") + (params.order ? `-${params.order}` : "");
  const box = el("section", { "aria-label": "Games" });
  const showView = (name) => {
    box.className = name;
    box.replaceChildren(...entries(name, data.rows, { params, offset, total }));
  };
  if (data.rows.length === 0) box.append(el("p", {}, "No game matches. Remove a filter or change the search."));
  else showView(view);

  return [
    el("div", { class: "crumbs" }, el("a", { href: "#/" }, "Library"), here),
    el("h1", {}, data.title || "Explore"),
    el("div", { class: "bar" }, searchForm(params),
      button("Random game", () => randomGame(params)),
      button("Random favorite", () => randomGame({ ...params, favorites: 1 }))),
    filters(params, change),
    el("div", { class: "bar" },
      el("span", { class: "dim grow" }, `${total} ${total === 1 ? "entry" : "entries"}`),
      el("select", { "aria-label": "Order", onchange: (e) => {
        const [by, order] = e.target.value.split("-");
        change({ sort: by, order });
      } }, Object.entries(sorts).map(([v, l]) => option(v, l, v === sort))),
      el("select", { "aria-label": "View", onchange: (e) => {
        store("view", e.target.value);
        if (data.rows.length) showView(e.target.value);
      } }, Object.entries(VIEWS).map(([v, l]) => option(v, l, v === view)))),
    box,
    pager(params, data, change),
  ];
}

function filters(params, change) {
  const NAMES = { genre: "Genre", year: "Decade", developer: "Developer", publisher: "Publisher", lang: "Language", region: "Region" };
  const used = [...Object.keys(NAMES), "players", "favorites", "played", "hidden"].filter((k) => params[k]);
  const box = el("div", { class: "fields" });
  let filled = false;
  const fill = async () => {
    if (filled) return;
    filled = true;
    const facets = await act(() => get(`/web/facets?${query({ system: params.system, folder: params.folder })}`));
    if (!facets) {
      filled = false;
      return;
    }
    const pick = (key, label, values) => field(label, el("select", { onchange: (e) => change({ [key]: e.target.value }) },
      option("", "Any"), values.map(([v, l]) => option(v, l, v === params[key])),
      params[key] && !values.some(([v]) => v === params[key]) && option(params[key], params[key], true)));
    box.replaceChildren(
      ...Object.entries(NAMES).filter(([key]) => facets[key].length || params[key])
        .map(([key, label]) => pick(key, label, facets[key].map((f) => [f.value, `${f.value} (${f.games})`]))),
      pick("players", "Players", [["1", "1"], ["2", "2"], ["2+", "2 or more"], ["3+", "3 or more"], ["4+", "4 or more"]]),
      pick("played", "Play history", [["yes", "Played"], ["no", "Never played"]]),
      el("div", { class: "field" },
        check("Favorites only", params.favorites, (e) => change({ favorites: e.target.checked ? 1 : "" })),
        state.edit && check("Hidden games only", params.hidden, (e) => change({ hidden: e.target.checked ? 1 : "" }))));
  };
  const details = el("details", { class: "filters", ontoggle: () => details.open && fill() },
    el("summary", {}, used.length ? `Filters (${used.length} in use)` : "Filters"), box,
    used.length > 0 && el("div", { class: "bar" },
      button("Remove the filters", () => change(Object.fromEntries(used.map((k) => [k, ""]))))));
  details.open = used.length > 0;
  return details;
}

function pager(params, data, change) {
  const { total, offset, limit } = data.page;
  if (total <= limit) return null;
  const pages = Math.ceil(total / limit);
  const at = Math.floor(offset / limit);
  return el("div", { class: "bar" },
    button("Previous", () => change({ offset: Math.max(0, offset - limit) }), { disabled: offset === 0 }),
    el("span", {}, `${offset + 1}–${Math.min(offset + limit, total)} of ${total}`),
    button("Next", () => change({ offset: offset + limit }), { disabled: offset + limit >= total }),
    field("Page", el("select", { onchange: (e) => change({ offset: e.target.value * limit }) },
      Array.from({ length: pages }, (_, i) => option(i, i + 1, i === at)))),
    data.letters.length > 1 && field("Letter", el("select", { onchange: (e) => change({ offset: e.target.value }) },
      data.letters.map((l, i) => option(l.offset, l.letter,
        l.offset <= offset && !(data.letters[i + 1] && data.letters[i + 1].offset <= offset))))));
}

/** The entries of a list in view `name`; details, gallery and carousel have
    one selected. */
function entries(name, rows, { params, offset, total }) {
  const selects = ["details", "gallery", "carousel"].includes(name);
  const info = el("div", { class: "info", "aria-live": "polite" });
  const items = rows.map((row, i) => el("button", { type: "button", class: "entry",
    disabled: row.missing, onclick: () => (selects && !row.isFolder && at !== i ? select(i, true) : openRow(row, params)) },
  art(row.image, row.isFolder ? "/" : row.name),
  el("span", { class: "name" }, `${row.favorite ? "♥ " : ""}${row.name}`,
    el("small", {}, row.isFolder ? (row.missing ? "Not available" : "Folder")
      : [params.system === row.system ? "" : systemName(row.system), row.year, name === "list" && row.genre, row.hidden && "hidden"]
        .filter(Boolean).join(" · ")))));
  const list = el("ul", { class: "games" }, items.map((item) => el("li", {}, item)));
  let at = -1;

  const page = (by) => {
    const next = offset + by * LIMIT;
    if (next >= 0 && next < total) {
      fromEnd = by < 0;
      go("list", { ...params, offset: next || "" });
    }
  };
  const select = async (i, focus) => {
    if (i < 0) return page(-1);
    if (i >= rows.length) return page(1);
    if (at >= 0) items[at].removeAttribute("aria-current");
    at = i;
    items[i].setAttribute("aria-current", "true");
    if (focus) items[i].focus({ preventScroll: true });
    const item = items[i].parentNode;
    // (inside the list only: the page stays where it is)
    if (name === "carousel") list.scrollLeft = item.offsetLeft - (list.clientWidth - item.offsetWidth) / 2;
    else if (focus) item.scrollIntoView({ block: "nearest" });
    const row = rows[i];
    if (name === "carousel") return;
    info.replaceChildren(...rowInfo(row, null, params));
    if (row.isFolder) return;
    // (only the one selected is read; a faster choice drops it)
    const game = await get(gameUrl(row)).catch(() => null);
    if (game && at === i) info.replaceChildren(...rowInfo(row, game, params));
  };

  onKey = (key) => {
    if (selects) {
      const step = { ArrowLeft: -1, ArrowRight: 1, ...(name === "details" && { ArrowUp: -1, ArrowDown: 1 }) }[key];
      if (step) select(at + step, name !== "gallery");
      return Boolean(step);
    }
    const now = items.indexOf(document.activeElement);
    if (now < 0) return false;
    const top = items[0].getBoundingClientRect().top;
    const across = name === "grid" ? items.filter((b) => b.getBoundingClientRect().top === top).length : 1;
    const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -across, ArrowDown: across }[key];
    const next = step && items[now + step];
    if (next) next.focus();
    return Boolean(step);
  };

  if (selects) {
    const first = fromEnd ? rows.length - 1 : 0;
    fromEnd = false;
    setTimeout(() => select(first));
  }
  const steps = el("div", { class: "bar" },
    button("Previous game", () => select(at - 1)),
    button("Next game", () => select(at + 1)),
    name === "carousel" && button("Open", () => openRow(rows[at], params), { class: "main" }));
  if (name === "details") return [list, info];
  if (name === "gallery") return [steps, info];
  if (name === "carousel") return [list, steps];
  return [list];
}
let fromEnd = false;

function openRow(row, params) {
  if (!row.isFolder) location.hash = gameLink(row);
  else go("list", { system: row.opens || params.system, folder: row.id });
}

function rowInfo(row, game, params) {
  return [
    art(row.image, row.name),
    el("h2", {}, row.name),
    row.missing ? null : el("div", { class: "bar" },
      row.isFolder ? null : button("Play", () => play(game), { class: "main", disabled: !game }),
      button(row.isFolder ? "Open the folder" : "Game page", () => openRow(row, params))),
    game ? facts(game) : !row.isFolder && el("p", { class: "dim" }, "Reading..."),
    game && game.desc && el("p", { class: "desc" }, game.desc),
  ].filter(Boolean);
}

// A game ------------------------------------------------------------------------

const DATE = /^(\d{4})(\d\d)(\d\d)/;

function facts(game) {
  const date = (value) => {
    const m = DATE.exec(value || "");
    return m && m[1] > "1970" ? `${m[1]}-${m[2]}-${m[3]}` : "";
  };
  const known = (value) => (value && value !== "unknown" ? value : "");
  const time = Number(game.gametime) || 0;
  const list = [
    ["System", systemName(game.systemName)],
    ["Genre", known(game.genre)],
    ["Released", date(game.releasedate)],
    ["Developer", known(game.developer)],
    ["Publisher", known(game.publisher)],
    ["Players", game.players],
    ["Rating", Number(game.rating) > 0 ? `${Math.round(game.rating * 50) / 10} / 5` : ""],
    ["Region", game.region],
    ["Language", game.lang],
    ["Played", Number(game.playcount) > 0 ? `${game.playcount} times${date(game.lastplayed) && `, last on ${date(game.lastplayed)}`}` : "Never"],
    ["Time played", time >= 60 ? `${Math.floor(time / 3600)} h ${Math.floor(time / 60) % 60} min` : ""],
  ];
  return el("dl", { class: "facts" }, list.filter(([, v]) => v).map(([k, v]) => [el("dt", {}, k), el("dd", {}, v)]));
}

async function play(game) {
  if (await act(() => send("/launch", game.path))) {
    state.playing = true;
    location.hash = "#/playing";
    say(`Starting ${game.name}`, true);
  }
}

async function gamePage(params) {
  await allSystems();
  const row = { system: params.system, id: params.id };
  const url = gameUrl(row);
  const [game, collections, cores] = await Promise.all([
    get(url),
    state.edit ? get(`/web/collections?${query(row)}`) : [],
    state.edit ? get(`/web/cores?${query(row)}`) : { choices: [] },
  ]);
  const favorite = game.favorite === "true";
  const put = (collection, isIn, done) => act(async () => {
    await send("/web/collections/entry", { collection, ...row, in: isIn });
  }, done).then(show);
  const fresh = (media) => game[media] && `${game[media]}?${changed}`;
  const picture = ["image", "thumbnail", "boxart", "titleshot", "marquee"].find((m) => game[m]);
  const own = collections.filter((c) => !c.dynamic);
  return [
    el("div", { class: "crumbs" }, el("a", { href: "#/" }, "Library"), " / ",
      el("a", { href: `#/list?${query({ system: game.systemName })}` }, systemName(game.systemName))),
    el("div", { class: "game" },
      el("div", {}, art(fresh(picture), game.name),
        game.video && el("video", { src: fresh("video"), controls: true, preload: "none" })),
      el("div", {},
        el("h1", {}, game.name),
        el("div", { class: "bar" },
          button("Play", () => play(game), { class: "main" }),
          state.favorites && button(favorite ? "Remove from the favorites" : "Add to the favorites",
            () => put("favorites", !favorite, favorite ? "Removed from the favorites" : "Added to the favorites")),
          ["manual", "magazine", "map"].filter((m) => game[m])
            .map((m) => el("a", { href: fresh(m), target: "_blank", rel: "noopener" }, `Open the ${m}`))),
        facts(game),
        game.desc && el("p", { class: "desc" }, game.desc))),
    state.edit && [
      own.length > 0 && [el("h2", {}, "Collections"), el("div", { class: "bar" },
        own.map((c) => check(c.name, c.in, (e) => put(c.name, e.target.checked))))],
      state.home && [el("h2", {}, "Personal home"), homeAdder(game)],
      cores.choices.length > 0 && [el("h2", {}, "Core"), coreChoice(row, cores)],
      el("h2", {}, "Pictures and information"),
      el("div", { class: "bar" },
        button(`Scrape with ${state.scraperName}`, () => act(() => send("/web/scraper", row),
          "The scraper has started: its progress is on the TV and in Tools."), { disabled: state.scraped !== undefined })),
      uploader(url),
      el("details", { class: "filters" }, el("summary", {}, "Edit the information"), editor(url, game)),
    ],
  ];
}
/** Changes the pictures' addresses once one was uploaded. */
let changed = Date.now();

function coreChoice(row, cores) {
  return el("div", { class: "bar" }, field("Core version", el("select", { onchange: (e) => act(
    () => send("/web/cores", { ...row, core: e.target.value }), "Core version saved") },
  cores.choices.map((c) => option(c.id, c.name, c.id === cores.current)))));
}

function uploader(url) {
  const kinds = { image: "Image", thumbnail: "Box art", marquee: "Logo", titleshot: "Title screen", fanart: "Fan art", video: "Video", manual: "Manual" };
  const accepted = { video: ".mp4,.webm,.mkv,.avi", manual: ".pdf,.cbz" };
  const types = { mp4: "video/mp4", webm: "video/webm", mkv: "video/mkv", avi: "video/avi", pdf: "application/pdf", cbz: "application/cbz",
    png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif" };
  const kind = el("select", { onchange: () => file.setAttribute("accept", accepted[kind.value] || ".png,.jpg,.jpeg,.gif") },
    Object.entries(kinds).map(([v, l]) => option(v, l)));
  const file = el("input", { type: "file", accept: ".png,.jpg,.jpeg,.gif" });
  return el("form", { class: "bar", onsubmit: async (e) => {
    e.preventDefault();
    const chosen = file.files[0];
    if (!chosen) return say("Choose a file first.");
    const type = types[chosen.name.split(".").pop().toLowerCase()];
    if (!type || type.startsWith("image/") === (kind.value in accepted)) return say(`This file is not a ${kinds[kind.value].toLowerCase()}.`);
    if (type.startsWith("image/") && chosen.size > 16 << 20) return say("Pictures are limited to 16 MB.");
    say("Sending the file...");
    if (await act(() => call("POST", `${url}/media/${kind.value}`, chosen, type))) {
      changed = Date.now();
      await show();
      say("File saved", true);
    }
  } }, field("Send a file as", kind), field("File", file), el("button", { type: "submit" }, "Send"));
}

function editor(url, game) {
  const m = DATE.exec(game.releasedate || "");
  const FIELDS = [["name", "Name"], ["sortname", "Name for sorting"], ["genre", "Genre"], ["developer", "Developer"], ["publisher", "Publisher"],
    ["players", "Players"], ["region", "Region"], ["lang", "Language"]];
  const inputs = Object.fromEntries(FIELDS.map(([key]) => [key, el("input", { type: "text", value: game[key] || "" })]));
  const date = el("input", { type: "date", value: m && m[1] > "1970" ? `${m[1]}-${m[2]}-${m[3]}` : "" });
  const rating = el("input", { type: "number", min: 0, max: 5, step: 0.5, value: Math.round((game.rating || 0) * 10) / 2 });
  const desc = el("textarea", { value: game.desc || "" });
  const flags = { hidden: "Hide this game", kidgame: "For kids" };
  const boxes = Object.entries(flags).map(([key, label]) => [key, check(label, game[key] === "true")]);
  return el("form", { onsubmit: async (e) => {
    e.preventDefault();
    // only what was changed is sent
    const wanted = desc.value === desc.defaultText ? {} : { desc: desc.value };
    for (const [key] of FIELDS) wanted[key] = inputs[key].value.trim();
    for (const [key, box] of boxes) wanted[key] = String(box.firstChild.checked);
    if (date.value !== date.defaultDate) wanted.releasedate = date.value ? `${date.value.replaceAll("-", "")}T000000` : "not-a-date-time";
    if (rating.value !== rating.defaultRating) wanted.rating = String(Math.min(5, Math.max(0, rating.value)) / 5);
    const before = (key) => game[key] || (key in flags ? "false" : "");
    const changes = Object.fromEntries(Object.entries(wanted).filter(([key, value]) => value !== before(key)));
    if (changes.name === "") return say("A game needs a name.");
    if (Object.keys(changes).length === 0) return say("Nothing was changed.");
    if (await act(() => send(url, changes))) {
      await show();
      say("Information saved", true);
    }
  } },
  el("div", { class: "fields" },
    FIELDS.map(([key, label]) => field(label, inputs[key])),
    field("Release date", remember(date, "defaultDate")), field("Rating (0 to 5)", remember(rating, "defaultRating")),
    field("Description", remember(desc, "defaultText"), true), boxes.map(([, box]) => box)),
  el("div", { class: "bar" }, el("button", { type: "submit", class: "main" }, "Save")));
}

function remember(input, name) {
  input[name] = input.value;
  return input;
}

// Collections -------------------------------------------------------------------------

async function collectionsPage() {
  const list = await get("/web/collections");
  const name = el("input", { type: "text", maxlength: 100, required: true, "aria-label": "Name of the collection", placeholder: "Name of the collection" });
  return [
    el("h1", {}, "Collections"),
    list.length === 0 && el("p", { class: "dim" }, "No custom collection yet. Create one, then add games to it from their pages."),
    el("ul", { class: "rows" }, list.map((c) => el("li", { class: "row" },
      el("a", { class: "name", href: `#/list?${query({ system: c.name })}` }, c.name),
      c.dynamic && el("span", { class: "dim" }, "filled by a filter"),
      state.edit && state.destructive && button("Delete", async () => {
        if (confirm(`Delete the collection "${c.name}"? Its games are kept.`)
          && await act(() => send("/web/collections/delete", c.name), "Collection deleted")) {
          systems = null;
          show();
        }
      })))),
    state.edit && el("form", { class: "bar", onsubmit: async (e) => {
      e.preventDefault();
      const made = await act(() => send("/web/collections", name.value));
      if (made) {
        systems = null;
        await show();
        say(`${made.name} created`, true);
      }
    } }, name, el("button", { type: "submit" }, "Create a collection")),
  ];
}

// The personal home ---------------------------------------------------------------------

const folderNames = (folders, before = "") => folders.flatMap((f) => [
  [f, before + f.name],
  ...folderNames(f.items.filter((i) => i.folder).map((i) => i.folder), `${before}${f.name} / `),
]);

const saveHome = (home) => send("/web/home", { revision: home.revision, rows: home.rows, folders: home.folders });

/** Adds a game to a personal folder. */
function homeAdder(game) {
  const box = el("div", { class: "bar" });
  const fill = async () => {
    const home = await act(() => get("/web/home"));
    if (!home) return;
    const all = folderNames(home.folders);
    if (all.length === 0) {
      box.replaceChildren(el("a", { href: "#/home" }, "Make a personal folder first"));
      return;
    }
    const choice = el("select", {}, all.map(([, name], i) => option(i, name)));
    box.replaceChildren(field("Folder", choice), button("Add to the folder", async () => {
      const folder = all[choice.value][0];
      if (folder.items.some((i) => i.kind === "game" && i.path === game.path)) return say("This folder already has it.");
      folder.items.push({ kind: "game", system: game.systemName, path: game.path, label: game.name });
      await act(() => saveHome(home), `Added to ${folder.name}`);
      fill();
    }));
  };
  fill();
  return box;
}

async function homePage() {
  const home = await get("/web/home");
  if (!home.enabled) {
    return [el("h1", {}, "Personal home"),
      el("p", {}, "Turn on PERSONAL HOME in GAME COLLECTION SETTINGS, on the TV, to order the systems and make your own folders.")];
  }
  const box = el("div", {});
  let dragged = null;

  const move = (list, from, to) => {
    if (to < 0 || to >= list.length) return;
    list.splice(to, 0, ...list.splice(from, 1));
    draw();
  };
  /** A row of `list`: by drag and drop, or its buttons. */
  const row = (list, i, name, off, ...more) => el("div", {
    class: off ? "row off" : "row", draggable: true,
    ondragstart: (e) => { dragged = { list, i }; e.dataTransfer.effectAllowed = "move"; e.stopPropagation(); },
    ondragover: (e) => {
      if (dragged && dragged.list === list) { e.preventDefault(); e.currentTarget.classList.add("over"); }
    },
    ondragleave: (e) => e.currentTarget.classList.remove("over"),
    ondrop: (e) => { e.preventDefault(); if (dragged && dragged.list === list) move(list, dragged.i, i); dragged = null; },
  }, el("span", { class: "name" }, name),
  button("↑", () => move(list, i, i - 1), { "aria-label": `Move ${name} up`, disabled: i === 0 }),
  button("↓", () => move(list, i, i + 1), { "aria-label": `Move ${name} down`, disabled: i === list.length - 1 }), more);

  const newFolder = (add, taken) => button("New folder", () => {
    const name = (prompt("Name of the folder") || "").trim();
    if (!name) return;
    if (taken(name)) return say("This name is already used.");
    add({ name, items: [] });
    draw();
  });
  const rename = (folder, taken, then) => button("Rename", () => {
    const name = (prompt("New name of the folder", folder.name) || "").trim();
    if (!name || name === folder.name) return;
    if (taken(name)) return say("This name is already used.");
    if (then) then(name);
    folder.name = name;
    draw();
  });
  const remove = (name, then) => button("Remove", () => {
    if (confirm(`Remove "${name}" from the home? No game is deleted.`)) { then(); draw(); }
  });

  const items = (folder, depth) => {
    const inside = (name) => folder.items.some((i) => i.folder && i.folder.name === name);
    return el("ul", { class: "rows" }, folder.items.map((item, i) => {
      const take = () => folder.items.splice(i, 1);
      if (item.folder) {
        return el("li", {}, row(folder.items, i, `[${item.folder.name}]`, false,
          rename(item.folder, inside), remove(item.folder.name, take)), items(item.folder, depth + 1));
      }
      const others = folderNames(home.folders).filter(([f]) => f !== folder);
      return el("li", {}, row(folder.items, i, item.label, false,
        others.length > 0 && el("select", { "aria-label": `Move ${item.label} to a folder`, onchange: (e) => {
          others[e.target.value][0].items.push(...take());
          draw();
        } }, option("", "Move to...", true), others.map(([, name], n) => option(n, name))),
        remove(item.label, take)));
    }), depth < 3 && el("li", {}, newFolder((f) => folder.items.push({ folder: f }), inside)));
  };

  const taken = (name) => home.rows.some((r) => r.system === name || r.name === name);
  function draw() {
    box.replaceChildren(
      el("h2", {}, "Systems and folders, in order"),
      el("ul", { class: "rows" }, home.rows.map((r, i) => {
        const folder = home.folders.find((f) => f.name === r.system);
        return el("li", {}, row(home.rows, i, folder ? `[${folder.name}]` : r.name, r.hidden,
          button(r.hidden ? "Show" : "Hide", () => { r.hidden = !r.hidden; draw(); }),
          folder && [rename(folder, taken, (name) => { r.system = name; r.name = name; }),
            remove(folder.name, () => { home.rows.splice(i, 1); home.folders.splice(home.folders.indexOf(folder), 1); })]),
        folder && items(folder, 1));
      })),
      el("div", { class: "bar" },
        newFolder((f) => { home.folders.push(f); home.rows.push({ system: f.name, name: f.name, hidden: false }); }, taken),
        button("Save", async () => {
          if (await act(() => saveHome(home))) {
            systems = null;
            await show();
            say("Home saved", true);
          }
        }, { class: "main" })));
  }
  draw();
  return [el("h1", {}, "Personal home"),
    el("p", { class: "dim" }, "Drag the rows or use the arrows. Nothing changes until you save. Games are added from their pages."), box];
}

// What is playing -------------------------------------------------------------------------

async function playingPage() {
  const gameBox = el("div", {}, el("p", { class: "dim" }, "Reading..."));
  const musicBox = el("div", {});
  let shown = "";
  every(5000, async () => {
    const answer = await get("/runningGame").catch((error) => say(error.message));
    if (!answer) return;
    const playing = Boolean(answer.id);
    const [states, medals, summary, music] = await Promise.all([
      playing ? get("/runningGame/savestates") : [],
      playing ? get("/runningGame/achievements") : [],
      playing ? get("/runningGame/achievements/summary") : "",
      get("/music").catch(() => null),
    ]);
    // (drawn again only when something changed: the focus stays)
    const now = JSON.stringify([answer, states, medals, summary, music && { ...music, position: 0 }]);
    if (now === shown) return;
    shown = now;
    gameBox.replaceChildren(...(playing ? runningGame(answer, states, medals, summary) : [el("p", {}, "No game is running.")]).flat().filter(Boolean));
    musicBox.replaceChildren(...(music && music.enabled ? musicPlayer(music) : []));
  });
  return [el("h1", {}, "Playing"), gameBox, musicBox];
}

function runningGame(game, states, medals, summary) {
  return [
    el("div", { class: "card" }, el("h2", {}, game.name), facts(game),
      button("Stop the game", () => {
        if (confirm(`Stop ${game.name}? What was not saved is lost.`)) act(() => get("/emukill"), "The game is being stopped");
      })),
    states.length > 0 && [el("h2", {}, "Save states"), el("ul", { class: "rows" }, states.map((s) => el("li", { class: "row" },
      el("span", { class: "name" }, s.title, el("small", {}, s.subtitle)),
      button("Load", () => {
        if (confirm(`Start the game again from ${s.title}?`)) act(() => send("/runningGame/savestates/load", String(s.id)), "Loading the state");
      }))))],
    medals.length > 0 && [el("h2", {}, `Achievements ${summary}`), el("ul", { class: "rows" }, medals.map((a) => el("li", { class: "row" },
      el("span", { class: "name" }, a.title, el("small", {}, a.subtitle)))))],
  ];
}

function musicPlayer(music) {
  const press = (name) => () => act(() => call("POST", `/music/${name}`));
  return [el("h2", {}, "Music"), el("div", { class: "card" },
    el("strong", {}, music.title || "Nothing is playing"),
    el("div", { class: "dim" }, [music.artist, music.album, music.sourceName].filter(Boolean).join(" · ")),
    el("div", { class: "bar" },
      button("Previous", press("previous")),
      button(music.playing && !music.paused ? "Pause" : "Play", press("toggle"), { class: "main" }),
      button("Next", press("next")),
      field("Volume", el("input", { type: "range", min: 0, max: 100, step: 5, value: music.volume,
        onchange: (e) => act(() => send("/music/volume", e.target.value)) }))))];
}

// The remote control ---------------------------------------------------------------------

function remotePage() {
  const KEYS = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Enter: "a", Backspace: "b", Escape: "b",
    x: "x", y: "y", s: "start", c: "select", PageUp: "pageup", PageDown: "pagedown" };
  const press = (name) => act(() => send("/input", name));
  const key = (label, name, spoken) => (label ? button(label, () => press(name), { "aria-label": spoken || label }) : el("span"));
  onKey = (pressed) => {
    // (a button of the page that has the focus keeps its Enter)
    if (pressed === "Enter" && document.activeElement !== main && document.activeElement !== document.body) return false;
    if (!KEYS[pressed]) return false;
    press(KEYS[pressed]);
    return true;
  };
  const message = el("input", { type: "text", required: true, "aria-label": "Message", placeholder: "Message to show on the TV", class: "grow" });
  return [
    el("h1", {}, "Remote control"),
    el("p", { class: "dim" }, "These buttons drive the screen of the TV. On a keyboard: the arrows, Enter (A), Backspace (B), X, Y, S (Start), C (Select), Page Up and Page Down."),
    el("div", { class: "remote" },
      el("div", { class: "pad" }, key(), key("▲", "up", "Up"), key(), key("◀", "left", "Left"), key("A", "a"), key("▶", "right", "Right"),
        key(), key("▼", "down", "Down"), key()),
      el("div", { class: "pad" }, key("B", "b"), key("X", "x"), key("Y", "y"), key("Select", "select"), key(), key("Start", "start"), key("Page −", "pageup", "Page up"), key(), key("Page +", "pagedown", "Page down"))),
    el("div", { class: "bar" },
      button("Start the screensaver", () => act(() => call("POST", "/web/screensaver"), "Screensaver started"))),
    el("form", { class: "bar", onsubmit: async (e) => {
      e.preventDefault();
      if (await act(() => send("/notify", message.value), "Message shown")) message.value = "";
    } }, message, el("button", { type: "submit" }, "Show")),
  ];
}

// Tools ------------------------------------------------------------------------------------

async function toolsPage() {
  // (they work during a game too)
  const list = state.playing ? [] : (await allSystems()).filter((s) => s.collection !== "true" && s.gamesystem === "true" && s.groupsystem !== "true");
  const ask = (text, url, done) => () => confirm(text) && act(() => get(url), done);
  const crt = document.body.classList.contains("crt");
  return [
    el("h1", {}, "Tools"),
    !state.playing && state.edit && [el("h2", {}, "Scraper"), scraper(list)],
    !state.playing && [el("h2", {}, "Game lists"),
      el("p", { class: "dim" }, "Looks for added and removed games on the storage."),
      button("Read the game lists again", async () => {
        await act(() => get("/reloadgames"), "Reading the game lists again");
        systems = null;
      })],
    el("h2", {}, "MiSTerStation"),
    el("div", { class: "bar" },
      button("Stop the running game", ask("Stop the running game? What was not saved is lost.", "/emukill", "The game is being stopped")),
      button("Open the quit menu on the TV", () => act(() => get("/quit?confirm=menu"), "Menu opened")),
      state.destructive && [
        button("Quit", ask("Quit MiSTerStation? This page stops working until it starts again.", "/quit", "Quitting")),
        button("Restart the device", ask("Restart the device?", "/restart", "Restarting"))]),
    !state.destructive && el("p", { class: "dim" }, "Quitting, restarting and deleting are off: ALLOW DESTRUCTIVE WEB API REQUESTS turns them on, in the settings on the TV."),
    el("h2", {}, "This browser"),
    el("div", { class: "bar" },
      check("Scanlines on the pictures", crt, (e) => {
        document.body.classList.toggle("crt", e.target.checked);
        store("crt", e.target.checked ? "1" : "0");
      }),
      button("Sign out", async () => {
        if (await act(() => call("POST", "/web/logout"))) location.reload();
      })),
    el("p", { class: "dim" }, `Version ${state.version || ""}`),
  ];
}

function scraper(list) {
  const progress = el("p", { role: "status" });
  const stop = button("Stop the scraper", () => act(() => call("POST", "/web/scraper/stop"), "The scraper stops after the current games"));
  const system = el("select", {}, option("", "Every system"), list.map((s) => option(s.name, s.fullname)));
  const missing = check("Only the games missing a picture or a video", true);
  const start = el("button", { type: "submit" }, "Start the scraper");
  const refresh = async () => {
    state = await get("/web/state").catch(() => state);
    const runs = state.scraped !== undefined;
    progress.textContent = runs ? `${state.scraped} of ${state.toScrape} games` : "";
    stop.hidden = !runs;
    start.disabled = runs;
  };
  every(4000, refresh);
  return el("form", { class: "card", onsubmit: async (e) => {
    e.preventDefault();
    const names = system.value ? [system.value] : list.map((s) => s.name);
    const answer = await act(() => send("/web/scraper", { systems: names, missing: missing.firstChild.checked }));
    if (!answer) return;
    say(answer.games ? `Scraping ${answer.games} ${answer.games === 1 ? "game" : "games"}` : "No game needs it.", true);
    refresh();
  } },
  el("p", { class: "dim" }, `With ${state.scraperName}, and the scraper's settings of the TV. It needs a network.`),
  el("div", { class: "bar" }, field("System", system), missing),
  progress, el("div", { class: "bar" }, start, stop));
}

// Pages -------------------------------------------------------------------------------------

const PAGES = { "": libraryPage, list: listPage, game: gamePage, collections: collectionsPage, home: homePage,
  playing: playingPage, remote: remotePage, tools: toolsPage };

async function show() {
  const here = ++visit;
  clearTimeout(timer);
  onKey = null;
  const [name, search] = location.hash.replace(/^#\/?/, "").split("?");
  const params = Object.fromEntries(new URLSearchParams(search || ""));
  const page = name in PAGES ? name : "";
  const section = page === "list" && params.system || page === "game" || page === "home" ? "" : page;
  for (const link of document.querySelectorAll("nav a")) {
    const to = link.getAttribute("href").replace(/^#\/|\?$/g, "");
    if (to === section) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  main.setAttribute("aria-busy", "true");
  let content;
  try {
    state = await get("/web/state");
    if (here !== visit) return;
    content = await PAGES[page](params);
    if (statusLine.className !== "good") say("");
  } catch (error) {
    if (!(error instanceof Refused)) console.error(error);
    if (here !== visit) return;
    say(error.message);
    content = [el("p", {}, error.status === 503 ? el("a", { href: "#/playing" }, "See what is playing")
      : button("Try again", show))];
  }
  if (here !== visit) return;
  main.removeAttribute("aria-busy");
  main.replaceChildren(...content.flat(Infinity).filter(Boolean));
  const title = main.querySelector("h1");
  document.title = title ? `${title.textContent} - MiSTerStation` : "MiSTerStation";
}

window.addEventListener("hashchange", () => {
  show().then(() => {
    window.scrollTo(0, 0);
    main.focus({ preventScroll: true });
  });
});

document.addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.altKey || e.metaKey || !onKey || /^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName)) return;
  if (onKey(e.key)) e.preventDefault();
});

document.querySelector(".skip").addEventListener("click", (e) => {
  e.preventDefault();
  main.focus();
});

// the token of /?token=... does not stay in the address
if (location.search) history.replaceState(null, "", location.pathname + location.hash);
document.body.classList.toggle("crt", stored("crt", "0") === "1");
show();
