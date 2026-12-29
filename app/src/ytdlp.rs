//! yt-dlp en programme autonome : infos, sous-titres, vidéo, miniature. Il se met à jour seul chaque semaine.
use crate::engine::Engine;
use crate::util::{now, quiet};
use anyhow::{anyhow, bail, Result};
use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;

const RELEASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";

fn fetch_lock() -> &'static AsyncMutex<()> {
    static L: OnceLock<AsyncMutex<()>> = OnceLock::new();
    L.get_or_init(|| AsyncMutex::new(()))
}

/// Télécharge yt-dlp la première fois (depuis sa page officielle).
pub async fn ensure(e: &Engine) -> Result<PathBuf> {
    let p = e.settings().ytdlp();
    if p.exists() {
        return Ok(p);
    }
    let _g = fetch_lock().lock().await;
    if p.exists() {
        return Ok(p);
    }
    let bytes = e.http.get(RELEASE).timeout(Duration::from_secs(600)).send().await?.error_for_status()?.bytes().await?;
    if bytes.len() < 1_000_000 {
        bail!("Téléchargement de yt-dlp incomplet");
    }
    let tmp = p.with_extension("part");
    tokio::fs::write(&tmp, &bytes).await?;
    tokio::fs::rename(&tmp, &p).await?;
    e.db.meta_set("ytdlp_updated", &now().to_string());
    Ok(p)
}

async fn run(e: &Engine, args: Vec<String>, secs: u64) -> Result<String> {
    let exe = ensure(e).await?;
    let st = e.settings();
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.args(["--no-warnings", "--no-playlist", "--socket-timeout", "30", "--retries", "3", "--encoding", "utf-8"]);
    if !st.cookies_file.is_empty() {
        cmd.arg("--cookies").arg(&st.cookies_file);
    } else if !st.cookies_browser.is_empty() {
        cmd.arg("--cookies-from-browser").arg(&st.cookies_browser);
    }
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    quiet(&mut cmd);
    let out = tokio::time::timeout(Duration::from_secs(secs), cmd.output()).await.map_err(|_| anyhow!("yt-dlp : délai dépassé"))??;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        let line = err.lines().filter(|l| l.contains("ERROR")).last().map(|l| l.trim().to_string()).unwrap_or_else(|| err.trim().chars().take(300).collect());
        bail!("{}", if line.is_empty() { "yt-dlp a échoué".to_string() } else { line });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn is_gone(msg: &str) -> bool {
    let l = msg.to_lowercase();
    ["video not available", "video unavailable", "this video is unavailable", "status code 10231", "status code 10204", "has been removed", "no longer available"].iter().any(|k| l.contains(k))
}

pub async fn info(e: &Engine, url: &str) -> Result<Value> {
    let out = run(e, vec!["-J".into(), url.into()], 120).await?;
    let v: Value = serde_json::from_str(&out).map_err(|x| anyhow!("Infos de la vidéo illisibles : {x}"))?;
    if v["_type"] == "playlist" {
        if let Some(first) = v["entries"].as_array().and_then(|a| a.iter().find(|x| !x.is_null())) {
            return Ok(first.clone());
        }
    }
    Ok(v)
}

fn vtt_to_text(vtt: &str) -> String {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| Regex::new(r"<[^>]+>").expect("regex"));
    let mut lines: Vec<String> = vec![];
    for raw in vtt.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("WEBVTT") || line.starts_with("Kind:") || line.starts_with("Language:") || line.starts_with("NOTE") || line.contains("-->") || line.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let clean = tag.replace_all(line, "").trim().to_string();
        if !clean.is_empty() && lines.last() != Some(&clean) {
            lines.push(clean);
        }
    }
    lines.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Sous-titres fournis par la plateforme (gratuits et instantanés). Renvoie (texte, source).
pub async fn subtitles(e: &Engine, url: &str, info: &Value, dir: &Path) -> Option<(String, String)> {
    let has = |k: &str| info[k].as_object().map(|m| !m.is_empty()).unwrap_or(false);
    if !has("subtitles") && !has("automatic_captions") {
        return None;
    }
    let lang = info["language"].as_str().unwrap_or("").split('-').next().unwrap_or("").to_string();
    let langs = if lang.is_empty() { "fr.*,en.*".to_string() } else { format!("{lang},{lang}-orig,fr.*,en.*") };
    let out = dir.join("subs.%(ext)s");
    run(
        e,
        vec!["--skip-download".into(), "--write-subs".into(), "--write-auto-subs".into(), "--sub-langs".into(), langs, "--sub-format".into(), "vtt/best".into(), "-o".into(), out.to_string_lossy().into(), url.into()],
        120,
    )
    .await
    .ok()?;
    let mut entries = tokio::fs::read_dir(dir).await.ok()?;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("subs") && name.ends_with(".vtt") {
            let text = vtt_to_text(&tokio::fs::read_to_string(entry.path()).await.unwrap_or_default());
            if text.len() > 40 {
                return Some((text, "sous-titres".into()));
            }
        }
    }
    None
}

/// Télécharge la vidéo (basse définition, suffisante pour l'IA et pour la revoir) ou seulement l'audio.
pub async fn download(e: &Engine, url: &str, dir: &Path, video: bool) -> Result<PathBuf> {
    let fmt = if video {
        "b[height<=480][ext=mp4]/bv*[height<=480][ext=mp4]+ba[ext=m4a]/b[height<=720][ext=mp4]/b[height<=720]/b"
    } else {
        "ba[ext=m4a]/ba/b[height<=360]/b"
    };
    fetch(e, url, dir, fmt).await
}

/// Un edit se regarde : jusqu'à 1080p, à l'horizontale ou à la verticale, avec le son. Au-delà, des fichiers énormes.
pub async fn download_best(e: &Engine, url: &str, dir: &Path) -> Result<PathBuf> {
    fetch(e, url, dir, "bv*[ext=mp4][width<=1920][height<=1920]+ba[ext=m4a]/b[ext=mp4]/b").await
}

async fn fetch(e: &Engine, url: &str, dir: &Path, fmt: &str) -> Result<PathBuf> {
    let _ = tokio::fs::create_dir_all(dir).await;
    let out = dir.join("media.%(ext)s");
    run(
        e,
        vec!["-f".into(), fmt.into(), "-o".into(), out.to_string_lossy().into(), "--merge-output-format".into(), "mp4".into(), "--max-filesize".into(), "1500M".into(), url.into()],
        900,
    )
    .await?;
    let mut best: Option<(u64, PathBuf)> = None;
    let mut entries = tokio::fs::read_dir(dir).await?;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("media.") && !name.ends_with(".part") && !name.ends_with(".ytdl") {
            let size = entry.metadata().await.map(|m| m.len()).unwrap_or(0);
            if best.as_ref().map(|b| size > b.0).unwrap_or(true) {
                best = Some((size, entry.path()));
            }
        }
    }
    best.map(|b| b.1).ok_or_else(|| anyhow!("Téléchargement impossible (aucun fichier produit)"))
}

/// Garde la miniature sur le disque : les liens TikTok expirent au bout de 48 h.
pub async fn save_thumb(e: &Engine, id: &str, url: &str) -> Option<String> {
    if url.is_empty() {
        return None;
    }
    let bytes = e.http.get(url).header("User-Agent", "Mozilla/5.0").timeout(Duration::from_secs(20)).send().await.ok()?.error_for_status().ok()?.bytes().await.ok()?;
    let ext = if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else if bytes.starts_with(b"\x89PNG") {
        "png"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        return None;
    };
    let dir = e.settings().thumbs_dir();
    for other in ["jpg", "png", "webp"] {
        let _ = tokio::fs::remove_file(dir.join(format!("{id}.{other}"))).await;
    }
    let name = format!("{id}.{ext}");
    tokio::fs::write(dir.join(&name), &bytes).await.ok()?;
    Some(name)
}

/// Mise à jour hebdomadaire de yt-dlp : TikTok et Instagram changent souvent.
pub async fn maybe_update(e: &Engine) {
    let last = e.db.meta_get("ytdlp_updated").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    if now() - last < 7.0 * 86400.0 || e.busy.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if ensure(e).await.is_ok() {
        let _ = run(e, vec!["-U".into()], 300).await;
        e.db.meta_set("ytdlp_updated", &now().to_string());
    }
}
