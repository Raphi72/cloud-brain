//! Serveur MCP : donne à Claude (Claude Code, app Claude) un accès en lecture à ton cerveau.
//! Il lit directement la base : il marche même quand l'app Cloud Brain est fermée.
use cloudbrain::config::{env_file_path, find_root, read_env_file, VERSION};
use cloudbrain::toolbox::{cat_name, CATS, IN_BOX};
use cloudbrain::util::{local_date, norm, short, words};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;

const INSTRUCTIONS: &str = "Cloud Brain est la base de connaissances personnelle de l'utilisateur : les vidéos qu'il a sauvegardées (développement web, design d'interface, IA et Claude Code, sécurité, SEO, vente…) et sa boîte à outils dev & design (sites d'inspiration, composants UI, animation, 3D, couleurs, IA, MCP…). Consulte-la quand il travaille sur un de ces sujets, avant de proposer une approche : elle contient ses règles, ses listes de vérification et ses outils. Quand il lui faut un outil, regarde d'abord sa boîte (« outils ») et recommande les siens. Commence par « sujets », « chercher » ou « outils », puis lis le sujet ou la fiche utile. Cite la vidéo d'où vient un conseil. Tu peux aussi enregistrer pour lui, seulement quand il te le demande : ajouter un lien (« ajouter »), changer le statut d'une vidéo (« marquer »), ajouter une note à une vidéo ou à un outil (« noter »). Pour écrire, l'app Cloud Brain doit être ouverte sur son PC.";

fn open_db() -> Result<Connection, String> {
    let root = find_root();
    let env = read_env_file(&env_file_path(&root));
    let data = std::env::var("BRAIN_DATA_DIR").ok().or_else(|| env.get("BRAIN_DATA_DIR").cloned()).filter(|x| !x.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| root.join("data"));
    let data = if data.is_absolute() { data } else { root.join(data) };
    let path = data.join("brain.db");
    if !path.exists() {
        return Err(format!("base introuvable ({})", path.display()));
    }
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())
}

fn st<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

fn topics_of(c: &Connection, id: &str) -> String {
    c.prepare("SELECT t.name FROM item_topics it JOIN topics t ON t.id = it.topic_id WHERE it.item_id=?1 ORDER BY it.pos")
        .and_then(|mut q| q.query_map([id], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect::<Vec<_>>().join(", ")))
        .unwrap_or_default()
}

fn line(c: &Connection, id: &str, analysis: &str, url: &str, created: f64) -> String {
    let a: Value = serde_json::from_str(analysis).unwrap_or(Value::Null);
    format!("[{id}] {} ({}, {})\n    {}\n    {url}", st(&a, "titre"), topics_of(c, id), local_date(created), short(st(&a, "resume"), 320))
}

fn chercher(c: &Connection, q: &str) -> Result<String, String> {
    let terms: Vec<String> = words(q).into_iter().filter(|w| w.len() > 2).take(12).map(|w| format!("\"{w}\"*")).collect();
    let rows: Vec<(String, String, String, f64)> = if terms.is_empty() {
        c.prepare("SELECT id, analysis, url, created_at FROM items WHERE status='done' ORDER BY created_at DESC LIMIT 8")
            .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|x| x.flatten().collect()))
            .map_err(|e| e.to_string())?
    } else {
        c.prepare(
            "SELECT items.id, items.analysis, items.url, items.created_at FROM items_fts JOIN items ON items.id = items_fts.id
             WHERE items_fts MATCH ?1 AND items.status='done' ORDER BY bm25(items_fts, 0, 10.0, 5.0, 4.0, 2.0, 1.0) LIMIT 8",
        )
        .and_then(|mut s| s.query_map([terms.join(" OR ")], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|x| x.flatten().collect()))
        .map_err(|e| e.to_string())?
    };
    if rows.is_empty() {
        return Ok(format!("Aucune vidéo ne parle de « {q} » dans Cloud Brain."));
    }
    Ok(format!("Vidéos trouvées pour « {q} » (lis le détail avec l'outil fiche) :\n\n{}", rows.iter().map(|(id, a, u, cr)| line(c, id, a, u, *cr)).collect::<Vec<_>>().join("\n\n")))
}

fn fiche(c: &Connection, id: &str) -> Result<String, String> {
    let row: Option<(String, String, String, String, f64, Option<String>, String, String)> = c
        .query_row(
            "SELECT analysis, url, COALESCE(author,''), COALESCE(platform,''), created_at, transcript, COALESCE(mark,''), COALESCE(user_note,'') FROM items WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((analysis, url, author, platform, created, transcript, mark, note)) = row else { return Err(format!("Aucune vidéo avec l'identifiant {id}")) };
    let a: Value = serde_json::from_str(&analysis).unwrap_or(Value::Null);
    let list = |k: &str| a[k].as_array().cloned().unwrap_or_default();
    let mut out = vec![
        format!("# {}", st(&a, "titre")),
        format!("{author} sur {platform}, ajoutée le {} · sujets : {}", local_date(created), topics_of(c, id)),
        url,
    ];
    let status = match mark.as_str() { "a_tester" => "à tester", "teste" => "testée", "pas_pour_moi" => "pas pour lui", _ => "" };
    if !status.is_empty() {
        out.push(format!("Son statut : {status}"));
    }
    if !note.trim().is_empty() {
        out.push(format!("Sa note : {}", note.trim()));
    }
    out.push(String::new());
    out.push(st(&a, "resume").to_string());
    let pts = list("points_cles");
    if !pts.is_empty() {
        out.push("\n## Points clés".into());
        out.extend(pts.iter().map(|p| format!("- {}", p.as_str().unwrap_or(""))));
    }
    let tips = list("astuces");
    if !tips.is_empty() {
        out.push("\n## Astuces".into());
        out.extend(tips.iter().map(|x| format!("- {} : {}", st(x, "titre"), st(x, "detail"))));
    }
    let cmds = list("commandes");
    if !cmds.is_empty() {
        out.push("\n## Commandes et code".into());
        for x in cmds {
            out.push(format!("{}\n```{}\n{}\n```", st(&x, "explication"), st(&x, "langage"), st(&x, "code")));
        }
    }
    let tools: Vec<String> = c
        .prepare("SELECT t.name, COALESCE(t.repo,''), t.stars, COALESCE(t.status,''), it.claimed, COALESCE(t.install,''), COALESCE(t.description,'') FROM item_tools it JOIN tools t ON t.id=it.tool_id WHERE it.item_id=?1")
        .and_then(|mut q| {
            q.query_map([id], |r| {
                let (name, repo, stars, status, claimed, install, desc): (String, String, Option<i64>, String, Option<i64>, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?);
                let mut l = format!("- {name} : {desc}");
                if !repo.is_empty() {
                    l.push_str(&format!(" (github.com/{repo}"));
                    if let Some(s) = stars {
                        l.push_str(&format!(", {s} étoiles réelles"));
                    }
                    if let Some(cl) = claimed {
                        l.push_str(&format!(", {cl} annoncées"));
                    }
                    l.push(')');
                }
                if status == "introuvable" {
                    l.push_str(" [dépôt introuvable]");
                }
                if !install.is_empty() {
                    l.push_str(&format!(" · installation : {install}"));
                }
                Ok(l)
            })
            .map(|x| x.flatten().collect())
        })
        .unwrap_or_default();
    if !tools.is_empty() {
        out.push("\n## Outils".into());
        out.extend(tools);
    }
    if !st(&a, "application").is_empty() {
        out.push(format!("\n## Pour son travail\n{}", st(&a, "application")));
    }
    let doubts = list("a_verifier");
    if !doubts.is_empty() {
        out.push("\n## À vérifier".into());
        out.extend(doubts.iter().map(|p| format!("- {}", p.as_str().unwrap_or(""))));
    }
    if let Some(t) = transcript.filter(|t| !t.trim().is_empty()) {
        out.push(format!("\n## Transcription (début)\n{}", short(&t, 2500)));
    }
    Ok(out.join("\n"))
}

fn sujets(c: &Connection) -> Result<String, String> {
    let rows: Vec<(String, String, String, i64)> = c
        .prepare(
            "SELECT COALESCE(f.name,'Autres'), t.name, COALESCE(t.lead,''), (SELECT COUNT(*) FROM item_topics it JOIN items i ON i.id=it.item_id WHERE it.topic_id=t.id AND i.status='done')
             FROM topics t LEFT JOIN families f ON f.id=t.family_id ORDER BY f.pos, 4 DESC",
        )
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|x| x.flatten().collect()))
        .map_err(|e| e.to_string())?;
    let mut out = vec!["Sujets de Cloud Brain (lis-en un avec l'outil sujet) :".to_string()];
    let mut fam = String::new();
    for (f, name, lead, n) in rows {
        if f != fam {
            out.push(format!("\n{f}"));
            fam = f;
        }
        out.push(format!("- {name} ({n} vidéos) : {}", short(&lead, 200)));
    }
    Ok(out.join("\n"))
}

fn find_topic(c: &Connection, name: &str) -> Option<(String, String)> {
    let key = norm(name.trim());
    let all: Vec<(String, String)> = c.prepare("SELECT id, name FROM topics").ok()?.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).ok()?.flatten().collect();
    all.iter().find(|(id, n)| norm(n) == key || *id == key).or_else(|| all.iter().find(|(_, n)| norm(n).contains(&key) || key.contains(&norm(n)))).cloned()
}

fn sujet(c: &Connection, name: &str) -> Result<String, String> {
    let (id, tname) = find_topic(c, name).ok_or_else(|| format!("Aucun sujet « {name} ». Utilise l'outil sujets pour voir la liste."))?;
    let (lead, syn): (Option<String>, Option<String>) = c.query_row("SELECT lead, synthesis FROM topics WHERE id=?1", [&id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
    let syn: Value = syn.and_then(|x| serde_json::from_str(&x).ok()).unwrap_or(Value::Null);
    let mut out = vec![format!("# {tname}"), lead.unwrap_or_default()];
    for (title, key) in [("À retenir", "keep"), ("À faire sur ses projets", "todo"), ("À vérifier", "doubt")] {
        let rows = syn[key].as_array().cloned().unwrap_or_default();
        if rows.is_empty() {
            continue;
        }
        out.push(format!("\n## {title}"));
        for r in rows {
            let ids = r[1].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| format!("[{x}]")).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            out.push(format!("- {} {ids}", r[0].as_str().unwrap_or("")));
        }
    }
    let vids: Vec<(String, String, String, f64)> = c
        .prepare("SELECT i.id, i.analysis, i.url, i.created_at FROM item_topics it JOIN items i ON i.id=it.item_id WHERE it.topic_id=?1 AND i.status='done' ORDER BY i.created_at DESC")
        .and_then(|mut q| q.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|x| x.flatten().collect()))
        .unwrap_or_default();
    out.push(format!("\n## Vidéos ({})", vids.len()));
    out.extend(vids.iter().map(|(vid, a, u, cr)| line(c, vid, a, u, *cr)));
    Ok(out.join("\n"))
}

/// (nom, description, dépôt, étoiles, statut, installation, adresse, catégorie, mots-clés, note, nombre de vidéos)
type ToolRow = (String, String, String, Option<i64>, String, String, String, String, String, String, i64);

/// Sa boîte à outils : les outils qu'il a rangés et ceux repérés dans ses vidéos, par catégorie.
fn outils(c: &Connection, args: &Value) -> Result<String, String> {
    let (topic, catq, q) = (st(args, "sujet").trim(), st(args, "categorie").trim(), st(args, "recherche").trim());
    let filter = if topic.is_empty() { None } else { Some(find_topic(c, topic).ok_or_else(|| format!("Aucun sujet « {topic} ». Utilise l'outil sujets pour voir la liste."))?.0) };
    let cat = if catq.is_empty() {
        None
    } else {
        let n = norm(catq);
        Some(
            CATS.iter()
                .find(|(id, name, _)| norm(id) == n || norm(name).contains(&n) || n.contains(&norm(id)))
                .map(|x| x.0.to_string())
                .ok_or_else(|| format!("Catégorie inconnue « {catq} ». Catégories : {}.", CATS.iter().map(|x| x.1).collect::<Vec<_>>().join(", ")))?,
        )
    };
    let sql = format!(
        "SELECT t.name, COALESCE(NULLIF(t.blurb,''), t.description, ''), COALESCE(t.repo,''), t.stars, COALESCE(t.status,''), COALESCE(t.install,''), COALESCE(t.url,''),
                COALESCE(t.cat,''), COALESCE(t.tags,''), COALESCE(t.note,''), (SELECT COUNT(DISTINCT it.item_id) FROM item_tools it WHERE it.tool_id=t.id)
         FROM tools t
         WHERE (CASE WHEN ?1 IS NULL THEN {IN_BOX}=1 ELSE t.id IN (SELECT it.tool_id FROM item_tools it JOIN item_topics tp ON tp.item_id=it.item_id WHERE tp.topic_id=?1) END)
           AND COALESCE(t.verdict,'')<>'notool' AND (?2 IS NULL OR t.cat=?2)"
    );
    let rows: Vec<ToolRow> = match c.prepare(&sql) {
        Ok(mut s) => s
            .query_map(params![filter, cat], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?)))
            .map(|x| x.flatten().collect())
            .map_err(|e| e.to_string())?,
        Err(_) => return outils_v1(c, filter), // base d'avant la boîte à outils : l'app ne l'a pas encore mise à jour
    };
    let stem = |w: String| if w.len() > 4 { w.trim_end_matches('s').to_string() } else { w };
    let terms: Vec<String> = words(q).into_iter().filter(|w| w.len() > 2).map(stem).collect();
    let mut hits: Vec<(usize, ToolRow)> = rows
        .into_iter()
        .filter_map(|r| {
            if terms.is_empty() {
                return Some((0, r));
            }
            let hay = norm(&format!("{} {} {} {} {}", r.0, r.1, r.8, cat_name(&r.7), r.9));
            let k = terms.iter().filter(|t| hay.contains(t.as_str())).count();
            (k > 0).then_some((k, r))
        })
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1 .10.cmp(&a.1 .10)).then(b.1 .3.cmp(&a.1 .3)).then(a.1 .0.cmp(&b.1 .0)));
    if hits.is_empty() {
        return Ok(if q.is_empty() { "Aucun outil.".into() } else { format!("Aucun outil de sa boîte ne correspond à « {q} ».") });
    }
    let line = |r: &ToolRow| {
        let mut l = format!("- {} : {}", r.0, short(&r.1, 220));
        if !r.6.is_empty() {
            l.push_str(&format!(" · {}", r.6));
        } else if !r.2.is_empty() {
            l.push_str(&format!(" · github.com/{}", r.2));
        }
        if let Some(s) = r.3 {
            l.push_str(&format!(" · {s} étoiles"));
        }
        if r.4 == "introuvable" {
            l.push_str(" · dépôt introuvable");
        }
        if !r.5.is_empty() {
            l.push_str(&format!(" · installation : {}", r.5));
        }
        if r.10 > 0 {
            l.push_str(&format!(" · cité dans {} vidéo{}", r.10, if r.10 > 1 { "s" } else { "" }));
        }
        if !r.9.is_empty() {
            l.push_str(&format!(" · sa note : {}", short(&r.9, 160)));
        }
        l
    };
    let mut out = vec![format!(
        "Boîte à outils de l'utilisateur ({} outil{}). Recommande-lui d'abord ceux-ci. « cité dans N vidéos » : ses fiches (outil chercher) donnent le contexte.",
        hits.len(),
        if hits.len() > 1 { "s" } else { "" }
    )];
    if !terms.is_empty() {
        out.extend(hits.iter().take(40).map(|(_, r)| format!("{} [{}]", line(r), if r.7.is_empty() { "sans catégorie" } else { cat_name(&r.7) })));
    } else {
        for (id, name, _) in CATS.iter() {
            let g: Vec<&ToolRow> = hits.iter().map(|x| &x.1).filter(|r| r.7 == *id).collect();
            if !g.is_empty() {
                out.push(format!("\n## {name} ({})", g.len()));
                out.extend(g.into_iter().map(line));
            }
        }
        let other: Vec<&ToolRow> = hits.iter().map(|x| &x.1).filter(|r| !CATS.iter().any(|c| c.0 == r.7)).collect();
        if !other.is_empty() {
            out.push(format!("\n## Autres ({})", other.len()));
            out.extend(other.into_iter().map(line));
        }
    }
    Ok(out.join("\n"))
}

fn outils_v1(c: &Connection, filter: Option<String>) -> Result<String, String> {
    let sql = "SELECT t.name, COALESCE(t.description,''), COALESCE(t.repo,''), t.stars, COALESCE(t.status,''), COALESCE(t.install,''), COALESCE(t.url,''), COUNT(DISTINCT it.item_id)
               FROM tools t JOIN item_tools it ON it.tool_id=t.id
               WHERE (?1 IS NULL OR it.item_id IN (SELECT item_id FROM item_topics WHERE topic_id=?1))
               GROUP BY t.id ORDER BY 8 DESC, t.stars DESC LIMIT 60";
    let rows: Vec<String> = c
        .prepare(sql)
        .and_then(|mut q| {
            q.query_map(params![filter], |r| {
                let (name, desc, repo, stars, status, install, url, n): (String, String, String, Option<i64>, String, String, String, i64) =
                    (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?);
                let mut l = format!("- {name} : {desc}");
                if !repo.is_empty() {
                    l.push_str(&format!(" · github.com/{repo}"));
                } else if !url.is_empty() {
                    l.push_str(&format!(" · {url}"));
                }
                if let Some(s) = stars {
                    l.push_str(&format!(" · {s} étoiles"));
                }
                if status == "introuvable" {
                    l.push_str(" · dépôt introuvable");
                }
                if !install.is_empty() {
                    l.push_str(&format!(" · installation : {install}"));
                }
                if n > 1 {
                    l.push_str(&format!(" · cité dans {n} vidéos"));
                }
                Ok(l)
            })
            .map(|x| x.flatten().collect())
        })
        .map_err(|e| e.to_string())?;
    if rows.is_empty() {
        return Ok("Aucun outil repéré.".into());
    }
    Ok(format!("Outils repérés dans les vidéos :\n{}", rows.join("\n")))
}

/* ------------------------------------------------ écrire : passe par l'app Cloud Brain, qui range, analyse et met à jour les notes */

fn api_call(method: &str, path: &str, body: Value) -> Result<Value, String> {
    let root = find_root();
    let env = read_env_file(&env_file_path(&root));
    let get = |k: &str| std::env::var(k).ok().or_else(|| env.get(k).cloned()).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let port: u16 = get("BRAIN_PORT").and_then(|p| p.parse().ok()).unwrap_or(8765);
    let token = get("BRAIN_TOKEN").ok_or("Jeton de Cloud Brain introuvable dans son fichier .env")?;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async move {
        let c = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}{path}");
        let req = if method == "PATCH" { c.patch(&url) } else { c.post(&url) };
        let r = req
            .header("X-Brain-Token", token)
            .json(&body)
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .await
            .map_err(|_| "Cloud Brain est fermé sur ce PC : demande à l'utilisateur de l'ouvrir, puis réessaie.".to_string())?;
        let ok = r.status().is_success();
        let v: Value = r.json().await.unwrap_or(Value::Null);
        if ok { Ok(v) } else { Err(v["detail"].as_str().unwrap_or("Cloud Brain a refusé").to_string()) }
    })
}

fn ajouter(args: &Value) -> Result<String, String> {
    let lien = st(args, "lien").trim();
    if lien.is_empty() {
        return Err("Donne le lien à ajouter.".into());
    }
    let note = st(args, "note").trim();
    let v = api_call("POST", "/api/items", json!({"url": lien, "note": if note.is_empty() { Value::Null } else { json!(note) }}))?;
    if v["kind"] == "tool" {
        let name = v["tool"]["name"].as_str().unwrap_or("l'outil");
        return Ok(if v["created"] == true {
            format!("Ajouté à sa boîte à outils : {name}. Cloud Brain le vérifie et le range dans une catégorie, en une minute environ.")
        } else {
            format!("{name} est déjà dans sa boîte à outils.")
        });
    }
    let it = &v["item"];
    Ok(if v["created"] == true {
        format!("Vidéo ajoutée [{}] : Cloud Brain l'analyse (une à deux minutes), puis elle apparaît dans sa bibliothèque.", st(it, "id"))
    } else {
        format!("Cette vidéo est déjà dans son cerveau : [{}] {}", st(it, "id"), st(&it["analysis"], "titre"))
    })
}

fn marquer(c: &Connection, args: &Value) -> Result<String, String> {
    let id = st(args, "id").trim().trim_matches(['[', ']']);
    let statut = st(args, "statut").trim();
    let mark = match statut {
        "a_tester" | "teste" | "pas_pour_moi" => json!(statut),
        "aucun" | "" => Value::Null,
        _ => return Err("Statut inconnu : a_tester, teste, pas_pour_moi ou aucun.".into()),
    };
    let title: String = c
        .query_row("SELECT COALESCE(json_extract(analysis,'$.titre'), title, '') FROM items WHERE id=?1", [id], |r| r.get(0))
        .map_err(|_| format!("Aucune vidéo avec l'identifiant {id}"))?;
    api_call("PATCH", &format!("/api/items/{id}"), json!({"mark": mark}))?;
    let done = match statut {
        "a_tester" => "marquée « À tester » (son skill rejoint Claude Code si le réglage le prévoit)",
        "teste" => "marquée « Testé »",
        "pas_pour_moi" => "marquée « Pas pour moi »",
        _ => "n'a plus de statut",
    };
    Ok(format!("« {title} » {done}."))
}

fn noter(c: &Connection, args: &Value) -> Result<String, String> {
    let id = st(args, "id").trim().trim_matches(['[', ']']);
    let texte = st(args, "texte").trim();
    if texte.is_empty() {
        return Err("Le texte de la note est vide.".into());
    }
    let line = format!("{} : {texte}", chrono::Local::now().format("%d/%m/%Y"));
    let append = |old: &str| if old.trim().is_empty() { line.clone() } else { format!("{}\n{line}", old.trim_end()) };
    // Une vidéo ?
    let video: Option<(String, String)> = c
        .query_row("SELECT COALESCE(json_extract(analysis,'$.titre'), title, ''), COALESCE(user_note,'') FROM items WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((title, old)) = video {
        api_call("PATCH", &format!("/api/items/{id}"), json!({"user_note": append(&old)}))?;
        return Ok(format!("Note ajoutée à « {title} »."));
    }
    // Sinon un outil de sa boîte, par identifiant ou par nom.
    let n = norm(id);
    let rows: Vec<(String, String, String)> = c
        .prepare("SELECT id, name, COALESCE(note,'') FROM tools")
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|x| x.flatten().collect()))
        .map_err(|e| e.to_string())?;
    let Some((tid, name, old)) = rows.into_iter().find(|(tid, name, _)| tid == id || norm(name) == n) else {
        return Err(format!("Aucune vidéo ni aucun outil « {id} »."));
    };
    api_call("POST", "/api/tools/update", json!({"id": tid, "note": append(&old)}))?;
    Ok(format!("Note ajoutée à l'outil {name}."))
}

fn tools_list() -> Value {
    let read = json!({"readOnlyHint": true});
    let write = json!({"readOnlyHint": false, "destructiveHint": false});
    let mut list = json!([
        {"name": "sujets", "description": "Liste les sujets de la base de connaissances de l'utilisateur, avec le nombre de vidéos et un résumé de chacun.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "sujet", "description": "Lit la synthèse d'un sujet (à retenir, à faire, à vérifier, avec les vidéos sources) et la liste de ses vidéos.", "inputSchema": {"type": "object", "properties": {"nom": {"type": "string", "description": "Nom du sujet, par exemple « Sécurité »"}}, "required": ["nom"]}},
        {"name": "chercher", "description": "Cherche dans les vidéos sauvegardées par mots-clés (outil, technique, sujet). Renvoie les fiches les plus pertinentes avec leur identifiant.", "inputSchema": {"type": "object", "properties": {"question": {"type": "string", "description": "Mots-clés ou question"}}, "required": ["question"]}},
        {"name": "fiche", "description": "Lit la fiche complète d'une vidéo : points clés, astuces, commandes exactes, outils vérifiés, points à vérifier.", "inputSchema": {"type": "object", "properties": {"id": {"type": "string", "description": "Identifiant de 12 caractères"}}, "required": ["id"]}},
        {"name": "outils", "description": "Sa boîte à outils dev & design : les sites et outils qu'il a rangés par catégorie (inspiration, composants UI, animation, 3D, couleurs, IA, MCP, agents, back-end, SEO, sécurité…) et ceux repérés dans ses vidéos (dépôt GitHub vérifié, étoiles réelles, commande d'installation). À consulter avant de lui proposer un outil. Sans filtre : toute la boîte, par catégorie.", "inputSchema": {"type": "object", "properties": {"categorie": {"type": "string", "description": "Catégorie, par exemple « Composants UI » ou « Animation » (facultatif)"}, "recherche": {"type": "string", "description": "Mots-clés du besoin, par exemple « animation scroll » (facultatif)"}, "sujet": {"type": "string", "description": "Sujet de ses vidéos : les outils cités dans ce sujet (facultatif)"}}}},
        {"name": "ajouter", "description": "Enregistre un lien dans Cloud Brain, seulement quand l'utilisateur te le demande. Une vidéo (TikTok, YouTube, Instagram…) est analysée et rangée ; un site ou un dépôt GitHub rejoint sa boîte à outils, après vérification. Cloud Brain doit être ouvert sur son PC.", "inputSchema": {"type": "object", "properties": {"lien": {"type": "string", "description": "L'adresse de la vidéo ou du site"}, "note": {"type": "string", "description": "Pourquoi il le garde (facultatif)"}}, "required": ["lien"]}},
        {"name": "marquer", "description": "Change le statut d'une vidéo, seulement quand l'utilisateur te le demande : a_tester, teste, pas_pour_moi, ou aucun pour l'enlever. Une vidéo marquée à tester voit son skill installé dans Claude Code si son réglage le prévoit.", "inputSchema": {"type": "object", "properties": {"id": {"type": "string", "description": "Identifiant de 12 caractères de la vidéo"}, "statut": {"type": "string", "enum": ["a_tester", "teste", "pas_pour_moi", "aucun"]}}, "required": ["id", "statut"]}},
        {"name": "noter", "description": "Ajoute une note datée à une vidéo ou à un outil de sa boîte, seulement quand l'utilisateur te le demande : ce qu'il en a fait, sur quel projet, si ça a marché. La note s'ajoute à la suite des précédentes.", "inputSchema": {"type": "object", "properties": {"id": {"type": "string", "description": "Identifiant de la vidéo, ou nom (ou identifiant) de l'outil"}, "texte": {"type": "string", "description": "Le texte de la note"}}, "required": ["id", "texte"]}}
    ]);
    // Lire ne change rien ; écrire ajoute ou complète, sans jamais rien effacer.
    for t in list.as_array_mut().into_iter().flatten() {
        let w = ["ajouter", "marquer", "noter"].contains(&t["name"].as_str().unwrap_or(""));
        t["annotations"] = if w { write.clone() } else { read.clone() };
    }
    list
}

fn call(p: &Value) -> Value {
    let name = st(p, "name");
    let args = &p["arguments"];
    let res = match open_db() {
        Err(e) => Err(format!("Cloud Brain : {e}")),
        Ok(c) => match name {
            "chercher" => chercher(&c, st(args, "question")),
            "fiche" => fiche(&c, st(args, "id").trim().trim_matches(['[', ']'])),
            "sujets" => sujets(&c),
            "sujet" => sujet(&c, st(args, "nom")),
            "outils" => outils(&c, args),
            "ajouter" => ajouter(args),
            "marquer" => marquer(&c, args),
            "noter" => noter(&c, args),
            _ => Err(format!("Outil inconnu : {name}")),
        },
    };
    match res {
        Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
        Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
    }
}

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let id = msg.get("id").cloned().filter(|v| !v.is_null());
        let method = st(&msg, "method");
        let result: Option<Result<Value, (i64, String)>> = match method {
            "initialize" => Some(Ok(json!({
                "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "cloud-brain", "version": VERSION},
                "instructions": INSTRUCTIONS
            }))),
            "tools/list" => Some(Ok(json!({"tools": tools_list()}))),
            "tools/call" => Some(Ok(call(&msg["params"]))),
            "ping" => Some(Ok(json!({}))),
            _ if id.is_none() => None,
            _ => Some(Err((-32601, format!("Méthode inconnue : {method}")))),
        };
        if let (Some(id), Some(res)) = (id, result) {
            let resp = match res {
                Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
                Err((code, m)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}}),
            };
            let _ = writeln!(out, "{resp}");
            let _ = out.flush();
        }
    }
}
