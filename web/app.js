/* Cloud Brain : l'interface, sur le PC et dans l'app Android.
   Hors ligne, elle s'affiche depuis le cache local (IndexedDB) ; l'ajout et l'IA ont besoin du PC. */
"use strict";

const native = window.BrainNative || null; // pont fourni par l'app Android
const IS_PC = !native && ["127.0.0.1", "localhost"].includes(location.hostname);
const SERVED = !native && location.protocol.startsWith("http");

/* ------------------------------------------------ outils */
const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const nrm = (s) => String(s ?? "").toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
const plural = (n, one, many) => `${n} ${n > 1 ? many || one + "s" : one}`;
const ymd = (ts) => { const d = new Date(ts * 1000); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`; };
const day = (d, long) => new Date(d + "T12:00").toLocaleDateString("fr-FR", { day: "numeric", month: long ? "long" : "short" });
const dur = (s) => s ? `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, "0")}` : "";
const short = (s, n = 46) => { s = String(s ?? ""); return s.length > n ? s.slice(0, Math.max(s.lastIndexOf(" ", n), n - 12)).replace(/[\s,:;.'«]+$/, "") + "…" : s; };
const andList = (a) => a.length < 2 ? a.join("") : a.slice(0, -1).join(", ") + " et " + a[a.length - 1];
const clamp = (x, a, b) => Math.max(a, Math.min(b, x));
const fmt = (n) => Number(n).toLocaleString("fr-FR");
const ico = (n) => `<svg class="i" aria-hidden="true"><use href="#i-${n}"/></svg>`;
function size(b) {
  if (!b) return "0 Mo";
  if (b < 1e6) return `${Math.max(1, Math.round(b / 1e3))} ko`;
  if (b < 1e9) return `${(b / 1e6).toFixed(b < 1e7 ? 1 : 0).replace(".", ",")} Mo`;
  return `${(b / 1e9).toFixed(1).replace(".", ",")} Go`;
}
function ago(iso) {
  const t = Date.parse(iso); if (!t) return "";
  const d = (Date.now() - t) / 864e5;
  if (d < 1) return "aujourd'hui"; if (d < 2) return "hier"; if (d < 31) return `il y a ${Math.round(d)} jours`;
  if (d < 365) return `il y a ${Math.round(d / 30.4)} mois`;
  return `il y a ${plural(Math.round(d / 365), "an")}`;
}
/** Le message du bas. En « popover » : il passe devant une fiche ou les réglages ouverts, qui le cachaient. */
function toast(m) {
  const t = $("#toast"); t.textContent = m; clearTimeout(toast.t);
  if (t.showPopover) { if (t.matches(":popover-open")) t.hidePopover(); t.showPopover(); t.offsetWidth; }
  t.classList.add("on");
  toast.t = setTimeout(() => { t.classList.remove("on"); toast.t = setTimeout(() => { if (t.hidePopover && t.matches(":popover-open")) t.hidePopover(); }, 250); }, 3600);
}
/** Le bouton confirme lui-même : il passe au vert avec une coche, puis redevient normal. */
function copied(btn) {
  if (!btn?.isConnected) return;
  if (!btn.classList.contains("copied")) { btn.dataset.was = btn.innerHTML; btn.style.minWidth = btn.offsetWidth + "px"; }
  btn.classList.remove("copied"); btn.offsetWidth; // relance l'animation si on reclique
  btn.classList.add("copied"); btn.innerHTML = `${ico("check")}<span>Copié</span>`;
  clearTimeout(btn.t);
  btn.t = setTimeout(() => { btn.classList.remove("copied"); btn.innerHTML = btn.dataset.was; btn.style.minWidth = ""; delete btn.dataset.was; }, 1800);
}
async function writeClip(text) {
  if (native?.copy) return native.copy(text);
  try { await navigator.clipboard.writeText(text); } catch {
    // refusé ou indisponible : l'ancienne méthode, depuis la fenêtre ouverte (une fiche bloque le reste de la page)
    const a = document.createElement("textarea"); a.value = text; a.style.cssText = "position:fixed;opacity:0";
    (document.querySelector("dialog[open]") || document.body).append(a); a.select();
    const ok = document.execCommand("copy"); a.remove();
    if (!ok) throw new Error("copie refusée");
  }
}
async function copy(text, msg = "Copié", btn) {
  try { await writeClip(text); copied(btn); toast(msg); } catch { toast("Copie impossible ici"); }
}
function openExternal(url) {
  if (!/^https?:\/\//.test(url)) return;
  if (native) return native.openExternal(url);
  if (IS_PC) return api("/api/open", { method: "POST", body: { url } }).catch(() => window.open(url, "_blank", "noopener"));
  window.open(url, "_blank", "noopener");
}

/* ------------------------------------------------ connexion au PC */
const CFG = { url: "", token: "" };
function loadConfig() {
  if (native) { try { Object.assign(CFG, JSON.parse(native.getConfig())); } catch {} return; }
  CFG.url = SERVED ? location.origin : "";
  CFG.token = localStorage.getItem("brain.token") || "";
  const p = new URLSearchParams(location.search), t = p.get("token");
  if (t) { CFG.token = t; localStorage.setItem("brain.token", t); p.delete("token"); history.replaceState(null, "", location.pathname + (p.size ? "?" + p : "") + location.hash); }
}
function saveConfig(url, token) {
  url = url.trim().replace(/\/+$/, ""); if (url && !/^https?:\/\//.test(url)) url = "http://" + url;
  token = token.trim();
  if (native) { native.saveConfig(url, token); CFG.url = url; } else localStorage.setItem("brain.token", token);
  CFG.token = token;
}
async function api(path, opts = {}, cfg = CFG) {
  if (!cfg.url) throw Object.assign(new Error("Adresse du PC non configurée"), { status: 0 });
  const ctrl = new AbortController(), timer = setTimeout(() => ctrl.abort(), opts.timeout || 15000);
  try {
    const res = await fetch(cfg.url + path, {
      method: opts.method || "GET", signal: opts.signal || ctrl.signal,
      headers: { "Content-Type": "application/json", "X-Brain-Token": cfg.token || "" },
      body: opts.body === undefined ? undefined : JSON.stringify(opts.body),
    });
    if (opts.raw && res.ok) return res;
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw Object.assign(new Error(data.detail || `Erreur ${res.status}`), { status: res.status });
    return data;
  } catch (e) {
    if (e.name === "AbortError" || e instanceof TypeError) throw Object.assign(new Error("PC injoignable"), { status: 0 });
    throw e;
  } finally { clearTimeout(timer); }
}
const fileURL = (kind, id) => `${CFG.url}/api/${kind}/${id}?token=${encodeURIComponent(CFG.token)}`;

/* ------------------------------------------------ cache local : la bibliothèque reste lisible hors ligne */
const idb = (() => {
  let dbp;
  const open = () => dbp ||= new Promise((ok, ko) => {
    const r = indexedDB.open("cloudbrain-v2", 1);
    r.onupgradeneeded = () => { r.result.createObjectStore("items", { keyPath: "id" }); r.result.createObjectStore("kv"); };
    r.onsuccess = () => ok(r.result); r.onerror = () => ko(r.error);
  });
  const tx = async (store, mode, fn) => {
    const db = await open();
    return new Promise((ok, ko) => { const t = db.transaction(store, mode), out = fn(t.objectStore(store)); t.oncomplete = () => ok(out && "result" in out ? out.result : undefined); t.onerror = () => ko(t.error); });
  };
  return {
    all: () => tx("items", "readonly", (s) => s.getAll()),
    put: (items) => tx("items", "readwrite", (s) => items.forEach((i) => s.put(i))),
    del: (ids) => tx("items", "readwrite", (s) => ids.forEach((id) => s.delete(id))),
    clear: () => tx("items", "readwrite", (s) => s.clear()),
    get: (k) => tx("kv", "readonly", (s) => s.get(k)),
    set: (k, v) => tx("kv", "readwrite", (s) => s.put(v, k)),
  };
})();

/* ------------------------------------------------ données */
const D = { items: new Map(), tax: { families: [], topics: [], ideas: [] }, edges: [], tv: "", box: null, xv: "", online: null, err: null };
const OTHER = { id: "_autres", name: "Autres", c: "#9b9da3", lead: "", keep: [], todo: [], doubt: [], fam: null, at: 0 };
/* Trois rayons : le travail, le perso (des conseils pour soi) et les edits (des vidéos à regarder, sans fiche).
   K et KT : les vidéos et les sujets sans les edits, pour la carte et le chat. */
const SPACES = [["travail", "Travail"], ["perso", "Perso"], ["edit", "Edit"]];
let K = [], KT = [];
let V = [], by = new Map(), T = [], topic = new Map(), U = [], uniOf = new Map(), C = [], concept = new Map(), E = [], P = [];
const KIND = { conseils: "Liste de conseils", outils: "Présentation d'outils", methodes: "Méthode pas à pas" };
const MARKS = [["a_tester", "À tester"], ["teste", "Testé"], ["pas_pour_moi", "Pas pour moi"]];
const list = (x) => Array.isArray(x) ? x : [];

function toV(i) {
  const a = i.analysis || {};
  return {
    id: i.id, t: a.titre || i.title || "Vidéo sans titre", au: i.author || "", ts: i.created_at || 0, d: ymd(i.created_at || 0),
    dur: i.duration || 0, img: i.thumb ? fileURL("thumb", i.id) : "", url: i.url, pl: i.platform || "la vidéo", k: i.format || "",
    s: list(i.topics).filter((x) => topic.has(x)), ideas: list(i.ideas), tools: list(i.tools),
    r: a.resume || "", p: list(a.points_cles).map(String), a: list(a.astuces).map((x) => [x.titre || "", x.detail || ""]),
    c: list(a.commandes).map((x) => [x.langage || "", x.code || "", x.explication || ""]),
    o: list(a.outils).map((x) => [x.nom || "", x.type || "", x.description || "", x.url || "", x.prix || ""]),
    w: a.application || "", v: list(a.a_verifier).map(String), tags: [...new Set([...list(a.tags), ...list(i.tags)].map(String))],
    sk: i.skill || "", skn: i.skill_name || "", ske: i.skill_error || "", skBusy: i.step === "Création du skill Claude",
    tr: i.transcript || "", mark: i.mark || null, note: i.user_note || "", nov: i.novelty || null, video: !!i.has_video, gone: !!i.gone,
    sp: i.space || a.rayon || "travail", mu: a.musique || "",
  };
}
function rebuild() {
  T = list(D.tax.topics).map((t) => ({ id: t.id, name: t.name, c: t.color || "#9b9da3", lead: t.lead || "", keep: list(t.synthesis?.keep), todo: list(t.synthesis?.todo), doubt: list(t.synthesis?.doubt), fam: t.family || null, at: t.synth_at || t.updated_at || 0 }));
  topic = new Map(T.map((t) => [t.id, t]));
  const items = [...D.items.values()];
  V = items.filter((i) => i.status === "done").map(toV).sort((a, b) => b.ts - a.ts);
  if (V.some((v) => !v.s.length)) { T.push(OTHER); topic.set(OTHER.id, OTHER); V.forEach((v) => { if (!v.s.length) v.s = [OTHER.id]; }); }
  T = T.filter((t) => V.some((v) => v.s.includes(t.id)));
  by = new Map(V.map((v) => [v.id, v]));
  U = list(D.tax.families).map((f) => ({ id: f.id, name: f.name, space: f.space || "travail", topics: T.filter((t) => t.fam === f.id).map((t) => t.id) })).filter((u) => u.topics.length || (u.space !== "travail" && V.length));
  const orphans = T.filter((t) => !U.some((u) => u.topics.includes(t.id)));
  if (orphans.length) U.push({ id: "_autres", name: "Autres", space: "travail", topics: orphans.map((t) => t.id) });
  uniOf = new Map(U.flatMap((u) => u.topics.map((t) => [t, u.id])));
  K = V.filter((v) => v.sp !== "edit"); KT = T.filter((t) => spaceOf(t.id) !== "edit");
  C = list(D.tax.ideas).map((c) => ({ id: c.id, name: c.name, alias: list(c.aliases), def: c.def || "", says: list(c.says).map(([x, ids]) => [x, list(ids).filter((id) => by.has(id))]), v: V.filter((v) => v.ideas.includes(c.id)).map((v) => v.id) })).filter((c) => c.v.length);
  concept = new Map(C.map((c) => [c.id, c]));
  E = list(D.edges).filter((e) => by.has(e[0]) && by.has(e[1]));
  P = items.filter((i) => i.status !== "done").sort((a, b) => (b.created_at || 0) - (a.created_at || 0));
  if (S.topic && !topic.has(S.topic)) S.topic = null;
  buildIndex();
  if (typeof mapStale === "function") mapStale();
  if (typeof toolsRebuild === "function") toolsRebuild();
}
const spaceOf = (topicId) => U.find((u) => u.id === uniOf.get(topicId))?.space || "travail";
const mainT = (v) => topic.get(v.s[0]) || OTHER;
const inTopic = (id) => V.filter((v) => v.s.includes(id)).sort((a, b) => (b.s[0] === id) - (a.s[0] === id) || b.ts - a.ts);
const ideasOf = (id) => C.filter((c) => c.v.includes(id));

/* ------------------------------------------------ synchronisation */
let syncing = false, pollTimer;
async function sync() {
  if (syncing) return; syncing = true;
  try {
    const key = CFG.url + "|" + CFG.token;
    if ((await idb.get("cfgKey")) !== key) { await idb.clear(); await idb.set("since", 0); await idb.set("tv", ""); await idb.set("xv", ""); await idb.set("cfgKey", key); D.items.clear(); D.tv = ""; D.xv = ""; }
    const since = (await idb.get("since")) || 0;
    if (D.online !== true) await api("/api/health", { timeout: 5000 }); // PC injoignable : on le sait en 5 s, pas en 30
    const res = await api(`/api/sync?since=${Math.max(0, since - 2)}&tv=${encodeURIComponent(D.tv)}&xv=${encodeURIComponent(D.xv)}`, { timeout: 30000 });
    const before = new Map(P.map((i) => [i.id, i.status]));
    if (res.items.length) { await idb.put(res.items); res.items.forEach((i) => D.items.set(i.id, i)); }
    if (res.deleted.length) { await idb.del(res.deleted); res.deleted.forEach((id) => D.items.delete(id)); }
    let changed = res.items.length || res.deleted.length;
    if (res.taxonomy && res.edges) { D.tax = res.taxonomy; D.edges = res.edges; D.tv = res.tv; await idb.set("tax", D.tax); await idb.set("edges", D.edges); await idb.set("tv", D.tv); changed = true; }
    if (res.toolbox) { D.box = res.toolbox; D.xv = res.xv; await idb.set("box", D.box); await idb.set("xv", D.xv); changed = true; }
    await idb.set("since", res.now);
    setOnline(true);
    if (changed) { refresh(); announce(before); }
  } catch (e) {
    setOnline(false, e);
  } finally { syncing = false; }
}
/** Une vidéo vient d'être analysée : on le dit, et on prévient si elle n'apporte rien de neuf. */
function announce(before) {
  for (const [id, st] of before) {
    const i = D.items.get(id); if (!i || i.status === st) continue;
    const v = by.get(id);
    if (i.status === "done" && v) {
      const o = v.nov && by.get(v.nov.id);
      if (v.sp === "edit") { toast(`Edit enregistré : «\u00a0${short(v.t, 60)}\u00a0»`); continue; }
      toast(o && v.nov.level === "same" ? `Rien de neuf : «\u00a0${short(v.t, 40)}\u00a0» reprend surtout «\u00a0${short(o.t, 40)}\u00a0»` : `Analysée : «\u00a0${short(v.t, 60)}\u00a0»`);
    } else if (i.status === "error") toast(`Échec de l'analyse : ${short(i.error || "erreur inconnue", 90)}`);
  }
}
function schedulePoll() {
  clearTimeout(pollTimer);
  const busy = P.some((i) => i.status === "queued" || i.status === "processing") || V.some((v) => v.skBusy) || (typeof toolsPending === "function" && toolsPending());
  pollTimer = setTimeout(async () => { if (!document.hidden) await sync(); schedulePoll(); }, busy ? 3000 : 20000);
}
function setOnline(ok, err) {
  const was = D.online; D.online = ok; D.err = ok ? null : err;
  const el = $("#conn"); if (el) el.outerHTML = connHTML();
  if (was === ok) return;
  if (S.view === "chat" && typeof chatRefresh === "function") chatRefresh();
  else if (S.view === "lib" && !V.length) libUpdate();
  else if (S.view === "map" && !V.length && M.on) { stopMap(); render(); }
}
/* Appareil encore sans fiches : on dit pourquoi, plutôt qu'un écran vide. */
/** L'adresse enregistrée est-elle une adresse Tailscale (100.64 à 100.127, nom court ou *.ts.net) ? */
const viaTailscale = () => /^https?:\/\/(100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.|[^.:/]+(:|\/|$)|[^/:]*\.ts\.net)/.test(CFG.url);
const noData = () => !IS_PC && !V.length && !P.length && D.online !== true;
function noPc(what) {
  if (D.online === null) return `<b>Connexion à ton PC…</b>${what} dès que ton téléphone l'a joint.`;
  if (D.err?.status === 401) return `<b>Ton PC refuse le jeton de ce téléphone</b>Corrige-le dans Réglages : le bon jeton s'affiche dans les réglages de Cloud Brain, sur ton PC.<div class="acts"><button class="btn main" data-settings>Réglages</button></div>`;
  return `<b>${CFG.url ? "Ton téléphone n'arrive pas à joindre ton PC" : "Ton téléphone n'est pas encore relié à ton PC"}</b>${what} dès qu'il le joint. Pour ça, Cloud Brain doit être ouvert sur le PC, ${viaTailscale() ? "et Tailscale allumé sur le PC et sur le téléphone" : "et ton téléphone sur le même Wi-Fi que lui (ou Tailscale allumé sur les deux)"}. Tes partages, eux, arrivent quand même au PC : ils passent par le relais.
    <div class="acts"><button class="btn main" data-resync>${ico("retry")}Réessayer</button><button class="btn" data-settings>Réglages</button></div>`;
}
function connHTML() {
  if (D.online !== false) return `<span id="conn" hidden></span>`;
  const t = !CFG.url ? "PC non relié" : D.err?.status === 401 ? "Jeton refusé" : "Hors ligne";
  return `<button id="conn" class="conn" data-settings title="Tes fiches restent consultables. L'ajout et le chat reviennent quand le PC est joignable.">${t}</button>`;
}
function refresh() {
  rebuild();
  if (S.view === "lib") libUpdate();
  else if (S.view === "tools" && typeof toolsUpdate === "function") toolsUpdate();
  else if (S.view === "chat" && typeof chatRefresh === "function") chatRefresh();
  else if (S.view === "map" && M.on && !M.nodes.length && V.length) { stopMap(); render(); } // carte ouverte avant l'arrivée des données
  if (dlg.open && curV) { const v = by.get(curV.id); if (v) paintDetail(v, false); else dlg.close(); }
  tryOpen();
}

/* ------------------------------------------------ recherche par mots-clés : tolère les fautes et les mots proches */
const STOP = new Set("le la les un une des de du d l et ou a au aux en dans sur pour par avec sans ce cet cette ces son sa ses leur que qui quoi dont est sont il elle on je tu ton ta tes mon ma mes vous nous se ne pas plus video videos truc sujet comment quel quelle quels quelles qu fait faire the of to and".split(" "));
const NEAR = [["hacker", "pirater", "piratage", "faille", "securite", "securiser", "attaque", "pentest", "vulnerabilite"], ["referencement", "seo", "google", "indexation", "bing"], ["arrondi", "radius", "coin"], ["couleur", "palette", "teinte"],
  ["vendre", "vente", "client", "commercial", "devis"], ["connexion", "authentification", "passkey", "login", "2fa"], ["animation", "animer", "anime", "mouvement", "gsap"], ["loi", "legal", "rgpd", "obligation", "juridique", "cgv"],
  ["bdd", "base", "database", "supabase", "neon"], ["cliche", "slop", "generique"], ["marque", "branding"], ["jeu", "game", "gamedev"], ["mobile", "expo", "smartphone", "telephone"]];
const stem = (w) => w.length > 4 ? w.replace(/(es|s|x|e)$/, "") : w;
const words = (s) => nrm(s).match(/[a-z0-9]+/g) || [];
const near = new Map(); NEAR.forEach((g) => { const k = g.map(stem); k.forEach((w) => near.set(w, k.filter((x) => x !== w))); });
let IDX = [], VOC = new Map();
function buildIndex() {
  IDX = V.map((v) => {
    const f = [[v.t, 8], [v.tags.join(" "), 5], [v.s.map((s) => (topic.get(s) || OTHER).name).join(" "), 4], [v.ideas.map((c) => concept.get(c)?.name || "").join(" "), 3],
      [[...v.o.map((o) => o[0]), ...v.tools.map((t) => t.name || "")].join(" "), 5], [v.au, 4], [v.mu, 5], [v.note, 4], [v.r, 3], [v.p.join(" "), 2], [v.a.flat().join(" "), 2],
      [v.o.map((o) => o[2]).join(" "), 1.5], [v.c.map((c) => c[1] + " " + c[2]).join(" "), 1.5], [v.w, 1], [v.sk, 1], [v.tr, 1]];
    const m = new Map(); f.forEach(([t, w]) => words(t).forEach((x) => { const k = stem(x); if ((m.get(k) || 0) < w) m.set(k, w); })); return m;
  });
  VOC = new Map(); IDX.forEach((m) => m.forEach((_, k) => VOC.set(k, (VOC.get(k) || 0) + 1)));
}
function closeTo(a, b, max) {
  if (Math.abs(a.length - b.length) > max) return false;
  let p = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) { const c = [i]; for (let j = 1; j <= b.length; j++) c[j] = Math.min(p[j] + 1, c[j - 1] + 1, p[j - 1] + (a[i - 1] !== b[j - 1])); p = c; }
  return p[b.length] <= max;
}
function search(q) {
  let w = words(q).filter((x) => !STOP.has(x)); if (!w.length) w = words(q);
  w = [...new Set(w.map(stem))]; if (!w.length || !V.length) return { hits: [], set: new Set() };
  const set = new Set(), score = V.map(() => [0, 0]);
  w.forEach((x) => {
    const hit = new Map();
    const add = (t, f) => VOC.forEach((_, k) => { const m = k === t ? 1 : t.length > 2 && k.startsWith(t) ? .8 : 0; if (m && (hit.get(k) || 0) < m * f) hit.set(k, m * f); });
    add(x, 1);
    if (!hit.size && x.length > 4) VOC.forEach((_, k) => { if (closeTo(x, k, x.length > 7 ? 2 : 1)) hit.set(k, .6); });
    (near.get(x) || near.get([...hit.keys()].find((k) => near.has(k))) || []).forEach((s) => add(s, .42));
    hit.forEach((_, k) => set.add(k));
    IDX.forEach((m, i) => { let b = 0; hit.forEach((f, k) => { if (m.has(k)) b = Math.max(b, f * m.get(k) * Math.log(1 + V.length / VOC.get(k))); }); if (b) { score[i][0] += b; score[i][1]++; } });
  });
  let r = score.map(([s, n], i) => [s * (n / w.length) ** 2, n, V[i]]).filter((x) => x[1] >= Math.ceil(w.length * .6)).sort((a, b) => b[0] - a[0]);
  if (r.length) r = r.filter((x) => x[0] >= r[0][0] * .16);
  return { hits: r.map((x) => x[2]), set };
}
const glow = (t, set) => String(t).split(/([\p{L}\p{N}]+)/u).map((x, i) => i % 2 && set.has(stem(nrm(x))) ? `<mark>${esc(x)}</mark>` : esc(x)).join("");
function why(v, set) {
  const src = [["", v.r], ...v.p.map((x) => ["", x]), ...v.a.map((x) => ["Astuce : ", x[0] + ". " + x[1]]), ...v.o.map((x) => ["Outil : ", x[0] + ", " + x[2]]), ...v.c.map((x) => ["Code : ", x[2]]), ["Ta note : ", v.note], ["", v.w], ["Dans le skill : ", v.sk ? parseSkill(v.sk).body : ""], ["Dit dans la vidéo : ", v.tr]];
  let best = [0, "", v.r];
  src.forEach(([l, t]) => { if (!t) return; const n = new Set(words(t).map(stem).filter((x) => set.has(x))).size; if (n > best[0]) best = [n, l, t]; });
  let t = best[2]; const at = t.split(/([\p{L}\p{N}]+)/u); let pos = 0;
  for (let i = 0; i < at.length; i++) { if (i % 2 && set.has(stem(nrm(at[i])))) break; pos += at[i].length; }
  if (t.length > 190) { const a = Math.max(0, pos - 60); t = (a ? "… " : "") + t.slice(a ? t.indexOf(" ", a) + 1 : 0, a + 170) + " …"; }
  return esc(best[1]) + glow(t, set);
}

/* ------------------------------------------------ cartes de vidéo */
const tcol = (v) => mainT(v).c;
function cover(v, badge) {
  const b = badge ? (v.mark === "a_tester" ? `<span class="badge">À tester</span>` : v.nov?.level === "same" ? `<span class="badge dim">Rien de neuf</span>` : "") + (v.dur ? `<span class="dur">${dur(v.dur)}</span>` : "") : "";
  return v.img ? `<span class="cv" style="--c:${tcol(v)}" data-t="${esc(short(v.t, 34))}"><img src="${v.img}" alt="" loading="lazy" decoding="async" draggable="false">${b}</span>`
    : `<span class="cv none" style="--c:${tcol(v)}"><span class="ttl">${esc(short(v.t, 34))}</span>${b}</span>`;
}
const card = (v) => `<button class="card${v.sp === "edit" ? " ed" : ""}" data-v="${v.id}">${cover(v, true)}<span class="ct">${esc(v.t)}</span><span class="cm">${v.sp === "edit" && v.mu ? esc(v.mu) : `${esc(v.au || v.pl)} · ${day(v.d)}`}</span></button>`;
const rf = (ids) => list(ids).filter((id) => by.has(id)).map((id) => { const v = by.get(id); return `<button class="rf" data-v="${id}" title="${esc(v.t)}" aria-label="${esc(v.t)}" style="background:${tcol(v)}">${v.img ? `<img src="${v.img}" alt="" loading="lazy">` : ""}</button>`; }).join("");
// une miniature qui ne charge plus (PC injoignable, lien mort) laisse place au titre sur fond coloré
document.addEventListener("error", (e) => {
  const im = e.target; if (im.tagName !== "IMG") return;
  const cv = im.closest(".cv");
  if (cv) { cv.classList.add("none"); const t = document.createElement("span"); t.className = "ttl"; t.textContent = cv.dataset.t || ""; im.replaceWith(t); } else im.remove();
}, true);

/* ------------------------------------------------ bibliothèque */
const S = { view: "lib", uni: "all", topic: null, q: "", full: false };
const done = new Set(JSON.parse(localStorage.getItem("brain.done") || "[]"));
const doneKey = (t, x) => t + ":" + nrm(x).slice(0, 80);
function libShell() {
  return `<div class="lib"><header class="head"><h1>Bibliothèque</h1>${connHTML()}
    <label class="search">${ico("find")}<input id="q" type="search" placeholder="Chercher par mots-clés" autocomplete="off" spellcheck="false" aria-label="Chercher dans la bibliothèque"><kbd>Ctrl K</kbd></label>
    <button class="btn main" data-add aria-label="Ajouter une vidéo">${ico("plus")}<span>Ajouter</span></button></header>
    <div class="topnav"><div class="uni" role="tablist" aria-label="Familles de sujets" id="uni"></div><div class="chips" id="chips" aria-label="Sujets"></div></div>
    <div id="lib-body"></div></div>`;
}
function libUpdate() {
  if (!$("#lib-body")) return;
  const keep = new Map($$(".row[data-k]").map((r) => [r.dataset.k, r.scrollLeft]));
  const unis = [{ id: "all", name: "Tout", n: V.length }, ...U.map((u) => ({ ...u, n: V.filter((v) => uniOf.get(v.s[0]) === u.id).length }))];
  if (S.uni !== "all" && !U.some((u) => u.id === S.uni)) S.uni = "all";
  $("#uni").innerHTML = U.length > 1 ? unis.map((u) => `<button role="tab" data-uni="${u.id}" aria-selected="${S.uni === u.id}">${esc(u.name)} <span class="n">${u.n}</span></button>`).join("") : "";
  const ts = T.filter((t) => S.uni === "all" || uniOf.get(t.id) === S.uni).sort((a, b) => inTopic(b.id).length - inTopic(a.id).length);
  $("#chips").innerHTML = ts.map((t) => `<button class="chip" data-topic="${t.id}" aria-pressed="${S.topic === t.id}"><i class="dot" style="--c:${t.c}"></i>${esc(t.name)} <span class="n">${inTopic(t.id).length}</span></button>`).join("");
  const q = S.q.trim();
  const fam = U.find((u) => u.id === S.uni);
  if (S.topic && spaceOf(S.topic) === "edit") { S.uni = uniOf.get(S.topic); S.topic = null; return libUpdate(); } // les edits n'ont qu'un sujet : leur mur
  $("#chips").hidden = fam?.space === "edit" || !ts.length;
  fitChips($("#chips"));
  $("#lib-body").innerHTML = q ? results(q) : S.topic ? topicView(topic.get(S.topic)) : fam?.space === "edit" ? editsWall() : fam && !fam.topics.length ? procHTML() + emptyPerso() : home(ts);
  $$(".row[data-k]").forEach((r) => { if (keep.has(r.dataset.k)) r.scrollLeft = keep.get(r.dataset.k); });
  arrows();
}
/** Une ligne de sujets qui déborde : ce qui ne tient pas passe derrière un bouton « + 3 », qui déplie tout. */
let chipsOpen = false;
function fitChips(el) {
  if (!el || el.hidden) return;
  $$(".chip.more", el).forEach((b) => b.replaceWith());
  const all = $$(".chip", el); all.forEach((c) => (c.hidden = false));
  if (!all.length) return;
  const line = all[0].offsetTop, over = () => el.lastElementChild.offsetTop > line;
  if (!over()) return; // tout tient sur une ligne
  const more = document.createElement("button");
  more.className = "chip more"; more.dataset.chips = ""; more.setAttribute("aria-expanded", chipsOpen);
  el.append(more);
  if (chipsOpen) { more.textContent = "Réduire"; return; }
  const on = all.find((c) => c.getAttribute("aria-pressed") === "true"); // le sujet ouvert reste toujours visible
  let n = 0;
  const name = () => { more.textContent = `+ ${n}`; more.setAttribute("aria-label", `Afficher ${plural(n, "autre", "autres")}`); };
  name();
  for (let i = all.length - 1; i >= 0 && over(); i--) if (all[i] !== on) { all[i].hidden = true; n++; name(); }
}
const fitAll = () => $$(".topnav .chips").forEach(fitChips);
function home(ts) {
  if (!V.length && !P.length) return procHTML() + (noData() ? `<div class="empty">${noPc("Ta bibliothèque s'affiche")}</div>` : queued().length ? "" : firstRun());
  const pool = V.filter((v) => S.uni === "all" || uniOf.get(v.s[0]) === S.uni);
  const tests = pool.filter((v) => v.mark === "a_tester");
  return procHTML() + (tests.length ? section(null, "À tester", tests, "test") : "") + section(null, "Ajoutées récemment", pool.slice(0, 10), "recent") + ts.map((t) => section(t, t.name, inTopic(t.id), t.id)).join("");
}
const editList = () => V.filter((v) => v.sp === "edit");
/** Le mur des edits : en grand, à la verticale, un clic lance la vidéo. */
function editsWall() {
  const e = editList();
  return procHTML() + (e.length ? `<div class="grid wall">${e.map(card).join("")}</div>`
    : `<div class="empty"><b>Aucun edit pour l'instant</b>Partage un edit depuis ton téléphone, comme d'habitude : Cloud Brain le reconnaît et garde la vidéo en pleine qualité, sans fiche à lire. S'il se trompe, ouvre la vidéo et change son rayon.</div>`);
}
const emptyPerso = () => `<div class="empty"><b>Rien dans ton développement personnel pour l'instant</b>Partage une vidéo de conseils pour toi (confiance, habitudes, état d'esprit…) : elle se range ici, à part de ton travail. Si Cloud Brain se trompe, ouvre la vidéo et change son rayon.</div>`;
function firstRun() {
  return `<div class="empty"><b>Ton cerveau est encore vide</b>Sur ton téléphone, ouvre une vidéo TikTok, Instagram ou YouTube, touche Partager puis Cloud Brain. Elle arrive ici, analysée et rangée dans un sujet.
    <div class="acts"><button class="btn main" data-add>${ico("plus")}Coller un lien</button>${IS_PC ? `<button class="btn" data-settings>${ico("phone")}Relier mon téléphone</button>` : ""}</div></div>`;
}
const queued = () => { try { return native ? JSON.parse(native.getQueue()) : []; } catch { return []; } };
function procHTML() {
  const q = queued();
  if (!P.length && !q.length) return "";
  const prow = (i) => {
    const err = i.status === "error", st = err ? i.error || "Échec" : i.status === "queued" ? i.step || "En attente" : i.step || "Analyse en cours";
    return `<div class="prow${err ? " err" : ""}">${i.thumb ? `<span class="cv"><img src="${fileURL("thumb", i.id)}" alt="" loading="lazy"></span>` : `<span class="cv ph">${ico("play")}</span>`}
      <span class="pt"><b>${esc(short(i.title || i.url, 90))}</b><small>${err ? "" : `<i class="spin" aria-hidden="true"></i>`}${esc(short(st, 170))}</small></span>
      ${err ? `<span class="pacts"><button class="btn sm" data-retry="${i.id}">${ico("retry")}Réessayer</button><button class="icon" data-del="${i.id}" aria-label="Supprimer">${ico("trash")}</button></span>` : ""}</div>`;
  };
  return `<section class="sec"><div class="sec-h"><h2>En cours</h2><span class="n">${P.length + q.length}</span></div><div class="proc">
    ${q.map((x) => `<div class="prow"><span class="cv ph">${ico("phone")}</span><span class="pt"><b>${esc(short(x, 90))}</b><small>Sur ton téléphone, part dès que le PC est joignable</small></span></div>`).join("")}${P.map(prow).join("")}</div></section>`;
}
function section(t, name, items, k) {
  return `<section class="sec"><div class="sec-h">${t ? `<i class="dot" style="--c:${t.c}"></i>` : ""}<h2>${esc(name)}</h2><span class="n">${items.length}</span>${t ? `<button class="all" data-topic="${t.id}">Tout voir${ico("go")}</button>` : ""}</div>
    <div class="rowwrap"><button class="arrow l" data-dir="-1" aria-label="Précédentes" hidden>${ico("back")}</button><div class="row" data-k="${esc(k)}">${items.map(card).join("")}</div><button class="arrow r" data-dir="1" aria-label="Suivantes" hidden>${ico("go")}</button></div></section>`;
}
function arrows() { $$(".row").forEach((r) => { const w = r.closest(".rowwrap"); if (!w) return; w.querySelector(".l").hidden = r.scrollLeft < 8; w.querySelector(".r").hidden = r.scrollLeft + r.clientWidth >= r.scrollWidth - 8; }); }
function topicView(t) {
  const vs = inTopic(t.id), lim = S.full ? 99 : 3, at = t.at ? ymd(t.at) : vs.map((v) => v.d).sort().pop();
  const col = (h, l, todo) => l.length ? `<div><h3>${h}</h3><ul class="${todo ? "todo" : ""}">${l.slice(0, lim).map(([x, s]) => todo
    ? `<li><label><input type="checkbox" data-done="${esc(doneKey(t.id, x))}" ${done.has(doneKey(t.id, x)) ? "checked" : ""}><span>${esc(x)}${rf(s)}</span></label></li>`
    : `<li>${esc(x)}${rf(s)}</li>`).join("")}</ul></div>` : "";
  const more = Math.max(t.keep.length, t.todo.length, t.doubt.length) > 3, has = t.keep.length + t.todo.length + t.doubt.length;
  return `<div class="tv"><div class="tv-h"><i class="dot" style="--c:${t.c}"></i><h2>${esc(t.name)}</h2><span class="n">${plural(vs.length, "vidéo")}</span><button class="btn" data-topic="${t.id}">${ico("x")}Fermer le sujet</button></div>
    ${t.lead ? `<p class="lead">${esc(t.lead)}</p>` : ""}
    ${has ? `<div class="synth">${col("À retenir", t.keep)}${col(spaceOf(t.id) === "perso" ? "À faire" : "À faire sur tes projets", t.todo, true)}${col("À vérifier", t.doubt)}${more ? `<button class="more-btn" data-full>${S.full ? "Réduire la synthèse" : "Voir toute la synthèse"}</button>` : ""}</div>
    <p class="sub">Synthèse de ${plural(vs.length, "vidéo")}${at ? `, mise à jour le ${day(at, true)}` : ""}. Elle se réécrit quand une vidéo rejoint le sujet.</p>`
    : `<p class="sub">La synthèse de ce sujet s'écrit dès qu'il compte deux vidéos analysées.</p>`}
    <div class="grid">${vs.map(card).join("")}</div></div>`;
}
function results(q) {
  const { hits, set } = search(q);
  const ask = `<button class="bridge" data-ask="${esc(q)}">${ico("chat")}${hits.length ? "Pas ce que tu cherches\u202f? Demander au chat" : "Demander au chat"}</button>`;
  if (!hits.length) return `<div class="empty"><b>Rien pour «\u00a0${esc(q)}\u00a0»</b>Essaie un autre mot-clé, ou pose la question au chat.</div>${ask}`;
  return `<p class="count">${plural(hits.length, "vidéo trouvée", "vidéos trouvées")}</p>${hits.map((v) => `<button class="res" data-v="${v.id}">${cover(v)}<span><b>${glow(v.t, set)}</b><small>${why(v, set)}</small></span><span class="tp"><i class="dot" style="--c:${tcol(v)}"></i>${esc(mainT(v).name)}</span></button>`).join("")}${ask}`;
}

/* ------------------------------------------------ fiche */
const dlg = $("#detail");
let curV = null, curTab = "ess", lastD = {};
function openDetail(id, tab = "ess") {
  const v = by.get(id); if (!v) return;
  curV = v; curTab = tab; skRaw = false; paintDetail(v, true); refreshInstall(v.id);
  if (!dlg.open) dlg.showModal();
  $$(".dr-b, .dl, .ed-s", dlg).forEach((x) => (x.scrollTop = 0)); dlg.scrollTop = 0;
  $(".close", dlg).focus({ preventScroll: true });
}
function paintDetail(v, first) {
  curV = v;
  dlg.classList.toggle("edit", v.sp === "edit");
  if (v.sp === "edit") return paintEdit(v, first);
  if (lastD.edit) { first = true; lastD = {}; }
  const tabs = detailTabs(v); if (!tabs.some((t) => t[0] === curTab)) curTab = "ess";
  const parts = {
    media: mediaHTML(v), acts: actsHTML(v), meta: metaHTML(v), title: `<h2>${esc(v.t)}</h2>`,
    tabs: `<div class="tabs2" role="tablist">${tabs.map(([k, l, n]) => `<button role="tab" data-dtab="${k}" aria-selected="${k === curTab}">${l}${n ? ` <span class="n">${n}</span>` : ""}</button>`).join("")}</div>`,
    body: tabBody(v, curTab),
  };
  const where = { media: ".dmedia", acts: ".dacts1", meta: ".dl-info", title: ".dtitle", tabs: ".dtabs", body: ".dr-b" };
  if (first || !$(".dmedia", dlg)) {
    dlg.innerHTML = `<div class="dl"><div class="dmedia">${parts.media}</div><div class="dacts1">${parts.acts}</div><div class="dl-info">${parts.meta}</div></div>
      <div class="dr"><div class="dr-h"><div class="dtitle">${parts.title}</div><div class="dtabs">${parts.tabs}</div></div><div class="dr-b" role="tabpanel">${parts.body}</div></div>
      <button class="icon close" data-close aria-label="Fermer">${ico("x")}</button>`;
  } else {
    const typing = document.activeElement?.closest?.(".dl-info textarea");
    for (const k in parts) if (parts[k] !== lastD[k] && !(k === "meta" && typing)) $(where[k], dlg).innerHTML = parts[k];
  }
  lastD = parts;
}
/** Un edit : la vidéo en grand, le titre, la musique. Rien à lire. */
function paintEdit(v, first) {
  const l = editList(), at = l.findIndex((x) => x.id === v.id), prev = l[at - 1], next = l[at + 1];
  const parts = {
    edit: v.video ? `<video class="vid" controls autoplay loop playsinline${v.img ? ` poster="${v.img}"` : ""} src="${fileURL("video", v.id)}"></video>` : `${cover(v)}<p class="vnote">Pas encore de copie de cette vidéo. Relance-la avec «\u00a0Refaire la copie\u00a0».</p>`,
    side: `<h2>${esc(v.t)}</h2>${v.r ? `<p class="sub">${esc(v.r)}</p>` : ""}
      ${v.mu ? `<div class="mus"><span><b>Musique</b>${esc(v.mu)}</span><button class="btn sm" data-ext="https://www.youtube.com/results?search_query=${encodeURIComponent(v.mu.replace(" · ", " "))}">${ico("find")}Chercher</button></div>` : ""}
      ${v.tags.length ? `<div class="wrap">${v.tags.map((t) => `<button class="tag" data-find="${esc(t)}">${esc(t)}</button>`).join("")}</div>` : ""}
      <button class="btn wide" data-ext="${esc(v.url)}">${ico("play")}Voir sur ${esc(v.pl)}</button>
      <dl class="facts2">${v.au ? `<dt>Créateur</dt><dd>${esc(v.au)}</dd>` : ""}<dt>Ajoutée</dt><dd>${day(v.d, true)}</dd></dl>
      ${spaceHTML(v)}${noteHTML(v)}
      <div class="dacts"><button class="mini-btn" data-retry="${v.id}">${ico("retry")}Refaire la copie</button><button class="mini-btn" data-del="${v.id}">${ico("trash")}Supprimer</button></div>`,
    nav: `<button class="icon" ${prev ? `data-v="${prev.id}"` : "disabled"} aria-label="Edit précédent">${ico("back")}</button><button class="icon" ${next ? `data-v="${next.id}"` : "disabled"} aria-label="Edit suivant">${ico("go")}</button>`,
  };
  if (first || !$(".ed-v", dlg)) dlg.innerHTML = `<div class="ed-v">${parts.edit}</div><div class="ed-s"><div class="ed-n">${parts.nav}</div><div class="ed-i">${parts.side}</div></div><button class="icon close" data-close aria-label="Fermer">${ico("x")}</button>`;
  else {
    if (parts.edit !== lastD.edit) $(".ed-v", dlg).innerHTML = parts.edit;
    if (parts.nav !== lastD.nav) $(".ed-n", dlg).innerHTML = parts.nav;
    if (parts.side !== lastD.side && !document.activeElement?.closest?.(".ed-i textarea")) $(".ed-i", dlg).innerHTML = parts.side;
  }
  lastD = parts;
}
const spaceHTML = (v) => `<div><p class="lbl">Rayon</p><div class="marks" role="group" aria-label="Rayon de cette vidéo">${SPACES.map(([k, l]) => `<button data-space="${k}" aria-pressed="${v.sp === k}">${l}</button>`).join("")}</div></div>`;
const noteHTML = (v) => `<label class="unote"><span class="lbl">Ta note</span><textarea data-note="${v.id}" rows="2" placeholder="Pourquoi tu la gardes, ce que tu en as fait…">${esc(v.note)}</textarea></label>`;
function detailTabs(v) {
  const nTools = v.tools.length ? realTools(v).length : v.o.length;
  return [["ess", "L'essentiel"], ["skill", "Skill"], v.a.length && ["tips", "Astuces", v.a.length], v.c.length && ["code", "Code", v.c.length], nTools && ["tools", "Outils", nTools], v.tr && ["tr", "Transcription"]].filter(Boolean);
}
const mediaHTML = (v) => v.video
  ? `<video class="cv vid" controls playsinline preload="metadata"${v.img ? ` poster="${v.img}"` : ""} src="${fileURL("video", v.id)}"></video><p class="vnote">Ta copie de la vidéo</p>`
  : cover(v, true);
const actsHTML = (v) => `<button class="btn main wide" data-ext="${esc(v.url)}">${ico("play")}Voir sur ${esc(v.pl)}</button>
    ${v.sk ? `<button class="btn wide" data-skcopy="${v.id}">${ico("copy")}Copier le skill</button>` : ""}
    <div class="marks" role="group" aria-label="Où tu en es avec cette vidéo">${MARKS.map(([k, l]) => `<button data-mark="${k}" aria-pressed="${v.mark === k}">${l}</button>`).join("")}</div>`;
function metaHTML(v) {
  const ideas = ideasOf(v.id);
  return `<dl class="facts2">${v.au ? `<dt>Créateur</dt><dd>${esc(v.au)}</dd>` : ""}<dt>Ajoutée</dt><dd>${day(v.d, true)}</dd>${KIND[v.k] ? `<dt>Format</dt><dd>${KIND[v.k]}</dd>` : ""}${v.dur ? `<dt>Durée</dt><dd>${dur(v.dur)}</dd>` : ""}</dl>
    <div><p class="lbl">Sujets</p><div class="wrap">${v.s.map((s) => { const t = topic.get(s) || OTHER; return `<button class="tag" data-topic-go="${t.id}"><i class="dot" style="--c:${t.c}"></i>${esc(t.name)}</button>`; }).join("")}</div></div>
    ${ideas.length ? `<div><p class="lbl">Idées, sur la carte</p><div class="wrap">${ideas.map((c) => `<button class="tag" data-idea="${c.id}">${ico("idea")}${esc(c.name)}</button>`).join("")}</div></div>` : ""}
    ${spaceHTML(v)}${noteHTML(v)}
    <div class="dacts"><button class="mini-btn" data-md="${v.id}">${ico("doc")}Copier la fiche</button><button class="mini-btn" data-retry="${v.id}">${ico("retry")}Réanalyser</button><button class="mini-btn" data-del="${v.id}">${ico("trash")}Supprimer</button></div>`;
}
function tabBody(v, tab) {
  if (tab === "tips") return v.a.map((a) => `<div class="tip"><b>${esc(a[0])}</b><span>${esc(a[1])}</span></div>`).join("");
  if (tab === "code") return v.c.map((c, i) => `${c[2] ? `<p class="tip"><span>${esc(c[2])}</span></p>` : ""}<pre><code>${esc(c[1])}</code><button class="cp" data-code="${i}">Copier</button></pre>`).join("");
  if (tab === "tools") return toolsBody(v);
  if (tab === "skill") return skillBody(v);
  if (tab === "tr") return `<p class="tr">${esc(v.tr)}</p>`;
  const notes = [], o = v.nov && by.get(v.nov.id);
  if (o) notes.push(v.nov.level === "same" ? `<b>Rien de neuf.</b> Elle reprend surtout <a class="lnk" href="#" data-v="${o.id}">«\u00a0${esc(short(o.t, 70))}\u00a0»</a>, que tu avais déjà.` : `Proche de <a class="lnk" href="#" data-v="${o.id}">«\u00a0${esc(short(o.t, 70))}\u00a0»</a>, que tu avais déjà.`);
  if (v.gone) notes.push(`Cette vidéo n'est plus disponible sur ${esc(v.pl)}. ${v.video ? "Heureusement, tu en as gardé une copie." : "Ta fiche, elle, est complète."}`);
  const rel = related(v);
  return `${notes.map((n) => `<p class="note">${n}</p>`).join("")}<p class="sum">${esc(v.r)}</p>
    ${v.p.length ? `<h3>À retenir</h3><ul class="pts">${v.p.map((p) => `<li>${esc(p)}</li>`).join("")}</ul>` : ""}
    ${v.w ? `<h3>${v.sp === "perso" ? "Pour toi" : "Pour ton travail"}</h3><p class="work">${esc(v.w)}</p>` : ""}
    ${v.v.length ? `<h3>À vérifier</h3><ul class="pts">${v.v.map((x) => `<li>${esc(x)}</li>`).join("")}</ul>` : ""}
    ${rel.length ? `<h3>Vidéos liées</h3><div class="rel">${rel.map(([x, r]) => `<button class="relc" data-v="${x.id}">${cover(x)}<span>${esc(short(x.t, 70))}<small>${esc(r)}</small></span></button>`).join("")}</div>` : ""}`;
}
/* ------------------------------------------------ skill Claude : la méthode complète de la vidéo, à copier dans Claude */
const SKI = new Map(); // installé dans Claude Code ?
let skRaw = false;
function parseSkill(text) {
  const m = /^---\s*\n([\s\S]*?)\n---\s*\n?([\s\S]*)$/.exec(String(text || "").trim());
  if (!m) return { name: "", desc: "", body: String(text || "") };
  const name = ((/^name:\s*(.+)$/m.exec(m[1]) || [])[1] || "").trim();
  const desc = ((/^description:\s*(.+)$/m.exec(m[1]) || [])[1] || "").trim().replace(/^"([\s\S]*)"$/, "$1").replace(/\\"/g, '"').replace(/\\\\/g, "\\");
  return { name, desc, body: m[2].trim() };
}
function skillBody(v) {
  if (v.skBusy) return `<div class="sk-wait"><i class="spin" aria-hidden="true"></i><span><b>Création du skill en cours</b>Il apparaît ici dans une trentaine de secondes.</span></div>`;
  if (!v.sk) return `<div class="sk-wait"><span><b>Pas encore de skill pour cette vidéo</b>${esc(v.ske || "Il se crée tout seul quand la file est vide et que Gemini est disponible.")}</span></div><div class="acts"><button class="btn main" data-skgen="${v.id}">Créer le skill</button></div>`;
  const { name, desc, body } = parseSkill(v.sk), inst = SKI.get(v.id);
  return `<div class="sk-head"><p class="sk-name"><code>${esc(name || v.skn)}</code><span>SKILL.md · ${plural(v.sk.split("\n").length, "ligne")}</span></p>
      ${desc ? `<div class="sk-when"><b>Quand Claude l'utilise</b><p>${esc(desc)}</p></div>` : ""}
      <div class="acts"><button class="btn main" data-skcopy="${v.id}">${ico("copy")}Copier le skill</button>
        ${IS_PC ? `<button class="btn" data-skinst="${v.id}"${inst === undefined ? " disabled" : ""}>${inst ? "Retirer de Claude Code" : "Installer dans Claude Code"}</button>` : ""}
        ${native ? `<button class="btn" data-skshare="${v.id}">Partager</button>` : ""}
        <button class="mini-btn" data-skgen="${v.id}">${ico("retry")}Recréer</button></div>
      ${IS_PC && inst ? `<p class="hint">Installé : Claude Code l'utilise tout seul quand ta demande correspond.</p>` : ""}</div>
    <div class="seg" role="group" aria-label="Affichage du skill"><button data-skview="0" aria-pressed="${!skRaw}">Lecture</button><button data-skview="1" aria-pressed="${skRaw}">Fichier SKILL.md</button></div>
    ${skRaw ? `<pre class="raw"><code>${esc(v.sk)}</code></pre>` : `<div class="txt skdoc">${md(body, [], false, true)}</div>`}`;
}
async function refreshInstall(id) {
  if (!IS_PC || !by.get(id)?.sk) return;
  try { SKI.set(id, !!(await api(`/api/items/${id}/skill/install`)).installed); } catch { SKI.set(id, false); }
  if (dlg.open && curV?.id === id) paintDetail(curV, false);
}
/** Les outils d'une vidéo, sans ceux que la vérification a jugés « pas un outil » (une notion, du matériel…). */
const realTools = (v) => v.tools.filter((t) => typeof TBY === "undefined" || TBY.get(t.id)?.verdict !== "notool");
function toolsBody(v) {
  if (v.tools.length && !realTools(v).length) return `<p class="sub">Aucun outil précis dans cette vidéo.</p>`;
  if (!v.tools.length) return v.o.map((o) => `<div class="toolr">${o[3] ? `<button class="tl" data-ext="${esc(o[3])}"><b>${esc(o[0])}</b>${ico("ext")}</button>` : `<b>${esc(o[0])}</b>`}<em>${esc(o[4] || "")}</em><span>${esc(o[2])}</span></div>`).join("");
  const one = (t) => {
    const link = t.repo ? `https://github.com/${t.repo}` : t.npm ? `https://www.npmjs.com/package/${t.npm}` : t.url || "";
    const where = t.repo ? `github.com/${t.repo}` : t.npm ? `npm · ${t.npm}` : link.replace(/^https?:\/\/(www\.)?/, "").replace(/\/$/, "");
    const f = [];
    if (t.status === "ok" && t.repo && t.stars != null) f.push(`<span class="stars">${ico("star")}${fmt(t.stars)} étoiles</span>`);
    if (t.claimed && t.status === "ok" && t.stars != null && t.claimed > t.stars * 1.3 + 50) f.push(`<span class="warn">La vidéo en annonce ${fmt(t.claimed)}</span>`);
    else if (t.claimed && t.status !== "ok") f.push(`<span>${fmt(t.claimed)} étoiles annoncées</span>`);
    if (t.status === "introuvable") f.push(`<span class="warn">Dépôt introuvable</span>`);
    if (t.status === "pending") f.push(`<span>Vérification en cours</span>`);
    if (t.archived) f.push(`<span class="warn">Projet archivé</span>`);
    if (t.pushed_at && t.status === "ok") f.push(`<span>Mis à jour ${ago(t.pushed_at)}</span>`);
    const bt = typeof TBY === "undefined" ? null : TBY.get(t.id), bc = bt?.box && typeof TCATS !== "undefined" ? TCATS.get(bt.cat) : null;
    const inBox = bc ? `<button class="tag tbox-go" data-tgo="${esc(t.id)}" title="Voir dans ta boîte à outils"><i class="dot" style="--c:${bc.color}"></i>${esc(bc.name)}</button>` : "";
    return `<div class="tool"><div class="tool-h">${link ? `<button class="tl" data-ext="${esc(link)}"><b>${esc(t.name)}</b>${ico("ext")}</button>` : `<b>${esc(t.name)}</b>`}${t.kind ? `<em>${esc(t.kind)}</em>` : ""}${inBox}</div>
      ${t.description ? `<p>${esc(t.description)}</p>` : ""}${where ? `<p class="where">${esc(where)}</p>` : ""}${f.length ? `<div class="tfacts">${f.join("")}</div>` : ""}
      ${t.install ? `<div class="inst"><code>${esc(t.install)}</code><button class="cp2" data-copytext="${esc(t.install)}">Copier</button></div>` : ""}</div>`;
  };
  const checked = realTools(v).some((t) => t.repo || t.npm);
  return realTools(v).map(one).join("") + (checked ? `<p class="sub">Dépôts et étoiles vérifiés directement sur GitHub et npm, pas d'après la vidéo.</p>` : "");
}
function related(v) {
  const out = new Map(), pair = (e) => e[0] === v.id ? e[1] : e[0], mine = E.filter((e) => e[0] === v.id || e[1] === v.id).sort((a, b) => b[2] - a[2]);
  mine.filter((e) => list(e[3]).length).forEach((e) => out.has(pair(e)) || out.set(pair(e), "Cite aussi " + e[3].join(", ")));
  ideasOf(v.id).forEach((c) => c.v.forEach((id) => id !== v.id && !out.has(id) && out.set(id, "Même idée : " + c.name)));
  mine.forEach((e) => out.has(pair(e)) || out.set(pair(e), "Contenu proche"));
  return [...out].filter(([id]) => by.has(id)).slice(0, 4).map(([id, r]) => [by.get(id), r]);
}
dlg.addEventListener("click", (e) => { if (e.target === dlg) dlg.close(); });
dlg.addEventListener("close", () => { $$("video", dlg).forEach((x) => x.pause()); });
async function patchItem(id, body) {
  try {
    const it = await api(`/api/items/${id}`, { method: "PATCH", body });
    D.items.set(it.id, { ...D.items.get(it.id), ...it }); await idb.put([D.items.get(it.id)]); refresh(); return true;
  } catch (e) { toast(e.status === 0 ? "PC injoignable : réessaie quand il est allumé" : e.message); return false; }
}

/* ------------------------------------------------ fenêtres de confirmation et d'ajout */
function confirmBox(title, text, ok = "Supprimer") {
  const d = $("#confirm"); $("#confirm-h").textContent = title; $("#confirm-p").textContent = text; $("#confirm-ok").textContent = ok;
  d.returnValue = ""; d.showModal();
  return new Promise((res) => { d.onclose = () => res(d.returnValue === "1"); });
}
async function addVideo(url, note, space) {
  try {
    const r = await api("/api/items", { method: "POST", body: { url, note: note || null, space: space || null } });
    if (r.kind === "tool") toast(r.created ? `Ce n'est pas une vidéo : ${r.tool?.name || "le site"} rejoint ta boîte à outils` : `Déjà dans ta boîte à outils : ${r.tool?.name || ""}`);
    else toast(r.created ? "Ajoutée : l'analyse démarre" : "Déjà dans ton cerveau");
    await sync(); schedulePoll();
  } catch (e) {
    if (native && e.status === 0) { native.enqueue(note ? `${url} ${note}` : url); native.flushQueue?.(); toast("PC injoignable : la vidéo partira dès qu'il sera allumé"); if (S.view === "lib") libUpdate(); }
    else toast(e.message);
  }
}
async function removeItem(id) {
  const i = D.items.get(id);
  const ok = await confirmBox("Supprimer cette vidéo\u202f?", `«\u00a0${short(i?.analysis?.titre || i?.title || i?.url || "", 80)}\u00a0» disparaît de ta bibliothèque, avec sa note et sa copie.`);
  if (!ok) return;
  try { await api(`/api/items/${id}`, { method: "DELETE" }); if (dlg.open) dlg.close(); D.items.delete(id); await idb.del([id]); refresh(); toast("Supprimée"); }
  catch (e) { toast(e.status === 0 ? "PC injoignable : réessaie quand il est allumé" : e.message); }
}

/* ------------------------------------------------ réglages */
const sheet = $("#settings");
const SET = { data: null, claude: null, err: null, msg: {}, form: null };
const DAYS = ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"];
async function openSettings() {
  SET.msg = {}; SET.form = null; sheet.innerHTML = settingsHTML(); if (!sheet.open) sheet.showModal();
  await loadSettings();
}
async function loadSettings() {
  try { SET.data = await api("/api/settings", { timeout: 12000 }); SET.err = null; } catch (e) { SET.data = null; SET.err = e; }
  paintSettings();
  if (IS_PC && SET.data) { try { SET.claude = await api("/api/claude", { timeout: 25000 }); } catch { SET.claude = null; } paintSettings(); }
}
function paintSettings() { if (!sheet.open) return; const b = $(".sh-b", sheet), top = b?.scrollTop || 0; sheet.innerHTML = settingsHTML(); $(".sh-b", sheet).scrollTop = top; }
const sw = (key, on, label) => `<button class="switch" role="switch" data-set="${key}" aria-checked="${!!on}" aria-label="${esc(label)}"></button>`;
const copyField = (v, label) => `<div class="copyf"><code title="${esc(v)}">${esc(v)}</code><button class="btn sm" data-copytext="${esc(v)}" aria-label="Copier ${esc(label)}">${ico("copy")}Copier</button></div>`;
const msg = (k) => SET.msg[k] ? `<p class="st ${SET.msg[k][0]}">${esc(SET.msg[k][1])}</p>` : "";
function settingsHTML() {
  const s = SET.data, out = [];
  if (!IS_PC) {
    out.push(`<section class="set"><h3>Connexion au PC</h3><p>L'adresse et le jeton s'affichent dans les réglages de Cloud Brain, sur ton PC.</p>
      ${native ? `<label class="field"><span>Adresse du PC</span><input id="cfg-url" type="text" inputmode="url" placeholder="http://mon-pc:8765" value="${esc(SET.form?.url ?? CFG.url)}" autocomplete="off" spellcheck="false"></label>` : ""}
      <label class="field"><span>Jeton</span><input id="cfg-token" type="text" value="${esc(SET.form?.token ?? CFG.token)}" autocomplete="off" spellcheck="false"></label>
      <div class="acts"><button class="btn" data-cfg-test>Tester</button><button class="btn main" data-cfg-save>Enregistrer</button></div>${msg("cfg")}</section>`);
  }
  if (!s) {
    out.push(`<section class="set"><p class="st ${SET.err ? "err" : ""}">${SET.err ? (SET.err.status === 401 ? "Le PC refuse ce jeton : vérifie-le ci-dessus." : SET.err.status === 0 ? "Le PC est injoignable. Tes fiches restent consultables, les autres réglages s'afficheront quand il sera allumé." : esc(SET.err.message)) : "Chargement…"}</p></section>`);
    return wrapSettings(out);
  }
  if (IS_PC && s.phone) {
    const [main, ...more] = s.phone.urls || [];
    out.push(`<section class="set"><h3>Ton téléphone</h3><p>Dans l'app Cloud Brain du téléphone, ouvre Réglages et renseigne :</p>
      <p class="lbl2">Adresse du PC</p>${main ? copyField(main, "l'adresse") : `<p class="st err">Aucune adresse trouvée : allume Tailscale sur ce PC.</p>`}
      ${more.length ? `<p class="hint">Autres adresses possibles : ${more.map((u) => `<code>${esc(u)}</code>`).join(" · ")}</p>` : ""}
      ${s.phone.tailscale ? "" : `<p class="hint warn2">Tailscale n'est pas connecté sur ce PC : le téléphone ne le joint que sur le même Wi-Fi. Ailleurs, ses vidéos passent par le relais.</p>`}
      <p class="lbl2">Jeton</p>${copyField(s.phone.token, "le jeton")}
      <p class="hint">Si le PC est éteint, le téléphone garde la vidéo et la dépose sur un relais privé : elle arrive au prochain démarrage.</p></section>`);
  }
  const st = s.storage || {};
  out.push(`<section class="set"><h3>Vidéos</h3>
    <div class="srow"><span><b>Garder une copie des vidéos</b><small>Tu peux les revoir même si elles disparaissent de TikTok. Compte environ 2,5 Mo par vidéo.</small></span>${sw("keep_media", s.keep_media, "Garder une copie des vidéos")}</div>
    <p class="hint">${st.videos ? `${plural(st.videos, "copie gardée", "copies gardées")} : ${size(st.videos_bytes)}.` : "Aucune copie pour l'instant."}${s.keep_media && [...D.items.values()].some((i) => i.status === "done" && i.media == null && !i.gone) ? " Les copies des vidéos plus anciennes se font petit à petit, en arrière-plan." : ""}</p>
    ${IS_PC && st.videos ? `<div class="acts"><button class="btn" data-open="videos">${ico("folder")}Ouvrir le dossier</button><button class="btn" data-clear>${ico("trash")}Supprimer les copies</button></div>` : ""}${msg("videos")}</section>`);
  out.push(`<section class="set"><h3>Résumé de la semaine</h3>
    <div class="srow"><span><b>Trois vidéos à tester, chaque semaine</b><small>Une notification sur le PC, à partir de 10 h. Les vidéos marquées «\u00a0À tester\u00a0» passent en premier.</small></span>${sw("digest", s.digest, "Résumé de la semaine")}</div>
    ${s.digest ? `<label class="field inline"><span>Le</span><select data-set-day>${DAYS.map((d, i) => `<option value="${i}" ${s.digest_day === i ? "selected" : ""}>${d}</option>`).join("")}</select></label>` : ""}</section>`);
  if (IS_PC) {
    out.push(`<section class="set"><h3>Intelligence artificielle</h3><p>${s.providers?.length ? `En service : ${esc(andList(s.providers))}.` : "Aucune clé enregistrée : colle ta clé Gemini, elle est gratuite."}</p>
      <label class="field"><span>Clé Gemini</span><input id="k-gemini" type="password" autocomplete="off" placeholder="${s.has_gemini ? "Enregistrée. Colle une autre clé pour la changer" : "AIza…"}"></label>
      <p class="hint">Gratuite sur <a class="lnk" href="#" data-ext="https://aistudio.google.com/apikey">aistudio.google.com/apikey</a></p>
      <label class="field"><span>Clé Groq (secours, facultative)</span><input id="k-groq" type="password" autocomplete="off" placeholder="${s.has_groq ? "Enregistrée" : "gsk_…"}"></label>
      <label class="field"><span>Ce que l'IA sait de toi</span><textarea id="k-profile" rows="3">${esc(s.profile || "")}</textarea></label>
      <div class="acts"><button class="btn main" data-save-ai>Enregistrer</button></div>${msg("ai")}
      <div class="srow sep"><span><b>Chat économe</b><small>L'IA ne lit que les fiches utiles à ta question, plus la liste de tous les titres. Plus rapide, et ton quota gratuit dure bien plus longtemps. Coupé, elle lit toutes tes fiches à chaque question.</small></span>${sw("chat_focus", s.chat_focus, "Chat économe")}</div></section>`);
    const c = SET.claude;
    const row = (k, name, on, found) => `<div class="srow"><span><b>${name}</b><small>${on ? "Branché : il consulte ton cerveau quand c'est utile." : found ? "Pas encore branché." : "Introuvable sur ce PC."}</small></span>${on ? `<span class="okp">Branché</span>` : found ? `<button class="btn sm" data-claude="${k}">Brancher</button>` : ""}</div>`;
    const sk = s.skills_auto || { mode: "utiles", installed: 0 };
    const skWhat = { utiles: "Les vidéos que tu marques « À tester » ou « Testé », et celles que l'IA note 5 sur 5.", toutes: "Toutes, sauf celles marquées « Pas pour moi ». Attention : chaque skill installé ajoute sa description à chaque conversation de Claude Code.", non: "Aucun : tu installes toi-même ceux que tu veux, depuis l'onglet Skill d'une vidéo." }[sk.mode];
    out.push(`<section class="set"><h3>Claude</h3><p>Claude consulte tes vidéos et ta boîte à outils quand tu travailles sur un sujet. Quand tu le lui demandes, il peut aussi ajouter un lien, marquer une vidéo ou y ajouter une note (Cloud Brain doit être ouvert).</p>
      ${c ? (c.mcp_ready ? row("code", "Claude Code", c.code, c.cli) + row("desktop", "App Claude", c.desktop, c.desktop_found) : `<p class="st err">Le serveur pour Claude manque à côté de l'app.</p>`) : `<p class="hint">Recherche de Claude sur ce PC…</p>`}
      <p class="lbl2">Skills installés tout seuls dans Claude Code</p>
      <div class="seg skauto" role="group" aria-label="Skills installés tout seuls dans Claude Code">${[["utiles", "Les plus utiles"], ["toutes", "Toutes les vidéos"], ["non", "Aucun"]].map(([k, l]) => `<button data-skauto="${k}" aria-pressed="${sk.mode === k}">${l}</button>`).join("")}</div>
      <p class="hint">${skWhat} ${sk.installed ? `${plural(sk.installed, "skill de tes vidéos est", "skills de tes vidéos sont")} dans Claude Code.` : "Aucun skill de tes vidéos n'est dans Claude Code pour l'instant."}</p>${msg("claude")}</section>`);
    const bk = s.backup || {};
    const when = (ts) => {
      const d = new Date(ts * 1000), t = `${d.getHours()} h ${String(d.getMinutes()).padStart(2, "0")}`, ago = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(ts * 1000).setHours(0, 0, 0, 0)) / 864e5);
      return ago === 0 ? `aujourd'hui à ${t}` : ago === 1 ? `hier à ${t}` : `le ${d.toLocaleDateString("fr-FR", { day: "numeric", month: "long" })} à ${t}`;
    };
    out.push(`<section class="set"><h3>Sauvegarde</h3>
      <div class="srow"><span><b>Sauvegarde automatique</b><small>Chaque jour, une copie de ta base, de tes notes, de tes skills et de tes réglages ; les vidéos sont recopiées une seule fois chacune. Les 10 dernières sauvegardes sont gardées.</small></span>${sw("backup", bk.on, "Sauvegarde automatique")}</div>
      <p class="lbl2">Dossier</p><div class="copyf"><code title="${esc(bk.dir || "")}">${esc(bk.dir || "")}</code><button class="btn sm" data-backup-folder>${ico("folder")}Changer</button></div>
      <p class="hint">${bk.err ? `<span class="warn">${esc(bk.err)}</span>` : bk.at ? `Dernière sauvegarde ${when(bk.at)}, ${plural(bk.count || 0, "sauvegarde gardée", "sauvegardes gardées")}.` : "Pas encore de sauvegarde : la première se fait quelques minutes après le lancement de Cloud Brain, ou tout de suite avec le bouton."}</p>
      <div class="acts"><button class="btn" data-backup-now>${ico("retry")}Sauvegarder maintenant</button><button class="btn" data-open="backup">${ico("folder")}Ouvrir le dossier</button></div>${msg("backup")}</section>`);
    out.push(`<section class="set"><h3>Sur ce PC</h3>
      <div class="srow"><span><b>Lancer avec Windows</b><small>Discret, près de l'horloge : ton téléphone peut envoyer des vidéos à tout moment.</small></span>${sw("autostart", s.autostart, "Lancer avec Windows")}</div>
      <div class="srow"><span><b>Notes pour Obsidian</b><small class="path">${esc(s.notes_dir || "")}</small></span><button class="btn sm" data-open="notes">${ico("folder")}Ouvrir</button></div></section>`);
  }
  out.push(`<p class="foot">Cloud Brain ${esc(s.version || "")} · ${plural(V.length, "vidéo")}</p>`);
  return wrapSettings(out);
}
const wrapSettings = (out) => `<div class="sh-h"><h2>Réglages</h2><button class="icon" data-sclose aria-label="Fermer">${ico("x")}</button></div><div class="sh-b">${out.join("")}</div>`;
async function saveSetting(body, key) {
  try { SET.data = { ...SET.data, ...(await api("/api/settings", { method: "POST", body })) }; SET.msg[key] = null; }
  catch (e) { SET.msg[key] = ["err", e.status === 403 ? "Ce réglage se change depuis le PC." : e.status === 0 ? "PC injoignable." : e.message]; }
  paintSettings();
}
sheet.addEventListener("click", (e) => { if (e.target === sheet) sheet.close(); });

/* ------------------------------------------------ navigation */
function render() {
  if (S.view !== "map" && typeof stopMap === "function" && M.on) stopMap();
  const main = $("#main"); main.classList.toggle("full", S.view !== "lib" && S.view !== "tools");
  if (S.view === "lib") { main.innerHTML = libShell(); $("#q").value = S.q; libUpdate(); }
  else if (S.view === "tools") { main.innerHTML = toolsShell(); toolsMount(); }
  else if (S.view === "chat") { main.innerHTML = chatView(); bindChat(); }
  else if (!M.on) { main.innerHTML = mapView(); startMap(); }
  $$("[data-go]").forEach((b) => b.dataset.go === S.view ? b.setAttribute("aria-current", "page") : b.removeAttribute("aria-current"));
}
function go(view) { if (S.view === view && view !== "lib" && view !== "tools") return; S.view = view; const h = { lib: "#bibliotheque", tools: "#outils", map: "#carte", chat: "#chat" }[view]; if (location.hash !== h) history.pushState(null, "", h); render(); $("#main").scrollTop = 0; }
function route() { const h = location.hash.slice(1); const v = h === "carte" ? "map" : h === "chat" ? "chat" : h === "outils" ? "tools" : "lib"; if (v !== S.view || v === "lib") { S.view = v; render(); } }
addEventListener("popstate", () => { if (dlg.open) dlg.close(); route(); });

document.addEventListener("click", async (e) => {
  const x = (s) => e.target.closest(s); let b;
  if (x("[data-close]")) return dlg.close();
  if (x("[data-sclose]")) return sheet.close();
  if (x("[data-dclose]")) return $("#add").close();
  if ((b = x("[data-answer]"))) return $("#confirm").close(b.dataset.answer);
  if ((b = x("[data-ext]"))) { e.preventDefault(); return openExternal(b.dataset.ext); }
  if ((b = x("[data-copytext]"))) return copy(b.dataset.copytext, "Copié", b);
  if ((b = x("[data-code]"))) return copy(curV.c[+b.dataset.code][1], "Copié", b);
  if ((b = x("[data-copy]"))) return copyAnswer(+b.dataset.copy, b);
  if ((b = x("[data-dtab]"))) { curTab = b.dataset.dtab; paintDetail(curV, false); $(".dr-b", dlg).scrollTop = 0; return; }
  if ((b = x("[data-skcopy]"))) { const v = by.get(b.dataset.skcopy); if (v?.sk) copy(v.sk, "Skill copié : colle-le dans Claude", b); return; }
  if ((b = x("[data-skshare]"))) { const v = by.get(b.dataset.skshare); if (v?.sk) native?.share(v.sk, `${v.skn}/SKILL.md`); return; }
  if ((b = x("[data-skview]"))) { skRaw = b.dataset.skview === "1"; return paintDetail(curV, false); }
  if ((b = x("[data-skinst]"))) {
    const id = b.dataset.skinst, on = SKI.get(id); b.disabled = true;
    try { await api(`/api/items/${id}/skill/install`, { method: on ? "DELETE" : "POST" }); toast(on ? "Retiré de Claude Code" : "Installé : Claude Code l'utilisera tout seul"); }
    catch (err) { toast(err.status === 0 ? "PC injoignable" : err.status === 404 ? "Redémarre Cloud Brain pour activer ce bouton" : err.message); }
    return refreshInstall(id);
  }
  if ((b = x("[data-skgen]"))) {
    const id = b.dataset.skgen, v = by.get(id);
    if (v?.sk && !(await confirmBox("Recréer le skill ?", "L'IA en écrit un nouveau à partir de la vidéo. Il remplace celui-ci.", "Recréer"))) return;
    try { const it = await api(`/api/items/${id}/skill`, { method: "POST" }); D.items.set(it.id, { ...D.items.get(it.id), ...it }); refresh(); schedulePoll(); toast("Création du skill…"); }
    catch (err) { toast(err.status === 0 ? "PC injoignable : réessaie quand il est allumé" : err.status === 404 ? "Redémarre Cloud Brain pour activer ce bouton" : err.message); }
    return;
  }
  if ((b = x("[data-space]"))) {
    const to = b.dataset.space; if (curV.sp === to) return;
    const id = curV.id; $$("video", dlg).forEach((y) => y.pause());
    if (await patchItem(id, { space: to })) { if (dlg.open) dlg.close(); toast({ travail: "Rangée au travail", perso: "Rangée dans ton développement personnel", edit: "Rangée dans tes edits" }[to] + " : elle repasse à l'analyse"); schedulePoll(); }
    return;
  }
  if ((b = x("[data-find]"))) { if (dlg.open) dlg.close(); S.view = "lib"; S.topic = null; S.uni = "all"; S.q = b.dataset.find; history.pushState(null, "", "#bibliotheque"); render(); return; }
  if ((b = x("[data-mark]"))) { const k = b.dataset.mark; return patchItem(curV.id, { mark: curV.mark === k ? null : k }); }
  if ((b = x("[data-md]"))) {
    try { const r = await api(`/api/items/${b.dataset.md}/markdown`, { raw: true }); copy(await r.text(), "Fiche copiée", b); } catch (err) { toast(err.status === 0 ? "PC injoignable" : err.message); }
    return;
  }
  if ((b = x("[data-retry]"))) {
    try { await api(`/api/items/${b.dataset.retry}/retry`, { method: "POST" }); toast("Analyse relancée"); if (dlg.open) dlg.close(); await sync(); schedulePoll(); } catch (err) { toast(err.status === 0 ? "PC injoignable" : err.message); }
    return;
  }
  if ((b = x("[data-del]"))) return removeItem(b.dataset.del);
  if ((b = x("[data-v]"))) { e.preventDefault(); return openDetail(b.dataset.v); }
  if ((b = x("[data-topic-go]"))) { if (dlg.open) dlg.close(); S.topic = b.dataset.topicGo; S.uni = "all"; S.q = ""; S.full = false; S.view = "lib"; history.pushState(null, "", "#bibliotheque"); render(); return; }
  if ((b = x("[data-idea]"))) { if (dlg.open) dlg.close(); const id = "c:" + b.dataset.idea; go("map"); setTimeout(() => select(M.idx.get(id)), 60); return; }
  if ((b = x("[data-node]"))) return select(M.idx.get(b.dataset.node));
  if (x("[data-chips]")) { chipsOpen = !chipsOpen; return fitAll(); }
  if ((b = x("[data-topic]"))) { S.topic = S.topic === b.dataset.topic ? null : b.dataset.topic; S.full = false; S.q = ""; $("#q").value = ""; libUpdate(); $("#main").scrollTo({ top: 0, behavior: "smooth" }); return; }
  if ((b = x("[data-uni]"))) { S.uni = b.dataset.uni; if (S.topic && S.uni !== "all" && uniOf.get(S.topic) !== S.uni) S.topic = null; return libUpdate(); }
  if (x("[data-full]")) { S.full = !S.full; return libUpdate(); }
  if ((b = x("[data-dir]"))) { const r = b.parentElement.querySelector(".row"); return r.scrollBy({ left: +b.dataset.dir * r.clientWidth * .8 }); }
  if ((b = x("[data-ask]"))) { const q = b.dataset.ask; if (dlg.open) dlg.close(); if (S.view !== "chat") go("chat"); return send(q); }
  if ((b = x("[data-go]"))) return go(b.dataset.go);
  if (x("[data-add]")) { $("#add").showModal(); return $("#addurl").focus(); }
  if (x("[data-settings]")) return openSettings();
  if (x("[data-resync]")) { toast("Connexion au PC…"); native?.flushQueue?.(); await sync(); schedulePoll(); if (D.online === false) toast("Toujours injoignable"); return; }
  if (x("[data-new]")) return newChat();
  if (x("[data-stop]")) return stopChat();
  if ((b = x("[data-layer]"))) return mapLayer(b.dataset.layer, b);
  if ((b = x("[data-ins]"))) return applyInsight(+b.dataset.ins);
  if (x("[data-back]")) return select(null);
  if (x("[data-replay]")) return replay();
  if ((b = x("[data-zoom]"))) return mapZoom(+b.dataset.zoom);
  // réglages
  if ((b = x("[data-set]"))) {
    const k = b.dataset.set, on = b.getAttribute("aria-checked") !== "true"; b.setAttribute("aria-checked", on);
    return saveSetting({ [k]: on }, k === "keep_media" ? "videos" : k);
  }
  if (x("[data-cfg-test]") || x("[data-cfg-save]")) {
    const cfg = { url: native ? $("#cfg-url").value.trim().replace(/\/+$/, "") : CFG.url, token: $("#cfg-token").value.trim() };
    if (cfg.url && !/^https?:\/\//.test(cfg.url)) cfg.url = "http://" + cfg.url;
    SET.form = cfg; SET.msg.cfg = ["", "Test…"]; paintSettings();
    try { await api("/api/stats", {}, cfg); SET.msg.cfg = ["ok", "Connexion réussie"]; }
    catch (err) { SET.msg.cfg = ["err", err.status === 401 ? "Jeton incorrect" : err.status === 0 ? "PC injoignable : Tailscale est-il allumé sur les deux appareils\u202f?" : err.message]; }
    if (x("[data-cfg-save]")) { saveConfig(cfg.url, cfg.token); SET.form = null; await sync(); schedulePoll(); native?.flushQueue?.(); return loadSettings(); }
    return paintSettings();
  }
  if (x("[data-save-ai]")) {
    const body = { profile: $("#k-profile").value }; const g = $("#k-gemini").value.trim(), q = $("#k-groq").value.trim();
    if (g) body.gemini = g; if (q) body.groq = q;
    await saveSetting(body, "ai");
    if (!SET.msg.ai) { SET.msg.ai = ["ok", SET.data.providers?.length ? `Enregistré. En service : ${andList(SET.data.providers)}.` : "Enregistré."]; paintSettings(); sync(); }
    return;
  }
  if ((b = x("[data-claude]"))) {
    b.disabled = true; b.textContent = "Branchement…";
    try { const r = await api(`/api/claude/${b.dataset.claude}`, { method: "POST", timeout: 60000 }); SET.msg.claude = ["ok", r.message]; }
    catch (err) { SET.msg.claude = ["err", err.message]; }
    try { SET.claude = await api("/api/claude", { timeout: 25000 }); } catch {}
    return paintSettings();
  }
  if ((b = x("[data-open]"))) { try { await api("/api/open", { method: "POST", body: { target: b.dataset.open } }); } catch (err) { toast(err.message); } return; }
  if ((b = x("[data-skauto]"))) { SET.msg.claude = null; return saveSetting({ skills_auto: b.dataset.skauto }, "claude"); }
  if ((b = x("[data-backup-now]"))) {
    b.disabled = true; SET.msg.backup = ["", "Sauvegarde en cours…"]; paintSettings();
    try {
      const r = await api("/api/backup", { method: "POST", timeout: 300000 });
      SET.data.backup = r.backup;
      SET.msg.backup = ["ok", `Sauvegardé : ${size(r.done.bytes)}${r.done.media_new ? `, plus ${plural(r.done.media_new, "copie de vidéo ou miniature", "copies de vidéos et miniatures")} (${size(r.done.media_bytes)})` : ""}.`];
    } catch (err) { SET.msg.backup = ["err", err.message]; }
    return paintSettings();
  }
  if (x("[data-backup-folder]")) {
    try {
      const r = await api("/api/backup/folder", { method: "POST", timeout: 600000 }); // la fenêtre de Windows attend ton choix
      SET.data.backup = r.backup; SET.msg.backup = r.changed ? ["ok", "Dossier changé : les prochaines sauvegardes iront là."] : null;
    } catch (err) { SET.msg.backup = ["err", err.message]; }
    return paintSettings();
  }
  if (x("[data-clear]")) {
    const n = SET.data?.storage?.videos || 0;
    if (!(await confirmBox("Supprimer les copies des vidéos\u202f?", `${plural(n, "copie", "copies")} (${size(SET.data?.storage?.videos_bytes)}) quitte${n > 1 ? "nt" : ""} ton PC. Tes fiches restent intactes. Pense à couper la copie si tu ne veux plus en garder.`))) return;
    try { const r = await api("/api/storage/clear", { method: "POST" }); SET.data.storage = r.storage; SET.msg.videos = ["ok", `${plural(r.removed, "copie supprimée", "copies supprimées")}.`]; } catch (err) { SET.msg.videos = ["err", err.message]; }
    paintSettings(); return sync();
  }
});
document.addEventListener("input", (e) => {
  if (e.target.id === "q") { S.q = e.target.value; libUpdate(); }
  else if (e.target.id === "mq") mapSearch(e.target.value);
  else if (e.target.id === "ask") { autosize(e.target); const s = $(".send"); if (s && !CH.busy) s.disabled = !e.target.value.trim(); }
});
document.addEventListener("change", (e) => {
  const t = e.target;
  if (t.dataset?.done) { done[t.checked ? "add" : "delete"](t.dataset.done); localStorage.setItem("brain.done", JSON.stringify([...done])); }
  else if (t.dataset?.note) patchItem(t.dataset.note, { user_note: t.value.trim() || null });
  else if (t.matches?.("[data-set-day]")) saveSetting({ digest_day: +t.value }, "digest");
});
document.addEventListener("scroll", (e) => { if (e.target.classList?.contains("row")) arrows(); }, true);
document.addEventListener("keydown", (e) => {
  if (dlg.open && curV?.sp === "edit" && (e.key === "ArrowRight" || e.key === "ArrowLeft") && !/^(VIDEO|TEXTAREA)$/.test(e.target.tagName)) {
    const l = editList(), n = l[l.findIndex((v) => v.id === curV.id) + (e.key === "ArrowRight" ? 1 : -1)]; if (n) { e.preventDefault(); openDetail(n.id); } return;
  }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
    e.preventDefault(); if (dlg.open) dlg.close();
    if (S.view === "tools") { $("#tq").focus(); $("#tq").select(); return; } // dans la boîte à outils, Ctrl K cherche un outil
    if (S.view !== "lib") go("lib"); $("#q").focus(); $("#q").select();
  }
  else if (e.key === "Escape" && !document.querySelector("dialog[open]") && S.view === "lib" && S.q) { S.q = ""; $("#q").value = ""; libUpdate(); }
  else if (e.key === "Escape" && !document.querySelector("dialog[open]") && S.view === "map" && (M.sel || M.focus)) { $("#mq").value = ""; select(null); }
});
$("#addform").addEventListener("submit", (e) => {
  e.preventDefault(); const url = $("#addurl").value.trim(), note = $("#addnote").value.trim(), space = $("#addspace").value; if (!url) return;
  $("#add").close(); e.target.reset(); addVideo(url, note, space);
});
document.addEventListener("visibilitychange", () => { if (!document.hidden) { native?.flushQueue?.(); sync().then(schedulePoll); } });
addEventListener("resize", () => { fitAll(); if (S.view === "lib") arrows(); });
document.fonts?.ready.then(() => fitAll()); // la largeur des noms change quand la police arrive
window.brainToast = toast;                                  // utilisé par l'app Android
window.brainRefresh = () => sync().then(schedulePoll);
window.brainOpen = (id) => { D.open = id; tryOpen(); sync(); }; // notification touchée : ouvre la fiche
function tryOpen() { if (D.open && by.has(D.open)) { const id = D.open; D.open = null; if (S.view === "map") go("lib"); openDetail(id); } }

/* ------------------------------------------------ démarrage */
async function init() {
  loadConfig();
  if (IS_PC) { try { const r = await fetch("/api/session").then((x) => x.json()); if (r.token) CFG.token = r.token; } catch {} }
  try {
    const key = CFG.url + "|" + CFG.token;
    if ((await idb.get("cfgKey")) === key) {
      (await idb.all()).forEach((i) => D.items.set(i.id, i));
      D.tax = (await idb.get("tax")) || D.tax; D.edges = (await idb.get("edges")) || []; D.tv = (await idb.get("tv")) || "";
      D.box = (await idb.get("box")) || null; D.xv = (await idb.get("xv")) || "";
    }
  } catch {}
  rebuild(); route(); tryOpen();
  if (!CFG.url || (!IS_PC && !CFG.token)) { setOnline(false); openSettings(); }
  else {
    await sync();
    if (IS_PC && D.online) { try { const s = await api("/api/settings"); if (!s.providers?.length) openSettings(); } catch {} }
  }
  schedulePoll();
  const shared = new URLSearchParams(location.search).get("add");
  if (shared) { history.replaceState(null, "", location.pathname + location.hash); $("#add").showModal(); $("#addurl").value = shared; }
}
document.addEventListener("DOMContentLoaded", init);
