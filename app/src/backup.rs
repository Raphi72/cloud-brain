//! Sauvegarde automatique : une fois par jour, ta base, tes notes, tes skills et tes réglages sont copiés sur un autre
//! disque (par défaut D:\Cloud Brain - sauvegardes). Les copies des vidéos et les miniatures sont recopiées au fil de
//! l'eau, une seule fois chacune. Les 10 dernières sauvegardes sont gardées ; les plus anciennes s'effacent.
use crate::engine::Engine;
use crate::util::{now, short};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

const KEEP: usize = 10;
const PREFIX: &str = "Sauvegarde du ";
const MEDIA: &str = "Copies des vidéos";
const THUMBS: &str = "Miniatures";

const README: &str = "Sauvegardes de Cloud Brain
==========================

Chaque dossier « Sauvegarde du … » contient :
- brain.db : ta base (vidéos, fiches, sujets, idées, boîte à outils) ;
- notes : tes notes pour Obsidian ;
- skills : les skills de tes vidéos ;
- reglages.env : tes réglages, avec tes clés d'IA et ton jeton (garde-le pour toi).

« Copies des vidéos » et « Miniatures » : les fichiers des vidéos et leurs images, copiés une seule fois chacun.
Les 10 dernières sauvegardes sont gardées ; les plus anciennes s'effacent toutes seules.

Pour restaurer : ferme Cloud Brain, puis recopie dans son dossier
- brain.db dans data\\
- notes dans data\\vault\\
- skills dans data\\skills\\
- reglages.env à la racine, renommé en .env
- les vidéos dans data\\videos\\ et les miniatures dans data\\thumbs\\
";

/// La dernière sauvegarde date de plus de 20 heures.
pub fn due(e: &Engine) -> bool {
    let last = e.db.meta_get("backup_at").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    now() - last > 20.0 * 3600.0
}

/// Ce que l'interface affiche : dossier, dernière sauvegarde, erreur éventuelle, nombre gardé.
pub fn status(e: &Engine) -> Value {
    let st = e.settings();
    let count = fs::read_dir(&st.backup_dir)
        .map(|rd| rd.flatten().filter(|d| d.file_name().to_string_lossy().starts_with(PREFIX)).count())
        .unwrap_or(0);
    json!({
        "on": st.backup, "dir": st.backup_dir.to_string_lossy(), "count": count,
        "at": e.db.meta_get("backup_at").and_then(|v| v.parse::<f64>().ok()),
        "err": e.db.meta_get("backup_err").filter(|x| !x.is_empty()),
    })
}

/// Copie un dossier entier (les fichiers cachés en moins, sauf les marques des skills).
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<u64> {
    if !from.is_dir() {
        return Ok(0);
    }
    fs::create_dir_all(to)?;
    let mut bytes = 0;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let n = name.to_string_lossy();
        if n.starts_with('.') && n != ".brain_id" {
            continue;
        }
        let ft = entry.file_type()?;
        if ft.is_dir() {
            bytes += copy_dir(&entry.path(), &to.join(&name))?;
        } else if ft.is_file() {
            bytes += fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(bytes)
}

/// Recopie les fichiers absents ou modifiés : chaque vidéo n'est copiée qu'une fois.
fn mirror(from: &Path, to: &Path) -> std::io::Result<(u64, usize)> {
    if !from.is_dir() {
        return Ok((0, 0));
    }
    fs::create_dir_all(to)?;
    let (mut bytes, mut n) = (0, 0);
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let dest = to.join(entry.file_name());
        let len = entry.metadata()?.len();
        if dest.metadata().map(|m| m.len() == len).unwrap_or(false) {
            continue;
        }
        bytes += fs::copy(entry.path(), &dest)?;
        n += 1;
    }
    Ok((bytes, n))
}

/// Garde les 10 dernières sauvegardes. Ne touche qu'aux dossiers « Sauvegarde du … » : rien d'autre dans ce dossier.
fn prune(dir: &Path) {
    let mut olds: Vec<_> = fs::read_dir(dir)
        .map(|rd| rd.flatten().filter(|d| d.file_type().map(|t| t.is_dir()).unwrap_or(false) && d.file_name().to_string_lossy().starts_with(PREFIX)).map(|d| d.path()).collect())
        .unwrap_or_default();
    olds.sort();
    if olds.len() > KEEP {
        for p in &olds[..olds.len() - KEEP] {
            let _ = fs::remove_dir_all(p);
        }
    }
}

/// Fait une sauvegarde maintenant. Renvoie ce qui a été copié.
pub async fn run(e: &Engine) -> anyhow::Result<Value> {
    let st = e.settings();
    let stamp = chrono::Local::now().format("%Y-%m-%d à %Hh%M").to_string();
    let dest = st.backup_dir.join(format!("{PREFIX}{stamp}"));
    let done = async {
        fs::create_dir_all(&dest)?;
        // La base : une copie propre et cohérente, même pendant que l'app s'en sert.
        let db = dest.join("brain.db");
        let _ = fs::remove_file(&db);
        e.db.c().execute_batch(&format!("VACUUM INTO '{}'", db.to_string_lossy().replace('\'', "''")))?;
        let (st2, dest2) = (st.clone(), dest.clone());
        let (bytes, media, fresh) = tokio::task::spawn_blocking(move || -> anyhow::Result<(u64, u64, usize)> {
            let mut bytes = fs::metadata(dest2.join("brain.db")).map(|m| m.len()).unwrap_or(0);
            bytes += copy_dir(&st2.vault_dir, &dest2.join("notes"))?;
            bytes += copy_dir(&st2.skills_dir, &dest2.join("skills"))?;
            if st2.env_file.is_file() {
                bytes += fs::copy(&st2.env_file, dest2.join("reglages.env"))?;
            }
            let (vb, vn) = mirror(&st2.videos_dir(), &st2.backup_dir.join(MEDIA))?;
            let (tb, tn) = mirror(&st2.thumbs_dir(), &st2.backup_dir.join(THUMBS))?;
            fs::write(st2.backup_dir.join("LISEZ-MOI.txt"), README)?;
            prune(&st2.backup_dir);
            Ok((bytes, vb + tb, vn + tn))
        })
        .await??;
        anyhow::Ok(json!({"path": dest.to_string_lossy(), "bytes": bytes, "media_bytes": media, "media_new": fresh}))
    };
    match done.await {
        Ok(v) => {
            e.db.meta_set("backup_at", &now().to_string());
            e.db.meta_set("backup_err", "");
            Ok(v)
        }
        Err(err) => {
            let msg = if !st.backup_dir.parent().map(|p| p.exists()).unwrap_or(true) {
                format!("Le dossier des sauvegardes est inaccessible ({}) : le disque est-il branché ?", st.backup_dir.to_string_lossy())
            } else {
                short(&err.to_string(), 200)
            };
            e.db.meta_set("backup_err", &msg);
            anyhow::bail!(msg)
        }
    }
}
