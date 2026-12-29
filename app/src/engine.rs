//! Démarre le moteur : base, file de traitement, relais, serveur local et tâches de fond.
use crate::ai::Ai;
use crate::config::{self, Settings};
use crate::db::{int, js, t, Db};
use crate::similar::{self, Edge};
use crate::util::{arr, s, strs};
use crate::{api, backup, digest, links, notes, relay, skills, taxonomy, toolbox, tools, worker, ytdlp};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Notify;

/// Ce que l'app Windows fournit au moteur (notifications, démarrage avec Windows, fenêtre).
pub struct Hooks {
    pub notify: Box<dyn Fn(String, String) + Send + Sync>,
    pub autostart: Box<dyn Fn(Option<bool>) -> bool + Send + Sync>,
    pub show: Box<dyn Fn() + Send + Sync>,
    /// Fenêtre « choisir un dossier » de Windows (bloquante : à appeler hors du fil principal).
    pub pick_folder: Box<dyn Fn(Option<std::path::PathBuf>) -> Option<std::path::PathBuf> + Send + Sync>,
}

impl Hooks {
    pub fn none() -> Hooks {
        Hooks { notify: Box::new(|_, _| {}), autostart: Box::new(|_| false), show: Box::new(|| {}), pick_folder: Box::new(|_| None) }
    }
}

pub struct Engine {
    pub s: RwLock<Settings>,
    pub db: Db,
    pub ai: Ai,
    /// Pour les sites : ne se connecte jamais au réseau local.
    pub http: reqwest::Client,
    /// Pour le relais, dont tu choisis l'adresse : il peut être chez toi.
    pub http_relay: reqwest::Client,
    pub http_noredirect: reqwest::Client,
    pub wake: Notify,
    pub busy: AtomicBool,
    pub hooks: Hooks,
    pub edges: Mutex<Vec<Edge>>,
}

impl Engine {
    pub fn settings(&self) -> Settings {
        self.s.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn token(&self) -> String {
        self.s.read().unwrap_or_else(|e| e.into_inner()).token.clone()
    }

    pub fn reload(&self) {
        let fresh = config::load();
        *self.s.write().unwrap_or_else(|e| e.into_inner()) = fresh;
    }

    pub fn refresh_edges(&self) {
        let docs: Vec<similar::Doc> = self.db.done_items().iter().filter(|v| taxonomy::space(v) != taxonomy::EDIT).map(similar::doc).collect();
        *self.edges.lock().unwrap_or_else(|e| e.into_inner()) = similar::edges(&docs);
    }

    pub fn edges_json(&self) -> Value {
        let edges = self.edges.lock().unwrap_or_else(|e| e.into_inner()).clone();
        json!(edges.into_iter().map(|(a, b, sc, tools)| json!([a, b, sc, tools])).collect::<Vec<_>>())
    }

    /// Après une analyse : recherche, note Obsidian, alerte « rien de neuf », liens.
    pub fn after_done(&self, id: &str) {
        let Some(item) = self.db.get(id) else { return };
        self.db.index_fts(&item);
        let st = self.settings();
        let names = taxonomy::names(&self.db, &item);
        if let Some(p) = notes::write(&st, &item, &names) {
            self.db.update(id, vec![("note_path", t(p.to_string_lossy()))]);
        }
        if taxonomy::space(&item) == taxonomy::EDIT {
            // Un edit n'a pas de fiche à lire : ni note Obsidian, ni « rien de neuf », ni liens.
            notes::remove(&st, &item);
            self.db.update(id, vec![("note_path", crate::db::NULL), ("novelty", crate::db::NULL)]);
            skills::auto_sync(&st, &item);
            self.refresh_edges();
            return;
        }
        let others: Vec<Value> = self.db.done_items().into_iter().filter(|v| s(v, "id") != id && taxonomy::space(v) != taxonomy::EDIT).collect();
        let docs: Vec<similar::Doc> = others.iter().map(similar::doc).collect();
        let novelty = match similar::nearest(&docs, &similar::doc(&item)) {
            Some((other, score)) if score >= 0.18 => json!({"id": other, "score": (score * 100.0).round() / 100.0, "level": if score >= 0.30 { "same" } else { "close" }}),
            _ => Value::Null,
        };
        self.db.update(id, vec![("novelty", js(&novelty))]);
        self.refresh_edges();
        for idea in strs(&item, "ideas") {
            notes::write_idea(&st, &self.db, &idea);
        }
        skills::auto_sync(&st, &item); // elle a pu changer de rayon
    }
}

pub async fn start(hooks: Hooks) -> anyhow::Result<Arc<Engine>> {
    let st = config::load();
    // D'abord le port : si une autre version tourne déjà, on ne touche à rien.
    let listener = TcpListener::bind((st.host.as_str(), st.port)).await?;
    let db = Db::open(&st.db_path())?;
    let seeded = taxonomy::seed_if_empty(&db)?;
    taxonomy::ensure_families(&db);
    // Un site public ne peut pas nous renvoyer vers le réseau local.
    let redirects = reqwest::redirect::Policy::custom(|a| {
        if a.previous().len() >= 10 {
            return a.error("trop de redirections");
        }
        let from_public = a.previous().first().is_some_and(|u| links::public_url(u.as_str()));
        if from_public && !links::public_url(a.url().as_str()) { a.error("redirection vers le réseau local refusée") } else { a.follow() }
    });
    let http = reqwest::Client::builder().user_agent("cloud-brain/2").connect_timeout(Duration::from_secs(20)).redirect(redirects).dns_resolver(Arc::new(links::PublicDns)).build()?;
    let http_relay = reqwest::Client::builder().user_agent("cloud-brain/2").connect_timeout(Duration::from_secs(20)).build()?;
    let http_noredirect = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(links::PublicDns))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
        .build()?;
    let e = Arc::new(Engine {
        s: RwLock::new(st),
        db,
        ai: Ai::new(),
        http,
        http_relay,
        http_noredirect,
        wake: Notify::new(),
        busy: AtomicBool::new(false),
        hooks,
        edges: Mutex::new(vec![]),
    });
    for item in e.db.done_items() {
        if taxonomy::space(&item) == taxonomy::TRAVAIL && arr(&item, "tools").is_empty() && !arr(&item["analysis"], "outils").is_empty() {
            tools::upsert(&e.db, s(&item, "id"), &item["analysis"]);
        }
    }
    tools::repos_from_urls(&e.db);
    toolbox::seed(&e.db);
    toolbox::migrate(&e.db);
    skills::reset(&e);
    skills::auto_all(&e); // Claude Code reçoit les skills utiles (selon le réglage)
    backfill_novelty(&e);
    e.refresh_edges();
    if seeded || e.db.meta_get("notes_v2").is_none() {
        notes::write_all(&e.settings(), &e.db);
        e.db.meta_set("notes_v2", "1");
    }
    tokio::spawn(api::serve(e.clone(), listener));
    tokio::spawn(worker::run(e.clone()));
    tokio::spawn(relay::run(e.clone()));
    tokio::spawn(background(e.clone()));
    Ok(e)
}

/// Une seule fois : pour chaque ancienne vidéo, est-ce qu'elle répétait une vidéo déjà gardée ?
fn backfill_novelty(e: &Engine) {
    if e.db.meta_get("novelty_v1").is_some() {
        return;
    }
    let mut items = e.db.done_items();
    items.sort_by(|a, b| a["created_at"].as_f64().partial_cmp(&b["created_at"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    let docs: Vec<similar::Doc> = items.iter().map(similar::doc).collect();
    for i in 1..items.len() {
        if !items[i]["novelty"].is_null() {
            continue;
        }
        if let Some((other, score)) = similar::nearest(&docs[..i], &docs[i]) {
            if score >= 0.18 {
                let v = json!({"id": other, "score": (score * 100.0).round() / 100.0, "level": if score >= 0.30 { "same" } else { "close" }});
                e.db.update(s(&items[i], "id"), vec![("novelty", js(&v))]);
            }
        }
    }
    e.db.meta_set("novelty_v1", "1");
}

async fn background(e: Arc<Engine>) {
    tokio::time::sleep(Duration::from_secs(8)).await;
    let mut tick: u64 = 0;
    loop {
        if tick % 2160 == 0 {
            ytdlp::maybe_update(&e).await;
        }
        if tick == 3 {
            tools::backfill_repos(&e).await;
        }
        if !e.busy.load(Ordering::SeqCst) {
            skills::next_missing(&e).await;
        }
        if !e.busy.load(Ordering::SeqCst) {
            backfill_one(&e).await;
        }
        if tick % 3 == 1 {
            tools::verify_next(&e).await;
        }
        if tick % 3 == 0 {
            toolbox::classify_next(&e).await;
        }
        toolbox::check_next(&e).await; // ne fait rien quand tout est vérifié
        // La sauvegarde du jour : 3 minutes après le lancement, puis vérifiée chaque heure.
        if tick % 180 == 9 && e.settings().backup && backup::due(&e) {
            if let Err(err) = backup::run(&e).await {
                eprintln!("sauvegarde : {err}");
            }
        }
        if tick % 6 == 2 {
            taxonomy::synthesize_dirty(&e, 1).await;
        }
        if tick % 90 == 45 {
            skills::retry_failed(&e); // toutes les 30 minutes
        }
        if tick % 30 == 5 {
            digest::maybe_notify(&e);
        }
        tick += 1;
        tokio::time::sleep(Duration::from_secs(20)).await;
    }
}

/// Rattrapage en douceur pour les vidéos d'avant : miniature, identifiant, copie de la vidéo.
async fn backfill_one(e: &Engine) {
    let st = e.settings();
    let filter = if st.keep_media {
        "WHERE status='done' AND COALESCE(gone,0)=0 AND (thumb IS NULL OR video_key IS NULL OR media IS NULL) ORDER BY created_at DESC LIMIT 1"
    } else {
        "WHERE status='done' AND COALESCE(gone,0)=0 AND (thumb IS NULL OR video_key IS NULL) ORDER BY created_at DESC LIMIT 1"
    };
    let Some(item) = e.db.items(filter, vec![]).into_iter().next() else { return };
    let id = s(&item, "id").to_string();
    let url = s(&item, "url").to_string();
    let tries_key = format!("bf:{id}");
    let tries: u32 = e.db.meta_get(&tries_key).and_then(|v| v.parse().ok()).unwrap_or(0);
    match ytdlp::info(e, &url).await {
        Ok(info) => {
            let mut fields = vec![];
            if item["video_key"].is_null() {
                let vid = info["id"].as_str().unwrap_or("");
                let key = if vid.is_empty() { String::new() } else { format!("{}:{vid}", info["extractor_key"].as_str().unwrap_or("").to_lowercase()) };
                if !key.is_empty() {
                    if let Some(other) = e.db.find_video_key(&key, &id) {
                        let other_created = e.db.get(&other).and_then(|o| o["created_at"].as_f64()).unwrap_or(0.0);
                        let mine = item["created_at"].as_f64().unwrap_or(0.0);
                        let (dup, into) = if mine >= other_created { (id.clone(), other) } else { (other, id.clone()) };
                        if let Some(d) = e.db.get(&dup) {
                            notes::remove(&st, &d);
                        }
                        e.db.merge(&dup, &into);
                        if let Some(kept) = e.db.get(&into) {
                            let names = taxonomy::names(&e.db, &kept);
                            if let Some(p) = notes::write(&st, &kept, &names) {
                                e.db.update(&into, vec![("note_path", t(p.to_string_lossy()))]);
                            }
                        }
                        e.refresh_edges();
                        return;
                    }
                }
                fields.push(("video_key", t(key)));
            }
            if item["thumb"].is_null() {
                let name = ytdlp::save_thumb(e, &id, info["thumbnail"].as_str().unwrap_or("")).await.unwrap_or_default();
                fields.push(("thumb", t(name)));
            }
            if st.keep_media && item["media"].is_null() {
                let work = st.work_dir().join(format!("bf-{id}"));
                match ytdlp::download(e, &url, &work, true).await {
                    Ok(p) => match worker::keep_copy(&st.videos_dir(), &id, &p).await {
                        Some((name, size)) => {
                            fields.push(("media", t(name)));
                            fields.push(("media_bytes", int(size)));
                        }
                        None => fields.push(("media", t(""))),
                    },
                    Err(_) => fields.push(("media", t(""))),
                }
                let _ = tokio::fs::remove_dir_all(&work).await;
            }
            e.db.update(&id, fields);
        }
        Err(err) => {
            let msg = err.to_string();
            let gone = ytdlp::is_gone(&msg);
            if gone || tries >= 2 {
                let mut fields = vec![];
                if gone {
                    fields.push(("gone", int(1)));
                }
                if item["thumb"].is_null() {
                    fields.push(("thumb", t("")));
                }
                if item["video_key"].is_null() {
                    fields.push(("video_key", t("")));
                }
                if item["media"].is_null() {
                    fields.push(("media", t("")));
                }
                e.db.update(&id, fields);
            } else {
                e.db.meta_set(&tries_key, &(tries + 1).to_string());
            }
        }
    }
}
