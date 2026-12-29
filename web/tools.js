/* Cloud Brain : la boîte à outils. Tes sites et outils dev & design rangés par catégorie, avec ceux repérés
   dans tes vidéos, et un assistant qui choisit dans ta boîte selon ce que tu veux faire. */
"use strict";

const TS = { q: "", cat: "all", need: "", rec: null, busy: false, err: null, req: 0, open: null, edit: null, hors: false, stale: false };
let TB = [], TBY = new Map(), TCAT = [], TCATS = new Map(), TIDX = [];
const TEX = ["de l'inspiration pour une landing page", "des composants React animés", "animer un site au scroll", "une palette de couleurs", "un fond animé pour ma page d'accueil"];

const tLink = (t) => t.url || (t.repo ? `https://github.com/${t.repo}` : t.npm ? `https://www.npmjs.com/package/${t.npm}` : "");
const tHost = (u) => { try { return new URL(u).hostname.replace(/^www\./, ""); } catch { return ""; } };
const kStars = (n) => n >= 1000 ? `${(n / 1000).toFixed(n < 10000 ? 1 : 0).replace(".", ",")}\u202fk` : String(n);
const tErr = (e) => e.status === 0 ? "PC injoignable : réessaie quand il est allumé" : e.message;
function tInitials(name) {
  const w = String(name || "").replace(/[^\p{L}\p{N}]+/gu, " ").trim().split(" ").filter(Boolean);
  return (w.length > 1 ? w[0][0] + w[1][0] : (w[0] || "?").slice(0, 2)).toUpperCase();
}

/* ------------------------------------------------ données */
function toolsRebuild() {
  const box = D.box || {};
  TCAT = list(box.cats); TCATS = new Map(TCAT.map((c) => [c.id, c]));
  TB = list(box.tools).map((t) => ({ ...t, tags: list(t.tags).map(String), videos: list(t.videos).filter((id) => by.has(id)), link: tLink(t) }));
  TBY = new Map(TB.map((t) => [t.id, t]));
  TIDX = TB.map((t) => {
    const m = new Map();
    [[t.name, 8], [t.tags.join(" "), 5], [TCATS.get(t.cat)?.name || "", 4], [t.blurb, 3], [t.note, 3], [t.description, 2], [tHost(t.link), 2], [t.kind, 1]]
      .forEach(([s, w]) => words(s).forEach((x) => { const k = stem(x); if ((m.get(k) || 0) < w) m.set(k, w); }));
    return m;
  });
  if (TS.open && !TBY.has(TS.open)) TS.open = null;
  if (TS.edit && !TBY.has(TS.edit)) TS.edit = null;
}
/** Outil d'une vidéo pas encore passé par la vérification. */
const tChecking = (t) => !t.box && t.src === "" && !t.verdict && t.cat && t.cat !== "hors";
/** Pourquoi un outil est hors de la boîte, quand la vérification l'a recalé. */
const tWhy = (t) => t.box || !t.verdict || t.verdict === "ok" ? "" : t.why || (t.verdict === "nosite" ? "Site officiel introuvable" : "Pas un outil clairement identifié");
/** Un outil que tu viens d'ajouter attend sa catégorie : la synchro passe en rythme rapide quelques minutes. */
const toolsPending = () => TB.some((t) => t.src === "ajout" && (!TCATS.has(t.cat) || !t.blurb) && Date.now() / 1000 - (t.at || 0) < 180);

/* Recherche par mots-clés : la même tolérance que la bibliothèque (fautes, mots proches). */
function toolSearch(q) {
  let w = words(q).filter((x) => !STOP.has(x)); if (!w.length) w = words(q);
  w = [...new Set(w.map(stem))];
  const pool = TB.map((t, i) => [t, i]).filter(([t]) => t.box || TS.hors);
  if (!w.length || !pool.length) return { hits: [], set: new Set() };
  const set = new Set(), score = new Map();
  w.forEach((x) => {
    const syn = near.get(x) || [];
    pool.forEach(([t, i]) => {
      let b = 0;
      TIDX[i].forEach((wt, k) => {
        const f = k === x ? 1 : x.length > 2 && k.startsWith(x) ? .8 : syn.includes(k) ? .42 : x.length > 4 && closeTo(x, k, x.length > 7 ? 2 : 1) ? .6 : 0;
        if (f) { set.add(k); b = Math.max(b, f * wt); }
      });
      if (b) { const s = score.get(t.id) || [0, 0]; s[0] += b; s[1]++; score.set(t.id, s); }
    });
  });
  const need = Math.ceil(w.length * .6);
  const hits = [...score].filter(([, s]) => s[1] >= need).sort((a, b) => b[1][1] - a[1][1] || b[1][0] - a[1][0]).map(([id]) => TBY.get(id));
  return { hits, set };
}

/* ------------------------------------------------ vue */
function toolsShell() {
  return `<div class="lib tbx"><header class="head"><h1>Boîte à outils</h1>${connHTML()}
    <label class="search">${ico("find")}<input id="tq" type="search" placeholder="Chercher un outil" autocomplete="off" spellcheck="false" aria-label="Chercher dans la boîte à outils"><kbd>Ctrl K</kbd></label>
    <button class="btn main" data-taddopen aria-label="Ajouter un outil">${ico("plus")}<span>Ajouter</span></button></header>
    <form class="asker" id="asker"><div class="box"><textarea id="need" rows="1" placeholder="Décris ce que tu veux faire, l'IA choisit dans ta boîte" aria-label="Ce que tu veux faire" spellcheck="false"></textarea><button class="send" type="submit" aria-label="Trouver les outils" disabled>${ico("send")}</button></div></form>
    <p class="exs" id="exs"></p>
    <div class="topnav"><div class="chips" id="tchips" aria-label="Catégories"></div></div>
    <div id="tools-body"></div></div>`;
}
function toolsMount() {
  const q = $("#tq"), n = $("#need");
  q.value = TS.q; n.value = TS.need;
  if (typeof autosize === "function") autosize(n);
  toolsUpdate(true);
}
/** Redessine la vue. Sans « force », attend que tu aies fini d'écrire une note ou une modification. */
function toolsUpdate(force) {
  const body = $("#tools-body"); if (!body) return;
  if (!force && document.activeElement?.closest?.(".tdet")) { TS.stale = true; return; }
  TS.stale = false;
  const inBox = TB.filter((t) => t.box), counts = new Map();
  inBox.forEach((t) => counts.set(t.cat, (counts.get(t.cat) || 0) + 1));
  const cats = TCAT.filter((c) => counts.get(c.id));
  if (TS.cat !== "all" && !counts.get(TS.cat)) TS.cat = "all";
  $("#tchips").innerHTML = inBox.length ? [`<button class="chip" data-tcat="all" aria-pressed="${TS.cat === "all"}">Tout <span class="n">${inBox.length}</span></button>`,
    ...cats.map((c) => `<button class="chip" data-tcat="${c.id}" aria-pressed="${TS.cat === c.id}"><i class="dot" style="--c:${c.color}"></i>${esc(c.name)} <span class="n">${counts.get(c.id)}</span></button>`)].join("") : "";
  fitChips($("#tchips"));
  const showEx = !TS.busy && !TS.rec && !TS.err && inBox.length > 0;
  const ex = $("#exs"); ex.hidden = !showEx;
  ex.innerHTML = showEx ? `<span>Par exemple :</span>${TEX.map((x) => `<button class="lnk" type="button" data-tex="${esc(x)}">${esc(x)}</button>`).join(`<span aria-hidden="true">·</span>`)}` : "";
  const send = $(".asker .send"); if (send) send.disabled = TS.busy || !$("#need").value.trim();
  const q = TS.q.trim();
  body.innerHTML = TS.busy || TS.rec || TS.err ? recView() : q ? tResults(q) : boxView(inBox, cats);
}
function boxView(inBox, cats) {
  if (!TB.length) {
    if (!IS_PC && D.online !== true) return `<div class="empty">${noPc("Ta boîte à outils s'affiche")}</div>`;
    return `<div class="empty"><b>Ta boîte à outils est vide</b>Ajoute le lien d'un site ou d'un dépôt GitHub. Depuis ton téléphone, partage-le vers Cloud Brain : il arrive ici, rangé dans une catégorie.
      <div class="acts"><button class="btn main" data-taddopen>${ico("plus")}Ajouter un outil</button></div></div>`;
  }
  const out = [], pending = inBox.filter((t) => !TCATS.has(t.cat));
  if (pending.length && TS.cat === "all") out.push(tSection(null, "En cours de rangement", pending, "L'IA leur trouve une catégorie et une description."));
  cats.filter((c) => TS.cat === "all" || TS.cat === c.id).forEach((c) => out.push(tSection(c, c.name, inBox.filter((t) => t.cat === c.id))));
  // Les outils des vidéos pas encore vérifiés (un vrai outil, avec un site officiel qui existe) attendent à part.
  const checking = TB.filter(tChecking), hors = TB.filter((t) => !t.box && !tChecking(t));
  if (TS.cat === "all" && checking.length) out.push(`<p class="sub thors"><i class="spin" aria-hidden="true"></i> ${plural(checking.length, "outil repéré dans tes vidéos est", "outils repérés dans tes vidéos sont")} en cours de vérification : il${checking.length > 1 ? "s entrent" : " entre"} dans la boîte une fois son site officiel trouvé et vérifié.</p>`);
  if (TS.cat === "all" && hors.length) {
    out.push(TS.hors
      ? tSection(null, "Hors de la boîte", hors, `Pas de vrais outils, pas de site officiel vérifié, ou sans rapport avec le dev et le design. Ouvre la fiche d'un outil pour le remettre dans la boîte. <button class="lnk" data-thors>Masquer</button>`)
      : `<p class="sub thors">${plural(hors.length, "autre outil est resté", "autres outils sont restés")} hors de la boîte (${esc(hors.slice(0, 3).map((t) => t.name).join(", "))}${hors.length > 3 ? "…" : ""}) : pas de vrais outils, pas de site officiel vérifié, ou sans rapport avec le dev et le design. <button class="lnk" data-thors>Les voir</button></p>`);
  }
  return out.join("");
}
function tSection(c, name, tools, lead) {
  return `<section class="sec tsec"><div class="sec-h">${c ? `<i class="dot" style="--c:${c.color}"></i>` : ""}<h2>${esc(name)}</h2><span class="n">${tools.length}</span></div>
    ${lead ? `<p class="sub tlead">${lead}</p>` : ""}<div class="tlist">${tools.map((t) => tRow(t)).join("")}</div></section>`;
}
function tIcon(t) {
  const h = tHost(t.link), search = /(^|\.)google\.[a-z.]+$/.test(h) && /\/search/.test(t.link);
  const img = h && !search ? `<img src="${CFG.url}/api/icon/${encodeURIComponent(h)}?token=${encodeURIComponent(CFG.token)}" alt="" loading="lazy" decoding="async">` : "";
  return `<span class="tic" aria-hidden="true">${esc(tInitials(t.name))}${img}</span>`;
}
function tRow(t, o = {}) {
  const open = TS.open === t.id, c = TCATS.get(t.cat), nv = t.videos.length;
  const why = tWhy(t), desc = why || t.blurb || t.description || (t.box && !c ? "L'IA le range…" : tHost(t.link));
  const hl = (s) => o.set ? glow(s, o.set) : esc(s);
  // En liste sur une colonne (recherche, assistant), chaque case garde sa place pour que les colonnes s'alignent.
  const cell = (on, html) => on ? html : o.cat ? "<span></span>" : "";
  const meta = [
    o.cat ? (c ? `<span class="tcat"><i class="dot" style="--c:${c.color}"></i>${esc(c.name)}</span>` : `<span class="tcat"></span>`) : "",
    cell(nv, `<span title="${esc(nv > 1 ? `Cité dans ${nv} de tes vidéos` : "Cité dans une de tes vidéos")}">${ico("play")}${nv}</span>`),
    cell(t.repo && t.status === "ok" && t.stars != null, `<span class="ts" title="${fmt(t.stars)} étoiles sur GitHub">${ico("star")}${kStars(t.stars)}</span>`),
  ].join("");
  const inner = `${tIcon(t)}<span class="tt"><b><span class="tn">${hl(t.name)}</span>${t.link ? ico("ext") : ""}</b><small>${hl(desc)}</small>${o.reason ? `<span class="treason">${esc(o.reason)}</span>` : ""}</span>`;
  return `<div class="trow${open ? " open" : ""}" data-tid="${esc(t.id)}">
    ${t.link ? `<button class="tmain" data-ext="${esc(t.link)}" title="Ouvrir ${esc(tHost(t.link) || t.name)}">${inner}</button>` : `<div class="tmain">${inner}</div>`}
    <span class="tmeta">${meta}</span>
    <button class="icon tmore" data-tmore="${esc(t.id)}" aria-expanded="${open}" aria-label="${open ? "Fermer" : "Ouvrir"} la fiche de ${esc(t.name)}">${ico("down")}</button>
    ${open ? tDetail(t) : ""}</div>`;
}
function tDetail(t) {
  if (TS.edit === t.id) {
    return `<div class="tdet"><form class="tedit" data-tform="${esc(t.id)}">
      <label class="field"><span>Nom</span><input name="name" value="${esc(t.name)}" required autocomplete="off"></label>
      <label class="field"><span>Lien</span><input name="url" type="url" value="${esc(t.url)}" placeholder="https://…" autocomplete="off" spellcheck="false"></label>
      <label class="field wide"><span>Description</span><textarea name="blurb" rows="2">${esc(t.blurb || t.description)}</textarea></label>
      <label class="field wide"><span>Mots-clés, séparés par des virgules</span><input name="tags" value="${esc(t.tags.join(", "))}" autocomplete="off"></label>
      <div class="acts wide"><button class="btn" type="button" data-tcancel>Annuler</button><button class="btn main" type="submit">Enregistrer</button></div></form></div>`;
  }
  const c = TCATS.get(t.cat), f = [];
  if (t.repo && t.status === "ok" && t.stars != null) f.push(`<span class="stars">${ico("star")}${fmt(t.stars)} étoiles</span>`);
  if (t.pushed_at && t.status === "ok") f.push(`<span>Mis à jour ${ago(t.pushed_at)}</span>`);
  if (t.archived) f.push(`<span class="warn">Projet archivé</span>`);
  if (t.status === "introuvable") f.push(`<span class="warn">Dépôt introuvable sur GitHub</span>`);
  if (t.status === "pending") f.push(`<span>Vérification sur GitHub en cours</span>`);
  if (f.length && t.repo) f.push(`<span>Vérifié directement sur GitHub</span>`);
  const where = t.repo ? `github.com/${t.repo}` : t.npm ? `npm · ${t.npm}` : t.link.replace(/^https?:\/\/(www\.)?/, "").replace(/\/$/, "");
  const vids = t.videos.slice(0, 6).map((id) => by.get(id));
  const said = t.blurb && t.description && nrm(t.blurb) !== nrm(t.description) ? t.description : "";
  return `<div class="tdet">
    <div class="tdm">
      ${said ? `<p>${esc(said)}</p>` : ""}
      ${where ? `<p class="where">${esc(where)}</p>` : ""}
      ${t.tags.length ? `<div class="wrap">${t.tags.map((x) => `<span class="tag">${esc(x)}</span>`).join("")}</div>` : ""}
      ${f.length ? `<div class="tfacts">${f.join("")}</div>` : ""}
      ${t.install ? `<div class="inst"><code>${esc(t.install)}</code><button class="cp2" data-copytext="${esc(t.install)}">Copier</button></div>` : ""}
      ${vids.length ? `<p class="lbl">${t.videos.length > 1 ? `Cité dans ${t.videos.length} de tes vidéos` : "Cité dans une de tes vidéos"}</p>
        <div class="rel">${vids.map((v) => `<button class="relc" data-v="${v.id}">${cover(v)}<span>${esc(short(v.t, 70))}<small>${esc(v.au || v.pl)} · ${day(v.d)}</small></span></button>`).join("")}</div>` : ""}
    </div>
    <div class="tds">
      ${t.box ? `<label class="field"><span>Catégorie</span><select data-tcatset="${esc(t.id)}">${c ? "" : `<option value="" selected disabled>À ranger</option>`}${TCAT.map((x) => `<option value="${x.id}"${x.id === t.cat ? " selected" : ""}>${esc(x.name)}</option>`).join("")}</select></label>`
        : `<div class="acts"><button class="btn sm" data-tbox="${esc(t.id)}">${ico("plus")}Remettre dans la boîte</button></div>`}
      <label class="unote"><span class="lbl">Ta note</span><textarea data-tnote="${esc(t.id)}" rows="2" placeholder="Pour quel projet, ce que tu en penses…">${esc(t.note)}</textarea></label>
      <div class="dacts"><button class="mini-btn" data-tedit="${esc(t.id)}">${ico("edit")}Modifier</button>${t.box ? `<button class="mini-btn" data-tdel="${esc(t.id)}">${ico("trash")}${t.videos.length ? "Retirer de la boîte" : "Supprimer"}</button>` : ""}</div>
    </div></div>`;
}
function recView() {
  const head = `<div class="tv-h trec-h"><h2>Pour «\u00a0${esc(short(TS.need, 90))}\u00a0»</h2><button class="btn" data-tclear>${ico("x")}Revenir à la boîte</button></div>`;
  const n = TB.filter((t) => t.box).length;
  if (TS.busy) return `<div class="trec">${head}<p class="count tbusy"><i class="spin" aria-hidden="true"></i>L'IA compare ton besoin à tes ${plural(n, "outil")}…</p>
    <div class="tlist" aria-hidden="true">${"<div class=\"trow skel\"><span class=\"tmain\"><span class=\"tic\"></span><span class=\"tt\"><b></b><small></small></span></span></div>".repeat(3)}</div></div>`;
  if (TS.err) return `<div class="trec">${head}<div class="empty"><b>L'assistant n'a pas pu répondre</b>${esc(TS.err)}<div class="acts"><button class="btn main" data-taskagain>${ico("retry")}Réessayer</button></div></div></div>`;
  const items = list(TS.rec?.items).filter((x) => TBY.has(x.id));
  if (!items.length) return `<div class="trec">${head}<div class="empty"><b>Rien dans ta boîte pour ça</b>${esc(TS.rec?.message || "")} Essaie avec d'autres mots, ou ajoute l'outil qu'il te faut.</div></div>`;
  return `<div class="trec">${head}${TS.rec.message ? `<p class="trec-msg">${esc(TS.rec.message)}</p>` : ""}
    <div class="tlist">${items.map((x) => tRow(TBY.get(x.id), { reason: x.reason, cat: true })).join("")}</div>
    <p class="sub">Choisis par ${esc(TS.rec.model || "l'IA")}, uniquement parmi tes outils.</p></div>`;
}
function tResults(q) {
  const { hits, set } = toolSearch(q);
  const ask = `<button class="bridge" data-tneed="${esc(q)}">${ico("chat")}${hits.length ? "Pas ce que tu cherches\u202f? Demander à l'assistant" : "Demander à l'assistant"}</button>`;
  if (!hits.length) return `<div class="empty"><b>Aucun outil pour «\u00a0${esc(q)}\u00a0»</b>Essaie un autre mot, ou décris ton besoin à l'assistant.</div>${ask}`;
  return `<div class="tres"><p class="count">${plural(hits.length, "outil trouvé", "outils trouvés")}</p><div class="tlist">${hits.map((t) => tRow(t, { set, cat: true })).join("")}</div>${ask}</div>`;
}

/* ------------------------------------------------ actions */
function tApply(r) {
  if (!r?.toolbox) return;
  D.box = r.toolbox; D.xv = r.xv || "";
  idb.set("box", D.box).catch(() => {}); idb.set("xv", D.xv).catch(() => {});
  toolsRebuild();
  if (S.view === "tools") toolsUpdate(true);
}
async function tSave(body) {
  try { tApply(await api("/api/tools/update", { method: "POST", body })); return true; }
  catch (e) { toast(tErr(e)); return false; }
}
function tDropRec() { TS.req++; TS.rec = null; TS.err = null; TS.busy = false; }
async function askTools(need) {
  need = String(need || "").trim(); if (!need) return;
  const n = $("#need"); if (n && n.value.trim() !== need) { n.value = need; if (typeof autosize === "function") autosize(n); }
  const q = $("#tq"); if (q) q.value = "";
  const my = ++TS.req; Object.assign(TS, { need, busy: true, rec: null, err: null, q: "", open: null, edit: null });
  toolsUpdate(true); $("#main").scrollTo({ top: 0, behavior: "smooth" });
  try {
    const r = await api("/api/tools/recommend", { method: "POST", body: { need }, timeout: 90000 });
    if (my !== TS.req) return; TS.rec = r;
  } catch (e) {
    if (my !== TS.req) return;
    TS.err = e.status === 0 ? "Le PC est injoignable. La recherche par mots-clés marche toujours ; l'assistant revient quand le PC est allumé." : e.message;
  }
  TS.busy = false;
  if (S.view === "tools") toolsUpdate(true);
}
function openAddTool() {
  $("#toolcat").innerHTML = `<option value="">L'IA choisit</option>` + TCAT.map((c) => `<option value="${c.id}"${TS.cat === c.id ? " selected" : ""}>${esc(c.name)}</option>`).join("");
  $("#addtool").showModal(); $("#toolurl").focus();
}
async function addTool(url, cat, note) {
  try {
    const r = await api("/api/tools", { method: "POST", body: { url, cat: cat || null, note: note || null }, timeout: 20000 });
    tApply(r);
    const t = TBY.get(r.id);
    toast(r.created ? `Ajouté : ${t?.name || "ton outil"}. L'IA le range…` : `Déjà dans ta boîte : ${t?.name || "cet outil"}`);
    Object.assign(TS, { q: "", cat: "all", open: r.id, edit: null }); tDropRec();
    if (S.view !== "tools") go("tools"); else { $("#tq").value = ""; toolsUpdate(true); }
    revealTool(r.id, true); schedulePoll();
  } catch (e) { toast(tErr(e)); }
}
async function tRemove(id) {
  const t = TBY.get(id); if (!t) return;
  const keep = t.videos.length > 0;
  const ok = await confirmBox(keep ? "Retirer cet outil de la boîte\u202f?" : "Supprimer cet outil\u202f?",
    keep ? `«\u00a0${t.name}\u00a0» sort de ta boîte à outils. Il reste dans la fiche des vidéos qui le citent.` : `«\u00a0${t.name}\u00a0» disparaît de ta boîte à outils, avec ta note.`, keep ? "Retirer" : "Supprimer");
  if (!ok) return;
  try { const r = await api("/api/tools/delete", { method: "POST", body: { id } }); TS.open = null; TS.edit = null; tApply(r); toast(r.deleted ? "Supprimé" : "Retiré de la boîte"); }
  catch (e) { toast(tErr(e)); }
}
/** Amène un outil sous les yeux, avec un bref surlignage. En venant d'ailleurs (carte, fiche d'une vidéo), on y saute directement. */
function revealTool(id, jump) {
  requestAnimationFrame(() => {
    const r = $(`.trow[data-tid="${CSS.escape(id)}"]`); if (!r) return;
    r.scrollIntoView({ block: "center", behavior: jump ? "auto" : "smooth" });
    r.classList.remove("flash"); void r.offsetWidth; r.classList.add("flash");
  });
}
/** Ouvre un outil dans la boîte, sa fiche dépliée, d'où qu'on vienne. */
function openToolInBox(id) {
  if (dlg.open) dlg.close();
  Object.assign(TS, { q: "", cat: "all", open: id, edit: null }); tDropRec();
  if (S.view !== "tools") go("tools"); else toolsUpdate(true);
  revealTool(id, true);
}
function focusMore(id) { $(`[data-tmore="${CSS.escape(id)}"]`)?.focus({ preventScroll: true }); }

document.addEventListener("click", async (e) => {
  const x = (s) => e.target.closest(s); let b;
  if (x("[data-tclose]")) return $("#addtool").close();
  if (x("[data-taddopen]")) return openAddTool();
  if ((b = x("[data-tgo]"))) return openToolInBox(b.dataset.tgo); // depuis la fiche d'une vidéo ou la carte
  if ((b = x("[data-tcatgo]"))) { // depuis la carte : une catégorie, dans la boîte
    Object.assign(TS, { q: "", cat: b.dataset.tcatgo, open: null, edit: null }); tDropRec();
    if (S.view !== "tools") go("tools"); else toolsUpdate(true);
    return;
  }
  if (S.view !== "tools") return;
  if ((b = x("[data-tmore]"))) { const id = b.dataset.tmore; TS.open = TS.open === id ? null : id; TS.edit = null; toolsUpdate(true); focusMore(id); if (TS.open) $(`.trow[data-tid="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "nearest", behavior: "smooth" }); return; }
  if ((b = x("[data-tcat]"))) { TS.cat = b.dataset.tcat; TS.q = ""; $("#tq").value = ""; tDropRec(); toolsUpdate(true); $("#main").scrollTo({ top: 0, behavior: "smooth" }); return; }
  if ((b = x("[data-tex]"))) { const v = b.dataset.tex; return askTools(v[0].toUpperCase() + v.slice(1)); }
  if ((b = x("[data-tneed]"))) return askTools(b.dataset.tneed);
  if (x("[data-taskagain]")) return askTools(TS.need);
  if (x("[data-tclear]")) { tDropRec(); TS.need = ""; const n = $("#need"); n.value = ""; if (typeof autosize === "function") autosize(n); toolsUpdate(true); return; }
  if (x("[data-thors]")) { TS.hors = !TS.hors; return toolsUpdate(true); }
  if ((b = x("[data-tedit]"))) { TS.edit = b.dataset.tedit; toolsUpdate(true); return $(".tedit input")?.focus(); }
  if (x("[data-tcancel]")) { const id = TS.edit; TS.edit = null; toolsUpdate(true); return focusMore(id); }
  if ((b = x("[data-tdel]"))) return tRemove(b.dataset.tdel);
  if ((b = x("[data-tbox]"))) { const id = b.dataset.tbox; if (await tSave({ id, box: true })) { toast("Remis dans la boîte"); revealTool(id); } return; }
});
document.addEventListener("input", (e) => {
  if (e.target.id === "tq") { TS.q = e.target.value; if (TS.q.trim()) tDropRec(); toolsUpdate(true); }
  else if (e.target.id === "need") { if (typeof autosize === "function") autosize(e.target); const s = $(".asker .send"); if (s) s.disabled = TS.busy || !e.target.value.trim(); }
});
document.addEventListener("change", async (e) => {
  const t = e.target;
  if (t.dataset?.tcatset) { const id = t.dataset.tcatset, c = TCATS.get(t.value); if (await tSave({ id, cat: t.value })) { toast(`Rangé dans «\u00a0${c?.name || t.value}\u00a0»`); revealTool(id); } }
  else if (t.dataset?.tnote !== undefined && t.dataset.tnote) tSave({ id: t.dataset.tnote, note: t.value.trim() });
});
document.addEventListener("submit", async (e) => {
  const f = e.target;
  if (f.id === "asker") { e.preventDefault(); return askTools($("#need").value); }
  if (f.id === "addtoolform") {
    e.preventDefault(); const url = $("#toolurl").value.trim(); if (!url) return;
    const cat = $("#toolcat").value, note = $("#toolnote").value.trim(); $("#addtool").close(); f.reset(); return addTool(url, cat, note);
  }
  if (f.dataset?.tform) {
    e.preventDefault(); const id = f.dataset.tform, d = new FormData(f);
    const ok = await tSave({ id, name: String(d.get("name") || ""), blurb: String(d.get("blurb") || ""), url: String(d.get("url") || ""), tags: String(d.get("tags") || "").split(",").map((x) => x.trim()).filter(Boolean) });
    if (ok) { TS.edit = null; toolsUpdate(true); focusMore(id); toast("Enregistré"); }
  }
});
document.addEventListener("keydown", (e) => {
  if (e.target.id === "need" && e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); return askTools(e.target.value); }
  if (e.key !== "Escape" || S.view !== "tools" || document.querySelector("dialog[open]")) return;
  if (TS.edit) { const id = TS.edit; TS.edit = null; toolsUpdate(true); focusMore(id); }
  else if (TS.q) { TS.q = ""; $("#tq").value = ""; toolsUpdate(true); }
  else if (TS.busy || TS.rec || TS.err) { tDropRec(); toolsUpdate(true); }
  else if (TS.open) { const id = TS.open; TS.open = null; toolsUpdate(true); focusMore(id); }
});
// Une synchro arrivée pendant que tu écrivais : la vue se met à jour quand tu as fini.
document.addEventListener("focusout", () => { if (TS.stale) setTimeout(() => { if (TS.stale && !document.activeElement?.closest?.(".tdet")) toolsUpdate(); }, 0); });
