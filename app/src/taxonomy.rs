//! Familles, sujets et idées : comment les vidéos sont rangées et reliées entre elles.
use crate::analysis::parse_json;
use crate::db::{t, Db};
use crate::engine::Engine;
use crate::notes;
use crate::util::{arr, norm, now, s, short, slug, strs};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const PALETTE: [&str; 12] = ["#ff8fa8", "#a99bff", "#7cc4ff", "#5ee0b5", "#ffb35c", "#f2d36b", "#59d0e8", "#c8f04a", "#ff9f6e", "#b9e769", "#e48bff", "#8fd3ff"];

/// Trois rayons. « travail » : tout ce qui sert au métier. « perso » : des conseils pour soi, hors travail.
/// « edit » : une vidéo gardée pour la regarder et l'écouter ; son texte ne compte pas.
pub const TRAVAIL: &str = "travail";
pub const PERSO: &str = "perso";
pub const EDIT: &str = "edit";
pub const FAM_PERSO: &str = "Développement personnel";
pub const FAM_EDITS: &str = "Edits";

pub fn valid_space(v: &str) -> bool {
    [TRAVAIL, PERSO, EDIT].contains(&v)
}

/// Le rayon d'une vidéo : ton choix d'abord, sinon celui de l'IA. Les anciennes fiches sont au rayon travail.
pub fn space(item: &Value) -> &str {
    let mine = s(item, "space");
    if valid_space(mine) {
        return mine;
    }
    let ai = s(&item["analysis"], "rayon");
    if valid_space(ai) { ai } else { TRAVAIL }
}

/// Le rayon d'une famille, d'après son nom.
pub fn family_space(name: &str) -> &'static str {
    let n = norm(name);
    if n == norm(FAM_PERSO) {
        PERSO
    } else if n == norm(FAM_EDITS) {
        EDIT
    } else {
        TRAVAIL
    }
}

/// Les familles « Développement personnel » et « Edits » existent toujours, même vides, et se rangent après celles du travail.
pub fn ensure_families(db: &Db) {
    let c = db.c();
    let known: Vec<String> = c.prepare("SELECT name FROM families").and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0)).map(|x| x.flatten().collect())).unwrap_or_default();
    for (id, name, pos) in [("perso", FAM_PERSO, 900), ("edits", FAM_EDITS, 901)] {
        if !known.iter().any(|k| norm(k) == norm(name)) {
            let id = unique_id(&c, "families", id);
            let _ = c.execute("INSERT INTO families (id, name, pos) VALUES (?1,?2,?3)", params![id, name, pos]);
        }
    }
}

pub struct TaxLists {
    pub families: Vec<(String, String)>,
    pub topics: Vec<(String, String, String)>,
    pub ideas: Vec<(String, String, String)>,
}

/// Premier lancement : les familles de départ (seed/taxonomy.json). Les sujets et les idées naissent ensuite de tes vidéos.
pub fn seed_if_empty(db: &Db) -> Result<bool> {
    let n: i64 = db.c().query_row("SELECT COUNT(*) FROM topics", [], |r| r.get(0))?;
    if n > 0 {
        return Ok(false);
    }
    let seed: Value = serde_json::from_str(include_str!("../seed/taxonomy.json"))?;
    let existing: HashSet<String> = {
        let c = db.c();
        let mut st = c.prepare("SELECT id FROM items")?;
        let v = st.query_map([], |r| r.get::<_, String>(0))?.flatten().collect();
        v
    };
    let stamp = now();
    {
        let mut c = db.c();
        let tx = c.transaction()?;
        let mut family_of: HashMap<String, String> = HashMap::new();
        for (pos, f) in arr(&seed, "families").iter().enumerate() {
            tx.execute("INSERT OR IGNORE INTO families (id, name, pos) VALUES (?1,?2,?3)", params![s(f, "id"), s(f, "name"), pos as i64])?;
            for topic in strs(f, "topics") {
                family_of.insert(topic, s(f, "id").to_string());
            }
        }
        for tp in arr(&seed, "topics") {
            let synthesis = json!({"keep": tp["keep"], "todo": tp["todo"], "doubt": tp["doubt"]});
            tx.execute(
                "INSERT OR IGNORE INTO topics (id, family_id, name, color, lead, synthesis, synth_at, dirty, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,0,?7)",
                params![s(tp, "id"), family_of.get(s(tp, "id")).cloned().unwrap_or_default(), s(tp, "name"), s(tp, "color"), s(tp, "lead"), synthesis.to_string(), stamp],
            )?;
        }
        for idea in arr(&seed, "ideas") {
            tx.execute(
                "INSERT OR IGNORE INTO ideas (id, name, def, aliases, says, updated_at) VALUES (?1,?2,?3,?4,?5,?6)",
                params![s(idea, "id"), s(idea, "name"), s(idea, "def"), idea["alias"].to_string(), idea["says"].to_string(), stamp],
            )?;
            for vid in strs(idea, "v") {
                if existing.contains(&vid) {
                    tx.execute("INSERT OR IGNORE INTO item_ideas (item_id, idea_id) VALUES (?1,?2)", params![vid, s(idea, "id")])?;
                }
            }
        }
        if let Some(items) = seed["items"].as_object() {
            for (id, info) in items {
                if !existing.contains(id) {
                    continue;
                }
                let topics = strs(info, "topics");
                for (pos, tp) in topics.iter().enumerate() {
                    tx.execute("INSERT OR IGNORE INTO item_topics (item_id, topic_id, pos) VALUES (?1,?2,?3)", params![id, tp, pos as i64])?;
                }
                let main_name: Option<String> = match topics.first() {
                    Some(tp) => tx.query_row("SELECT name FROM topics WHERE id=?1", [tp], |r| r.get(0)).optional()?,
                    None => None,
                };
                tx.execute("UPDATE items SET format=?1, category=COALESCE(?2, category), updated_at=?3 WHERE id=?4", params![s(info, "format"), main_name, stamp, id])?;
            }
        }
        tx.commit()?;
    }
    if let Some(m) = seed["merge"].as_object() {
        for (dup, into) in m {
            let into = into.as_str().unwrap_or("");
            if existing.contains(dup) && existing.contains(into) {
                db.merge(dup, into);
            }
        }
    }
    db.meta_set("seeded", &stamp.to_string());
    Ok(true)
}

pub fn lists(db: &Db) -> TaxLists {
    let c = db.c();
    let q2 = |sql: &str| -> Vec<(String, String)> {
        c.prepare(sql).and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect())).unwrap_or_default()
    };
    let families = q2("SELECT id, name FROM families ORDER BY pos");
    let fam: HashMap<String, String> = families.iter().cloned().collect();
    let topics = c
        .prepare("SELECT id, name, family_id FROM topics ORDER BY name")
        .and_then(|mut st| {
            st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default())))
                .map(|rows| rows.flatten().map(|(a, b, f)| (a, b, fam.get(&f).cloned().unwrap_or_default())).collect())
        })
        .unwrap_or_default();
    let ideas = c
        .prepare("SELECT id, name, COALESCE(def,'') FROM ideas ORDER BY name")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|rows| rows.flatten().collect()))
        .unwrap_or_default();
    TaxLists { families, topics, ideas }
}

fn unique_id(c: &Connection, table: &str, base: &str) -> String {
    let mut id = base.to_string();
    let mut n = 2;
    while c.query_row(&format!("SELECT 1 FROM {table} WHERE id=?1"), [&id], |_| Ok(())).optional().ok().flatten().is_some() {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

fn find_or_create_topic(c: &Connection, name: &str, family: &str) -> rusqlite::Result<String> {
    let key = norm(name.trim());
    let topics: Vec<(String, String)> = c.prepare("SELECT id, name FROM topics")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.flatten().collect();
    if let Some((id, _)) = topics.iter().find(|(id, n)| norm(n) == key || *id == slug(name)) {
        return Ok(id.clone());
    }
    let family = if family.trim().is_empty() { "Autres" } else { family.trim() };
    let fams: Vec<(String, String)> = c.prepare("SELECT id, name FROM families")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.flatten().collect();
    let fam_id = match fams.iter().find(|(_, n)| norm(n) == norm(family)) {
        Some((id, _)) => id.clone(),
        None => {
            let id = unique_id(c, "families", &slug(family));
            c.execute("INSERT INTO families (id, name, pos) VALUES (?1,?2,?3)", params![id, family, fams.len() as i64])?;
            id
        }
    };
    let id = unique_id(c, "topics", &slug(name));
    let color = PALETTE[topics.len() % PALETTE.len()];
    c.execute(
        "INSERT INTO topics (id, family_id, name, color, lead, synthesis, dirty, updated_at) VALUES (?1,?2,?3,?4,'',NULL,1,?5)",
        params![id, fam_id, name.trim(), color, now()],
    )?;
    Ok(id)
}

/// Le rayon d'un sujet qui existe déjà (None : sujet inconnu).
fn topic_space(c: &Connection, name: &str) -> Option<&'static str> {
    let key = norm(name.trim());
    let rows: Vec<(String, String, String)> = c
        .prepare("SELECT t.id, t.name, COALESCE(f.name,'') FROM topics t LEFT JOIN families f ON f.id=t.family_id")
        .ok()?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .ok()?
        .flatten()
        .collect();
    rows.iter().find(|(id, n, _)| norm(n) == key || *id == slug(name)).map(|(_, _, f)| family_space(f))
}

fn find_idea(c: &Connection, name: &str) -> Option<String> {
    let key = norm(name.trim());
    let rows: Vec<(String, String, String)> = c
        .prepare("SELECT id, name, COALESCE(aliases,'[]') FROM ideas")
        .ok()?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .ok()?
        .flatten()
        .collect();
    rows.into_iter()
        .find(|(id, n, aliases)| {
            norm(n) == key || *id == slug(name) || serde_json::from_str::<Vec<String>>(aliases).unwrap_or_default().iter().any(|a| norm(a) == key)
        })
        .map(|r| r.0)
}

/// Range une vidéo analysée : sujets, idées. Renvoie les sujets (le principal d'abord).
pub fn assign(db: &Db, item_id: &str, a: &Value) -> Vec<String> {
    let c = db.c();
    let space = if valid_space(s(a, "rayon")) { s(a, "rayon") } else { TRAVAIL };
    let family = match space {
        PERSO => FAM_PERSO.to_string(),
        EDIT => FAM_EDITS.to_string(),
        _ => Some(s(a, "famille").to_string()).filter(|f| family_space(f) == TRAVAIL).unwrap_or_default(),
    };
    // Un sujet reste dans son rayon : une vidéo perso ne se glisse pas dans un sujet de travail, ni l'inverse.
    let mut wanted: Vec<String> = strs(a, "sujets").into_iter().filter(|n| !n.trim().is_empty() && topic_space(&c, n).map(|x| x == space).unwrap_or(true)).collect();
    if space == EDIT {
        wanted = vec![FAM_EDITS.to_string()];
    } else if space == PERSO && wanted.is_empty() {
        wanted = vec!["Conseils de vie".to_string()];
    }
    let mut tids: Vec<String> = vec![];
    for name in wanted.iter().take(2) {
        if let Ok(id) = find_or_create_topic(&c, name, &family) {
            if !tids.contains(&id) {
                tids.push(id);
            }
        }
    }
    if tids.is_empty() {
        if let Ok(id) = find_or_create_topic(&c, "À classer", "Autres") {
            tids.push(id);
        }
    }
    let defs: HashMap<String, String> = arr(a, "nouvelles_idees").iter().map(|x| (norm(s(x, "nom")), s(x, "definition").to_string())).collect();
    let mut names = strs(a, "idees");
    names.extend(arr(a, "nouvelles_idees").iter().map(|x| s(x, "nom").to_string()));
    let mut iids: Vec<String> = vec![];
    for name in names.iter().filter(|n| !n.trim().is_empty()) {
        if iids.len() >= 5 {
            break;
        }
        let id = match find_idea(&c, name) {
            Some(id) => Some(id),
            None => defs.get(&norm(name)).map(|def| {
                let id = unique_id(&c, "ideas", &slug(name));
                let _ = c.execute("INSERT INTO ideas (id, name, def, aliases, says, updated_at) VALUES (?1,?2,?3,'[]','[]',?4)", params![id, name.trim(), def, now()]);
                id
            }),
        };
        if let Some(id) = id {
            if !iids.contains(&id) {
                iids.push(id);
            }
        }
    }
    // Les sujets qu'elle quitte devront réécrire leur synthèse sans elle.
    let _ = c.execute("UPDATE topics SET dirty=1 WHERE id IN (SELECT topic_id FROM item_topics WHERE item_id=?1)", [item_id]);
    let _ = c.execute("DELETE FROM item_topics WHERE item_id=?1", [item_id]);
    let _ = c.execute("DELETE FROM item_ideas WHERE item_id=?1", [item_id]);
    for (pos, tid) in tids.iter().enumerate() {
        let _ = c.execute("INSERT OR IGNORE INTO item_topics (item_id, topic_id, pos) VALUES (?1,?2,?3)", params![item_id, tid, pos as i64]);
        let _ = c.execute("UPDATE topics SET dirty=1, updated_at=?1 WHERE id=?2", params![now(), tid]);
    }
    for iid in &iids {
        let _ = c.execute("INSERT OR IGNORE INTO item_ideas (item_id, idea_id) VALUES (?1,?2)", params![item_id, iid]);
    }
    tids
}

pub fn topic_name(db: &Db, id: &str) -> Option<String> {
    db.c().query_row("SELECT name FROM topics WHERE id=?1", [id], |r| r.get(0)).optional().ok().flatten()
}

pub fn names(db: &Db, item: &Value) -> notes::Names {
    let c = db.c();
    let look = |table: &str, ids: Vec<String>| -> Vec<String> {
        ids.iter().filter_map(|id| c.query_row(&format!("SELECT name FROM {table} WHERE id=?1"), [id], |r| r.get::<_, String>(0)).optional().ok().flatten()).collect()
    };
    notes::Names { topics: look("topics", strs(item, "topics")), ideas: look("ideas", strs(item, "ideas")) }
}

/// Tout ce dont l'interface a besoin pour ranger et relier les vidéos.
pub fn json(db: &Db) -> Value {
    let c = db.c();
    let families: Vec<Value> = c
        .prepare("SELECT id, name FROM families ORDER BY pos")
        .and_then(|mut st| st.query_map([], |r| {
            let name: String = r.get(1)?;
            Ok(json!({"id": r.get::<_, String>(0)?, "space": family_space(&name), "name": name}))
        }).map(|rows| rows.flatten().collect()))
        .unwrap_or_default();
    let topics: Vec<Value> = c
        .prepare("SELECT id, family_id, name, color, lead, synthesis, synth_at, updated_at FROM topics ORDER BY name")
        .and_then(|mut st| {
            st.query_map([], |r| {
                let syn: Option<String> = r.get(5)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?, "family": r.get::<_, Option<String>>(1)?, "name": r.get::<_, String>(2)?,
                    "color": r.get::<_, Option<String>>(3)?, "lead": r.get::<_, Option<String>>(4)?,
                    "synthesis": syn.and_then(|x| serde_json::from_str::<Value>(&x).ok()).unwrap_or(json!({"keep": [], "todo": [], "doubt": []})),
                    "synth_at": r.get::<_, Option<f64>>(6)?, "updated_at": r.get::<_, Option<f64>>(7)?,
                }))
            })
            .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    let ideas: Vec<Value> = c
        .prepare("SELECT id, name, def, aliases, says FROM ideas ORDER BY name")
        .and_then(|mut st| {
            st.query_map([], |r| {
                let aliases: Option<String> = r.get(3)?;
                let says: Option<String> = r.get(4)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "def": r.get::<_, Option<String>>(2)?,
                    "aliases": aliases.and_then(|x| serde_json::from_str::<Value>(&x).ok()).unwrap_or(json!([])),
                    "says": says.and_then(|x| serde_json::from_str::<Value>(&x).ok()).unwrap_or(json!([])),
                }))
            })
            .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    json!({"families": families, "topics": topics, "ideas": ideas})
}

const SYNTH_SYSTEM: &str = "Tu tiens la page de synthèse d'un sujet dans le « second cerveau » de l'utilisateur ({profile}).
À partir des fiches de vidéos ci-dessous, écris une synthèse courte, concrète et fidèle : rien qui ne soit dans les fiches.
Chaque élément cite les fiches d'où il vient, par leur identifiant de 12 caractères.
Phrases courtes, en français, sans jargon inutile.";

const SYNTH_PERSO: &str = "

Ce sujet est du développement personnel : ces vidéos sont pour l'utilisateur lui-même, pas pour son métier. Tutoie-le.
« a_faire » contient des gestes simples de la vie de tous les jours, jamais des actions sur ses projets ou son code.
« a_verifier » signale les conseils simplistes, culpabilisants ou contraires à ce qu'on sait en santé ou en psychologie.";

fn synth_schema() -> Value {
    let item = json!({"type": "OBJECT", "properties": {"texte": {"type": "STRING"}, "sources": {"type": "ARRAY", "items": {"type": "STRING"}}}, "required": ["texte", "sources"]});
    json!({"type": "OBJECT", "properties": {
        "intro": {"type": "STRING", "description": "Une ou deux phrases : ce que les vidéos de ce sujet disent ensemble"},
        "retenir": {"type": "ARRAY", "items": item, "description": "3 à 5 choses à retenir"},
        "a_faire": {"type": "ARRAY", "items": item, "description": "2 à 6 actions concrètes à faire sur ses projets"},
        "a_verifier": {"type": "ARRAY", "items": item, "description": "0 à 3 affirmations douteuses ou limites"}
    }, "required": ["intro", "retenir", "a_faire", "a_verifier"]})
}

pub fn fiche(v: &Value) -> String {
    let a = &v["analysis"];
    let mut out = vec![format!("[{}] {}", s(v, "id"), s(a, "titre")), format!("Résumé : {}", s(a, "resume"))];
    for p in arr(a, "points_cles").iter().take(8) {
        out.push(format!("- {}", p.as_str().unwrap_or("")));
    }
    for x in arr(a, "astuces").iter().take(8) {
        out.push(format!("- Astuce : {} : {}", s(x, "titre"), short(s(x, "detail"), 220)));
    }
    for x in arr(a, "outils").iter().take(8) {
        out.push(format!("- Outil : {} ({}) : {}", s(x, "nom"), s(x, "type"), s(x, "description")));
    }
    for x in arr(a, "a_verifier").iter().take(4) {
        out.push(format!("- À vérifier : {}", x.as_str().unwrap_or("")));
    }
    out.join("\n")
}

/// Réécrit la synthèse des sujets qui ont reçu de nouvelles vidéos.
pub async fn synthesize_dirty(e: &Engine, max: usize) {
    let s_ = e.settings();
    if s_.gemini_key.is_empty() && s_.groq_key.is_empty() {
        return;
    }
    let dirty: Vec<(String, String, String)> = {
        let c = e.db.c();
        c.prepare("SELECT t.id, t.name, COALESCE(f.name,'') FROM topics t LEFT JOIN families f ON f.id=t.family_id WHERE t.dirty=1 AND (t.synth_at IS NULL OR t.synth_at < ?1) LIMIT ?2")
            .and_then(|mut st| st.query_map(params![now() - 300.0, max as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|rows| rows.flatten().collect()))
            .unwrap_or_default()
    };
    for (id, name, family) in dirty {
        if family_space(&family) == EDIT {
            let _ = e.db.c().execute("UPDATE topics SET dirty=0 WHERE id=?1", [&id]); // des edits n'ont rien à synthétiser
            continue;
        }
        let vids = e.db.items("WHERE status='done' AND id IN (SELECT item_id FROM item_topics WHERE topic_id=?1) ORDER BY created_at DESC LIMIT 25", vec![t(&id)]);
        if vids.is_empty() {
            let _ = e.db.c().execute("UPDATE topics SET dirty=0 WHERE id=?1", [&id]);
            continue;
        }
        let known: HashSet<String> = vids.iter().map(|v| s(v, "id").to_string()).collect();
        let ctx = vids.iter().map(fiche).collect::<Vec<_>>().join("\n\n");
        let prompt = format!("Sujet : {name}\n\nFiches :\n\n{ctx}\n\nÉcris la synthèse au format JSON demandé.");
        let mut system = SYNTH_SYSTEM.replace("{profile}", &s_.profile);
        if family_space(&family) == PERSO {
            system.push_str(SYNTH_PERSO);
        }
        match e.ai.generate(&s_, &system, &prompt, Some(&synth_schema()), None).await {
            Ok((text, _)) => {
                let Ok(v) = parse_json(&text) else { continue };
                let conv = |k: &str| -> Value {
                    json!(arr(&v, k)
                        .iter()
                        .map(|x| json!([s(x, "texte"), strs(x, "sources").into_iter().filter(|id| known.contains(id)).collect::<Vec<_>>()]))
                        .collect::<Vec<_>>())
                };
                let syn = json!({"keep": conv("retenir"), "todo": conv("a_faire"), "doubt": conv("a_verifier")});
                let _ = e.db.c().execute(
                    "UPDATE topics SET lead=?1, synthesis=?2, synth_at=?3, dirty=0, updated_at=?3 WHERE id=?4",
                    params![s(&v, "intro"), syn.to_string(), now(), id],
                );
                notes::write_topic(&e.settings(), &e.db, &id);
            }
            Err(err) => {
                eprintln!("synthèse {name} : {err}");
                let _ = e.db.c().execute("UPDATE topics SET synth_at=?1 WHERE id=?2", params![now(), id]);
                break;
            }
        }
    }
}
