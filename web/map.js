/* Cloud Brain : la carte. Un graphe à la Obsidian : chaque vidéo, idée, sujet et outil est un point, relié à ce qui
   lui est vraiment lié, et chaque lien dit pourquoi. On s'y promène de proche en proche, à plat ou en 3D. */
"use strict";

/* ------------------------------------------------ réglages de la carte, gardés d'une fois sur l'autre */
const MS_DEF = { mode: "2d", near: true, labels: 1, size: 50, repel: 50, dist: 50, center: 50, spin: true };
const MS = (() => { try { return { ...MS_DEF, ...JSON.parse(localStorage.getItem("brain.map") || "{}") }; } catch { return { ...MS_DEF }; } })();
const saveMS = () => { try { localStorage.setItem("brain.map", JSON.stringify(MS)); } catch {} };

const M = {
  on: false, built: false, stale: false, nodes: [], links: [], idx: new Map(), deg: new Map(),
  cam: { x: 0, y: 0, k: 1 }, goal: null,                                              // vue à plat
  c3: { yaw: .55, pitch: -.3, dist: 1500, tx: 0, ty: 0, tz: 0, f: 900 }, goal3: null, // vue en 3D (caméra en orbite)
  alpha: 0, hover: null, hoverLink: null, sel: null, focus: null, insight: null, local: false, depth: 1,
  layers: { video: true, idea: true, topic: true, tool: true },
  w: 0, h: 0, cx: 0, cy: 0, dpr: 1, panelW: 0, ctx: null, raf: 0, ptr: new Map(), drag: null, pinch: null, timer: 0,
  col: {}, imgs: new Map(), timgs: new Map(), dirty: true, framed: false, ro: null, idle: 0,
};
let INS = null;
const D3 = () => MS.mode === "3d";
const showable = (n) => n.vis && M.layers[n.type === "cat" ? "tool" : n.type];
const shown = (n) => showable(n) && (!M.local || n.loc);
const linkOn = (l) => shown(l.a) && shown(l.b) && (l.kind !== "near" || MS.near);
const mapTools = () => typeof TB === "undefined" ? [] : TB.filter((t) => t.box && TCATS.has(t.cat));
const hubType = (n) => n.type === "topic" || n.type === "cat";
// Longueur de repos et raideur de chaque sorte de lien, puis son opacité au repos.
const LK = { pri: [80, .08], sec: [190, .012], idea: [100, .04], near: [118, .03], cite: [70, .05], cat: [52, .08], catw: [300, .003] };
const LA = { pri: .3, sec: .12, idea: .3, near: .32, cite: .24, cat: .2, catw: .05 };
const sizeF = () => .5 + MS.size / 100;

/** Les données ont changé : la carte se reconstruit à sa prochaine ouverture. */
function mapStale() { if (!M.on) { M.built = false; M.framed = false; INS = null; } else M.stale = true; }
const label = (n) => n.type === "video" ? by.get(n.ref)?.t || "" : n.type === "idea" ? concept.get(n.ref)?.name || "" : n.type === "tool" ? TBY.get(n.ref)?.name || ""
  : n.type === "cat" ? TCATS.get(n.ref)?.name || "" : (topic.get(n.ref) || OTHER).name;

/* ------------------------------------------------ le graphe */
function graph() {
  if (M.built) return;
  M.built = true; M.nodes = []; M.links = []; M.idx = new Map(); M.deg = new Map();
  M.sel = M.hover = M.hoverLink = M.focus = null; M.insight = null; M.local = false;
  const ring = [...U.flatMap((u) => u.topics), ...T.map((t) => t.id)].filter((id, i, a) => a.indexOf(id) === i && KT.some((t) => t.id === id));
  let seed = 7; const rnd = () => (seed = seed * 16807 % 2147483647) / 2147483647 - .5;
  const add = (n) => { Object.assign(n, { vx: 0, vy: 0, vz: 0, app: 1, vis: true, loc: true, sx: 0, sy: 0, sr: 0, sd: 0, fog: 1, front: true }); M.nodes.push(n); M.idx.set(n.id, n); return n; };
  const avg = (lst, k) => lst.reduce((s, n) => s + n[k], 0) / lst.length;
  const R = 300 + 22 * Math.sqrt(K.length);
  ring.forEach((id, i) => { const a = i / ring.length * Math.PI * 2 - Math.PI / 2; add({ id: "t:" + id, type: "topic", ref: id, x: Math.cos(a) * R, y: Math.sin(a) * R * .76, z: Math.sin(a * 3) * R * .35 }); });
  K.forEach((v) => { const t = M.idx.get("t:" + v.s[0]); add({ id: "v:" + v.id, type: "video", ref: v.id, x: (t?.x || 0) * 1.15 + rnd() * 90, y: (t?.y || 0) * 1.15 + rnd() * 90, z: (t?.z || 0) + rnd() * 120 }); });
  C.forEach((c) => { const vs = c.v.map((id) => M.idx.get("v:" + id)).filter(Boolean); if (!vs.length) return; add({ id: "c:" + c.id, type: "idea", ref: c.id, x: avg(vs, "x") * .8, y: avg(vs, "y") * .8, z: avg(vs, "z") * .8 }); });
  // La boîte à outils : ses catégories en couronne autour du savoir, chaque outil près des vidéos qui le citent.
  const TL = mapTools(), cats = TCAT.filter((c) => TL.some((t) => t.cat === c.id)), R2 = R * 1.62;
  cats.forEach((c, i) => { const a = (i + .5) / cats.length * Math.PI * 2 - Math.PI / 2; add({ id: "k:" + c.id, type: "cat", ref: c.id, x: Math.cos(a) * R2, y: Math.sin(a) * R2 * .76, z: Math.cos(a * 2) * R2 * .4 }); });
  TL.forEach((t) => {
    const vs = t.videos.map((id) => M.idx.get("v:" + id)).filter(Boolean), pts = vs.length ? vs : [M.idx.get("k:" + t.cat)];
    add({ id: "x:" + t.id, type: "tool", ref: t.id, x: avg(pts, "x") + rnd() * 70, y: avg(pts, "y") + rnd() * 70, z: avg(pts, "z") + rnd() * 70 });
  });
  const link = (a, b, kind, extra) => { const p = M.idx.get(a), q = M.idx.get(b); if (p && q && p !== q) M.links.push({ a: p, b: q, kind, len: LK[kind][0], k: LK[kind][1], ...extra }); };
  K.forEach((v) => v.s.forEach((s, i) => link("v:" + v.id, "t:" + s, i ? "sec" : "pri")));
  C.forEach((c) => c.v.forEach((id) => link("c:" + c.id, "v:" + id, "idea")));
  // Les liens directs entre vidéos : celles qui parlent de la même chose ou citent les mêmes outils.
  E.forEach((e) => link("v:" + e[0], "v:" + e[1], "near", { tools: list(e[3]).map(String), score: +e[2] || 0 }));
  TL.forEach((t) => { const on = t.videos.filter((id) => M.idx.has("v:" + id)); on.forEach((id) => link("x:" + t.id, "v:" + id, "cite")); link("x:" + t.id, "k:" + t.cat, on.length ? "catw" : "cat"); });
  // Comme dans Obsidian : plus un point a de liens, plus il est gros.
  M.links.forEach((l) => { if (l.kind === "catw") return; M.deg.set(l.a, (M.deg.get(l.a) || 0) + 1); M.deg.set(l.b, (M.deg.get(l.b) || 0) + 1); });
  const BASE = { video: [5, 1.9], idea: [3.4, 1.5], topic: [10, 2.4], tool: [4.2, 1.4], cat: [8.5, 1.5] };
  M.nodes.forEach((n) => { const [b, g] = BASE[n.type]; n.r = b + g * Math.sqrt(M.deg.get(n) || 0); });
  M.imgs = new Map(); M.timgs = new Map();
  K.forEach((v) => { if (v.img) { const im = new Image(); im.onload = () => (M.dirty = true); im.src = v.img; M.imgs.set(v.id, im); } });
  TL.forEach((t) => {
    const h = tHost(t.link); if (!h || (/(^|\.)google\.[a-z.]+$/.test(h) && /\/search/.test(t.link))) return;
    const im = new Image(); im.onload = () => (M.dirty = true); im.onerror = () => { im.bad = true; M.dirty = true; };
    im.src = `${CFG.url}/api/icon/${encodeURIComponent(h)}?token=${encodeURIComponent(CFG.token)}`; M.timgs.set(t.id, im);
  });
  M.alpha = 1; const steps = M.nodes.length > 400 ? 160 : 300; for (let i = 0; i < steps; i++) tick();
  M.nodes.forEach((n) => { n.x *= .84; n.y *= .84; n.z *= .84; }); M.alpha = .4;
}

/* ------------------------------------------------ la physique : répulsion, ressorts des liens, attraction vers le centre */
function tick() {
  const N = M.nodes.filter(shown), a = M.alpha, d3 = D3(), sf = sizeF();
  const rep = 600 + MS.repel * 70, cs = .0015 + MS.center * .00012, lf = .45 + MS.dist / 45;
  for (const n of N) { n.fx = -n.x * cs; n.fy = -n.y * cs; n.fz = d3 ? -n.z * cs : 0; }
  for (let i = 0; i < N.length; i++) for (let j = i + 1; j < N.length; j++) {
    const p = N[i], q = N[j]; let dx = q.x - p.x, dy = q.y - p.y, dz = d3 ? q.z - p.z : 0, d2 = dx * dx + dy * dy + dz * dz;
    if (d2 < .01) { dx = .1; dy = .07; dz = d3 ? .05 : 0; d2 = .0174; }
    const d = Math.sqrt(d2), w = rep * (hubType(p) || hubType(q) ? 2.2 : p.type === "tool" && q.type === "tool" ? .4 : p.type === "idea" || q.type === "idea" ? .65 : 1);
    let f = Math.min(w / d2, 9); const gap = (p.r + q.r) * sf + 8; if (d < gap) f += (gap - d) * .5;
    const ux = dx / d * f, uy = dy / d * f, uz = dz / d * f; p.fx -= ux; p.fy -= uy; p.fz -= uz; q.fx += ux; q.fy += uy; q.fz += uz;
  }
  for (const l of M.links) {
    if (!linkOn(l)) continue;
    const p = l.a, q = l.b, dx = q.x - p.x, dy = q.y - p.y, dz = d3 ? q.z - p.z : 0, d = Math.sqrt(dx * dx + dy * dy + dz * dz) || 1, f = (d - l.len * lf) * l.k;
    const ux = dx / d * f, uy = dy / d * f, uz = dz / d * f, wp = hubType(p) ? .3 : 1, wq = hubType(q) ? .3 : 1;
    p.fx += ux * wp; p.fy += uy * wp; p.fz += uz * wp; q.fx -= ux * wq; q.fy -= uy * wq; q.fz -= uz * wq;
  }
  for (const n of N) {
    if (M.drag?.node === n && M.drag.moved) { n.vx = n.vy = n.vz = 0; continue; }
    n.vx = (n.vx + n.fx * a) * .62; n.vy = (n.vy + n.fy * a) * .62; n.vz = d3 ? (n.vz + n.fz * a) * .62 : 0;
    const s = Math.hypot(n.vx, n.vy, n.vz); if (s > 24) { n.vx *= 24 / s; n.vy *= 24 / s; n.vz *= 24 / s; }
    n.x += n.vx; n.y += n.vy; if (d3) n.z += n.vz;
  }
  M.alpha = Math.max(0, M.alpha - .0045); M.dirty = true;
}

/* ------------------------------------------------ dessin */
const sx = (x) => (x - M.cam.x) * M.cam.k + M.cx, sy = (y) => (y - M.cam.y) * M.cam.k + M.cy;
const wx = (x) => (x - M.cx) / M.cam.k + M.cam.x, wy = (y) => (y - M.cy) / M.cam.k + M.cam.y;
const hex = (h) => { const m = /^#?([0-9a-f]{6})$/i.exec(String(h).trim()); const s = m ? m[1] : "9b9da3"; return [0, 2, 4].map((i) => parseInt(s.slice(i, i + 2), 16)); };
const rgba = (h, a) => `rgba(${hex(h).join(",")},${a})`;
const mixHex = (a, b, t) => "#" + hex(a).map((v, i) => Math.round(v + (hex(b)[i] - v) * t).toString(16).padStart(2, "0")).join("");
const mcol = (id) => { const c = (topic.get(id) || OTHER).c; return M.light ? mixHex(c, "#23242a", .26) : c; };
const ccol = (id) => { const c = TCATS.get(id)?.color || "#9b9da3"; return M.light ? mixHex(c, "#23242a", .26) : c; };
const square = (x, y, r, k) => { M.ctx.beginPath(); M.ctx.roundRect(x - r, y - r, r * 2, r * 2, r * k); };
const backOut = (t) => 1 + 2.4 * (t - 1) ** 3 + 1.4 * (t - 1) ** 2;
function colors() { const cs = getComputedStyle(document.documentElement), g = (v) => cs.getPropertyValue(v).trim(); M.col = { bg: g("--bg"), text: g("--text"), muted: g("--muted"), line: g("--line"), accent: g("--accent"), surface: g("--surface") }; M.light = matchMedia("(prefers-color-scheme: light)").matches; M.font = getComputedStyle(document.body).fontFamily; M.dirty = true; }

/** Position à l'écran de chaque point : à plat, ou en perspective depuis la caméra en orbite. */
function project() {
  const sf = sizeF();
  if (!D3()) {
    for (const n of M.nodes) { n.sx = sx(n.x); n.sy = sy(n.y); n.sr = Math.max(n.type === "idea" ? 2.5 : 3.5, n.r * sf * M.cam.k); n.sd = 0; n.fog = 1; n.front = true; }
    return;
  }
  const c = M.c3, cy = Math.cos(c.yaw), syw = Math.sin(c.yaw), cp = Math.cos(c.pitch), sp = Math.sin(c.pitch);
  let near = Infinity, far = -Infinity;
  for (const n of M.nodes) {
    const x = n.x - c.tx, y = n.y - c.ty, z = n.z - c.tz, x1 = x * cy - z * syw, z1 = x * syw + z * cy, y1 = y * cp - z1 * sp, d = y * sp + z1 * cp + c.dist;
    const s = c.f / Math.max(d, 40);
    n.front = d > 40; n.sx = M.cx + x1 * s; n.sy = M.cy + y1 * s; n.sr = Math.max(1.6, n.r * sf * s); n.sd = d;
    if (shown(n) && n.front) { near = Math.min(near, d); far = Math.max(far, d); }
  }
  const span = Math.max(1, far - near);
  for (const n of M.nodes) n.fog = clamp(1.06 - (n.sd - near) / span * .8, .22, 1); // le lointain s'estompe
}
function drawNode(n, x, y, r, rich) {
  const { ctx, col } = M;
  if (n.type === "topic") { const c = mcol(n.ref); ctx.beginPath(); ctx.arc(x, y, r, 0, 7); ctx.fillStyle = rgba(c, M.light ? .16 : .13); ctx.fill(); ctx.strokeStyle = c; ctx.lineWidth = 2; ctx.stroke(); return; }
  if (n.type === "cat") { const c = ccol(n.ref); square(x, y, r, .36); ctx.fillStyle = rgba(c, M.light ? .14 : .1); ctx.fill(); ctx.setLineDash([4, 3]); ctx.strokeStyle = c; ctx.lineWidth = 1.6; ctx.stroke(); ctx.setLineDash([]); return; }
  if (n.type === "idea") { ctx.beginPath(); ctx.arc(x, y, r, 0, 7); ctx.fillStyle = col.text; ctx.fill(); return; }
  if (n.type === "video") {
    const v = by.get(n.ref), c = mcol(v?.s[0]), im = M.imgs.get(n.ref);
    ctx.beginPath(); ctx.arc(x, y, r, 0, 7);
    if (rich && im?.complete && im.naturalWidth) {
      ctx.save(); ctx.clip(); const s = Math.min(im.naturalWidth, im.naturalHeight);
      ctx.drawImage(im, (im.naturalWidth - s) / 2, Math.min(im.naturalHeight - s, im.naturalHeight * .08), s, s, x - r, y - r, r * 2, r * 2); ctx.restore();
      ctx.beginPath(); ctx.arc(x, y, r + .5, 0, 7); ctx.strokeStyle = c; ctx.lineWidth = 2; ctx.stroke();
    } else { ctx.fillStyle = c; ctx.fill(); }
    return;
  }
  const t = TBY.get(n.ref), c = ccol(t?.cat), im = M.timgs.get(n.ref);
  square(x, y, r, .3);
  if (rich && im?.complete && im.naturalWidth && !im.bad) {
    ctx.fillStyle = "#f4f3ef"; ctx.fill(); ctx.save(); ctx.clip(); const p = r * .22; ctx.drawImage(im, x - r + p, y - r + p, (r - p) * 2, (r - p) * 2); ctx.restore();
    square(x, y, r, .3); ctx.strokeStyle = c; ctx.lineWidth = 1.5; ctx.stroke();
  } else { ctx.fillStyle = c; ctx.fill(); }
}
function draw() {
  const { ctx, w, h, dpr, col } = M, d3 = D3(), hl = M.hoverLink, F = M.hover || (hl ? null : M.sel);
  // Survoler un lien allume ses deux bouts et efface le reste, comme survoler un point.
  const G = F ? hood(F) : hl ? { nodes: new Set([hl.a, hl.b]), links: new Set([hl]) } : M.focus;
  project();
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.clearRect(0, 0, w, h); ctx.lineCap = "round";
  // Les liens : fins et gris, comme dans Obsidian ; ceux du point survolé s'allument.
  for (const l of M.links) {
    const a = l.a, b = l.b; if (!linkOn(l) || !a.front || !b.front || a.app <= 0 || b.app <= 0) continue;
    const hot = G?.links.has(l) || l === hl;
    ctx.globalAlpha = Math.min(a.app, b.app) * (G || hl ? (hot ? .95 : .045) : LA[l.kind]) * (d3 ? (a.fog + b.fog) / 2 : 1);
    ctx.strokeStyle = hot ? col.accent : col.muted; ctx.lineWidth = hot ? 1.8 : 1;
    ctx.beginPath(); ctx.moveTo(a.sx, a.sy); ctx.lineTo(b.sx, b.sy); ctx.stroke();
  }
  const order = M.nodes.filter((n) => shown(n) && n.front && n.app > 0);
  if (d3) order.sort((p, q) => q.sd - p.sd); // du plus loin au plus proche
  else order.sort((p, q) => hubType(q) - hubType(p));
  const deep = !d3 && M.cam.k > 2.2; // de près, les vidéos montrent leur miniature et les outils leur icône
  for (const n of order) {
    const x = n.sx, y = n.sy, r = n.sr * backOut(n.app);
    if (x < -60 || y < -60 || x > w + 60 || y > h + 60) continue;
    ctx.globalAlpha = (!G || G.nodes.has(n) ? 1 : .12) * Math.min(1, n.app * 1.5) * (d3 ? n.fog : 1);
    drawNode(n, x, y, r, deep || (d3 && r > 13));
    if (n === M.sel || n === F) {
      const rr = r + (n === M.sel ? 5 : 3.5);
      if (n.type === "tool" || n.type === "cat") square(x, y, rr, .4); else { ctx.beginPath(); ctx.arc(x, y, rr, 0, 7); }
      ctx.globalAlpha = d3 ? n.fog : 1; ctx.strokeStyle = col.accent; ctx.lineWidth = n === M.sel ? 2.6 : 1.8; ctx.stroke();
    }
  }
  // Les noms : toujours pour les sujets et catégories, sinon selon le réglage (au survol, en zoomant, toujours).
  ctx.textBaseline = "middle"; ctx.lineJoin = "round";
  const placed = [], fade = d3 ? 1 : clamp((M.cam.k - .7) / .35, 0, 1); // en 2D, les noms apparaissent en zoomant
  const rank = (n) => (n === F || n === M.sel ? 0 : hubType(n) ? 1 : G?.nodes.has(n) ? 2 : 3 + 1 / (1 + (M.deg.get(n) || 0))) + (G && !G.nodes.has(n) ? 10 : 0);
  for (const n of [...order].sort((p, q) => rank(p) - rank(q))) {
    if (n.app < .4) continue;
    const hub = hubType(n), inG = G?.nodes.has(n), key = n === F || n === M.sel;
    let a = 0;
    if (key || inG) a = 1;
    else if (G) a = hub ? .14 : 0; // un point ouvert : seuls ses voisins gardent leur nom
    else if (hub || MS.labels === 2) a = 1;
    else if (MS.labels === 1) a = d3 ? (n.sr > 6.5 ? 1 : 0) : fade;
    if (a <= .02) continue;
    const txt = short(label(n), hub ? 40 : key ? 64 : 34), r = n.sr;
    ctx.font = hub ? `650 13.5px ${M.font}` : `${key ? 650 : 500} 12px ${M.font}`;
    const tw = ctx.measureText(txt).width, spots = [[0, r + 12, "center"], [0, -r - 11, "center"], [r + 7, 0, "left"], [-r - 7, 0, "right"]];
    let pick = null;
    for (const [dx, dy, al] of spots) {
      const lx = al === "left" ? n.sx + dx : al === "right" ? n.sx + dx - tw : n.sx + dx - tw / 2, box = [lx - 3, n.sy + dy - 8, lx + tw + 3, n.sy + dy + 8];
      if (!placed.some((b) => box[0] < b[2] && box[2] > b[0] && box[1] < b[3] && box[3] > b[1])) { pick = [dx, dy, al, box]; break; }
    }
    if (!pick) { if (!key) continue; pick = [...spots[0], null]; }
    if (pick[3]) placed.push(pick[3]);
    ctx.globalAlpha = a * (d3 ? n.fog : 1); ctx.textAlign = pick[2];
    ctx.strokeStyle = col.bg; ctx.lineWidth = 4; ctx.strokeText(txt, n.sx + pick[0], n.sy + pick[1]);
    ctx.fillStyle = hub || key || inG ? col.text : col.muted; ctx.fillText(txt, n.sx + pick[0], n.sy + pick[1]);
  }
  ctx.globalAlpha = 1;
}

/* ------------------------------------------------ voisinage, liens et explications */
/** Le point et ses voisins directs ; pour une idée ou un outil, aussi le sujet de ses vidéos, pour situer. */
function hood(n) {
  const nodes = new Set([n]), links = new Set();
  for (const l of M.links) { if ((l.a === n || l.b === n) && linkOn(l)) { links.add(l); nodes.add(l.a); nodes.add(l.b); } }
  if (n.type === "idea" || n.type === "tool") [...nodes].filter((x) => x.type === "video").forEach((v) => M.links.forEach((l) => { if (l.kind === "pri" && l.a === v && linkOn(l)) { links.add(l); nodes.add(l.b); } }));
  return { nodes, links };
}
function group(lst) { const nodes = new Set(lst); return { nodes, links: new Set(M.links.filter((l) => nodes.has(l.a) && nodes.has(l.b))) }; }
/** Tout ce qu'on atteint depuis un point en suivant au plus « depth » liens (la vue locale d'Obsidian). */
function reach(n, depth) {
  const seen = new Set([n]); let front = new Set([n]);
  for (let d = 0; d < depth; d++) {
    const next = new Set();
    for (const l of M.links) {
      if ((l.kind === "near" && !MS.near) || !showable(l.a) || !showable(l.b)) continue;
      if (front.has(l.a) && !seen.has(l.b)) { seen.add(l.b); next.add(l.b); }
      if (front.has(l.b) && !seen.has(l.a)) { seen.add(l.a); next.add(l.a); }
    }
    front = next;
  }
  return seen;
}
/** Pourquoi deux points sont reliés, en une phrase. */
function whyLink(l) {
  const A = short(label(l.a), 52), B = short(label(l.b), 52);
  switch (l.kind) {
    case "near": return l.tools.length ? `« ${A} » et « ${B} » citent ${andList(l.tools)}` : `« ${A} » et « ${B} » parlent de choses proches`;
    case "idea": return `« ${B} » parle de l'idée ${A}`;
    case "pri": return `« ${A} » est rangée dans le sujet ${B}`;
    case "sec": return `« ${A} » touche aussi au sujet ${B}`;
    case "cite": return `« ${B} » cite ${A}`;
    default: return `${A} est rangé dans « ${B} »`;
  }
}
/** Ce que le lien dit du voisin, vu depuis le point ouvert. */
function connWhy(l, o) {
  switch (l.kind) {
    case "near": return l.tools.length ? `Citent toutes les deux ${andList(l.tools)}` : "Parle de choses proches";
    case "idea": return o.type === "idea" ? `Idée commune à ${plural(concept.get(o.ref)?.v.length || 0, "vidéo")}` : (mainT(by.get(o.ref)) || OTHER).name;
    case "pri": case "sec": return o.type === "topic" ? (l.kind === "pri" ? "Son sujet" : "Touche aussi à ce sujet") : by.get(o.ref)?.au || "";
    case "cite": return o.type === "tool" ? short(TBY.get(o.ref)?.blurb || "", 70) : "Cite cet outil";
    default: return o.type === "cat" ? "Sa catégorie" : short(TBY.get(o.ref)?.blurb || "", 70);
  }
}
function segDist(px, py, x1, y1, x2, y2) { const dx = x2 - x1, dy = y2 - y1, L = dx * dx + dy * dy || 1, t = clamp(((px - x1) * dx + (py - y1) * dy) / L, 0, 1); return Math.hypot(px - x1 - t * dx, py - y1 - t * dy); }
function linkAt(px, py) {
  let best = null, bd = 5;
  for (const l of M.links) { if (l.kind === "catw" || !linkOn(l) || !l.a.front || !l.b.front) continue; const d = segDist(px, py, l.a.sx, l.a.sy, l.b.sx, l.b.sy); if (d < bd) { bd = d; best = l; } }
  return best;
}
function showTip(l, x, y) {
  const t = $("#mtip"); if (!t) return;
  if (!l) { t.hidden = true; return; }
  t.textContent = whyLink(l); t.hidden = false;
  t.style.left = `${Math.max(8, Math.min(x + 14, M.w - M.panelW - t.offsetWidth - 12))}px`; t.style.top = `${y + 16}px`;
}

/* ------------------------------------------------ caméra et sélection */
function hit(px, py) {
  let best = null, bs = Infinity;
  for (const n of M.nodes) {
    if (!shown(n) || !n.front) continue;
    const r = Math.max(7, n.sr) + 3, d = Math.hypot(n.sx - px, n.sy - py);
    if (d > r) continue;
    const s = D3() ? n.sd : d / r; // en 3D, le point le plus proche de toi l'emporte
    if (s < bs) { bs = s; best = n; }
  }
  return best;
}
function zoomAt(px, py, k) { const x = wx(px), y = wy(py); M.cam.k = k; M.cam.x = x - (px - M.cx) / k; M.cam.y = y - (py - M.cy) / k; M.goal = null; M.dirty = true; }
/** Déplace un point dans le plan de l'écran, à sa profondeur (vue 3D). */
function move3(n, dx, dy) {
  const c = M.c3, s = c.f / Math.max(n.sd, 40), x1 = dx / s, y1 = dy / s;
  const cy = Math.cos(c.yaw), syw = Math.sin(c.yaw), cp = Math.cos(c.pitch), sp = Math.sin(c.pitch), z1 = -y1 * sp;
  n.x += x1 * cy + z1 * syw; n.y += y1 * cp; n.z += -x1 * syw + z1 * cy;
}
function frame(lst, kMax = 1.8) {
  if (!lst.length) return;
  const aw = M.w - M.panelW - (innerWidth > 820 ? 120 : 24), ah = M.h - (innerWidth > 820 ? 200 : 230);
  if (D3()) {
    // Distance de caméra qui fait tenir tous les points à l'écran, sous l'angle de vue actuel.
    const t = [0, 0, 0]; lst.forEach((n) => { t[0] += n.x; t[1] += n.y; t[2] += n.z; }); t.forEach((v, i) => (t[i] = v / lst.length));
    const c = M.c3, cy = Math.cos(c.yaw), syw = Math.sin(c.yaw), cp = Math.cos(c.pitch), sp = Math.sin(c.pitch), hw = Math.max(80, aw / 2), hh = Math.max(80, ah / 2);
    let need = 160;
    lst.forEach((n) => {
      const x = n.x - t[0], y = n.y - t[1], z = n.z - t[2], x1 = x * cy - z * syw, z1 = x * syw + z * cy, y1 = y * cp - z1 * sp, z2 = y * sp + z1 * cp, r = n.r * sizeF() + 14;
      need = Math.max(need, (Math.abs(x1) + r) * c.f / hw - z2, (Math.abs(y1) + r) * c.f / hh - z2);
    });
    M.goal3 = { tx: t[0], ty: t[1], tz: t[2], dist: clamp(need * 1.06, 160, 9000) };
    return;
  }
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  lst.forEach((n) => { x0 = Math.min(x0, n.x - n.r - 30); y0 = Math.min(y0, n.y - n.r - 30); x1 = Math.max(x1, n.x + n.r + 90); y1 = Math.max(y1, n.y + n.r + 48); });
  M.goal = { x: (x0 + x1) / 2, y: (y0 + y1) / 2, k: clamp(Math.min(aw / (x1 - x0), ah / (y1 - y0)), .18, kMax) };
}
const frameAll = () => frame(M.nodes.filter(shown), 1.25);
/** Boutons + et − : rapproche ou éloigne la caméra. */
function mapZoom(z) {
  if (!z) return frameAll();
  M.idle = performance.now();
  if (D3()) { const g = M.goal3 || M.c3; M.goal3 = { tx: g.tx, ty: g.ty, tz: g.tz, dist: clamp(g.dist / z, 160, 9000) }; return; }
  M.goal = { x: M.cam.x, y: M.cam.y, k: clamp(M.cam.k * z, .18, 3.2) };
}
function mapLayer(k, b) {
  M.layers[k] = !M.layers[k]; b.setAttribute("aria-pressed", M.layers[k]);
  if (M.sel && !shown(M.sel)) select(null); else if (M.local) applyLocal();
  M.alpha = Math.max(M.alpha, .3); M.dirty = true;
}
function setMode(m) {
  if (MS.mode === m || !M.on) return;
  MS.mode = m; saveMS();
  $$("[data-mmode]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.mmode === m));
  M.goal = M.goal3 = null; M.alpha = Math.max(M.alpha, .7); M.idle = performance.now() - 2000; showTip(null);
  if (m === "3d") {
    // La carte à plat prend du volume : la profondeur est étirée à la taille de la carte, puis la physique la sculpte.
    const N = M.nodes.filter(shown), rms = (k) => Math.sqrt(N.reduce((s, n) => s + n[k] * n[k], 0) / Math.max(1, N.length));
    const xy = Math.hypot(rms("x"), rms("y")) / Math.SQRT2, zr = rms("z");
    if (zr > 1 && zr < xy * .55) N.forEach((n) => (n.z *= xy * .7 / zr));
    M.alpha = 1;
  }
  project(); frameAll();
  // On cadre tout de suite, sans glisser depuis l'ancienne vue, puis la physique trouve sa forme dans la nouvelle dimension.
  if (m === "3d") { M.c3.yaw = .55; M.c3.pitch = -.3; if (M.goal3) Object.assign(M.c3, M.goal3, { dist: M.goal3.dist * 1.2 }); }
  else if (M.goal) M.cam = { x: M.goal.x, y: M.goal.y, k: M.goal.k * .9 };
  if (M.sel) frame([...(M.local ? M.nodes.filter(shown) : hood(M.sel).nodes)], 1.5);
  M.dirty = true;
}
function applyLocal() { const keep = reach(M.sel, M.depth); M.nodes.forEach((n) => (n.loc = keep.has(n))); M.alpha = Math.max(M.alpha, .45); M.dirty = true; }
/** La vue locale : seulement le point ouvert et ce qui y mène, comme le graphe local d'Obsidian. */
function setLocal(on, quiet) {
  M.local = !!on && !!M.sel;
  if (M.local) applyLocal(); else M.nodes.forEach((n) => (n.loc = true));
  M.alpha = Math.max(M.alpha, .45); M.dirty = true;
  if (quiet || !M.sel) return;
  panelCard(M.sel); frame([...(M.local ? M.nodes.filter(shown) : hood(M.sel).nodes)], 1.6);
}

/* ------------------------------------------------ panneau : découvertes, et fiche du point ouvert avec ses connexions */
function panelList() {
  $("#mp-h").innerHTML = `<h2>Ce que ta carte révèle</h2>`;
  $("#mp-b").innerHTML = INS.length ? INS.map((x, i) => `<button class="ins" data-ins="${i}" ${M.insight === i ? 'aria-current="true"' : ""}><span class="k">${i + 1}</span><span><b>${esc(x.t)}</b><span>${esc(x.d)}</span></span></button>`).join("")
    : `<p class="mp-empty">Les découvertes apparaissent quand ta carte compte quelques vidéos reliées entre elles.</p>`;
}
function panelCard(n) { $("#mp-h").innerHTML = `<button class="back" data-back>${ico("back")}Découvertes</button>`; $("#mp-b").innerHTML = nodeCard(n); $("#mp-b").scrollTop = 0; }
const dotHTML = (o) => `<i class="cn-dot" data-t="${o.type}" style="--c:${o.type === "video" ? mcol(by.get(o.ref)?.s[0]) : o.type === "topic" ? mcol(o.ref) : o.type === "tool" ? ccol(TBY.get(o.ref)?.cat) : o.type === "cat" ? ccol(o.ref) : "var(--text)"}"></i>`;
/** Les connexions du point, groupées et expliquées. Un clic sur l'une y emmène : on se promène de proche en proche. */
function conns(n) {
  const rows = new Map();
  for (const l of M.links) {
    if ((l.a !== n && l.b !== n) || (l.kind === "near" && !MS.near)) continue;
    const o = l.a === n ? l.b : l.a; if (!showable(o)) continue;
    if (!rows.has(o.type)) rows.set(o.type, []);
    rows.get(o.type).push([o, connWhy(l, o)]);
  }
  const total = [...rows.values()].reduce((s, r) => s + r.length, 0);
  if (!total) return `<h4>Connexions</h4><p class="n">Aucun lien avec le reste de ta carte pour l'instant.</p>`;
  const ORDER = [["video", "Vidéos liées"], ["idea", "Idées"], ["tool", "Outils"], ["topic", "Sujets"], ["cat", "Catégorie"]];
  return `<h4>${plural(total, "connexion")}</h4>` + ORDER.filter(([t]) => rows.get(t)?.length).map(([t, title]) => `<p class="cn-h">${title} <span class="n">${rows.get(t).length}</span></p>`
    + rows.get(t).map(([o, why]) => `<button class="cn" data-node="${esc(o.id)}">${dotHTML(o)}<span><b>${esc(short(label(o), 70))}</b>${why ? `<small>${esc(why)}</small>` : ""}</span></button>`).join("")).join("");
}
const localUI = () => `<div class="nc-local"><button class="chip" data-mlocal aria-pressed="${M.local}">Seulement ses liens</button>
  ${M.local ? `<div class="seg" role="group" aria-label="Jusqu'où"><button data-mdepth="1" aria-pressed="${M.depth === 1}">Voisins</button><button data-mdepth="2" aria-pressed="${M.depth === 2}">Et leurs voisins</button></div>` : ""}</div>`;
function nodeCard(n) {
  if (n.type === "tool") {
    const t = TBY.get(n.ref), c = TCATS.get(t.cat);
    const stars = t.repo && t.status === "ok" && t.stars != null ? `<p class="sub">${ico("star")} ${fmt(t.stars)} étoiles sur GitHub</p>` : "";
    return `<div class="nc"><div class="nc-t">${tIcon(t)}<div><h3>${esc(t.name)}</h3><span class="tag"><i class="dot" style="--c:${c.color}"></i>${esc(c.name)}</span></div></div>
      <p style="margin-top:14px">${esc(t.blurb || t.description)}</p>${stars}
      <div class="acts">${t.link ? `<button class="btn main" data-ext="${esc(t.link)}">${ico("ext")}Ouvrir le site</button>` : ""}<button class="btn" data-tgo="${esc(t.id)}">Voir dans la boîte</button></div>
      ${localUI()}${conns(n)}</div>`;
  }
  if (n.type === "cat") {
    const c = TCATS.get(n.ref), nt = mapTools().filter((t) => t.cat === c.id).length;
    return `<div class="nc"><h3>${esc(c.name)}</h3><p class="sub">${plural(nt, "outil")} dans ta boîte.</p>
      <div class="acts"><button class="btn" data-tcatgo="${c.id}">Voir dans la boîte</button></div>${localUI()}${conns(n)}</div>`;
  }
  if (n.type === "video") {
    const v = by.get(n.ref);
    return `<div class="nc"><div class="nc-v">${cover(v)}<div><h3>${esc(v.t)}</h3><div class="wrap">${v.s.map((s) => { const t = topic.get(s) || OTHER; return `<span class="tag"><i class="dot" style="--c:${t.c}"></i>${esc(t.name)}</span>`; }).join("")}</div></div></div>
      <p style="margin-top:14px">${esc(v.r)}</p><div class="acts"><button class="btn main" data-v="${v.id}">Ouvrir la fiche</button></div>${localUI()}${conns(n)}</div>`;
  }
  if (n.type === "idea") {
    const c = concept.get(n.ref), ts = [...new Set(c.v.map((id) => mainT(by.get(id)).name))];
    return `<div class="nc"><h3>${esc(c.name)}</h3>${c.def ? `<p>${esc(c.def)}</p>` : ""}<p class="sub">${plural(c.v.length, "vidéo")} dans ${plural(ts.length, "sujet")} : ${esc(andList(ts))}.</p>
      ${c.says.length ? `<h4>Ce que tes vidéos en disent</h4><ul class="says">${c.says.map(([x, ids]) => `<li>${esc(x)}${rf(ids)}</li>`).join("")}</ul>` : ""}
      <div class="acts"><button class="btn" data-ask="Que disent mes vidéos sur «\u00a0${esc(c.name)}\u00a0»\u202f?">${ico("chat")}En parler au chat</button></div>${localUI()}${conns(n)}</div>`;
  }
  const t = topic.get(n.ref) || OTHER, vs = inTopic(t.id);
  return `<div class="nc"><h3>${esc(t.name)}</h3>${t.lead ? `<p>${esc(t.lead)}</p>` : ""}<p class="sub">${plural(vs.length, "vidéo")}</p>
    <div class="acts"><button class="btn" data-topic-go="${t.id}">Voir la synthèse du sujet</button></div>${localUI()}${conns(n)}</div>`;
}
function select(n) {
  if (!M.on) return;
  M.sel = n || null; M.focus = null; M.hoverLink = null; showTip(null);
  if (M.local) { if (n) applyLocal(); else setLocal(false, true); }
  if (!n) { M.insight = null; panelList(); }
  else { panelCard(n); frame([...(M.local ? M.nodes.filter(shown) : hood(n).nodes)], n.type === "video" ? 1.6 : 1.5); }
  if (innerWidth <= 820) $("#mp").classList.toggle("open", !!n);
  M.dirty = true;
}

/* ------------------------------------------------ découvertes */
function computeInsights() {
  const span = (c) => [...new Set(c.v.map((id) => by.get(id).s[0]))], vids = (ids) => ids.map((id) => "v:" + id), out = [];
  const cs = C.map((c) => ({ c, ts: span(c) })).filter((x) => x.c.v.length > 1).sort((a, b) => b.c.v.length - a.c.v.length || b.ts.length - a.ts.length);
  if (cs[0]) out.push({ t: `L'idée qui relie le plus de vidéos : ${cs[0].c.name}`, d: `${plural(cs[0].c.v.length, "vidéo")}, réparties dans ${plural(cs[0].ts.length, "sujet")}.`, sel: "c:" + cs[0].c.id });
  cs.slice(1).filter((x) => x.ts.length > 1).sort((a, b) => b.ts.length - a.ts.length || b.c.v.length - a.c.v.length).slice(0, 2)
    .forEach((x) => out.push({ t: `${x.c.name} fait le pont entre ${andList(x.ts.map((id) => (topic.get(id) || OTHER).name))}`, d: "Les mêmes conseils reviennent dans des sujets différents.", sel: "c:" + x.c.id }));
  // Le point le plus connecté : un bon départ pour se promener dans la carte.
  const hubV = M.nodes.filter((n) => n.type === "video").sort((a, b) => (M.deg.get(b) || 0) - (M.deg.get(a) || 0))[0];
  if (hubV && (M.deg.get(hubV) || 0) > 3) out.push({ t: `La vidéo la plus connectée : «\u00a0${short(label(hubV), 46)}\u00a0»`, d: `${plural(M.deg.get(hubV), "lien")} vers tes autres vidéos, idées, sujets et outils. Un bon point de départ pour explorer.`, sel: hubV.id });
  // Les outils : celui qui revient le plus, et ceux de ta boîte que tes vidéos montrent à l'œuvre.
  const tn = M.nodes.filter((n) => n.type === "tool").map((n) => [n, TBY.get(n.ref)]).filter(([, t]) => t?.videos.length);
  const top = [...tn].sort((a, b) => b[1].videos.length - a[1].videos.length)[0];
  if (top && top[1].videos.length > 1) {
    const ts = [...new Set(top[1].videos.map((id) => by.get(id)?.s[0]).filter(Boolean))];
    out.push({ t: `L'outil qui revient le plus : ${top[1].name}`, d: `Cité dans ${top[1].videos.length} de tes vidéos${ts.length > 1 ? `, dans ${plural(ts.length, "sujet")}` : ""}.`, sel: top[0].id });
  }
  if (tn.length > 1) out.push({ t: `${tn.length} outils de ta boîte apparaissent dans tes vidéos`, d: "Leurs vidéos montrent comment t'en servir : ouvre un outil pour les voir.", nodes: tn.map(([n]) => n.id) });
  const dup = E.filter((e) => !list(e[3]).length && e[2] >= .2).sort((a, b) => b[2] - a[2])[0];
  if (dup) out.push({ t: "Deux vidéos disent presque la même chose", d: `«\u00a0${short(by.get(dup[0]).t, 44)}\u00a0» et «\u00a0${short(by.get(dup[1]).t, 44)}\u00a0». Une seule fiche suffirait.`, nodes: vids([dup[0], dup[1]]) });
  const iso = K.filter((v) => !ideasOf(v.id).length);
  if (iso.length && iso.length < K.length) out.push({ t: iso.length > 1 ? `${iso.length} vidéos n'ont aucune idée en commun avec les autres` : "Une vidéo n'a aucune idée en commun avec les autres", d: iso.slice(0, 4).map((v) => `«\u00a0${short(v.t, 50)}\u00a0»`).join(", ") + (iso.length > 4 ? "…" : ".") + " Une astuce à part, ou une piste à creuser.", nodes: vids(iso.map((v) => v.id)) });
  const wk = K.filter((v) => Date.now() / 1000 - v.ts < 7 * 86400), cnt = {};
  wk.forEach((v) => { const u = uniOf.get(v.s[0]); cnt[u] = (cnt[u] || 0) + 1; });
  const tu = Object.entries(cnt).sort((a, b) => b[1] - a[1])[0], un = tu && U.find((u) => u.id === tu[0]);
  if (wk.length) out.push({ t: `Les 7 derniers jours : ${plural(wk.length, "vidéo")} de plus`, d: un ? `Surtout en ${un.name}, avec ${plural(tu[1], "vidéo")}.` : "Tu les retrouves en premier dans ta bibliothèque.", nodes: vids(wk.map((v) => v.id)) });
  return out;
}
function applyInsight(i) {
  const x = INS[i]; if (!x) return; M.insight = i;
  if (x.sel) { const n = M.idx.get(x.sel); if (!n) return; select(n); M.insight = i; }
  else { const lst = x.nodes.map((id) => M.idx.get(id)).filter(Boolean); M.sel = null; if (M.local) setLocal(false, true); M.focus = group(lst); panelList(); frame(lst, 1.7); }
  M.dirty = true;
}
let mqT;
function mapSearch(q) {
  clearTimeout(mqT);
  mqT = setTimeout(() => {
    const w = words(q).map(stem); M.sel = null; M.insight = null;
    if (!w.length) { M.focus = null; panelList(); M.dirty = true; return; }
    const text = (n) => n.type === "video" ? `${label(n)} ${by.get(n.ref).au}` : n.type === "idea" ? `${label(n)} ${concept.get(n.ref).alias.join(" ")}` : n.type === "tool" ? `${label(n)} ${(TBY.get(n.ref)?.tags || []).join(" ")}` : label(n);
    const found = M.nodes.filter((n) => { const lw = words(text(n)).map(stem); return w.every((x) => lw.some((y) => y.startsWith(x))); });
    M.focus = group(found); panelList(); if (found.length) frame(found, 1.7); M.dirty = true;
  }, 200);
}
function replay() {
  if (!K.length) return;
  clearTimeout(M.timer); select(null); $("#mq").value = "";
  const days = [...new Set(K.map((v) => v.d))].sort(); let i = 0;
  M.nodes.forEach((n) => { n.vis = false; n.app = 0; });
  const show = (n, nearN) => { if (!n || n.vis) return; n.vis = true; n.app = 0; if (nearN) { n.x = nearN.x + (Math.random() - .5) * 40; n.y = nearN.y + (Math.random() - .5) * 40; n.z = nearN.z + (Math.random() - .5) * 40; } };
  const pace = clamp(14000 / days.length, 380, 1500);
  const step = () => {
    if (!M.on) return;
    if (i >= days.length) {
      M.nodes.forEach((n) => (n.vis = true)); const nt = mapTools().length;
      caption(`Aujourd'hui : ${plural(K.length, "vidéo")}, ${plural(C.length, "idée")}, ${plural(KT.length, "sujet")}${nt ? `, ${plural(nt, "outil")}` : ""}`); M.timer = setTimeout(() => caption(""), 3600); return;
    }
    const d = days[i++];
    K.filter((v) => v.d === d).forEach((v) => {
      v.s.forEach((s) => show(M.idx.get("t:" + s))); const n = M.idx.get("v:" + v.id); show(n, M.idx.get("t:" + v.s[0])); ideasOf(v.id).forEach((c) => show(M.idx.get("c:" + c.id), n));
      M.links.filter((l) => l.kind === "cite" && l.b === n).forEach((l) => { show(l.a, n); show(M.idx.get("k:" + TBY.get(l.a.ref)?.cat), l.a); }); // les outils que la vidéo fait connaître
    });
    caption(`${day(d, true)} : ${plural(K.filter((v) => v.d <= d).length, "vidéo")}`);
    M.alpha = Math.max(M.alpha, .6); setTimeout(() => frame(M.nodes.filter((n) => n.vis), 1.25), 220);
    M.timer = setTimeout(step, pace);
  };
  step();
}
function caption(t) { const c = $("#caption"); if (!c) return; if (t) c.textContent = t; c.classList.toggle("on", !!t); }

/* ------------------------------------------------ vue */
function msetHTML() {
  const rng = (k, l) => `<label class="rng"><span>${l}</span><input type="range" min="0" max="100" value="${MS[k]}" data-mrange="${k}"></label>`;
  const sw = (attr, on, l, small) => `<div class="srow"><span><b>${l}</b>${small ? `<small>${small}</small>` : ""}</span><button class="switch" role="switch" ${attr} aria-checked="${on}" aria-label="${l}"></button></div>`;
  return `<div class="m-set" id="mset" hidden>
    ${sw("data-mnear", MS.near, "Liens entre vidéos proches", "Deux vidéos qui parlent de la même chose ou citent les mêmes outils.")}
    <p class="lbl2">Noms des points</p><div class="seg" role="group" aria-label="Noms des points">${["Au survol", "En zoomant", "Toujours"].map((l, i) => `<button data-mlabels="${i}" aria-pressed="${MS.labels === i}">${l}</button>`).join("")}</div>
    ${rng("size", "Taille des points")}
    ${sw("data-mspin", MS.spin, "Rotation en 3D", "La carte tourne doucement quand tu n'y touches pas.")}
    <p class="lbl2">Forces</p>${rng("repel", "Répulsion")}${rng("dist", "Longueur des liens")}${rng("center", "Attraction vers le centre")}
    <button class="mini-btn" data-mreset>${ico("retry")}Réglages par défaut</button></div>`;
}
function mapView() {
  const nt = mapTools().length;
  return `<div class="mapv"><canvas id="cv" role="img" aria-label="Carte de tes vidéos, des idées qui les relient, de leurs sujets et des outils de ta boîte"></canvas>
    <div class="m-top"><div class="m-title"><h1>Carte</h1><p>${plural(K.length, "vidéo")}, ${plural(C.length, "idée")}, ${plural(KT.length, "sujet")}${nt ? `, ${plural(nt, "outil")}` : ""}</p></div>
      <label class="m-search">${ico("find")}<input id="mq" type="search" placeholder="Chercher une vidéo, un outil…" autocomplete="off" aria-label="Chercher dans la carte"></label>
      <div class="seg m-mode" role="group" aria-label="Vue">${[["2d", "2D"], ["3d", "3D"]].map(([k, l]) => `<button data-mmode="${k}" aria-pressed="${MS.mode === k}">${l}</button>`).join("")}</div>
      <div class="layers" role="group" aria-label="Afficher">${[["video", "Vidéos"], ["idea", "Idées"], ["topic", "Sujets"], ["tool", "Outils"]].filter(([k]) => k !== "tool" || nt).map(([k, l]) => `<button class="chip" data-layer="${k}" aria-pressed="${M.layers[k]}">${l}</button>`).join("")}</div>
      <button class="icon m-setb" data-mset aria-label="Réglages de la carte" aria-expanded="false">${ico("set")}</button>${msetHTML()}</div>
    <aside class="m-panel" id="mp"><div class="mp-h" id="mp-h"></div><div class="mp-b" id="mp-b"></div>
      <div class="legend"><p><span><i class="lg" data-t="video"></i>Vidéo</span><span><i class="lg" data-t="idea"></i>Idée</span><span><i class="lg" data-t="topic"></i>Sujet</span>${nt ? `<span><i class="lg" data-t="tool"></i>Outil</span><span><i class="lg" data-t="cat"></i>Catégorie</span>` : ""}</p>
        <p>Plus un point est gros, plus il a de liens. Survole un lien pour savoir pourquoi il existe.</p></div></aside>
    <div class="m-tip" id="mtip" role="tooltip" hidden></div>
    <div class="m-zoom"><button class="btn" data-zoom="1.3" aria-label="Zoomer">+</button><button class="btn" data-zoom=".77" aria-label="Dézoomer">−</button><button class="btn" data-zoom="0" aria-label="Tout voir">${ico("fit")}</button><button class="btn" data-replay aria-label="Voir le cerveau grandir">${ico("replay")}<span>Voir le cerveau grandir</span></button></div>
    <div class="caption" id="caption" aria-live="polite"></div>${K.length ? "" : `<div class="m-empty">${noData() ? noPc("Ta carte s'affiche") : "<b>Ta carte se dessine avec tes vidéos</b>Chaque vidéo partagée vient s'y ranger, reliée à son sujet, à ses vidéos proches et aux idées qu'elle partage avec les autres."}</div>`}</div>`;
}
function loop() {
  if (!M.on) return;
  if (M.alpha > 0) tick();
  for (const n of M.nodes) if (n.vis && n.app < 1) { n.app = Math.min(1, n.app + .04); M.dirty = true; }
  if (D3()) {
    const g = M.goal3, c = M.c3;
    if (g) { for (const k of ["tx", "ty", "tz", "dist"]) c[k] += (g[k] - c[k]) * .12; if (Math.abs(g.dist - c.dist) < .5 && Math.abs(g.tx - c.tx) < .3 && Math.abs(g.ty - c.ty) < .3 && Math.abs(g.tz - c.tz) < .3) M.goal3 = null; M.dirty = true; }
    // Au repos, le cerveau tourne doucement sur lui-même.
    if (MS.spin && !M.drag && !M.hover && !M.sel && !M.focus && performance.now() - M.idle > 3500 && !document.hidden) { c.yaw += .0016; M.dirty = true; }
  } else if (M.goal) {
    const g = M.goal, c = M.cam; c.x += (g.x - c.x) * .12; c.y += (g.y - c.y) * .12; c.k += (g.k - c.k) * .12;
    if (Math.abs(g.x - c.x) < .3 && Math.abs(g.y - c.y) < .3 && Math.abs(g.k - c.k) < .002) M.goal = null; M.dirty = true;
  }
  if (M.dirty) { draw(); M.dirty = false; }
  M.raf = requestAnimationFrame(loop);
}
function startMap() {
  if (M.stale) { M.stale = false; M.built = false; M.framed = false; INS = null; }
  graph(); colors(); INS = INS || computeInsights();
  const cv = $("#cv"); M.ctx = cv.getContext("2d");
  const resize = () => { const r = cv.getBoundingClientRect(); M.dpr = Math.min(2, devicePixelRatio || 1); M.w = r.width; M.h = r.height; cv.width = Math.round(r.width * M.dpr); cv.height = Math.round(r.height * M.dpr); M.panelW = innerWidth > 820 ? (innerWidth > 1100 ? 372 : 330) : 0; M.cx = (M.w - M.panelW) / 2; M.cy = innerWidth > 820 ? M.h / 2 - 4 : M.h / 2 - 38; M.dirty = true; };
  M.ro = new ResizeObserver(resize); M.ro.observe(cv); resize();
  const dist = () => { const [a, b] = [...M.ptr.values()]; return Math.hypot(a.x - b.x, a.y - b.y); };
  cv.onpointerdown = (e) => {
    cv.setPointerCapture(e.pointerId); M.ptr.set(e.pointerId, { x: e.offsetX, y: e.offsetY }); M.idle = performance.now(); showTip(null);
    if (M.ptr.size === 2) { M.pinch = { d: dist(), k: M.cam.k, dist3: M.c3.dist }; M.drag = null; return; }
    M.drag = { node: hit(e.offsetX, e.offsetY), x: e.offsetX, y: e.offsetY, lx: e.offsetX, ly: e.offsetY, cx: M.cam.x, cy: M.cam.y, yaw: M.c3.yaw, pitch: M.c3.pitch, moved: false };
    M.goal = null; M.goal3 = null;
  };
  cv.onpointermove = (e) => {
    const p = M.ptr.get(e.pointerId); if (p) { p.x = e.offsetX; p.y = e.offsetY; }
    if (M.pinch && M.ptr.size === 2) {
      const [a, b] = [...M.ptr.values()], f = dist() / M.pinch.d;
      if (D3()) { M.c3.dist = clamp(M.pinch.dist3 / f, 160, 9000); M.dirty = true; } else zoomAt((a.x + b.x) / 2, (a.y + b.y) / 2, clamp(M.pinch.k * f, .18, 3.2));
      return;
    }
    const d = M.drag;
    if (d) {
      const dx = e.offsetX - d.x, dy = e.offsetY - d.y;
      if (!d.moved && Math.hypot(dx, dy) > 4) { d.moved = true; cv.classList.add("drag"); }
      if (d.moved) {
        M.idle = performance.now();
        // Un point qu'on tire entraîne ses voisins (les liens sont des ressorts) ; le fond, lui, fait tourner (3D) ou glisser (2D) la carte.
        if (d.node) { if (D3()) move3(d.node, e.offsetX - d.lx, e.offsetY - d.ly); else { d.node.x = wx(e.offsetX); d.node.y = wy(e.offsetY); } M.alpha = Math.max(M.alpha, .3); }
        else if (D3()) { M.c3.yaw = d.yaw + dx * .006; M.c3.pitch = clamp(d.pitch + dy * .006, -1.45, 1.45); }
        else { M.cam.x = d.cx - dx / M.cam.k; M.cam.y = d.cy - dy / M.cam.k; }
        d.lx = e.offsetX; d.ly = e.offsetY; M.dirty = true;
      }
      return;
    }
    const n = hit(e.offsetX, e.offsetY), l = n ? null : linkAt(e.offsetX, e.offsetY);
    if (n !== M.hover || l !== M.hoverLink) { M.hover = n; M.hoverLink = l; cv.classList.toggle("hot", !!(n || l)); M.dirty = true; }
    showTip(l, e.offsetX, e.offsetY);
  };
  cv.onpointerup = cv.onpointercancel = (e) => { M.ptr.delete(e.pointerId); if (M.ptr.size < 2) M.pinch = null; const d = M.drag; M.drag = null; cv.classList.remove("drag"); if (d && !d.moved && e.type === "pointerup") select(d.node); };
  cv.onpointerleave = () => { if (!M.drag) { M.hover = null; M.hoverLink = null; cv.classList.remove("hot"); showTip(null); M.dirty = true; } };
  // Double-clic : la fiche de la vidéo, ou l'outil dans ta boîte.
  cv.ondblclick = (e) => { const n = hit(e.offsetX, e.offsetY); if (n?.type === "video") openDetail(n.ref); else if (n?.type === "tool") openToolInBox(n.ref); };
  cv.onwheel = (e) => {
    e.preventDefault(); M.idle = performance.now();
    if (D3()) { M.goal3 = null; M.c3.dist = clamp(M.c3.dist * Math.exp(e.deltaY * .0012), 160, 9000); M.dirty = true; }
    else zoomAt(e.offsetX, e.offsetY, clamp(M.cam.k * Math.exp(-e.deltaY * .0015), .18, 3.2));
  };
  $("#mp-h").onclick = (e) => { if (innerWidth <= 820 && !e.target.closest("[data-back]")) $("#mp").classList.toggle("open"); };
  M.on = true; M.idle = performance.now();
  if (M.sel && M.nodes.includes(M.sel)) panelCard(M.sel); else { M.sel = null; panelList(); }
  if (!M.framed) {
    M.framed = true; project(); frameAll();
    if (D3() && M.goal3) Object.assign(M.c3, M.goal3, { dist: M.goal3.dist * 1.2 });
    else if (M.goal) M.cam = { x: M.goal.x, y: M.goal.y, k: M.goal.k * .82 };
  }
  loop();
}
function stopMap() {
  M.on = false; cancelAnimationFrame(M.raf); clearTimeout(M.timer); M.ro?.disconnect(); M.hover = null; M.hoverLink = null; M.local = false;
  M.nodes.forEach((n) => { n.vis = true; n.app = 1; n.loc = true; }); caption("");
}
matchMedia("(prefers-color-scheme: light)").addEventListener("change", () => { if (M.on) colors(); });

/* ------------------------------------------------ boutons de la carte */
document.addEventListener("click", (e) => {
  if (S.view !== "map") return;
  const x = (s) => e.target.closest(s); let b;
  const set = $("#mset");
  if ((b = x("[data-mmode]"))) return setMode(b.dataset.mmode);
  if ((b = x("[data-mset]"))) { set.hidden = !set.hidden; b.setAttribute("aria-expanded", !set.hidden); return; }
  if ((b = x("[data-mnear]"))) { MS.near = !MS.near; saveMS(); b.setAttribute("aria-checked", MS.near); if (M.local) applyLocal(); if (M.sel) panelCard(M.sel); M.alpha = Math.max(M.alpha, .5); M.dirty = true; return; }
  if ((b = x("[data-mspin]"))) { MS.spin = !MS.spin; saveMS(); b.setAttribute("aria-checked", MS.spin); return; }
  if ((b = x("[data-mlabels]"))) { MS.labels = +b.dataset.mlabels; saveMS(); $$("[data-mlabels]").forEach((y) => y.setAttribute("aria-pressed", +y.dataset.mlabels === MS.labels)); M.dirty = true; return; }
  if (x("[data-mreset]")) { Object.assign(MS, MS_DEF, { mode: MS.mode }); saveMS(); set.outerHTML = msetHTML(); $("#mset").hidden = false; M.alpha = Math.max(M.alpha, .6); M.dirty = true; return; }
  if (x("[data-mlocal]")) return setLocal(!M.local);
  if ((b = x("[data-mdepth]"))) { M.depth = +b.dataset.mdepth; return setLocal(true); }
  // Un clic ailleurs referme les réglages.
  if (set && !set.hidden && !x("#mset")) { set.hidden = true; $("[data-mset]")?.setAttribute("aria-expanded", "false"); }
});
document.addEventListener("input", (e) => {
  const k = e.target.dataset?.mrange; if (!k || S.view !== "map") return;
  MS[k] = +e.target.value; saveMS(); M.alpha = Math.max(M.alpha, k === "size" ? .25 : .6); M.dirty = true;
});
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || S.view !== "map") return;
  const set = $("#mset"); if (set && !set.hidden) { set.hidden = true; $("[data-mset]")?.setAttribute("aria-expanded", "false"); e.stopImmediatePropagation(); }
}, true);
