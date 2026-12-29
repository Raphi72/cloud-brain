//! Outils cités dans les vidéos : on retrouve le vrai projet et on vérifie ce que la vidéo annonce.
use crate::analysis::parse_json;
use crate::db::Db;
use crate::engine::Engine;
use crate::util::{arr, now, s, short, slug};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::time::Duration;

fn clean_repo(r: &str) -> String {
    let r = r.trim().trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").trim_start_matches("github.com/");
    let r = r.trim_end_matches(".git").trim_matches('/');
    let parts: Vec<&str> = r.split('/').collect();
    if parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))) {
        r.to_string()
    } else {
        String::new()
    }
}

fn clean_npm(n: &str) -> String {
    let n = n.trim().to_lowercase();
    if n.is_empty() || n.contains(' ') || n.len() > 214 { String::new() } else { n }
}

/// Enregistre les outils d'une vidéo analysée.
pub fn upsert(db: &Db, item_id: &str, a: &Value) {
    let c = db.c();
    let _ = c.execute("DELETE FROM item_tools WHERE item_id=?1", [item_id]);
    for o in arr(a, "outils") {
        let name = s(o, "nom").trim();
        if name.is_empty() {
            continue;
        }
        let repo = clean_repo(s(o, "depot"));
        // Pas de dépôt donné, mais un lien GitHub : c'est le dépôt.
        let repo = if repo.is_empty() && s(o, "url").contains("github.com/") { clean_repo(s(o, "url")) } else { repo };
        let npm = clean_npm(s(o, "paquet"));
        let id = if !repo.is_empty() {
            format!("gh:{}", repo.to_lowercase())
        } else if !npm.is_empty() {
            format!("npm:{npm}")
        } else {
            format!("n:{}", slug(name))
        };
        let status = if repo.is_empty() && npm.is_empty() { "none" } else { "pending" };
        let _ = c.execute(
            "INSERT OR IGNORE INTO tools (id, name, kind, repo, npm, url, description, install, status, added_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![id, name, s(o, "type"), repo, npm, s(o, "url"), s(o, "description"), s(o, "installation"), status, now()],
        );
        let _ = c.execute(
            "UPDATE tools SET url=CASE WHEN COALESCE(url,'')='' THEN ?2 ELSE url END, install=CASE WHEN COALESCE(install,'')='' THEN ?3 ELSE install END,
             description=CASE WHEN COALESCE(description,'')='' THEN ?4 ELSE description END WHERE id=?1",
            params![id, s(o, "url"), s(o, "installation"), s(o, "description")],
        );
        let claimed = o["etoiles_annoncees"].as_i64().filter(|n| *n > 0);
        let _ = c.execute("INSERT OR REPLACE INTO item_tools (item_id, tool_id, claimed) VALUES (?1,?2,?3)", params![item_id, id, claimed]);
    }
}

/// Les outils déjà connus dont le lien pointe vers un dépôt GitHub passent eux aussi à la vérification.
pub fn repos_from_urls(db: &Db) {
    let c = db.c();
    let rows: Vec<(String, String)> = c
        .prepare("SELECT id, url FROM tools WHERE status='none' AND COALESCE(repo,'')='' AND url LIKE '%github.com/%'")
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|x| x.flatten().collect()))
        .unwrap_or_default();
    for (id, url) in rows {
        let repo = clean_repo(&url);
        if !repo.is_empty() {
            let _ = c.execute("UPDATE tools SET repo=?1, status='pending' WHERE id=?2", params![repo, id]);
        }
    }
}

/// Une seule fois : pour les vidéos analysées avant cette version, l'IA retrouve les dépôts et les étoiles annoncées.
pub async fn backfill_repos(e: &Engine) {
    if e.db.meta_get("tools_backfill").is_some() {
        return;
    }
    let st = e.settings();
    if st.gemini_key.is_empty() && st.groq_key.is_empty() {
        return;
    }
    let tools: Vec<(String, String, String, String)> = {
        let c = e.db.c();
        c.prepare("SELECT id, name, COALESCE(kind,''), COALESCE(description,'') FROM tools WHERE status='none'")
            .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|rows| rows.flatten().collect()))
            .unwrap_or_default()
    };
    if tools.is_empty() {
        e.db.meta_set("tools_backfill", "1");
        return;
    }
    let mut claims = vec![];
    for item in e.db.done_items() {
        let lines: Vec<String> = arr(&item["analysis"], "a_verifier")
            .iter()
            .filter_map(|x| x.as_str())
            .filter(|x| {
                let l = x.to_lowercase();
                l.contains("étoile") || l.contains("star")
            })
            .map(String::from)
            .collect();
        if lines.is_empty() {
            continue;
        }
        let names = arr(&item, "tools").iter().map(|x| format!("{} ({})", s(x, "name"), s(x, "id"))).collect::<Vec<_>>().join(", ");
        claims.push(format!("Vidéo {} : outils {} ; affirmations : {}", s(&item, "id"), names, lines.join(" / ")));
    }
    let list = tools.iter().map(|(id, n, k, d)| format!("- {id} : {n} ({k}) : {}", short(d, 140))).collect::<Vec<_>>().join("\n");
    let prompt = format!(
        "Voici des outils cités dans des vidéos.\n{list}\n\nAffirmations relevées sur des étoiles GitHub :\n{}\n\nPour chaque outil, donne son dépôt GitHub (proprietaire/nom) ou son paquet npm, SEULEMENT si tu en es certain ; sinon des chaînes vides. Pour chaque affirmation, indique l'outil concerné et le nombre d'étoiles annoncé.",
        if claims.is_empty() { "(aucune)".to_string() } else { claims.join("\n") }
    );
    let item = json!({"type": "OBJECT", "properties": {"id": {"type": "STRING"}, "depot": {"type": "STRING"}, "paquet": {"type": "STRING"}}, "required": ["id", "depot", "paquet"]});
    let claim = json!({"type": "OBJECT", "properties": {"video": {"type": "STRING"}, "outil": {"type": "STRING"}, "etoiles": {"type": "INTEGER"}}, "required": ["video", "outil", "etoiles"]});
    let schema = json!({"type": "OBJECT", "properties": {"outils": {"type": "ARRAY", "items": item}, "annonces": {"type": "ARRAY", "items": claim}}, "required": ["outils", "annonces"]});
    match e.ai.generate(&st, "Tu identifies des projets logiciels avec rigueur. Tu ne devines jamais.", &prompt, Some(&schema), None).await {
        Ok((text, _)) => {
            if let Ok(v) = parse_json(&text) {
                let c = e.db.c();
                for o in arr(&v, "outils") {
                    let repo = clean_repo(s(o, "depot"));
                    let npm = clean_npm(s(o, "paquet"));
                    if repo.is_empty() && npm.is_empty() {
                        continue;
                    }
                    let _ = c.execute("UPDATE tools SET repo=?1, npm=?2, status='pending' WHERE id=?3 AND status='none'", params![repo, npm, s(o, "id")]);
                }
                for a in arr(&v, "annonces") {
                    if let Some(n) = a["etoiles"].as_i64().filter(|n| *n > 0) {
                        let _ = c.execute("UPDATE item_tools SET claimed=?1 WHERE item_id=?2 AND tool_id=?3", params![n, s(a, "video"), s(a, "outil")]);
                    }
                }
                let _ = c.execute("UPDATE items SET updated_at=?1 WHERE id IN (SELECT item_id FROM item_tools)", params![now()]);
            }
            e.db.meta_set("tools_backfill", "1");
        }
        Err(err) => eprintln!("outils : {err}"),
    }
}

/// Vérifie un outil sur GitHub ou npm (un par appel, pour rester sous les limites gratuites).
pub async fn verify_next(e: &Engine) {
    if let Some(until) = e.db.meta_get("gh_wait").and_then(|v| v.parse::<f64>().ok()) {
        if until > now() {
            return;
        }
    }
    let row: Option<(String, String, String)> = e
        .db
        .c()
        .query_row(
            "SELECT id, COALESCE(repo,''), COALESCE(npm,'') FROM tools WHERE status='pending' OR (status IN ('ok','introuvable') AND COALESCE(checked_at,0) < ?1) ORDER BY COALESCE(checked_at,0) LIMIT 1",
            [now() - 7.0 * 86400.0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .ok()
        .flatten();
    let Some((id, repo, npm)) = row else { return };
    // (étoiles, mise à jour, archivé, description, adresse, statut)
    let mut found: Option<(Option<i64>, Option<String>, i64, Option<String>, Option<String>, &str)> = None;
    if !repo.is_empty() {
        let resp = e
            .http
            .get(format!("https://api.github.com/repos/{repo}"))
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "cloud-brain")
            .timeout(Duration::from_secs(20))
            .send()
            .await;
        if let Ok(r) = resp {
            match r.status().as_u16() {
                200 => {
                    let v: Value = r.json().await.unwrap_or(Value::Null);
                    found = Some((
                        v["stargazers_count"].as_i64(),
                        v["pushed_at"].as_str().map(String::from),
                        v["archived"].as_bool().unwrap_or(false) as i64,
                        v["description"].as_str().map(String::from),
                        v["html_url"].as_str().map(String::from),
                        "ok",
                    ));
                }
                404 => found = Some((None, None, 0, None, None, "introuvable")),
                403 | 429 => {
                    let reset = r.headers().get("x-ratelimit-reset").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<f64>().ok()).unwrap_or(now() + 3600.0);
                    e.db.meta_set("gh_wait", &reset.to_string());
                    return;
                }
                _ => {}
            }
        }
    } else if !npm.is_empty() {
        if let Ok(r) = e.http.get(format!("https://registry.npmjs.org/{npm}")).timeout(Duration::from_secs(20)).send().await {
            match r.status().as_u16() {
                200 => {
                    let v: Value = r.json().await.unwrap_or(Value::Null);
                    let url = v["homepage"].as_str().map(String::from).or_else(|| Some(format!("https://www.npmjs.com/package/{npm}")));
                    found = Some((None, v["time"]["modified"].as_str().map(String::from), 0, v["description"].as_str().map(String::from), url, "ok"));
                }
                404 => found = Some((None, None, 0, None, None, "introuvable")),
                _ => {}
            }
        }
    }
    let c = e.db.c();
    match found {
        Some((stars, pushed, archived, desc, url, status)) => {
            let _ = c.execute(
                "UPDATE tools SET stars=?1, pushed_at=?2, archived=?3, description=CASE WHEN COALESCE(description,'')='' THEN ?4 ELSE description END,
                 url=CASE WHEN COALESCE(url,'')='' THEN ?5 ELSE url END, status=?6, checked_at=?7 WHERE id=?8",
                params![stars, pushed, archived, desc, url, status, now(), id],
            );
            let _ = c.execute("UPDATE items SET updated_at=?1 WHERE id IN (SELECT item_id FROM item_tools WHERE tool_id=?2)", params![now(), id]);
        }
        None => {
            let _ = c.execute("UPDATE tools SET checked_at=?1 WHERE id=?2", params![now(), id]);
        }
    }
}
