//! Réglages : lus dans le fichier .env à la racine du projet, comme la version Python.
use crate::util::new_token;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const PREFIXES: [&str; 8] = ["BRAIN_", "GEMINI_", "GROQ_", "OPENROUTER_", "VIDEO_", "YTDLP_", "VAULT_", "SKILLS_"];
const DEFAULT_PROFILE: &str = "Personne curieuse qui garde des vidéos utiles pour son travail et pour elle-même.";

#[derive(Clone, Debug)]
pub struct Settings {
    pub root: PathBuf,
    pub env_file: PathBuf,
    pub data_dir: PathBuf,
    pub vault_dir: PathBuf,
    pub skills_dir: PathBuf,
    pub port: u16,
    pub host: String,
    pub token: String,
    pub gemini_key: String,
    pub gemini_models: Vec<String>,
    pub groq_key: String,
    pub groq_models: Vec<String>,
    pub openrouter_key: String,
    pub openrouter_models: Vec<String>,
    pub video_analysis: bool,
    pub video_max_seconds: f64,
    pub keep_media: bool,
    pub cookies_file: String,
    pub cookies_browser: String,
    pub profile: String,
    pub relay_url: String,
    pub digest: bool,
    pub digest_day: u32,
    pub digest_hour: u32,
    pub skill_min_relevance: i64,
    /// Sauvegarde quotidienne, et son dossier (par défaut sur un autre disque que tes données).
    pub backup: bool,
    pub backup_dir: PathBuf,
    /// Le chat ne lit que les fiches utiles à la question (et la liste des titres), au lieu de toutes.
    pub chat_focus: bool,
    /// Skills installés tout seuls dans Claude Code : « utiles » (À tester ou 5/5), « toutes » ou « non ».
    /// Coupé par défaut : un skill est écrit par une IA à partir d'une vidéo publique, il se relit avant d'être installé.
    pub skills_auto: String,
}

/// Les sauvegardes vont sur un autre disque que tes données quand il y en a un (D:), sinon dans le dossier du projet.
fn default_backup(data_dir: &Path, root: &Path) -> PathBuf {
    let drive = data_dir.to_string_lossy().chars().next().map(|c| c.to_ascii_uppercase());
    let d = PathBuf::from("D:\\");
    if cfg!(windows) && drive != Some('D') && d.is_dir() { d.join("Cloud Brain - sauvegardes") } else { root.join("sauvegardes") }
}

impl Settings {
    pub fn db_path(&self) -> PathBuf { self.data_dir.join("brain.db") }
    pub fn thumbs_dir(&self) -> PathBuf { self.data_dir.join("thumbs") }
    pub fn videos_dir(&self) -> PathBuf { self.data_dir.join("videos") }
    pub fn work_dir(&self) -> PathBuf { self.data_dir.join("media") }
    pub fn bin_dir(&self) -> PathBuf { self.root.join("bin") }
    pub fn ytdlp(&self) -> PathBuf { self.bin_dir().join("yt-dlp.exe") }
    pub fn web_dir(&self) -> PathBuf { self.root.join("web") }
    pub fn mcp_exe(&self) -> PathBuf { self.bin_dir().join("cloudbrain-mcp.exe") }
    pub fn relay_on(&self) -> bool { !matches!(self.relay_url.to_lowercase().as_str(), "off" | "non" | "false") }
    pub fn providers(&self) -> Vec<String> {
        let mut v = vec![];
        if !self.gemini_key.is_empty() { v.push("Gemini".to_string()); }
        if !self.groq_key.is_empty() { v.push("Groq".to_string()); }
        if !self.openrouter_key.is_empty() { v.push("OpenRouter".to_string()); }
        v
    }
}

/// Dossier du projet : celui qui contient web/index.html, au-dessus du programme.
pub fn find_root() -> PathBuf {
    if let Ok(r) = std::env::var("BRAIN_ROOT") {
        return PathBuf::from(r);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    for dir in exe.ancestors().skip(1) {
        if dir.join("web").join("index.html").exists() {
            return dir.to_path_buf();
        }
    }
    exe.parent().map(|p| p.to_path_buf()).unwrap_or_default()
}

pub fn env_file_path(root: &Path) -> PathBuf {
    std::env::var("BRAIN_ENV_FILE").map(PathBuf::from).unwrap_or_else(|_| root.join(".env"))
}

pub fn read_env_file(p: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(text) = fs::read_to_string(p) else { return out };
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let mut v = v.trim().to_string();
        if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
            v = v[1..v.len() - 1].to_string();
        }
        out.insert(k.trim().to_string(), v);
    }
    out
}

fn flag(v: Option<String>, default: bool) -> bool {
    match v.map(|s| s.trim().to_lowercase()) {
        Some(s) if !s.is_empty() => matches!(s.as_str(), "1" | "true" | "yes" | "oui" | "on"),
        _ => default,
    }
}

fn list(v: Option<String>, default: &[&str]) -> Vec<String> {
    match v {
        Some(s) if !s.trim().is_empty() => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        _ => default.iter().map(|s| s.to_string()).collect(),
    }
}

pub fn load() -> Settings {
    let root = find_root();
    let env_file = env_file_path(&root);
    if !env_file.exists() {
        let example = root.join(".env.example");
        if example.exists() {
            let _ = fs::copy(&example, &env_file);
        }
    }
    let mut env = read_env_file(&env_file);
    for (k, v) in std::env::vars() {
        if PREFIXES.iter().any(|p| k.starts_with(p)) {
            env.insert(k, v);
        }
    }
    let g = |k: &str| env.get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let token = match g("BRAIN_TOKEN") {
        Some(t) => t,
        None => {
            let t = new_token();
            let _ = set_env(&env_file, &[("BRAIN_TOKEN", t.clone())]);
            t
        }
    };
    let abs = |p: PathBuf| if p.is_absolute() { p } else { root.join(p) };
    let data_dir = abs(g("BRAIN_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| root.join("data")));
    let vault_dir = abs(g("VAULT_DIR").map(PathBuf::from).unwrap_or_else(|| data_dir.join("vault")));
    let skills_dir = abs(g("SKILLS_DIR").map(PathBuf::from).unwrap_or_else(|| data_dir.join("skills")));
    let backup_dir = g("BRAIN_BACKUP_DIR").map(PathBuf::from).map(abs).unwrap_or_else(|| default_backup(&data_dir, &root));
    let s = Settings {
        root: root.clone(),
        env_file: env_file.clone(),
        data_dir,
        vault_dir,
        skills_dir,
        port: g("BRAIN_PORT").and_then(|p| p.parse().ok()).unwrap_or(8765),
        host: g("BRAIN_HOST").unwrap_or_else(|| "0.0.0.0".into()),
        token,
        gemini_key: g("GEMINI_API_KEY").unwrap_or_default(),
        gemini_models: list(g("GEMINI_MODELS"), &["gemini-3.8-flash", "gemini-flash-latest", "gemini-3.7-flash", "gemini-3.5-flash", "gemini-flash-lite-latest"]),
        groq_key: g("GROQ_API_KEY").unwrap_or_default(),
        groq_models: list(g("GROQ_MODELS"), &["openai/gpt-oss-120b", "llama-3.3-70b-versatile"]),
        openrouter_key: g("OPENROUTER_API_KEY").unwrap_or_default(),
        openrouter_models: list(g("OPENROUTER_MODELS"), &["meta-llama/llama-3.3-70b-instruct:free"]),
        video_analysis: flag(g("VIDEO_ANALYSIS"), true),
        video_max_seconds: g("VIDEO_MAX_SECONDS").and_then(|v| v.parse().ok()).unwrap_or(900.0),
        keep_media: flag(g("BRAIN_KEEP_MEDIA"), true),
        cookies_file: g("YTDLP_COOKIES_FILE").unwrap_or_default(),
        cookies_browser: g("YTDLP_COOKIES_BROWSER").unwrap_or_default(),
        profile: g("BRAIN_PROFILE").unwrap_or_else(|| DEFAULT_PROFILE.into()),
        relay_url: g("BRAIN_RELAY_URL").unwrap_or_else(|| "https://ntfy.sh".into()),
        digest: flag(g("BRAIN_DIGEST"), true),
        digest_day: g("BRAIN_DIGEST_DAY").and_then(|v| v.parse().ok()).filter(|d: &u32| *d < 7).unwrap_or(0),
        skill_min_relevance: g("SKILL_MIN_RELEVANCE").and_then(|v| v.parse().ok()).unwrap_or(1),
        digest_hour: g("BRAIN_DIGEST_HOUR").and_then(|v| v.parse().ok()).filter(|h: &u32| *h < 24).unwrap_or(10),
        backup: flag(g("BRAIN_BACKUP"), true),
        backup_dir,
        chat_focus: flag(g("BRAIN_CHAT_FOCUS"), true),
        skills_auto: g("BRAIN_SKILLS_AUTO").filter(|v| ["utiles", "toutes", "non"].contains(&v.as_str())).unwrap_or_else(|| "non".into()),
    };
    for d in [s.data_dir.clone(), s.vault_dir.clone(), s.thumbs_dir(), s.videos_dir(), s.work_dir(), s.bin_dir()] {
        let _ = fs::create_dir_all(d);
    }
    s
}

/// Écrit des valeurs dans .env (remplace la ligne existante, même commentée).
pub fn set_env(env_file: &Path, values: &[(&str, String)]) -> std::io::Result<()> {
    let text = fs::read_to_string(env_file).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    for (k, v) in values {
        let new = format!("{k}={v}");
        let prefix = format!("{k}=");
        if let Some(l) = lines.iter_mut().find(|l| l.trim().trim_start_matches('#').trim().starts_with(&prefix)) {
            *l = new;
        } else {
            lines.push(new);
        }
    }
    fs::write(env_file, lines.join("\n") + "\n")
}
