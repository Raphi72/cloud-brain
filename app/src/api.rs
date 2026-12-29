//! Serveur local : l'interface du PC, l'app Android et le chat passent par ici.
use crate::config::{self, Settings, VERSION};
use crate::db::{int, t, NULL};
use crate::engine::Engine;
use crate::util::{is_hex_id, quiet_std, s};
use crate::{backup, digest, links, notes, skills, taxonomy, toolbox};
use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_stream::wrappers::ReceiverStream;
use tower::ServiceExt;
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};

type E = Arc<Engine>;

pub async fn serve(e: E, listener: TcpListener) {
    let app = router(e);
    if let Err(err) = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await {
        eprintln!("serveur : {err}");
    }
}

fn router(e: E) -> Router {
    let st = e.settings();
    let port = st.port;
    let origins: Vec<HeaderValue> = ["https://appassets.androidplatform.net".to_string(), format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}")]
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    let cors = CorsLayer::new().allow_origin(AllowOrigin::list(origins)).allow_methods(Any).allow_headers(Any).allow_private_network(true);
    // L'interface est revérifiée à chaque ouverture : après une mise à jour, jamais d'ancienne version en cache.
    let web = tower::ServiceBuilder::new()
        .map_response(|mut r: axum::http::Response<tower_http::services::fs::ServeFileSystemResponseBody>| {
            r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            r
        })
        .service(ServeDir::new(st.web_dir()));
    Router::new()
        .route("/api/health", get(health))
        .route("/api/session", get(session))
        .route("/api/items", post(add_item).get(list_items))
        .route("/api/items/{id}", get(get_item).patch(patch_item).delete(delete_item))
        .route("/api/items/{id}/retry", post(retry))
        .route("/api/items/{id}/markdown", get(markdown))
        .route("/api/items/{id}/skill", post(make_skill))
        .route("/api/items/{id}/skill/install", get(skill_status).post(skill_install).delete(skill_uninstall))
        .route("/api/sync", get(sync))
        .route("/api/thumb/{id}", get(thumb))
        .route("/api/video/{id}", get(video))
        .route("/api/chat", post(chat))
        .route("/api/ask", post(ask))
        .route("/api/stats", get(stats))
        .route("/api/config", get(public_config))
        .route("/api/digest", get(digest_route))
        .route("/api/settings", get(get_settings).post(set_settings))
        .route("/api/storage/clear", post(clear_videos))
        .route("/api/open", post(open))
        .route("/api/claude", get(claude_status))
        .route("/api/claude/{target}", post(claude_connect))
        .route("/api/tools", get(tools_get).post(tools_add))
        .route("/api/tools/update", post(tools_update))
        .route("/api/tools/delete", post(tools_delete))
        .route("/api/tools/recommend", post(tools_recommend))
        .route("/api/icon/{host}", get(icon))
        .route("/api/backup", post(backup_now))
        .route("/api/backup/folder", post(backup_folder))
        .layer(middleware::from_fn_with_state(e.clone(), auth))
        .layer(cors)
        .with_state(e)
        .fallback_service(web)
}

fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({"detail": msg.into()}))).into_response()
}

fn forbid() -> Response {
    err(StatusCode::FORBIDDEN, "Disponible uniquement depuis le PC")
}

/// Vraie requête de l'app du PC : depuis cet ordinateur et pas depuis un autre site web.
fn local(addr: &SocketAddr, headers: &HeaderMap, port: u16) -> bool {
    if !addr.ip().is_loopback() {
        return false;
    }
    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        None => true,
        Some(o) => o == format!("http://127.0.0.1:{port}") || o == format!("http://localhost:{port}"),
    }
}

fn query_token(q: Option<&str>) -> Option<String> {
    q?.split('&').find_map(|kv| kv.strip_prefix("token=").map(String::from))
}

/// Toute l'API demande le jeton, y compris depuis le PC : un site web ouvert ne peut plus lire ta bibliothèque.
async fn auth(State(e): State<E>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    if req.method() == Method::OPTIONS || path == "/api/health" || path == "/api/session" {
        return next.run(req).await;
    }
    let token = req.headers().get("x-brain-token").and_then(|v| v.to_str().ok()).map(String::from).or_else(|| query_token(req.uri().query()));
    if token.as_deref() != Some(e.token().as_str()) {
        return err(StatusCode::UNAUTHORIZED, "Jeton invalide. Vérifie le jeton dans les réglages de l'app.");
    }
    next.run(req).await
}

async fn health() -> Json<Value> {
    Json(json!({"ok": true, "app": "cloud-brain", "version": VERSION}))
}

/// Le jeton pour l'interface du PC, seulement pour une page servie par Cloud Brain lui-même.
async fn session(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    let port = e.settings().port;
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let host_ok = host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}");
    if !local(&addr, &headers, port) || !host_ok {
        return forbid();
    }
    Json(json!({"token": e.token(), "local": true, "version": VERSION})).into_response()
}

async fn add_item(State(e): State<E>, Json(body): Json<Value>) -> Response {
    let text = s(&body, "url").to_string();
    let Some(url) = links::extract(&text) else { return err(StatusCode::BAD_REQUEST, "Aucun lien trouvé dans le texte partagé") };
    let real = links::resolve(&e.http_noredirect, &url).await;
    let note = body["note"].as_str().map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
    if !links::is_video(&real) {
        // Un site, un dépôt GitHub : il rejoint la boîte à outils au lieu d'être analysé comme une vidéo.
        let typed = note.is_some();
        let note = note.or_else(|| Some(text.replace(&url, "").trim().to_string()).filter(|x| !x.is_empty()));
        return match toolbox::add_link(&e.db, &url, note, typed) {
            Ok((id, created)) => {
                if created {
                    toolbox::spawn_classify(&e);
                }
                Json(json!({"created": created, "kind": "tool", "tool": toolbox::brief(&e.db, &id), "item": Value::Null})).into_response()
            }
            Err(x) => err(StatusCode::INTERNAL_SERVER_ERROR, x.to_string()),
        };
    }
    match e.db.create(&url, &links::key(&real), &links::platform(&url), note.clone()) {
        Ok((mut item, created)) => {
            if created && taxonomy::valid_space(s(&body, "space")) {
                e.db.update(s(&item, "id"), vec![("space", t(s(&body, "space")))]);
            }
            if !created {
                if let Some(n) = note {
                    if s(&item, "user_note").is_empty() {
                        e.db.update(s(&item, "id"), vec![("user_note", t(n))]);
                    }
                }
            }
            e.wake.notify_one();
            if let Some(o) = item.as_object_mut() {
                o.remove("transcript");
            }
            Json(json!({"item": item, "created": created})).into_response()
        }
        Err(x) => err(StatusCode::INTERNAL_SERVER_ERROR, x.to_string()),
    }
}

async fn list_items(State(e): State<E>) -> Response {
    let mut items = e.db.items("ORDER BY created_at DESC LIMIT 1000", vec![]);
    for it in items.iter_mut() {
        if let Some(o) = it.as_object_mut() {
            o.remove("transcript");
        }
    }
    Json(json!({"items": items, "stats": e.db.stats()})).into_response()
}

async fn get_item(State(e): State<E>, Path(id): Path<String>) -> Response {
    if let Some(item) = e.db.get(&id) {
        return Json(item).into_response();
    }
    if let Some(into) = e.db.resolve(&id) {
        if let Some(mut item) = e.db.get(&into) {
            item["merged_from"] = json!(id);
            return Json(item).into_response();
        }
    }
    err(StatusCode::NOT_FOUND, "Introuvable")
}

fn rewrite_note(e: &Engine, id: &str) {
    let Some(item) = e.db.get(id) else { return };
    if s(&item, "status") != "done" {
        return;
    }
    let names = taxonomy::names(&e.db, &item);
    if let Some(p) = notes::write(&e.settings(), &item, &names) {
        e.db.update(id, vec![("note_path", t(p.to_string_lossy()))]);
    }
    e.db.index_fts(&item);
}

async fn patch_item(State(e): State<E>, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let Some(before) = e.db.get(&id) else { return err(StatusCode::NOT_FOUND, "Introuvable") };
    let mut fields = vec![];
    let space = s(&body, "space");
    if taxonomy::valid_space(space) && space != taxonomy::space(&before) {
        // Changer de rayon : la vidéo repart à l'analyse, avec les consignes de ce rayon.
        fields.push(("space", t(space)));
        if s(&before, "status") == "done" {
            fields.extend([("status", t("queued")), ("step", NULL), ("error", NULL), ("retry_at", NULL), ("skill_error", NULL)]);
        }
    }
    if let Some(m) = body.get("mark") {
        let v = m.as_str().filter(|x| ["a_tester", "teste", "pas_pour_moi"].contains(x));
        fields.push(("mark", v.map(t).unwrap_or(NULL)));
    }
    if let Some(n) = body.get("user_note") {
        fields.push(("user_note", n.as_str().map(t).unwrap_or(NULL)));
    }
    if let Some(f) = body.get("favorite") {
        fields.push(("favorite", int(f.as_bool().unwrap_or(false) as i64)));
    }
    let marked = body.get("mark").is_some();
    e.db.update(&id, fields);
    e.wake.notify_one();
    rewrite_note(&e, &id);
    let item = e.db.get(&id).unwrap_or(json!({}));
    if marked {
        skills::auto_sync(&e.settings(), &item); // marquée « À tester » : son skill rejoint Claude Code (selon le réglage)
    }
    Json(item).into_response()
}

fn remove_files(st: &Settings, item: &Value) {
    let id = s(item, "id");
    for name in [s(item, "thumb"), s(item, "media")] {
        if !name.is_empty() && !name.contains(['/', '\\']) {
            let _ = std::fs::remove_file(st.thumbs_dir().join(name));
            let _ = std::fs::remove_file(st.videos_dir().join(name));
        }
    }
    let skill = s(item, "skill_name");
    if !skill.is_empty() && !skill.contains(['/', '\\', '.']) {
        let dir = st.skills_dir.join(skill);
        if std::fs::read_to_string(dir.join(".brain_id")).map(|x| x.trim() == id).unwrap_or(false) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

async fn delete_item(State(e): State<E>, Path(id): Path<String>) -> Response {
    let Some(item) = e.db.get(&id) else { return err(StatusCode::NOT_FOUND, "Introuvable") };
    let st = e.settings();
    notes::remove(&st, &item);
    skills::uninstall(&item);
    remove_files(&st, &item);
    e.db.delete(&id);
    e.refresh_edges();
    Json(json!({"ok": true})).into_response()
}

async fn retry(State(e): State<E>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    if e.db.get(&id).is_none() {
        return err(StatusCode::NOT_FOUND, "Introuvable");
    }
    let mut fields = vec![("status", t("queued")), ("step", NULL), ("error", NULL), ("retry_at", NULL)];
    if q.get("keep_transcript").map(|v| v == "false").unwrap_or(false) {
        fields.push(("transcript", NULL));
        fields.push(("transcript_source", NULL));
    }
    e.db.update(&id, fields);
    e.wake.notify_one();
    Json(e.db.get(&id).unwrap_or(json!({}))).into_response()
}

/// Crée ou recrée le skill d'une vidéo, tout de suite.
async fn make_skill(State(e): State<E>, Path(id): Path<String>) -> Response {
    let Some(item) = e.db.get(&id) else { return err(StatusCode::NOT_FOUND, "Introuvable") };
    if s(&item, "status") != "done" {
        return err(StatusCode::CONFLICT, "La vidéo n'est pas encore analysée");
    }
    if s(&item, "step") == skills::STEP {
        return Json(item).into_response();
    }
    e.db.update(&id, vec![("step", t(skills::STEP)), ("skill_error", NULL)]);
    let e2 = e.clone();
    let id2 = id.clone();
    tokio::spawn(async move { skills::make(&e2, &id2).await });
    Json(e.db.get(&id).unwrap_or(json!({}))).into_response()
}

async fn skill_status(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let Some(item) = e.db.get(&id) else { return err(StatusCode::NOT_FOUND, "Introuvable") };
    let path = skills::claude_dir().map(|d| d.join(s(&item, "skill_name")).to_string_lossy().into_owned()).unwrap_or_default();
    Json(json!({"installed": skills::installed(&item), "local": local(&addr, &headers, e.settings().port), "path": path})).into_response()
}

/// Installe le skill dans Claude Code (~/.claude/skills), depuis le PC seulement.
async fn skill_install(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !local(&addr, &headers, e.settings().port) {
        return forbid();
    }
    let Some(item) = e.db.get(&id) else { return err(StatusCode::NOT_FOUND, "Introuvable") };
    match skills::install(&item) {
        Ok(p) => Json(json!({"installed": true, "path": p.to_string_lossy()})).into_response(),
        Err(x) => err(StatusCode::CONFLICT, x.to_string()),
    }
}

async fn skill_uninstall(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !local(&addr, &headers, e.settings().port) {
        return forbid();
    }
    let Some(item) = e.db.get(&id) else { return err(StatusCode::NOT_FOUND, "Introuvable") };
    skills::uninstall(&item);
    Json(json!({"installed": skills::installed(&item)})).into_response()
}

async fn markdown(State(e): State<E>, Path(id): Path<String>) -> Response {
    let Some(item) = e.db.get(&id) else { return err(StatusCode::NOT_FOUND, "Introuvable") };
    let names = taxonomy::names(&e.db, &item);
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], notes::render(&item, &names)).into_response()
}

async fn sync(State(e): State<E>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    let since: f64 = q.get("since").and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let now = crate::util::now();
    let (mut items, deleted) = e.db.changed_since(since);
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let token = e.token();
    for it in items.iter_mut() {
        let id = s(it, "id").to_string();
        if !s(it, "thumb").is_empty() && !host.is_empty() {
            // Pour l'ancienne app Android, qui affiche directement « thumbnail ».
            it["thumbnail"] = json!(format!("http://{host}/api/thumb/{id}?token={token}"));
        }
        it["has_video"] = json!(!s(it, "media").is_empty());
    }
    // Sujets, idées et liens ne sont renvoyés que s'ils ont changé depuis la dernière synchro (« tv »).
    let tax = taxonomy::json(&e.db);
    let edges = e.edges_json();
    let mut h = Sha256::new();
    h.update(tax.to_string().as_bytes());
    h.update(edges.to_string().as_bytes());
    let tv = hex::encode(&h.finalize()[..8]);
    let same = q.get("tv") == Some(&tv);
    // La boîte à outils aussi, seulement si elle a changé (« xv »).
    let tb = toolbox::json(&e.db);
    let xv = toolbox::version(&tb);
    let same_x = q.get("xv") == Some(&xv);
    Json(json!({"now": now, "items": items, "deleted": deleted, "tv": tv,
        "taxonomy": if same { Value::Null } else { tax }, "edges": if same { Value::Null } else { edges },
        "xv": xv, "toolbox": if same_x { Value::Null } else { tb }})).into_response()
}

async fn file_response(path: PathBuf, req: Request, cache: &'static str) -> Response {
    match ServeFile::new(path).oneshot(req).await {
        Ok(r) if r.status().is_success() || r.status() == StatusCode::PARTIAL_CONTENT || r.status() == StatusCode::NOT_MODIFIED => {
            let mut r = r.map(Body::new);
            r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
            r
        }
        _ => err(StatusCode::NOT_FOUND, "Introuvable"),
    }
}

async fn thumb(State(e): State<E>, Path(id): Path<String>, req: Request) -> Response {
    if !is_hex_id(&id) {
        return err(StatusCode::BAD_REQUEST, "Identifiant invalide");
    }
    let name = e.db.get(&id).map(|i| s(&i, "thumb").to_string()).unwrap_or_default();
    if name.is_empty() || name.contains(['/', '\\']) {
        return err(StatusCode::NOT_FOUND, "Pas de miniature");
    }
    file_response(e.settings().thumbs_dir().join(name), req, "private, max-age=31536000, immutable").await
}

async fn video(State(e): State<E>, Path(id): Path<String>, req: Request) -> Response {
    if !is_hex_id(&id) {
        return err(StatusCode::BAD_REQUEST, "Identifiant invalide");
    }
    let name = e.db.get(&id).map(|i| s(&i, "media").to_string()).unwrap_or_default();
    if name.is_empty() || name.contains(['/', '\\']) {
        return err(StatusCode::NOT_FOUND, "Pas de copie de cette vidéo");
    }
    file_response(e.settings().videos_dir().join(name), req, "private, max-age=86400").await
}

/// Mots qui ne disent rien du sujet d'une question.
const QSTOP: [&str; 64] = [
    "les", "des", "une", "dans", "sur", "pour", "par", "avec", "sans", "cet", "cette", "ces", "son", "ses", "leur", "leurs", "que", "qui", "quoi", "dont", "est",
    "sont", "etre", "plus", "moins", "pas", "elle", "tout", "tous", "toute", "toutes", "comme", "mais", "mes", "mon", "tes", "ton", "nos", "vos", "quel", "quelle",
    "quels", "quelles", "comment", "pourquoi", "faire", "fait", "peux", "veux", "dois", "video", "videos", "avoir", "resume", "dis", "moi", "parle", "parlent", "the",
    "and", "for", "what", "how", "quand",
];

/// Ajoute une vidéo à la liste, sans doublon.
fn add(ids: &mut Vec<String>, id: &str) {
    if !ids.iter().any(|x| x == id) {
        ids.push(id.to_string());
    }
}

/// Les fiches utiles à la question : les vidéos d'un sujet, d'une idée ou d'un outil nommés, puis la recherche plein texte.
/// Question trop vague : les plus récentes et les mieux notées.
fn relevant(e: &Engine, items: &[Value], query: &str) -> Vec<String> {
    let q = crate::util::norm(query);
    let mut ids: Vec<String> = vec![];
    let named = |name: &str| {
        let n = crate::util::norm(name);
        n.chars().count() > 3 && q.contains(&n)
    };
    let tax = taxonomy::json(&e.db);
    for (key, field) in [("topics", "topics"), ("ideas", "ideas")] {
        for t in tax[key].as_array().into_iter().flatten() {
            let aliases = crate::util::strs(t, "aliases");
            if named(s(t, "name")) || aliases.iter().any(|a| named(a)) {
                items.iter().filter(|v| crate::util::strs(v, field).iter().any(|x| x == s(t, "id"))).take(8).for_each(|v| add(&mut ids, s(v, "id")));
            }
        }
    }
    for v in items {
        if crate::util::arr(v, "tools").iter().any(|t| named(s(t, "name"))) {
            add(&mut ids, s(v, "id"));
        }
    }
    let terms: Vec<String> = crate::util::words(query).into_iter().filter(|w| w.len() > 2 && !QSTOP.contains(&w.as_str())).take(12).map(|w| format!("\"{w}\"*")).collect();
    if !terms.is_empty() {
        let found: Vec<String> = e
            .db
            .c()
            .prepare("SELECT items_fts.id FROM items_fts JOIN items ON items.id=items_fts.id WHERE items_fts MATCH ?1 AND items.status='done' ORDER BY bm25(items_fts, 0, 10.0, 5.0, 4.0, 2.0, 1.0) LIMIT 14")
            .and_then(|mut st| st.query_map([terms.join(" OR ")], |r| r.get::<_, String>(0)).map(|x| x.flatten().collect()))
            .unwrap_or_default();
        found.iter().for_each(|id| add(&mut ids, id));
    }
    if ids.len() < 3 {
        items.iter().take(6).for_each(|v| add(&mut ids, s(v, "id"))); // les plus récentes
        let mut best: Vec<&Value> = items.iter().collect();
        best.sort_by_key(|v| -v["relevance"].as_i64().unwrap_or(0));
        best.iter().take(6).for_each(|v| add(&mut ids, s(v, "id")));
    }
    ids.truncate(16);
    ids
}

fn chat_system(e: &Engine, st: &Settings, query: &str) -> String {
    let items: Vec<Value> = e.db.done_items().into_iter().filter(|i| taxonomy::space(i) != taxonomy::EDIT).collect();
    let tax = taxonomy::json(&e.db);
    let topic_name = |id: &str| tax["topics"].as_array().and_then(|ts| ts.iter().find(|x| s(x, "id") == id)).map(|x| s(x, "name").to_string()).unwrap_or_default();
    let topics_of = |v: &Value| crate::util::strs(v, "topics").iter().map(|id| topic_name(id)).collect::<Vec<_>>().join(", ");
    let full = |v: &Value| format!("{}\nSujets : {}\nAuteur : {} ({}), ajoutée le {}", taxonomy::fiche(v), topics_of(v), s(v, "author"), s(v, "platform"), crate::util::local_date(v["created_at"].as_f64().unwrap_or(0.0)));
    // Le chat économe : seulement les fiches utiles à la question, plus la liste de tous les titres.
    // Avec peu de vidéos, tout envoyer reste léger.
    let focus = st.chat_focus && items.len() > 12;
    let (ctx, rest, boite) = if focus {
        let ids = relevant(e, &items, query);
        let picked: Vec<&Value> = ids.iter().filter_map(|id| items.iter().find(|v| s(v, "id") == id)).collect();
        let catalog = items
            .iter()
            .filter(|v| !ids.iter().any(|id| id == s(v, "id")))
            .map(|v| format!("[{}] {} ({})", s(v, "id"), s(&v["analysis"], "titre"), topics_of(v)))
            .collect::<Vec<_>>()
            .join("\n");
        (picked.into_iter().map(|v| full(v)).collect::<Vec<_>>().join("\n\n"), catalog, toolbox::for_chat_query(&e.db, query))
    } else {
        (items.iter().take(150).map(|v| full(v)).collect::<Vec<_>>().join("\n\n"), String::new(), toolbox::for_chat(&e.db))
    };
    let rest = if rest.is_empty() { String::new() } else { format!("\n\nSes autres vidéos, en une ligne chacune (si l'une semble mieux répondre, cite son identifiant : il pourra l'ouvrir) :\n\n{rest}") };
    let boite = if boite.is_empty() { String::new() } else { format!("\n\nSa boîte à outils (les sites et outils qu'il a rangés) :\n\n{boite}") };
    format!(
        "Tu es le « second cerveau » de l'utilisateur ({}).
Tu réponds UNIQUEMENT à partir des fiches de ses vidéos et de sa boîte à outils, ci-dessous.
Cite chaque vidéo utilisée avec son identifiant entre crochets, par exemple [a1b2c3d4e5f6], juste après la phrase concernée.
S'il cherche une vidéo précise, donne la ou les fiches qui correspondent, avec leur identifiant.
S'il cherche un outil, propose d'abord ceux de sa boîte, avec leur nom exact en gras.
Si les fiches ne contiennent pas la réponse, dis-le franchement et propose une piste.
Réponds en français, de façon concrète et courte : paragraphes brefs, listes si utile, gras pour l'essentiel.

Fiches :

{ctx}{rest}{boite}",
        st.profile
    )
}

/// Le chat : la réponse arrive au fil de l'eau (événements serveur).
async fn chat(State(e): State<E>, Json(body): Json<Value>) -> Response {
    let msgs: Vec<Value> = body["messages"].as_array().cloned().unwrap_or_default();
    if !msgs.iter().any(|m| m["role"] == "user" && !s(m, "text").trim().is_empty()) {
        return err(StatusCode::BAD_REQUEST, "Question vide");
    }
    let st = e.settings();
    // La question, et la précédente : une question de suite (« et pour la sécurité ? ») garde son contexte.
    let asked: Vec<&str> = msgs.iter().filter(|m| m["role"] == "user").map(|m| s(m, "text")).collect();
    let query = asked.iter().rev().take(2).copied().collect::<Vec<_>>().join(" ");
    let system = chat_system(&e, &st, &query);
    let contents = json!(msgs
        .iter()
        .filter(|m| !s(m, "text").is_empty())
        .map(|m| json!({"role": if m["role"] == "assistant" { "model" } else { "user" }, "parts": [{"text": s(m, "text")}]}))
        .collect::<Vec<_>>());
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
    let (out_tx, out_rx) = tokio::sync::mpsc::channel::<String>(64);
    let e2 = e.clone();
    tokio::spawn(async move {
        let fwd_tx = out_tx.clone();
        let forward = tokio::spawn(async move {
            while let Some(chunk) = rx.recv().await {
                if fwd_tx.send(json!({"t": chunk}).to_string()).await.is_err() {
                    break;
                }
            }
        });
        let res = e2.ai.stream(&st, &system, &contents, &tx).await;
        drop(tx);
        let _ = forward.await;
        let last = match res {
            Ok(model) => json!({"done": true, "model": model}),
            Err(x) => json!({"error": x.to_string()}),
        };
        let _ = out_tx.send(last.to_string()).await;
    });
    let stream = ReceiverStream::new(out_rx).map(|d| Ok::<Event, Infallible>(Event::default().data(d)));
    Sse::new(stream).keep_alive(KeepAlive::default()).into_response()
}

/// Ancienne façon de poser une question (ancienne app Android) : réponse d'un coup.
async fn ask(State(e): State<E>, Json(body): Json<Value>) -> Response {
    let q = s(&body, "question").trim().to_string();
    if q.is_empty() {
        return err(StatusCode::BAD_REQUEST, "Question vide");
    }
    let st = e.settings();
    let system = chat_system(&e, &st, &q);
    match e.ai.generate(&st, &system, &q, None, None).await {
        Ok((answer, model)) => {
            let sources: Vec<Value> = e
                .db
                .done_items()
                .iter()
                .filter(|i| answer.contains(s(i, "id")))
                .map(|i| json!({"id": s(i, "id"), "title": s(&i["analysis"], "titre"), "platform": s(i, "platform")}))
                .collect();
            Json(json!({"answer": answer, "model": model, "sources": sources})).into_response()
        }
        Err(x) => err(StatusCode::SERVICE_UNAVAILABLE, format!("IA indisponible : {x}")),
    }
}

async fn stats(State(e): State<E>) -> Response {
    Json(e.db.stats()).into_response()
}

async fn public_config(State(e): State<E>) -> Response {
    let tax = taxonomy::json(&e.db);
    let names: Vec<Value> = tax["topics"].as_array().cloned().unwrap_or_default().iter().map(|x| json!(s(x, "name"))).collect();
    Json(json!({"categories": names, "providers": e.settings().providers(), "version": VERSION})).into_response()
}

async fn digest_route(State(e): State<E>) -> Response {
    Json(digest::compute(&e.db)).into_response()
}

fn dir_size(dir: &FsPath) -> (u64, u64) {
    let (mut n, mut total) = (0u64, 0u64);
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            if let Ok(m) = entry.metadata() {
                if m.is_file() {
                    n += 1;
                    total += m.len();
                }
            }
        }
    }
    (n, total)
}

fn storage_json(st: &Settings) -> Value {
    let (videos, videos_bytes) = dir_size(&st.videos_dir());
    let (_, thumbs_bytes) = dir_size(&st.thumbs_dir());
    let db_bytes = std::fs::metadata(st.db_path()).map(|m| m.len()).unwrap_or(0);
    json!({"videos": videos, "videos_bytes": videos_bytes, "thumbs_bytes": thumbs_bytes, "db_bytes": db_bytes})
}

/// Adresses où le téléphone peut joindre le PC : Tailscale d'abord, puis le Wi-Fi de la maison.
fn phone_urls(port: u16) -> (Vec<String>, bool) {
    let mut urls = vec![];
    let mut online = false;
    let exe = ["tailscale", r"C:\Program Files\Tailscale\tailscale.exe"];
    for bin in exe {
        let mut cmd = std::process::Command::new(bin);
        cmd.args(["status", "--json"]);
        quiet_std(&mut cmd);
        let Ok(out) = cmd.output() else { continue };
        if let Ok(v) = serde_json::from_slice::<Value>(&out.stdout) {
            let me = &v["Self"];
            online = me["Online"].as_bool().unwrap_or(false);
            if let Some(dns) = me["DNSName"].as_str().map(|d| d.trim_end_matches('.')).filter(|d| !d.is_empty()) {
                urls.push(format!("http://{}:{port}", dns.split('.').next().unwrap_or(dns)));
            }
            for ip in me["TailscaleIPs"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).filter(|x| x.contains('.')) {
                urls.push(format!("http://{ip}:{port}"));
            }
        }
        break;
    }
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("10.255.255.255:1").is_ok() {
            if let Ok(a) = sock.local_addr() {
                urls.push(format!("http://{}:{port}", a.ip()));
            }
        }
    }
    (urls, online)
}

async fn settings_payload(e: &E, is_local: bool) -> Value {
    let st = e.settings();
    let mut out = json!({
        "version": VERSION, "local": is_local, "providers": st.providers(), "has_gemini": !st.gemini_key.is_empty(), "has_groq": !st.groq_key.is_empty(),
        "profile": st.profile, "keep_media": st.keep_media, "digest": st.digest, "digest_day": st.digest_day, "storage": storage_json(&st),
        "chat_focus": st.chat_focus,
    });
    if is_local {
        out["backup"] = backup::status(e);
        let e2 = e.clone();
        let installed = tokio::task::spawn_blocking(move || skills::installed_count(&e2)).await.unwrap_or(0);
        out["skills_auto"] = json!({"mode": st.skills_auto, "installed": installed});
        let port = st.port;
        let (urls, tailscale) = tokio::task::spawn_blocking(move || phone_urls(port)).await.unwrap_or_default();
        out["autostart"] = json!((e.hooks.autostart)(None));
        out["phone"] = json!({"urls": urls, "token": st.token, "tailscale": tailscale});
        out["notes_dir"] = json!(st.vault_dir.to_string_lossy());
    }
    out
}

async fn get_settings(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    let is_local = local(&addr, &headers, e.settings().port);
    Json(settings_payload(&e, is_local).await).into_response()
}

async fn set_settings(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let st = e.settings();
    let is_local = local(&addr, &headers, st.port);
    // Depuis le téléphone, seuls les réglages sans risque : copie des vidéos et résumé de la semaine.
    const REMOTE_OK: [&str; 3] = ["keep_media", "digest", "digest_day"];
    if !is_local && body.as_object().map(|o| o.keys().any(|k| !REMOTE_OK.contains(&k.as_str()))).unwrap_or(true) {
        return forbid();
    }
    let mut vals: Vec<(&str, String)> = vec![];
    if let Some(k) = body["gemini"].as_str().map(str::trim).filter(|k| !k.is_empty()) {
        vals.push(("GEMINI_API_KEY", k.to_string()));
    }
    if let Some(k) = body["groq"].as_str().map(str::trim).filter(|k| !k.is_empty()) {
        vals.push(("GROQ_API_KEY", k.to_string()));
    }
    if let Some(p) = body["profile"].as_str() {
        vals.push(("BRAIN_PROFILE", p.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    if let Some(b) = body["keep_media"].as_bool() {
        vals.push(("BRAIN_KEEP_MEDIA", b.to_string()));
    }
    if let Some(b) = body["digest"].as_bool() {
        vals.push(("BRAIN_DIGEST", b.to_string()));
    }
    if let Some(d) = body["digest_day"].as_u64().filter(|d| *d < 7) {
        vals.push(("BRAIN_DIGEST_DAY", d.to_string()));
    }
    if let Some(b) = body["backup"].as_bool() {
        vals.push(("BRAIN_BACKUP", b.to_string()));
    }
    if let Some(b) = body["chat_focus"].as_bool() {
        vals.push(("BRAIN_CHAT_FOCUS", b.to_string()));
    }
    let skills_mode = body["skills_auto"].as_str().filter(|m| ["utiles", "toutes", "non"].contains(m));
    if let Some(m) = skills_mode {
        vals.push(("BRAIN_SKILLS_AUTO", m.to_string()));
    }
    let new_key = vals.iter().any(|(k, _)| k.ends_with("_API_KEY"));
    if !vals.is_empty() {
        if let Err(x) = config::set_env(&st.env_file, &vals) {
            return err(StatusCode::INTERNAL_SERVER_ERROR, format!("Réglages non enregistrés : {x}"));
        }
        e.reload();
    }
    if let Some(b) = body["autostart"].as_bool() {
        (e.hooks.autostart)(Some(b));
    }
    if skills_mode.is_some() {
        // Le réglage a changé : Claude Code reçoit (ou rend) les skills concernés tout de suite.
        let e2 = e.clone();
        let _ = tokio::task::spawn_blocking(move || skills::auto_all(&e2)).await;
    }
    if new_key {
        // Les vidéos bloquées faute de clé repartent toutes seules.
        let failed = e.db.items("WHERE status='error' AND error LIKE '%clé%'", vec![]);
        for item in failed {
            e.db.update(s(&item, "id"), vec![("status", t("queued")), ("error", NULL)]);
        }
        e.wake.notify_one();
        skills::retry_failed(&e); // les skills ratés faute de clé seront créés à leur tour
    }
    Json(settings_payload(&e, is_local).await).into_response()
}

async fn clear_videos(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    let st = e.settings();
    if !local(&addr, &headers, st.port) {
        return forbid();
    }
    // Les edits restent : leur copie est leur seule raison d'être.
    let kept: Vec<Value> = e.db.items("WHERE media IS NOT NULL AND media<>''", vec![]).into_iter().filter(|i| taxonomy::space(i) != taxonomy::EDIT).collect();
    for item in &kept {
        let name = s(item, "media");
        if !name.contains(['/', '\\']) && !name.contains("..") {
            let _ = std::fs::remove_file(st.videos_dir().join(name));
        }
        e.db.update(s(item, "id"), vec![("media", t("")), ("media_bytes", NULL)]);
    }
    Json(json!({"removed": kept.len(), "storage": storage_json(&st)})).into_response()
}

async fn open(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let st = e.settings();
    if !local(&addr, &headers, st.port) {
        return forbid();
    }
    let target: Option<String> = if let Some(u) = body["url"].as_str().filter(|u| u.starts_with("http://") || u.starts_with("https://")) {
        Some(u.to_string())
    } else {
        match s(&body, "target") {
            "notes" => Some(st.vault_dir.to_string_lossy().into_owned()),
            "videos" => Some(st.videos_dir().to_string_lossy().into_owned()),
            "backup" => {
                let _ = std::fs::create_dir_all(&st.backup_dir);
                Some(st.backup_dir.to_string_lossy().into_owned())
            }
            "data" => Some(st.data_dir.to_string_lossy().into_owned()),
            _ => None,
        }
    };
    match target {
        Some(t) => {
            let _ = std::process::Command::new("explorer").arg(t).spawn();
            Json(json!({"ok": true})).into_response()
        }
        None => err(StatusCode::BAD_REQUEST, "Rien à ouvrir"),
    }
}

fn claude_cli() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in ["claude.exe", "claude.cmd"] {
                let p = dir.join(name);
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    let p = PathBuf::from(std::env::var("USERPROFILE").ok()?).join(".local").join("bin").join("claude.exe");
    p.exists().then_some(p)
}

fn run_claude(args: &[&str]) -> Option<(bool, String)> {
    let mut c = std::process::Command::new(claude_cli()?);
    c.args(args);
    quiet_std(&mut c);
    let out = c.output().ok()?;
    Some((out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))))
}

fn desktop_config() -> Option<PathBuf> {
    let mut cands = vec![];
    // L'app Claude du Microsoft Store garde parfois sa configuration ici : la plus récente d'abord.
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if let Ok(rd) = std::fs::read_dir(PathBuf::from(&local).join("Claude-Data")) {
            let mut found: Vec<(std::time::SystemTime, PathBuf)> = rd
                .flatten()
                .map(|d| d.path().join("claude_desktop_config.json"))
                .filter(|p| p.exists())
                .map(|p| (p.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
                .collect();
            found.sort();
            cands.extend(found.into_iter().rev().map(|x| x.1));
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        cands.push(PathBuf::from(appdata).join("Claude").join("claude_desktop_config.json"));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if let Ok(rd) = std::fs::read_dir(PathBuf::from(&local).join("Packages")) {
            for d in rd.flatten() {
                let n = d.file_name().to_string_lossy().to_lowercase();
                if n.starts_with("claude") || n.contains("anthropic") {
                    cands.push(d.path().join("LocalCache").join("Roaming").join("Claude").join("claude_desktop_config.json"));
                }
            }
        }
    }
    cands.iter().find(|p| p.exists()).cloned().or_else(|| cands.into_iter().find(|p| p.parent().map(|d| d.exists()).unwrap_or(false)))
}

async fn claude_status(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    let st = e.settings();
    if !local(&addr, &headers, st.port) {
        return forbid();
    }
    let mcp = st.mcp_exe();
    let out = tokio::task::spawn_blocking(move || {
        let cli = claude_cli().is_some();
        let code = cli && run_claude(&["mcp", "get", "cloud-brain"]).map(|r| r.0).unwrap_or(false);
        let desk = desktop_config();
        let desktop = desk.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|x| x.contains("cloud-brain")).unwrap_or(false);
        json!({"cli": cli, "code": code, "desktop": desktop, "desktop_found": desk.is_some(), "mcp": mcp.to_string_lossy(), "mcp_ready": mcp.exists()})
    })
    .await
    .unwrap_or(json!({}));
    Json(out).into_response()
}

async fn claude_connect(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, Path(target): Path<String>) -> Response {
    let st = e.settings();
    if !local(&addr, &headers, st.port) {
        return forbid();
    }
    let mcp = st.mcp_exe();
    if !mcp.exists() {
        return err(StatusCode::NOT_FOUND, "Le serveur pour Claude est introuvable à côté de l'app");
    }
    let mcp_s = mcp.to_string_lossy().into_owned();
    let res = tokio::task::spawn_blocking(move || -> Result<String, String> {
        match target.as_str() {
            "code" => {
                let _ = run_claude(&["mcp", "remove", "cloud-brain", "-s", "user"]);
                match run_claude(&["mcp", "add", "--scope", "user", "cloud-brain", "--", &mcp_s]) {
                    Some((true, _)) => Ok("Branché à Claude Code. Redémarre Claude Code pour qu'il le voie.".into()),
                    Some((false, out)) => Err(format!("Claude Code a refusé : {}", out.trim())),
                    None => Err("Claude Code est introuvable sur ce PC".into()),
                }
            }
            "desktop" => {
                let path = desktop_config().ok_or("L'app Claude est introuvable sur ce PC")?;
                let raw = std::fs::read_to_string(&path).unwrap_or_default();
                // Une configuration illisible n'est jamais écrasée : mieux vaut ne rien brancher.
                let mut cfg: Value = if raw.trim().is_empty() { json!({}) } else { serde_json::from_str(&raw).map_err(|_| "La configuration de l'app Claude est illisible : rien n'a été modifié".to_string())? };
                // Une copie de la configuration d'origine, une fois, avant d'y toucher.
                let keep = path.with_extension("json.avant-cloud-brain");
                if !raw.is_empty() && !keep.exists() {
                    std::fs::write(&keep, &raw).map_err(|x| x.to_string())?;
                }
                if !cfg["mcpServers"].is_object() {
                    cfg["mcpServers"] = json!({});
                }
                cfg["mcpServers"]["cloud-brain"] = json!({"command": mcp_s, "args": []});
                std::fs::write(&path, serde_json::to_string_pretty(&cfg).unwrap_or_default()).map_err(|x| x.to_string())?;
                Ok("Branché à l'app Claude. Quitte et relance l'app Claude pour qu'elle le voie.".into())
            }
            _ => Err("Cible inconnue".into()),
        }
    })
    .await
    .unwrap_or_else(|x| Err(x.to_string()));
    match res {
        Ok(msg) => Json(json!({"ok": true, "message": msg})).into_response(),
        Err(msg) => err(StatusCode::BAD_REQUEST, msg),
    }
}

/* ------------------------------------------------ sauvegarde */

/// « Sauvegarder maintenant », depuis le PC seulement.
async fn backup_now(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    if !local(&addr, &headers, e.settings().port) {
        return forbid();
    }
    match backup::run(&e).await {
        Ok(v) => Json(json!({"done": v, "backup": backup::status(&e)})).into_response(),
        Err(x) => err(StatusCode::INTERNAL_SERVER_ERROR, x.to_string()),
    }
}

/// « Changer » : la fenêtre de Windows pour choisir le dossier des sauvegardes.
async fn backup_folder(State(e): State<E>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    let st = e.settings();
    if !local(&addr, &headers, st.port) {
        return forbid();
    }
    let e2 = e.clone();
    let start = st.backup_dir.clone();
    let picked = tokio::task::spawn_blocking(move || (e2.hooks.pick_folder)(Some(start))).await.ok().flatten();
    let Some(dir) = picked else { return Json(json!({"backup": backup::status(&e), "changed": false})).into_response() };
    // Un dossier choisi pour l'occasion garde son nom ; ailleurs, on range les sauvegardes dans un sous-dossier à part.
    let dir = if dir.file_name().map(|n| n.to_string_lossy().to_lowercase().contains("cloud brain")).unwrap_or(false) { dir } else { dir.join("Cloud Brain - sauvegardes") };
    if let Err(x) = config::set_env(&st.env_file, &[("BRAIN_BACKUP_DIR", dir.to_string_lossy().into_owned())]) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, format!("Dossier non enregistré : {x}"));
    }
    e.reload();
    Json(json!({"backup": backup::status(&e), "changed": true})).into_response()
}

/* ------------------------------------------------ boîte à outils */

/// La boîte à jour, avec ce que la route veut ajouter (l'interface se redessine sans attendre la synchro).
fn toolbox_payload(e: &Engine, extra: Value) -> Response {
    let tb = toolbox::json(&e.db);
    let mut out = json!({"xv": toolbox::version(&tb), "toolbox": tb});
    if let (Some(o), Some(x)) = (out.as_object_mut(), extra.as_object()) {
        for (k, v) in x {
            o.insert(k.clone(), v.clone());
        }
    }
    Json(out).into_response()
}

async fn tools_get(State(e): State<E>) -> Response {
    toolbox_payload(&e, json!({}))
}

async fn tools_add(State(e): State<E>, Json(body): Json<Value>) -> Response {
    let Some(url) = links::extract(s(&body, "url")) else { return err(StatusCode::BAD_REQUEST, "Aucun lien trouvé") };
    if links::is_video(&url) {
        return err(StatusCode::BAD_REQUEST, "C'est une vidéo : ajoute-la depuis la bibliothèque, elle sera analysée");
    }
    let note = body["note"].as_str().map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
    match toolbox::add_link(&e.db, &url, note, true) {
        Ok((id, created)) => {
            if let Some(cat) = body["cat"].as_str().filter(|c| !c.is_empty()) {
                let _ = toolbox::update(&e.db, &json!({"id": id, "cat": cat}));
            }
            if created {
                toolbox::spawn_classify(&e);
            }
            toolbox_payload(&e, json!({"id": id, "created": created}))
        }
        Err(x) => err(StatusCode::INTERNAL_SERVER_ERROR, x.to_string()),
    }
}

async fn tools_update(State(e): State<E>, Json(body): Json<Value>) -> Response {
    match toolbox::update(&e.db, &body) {
        Ok(()) => toolbox_payload(&e, json!({})),
        Err(x) => err(StatusCode::BAD_REQUEST, x.to_string()),
    }
}

async fn tools_delete(State(e): State<E>, Json(body): Json<Value>) -> Response {
    match toolbox::remove(&e.db, s(&body, "id")) {
        Ok(deleted) => toolbox_payload(&e, json!({"deleted": deleted})),
        Err(x) => err(StatusCode::BAD_REQUEST, x.to_string()),
    }
}

async fn tools_recommend(State(e): State<E>, Json(body): Json<Value>) -> Response {
    let need = s(&body, "need").trim().to_string();
    if need.is_empty() {
        return err(StatusCode::BAD_REQUEST, "Décris d'abord ce que tu cherches");
    }
    match toolbox::recommend(&e, &need).await {
        Ok(v) => Json(v).into_response(),
        Err(x) => err(StatusCode::SERVICE_UNAVAILABLE, format!("IA indisponible : {x}")),
    }
}

/// Le type d'une image d'icône, reconnu à son contenu (pas à ce que le site annonce).
fn image_kind(b: &[u8]) -> Option<&'static str> {
    if b.len() < 60 || b.len() > 500_000 {
        return None;
    }
    if b.starts_with(b"\x89PNG") {
        return Some("image/png");
    } else if b.starts_with(b"GIF8") {
        return Some("image/gif");
    } else if b.starts_with(&[0xFF, 0xD8]) {
        return Some("image/jpeg");
    } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        return Some("image/webp");
    } else if b.starts_with(&[0, 0, 1, 0]) {
        return Some("image/x-icon");
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(1024)]).to_lowercase();
    (head.contains("<svg") && !head.contains("<html")).then_some("image/svg+xml")
}

/// (joignable ?, image valide)
async fn get_image(e: &Engine, url: &str) -> (bool, Option<Vec<u8>>) {
    match e.http.get(url).header("User-Agent", toolbox::BROWSER_UA).timeout(Duration::from_secs(8)).send().await {
        Ok(r) => {
            if r.status().is_success() {
                if let Ok(b) = r.bytes().await {
                    if image_kind(&b).is_some() {
                        return (true, Some(b.to_vec()));
                    }
                }
            }
            (true, None)
        }
        Err(_) => (false, None),
    }
}

/// Cherche l'icône d'un site : le service d'icônes de DuckDuckGo, puis celles que déclare sa page d'accueil,
/// puis son icône d'écran d'accueil et son favicon. Ok(None) : aucune icône nulle part ; Err : réseau injoignable, on réessaiera.
async fn fetch_icon(e: &Engine, host: &str) -> Result<Option<Vec<u8>>, ()> {
    let (mut reached, img) = get_image(e, &format!("https://icons.duckduckgo.com/ip3/{host}.ico")).await;
    if img.is_some() {
        return Ok(img);
    }
    let page = e.http.get(format!("https://{host}/")).header("User-Agent", toolbox::BROWSER_UA).header("Accept", "text/html").timeout(Duration::from_secs(8)).send().await;
    if let Ok(mut r) = page {
        reached = true;
        let base = r.url().clone();
        let mut buf: Vec<u8> = vec![];
        while let Ok(Some(c)) = r.chunk().await {
            buf.extend_from_slice(&c);
            if buf.len() > 300_000 {
                break;
            }
        }
        for href in toolbox::icon_links(&String::from_utf8_lossy(&buf)) {
            let Ok(u) = base.join(&href) else { continue };
            if !links::public_url(u.as_str()) {
                continue;
            }
            if let (_, Some(b)) = get_image(e, u.as_str()).await {
                return Ok(Some(b));
            }
        }
    }
    for p in ["/apple-touch-icon.png", "/favicon.ico"] {
        let (ok, img) = get_image(e, &format!("https://{host}{p}")).await;
        reached |= ok;
        if img.is_some() {
            return Ok(img);
        }
    }
    if reached { Ok(None) } else { Err(()) }
}

/// Icône d'un site, gardée sur le PC après le premier affichage.
async fn icon(State(e): State<E>, Path(host): Path<String>) -> Response {
    let host = host.to_lowercase();
    if host.len() > 100 || !host.contains('.') || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') || host.contains("..") || links::private_host(&host) {
        return err(StatusCode::BAD_REQUEST, "Adresse invalide");
    }
    let dir = e.settings().data_dir.join("icons");
    let file = dir.join(format!("{host}.img"));
    let none = dir.join(format!("{host}.none"));
    if none.exists() {
        return err(StatusCode::NOT_FOUND, "Pas d'icône");
    }
    if !file.exists() {
        let _ = std::fs::create_dir_all(&dir);
        match fetch_icon(&e, &host).await {
            Ok(Some(b)) => {
                let _ = std::fs::write(&file, &b);
            }
            Ok(None) => {
                let _ = std::fs::write(&none, b"");
                return err(StatusCode::NOT_FOUND, "Pas d'icône");
            }
            Err(()) => return err(StatusCode::NOT_FOUND, "Icône indisponible pour l'instant"),
        }
    }
    let Ok(bytes) = tokio::fs::read(&file).await else { return err(StatusCode::NOT_FOUND, "Pas d'icône") };
    let Some(ct) = image_kind(&bytes) else { return err(StatusCode::NOT_FOUND, "Pas d'icône") };
    // Bac à sable : même ouverte directement, une icône (un SVG) ne peut rien exécuter ni rien lire de Cloud Brain.
    let csp = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox";
    ([(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "private, max-age=604800"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff"), (header::CONTENT_SECURITY_POLICY, csp)], bytes).into_response()
}
