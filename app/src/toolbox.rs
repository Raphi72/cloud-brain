//! Boîte à outils : tes sites et outils dev & design, rangés par catégorie.
//! Elle réunit ta collection de départ (toolbox_seed.json, vide par défaut), tes ajouts et les outils repérés dans tes vidéos.
//! L'IA range les nouveaux venus et te recommande, pour un besoin, les bons outils de ta boîte.
use crate::analysis::parse_json;
use crate::db::Db;
use crate::engine::Engine;
use crate::links;
use crate::util::{arr, norm, now, s, short, slug, strs};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Les catégories (identifiant, nom, couleur), dans l'ordre d'affichage.
pub const CATS: [(&str, &str, &str); 12] = [
    ("inspiration", "Inspiration & Références", "#f472b6"),
    ("composants", "Composants UI", "#7c5cff"),
    ("motion", "Animation & Motion", "#22d3ee"),
    ("graphismes", "3D & Graphismes", "#f59e0b"),
    ("couleurs", "Couleurs & Palettes", "#34d399"),
    ("ia", "IA & Génération", "#60a5fa"),
    ("mcp", "Design & MCP", "#a78bfa"),
    ("agents", "Claude, skills & agents", "#e879f9"),
    ("backend", "Back-end & Données", "#fb923c"),
    ("seo", "SEO & Visibilité", "#facc15"),
    ("securite", "Sécurité", "#f87171"),
    ("utilitaires", "Utilitaires & Dev", "#94a3b8"),
];

/// Ce qui met un outil dans la boîte (t = la table tools) : ton choix d'abord, puis ceux que tu as ajoutés toi-même.
/// Les autres doivent passer la vérification (un vrai outil, avec un site officiel qui existe) : ceux de ta collection
/// de départ y restent tant qu'elle ne les recale pas, ceux des vidéos n'y entrent qu'une fois vérifiés et rangés.
pub const IN_BOX: &str = "(CASE WHEN t.boxed=1 THEN 1 WHEN t.boxed=0 THEN 0 WHEN COALESCE(t.src,'')='ajout' THEN 1
    WHEN COALESCE(t.verdict,'') IN ('nosite','notool') THEN 0 WHEN COALESCE(t.src,'')='boite' THEN 1
    WHEN t.verdict='ok' AND COALESCE(t.cat,'') NOT IN ('','hors') THEN 1 ELSE 0 END)";

/// Ta collection de départ, embarquée à la compilation. Vide par défaut ; un outil s'écrit ainsi :
/// { "name": "MDN", "url": "https://developer.mozilla.org", "cat": "utilitaires", "desc": "…", "tags": ["web"] }
const SEED: &str = include_str!("toolbox_seed.json");

/// Certains sites refusent les programmes qui ne se présentent pas comme un navigateur.
pub const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

pub fn cat_name(id: &str) -> &'static str {
    CATS.iter().find(|c| c.0 == id).map(|c| c.1).unwrap_or("")
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("regex"))
}

/* ------------------------------------------------ reconnaître un outil */

/// Nom comparable : « shadcn/ui » et « Shadcn UI » sont le même outil.
fn name_key(n: &str) -> String {
    norm(n).chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

fn bare(url: &str) -> String {
    links::host(url).trim_start_matches("www.").to_string()
}

fn path_parts(url: &str) -> Vec<String> {
    let rest = url.split("://").nth(1).unwrap_or("");
    let path = rest.find('/').map(|i| &rest[i..]).unwrap_or("");
    path.split(['?', '#']).next().unwrap_or("").split('/').filter(|x| !x.is_empty()).map(|x| x.to_lowercase()).collect()
}

/// Sites où chaque adresse est un projet différent (dépôts, paquets, extensions, articles…).
const SHARED_HOSTS: [&str; 17] = [
    "github.com", "gitlab.com", "npmjs.com", "medium.com", "dev.to", "codepen.io", "codesandbox.io", "huggingface.co", "producthunt.com",
    "chromewebstore.google.com", "chrome.google.com", "addons.mozilla.org", "marketplace.visualstudio.com", "apps.apple.com", "play.google.com",
    "figma.com", "labs.google",
];

fn shared(h: &str) -> bool {
    h.ends_with(".github.io") || SHARED_HOSTS.iter().any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

/// Deux adresses désignent-elles le même outil ? Même site et même section ; sur GitHub, même dépôt.
fn same_url(a: &str, b: &str) -> bool {
    let (ha, hb) = (bare(a), bare(b));
    if ha.is_empty() || ha != hb || ha == "google.com" {
        return false; // les liens de recherche Google ne disent rien de l'outil
    }
    let (pa, pb) = (path_parts(a), path_parts(b));
    if ha == "github.com" || ha == "gitlab.com" {
        return pa.len() >= 2 && pb.len() >= 2 && pa[..2] == pb[..2];
    }
    if shared(&ha) {
        return pa == pb;
    }
    pa.first() == pb.first()
}

/// Le dépôt d'un lien GitHub (« proprietaire/nom »), sinon une chaîne vide.
fn repo_of(url: &str) -> String {
    if bare(url) != "github.com" {
        return String::new();
    }
    let rest = url.split("://").nth(1).unwrap_or("");
    let path = rest.find('/').map(|i| &rest[i..]).unwrap_or("");
    let p: Vec<&str> = path.split(['?', '#']).next().unwrap_or("").split('/').filter(|x| !x.is_empty()).collect();
    const NOT_REPO: [&str; 12] = ["search", "orgs", "topics", "features", "marketplace", "settings", "apps", "sponsors", "collections", "trending", "explore", "about"];
    if p.len() < 2 || NOT_REPO.contains(&p[0]) {
        return String::new();
    }
    let r = format!("{}/{}", p[0], p[1].trim_end_matches(".git"));
    if r.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c)) { r } else { String::new() }
}

fn find(c: &Connection, url: &str, repo: &str) -> Option<String> {
    let rows: Vec<(String, String, String)> = c
        .prepare("SELECT id, COALESCE(url,''), COALESCE(repo,'') FROM tools")
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|x| x.flatten().collect()))
        .unwrap_or_default();
    rows.into_iter().find(|(_, u, r)| (!repo.is_empty() && r.eq_ignore_ascii_case(repo)) || (!u.is_empty() && same_url(u, url))).map(|x| x.0)
}

/* ------------------------------------------------ import de la collection de départ */

/// Une seule fois : ces outils rejoignent la base. Ceux déjà repérés dans tes vidéos
/// ne sont pas dédoublés : ils prennent ta catégorie, ta description et ton lien.
pub fn seed(db: &Db) {
    if db.meta_get("toolbox_seed").is_some() {
        return;
    }
    let Ok(v) = serde_json::from_str::<Value>(SEED) else { return };
    {
        let c = db.c();
        let mut known: Vec<(String, String, String, String)> = c
            .prepare("SELECT id, name, COALESCE(url,''), COALESCE(repo,'') FROM tools")
            .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|x| x.flatten().collect()))
            .unwrap_or_default();
        let t0 = now();
        for (i, o) in arr(&v, "tools").iter().enumerate() {
            let (name, url, cat, desc) = (s(o, "name").trim(), s(o, "url").trim(), s(o, "cat"), s(o, "desc").trim());
            if name.is_empty() {
                continue;
            }
            let tags = json!(strs(o, "tags")).to_string();
            let repo = repo_of(url);
            let at = t0 - i as f64; // garde l'ordre de ta collection
            let hit = known
                .iter()
                .find(|(_, n, u, r)| name_key(n) == name_key(name) || (!u.is_empty() && same_url(u, url)) || (!repo.is_empty() && r.eq_ignore_ascii_case(&repo)))
                .map(|k| k.0.clone());
            match hit {
                Some(id) => {
                    let _ = c.execute(
                        "UPDATE tools SET cat=?2, tags=?3, blurb=?4, src='boite', url=?5, added_at=COALESCE(added_at, ?6) WHERE id=?1",
                        params![id, cat, tags, desc, url, at],
                    );
                }
                None => {
                    let id = if repo.is_empty() { format!("n:{}", slug(name)) } else { format!("gh:{}", repo.to_lowercase()) };
                    let status = if repo.is_empty() { "none" } else { "pending" };
                    let _ = c.execute(
                        "INSERT OR IGNORE INTO tools (id, name, url, repo, status, cat, tags, blurb, src, added_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'boite',?9)",
                        params![id, name, url, repo, status, cat, tags, desc, at],
                    );
                    known.push((id, name.to_string(), url.to_string(), repo));
                }
            }
        }
    }
    db.meta_set("toolbox_seed", "1");
}

/// Les outils des vidéos datent de la vidéo qui les a fait connaître.
pub fn migrate(db: &Db) {
    let _ = db.c().execute(
        "UPDATE tools SET added_at=(SELECT MIN(i.created_at) FROM item_tools it JOIN items i ON i.id=it.item_id WHERE it.tool_id=tools.id) WHERE added_at IS NULL",
        [],
    );
}

/* ------------------------------------------------ lecture */

/// Les titres des vidéos qui citent chaque outil, des plus récentes aux plus anciennes.
fn video_titles(c: &Connection) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(mut q) = c.prepare(
        "SELECT it.tool_id, COALESCE(json_extract(i.analysis,'$.titre'), i.title, '') FROM item_tools it JOIN items i ON i.id=it.item_id WHERE i.status='done' ORDER BY i.created_at DESC",
    ) {
        if let Ok(rows) = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for (t, title) in rows.flatten() {
                out.entry(t).or_default().push(title);
            }
        }
    }
    out
}

/// Toute la boîte, pour l'interface : catégories et outils (dans la boîte ou non).
pub fn json(db: &Db) -> Value {
    let c = db.c();
    let mut vids: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(mut q) = c.prepare("SELECT it.tool_id, it.item_id FROM item_tools it JOIN items i ON i.id=it.item_id WHERE i.status='done' ORDER BY i.created_at DESC") {
        if let Ok(rows) = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for (t, i) in rows.flatten() {
                vids.entry(t).or_default().push(i);
            }
        }
    }
    let sql = format!(
        "SELECT t.id, t.name, COALESCE(t.url,''), COALESCE(t.cat,''), COALESCE(t.tags,'[]'), COALESCE(t.blurb,''), COALESCE(t.description,''), COALESCE(t.kind,''),
                COALESCE(t.repo,''), COALESCE(t.npm,''), t.stars, COALESCE(t.status,''), COALESCE(t.archived,0), COALESCE(t.pushed_at,''), COALESCE(t.install,''),
                COALESCE(t.src,''), {IN_BOX}, COALESCE(t.note,''), COALESCE(t.added_at,0.0), COALESCE(t.verdict,''), COALESCE(t.verdict_note,'')
         FROM tools t ORDER BY COALESCE(t.added_at,0.0) DESC, t.name"
    );
    let mut tools: Vec<Value> = vec![];
    if let Ok(mut q) = c.prepare(&sql) {
        let rows = q.query_map([], |r| {
            let tags: String = r.get(4)?;
            Ok(json!({
                "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "url": r.get::<_, String>(2)?, "cat": r.get::<_, String>(3)?,
                "tags": serde_json::from_str::<Value>(&tags).unwrap_or(json!([])), "blurb": r.get::<_, String>(5)?, "description": r.get::<_, String>(6)?,
                "kind": r.get::<_, String>(7)?, "repo": r.get::<_, String>(8)?, "npm": r.get::<_, String>(9)?, "stars": r.get::<_, Option<i64>>(10)?,
                "status": r.get::<_, String>(11)?, "archived": r.get::<_, i64>(12)? != 0, "pushed_at": r.get::<_, String>(13)?, "install": r.get::<_, String>(14)?,
                "src": r.get::<_, String>(15)?, "box": r.get::<_, i64>(16)? != 0, "note": r.get::<_, String>(17)?, "at": r.get::<_, f64>(18)?,
                "verdict": r.get::<_, String>(19)?, "why": r.get::<_, String>(20)?,
            }))
        });
        if let Ok(rows) = rows {
            tools.extend(rows.flatten());
        }
    }
    for t in tools.iter_mut() {
        let id = s(t, "id").to_string();
        t["videos"] = json!(vids.remove(&id).unwrap_or_default());
    }
    json!({"cats": CATS.iter().map(|(id, name, color)| json!({"id": id, "name": name, "color": color})).collect::<Vec<_>>(), "tools": tools})
}

/// Empreinte de la boîte : l'interface ne la recharge que si elle a changé.
pub fn version(v: &Value) -> String {
    hex::encode(&Sha256::digest(v.to_string().as_bytes())[..8])
}

pub fn brief(db: &Db, id: &str) -> Value {
    let name: String = db.c().query_row("SELECT name FROM tools WHERE id=?1", [id], |r| r.get(0)).unwrap_or_default();
    json!({"id": id, "name": name})
}

/// (nom, catégorie, description, adresse, mots-clés) de chaque outil de la boîte.
fn chat_rows(db: &Db) -> Vec<(String, String, String, String, String)> {
    let c = db.c();
    let sql = format!(
        "SELECT t.name, COALESCE(t.cat,''), COALESCE(NULLIF(t.blurb,''), t.description, ''), COALESCE(NULLIF(t.url,''), CASE WHEN COALESCE(t.repo,'')<>'' THEN 'https://github.com/' || t.repo ELSE '' END), COALESCE(t.tags,'')
         FROM tools t WHERE {IN_BOX}=1 ORDER BY t.cat, t.name"
    );
    c.prepare(&sql)
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map(|x| x.flatten().collect()))
        .unwrap_or_default()
}

fn chat_line((n, cat, d, u, _): &(String, String, String, String, String)) -> String {
    format!("- {n} ({}) : {}{}", cat_name(cat), short(d, 140), if u.is_empty() { String::new() } else { format!(" · {u}") })
}

/// La boîte en quelques lignes, pour le chat.
pub fn for_chat(db: &Db) -> String {
    chat_rows(db).iter().map(chat_line).collect::<Vec<_>>().join("\n")
}

/// Pour le chat économe : les outils qui parlent de la question ; toute la boîte si la question porte sur des outils.
pub fn for_chat_query(db: &Db, query: &str) -> String {
    let rows = chat_rows(db);
    let q = norm(query);
    let terms: Vec<String> = crate::util::words(query).into_iter().filter(|w| w.len() > 3).map(|w| if w.len() > 5 { w.trim_end_matches('s').to_string() } else { w }).collect();
    let hits: Vec<&(String, String, String, String, String)> = rows
        .iter()
        .filter(|r| {
            let hay = norm(&format!("{} {} {} {}", r.0, r.2, r.4, cat_name(&r.1)));
            terms.iter().any(|t| hay.contains(t.as_str()))
        })
        .take(25)
        .collect();
    let about_tools = ["outil", "site", "librairie", "bibliotheque", "logiciel", "extension", "plugin", "tool"].iter().any(|k| q.contains(k));
    if about_tools && hits.len() < 6 {
        return for_chat(db);
    }
    hits.into_iter().map(chat_line).collect::<Vec<_>>().join("\n")
}

/* ------------------------------------------------ ajout, modification */

/// Paramètres de suivi retirés des liens partagés.
fn clean_url(url: &str) -> String {
    let Some((base, rest)) = url.split_once('?') else { return url.to_string() };
    let (q, frag) = match rest.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (rest, None),
    };
    let kept: Vec<&str> = q
        .split('&')
        .filter(|kv| {
            let k = kv.split('=').next().unwrap_or("").to_lowercase();
            !kv.is_empty() && !k.starts_with("utm_") && !["fbclid", "gclid", "igshid", "mc_cid", "mc_eid", "ref_src"].contains(&k.as_str())
        })
        .collect();
    let mut out = base.to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// Nom provisoire tiré de l'adresse (l'IA donne ensuite le vrai nom).
fn guess_name(url: &str) -> String {
    let repo = repo_of(url);
    if let Some(n) = repo.split('/').nth(1) {
        return n.to_string();
    }
    let h = bare(url);
    let labels: Vec<&str> = h.split('.').collect();
    let main = &labels[..labels.len().saturating_sub(1).max(1)];
    const GENERIC: [&str; 13] = ["app", "ui", "www", "docs", "web", "my", "get", "try", "beta", "en", "fr", "use", "go"];
    let pick = main.iter().find(|l| !GENERIC.contains(l)).or(main.first()).copied().unwrap_or("");
    let mut cs = pick.chars();
    match cs.next() {
        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
        None => h,
    }
}

/// Un lien qui n'est pas une vidéo (un site, un dépôt GitHub…) rejoint la boîte à outils. Renvoie (identifiant, nouveau ?).
/// `typed` : la note vient de toi (champ « Ta note »), pas du texte partagé autour du lien ; elle complète aussi un outil déjà là.
pub fn add_link(db: &Db, url: &str, note: Option<String>, typed: bool) -> anyhow::Result<(String, bool)> {
    let url = clean_url(url.trim());
    let repo = repo_of(&url);
    let note = note.map(|n| short(n.trim(), 300)).filter(|n| !n.is_empty());
    let c = db.c();
    if let Some(id) = find(&c, &url, &repo) {
        // Partagé à nouveau : s'il était sorti de la boîte, il y revient.
        c.execute("UPDATE tools SET boxed=CASE WHEN boxed=0 THEN 1 ELSE boxed END WHERE id=?1", [&id])?;
        if typed {
            c.execute("UPDATE tools SET note=?2 WHERE id=?1 AND COALESCE(note,'')=''", params![id, note])?;
        }
        return Ok((id, false));
    }
    let base = if repo.is_empty() { format!("n:{}", slug(&format!("{} {}", bare(&url), path_parts(&url).join(" ")))) } else { format!("gh:{}", repo.to_lowercase()) };
    let mut id = base.clone();
    let mut k = 2;
    while c.query_row("SELECT 1 FROM tools WHERE id=?1", [&id], |_| Ok(())).optional()?.is_some() {
        id = format!("{base}-{k}");
        k += 1;
    }
    c.execute(
        "INSERT INTO tools (id, name, kind, repo, url, status, src, added_at, note, name_auto) VALUES (?1,?2,?3,?4,?5,?6,'ajout',?7,?8,1)",
        params![
            id,
            guess_name(&url),
            if repo.is_empty() { "site web" } else { "dépôt GitHub" },
            repo,
            url,
            if repo.is_empty() { "none" } else { "pending" },
            now(),
            note
        ],
    )?;
    Ok((id, true))
}

/// Tes modifications depuis l'interface : nom, description, catégorie, mots-clés, lien, note, présence dans la boîte.
pub fn update(db: &Db, body: &Value) -> anyhow::Result<()> {
    let id = s(body, "id");
    let c = db.c();
    if c.query_row("SELECT 1 FROM tools WHERE id=?1", [id], |_| Ok(())).optional()?.is_none() {
        anyhow::bail!("Outil introuvable");
    }
    if let Some(n) = body["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
        c.execute("UPDATE tools SET name=?2, name_auto=0 WHERE id=?1", params![id, short(n, 80)])?;
    }
    if let Some(b) = body["blurb"].as_str() {
        c.execute("UPDATE tools SET blurb=?2 WHERE id=?1", params![id, short(b.trim(), 400)])?;
    }
    if let Some(n) = body["note"].as_str() {
        c.execute("UPDATE tools SET note=?2 WHERE id=?1", params![id, short(n.trim(), 600)])?;
    }
    if let Some(u) = body["url"].as_str().map(str::trim) {
        if u.is_empty() || u.starts_with("http://") || u.starts_with("https://") {
            c.execute("UPDATE tools SET url=?2 WHERE id=?1", params![id, u])?;
        }
    }
    if let Some(tags) = body["tags"].as_array() {
        let t: Vec<String> = tags.iter().filter_map(|x| x.as_str()).map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).take(8).collect();
        c.execute("UPDATE tools SET tags=?2 WHERE id=?1", params![id, json!(t).to_string()])?;
    }
    if let Some(cat) = body["cat"].as_str() {
        if CATS.iter().any(|x| x.0 == cat) {
            c.execute("UPDATE tools SET cat=?2, boxed=1 WHERE id=?1", params![id, cat])?;
        }
    }
    if let Some(b) = body["box"].as_bool() {
        c.execute("UPDATE tools SET boxed=?2 WHERE id=?1", params![id, b as i64])?;
        if b {
            // Remis dans la boîte : il lui faut une catégorie.
            c.execute("UPDATE tools SET cat='utilitaires' WHERE id=?1 AND COALESCE(cat,'') IN ('','hors')", [id])?;
        }
    }
    Ok(())
}

/// Supprime un outil que tu avais ajouté. Un outil cité dans une vidéo sort seulement de la boîte : la fiche de la vidéo le garde.
pub fn remove(db: &Db, id: &str) -> anyhow::Result<bool> {
    let c = db.c();
    if c.query_row("SELECT 1 FROM tools WHERE id=?1", [id], |_| Ok(())).optional()?.is_none() {
        anyhow::bail!("Outil introuvable");
    }
    let cited: i64 = c.query_row("SELECT COUNT(*) FROM item_tools WHERE tool_id=?1", [id], |r| r.get(0))?;
    if cited > 0 {
        c.execute("UPDATE tools SET boxed=0 WHERE id=?1", [id])?;
        Ok(false)
    } else {
        c.execute("DELETE FROM tools WHERE id=?1", [id])?;
        Ok(true)
    }
}

/* ------------------------------------------------ l'IA range les nouveaux outils */

fn decode(s: &str) -> String {
    static NUM: OnceLock<Regex> = OnceLock::new();
    let s = s
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&");
    let s = re(&NUM, r"&#(x?)([0-9a-fA-F]+);").replace_all(&s, |c: &regex::Captures| {
        let n = if &c[1] == "x" { u32::from_str_radix(&c[2], 16).ok() } else { c[2].parse().ok() };
        n.and_then(char::from_u32).map(String::from).unwrap_or_default()
    });
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Attributs d'une balise HTML : nom="valeur", nom='valeur' ou nom=valeur.
const ATTRS: &str = r#"(?is)([a-z:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#;

fn attrs(tag: &str) -> Vec<(String, String)> {
    static ATTR: OnceLock<Regex> = OnceLock::new();
    re(&ATTR, ATTRS)
        .captures_iter(tag)
        .map(|a| (a[1].to_lowercase(), a.get(2).or(a.get(3)).or(a.get(4)).map(|x| x.as_str().to_string()).unwrap_or_default()))
        .collect()
}

/// Les icônes que déclare une page d'accueil (<link rel="icon">), de la plus nette à la moins utile.
pub fn icon_links(html: &str) -> Vec<String> {
    static LINK: OnceLock<Regex> = OnceLock::new();
    let mut found: Vec<(u8, String)> = vec![];
    for m in re(&LINK, r"(?is)<link\s[^>]*>").find_iter(html) {
        let a = attrs(m.as_str());
        let get = |k: &str| a.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
        let (rel, href) = (get("rel").to_lowercase(), decode(&get("href")));
        if !rel.contains("icon") || rel.contains("mask-icon") || href.is_empty() || href.starts_with("data:") {
            continue;
        }
        let h = href.to_lowercase();
        let rank = if rel.contains("apple-touch-icon") { 0 } else if h.contains(".svg") { 3 } else if h.contains(".png") { 1 } else { 2 };
        found.push((rank, href));
    }
    found.sort_by_key(|x| x.0);
    found.into_iter().map(|x| x.1).take(4).collect()
}

/// Titre et description d'un site, pour que l'IA sache de quoi il s'agit.
async fn page_meta(e: &Engine, url: &str) -> String {
    if !links::public_url(url) {
        return String::new();
    }
    let resp = e
        .http
        .get(url)
        .header("User-Agent", BROWSER_UA)
        .header("Accept", "text/html,application/xhtml+xml")
        .header("Accept-Language", "fr,en;q=0.8")
        .timeout(Duration::from_secs(12))
        .send()
        .await;
    let Ok(mut r) = resp else { return String::new() };
    let html_ok = r.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(|v| v.contains("html")).unwrap_or(true);
    if !r.status().is_success() || !html_ok {
        return String::new();
    }
    meta_of(&read_html(&mut r).await)
}

/// Le début d'une page (assez pour son en-tête), sans télécharger les pages énormes.
async fn read_html(r: &mut reqwest::Response) -> String {
    let mut buf: Vec<u8> = vec![];
    while let Ok(Some(chunk)) = r.chunk().await {
        buf.extend_from_slice(&chunk);
        if buf.len() > 400_000 {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// Titre, nom du site et description d'une page HTML.
fn meta_of(html: &str) -> String {
    static TITLE: OnceLock<Regex> = OnceLock::new();
    static META: OnceLock<Regex> = OnceLock::new();
    let title = re(&TITLE, r"(?is)<title[^>]*>(.*?)</title>").captures(&html).map(|c| decode(&c[1])).unwrap_or_default();
    let (mut desc, mut site) = (String::new(), String::new());
    for m in re(&META, r"(?is)<meta\s[^>]*>").find_iter(&html) {
        let (mut key, mut content) = (String::new(), String::new());
        for (n, v) in attrs(m.as_str()) {
            match n.as_str() {
                "name" | "property" => key = v.to_lowercase(),
                "content" => content = v,
                _ => {}
            }
        }
        match key.as_str() {
            "description" | "og:description" | "twitter:description" if desc.is_empty() => desc = decode(&content),
            "og:site_name" if site.is_empty() => site = decode(&content),
            _ => {}
        }
    }
    let mut out = vec![];
    if !site.is_empty() {
        out.push(format!("Site : {}", short(&site, 80)));
    }
    if !title.is_empty() {
        out.push(format!("Titre : {}", short(&title, 140)));
    }
    if !desc.is_empty() {
        out.push(format!("Description : {}", short(&desc, 300)));
    }
    out.join("\n")
}

static BUSY: AtomicBool = AtomicBool::new(false);
struct Running;
impl Drop for Running {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

/// Lance le rangement tout de suite (après un ajout), sans attendre la boucle de fond.
pub fn spawn_classify(e: &Arc<Engine>) {
    let e = e.clone();
    tokio::spawn(async move { classify_next(&e).await });
}

/// Range les outils pas encore classés : ceux que tu ajoutes, puis ceux des nouvelles vidéos (30 à la fois).
pub async fn classify_next(e: &Engine) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let _running = Running;
    if let Some(until) = e.db.meta_get("toolbox_wait").and_then(|v| v.parse::<f64>().ok()) {
        if until > now() {
            return;
        }
    }
    let st = e.settings();
    if st.providers().is_empty() {
        return;
    }
    // (id, nom, adresse, type, description, page, origine, nom provisoire)
    type Row = (String, String, String, String, String, String, String, bool);
    let rows: Vec<Row> = {
        let c = e.db.c();
        c.prepare(
            "SELECT id, name, COALESCE(url,''), COALESCE(kind,''), COALESCE(description,''), COALESCE(page,''), COALESCE(src,''), COALESCE(name_auto,0)
             FROM tools WHERE (cat IS NULL OR (COALESCE(src,'')='ajout' AND COALESCE(blurb,'')='')) AND COALESCE(cls_tries,0) < 3
             ORDER BY (COALESCE(src,'')=''), COALESCE(added_at,0) DESC LIMIT 30",
        )
        .and_then(|mut q| {
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get::<_, i64>(7)? != 0)))
                .map(|x| x.flatten().collect())
        })
        .unwrap_or_default()
    };
    if rows.is_empty() {
        return;
    }
    // Les sites que tu ajoutes : on lit leur page d'accueil, une fois.
    let mut pages: HashMap<String, String> = HashMap::new();
    for (id, _, url, _, _, page, src, _) in &rows {
        if !src.is_empty() && page.is_empty() && url.starts_with("http") {
            let p = page_meta(e, url).await;
            let _ = e.db.c().execute("UPDATE tools SET page=?1 WHERE id=?2", params![if p.is_empty() { "-" } else { p.as_str() }, id]);
            pages.insert(id.clone(), p);
        }
    }
    let titles = video_titles(&e.db.c());
    let list: Vec<Value> = rows
        .iter()
        .map(|(id, name, url, kind, desc, page, src, auto)| {
            let page = pages.get(id).cloned().unwrap_or_else(|| page.clone());
            json!({
                "id": id, "nom": name, "nom_provisoire": auto, "adresse": url, "type": kind, "description": short(desc, 240),
                "page": if page == "-" { "" } else { page.as_str() }, "ajoute_par_l_utilisateur": !src.is_empty(),
                "videos": titles.get(id).map(|t| t.iter().take(3).map(|x| short(x, 90)).collect::<Vec<_>>()).unwrap_or_default(),
            })
        })
        .collect();
    let cats = CATS.iter().map(|(id, name, _)| format!("- {id} : {name}")).collect::<Vec<_>>().join("\n");
    let prompt = format!(
        "Range ces outils dans la boîte à outils dev & design de l'utilisateur.

Catégories :
{cats}
- hors : n'a rien à faire dans une boîte à outils de développeur et de designer (application grand public comme une messagerie, de la musique, un réseau social ou un service de paiement, matériel, compte personnel).

Outils (JSON) :
{}

Pour chaque outil :
- categorie : l'identifiant de la catégorie la plus juste. « hors » seulement si l'outil n'a vraiment rien à voir ; dans le doute, prends la catégorie la plus proche. Un outil ajouté par l'utilisateur n'est jamais « hors ».
- description : une phrase en français, 140 caractères au plus, qui dit concrètement ce que fait l'outil et à quoi il sert. Pas de superlatifs, ne commence pas par « Outil qui ».
- tags : 3 à 5 mots-clés en minuscules (en français, ou le terme technique d'usage).
- nom : le vrai nom de l'outil (la marque, pas l'adresse) si « nom_provisoire » est vrai ; sinon recopie le nom tel quel.",
        serde_json::to_string(&list).unwrap_or_default()
    );
    let item = json!({"type": "OBJECT", "properties": {"id": {"type": "STRING"}, "categorie": {"type": "STRING"}, "description": {"type": "STRING"}, "tags": {"type": "ARRAY", "items": {"type": "STRING"}}, "nom": {"type": "STRING"}}, "required": ["id", "categorie", "description", "tags", "nom"]});
    let schema = json!({"type": "OBJECT", "properties": {"outils": {"type": "ARRAY", "items": item}}, "required": ["outils"]});
    let system = "Tu ranges des outils de développement et de design avec rigueur. Tu t'appuies sur le nom, l'adresse, la page et les vidéos, et tu n'inventes rien.";
    match e.ai.generate(&st, system, &prompt, Some(&schema), None).await {
        Ok((text, _)) => {
            let v = parse_json(&text).unwrap_or(Value::Null);
            let c = e.db.c();
            for o in arr(&v, "outils") {
                let id = s(o, "id");
                let Some(row) = rows.iter().find(|r| r.0 == id) else { continue };
                let mut cat = s(o, "categorie").trim().to_lowercase();
                if cat != "hors" && !CATS.iter().any(|x| x.0 == cat) {
                    cat = "utilitaires".into();
                }
                if cat == "hors" && !row.6.is_empty() {
                    cat = "utilitaires".into();
                }
                let tags: Vec<String> = arr(o, "tags")
                    .iter()
                    .filter_map(|x| x.as_str())
                    .map(|x| x.trim().to_lowercase())
                    .filter(|x| !x.is_empty() && x.chars().count() <= 30)
                    .take(5)
                    .collect();
                let _ = c.execute(
                    "UPDATE tools SET cat=COALESCE(cat, ?2), blurb=CASE WHEN COALESCE(blurb,'')='' THEN ?3 ELSE blurb END,
                     tags=CASE WHEN COALESCE(tags,'') IN ('','[]') THEN ?4 ELSE tags END WHERE id=?1",
                    params![id, cat, short(s(o, "description").trim(), 220), json!(tags).to_string()],
                );
                let name = s(o, "nom").trim();
                if row.7 && !name.is_empty() && name.chars().count() <= 60 {
                    let _ = c.execute("UPDATE tools SET name=?2, name_auto=0 WHERE id=?1 AND COALESCE(name_auto,0)=1", params![id, name]);
                }
            }
            for r in &rows {
                let _ = c.execute("UPDATE tools SET cls_tries=COALESCE(cls_tries,0)+1 WHERE id=?1", [&r.0]);
            }
        }
        Err(err) => {
            eprintln!("boîte à outils : {err}");
            e.db.meta_set("toolbox_wait", &(now() + 600.0).to_string());
        }
    }
}

/* ------------------------------------------------ vérification : un vrai outil, avec un vrai site */

/// Mots trop courants pour reconnaître un outil dans une adresse ou un titre.
const NAME_STOP: [&str; 30] = [
    "the", "app", "ui", "js", "io", "dev", "ai", "ia", "design", "tool", "tools", "web", "site", "pro", "studio", "mcp", "skill", "skills", "plugin", "by",
    "for", "and", "de", "des", "la", "le", "les", "du", "free", "online",
];

/// L'adresse ou la page parle-t-elle bien de cet outil ? Son nom doit y figurer.
fn page_matches(name: &str, url: &str, meta: &str) -> bool {
    let key = name_key(name);
    let compact: String = norm(&format!("{} {} {}", bare(url), path_parts(url).join(" "), meta)).chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if key.len() >= 4 && compact.contains(&key) {
        return true;
    }
    let toks: Vec<String> = crate::util::words(name).into_iter().filter(|w| w.len() >= 3 && !NAME_STOP.contains(&w.as_str())).collect();
    !toks.is_empty() && toks.iter().all(|t| compact.contains(t.as_str()))
}

/// Une adresse qui ne dit rien de l'outil : une recherche, ou l'accueil d'une plateforme.
fn useless_url(url: &str) -> bool {
    let h = bare(url);
    let p = path_parts(url);
    if h.is_empty() || !url.starts_with("http") {
        return true;
    }
    if (h.ends_with("google.com") || h == "bing.com" || h == "duckduckgo.com") && (p.first().map(|x| x == "search").unwrap_or(false) || url.contains("?q=")) {
        return true;
    }
    if h == "github.com" && (p.len() < 2 || p[0] == "search") {
        return true;
    }
    p.is_empty() && ["google.com", "gitlab.com", "npmjs.com", "youtube.com", "tiktok.com", "instagram.com"].contains(&h.as_str())
}

enum Site {
    /// Le site existe et parle de l'outil.
    Match,
    /// Le site répond mais rien n'y nomme l'outil : (ce que dit la page).
    Unsure(String),
    Dead,
}

/// Ouvre l'adresse : le site existe-t-il, et nomme-t-il l'outil (sous l'un de ses noms) ?
async fn check_site(e: &Engine, url: &str, names: &[String]) -> Site {
    if !links::public_url(url) {
        return Site::Dead;
    }
    let resp = e.http.get(url).header("User-Agent", BROWSER_UA).header("Accept", "text/html,*/*").header("Accept-Language", "fr,en;q=0.8").timeout(Duration::from_secs(12)).send().await;
    let Ok(mut r) = resp else { return Site::Dead };
    let fin = r.url().to_string();
    let code = r.status().as_u16();
    let named = |meta: &str| names.iter().any(|n| page_matches(n, &fin, meta) || page_matches(n, url, meta));
    if (200..300).contains(&code) {
        let meta = meta_of(&read_html(&mut r).await);
        return if named(&meta) { Site::Match } else { Site::Unsure(meta) };
    }
    if [401, 403, 429, 503].contains(&code) {
        // Site protégé contre les robots : il existe, on en juge par son adresse.
        return if named("") { Site::Match } else { Site::Unsure(String::new()) };
    }
    Site::Dead
}

static CHECKING: AtomicBool = AtomicBool::new(false);
struct Checking;
impl Drop for Checking {
    fn drop(&mut self) {
        CHECKING.store(false, Ordering::SeqCst);
    }
}

/// Vérifie les outils pas encore vérifiés (20 à la fois) : l'IA dit si c'est un vrai outil et donne son site officiel,
/// puis on ouvre ce site pour s'assurer qu'il existe et qu'il parle bien de cet outil. Sans site vérifié, pas de boîte.
/// Ceux que tu as ajoutés toi-même ne passent pas par là.
pub async fn check_next(e: &Engine) {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _running = Checking;
    if let Some(until) = e.db.meta_get("check_wait").and_then(|v| v.parse::<f64>().ok()) {
        if until > now() {
            return;
        }
    }
    let st = e.settings();
    if st.providers().is_empty() {
        return;
    }
    // (id, nom, adresse, dépôt, paquet, type, description, origine, statut GitHub)
    type Row = (String, String, String, String, String, String, String, String, String);
    let (rows, titles): (Vec<Row>, HashMap<String, Vec<String>>) = {
        let c = e.db.c();
        let rows = c
            .prepare(
                "SELECT id, name, COALESCE(url,''), COALESCE(repo,''), COALESCE(npm,''), COALESCE(kind,''), COALESCE(NULLIF(blurb,''), description, ''), COALESCE(src,''), COALESCE(status,'')
                 FROM tools WHERE verdict IS NULL AND COALESCE(src,'')<>'ajout' AND COALESCE(boxed,-1)<>1 AND COALESCE(vtries,0) < 3
                   AND (COALESCE(src,'')='boite' OR COALESCE(cat,'') NOT IN ('','hors'))
                 ORDER BY (COALESCE(src,'')='boite'), COALESCE(added_at,0) DESC LIMIT 20",
            )
            .and_then(|mut q| {
                q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)))
                    .map(|x| x.flatten().collect())
            })
            .unwrap_or_default();
        (rows, video_titles(&c))
    };
    if rows.is_empty() {
        return;
    }
    let list: Vec<Value> = rows
        .iter()
        .map(|(id, name, url, repo, npm, kind, desc, _, _)| {
            json!({"id": id, "nom": name, "type": kind, "description": short(desc, 220), "adresse": if useless_url(url) { "" } else { url.as_str() }, "depot": repo, "paquet": npm,
                "videos": titles.get(id).map(|t| t.iter().take(2).map(|x| short(x, 80)).collect::<Vec<_>>()).unwrap_or_default()})
        })
        .collect();
    let prompt = format!(
        "Vérifie ces outils, repérés dans des vidéos ou rangés dans la boîte à outils d'un développeur et designer.

Outils (JSON) :
{}

Pour chacun :
- outil : vrai seulement si c'est un outil précis et réel qu'on peut utiliser, avec un nom propre identifiable : un logiciel, une librairie ou un framework, un service ou un site en ligne, une extension, un plugin, un skill, un serveur MCP. Faux pour une notion ou une technique (passkey, double authentification, SEO local), une fonctionnalité d'un autre produit, du matériel, une police d'écriture, une personne, une catégorie, un nom inventé ou une description vague.
- site : l'adresse officielle où on trouve cet outil (sa page d'accueil, ou son dépôt GitHub), seulement si tu la connais avec certitude. Jamais un lien de recherche ni une page générique. Chaîne vide sinon.
- nom : son nom exact, tel que l'écrit son éditeur.
- raison : si ce n'est pas un outil, pourquoi, en quelques mots ; sinon chaîne vide.",
        serde_json::to_string(&list).unwrap_or_default()
    );
    let item = json!({"type": "OBJECT", "properties": {"id": {"type": "STRING"}, "outil": {"type": "BOOLEAN"}, "site": {"type": "STRING"}, "nom": {"type": "STRING"}, "raison": {"type": "STRING"}}, "required": ["id", "outil", "site", "nom", "raison"]});
    let schema = json!({"type": "OBJECT", "properties": {"outils": {"type": "ARRAY", "items": item}}, "required": ["outils"]});
    let system = "Tu vérifies des outils de développement et de design avec rigueur. Tu ne devines jamais une adresse : si tu n'es pas certain, tu laisses vide.";
    let v = match e.ai.generate(&st, system, &prompt, Some(&schema), None).await {
        Ok((text, _)) => parse_json(&text).unwrap_or(Value::Null),
        Err(err) => {
            eprintln!("vérification des outils : {err}");
            e.db.meta_set("check_wait", &(now() + 600.0).to_string());
            return;
        }
    };
    // (id, verdict, raison, adresse vérifiée, nom exact)
    let mut done: Vec<(String, &str, String, String, String)> = vec![];
    // Les sites qui répondent sans nommer l'outil : l'IA confirme (ou non) d'après leur page.
    let mut unsure: Vec<(String, String, String, String)> = vec![];
    for o in arr(&v, "outils") {
        let Some(row) = rows.iter().find(|r| r.0 == s(o, "id")) else { continue };
        let (id, name, url, repo, npm) = (&row.0, &row.1, &row.2, &row.3, &row.4);
        let exact = s(o, "nom").trim().to_string();
        if o["outil"].as_bool() != Some(true) {
            let why = s(o, "raison").trim();
            done.push((id.clone(), "notool", if why.is_empty() { "Pas un outil clairement identifié".into() } else { short(why, 120) }, String::new(), exact));
            continue;
        }
        // Les adresses à essayer : celle que donne l'IA, puis celle qu'on avait, puis le dépôt et le paquet.
        let mut cands: Vec<String> = vec![];
        for u in [s(o, "site").trim().to_string(), url.clone(), if repo.is_empty() { String::new() } else { format!("https://github.com/{repo}") }, if npm.is_empty() { String::new() } else { format!("https://www.npmjs.com/package/{npm}") }] {
            if !u.is_empty() && !useless_url(&u) && !cands.iter().any(|c| c.trim_end_matches('/') == u.trim_end_matches('/')) {
                cands.push(u);
            }
        }
        let names = if exact.is_empty() || name_key(&exact) == name_key(name) { vec![name.clone()] } else { vec![name.clone(), exact.clone()] };
        let mut found = None;
        let mut maybe = None;
        for u in &cands {
            match check_site(e, u, &names).await {
                Site::Match => {
                    found = Some(u.clone());
                    break;
                }
                Site::Unsure(meta) => {
                    if maybe.is_none() {
                        maybe = Some((u.clone(), meta));
                    }
                }
                Site::Dead => {}
            }
        }
        match (found, maybe) {
            (Some(u), _) => done.push((id.clone(), "ok", String::new(), u, exact)),
            (None, Some((u, meta))) => unsure.push((id.clone(), name.clone(), u, meta)),
            (None, None) => done.push((id.clone(), "nosite", "Site officiel introuvable".into(), String::new(), exact)),
        }
    }
    if !unsure.is_empty() {
        let pages: Vec<Value> = unsure.iter().map(|(id, n, u, meta)| json!({"id": id, "outil": n, "adresse": u, "page": if meta.is_empty() { "(page illisible)" } else { meta.as_str() }})).collect();
        let prompt = format!(
            "Pour chaque outil, voici la page trouvée à l'adresse proposée comme son site officiel. Est-ce vraiment le site officiel de cet outil (ou son dépôt) ? Réponds non si la page parle d'autre chose ou si tu as un doute.\n\n{}",
            serde_json::to_string(&pages).unwrap_or_default()
        );
        let item = json!({"type": "OBJECT", "properties": {"id": {"type": "STRING"}, "officiel": {"type": "BOOLEAN"}}, "required": ["id", "officiel"]});
        let schema = json!({"type": "OBJECT", "properties": {"pages": {"type": "ARRAY", "items": item}}, "required": ["pages"]});
        match e.ai.generate(&st, system, &prompt, Some(&schema), None).await {
            Ok((text, _)) => {
                let ok_ids: HashSet<String> =
                    arr(&parse_json(&text).unwrap_or(Value::Null), "pages").iter().filter(|p| p["officiel"].as_bool() == Some(true)).map(|p| s(p, "id").to_string()).collect();
                for (id, _, u, _) in unsure {
                    if ok_ids.contains(&id) {
                        done.push((id, "ok", String::new(), u, String::new()));
                    } else {
                        done.push((id, "nosite", "Site officiel introuvable".into(), String::new(), String::new()));
                    }
                }
            }
            // L'IA ne répond pas : ces outils seront revus plus tard, sans être recalés.
            Err(_) => e.db.meta_set("check_wait", &(now() + 600.0).to_string()),
        }
    }
    let c = e.db.c();
    for (id, verdict, why, url, exact) in &done {
        let row = rows.iter().find(|r| &r.0 == id);
        let _ = c.execute("UPDATE tools SET verdict=?2, verdict_note=?3 WHERE id=?1", params![id, verdict, why]);
        if *verdict == "ok" {
            let Some(row) = row else { continue };
            let placeholder = row.2.is_empty() || useless_url(&row.2);
            if placeholder || row.7.is_empty() {
                // Les outils des vidéos (et ceux de ta boîte qui n'avaient qu'un lien de recherche) prennent le site vérifié.
                let _ = c.execute("UPDATE tools SET url=?2 WHERE id=?1", params![id, url]);
            }
            if !exact.is_empty() && exact.chars().count() <= 60 && (placeholder || row.7.is_empty()) {
                let _ = c.execute("UPDATE tools SET name=?2 WHERE id=?1", params![id, exact]);
            }
            if row.8 == "introuvable" && repo_of(url).to_lowercase() != row.3.to_lowercase() {
                let _ = c.execute("UPDATE tools SET repo='', status='none' WHERE id=?1", [id]);
            }
        }
    }
    for r in &rows {
        let _ = c.execute("UPDATE tools SET vtries=COALESCE(vtries,0)+1 WHERE id=?1", [&r.0]);
    }
}

/* ------------------------------------------------ recommandations */

/// Décris ton besoin : l'IA choisit dans TA boîte, et dit pourquoi (en citant tes vidéos quand elles montrent l'outil).
pub async fn recommend(e: &Engine, need: &str) -> anyhow::Result<Value> {
    let st = e.settings();
    let (rows, titles) = {
        let c = e.db.c();
        let sql = format!(
            "SELECT t.id, t.name, COALESCE(t.cat,''), COALESCE(NULLIF(t.blurb,''), t.description, ''), COALESCE(t.tags,'[]'), COALESCE(t.note,'')
             FROM tools t WHERE {IN_BOX}=1"
        );
        let rows: Vec<(String, String, String, String, String, String)> = c
            .prepare(&sql)
            .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).map(|x| x.flatten().collect()))
            .unwrap_or_default();
        (rows, video_titles(&c))
    };
    if rows.is_empty() {
        return Ok(json!({"message": "Ta boîte à outils est vide pour l'instant.", "items": []}));
    }
    let catalog: Vec<Value> = rows
        .iter()
        .map(|(id, name, cat, desc, tags, note)| {
            let mut o = json!({"id": id, "nom": name, "categorie": cat_name(cat), "description": short(desc, 200), "tags": serde_json::from_str::<Value>(tags).unwrap_or(json!([]))});
            if !note.is_empty() {
                o["sa_note"] = json!(short(note, 140));
            }
            if let Some(t) = titles.get(id) {
                o["vu_dans"] = json!(t.iter().take(3).map(|x| short(x, 80)).collect::<Vec<_>>());
            }
            o
        })
        .collect();
    let prompt = format!(
        "Besoin de l'utilisateur : « {} »

Sa boîte à outils (JSON) :
{}

Choisis de 1 à 6 outils de SA boîte qui répondent vraiment à ce besoin, du plus utile au moins utile. Pour chacun, une raison concrète en une phrase, en le tutoyant ; si une de ses vidéos le montre (« vu_dans »), dis-le. Le message résume ta sélection en une phrase courte. Si aucun outil ne convient, ne recommande rien et dis-le franchement dans le message.",
        short(need, 500),
        serde_json::to_string(&catalog)?
    );
    let item = json!({"type": "OBJECT", "properties": {"id": {"type": "STRING"}, "raison": {"type": "STRING"}}, "required": ["id", "raison"]});
    let schema = json!({"type": "OBJECT", "properties": {"message": {"type": "STRING"}, "recommandations": {"type": "ARRAY", "items": item}}, "required": ["message", "recommandations"]});
    let system = "Tu es l'assistant de la boîte à outils personnelle d'un développeur et designer. Tu recommandes UNIQUEMENT des outils de sa boîte, jamais d'outil extérieur. Tu réponds en français, simplement.";
    let (text, model) = e.ai.generate(&st, system, &prompt, Some(&schema), None).await?;
    let v = parse_json(&text)?;
    let ids: HashSet<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let items: Vec<Value> = arr(&v, "recommandations")
        .iter()
        .filter(|o| ids.contains(s(o, "id")) && seen.insert(s(o, "id").to_string()))
        .take(6)
        .map(|o| json!({"id": s(o, "id"), "reason": s(o, "raison")}))
        .collect();
    Ok(json!({"message": s(&v, "message"), "items": items, "model": model}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnait_le_meme_outil() {
        assert!(same_url("https://example.com", "https://www.example.com/"));
        assert!(same_url("https://github.com/acme/widget", "https://github.com/acme/widget/tree/main"));
        assert!(!same_url("https://github.com/a/b", "https://github.com/a/c"));
        assert!(!same_url("https://labs.google/un", "https://labs.google/deux"));
        assert!(!same_url("https://www.google.com/search?q=a", "https://www.google.com/search?q=b"));
        assert!(!same_url("https://example.com", "https://example.com/autre"));
        assert_eq!(repo_of("https://github.com/acme/super-outil"), "acme/super-outil");
        assert_eq!(repo_of("https://github.com/search?q=acme"), "");
        assert_eq!(name_key("acme/ui"), name_key("Acme UI"));
        assert_eq!(guess_name("https://www.acme.website/"), "Acme");
        assert_eq!(guess_name("https://ui.example.com"), "Example");
        assert_eq!(clean_url("https://a.com/x?utm_source=t&id=3#top"), "https://a.com/x?id=3#top");
        let html = r#"<link rel="mask-icon" href="/m.svg"><link href="/favicon.svg" rel="icon" type="image/svg+xml"/><link rel=icon href=/a.png><link rel="apple-touch-icon" href="/t.png?v=1&amp;x=2">"#;
        assert_eq!(icon_links(html), vec!["/t.png?v=1&x=2", "/a.png", "/favicon.svg"]);
    }

    #[test]
    fn verifie_le_site_d_un_outil() {
        assert!(page_matches("Blue bird design", "https://www.bluebird.example/", "Titre : Bluebird"));
        assert!(page_matches("Acme Super Outil", "https://github.com/acme/acme-super-outil", ""));
        assert!(page_matches("Acme Site Console", "https://site.example.com/acme-console/about", "Titre : Acme Site Console"));
        assert!(page_matches("Widgetly", "https://www.widgetly.example/", ""));
        assert!(!page_matches("Widgetly", "https://www.autre.example/", "Titre : Autre"));
        assert!(useless_url("https://www.google.com/search?q=menu+de+site"));
        assert!(useless_url("https://github.com/search?q=acme"));
        assert!(useless_url("https://github.com"));
        assert!(!useless_url("https://github.com/acme/widget"));
        assert!(!useless_url("https://example.com"));
    }

    #[test]
    fn la_collection_se_lit() {
        let v: Value = serde_json::from_str(SEED).expect("seed");
        let tools = arr(&v, "tools");
        assert!(tools.iter().all(|t| CATS.iter().any(|c| c.0 == s(t, "cat"))));
    }
}
