use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Identifiant de 12 caractères hexadécimaux, comme ceux de la version Python.
pub fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let seed = format!(
        "{}-{}-{}",
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0),
        N.fetch_add(1, Ordering::Relaxed),
        std::process::id()
    );
    hex::encode(Sha256::digest(seed.as_bytes()))[..12].to_string()
}

/// Jeton secret : 16 caractères tirés du générateur aléatoire du système (80 bits), sans lettre ambiguë (l, o, 0, 1)
/// puisqu'il se recopie sur le téléphone. Il protège l'API et donne le nom du canal du relais.
pub fn new_token() -> String {
    const ABC: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).expect("générateur aléatoire du système");
    raw.iter().map(|b| ABC[(b % 32) as usize] as char).collect()
}

/// Minuscules sans accents, pour comparer et chercher.
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => out.push('a'),
            'ç' => out.push('c'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' | 'í' | 'ì' => out.push('i'),
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => out.push('o'),
            'ù' | 'û' | 'ü' | 'ú' => out.push('u'),
            'ÿ' | 'ý' => out.push('y'),
            'ñ' => out.push('n'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            _ => out.push(c),
        }
    }
    out
}

pub fn words(s: &str) -> Vec<String> {
    norm(s).split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

pub fn slug(s: &str) -> String {
    let w: String = words(s).join("-").chars().take(60).collect();
    let w = w.trim_end_matches('-').to_string();
    if w.is_empty() { "x".to_string() } else { w }
}

pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let t: String = s.chars().take(n).collect();
    format!("{}…", t.trim_end())
}

/// Nom de fichier lisible (accents gardés, caractères interdits retirés).
pub fn file_slug(s: &str, n: usize) -> String {
    let cleaned: String = s.chars().filter(|c| !"<>:\"/\\|?*#^[]".contains(*c) && !c.is_control()).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = collapsed.chars().take(n).collect();
    let t = cut.trim_end_matches([' ', '.']).to_string();
    if t.is_empty() { "note".into() } else { t }
}

pub fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

pub fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[])
}

pub fn strs(v: &Value, k: &str) -> Vec<String> {
    arr(v, k).iter().filter_map(|x| x.as_str()).map(String::from).collect()
}

pub fn local_date(ts: f64) -> String {
    chrono::DateTime::from_timestamp(ts as i64, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

#[cfg(windows)]
pub const NO_WINDOW: u32 = 0x0800_0000;

/// Lance un programme en console sans faire clignoter de fenêtre.
pub fn quiet(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(NO_WINDOW);
    }
}

pub fn quiet_std(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(NO_WINDOW);
    }
}

pub fn is_hex_id(id: &str) -> bool {
    id.len() == 12 && id.chars().all(|c| c.is_ascii_hexdigit())
}
