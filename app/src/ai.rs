//! IA : Gemini (voit la vidéo et écrit la transcription), puis Groq et OpenRouter en secours.
//! Chaque offre gratuite a ses quotas par modèle : on enchaîne les modèles quand l'un répond « quota dépassé ».
use crate::config::Settings;
use crate::util::{now, short};
use anyhow::{anyhow, bail, Result};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::mpsc;

const BASE: &str = "https://generativelanguage.googleapis.com";
const COOLDOWN: f64 = 600.0;

pub enum Part {
    File { uri: String, mime: String },
    Url(String),
}

enum CallErr {
    Quota(String),
    Busy(String),
    Other(String),
}

pub struct Ai {
    http: reqwest::Client,
    cool: Mutex<HashMap<String, f64>>,
}

pub fn mime_of(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() {
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("m4a") => "audio/mp4",
        Some("mp3") => "audio/mpeg",
        Some("ogg") | Some("opus") => "audio/ogg",
        _ => "video/mp4",
    }
}

fn classify(code: u16, body: &str) -> CallErr {
    let low = body.to_lowercase();
    if code == 429 || low.contains("resource_exhausted") || low.contains("quota") || low.contains("rate limit") {
        CallErr::Quota(format!("quota ({code})"))
    } else if matches!(code, 404 | 500 | 502 | 503 | 504) || low.contains("overloaded") || low.contains("unavailable") {
        CallErr::Busy(format!("indisponible ({code})"))
    } else {
        CallErr::Other(format!("HTTP {code} : {}", short(body, 300)))
    }
}

/// Texte d'une réponse Gemini, sans les « pensées » des modèles qui réfléchissent.
pub fn gemini_text(v: &Value) -> String {
    v["candidates"][0]["content"]["parts"]
        .as_array()
        .map(|ps| {
            ps.iter()
                .filter(|p| !p["thought"].as_bool().unwrap_or(false))
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

impl Default for Ai {
    fn default() -> Self {
        Self::new()
    }
}

impl Ai {
    pub fn new() -> Ai {
        Ai {
            http: reqwest::Client::builder().user_agent("cloud-brain/2").connect_timeout(Duration::from_secs(20)).build().expect("http"),
            cool: Mutex::new(HashMap::new()),
        }
    }

    fn chain(&self, s: &Settings, media: bool) -> Vec<(String, &'static str, String)> {
        let mut out = vec![];
        if !s.gemini_key.is_empty() {
            for m in &s.gemini_models {
                out.push((format!("Gemini {m}"), "gemini", m.clone()));
            }
        }
        if !media {
            if !s.groq_key.is_empty() {
                for m in &s.groq_models {
                    out.push((format!("Groq {m}"), "groq", m.clone()));
                }
            }
            if !s.openrouter_key.is_empty() {
                for m in &s.openrouter_models {
                    out.push((format!("OpenRouter {m}"), "openrouter", m.clone()));
                }
            }
        }
        out
    }

    fn cooling(&self, label: &str) -> bool {
        self.cool.lock().unwrap_or_else(|e| e.into_inner()).get(label).map(|t| *t > now()).unwrap_or(false)
    }

    /// Au moins un modèle Gemini peut-il répondre maintenant ? (sinon tous sont mis de côté pour quelques minutes)
    pub fn gemini_ready(&self, s: &Settings) -> bool {
        !s.gemini_key.is_empty() && s.gemini_models.iter().any(|m| !self.cooling(&format!("Gemini {m}")))
    }

    fn cool_down(&self, label: &str) {
        self.cool.lock().unwrap_or_else(|e| e.into_inner()).insert(label.to_string(), now() + COOLDOWN);
    }

    /// Essaie chaque modèle jusqu'à obtenir une réponse. Renvoie (texte, modèle).
    pub async fn generate(&self, s: &Settings, system: &str, prompt: &str, schema: Option<&Value>, part: Option<&Part>) -> Result<(String, String)> {
        let chain = self.chain(s, part.is_some());
        if chain.is_empty() {
            bail!("Aucune clé d'IA configurée : ajoute une clé Gemini ou Groq dans les réglages");
        }
        let ready: Vec<_> = chain.iter().filter(|c| !self.cooling(&c.0)).cloned().collect();
        let list = if ready.is_empty() { chain } else { ready };
        let mut errors = vec![];
        for (label, provider, model) in list {
            let r = match provider {
                "gemini" => self.gemini(&s.gemini_key, &model, system, prompt, schema, part).await,
                "groq" => self.openai("https://api.groq.com/openai/v1", &s.groq_key, &model, system, prompt, schema).await,
                _ => self.openai("https://openrouter.ai/api/v1", &s.openrouter_key, &model, system, prompt, schema).await,
            };
            match r {
                Ok(text) => return Ok((text, label)),
                Err(CallErr::Quota(m)) | Err(CallErr::Busy(m)) => {
                    self.cool_down(&label);
                    eprintln!("ia: {label} {m}, modèle suivant");
                    errors.push(format!("{label} : {m}"));
                }
                Err(CallErr::Other(m)) => {
                    eprintln!("ia: {label} en échec : {m}");
                    errors.push(format!("{label} : {}", short(&m, 200)));
                }
            }
        }
        bail!("{}", errors.join(" | "))
    }

    async fn gemini(&self, key: &str, model: &str, system: &str, prompt: &str, schema: Option<&Value>, part: Option<&Part>) -> std::result::Result<String, CallErr> {
        let mut parts = vec![];
        match part {
            Some(Part::File { uri, mime }) => parts.push(json!({"fileData": {"mimeType": mime, "fileUri": uri}})),
            Some(Part::Url(u)) => parts.push(json!({"fileData": {"fileUri": u}})),
            None => {}
        }
        parts.push(json!({"text": prompt}));
        let mut cfg = json!({"temperature": 0.3});
        if let Some(sc) = schema {
            cfg["responseMimeType"] = json!("application/json");
            cfg["responseSchema"] = sc.clone();
        }
        if part.is_some() {
            cfg["mediaResolution"] = json!("MEDIA_RESOLUTION_LOW");
        }
        let body = json!({"systemInstruction": {"parts": [{"text": system}]}, "contents": [{"role": "user", "parts": parts}], "generationConfig": cfg});
        let resp = self
            .http
            .post(format!("{BASE}/v1beta/models/{model}:generateContent"))
            .header("x-goog-api-key", key)
            .json(&body)
            .timeout(Duration::from_secs(120)) // un modèle saturé peut laisser attendre sans répondre : on passe au suivant
            .send()
            .await
            .map_err(|e| CallErr::Busy(e.to_string()))?;
        let code = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if !(200..300).contains(&code) {
            return Err(classify(code, &text));
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| CallErr::Other(e.to_string()))?;
        let out = gemini_text(&v);
        if out.trim().is_empty() {
            return Err(CallErr::Busy(format!("réponse vide ({})", short(&text, 160))));
        }
        Ok(out)
    }

    async fn openai(&self, base: &str, key: &str, model: &str, system: &str, prompt: &str, schema: Option<&Value>) -> std::result::Result<String, CallErr> {
        let mut sys = system.to_string();
        let mut body = json!({"model": model, "temperature": 0.3});
        if let Some(sc) = schema {
            sys.push_str("\n\nRéponds UNIQUEMENT avec un objet JSON valide respectant ce schéma :\n");
            sys.push_str(&sc.to_string());
            body["response_format"] = json!({"type": "json_object"});
        }
        let p: String = prompt.chars().take(120_000).collect();
        body["messages"] = json!([{"role": "system", "content": sys}, {"role": "user", "content": p}]);
        let resp = self
            .http
            .post(format!("{base}/chat/completions"))
            .bearer_auth(key)
            .json(&body)
            .timeout(Duration::from_secs(180))
            .send()
            .await
            .map_err(|e| CallErr::Busy(e.to_string()))?;
        let code = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if !(200..300).contains(&code) {
            return Err(classify(code, &text));
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| CallErr::Other(e.to_string()))?;
        let out = v["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string();
        if out.trim().is_empty() {
            return Err(CallErr::Busy("réponse vide".into()));
        }
        Ok(out)
    }

    /// Envoie la vidéo à Gemini et attend qu'il l'ait lue. Renvoie (nom, uri, type).
    pub async fn upload(&self, key: &str, path: &Path) -> Result<(String, String, String)> {
        let bytes = tokio::fs::read(path).await?;
        let mime = mime_of(path);
        let start = self
            .http
            .post(format!("{BASE}/upload/v1beta/files"))
            .header("x-goog-api-key", key)
            .header("X-Goog-Upload-Protocol", "resumable")
            .header("X-Goog-Upload-Command", "start")
            .header("X-Goog-Upload-Header-Content-Length", bytes.len().to_string())
            .header("X-Goog-Upload-Header-Content-Type", mime)
            .json(&json!({"file": {"display_name": "cloud-brain"}}))
            .timeout(Duration::from_secs(60))
            .send()
            .await?;
        if !start.status().is_success() {
            bail!("Envoi de la vidéo à Gemini refusé ({})", start.status());
        }
        let up = start
            .headers()
            .get("x-goog-upload-url")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| anyhow!("Gemini n'a pas donné d'adresse d'envoi"))?
            .to_string();
        let v: Value = self
            .http
            .post(&up)
            .header("X-Goog-Upload-Offset", "0")
            .header("X-Goog-Upload-Command", "upload, finalize")
            .body(bytes)
            .timeout(Duration::from_secs(300))
            .send()
            .await?
            .json()
            .await?;
        let name = v["file"]["name"].as_str().unwrap_or("").to_string();
        let uri = v["file"]["uri"].as_str().unwrap_or("").to_string();
        if name.is_empty() || uri.is_empty() {
            bail!("Gemini n'a pas accepté la vidéo");
        }
        for _ in 0..120 {
            let st: Value = self.http.get(format!("{BASE}/v1beta/{name}")).header("x-goog-api-key", key).timeout(Duration::from_secs(30)).send().await?.json().await?;
            match st["state"].as_str() {
                Some("ACTIVE") => return Ok((name, uri, mime.to_string())),
                Some("FAILED") => bail!("Gemini n'a pas pu lire la vidéo"),
                _ => tokio::time::sleep(Duration::from_secs(2)).await,
            }
        }
        bail!("Gemini : traitement de la vidéo trop long")
    }

    pub async fn delete_file(&self, key: &str, name: &str) {
        let _ = self.http.delete(format!("{BASE}/v1beta/{name}")).header("x-goog-api-key", key).timeout(Duration::from_secs(30)).send().await;
    }

    /// Réponse du chat au fil de l'eau. `contents` suit le format Gemini (role user / model).
    pub async fn stream(&self, s: &Settings, system: &str, contents: &Value, tx: &mpsc::Sender<String>) -> Result<String> {
        if !s.gemini_key.is_empty() {
            for model in &s.gemini_models {
                let label = format!("Gemini {model}");
                if self.cooling(&label) {
                    continue;
                }
                let body = json!({"systemInstruction": {"parts": [{"text": system}]}, "contents": contents, "generationConfig": {"temperature": 0.4}});
                let resp = match self
                    .http
                    .post(format!("{BASE}/v1beta/models/{model}:streamGenerateContent?alt=sse"))
                    .header("x-goog-api-key", &s.gemini_key)
                    .json(&body)
                    .timeout(Duration::from_secs(180))
                    .send()
                    .await
                {
                    Ok(r) => r,
                    Err(_) => continue,
                };
                if !resp.status().is_success() {
                    let code = resp.status().as_u16();
                    let text = resp.text().await.unwrap_or_default();
                    if let CallErr::Quota(_) | CallErr::Busy(_) = classify(code, &text) {
                        self.cool_down(&label);
                    }
                    continue;
                }
                let mut stream = resp.bytes_stream();
                let mut buf: Vec<u8> = vec![];
                let mut sent = false;
                while let Some(chunk) = stream.next().await {
                    let Ok(bytes) = chunk else { break };
                    buf.extend_from_slice(&bytes);
                    while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = buf.drain(..=pos).collect();
                        let line = String::from_utf8_lossy(&line);
                        if let Some(data) = line.trim().strip_prefix("data:") {
                            if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                                let t = gemini_text(&v);
                                if !t.is_empty() {
                                    sent = true;
                                    if tx.send(t).await.is_err() {
                                        return Ok(label);
                                    }
                                }
                            }
                        }
                    }
                }
                if sent {
                    return Ok(label);
                }
            }
        }
        // Secours : réponse d'un coup avec les autres fournisseurs.
        let mut flat = String::new();
        for m in contents.as_array().cloned().unwrap_or_default() {
            let who = if m["role"] == "model" { "Assistant" } else { "Utilisateur" };
            let text: String = m["parts"].as_array().map(|ps| ps.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("")).unwrap_or_default();
            flat.push_str(&format!("{who} : {text}\n\n"));
        }
        let mut s2 = s.clone();
        s2.gemini_key.clear();
        let (text, label) = self.generate(&s2, system, &flat, None, None).await?;
        let _ = tx.send(text).await;
        Ok(label)
    }

    pub async fn transcribe_groq(&self, key: &str, path: &Path) -> Result<String> {
        const MAX: u64 = 24 * 1024 * 1024;
        let mut path = path.to_path_buf();
        let mut name = "video.mp4";
        if tokio::fs::metadata(&path).await?.len() > MAX {
            // Trop lourde pour Groq (25 Mo) : on n'envoie que le son, si ffmpeg est installé sur le PC.
            let audio = path.with_file_name("son.m4a");
            let mut cmd = tokio::process::Command::new("ffmpeg");
            cmd.args(["-y", "-loglevel", "error", "-i"]).arg(&path).args(["-vn", "-ac", "1", "-ar", "16000", "-b:a", "40k"]).arg(&audio).kill_on_drop(true);
            crate::util::quiet(&mut cmd);
            let done = tokio::time::timeout(Duration::from_secs(300), cmd.status()).await;
            let light = tokio::fs::metadata(&audio).await.map(|m| m.len() > 0 && m.len() <= MAX).unwrap_or(false);
            if !matches!(done, Ok(Ok(st)) if st.success()) || !light {
                bail!("Vidéo trop lourde pour la transcription de secours (25 Mo maximum)");
            }
            path = audio;
            name = "son.m4a";
        }
        let bytes = tokio::fs::read(&path).await?;
        let part = reqwest::multipart::Part::bytes(bytes).file_name(name).mime_str(mime_of(&path))?;
        let form = reqwest::multipart::Form::new().text("model", "whisper-large-v3-turbo").part("file", part);
        let v: Value = self
            .http
            .post("https://api.groq.com/openai/v1/audio/transcriptions")
            .bearer_auth(key)
            .multipart(form)
            .timeout(Duration::from_secs(180))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(v["text"].as_str().unwrap_or("").trim().to_string())
    }
}
