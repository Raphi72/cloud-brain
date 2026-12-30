/* Cloud Brain : le chat. L'IA du PC répond à partir de tes fiches et cite chaque vidéo utilisée.
   PC injoignable : réponse de secours avec des extraits de tes fiches, trouvés sur place. */
"use strict";

const CH = { msgs: [], busy: false, ctrl: null, stopped: false };
const CHAT_STOP = new Set(["retrouve", "retrouver", "parle", "parlait", "parlent", "montre", "explique", "moi", "celle", "celui", "ou", "mec", "type", "chose", "dit", "disait", "sait", "plus", "rendre", "mettre", "avoir", "etre", "utiliser", "pourquoi", "bonne", "bon", "mieux", "faut", "peux", "veux", "dois", "tout", "tous"]);

function chatView() {
  return `<div class="chat"><div class="scroll" id="chat-scroll"></div>
    <form class="composer" id="composer"><div class="box"><textarea id="ask" rows="1" placeholder="Pose une question sur tes vidéos…" aria-label="Ta question"></textarea><button class="send" type="submit" aria-label="Envoyer" disabled>${ico("send")}</button></div>
    <p class="fine" id="chat-fine">${fineText()}</p></form></div>`;
}
const fineText = () => D.online === false ? "Le PC est injoignable : je réponds avec des extraits de tes fiches." : "L'IA répond à partir de tes fiches et cite chaque vidéo qu'elle utilise.";
function suggestions() {
  const tops = KT.filter((t) => t.id !== OTHER.id).sort((a, b) => inTopic(b.id).length - inTopic(a.id).length);
  const ideas = [...C].sort((a, b) => b.v.length - a.v.length), out = [];
  if (tops[0]) out.push(`Résume ce que j'ai appris sur «\u00a0${tops[0].name}\u00a0»`);
  if (ideas[0]) out.push(`Que disent mes vidéos sur «\u00a0${ideas[0].name}\u00a0»\u202f?`);
  out.push("Qu'est-ce qui revient le plus dans mes vidéos\u202f?", "Qu'est-ce que je devrais tester en premier\u202f?");
  if (tops[1]) out.push(`Résume ce que j'ai appris sur «\u00a0${tops[1].name}\u00a0»`);
  out.push("Quels outils reviennent le plus souvent\u202f?");
  return out.slice(0, 6);
}
function thread() {
  const s = $("#chat-scroll"); if (!s) return;
  s.innerHTML = `<div class="chat-top">${CH.msgs.length ? `<button class="btn" data-new>${ico("plus")}Nouvelle conversation</button>` : ""}</div>` + (CH.msgs.length
    ? `<div class="msgs">${CH.msgs.map((m, i) => m.role === "me" ? `<div class="me">${esc(m.text)}</div>` : `<div class="ai" data-i="${i}">${aiInner(m, i)}</div>`).join("")}</div>`
    : `<div class="hello"><h1>Qu'est-ce que tu veux savoir\u202f?</h1>${K.length ? `<p>Je réponds à partir de tes ${plural(K.length, "vidéo")}, et je cite chaque vidéo que j'utilise.</p>` : noData() ? `<div class="empty">${noPc("Le chat répond")}</div>` : "<p>Dès que tu auras partagé des vidéos, je répondrai à partir de leurs fiches.</p>"}
      ${K.length ? `<div class="sugg">${suggestions().map((x) => `<button data-ask="${esc(x)}">${esc(x)}</button>`).join("")}</div>` : ""}</div>`);
}
/** Les identifiants cités par l'IA, [a1b2c3d4e5f6], deviennent des renvois numérotés vers les fiches. */
function cites(raw) {
  const src = [];
  const text = String(raw || "").replace(/\[(?:id\s*:?\s*)?([0-9a-f]{12}(?:\s*[,;/]\s*(?:id\s*:?\s*)?[0-9a-f]{12})*)\]/gi, (_, g) => g.split(/[,;/]/)
    .map((x) => x.replace(/id\s*:?\s*/i, "").trim().toLowerCase()).filter((id) => by.has(id))
    .map((id) => { let k = src.indexOf(id); if (k < 0) k = src.push(id) - 1; return `[${k + 1}]`; }).join(" "));
  return { text, src };
}
function aiInner(m, i) {
  const { text, src } = cites(m.md); if (m.kind !== "find") m.src = src;
  const body = m.typing ? `<div class="typing" aria-label="Réflexion en cours"><span></span><span></span><span></span></div>`
    : `<div class="txt">${md(text, m.src, !m.done)}${m.done ? "" : `<span class="caret"></span>`}</div>${m.error ? `<p class="st err">${esc(m.error)}</p>` : ""}${m.done ? extras(m, i) : ""}`;
  return `<svg class="av" viewBox="0 0 32 32" aria-hidden="true"><use href="#logo"/></svg><div class="body">${body}</div>`;
}
function extras(m, i) {
  const ids = m.src.filter((id) => by.has(id));
  const found = m.kind === "find" ? `<div class="found">${ids.map((id) => card(by.get(id))).join("")}</div>`
    : ids.length ? `<div class="srcs">${ids.map((id, k) => `<button class="src" data-v="${id}"><span class="k">${k + 1}</span>${cover(by.get(id))}<span>${esc(short(by.get(id).t, 62))}</span></button>`).join("")}</div>` : "";
  const note = m.kind === "local" ? "PC injoignable : extraits de tes fiches. L'IA répondra quand il sera allumé." : m.model ? `Réponse de ${m.model}` : "";
  return `${found}${m.md ? `<div class="msg-foot"><button class="mini-btn" data-copy="${i}">${ico("copy")}Copier</button>${note ? `<span>${esc(note)}</span>` : ""}</div>` : ""}`;
}
function md(text, src = [], streaming, noCite) {
  let t = String(text || "");
  if (streaming) { t = t.replace(/\[[^\]\n]*$/, ""); if ((t.match(/\*\*/g) || []).length % 2) t = t.replace(/\*\*(?![\s\S]*\*\*)/, ""); }
  const inline = (s) => esc(s).replace(/`([^`]+)`/g, "<code>$1</code>").replace(/\*\*(.+?)\*\*/g, "<strong>$1</strong>")
    .replace(/\[(\d+)\]/g, (x, n) => noCite ? x : src[n - 1] && by.has(src[n - 1]) ? `<button class="cite" data-v="${src[n - 1]}" title="${esc(by.get(src[n - 1]).t)}">${n}</button>` : "");
  const out = []; let lst = null, code = null;
  const close = () => { if (lst) { out.push(`</${lst}>`); lst = null; } };
  for (const line of t.split("\n")) {
    if (/^\s*```/.test(line)) { if (code === null) { close(); code = []; } else { out.push(block(code)); code = null; } continue; }
    if (code !== null) { code.push(line); continue; }
    const li = line.match(/^\s*([-*•]|\d+[.)])\s+(.*)/);
    if (li) { const tag = /\d/.test(li[1]) ? "ol" : "ul"; if (lst !== tag) { close(); out.push(`<${tag}>`); lst = tag; } out.push(`<li>${inline(li[2])}</li>`); continue; }
    close();
    const h = line.match(/^#{1,6}\s+(.*)/);
    if (h) out.push(`<h4>${inline(h[1])}</h4>`); else if (line.trim()) out.push(`<p>${inline(line)}</p>`);
  }
  close(); if (code !== null) out.push(block(code));
  return out.join("");
}
const block = (lines) => { const c = lines.join("\n"); return `<pre><code>${esc(c)}</code><button class="cp" data-copytext="${esc(c)}">Copier</button></pre>`; };
const plain = (s) => cites(s).text.replace(/\*\*/g, "").replace(/\s?\[\d+\]/g, "");
function copyAnswer(i, btn) { const m = CH.msgs[i]; if (m) copy(plain(m.md), "Réponse copiée", btn); }

/* ------------------------------------------------ envoi */
async function streamChat(messages, onText) {
  const ctrl = CH.ctrl = new AbortController();
  let res;
  try {
    res = await fetch(CFG.url + "/api/chat", { method: "POST", signal: ctrl.signal, headers: { "Content-Type": "application/json", "X-Brain-Token": CFG.token }, body: JSON.stringify({ messages }) });
  } catch (e) { if (e.name === "AbortError") throw e; throw Object.assign(new Error("PC injoignable"), { status: 0 }); }
  if (!res.ok) { const d = await res.json().catch(() => ({})); throw Object.assign(new Error(d.detail || `Erreur ${res.status}`), { status: res.status }); }
  const reader = res.body.getReader(), dec = new TextDecoder(); let buf = "", model = "";
  try {
    for (;;) {
      const { value, done } = await reader.read(); if (done) break;
      buf += dec.decode(value, { stream: true }).replace(/\r\n/g, "\n");
      let k;
      while ((k = buf.indexOf("\n\n")) >= 0) {
        const block = buf.slice(0, k); buf = buf.slice(k + 2);
        for (const line of block.split("\n")) {
          if (!line.startsWith("data:")) continue;
          let ev; try { ev = JSON.parse(line.slice(5).trim()); } catch { continue; }
          if (ev.t) onText(ev.t); else if (ev.error) throw Object.assign(new Error(ev.error), { status: 503 }); else if (ev.done) model = ev.model || "";
        }
      }
    }
  } catch (e) { if (e.name === "AbortError" || e.status) throw e; throw Object.assign(new Error("La connexion au PC a été coupée."), { status: -1 }); }
  return model;
}
let paintQ = 0;
const nearBottom = () => { const s = $("#chat-scroll"); return !s || s.scrollHeight - s.scrollTop - s.clientHeight < 140; };
function paintSoon(i) { if (paintQ) return; paintQ = requestAnimationFrame(() => { paintQ = 0; const stick = nearBottom(); paint(i); if (stick) toBottom(); }); }
function paint(i) { const el = $(`.ai[data-i="${i}"]`); if (el) el.innerHTML = aiInner(CH.msgs[i], i); }
function toBottom() { const s = $("#chat-scroll"); if (s) s.scrollTop = s.scrollHeight; }
function autosize(t) { t.style.height = "auto"; t.style.height = Math.min(t.scrollHeight, 200) + "px"; }
function busyUI(on) {
  const b = $(".send"); if (!b) return;
  if (on) { b.type = "button"; b.disabled = false; b.dataset.stop = ""; b.setAttribute("aria-label", "Arrêter la réponse"); b.innerHTML = ico("stop"); }
  else { b.type = "submit"; delete b.dataset.stop; b.setAttribute("aria-label", "Envoyer"); b.innerHTML = ico("send"); b.disabled = !$("#ask")?.value.trim(); }
}
async function send(q) {
  q = String(q || "").trim(); if (!q || CH.busy) return;
  const history = CH.msgs.filter((x) => (x.role === "me" ? x.text : x.md) && x.kind !== "local").slice(-12).map((x) => x.role === "me" ? { role: "user", text: x.text } : { role: "assistant", text: x.md });
  CH.msgs.push({ role: "me", text: q });
  const m = { role: "ai", md: "", src: [], typing: true, done: false, kind: "ai", model: "" }, i = CH.msgs.push(m) - 1;
  CH.busy = true; CH.stopped = false; thread(); toBottom(); busyUI(true);
  history.push({ role: "user", text: q });
  try {
    if (!CFG.url || !K.length) throw Object.assign(new Error("hors ligne"), { status: 0 });
    m.model = await streamChat(history, (chunk) => { m.typing = false; m.md += chunk; paintSoon(i); });
    if (!m.md) m.error = "L'IA n'a rien répondu. Réessaie dans un instant.";
  } catch (e) {
    if (e.name === "AbortError") { if (!m.md) m.md = "Réponse arrêtée."; }
    else if (e.status === 0 && !m.md) Object.assign(m, localAnswer(q));
    else m.error = e.status === 503 ? `L'IA est indisponible : ${e.message}` : e.message;
  }
  m.typing = false; m.done = true; CH.busy = false; CH.ctrl = null;
  cancelAnimationFrame(paintQ); paintQ = 0;
  const stick = nearBottom(); paint(i); if (stick) toBottom(); busyUI(false);
}
function stopChat() { CH.stopped = true; CH.ctrl?.abort(); }
function newChat() { if (CH.busy) stopChat(); CH.msgs = []; thread(); $("#ask")?.focus(); }
function chatRefresh() {
  const f = $("#chat-fine"); if (f) f.textContent = fineText();
  if (!CH.busy) thread();
}
function bindChat() {
  const f = $("#composer"), t = $("#ask");
  f.onsubmit = (e) => { e.preventDefault(); const q = t.value.trim(); if (!q || CH.busy) return; t.value = ""; autosize(t); send(q); };
  t.onkeydown = (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); f.requestSubmit(); } };
  thread(); toBottom(); if (CH.busy) busyUI(true);
  if (innerWidth > 820) t.focus({ preventScroll: true });
}

/* ------------------------------------------------ réponse de secours, sans le PC */
function localAnswer(q) {
  const nq = nrm(q), terms = words(q).filter((w) => !STOP.has(w) && !CHAT_STOP.has(w)).join(" ");
  if (/\b(explique|c'?est quoi|qu'?est-ce que|definis|definition)\b/.test(nq)) {
    const c = C.find((c) => [c.name, ...c.alias].some((a) => a && nq.includes(nrm(a))));
    if (c) return { kind: "local", md: `**${c.name}** : ${c.def}\n\nCe que tes vidéos en disent :\n\n${c.says.map(([x, ids]) => `- ${x} ${ids.map((id) => `[${id}]`).join(" ")}`).join("\n")}` };
  }
  if (/\b(retrouve|retrouver|quelle video|la video (qui|ou|sur|avec|de|du))\b/.test(nq)) {
    const hits = terms ? search(terms).hits.slice(0, 3) : [];
    return hits.length ? { kind: "find", src: hits.map((v) => v.id), md: hits.length > 1 ? "Les vidéos qui correspondent le mieux à ta description :" : "C'est sûrement celle-ci :" }
      : { kind: "local", md: "Je ne la retrouve pas. Essaie avec un mot qu'on entend dans la vidéo, ou le nom du créateur." };
  }
  const { hits, set } = search(terms || q);
  if (!hits.length) return { kind: "local", md: "Je ne trouve rien là-dessus dans tes fiches. Essaie avec d'autres mots." };
  const cand = [];
  hits.slice(0, 6).forEach((v, rank) => [v.r, ...v.p, ...v.a.map((a) => `${a[0]} : ${a[1]}`), v.w].forEach((s) => {
    if (!s) return; const n = new Set(words(s).map(stem).filter((x) => set.has(x))).size;
    if (n) cand.push({ s: s.replace(/\s+/g, " ").trim(), id: v.id, score: n * 10 - rank * 3 - s.length / 120 });
  }));
  cand.sort((a, b) => b.score - a.score);
  const pick = [], per = {};
  for (const c of cand) { if (pick.length >= 4) break; if (pick.some((p) => p.s === c.s) || (per[c.id] = (per[c.id] || 0) + 1) > 2) continue; pick.push(c); }
  return { kind: "local", md: "Voici ce que tes fiches disent là-dessus :\n\n" + pick.map((p) => `- ${p.s} [${p.id}]`).join("\n") };
}
