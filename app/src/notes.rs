//! Notes Markdown compatibles Obsidian, avec de vrais liens entre vidéos, sujets et idées.
use crate::config::Settings;
use crate::db::{t, Db};
use crate::util::{arr, file_slug, local_date, s, strs};
use rusqlite::OptionalExtension;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub struct Names {
    pub topics: Vec<String>,
    pub ideas: Vec<String>,
}

fn yaml(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

fn title_of(item: &Value) -> String {
    let a = &item["analysis"];
    let t = if s(a, "titre").is_empty() { s(item, "title") } else { s(a, "titre") };
    if t.is_empty() { s(item, "url").to_string() } else { t.to_string() }
}

/// Nom du fichier de la note (sans .md) : c'est aussi la cible des liens [[…]].
pub fn note_name(item: &Value) -> String {
    format!("{} {}", local_date(item["created_at"].as_f64().unwrap_or(0.0)), file_slug(&title_of(item), 80))
}

fn link(folder: &str, name: &str) -> String {
    format!("[[{}/{}|{}]]", folder, file_slug(name, 80), name)
}

pub fn render(item: &Value, n: &Names) -> String {
    let a = &item["analysis"];
    let title = title_of(item);
    let tags = arr(item, "tags").iter().filter_map(|x| x.as_str()).map(|x| yaml(&x.replace(' ', "-"))).collect::<Vec<_>>().join(", ");
    let mut md = vec![
        "---".to_string(),
        format!("titre: {}", yaml(&title)),
        format!("source: {}", s(item, "url")),
        format!("plateforme: {}", s(item, "platform")),
        format!("auteur: {}", yaml(s(item, "author"))),
        format!("sujets: [{}]", n.topics.iter().map(|x| yaml(x)).collect::<Vec<_>>().join(", ")),
        format!("idees: [{}]", n.ideas.iter().map(|x| yaml(x)).collect::<Vec<_>>().join(", ")),
        format!("pertinence: {}", a["pertinence"].as_i64().map(|x| x.to_string()).unwrap_or_default()),
        format!("niveau: {}", s(a, "niveau")),
        format!("date: {}", local_date(item["created_at"].as_f64().unwrap_or(0.0))),
        format!("tags: [{tags}]"),
        format!("brain_id: {}", s(item, "id")),
        "---".to_string(),
        String::new(),
        format!("# {title}"),
        String::new(),
        format!("> {}", s(a, "resume")),
        String::new(),
        format!("[Voir la vidéo]({}) · {} ({})", s(item, "url"), s(item, "author"), s(item, "platform")),
        String::new(),
    ];
    let mut rel = vec![];
    if !n.topics.is_empty() {
        rel.push(format!("Sujets : {}", n.topics.iter().map(|x| link("Sujets", x)).collect::<Vec<_>>().join(", ")));
    }
    if !n.ideas.is_empty() {
        rel.push(format!("Idées : {}", n.ideas.iter().map(|x| link("Idées", x)).collect::<Vec<_>>().join(", ")));
    }
    if !rel.is_empty() {
        md.push(rel.join("  \n"));
        md.push(String::new());
    }
    if !s(item, "user_note").is_empty() {
        md.push(format!("**Ma note :** {}", s(item, "user_note")));
        md.push(String::new());
    }
    if !arr(a, "points_cles").is_empty() {
        md.push("## Points clés".into());
        md.extend(arr(a, "points_cles").iter().map(|p| format!("- {}", p.as_str().unwrap_or(""))));
        md.push(String::new());
    }
    if !arr(a, "astuces").is_empty() {
        md.push("## Astuces".into());
        for x in arr(a, "astuces") {
            md.push(format!("### {}", s(x, "titre")));
            md.push(s(x, "detail").to_string());
            md.push(String::new());
        }
    }
    if !arr(a, "commandes").is_empty() {
        md.push("## Commandes et code".into());
        for x in arr(a, "commandes") {
            md.push(s(x, "explication").to_string());
            md.push(format!("```{}", s(x, "langage").split_whitespace().next().unwrap_or("")));
            md.push(s(x, "code").to_string());
            md.push("```".into());
            md.push(String::new());
        }
    }
    let tools = arr(item, "tools");
    if !arr(a, "outils").is_empty() {
        md.push("## Outils".into());
        md.push("| Outil | Type | À quoi ça sert | Vérifié |".into());
        md.push("|---|---|---|---|".into());
        for o in arr(a, "outils") {
            let name = if s(o, "url").is_empty() { s(o, "nom").to_string() } else { format!("[{}]({})", s(o, "nom"), s(o, "url")) };
            let checked = tools
                .iter()
                .find(|x| s(x, "name") == s(o, "nom"))
                .map(|x| match (s(x, "status"), x["stars"].as_i64()) {
                    ("ok", Some(st)) => format!("{st} étoiles sur GitHub"),
                    ("ok", None) => "existe".into(),
                    ("introuvable", _) => "introuvable".into(),
                    _ => String::new(),
                })
                .unwrap_or_default();
            md.push(format!("| {} | {} | {} | {} |", name, s(o, "type"), s(o, "description").replace('|', "/"), checked));
        }
        md.push(String::new());
    }
    if !s(a, "visuel").is_empty() {
        md.push("## À l'écran".into());
        md.push(s(a, "visuel").into());
        md.push(String::new());
    }
    if !s(a, "application").is_empty() {
        md.push(if crate::taxonomy::space(item) == crate::taxonomy::PERSO { "## Pour moi" } else { "## Pour mon travail" }.into());
        md.push(s(a, "application").into());
        md.push(String::new());
    }
    if !arr(a, "a_verifier").is_empty() {
        md.push("## À vérifier".into());
        md.extend(arr(a, "a_verifier").iter().map(|p| format!("- {}", p.as_str().unwrap_or(""))));
        md.push(String::new());
    }
    if !s(item, "transcript").is_empty() {
        md.push("## Transcription".into());
        md.push(format!("*Source : {}*", s(item, "transcript_source")));
        md.push(String::new());
        md.push(s(item, "transcript").into());
        md.push(String::new());
    }
    md.push(format!("*Analysé par {}*", if s(item, "analysis_model").is_empty() { "l'IA" } else { s(item, "analysis_model") }));
    md.join("\n")
}

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Garde-fou : le moteur ne supprime qu'une note .md rangée dans son propre dossier de notes, jamais ailleurs.
fn own_note(st: &Settings, p: &Path) -> bool {
    p.extension().map(|e| e == "md").unwrap_or(false)
        && !p.components().any(|c| c == Component::ParentDir)
        && key(p).starts_with(&format!("{}\\", key(&st.vault_dir)))
}

pub fn write(st: &Settings, item: &Value, n: &Names) -> Option<PathBuf> {
    if crate::taxonomy::space(item) == crate::taxonomy::EDIT {
        return None; // un edit se regarde, il n'a pas de note
    }
    let folder = st.vault_dir.join(file_slug(n.topics.first().map(|x| x.as_str()).unwrap_or("Autres"), 40));
    fs::create_dir_all(&folder).ok()?;
    let path = folder.join(format!("{}.md", note_name(item)));
    if let Some(old) = item["note_path"].as_str().map(PathBuf::from) {
        if key(&old) != key(&path) && own_note(st, &old) && old.exists() {
            let _ = fs::remove_file(old);
        }
    }
    fs::write(&path, render(item, n)).ok()?;
    Some(path)
}

pub fn remove(st: &Settings, item: &Value) {
    if let Some(p) = item["note_path"].as_str().map(PathBuf::from) {
        if own_note(st, &p) {
            let _ = fs::remove_file(p);
        }
    }
}

/// Après la réécriture : retire les anciennes notes de vidéos fusionnées ou supprimées (reconnues à « brain_id »),
/// puis les dossiers de l'ancienne version restés vides. Les notes écrites à la main ne sont jamais touchées.
fn cleanup(st: &Settings, keep: &HashSet<String>) {
    let Ok(rd) = fs::read_dir(&st.vault_dir) else { return };
    for dir in rd.flatten() {
        let p = dir.path();
        let name = dir.file_name().to_string_lossy().to_string();
        if !p.is_dir() || name.starts_with('.') || name == "Sujets" || name == "Idées" {
            continue;
        }
        let mut removed = false;
        for f in fs::read_dir(&p).into_iter().flatten().flatten() {
            let fp = f.path();
            if keep.contains(&key(&fp)) || !own_note(st, &fp) {
                continue;
            }
            let text = fs::read_to_string(&fp).unwrap_or_default();
            let head: Vec<&str> = text.lines().take(40).collect();
            if head.first() == Some(&"---") && head.iter().any(|l| l.starts_with("brain_id: ")) && fs::remove_file(&fp).is_ok() {
                removed = true;
            }
        }
        if removed {
            let _ = fs::remove_dir(&p);
        }
    }
}

fn videos_in(db: &Db, table: &str, col: &str, id: &str) -> Vec<Value> {
    db.items(&format!("WHERE status='done' AND id IN (SELECT item_id FROM {table} WHERE {col}=?1) ORDER BY created_at DESC"), vec![t(id)])
}

pub fn write_topic(st: &Settings, db: &Db, topic_id: &str) {
    let row: Option<(String, Option<String>, Option<String>)> =
        db.c().query_row("SELECT name, lead, synthesis FROM topics WHERE id=?1", [topic_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().ok().flatten();
    let Some((name, lead, syn)) = row else { return };
    let vids = videos_in(db, "item_topics", "topic_id", topic_id);
    let perso = vids.first().map(|v| crate::taxonomy::space(v) == crate::taxonomy::PERSO).unwrap_or(false);
    let by_id: HashMap<String, String> = vids.iter().map(|v| (s(v, "id").to_string(), note_name(v))).collect();
    let syn: Value = syn.and_then(|x| serde_json::from_str(&x).ok()).unwrap_or(Value::Null);
    let block = |title: &str, key: &str, check: bool| -> Vec<String> {
        let rows = arr(&syn, key);
        if rows.is_empty() {
            return vec![];
        }
        let mut out = vec![format!("## {title}")];
        for r in rows {
            let text = r[0].as_str().unwrap_or("");
            let refs = r[1].as_array().map(|ids| ids.iter().filter_map(|i| i.as_str()).filter_map(|i| by_id.get(i)).map(|n| format!("[[{n}]]")).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            out.push(format!("- {}{}{}", if check { "[ ] " } else { "" }, text, if refs.is_empty() { String::new() } else { format!(" ({refs})") }));
        }
        out.push(String::new());
        out
    };
    let mut md = vec!["---".to_string(), "type: sujet".into(), "---".into(), String::new(), format!("# {name}"), String::new()];
    if let Some(l) = lead.filter(|l| !l.is_empty()) {
        md.push(format!("> {l}"));
        md.push(String::new());
    }
    md.extend(block("À retenir", "keep", false));
    md.extend(block(if perso { "À faire" } else { "À faire sur mes projets" }, "todo", true));
    md.extend(block("À vérifier", "doubt", false));
    md.push("## Vidéos".into());
    md.extend(vids.iter().map(|v| format!("- [[{}]]", note_name(v))));
    let dir = st.vault_dir.join("Sujets");
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(dir.join(format!("{}.md", file_slug(&name, 80))), md.join("\n"));
}

pub fn write_idea(st: &Settings, db: &Db, idea_id: &str) {
    let row: Option<(String, Option<String>, Option<String>)> =
        db.c().query_row("SELECT name, def, says FROM ideas WHERE id=?1", [idea_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().ok().flatten();
    let Some((name, def, says)) = row else { return };
    let vids = videos_in(db, "item_ideas", "idea_id", idea_id);
    let by_id: HashMap<String, String> = vids.iter().map(|v| (s(v, "id").to_string(), note_name(v))).collect();
    let says: Value = says.and_then(|x| serde_json::from_str(&x).ok()).unwrap_or(Value::Null);
    let mut md = vec!["---".to_string(), "type: idee".into(), "---".into(), String::new(), format!("# {name}"), String::new()];
    if let Some(d) = def.filter(|d| !d.is_empty()) {
        md.push(d);
        md.push(String::new());
    }
    if !arr(&says, "").is_empty() || says.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
        md.push("## Ce que mes vidéos en disent".into());
        for r in says.as_array().cloned().unwrap_or_default() {
            let refs = r[1].as_array().map(|ids| ids.iter().filter_map(|i| i.as_str()).filter_map(|i| by_id.get(i)).map(|n| format!("[[{n}]]")).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            md.push(format!("- {}{}", r[0].as_str().unwrap_or(""), if refs.is_empty() { String::new() } else { format!(" ({refs})") }));
        }
        md.push(String::new());
    }
    md.push("## Vidéos".into());
    md.extend(vids.iter().map(|v| format!("- [[{}]]", note_name(v))));
    let dir = st.vault_dir.join("Idées");
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(dir.join(format!("{}.md", file_slug(&name, 80))), md.join("\n"));
}

/// Réécrit toutes les notes (au premier lancement de la nouvelle version) : les liens apparaissent dans Obsidian.
pub fn write_all(st: &Settings, db: &Db) {
    let mut keep = HashSet::new();
    for item in db.done_items() {
        let names = crate::taxonomy::names(db, &item);
        if let Some(p) = write(st, &item, &names) {
            keep.insert(key(&p));
            db.update(s(&item, "id"), vec![("note_path", t(p.to_string_lossy()))]);
        }
    }
    cleanup(st, &keep);
    let topic_ids: Vec<String> = db.c().prepare("SELECT id FROM topics").and_then(|mut q| q.query_map([], |r| r.get(0)).map(|rows| rows.flatten().collect())).unwrap_or_default();
    for id in topic_ids {
        write_topic(st, db, &id);
    }
    let idea_ids: Vec<String> = db.c().prepare("SELECT id FROM ideas").and_then(|mut q| q.query_map([], |r| r.get(0)).map(|rows| rows.flatten().collect())).unwrap_or_default();
    for id in idea_ids {
        write_idea(st, db, &id);
    }
    let _ = strs;
}
