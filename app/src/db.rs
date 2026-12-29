//! Stockage SQLite : la même base que la version Python, enrichie (sujets, idées, outils, copies vidéo).
use crate::util::{arr, new_id, now, s};
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

pub struct Db {
    conn: Mutex<Connection>,
}

pub fn t(v: impl Into<String>) -> Sql { Sql::Text(v.into()) }
pub fn opt(v: Option<String>) -> Sql { v.map(Sql::Text).unwrap_or(Sql::Null) }
pub fn js(v: &Value) -> Sql { if v.is_null() { Sql::Null } else { Sql::Text(v.to_string()) } }
pub fn int(n: i64) -> Sql { Sql::Integer(n) }
pub fn real(x: f64) -> Sql { Sql::Real(x) }
pub const NULL: Sql = Sql::Null;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS items (
    id TEXT PRIMARY KEY, url TEXT NOT NULL, url_key TEXT NOT NULL UNIQUE, platform TEXT,
    status TEXT NOT NULL DEFAULT 'queued', step TEXT, error TEXT, created_at REAL NOT NULL, updated_at REAL NOT NULL,
    title TEXT, author TEXT, duration REAL, thumbnail TEXT, upload_date TEXT, description TEXT,
    transcript TEXT, transcript_source TEXT, analysis TEXT, analysis_model TEXT, category TEXT, tags TEXT,
    relevance INTEGER, user_note TEXT, favorite INTEGER NOT NULL DEFAULT 0, note_path TEXT, attempts INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_items_status ON items(status);
CREATE INDEX IF NOT EXISTS idx_items_updated ON items(updated_at);
CREATE VIRTUAL TABLE IF NOT EXISTS items_fts USING fts5(id UNINDEXED, title, summary, tags, body, transcript, tokenize = 'unicode61 remove_diacritics 2');
CREATE TABLE IF NOT EXISTS deleted (id TEXT PRIMARY KEY, deleted_at REAL NOT NULL);
CREATE TABLE IF NOT EXISTS families (id TEXT PRIMARY KEY, name TEXT NOT NULL, pos INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS topics (id TEXT PRIMARY KEY, family_id TEXT, name TEXT NOT NULL, color TEXT, lead TEXT, synthesis TEXT, synth_at REAL, dirty INTEGER NOT NULL DEFAULT 0, updated_at REAL NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS item_topics (item_id TEXT NOT NULL, topic_id TEXT NOT NULL, pos INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (item_id, topic_id));
CREATE TABLE IF NOT EXISTS ideas (id TEXT PRIMARY KEY, name TEXT NOT NULL, def TEXT, aliases TEXT, says TEXT, updated_at REAL NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS item_ideas (item_id TEXT NOT NULL, idea_id TEXT NOT NULL, PRIMARY KEY (item_id, idea_id));
CREATE TABLE IF NOT EXISTS tools (id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT, repo TEXT, npm TEXT, url TEXT, description TEXT, install TEXT, stars INTEGER, pushed_at TEXT, archived INTEGER, status TEXT, checked_at REAL);
CREATE TABLE IF NOT EXISTS item_tools (item_id TEXT NOT NULL, tool_id TEXT NOT NULL, claimed INTEGER, PRIMARY KEY (item_id, tool_id));
CREATE TABLE IF NOT EXISTS merged (id TEXT PRIMARY KEY, into_id TEXT NOT NULL, at REAL NOT NULL);
CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v TEXT);
";

const NEW_COLS: [(&str, &str); 14] = [
    ("retry_at", "REAL"), // IA saturée : pas de nouvel essai avant cette heure
    ("space", "TEXT"), // rayon choisi à la main : travail, perso ou edit (vide : l'IA décide)
    ("skill", "TEXT"), ("skill_name", "TEXT"), ("skill_error", "TEXT"), ("skill_model", "TEXT"),
    ("format", "TEXT"), ("thumb", "TEXT"), ("media", "TEXT"), ("media_bytes", "INTEGER"),
    ("video_key", "TEXT"), ("mark", "TEXT"), ("novelty", "TEXT"), ("gone", "INTEGER"),
];
const JSON_COLS: [&str; 3] = ["tags", "analysis", "novelty"];
/// Boîte à outils : catégorie, mots-clés, description courte, origine (« boite », « ajout », vide = vidéo), ton choix d'y garder l'outil…
/// … et la vérification : « ok » (vrai outil, site officiel vérifié), « nosite » (site introuvable), « notool » (pas un outil).
const TOOL_COLS: [(&str, &str); 13] = [
    ("cat", "TEXT"), ("tags", "TEXT"), ("blurb", "TEXT"), ("src", "TEXT"), ("boxed", "INTEGER"),
    ("added_at", "REAL"), ("note", "TEXT"), ("page", "TEXT"), ("name_auto", "INTEGER"), ("cls_tries", "INTEGER"),
    ("verdict", "TEXT"), ("verdict_note", "TEXT"), ("vtries", "INTEGER"),
];

#[derive(Default)]
pub struct Rel {
    pub topics: HashMap<String, Vec<String>>,
    pub ideas: HashMap<String, Vec<String>>,
    pub tools: HashMap<String, Vec<Value>>,
}

fn row_map(r: &Row, names: &[String]) -> rusqlite::Result<Map<String, Value>> {
    let mut m = Map::new();
    for (i, name) in names.iter().enumerate() {
        let v = match r.get_ref(i)? {
            ValueRef::Null => Value::Null,
            ValueRef::Integer(n) => json!(n),
            ValueRef::Real(f) => json!(f),
            ValueRef::Text(t) => {
                let text = String::from_utf8_lossy(t).into_owned();
                if JSON_COLS.contains(&name.as_str()) { serde_json::from_str(&text).unwrap_or(Value::Null) } else { Value::String(text) }
            }
            ValueRef::Blob(_) => Value::Null,
        };
        m.insert(name.clone(), v);
    }
    if !m.get("tags").map(|v| v.is_array()).unwrap_or(false) {
        m.insert("tags".into(), json!([]));
    }
    for k in ["favorite", "gone"] {
        let b = m.get(k).and_then(|v| v.as_i64()).unwrap_or(0) != 0;
        m.insert(k.into(), json!(b));
    }
    Ok(m)
}

pub fn relations(c: &Connection) -> rusqlite::Result<Rel> {
    let mut rel = Rel::default();
    let mut st = c.prepare("SELECT item_id, topic_id FROM item_topics ORDER BY item_id, pos")?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (a, b) = row?;
        rel.topics.entry(a).or_default().push(b);
    }
    let mut st = c.prepare("SELECT item_id, idea_id FROM item_ideas ORDER BY item_id, idea_id")?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (a, b) = row?;
        rel.ideas.entry(a).or_default().push(b);
    }
    let mut st = c.prepare(
        "SELECT it.item_id, t.id, t.name, t.kind, t.repo, t.npm, t.url, t.description, t.install, t.stars, t.pushed_at, t.archived, t.status, it.claimed
         FROM item_tools it JOIN tools t ON t.id = it.tool_id ORDER BY it.rowid",
    )?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            json!({
                "id": r.get::<_, String>(1)?, "name": r.get::<_, Option<String>>(2)?, "kind": r.get::<_, Option<String>>(3)?,
                "repo": r.get::<_, Option<String>>(4)?, "npm": r.get::<_, Option<String>>(5)?, "url": r.get::<_, Option<String>>(6)?,
                "description": r.get::<_, Option<String>>(7)?, "install": r.get::<_, Option<String>>(8)?, "stars": r.get::<_, Option<i64>>(9)?,
                "pushed_at": r.get::<_, Option<String>>(10)?, "archived": r.get::<_, Option<i64>>(11)?.unwrap_or(0) != 0,
                "status": r.get::<_, Option<String>>(12)?, "claimed": r.get::<_, Option<i64>>(13)?,
            }),
        ))
    })?;
    for row in rows {
        let (a, v) = row?;
        rel.tools.entry(a).or_default().push(v);
    }
    Ok(rel)
}

fn attach(mut m: Map<String, Value>, rel: &Rel) -> Value {
    let id = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    m.insert("topics".into(), json!(rel.topics.get(&id).cloned().unwrap_or_default()));
    m.insert("ideas".into(), json!(rel.ideas.get(&id).cloned().unwrap_or_default()));
    m.insert("tools".into(), json!(rel.tools.get(&id).cloned().unwrap_or_default()));
    Value::Object(m)
}

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Db> {
        let c = Connection::open(path)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        let _: String = c.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        c.execute_batch(SCHEMA)?;
        let cols: Vec<String> = {
            let mut st = c.prepare("PRAGMA table_info(items)")?;
            let v = st.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<Vec<_>, _>>()?;
            v
        };
        for (name, ty) in NEW_COLS {
            if !cols.iter().any(|c| c == name) {
                c.execute_batch(&format!("ALTER TABLE items ADD COLUMN {name} {ty}"))?;
            }
        }
        let tcols: Vec<String> = {
            let mut st = c.prepare("PRAGMA table_info(tools)")?;
            let v = st.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<Vec<_>, _>>()?;
            v
        };
        for (name, ty) in TOOL_COLS {
            if !tcols.iter().any(|c| c == name) {
                c.execute_batch(&format!("ALTER TABLE tools ADD COLUMN {name} {ty}"))?;
            }
        }
        c.execute("UPDATE items SET status='queued', step=NULL WHERE status='processing'", [])?;
        Ok(Db { conn: Mutex::new(c) })
    }

    pub fn c(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn items(&self, filter: &str, args: Vec<Sql>) -> Vec<Value> {
        let c = self.c();
        let rel = relations(&c).unwrap_or_default();
        let mut st = match c.prepare(&format!("SELECT * FROM items {filter}")) {
            Ok(st) => st,
            Err(e) => {
                eprintln!("db: {e}");
                return vec![];
            }
        };
        let names: Vec<String> = st.column_names().into_iter().map(|n| n.to_string()).collect();
        let mut out = vec![];
        if let Ok(rows) = st.query_map(params_from_iter(args), |r| row_map(r, &names)) {
            for m in rows.flatten() {
                out.push(attach(m, &rel));
            }
        }
        out
    }

    pub fn get(&self, id: &str) -> Option<Value> {
        self.items("WHERE id=?1", vec![t(id)]).into_iter().next()
    }

    pub fn resolve(&self, id: &str) -> Option<String> {
        self.c().query_row("SELECT into_id FROM merged WHERE id=?1", [id], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn done_items(&self) -> Vec<Value> {
        self.items("WHERE status='done' ORDER BY created_at DESC", vec![])
    }

    pub fn create(&self, url: &str, key: &str, platform: &str, note: Option<String>) -> anyhow::Result<(Value, bool)> {
        // Même lien, ou même vidéo (les fiches d'avant la refonte notaient le lien sous une autre forme).
        let existing: Option<String> = self
            .c()
            .query_row("SELECT id FROM items WHERE url_key=?1 OR (video_key=?1 AND video_key<>'') ORDER BY created_at LIMIT 1", [key], |r| r.get(0))
            .optional()?;
        if let Some(id) = existing {
            return Ok((self.get(&id).unwrap_or(json!({})), false));
        }
        let id = new_id();
        let n = now();
        self.c().execute(
            "INSERT INTO items (id, url, url_key, platform, status, created_at, updated_at, user_note) VALUES (?1,?2,?3,?4,'queued',?5,?5,?6)",
            params![id, url, key, platform, n, note],
        )?;
        Ok((self.get(&id).unwrap_or(json!({})), true))
    }

    pub fn find_video_key(&self, key: &str, except: &str) -> Option<String> {
        self.c()
            .query_row("SELECT id FROM items WHERE video_key=?1 AND id<>?2 ORDER BY created_at LIMIT 1", [key, except], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn update(&self, id: &str, mut fields: Vec<(&str, Sql)>) {
        if fields.is_empty() {
            return;
        }
        fields.push(("updated_at", real(now())));
        let cols = fields.iter().enumerate().map(|(i, (k, _))| format!("{k}=?{}", i + 1)).collect::<Vec<_>>().join(", ");
        let mut args: Vec<Sql> = fields.into_iter().map(|(_, v)| v).collect();
        let n = args.len() + 1;
        args.push(t(id));
        if let Err(e) = self.c().execute(&format!("UPDATE items SET {cols} WHERE id=?{n}"), params_from_iter(args)) {
            eprintln!("db update: {e}");
        }
    }

    pub fn touch(&self, ids: &[String]) {
        let c = self.c();
        let n = now();
        for id in ids {
            let _ = c.execute("UPDATE items SET updated_at=?1 WHERE id=?2", params![n, id]);
        }
    }

    pub fn delete(&self, id: &str) {
        let c = self.c();
        for sql in [
            "DELETE FROM items WHERE id=?1",
            "DELETE FROM items_fts WHERE id=?1",
            "DELETE FROM item_topics WHERE item_id=?1",
            "DELETE FROM item_ideas WHERE item_id=?1",
            "DELETE FROM item_tools WHERE item_id=?1",
        ] {
            let _ = c.execute(sql, [id]);
        }
        let _ = c.execute("INSERT OR REPLACE INTO deleted (id, deleted_at) VALUES (?1, ?2)", params![id, now()]);
    }

    /// Une même vidéo partagée deux fois : on garde la plus ancienne fiche.
    pub fn merge(&self, dup: &str, into: &str) {
        let note: Option<String> = self.c().query_row("SELECT user_note FROM items WHERE id=?1", [dup], |r| r.get(0)).optional().ok().flatten().flatten();
        if let Some(note) = note.filter(|n| !n.trim().is_empty()) {
            let _ = self.c().execute("UPDATE items SET user_note=?1 WHERE id=?2 AND (user_note IS NULL OR user_note='')", params![note, into]);
        }
        let _ = self.c().execute("INSERT OR REPLACE INTO merged (id, into_id, at) VALUES (?1,?2,?3)", params![dup, into, now()]);
        self.delete(dup);
        self.touch(&[into.to_string()]);
    }

    pub fn next_queued(&self) -> Option<Value> {
        let id: Option<String> = {
            let c = self.c();
            let id: Option<String> = c.query_row("SELECT id FROM items WHERE status='queued' AND COALESCE(retry_at,0) <= ?1 ORDER BY created_at LIMIT 1", [now()], |r| r.get(0)).optional().ok().flatten();
            if let Some(id) = &id {
                let _ = c.execute("UPDATE items SET status='processing', attempts=attempts+1, updated_at=?1 WHERE id=?2", params![now(), id]);
            }
            id
        };
        id.and_then(|id| self.get(&id))
    }

    pub fn changed_since(&self, since: f64) -> (Vec<Value>, Vec<String>) {
        let items = self.items("WHERE updated_at > ?1 ORDER BY updated_at", vec![real(since)]);
        let c = self.c();
        let dels = match c.prepare("SELECT id FROM deleted WHERE deleted_at > ?1") {
            Ok(mut st) => st.query_map([since], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect()).unwrap_or_default(),
            Err(_) => vec![],
        };
        (items, dels)
    }

    pub fn index_fts(&self, item: &Value) {
        let a = &item["analysis"];
        let id = s(item, "id");
        let mut body: Vec<String> = vec![];
        for p in arr(a, "points_cles") {
            body.push(p.as_str().unwrap_or("").to_string());
        }
        for x in arr(a, "astuces") {
            body.push(format!("{} {}", s(x, "titre"), s(x, "detail")));
        }
        for x in arr(a, "outils") {
            body.push(format!("{} {}", s(x, "nom"), s(x, "description")));
        }
        for x in arr(a, "commandes") {
            body.push(format!("{} {}", s(x, "code"), s(x, "explication")));
        }
        body.push(s(a, "application").to_string());
        body.push(s(item, "user_note").to_string());
        let tags = arr(item, "tags").iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ");
        let title = format!("{} {}", s(a, "titre"), s(item, "title"));
        let c = self.c();
        let _ = c.execute("DELETE FROM items_fts WHERE id=?1", [id]);
        let _ = c.execute(
            "INSERT INTO items_fts (id, title, summary, tags, body, transcript) VALUES (?1,?2,?3,?4,?5,?6)",
            params![id, title, s(a, "resume"), format!("{} {}", tags, s(item, "category")), body.join("\n"), s(item, "transcript")],
        );
    }

    pub fn meta_get(&self, k: &str) -> Option<String> {
        self.c().query_row("SELECT v FROM meta WHERE k=?1", [k], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn meta_set(&self, k: &str, v: &str) {
        let _ = self.c().execute("INSERT OR REPLACE INTO meta (k, v) VALUES (?1, ?2)", [k, v]);
    }

    pub fn stats(&self) -> Value {
        let c = self.c();
        let mut by_status = Map::new();
        let mut by_cat = Map::new();
        if let Ok(mut st) = c.prepare("SELECT status, COUNT(*) FROM items GROUP BY status") {
            if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
                for (k, n) in rows.flatten() {
                    by_status.insert(k, json!(n));
                }
            }
        }
        if let Ok(mut st) = c.prepare("SELECT category, COUNT(*) FROM items WHERE category IS NOT NULL GROUP BY category ORDER BY 2 DESC") {
            if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
                for (k, n) in rows.flatten() {
                    by_cat.insert(k, json!(n));
                }
            }
        }
        let total: i64 = by_status.values().filter_map(|v| v.as_i64()).sum();
        json!({"total": total, "by_status": by_status, "by_category": by_cat})
    }
}
