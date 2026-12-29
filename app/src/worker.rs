//! File de traitement : infos → sous-titres → téléchargement → analyse IA (qui transcrit aussi) → rangement.
use crate::ai::Part;
use crate::analysis;
use crate::db::{int, js, opt, real, t, NULL};
use crate::engine::Engine;
use crate::taxonomy::{self, EDIT, TRAVAIL};
use crate::tools;
use crate::util::{mp4_seconds, now, s, short};
use crate::ytdlp;
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub async fn run(e: Arc<Engine>) {
    loop {
        match e.db.next_queued() {
            Some(item) => {
                e.busy.store(true, Ordering::SeqCst);
                process(&e, item).await;
                e.busy.store(false, Ordering::SeqCst);
            }
            None => {
                let _ = tokio::time::timeout(Duration::from_secs(15), e.wake.notified()).await;
            }
        }
    }
}

fn step(e: &Engine, id: &str, text: &str) {
    e.db.update(id, vec![("step", t(text))]);
    eprintln!("[{id}] {text}");
}

pub async fn process(e: &Engine, item: Value) {
    let id = s(&item, "id").to_string();
    let work = e.settings().work_dir().join(&id);
    let _ = tokio::fs::create_dir_all(&work).await;
    if let Err(err) = pipeline(e, &id, &item, &work).await {
        let mut msg = err.to_string();
        let low = msg.to_lowercase();
        if ytdlp::is_gone(&msg) {
            e.db.update(&id, vec![("gone", int(1))]);
            msg = format!("Cette vidéo n'est plus disponible sur la plateforme. ({})", short(&msg, 200));
        } else if low.contains("login") || low.contains("cookies") || low.contains("private") {
            msg.push_str(" Cette vidéo demande d'être connecté : indique un fichier de cookies (YTDLP_COOKIES_FILE dans .env).");
        }
        eprintln!("[{id}] échec : {msg}");
        // Quota atteint ou serveurs saturés : ce n'est pas la faute de la vidéo. Elle reste dans la file et repart toute seule.
        let tries = item["attempts"].as_i64().unwrap_or(1);
        if ai_busy(&msg) && !ytdlp::is_gone(&msg) && tries < 40 {
            let wait = [10.0, 20.0, 40.0][(tries.max(1) as usize - 1) % 3];
            let at = now() + wait * 60.0;
            let when = chrono::DateTime::from_timestamp(at as i64, 0).map(|d| d.with_timezone(&chrono::Local).format("%H h %M").to_string()).unwrap_or_default();
            e.db.update(&id, vec![("status", t("queued")), ("retry_at", real(at)), ("error", NULL), ("step", t(format!("L'IA est saturée, nouvel essai vers {when}")))]);
            let _ = tokio::fs::remove_dir_all(&work).await;
            return;
        }
        e.db.update(&id, vec![("status", t("error")), ("step", NULL), ("error", t(short(&msg, 2000)))]);
    }
    let _ = tokio::fs::remove_dir_all(&work).await;
}

/// L'échec vient-il de l'IA (quota, serveurs saturés) et non de la vidéo ?
fn ai_busy(msg: &str) -> bool {
    let provider = msg.contains("Gemini ") || msg.contains("Groq ") || msg.contains("OpenRouter ") || msg.contains("api.groq.com");
    provider && ["quota", "429", "indisponible", "503", "error sending request", "réponse vide"].iter().any(|k| msg.contains(k))
}

async fn pipeline(e: &Engine, id: &str, item: &Value, work: &Path) -> Result<()> {
    let st = e.settings();
    let url = s(item, "url").to_string();
    step(e, id, "Lecture des infos de la vidéo");
    let info = ytdlp::info(e, &url).await?;
    let vid = info["id"].as_str().unwrap_or("").to_string();
    let extractor = info["extractor_key"].as_str().or(info["extractor"].as_str()).unwrap_or("").to_lowercase();
    let video_key = if vid.is_empty() { None } else { Some(format!("{extractor}:{vid}")) };
    if let Some(k) = &video_key {
        if let Some(other) = e.db.find_video_key(k, id) {
            eprintln!("[{id}] déjà dans le cerveau ({other}) : fusion");
            e.db.merge(id, &other);
            return Ok(());
        }
    }
    let title = info["title"].as_str().or(info["fulltitle"].as_str()).map(String::from);
    let author = info["uploader"].as_str().or(info["channel"].as_str()).or(info["creator"].as_str()).map(String::from);
    let mut duration = info["duration"].as_f64().unwrap_or(0.0);
    let thumb_url = info["thumbnail"].as_str().unwrap_or("").to_string();
    let desc: String = info["description"].as_str().unwrap_or("").chars().take(5000).collect();
    e.db.update(
        id,
        vec![
            ("title", opt(title)),
            ("author", opt(author)),
            ("duration", if duration > 0.0 { real(duration) } else { NULL }),
            ("thumbnail", t(thumb_url.clone())),
            ("upload_date", opt(info["upload_date"].as_str().map(String::from))),
            ("description", t(desc)),
            ("video_key", opt(video_key)),
        ],
    );
    if let Some(name) = ytdlp::save_thumb(e, id, &thumb_url).await {
        e.db.update(id, vec![("thumb", t(name))]);
    }

    let youtube = s(item, "platform") == "YouTube";
    // Durée inconnue (Instagram) : on part du principe que l'IA pourra la regarder, et on mesure sur la copie.
    let mut want_video = st.video_analysis && !st.gemini_key.is_empty() && duration <= st.video_max_seconds && (duration > 0.0 || !youtube);
    let mut transcript: Option<String> = item["transcript"].as_str().filter(|x| !x.trim().is_empty()).map(String::from);
    let mut source = s(item, "transcript_source").to_string();
    if transcript.is_none() {
        step(e, id, "Recherche des sous-titres");
        if let Some((text, src)) = ytdlp::subtitles(e, &url, &info, work).await {
            transcript = Some(text);
            source = src;
        }
    }
    let need_file = st.keep_media || (want_video && !youtube) || transcript.is_none();
    let mut media: Option<PathBuf> = None;
    if need_file {
        let video = st.keep_media || want_video;
        step(e, id, if video { "Téléchargement de la vidéo" } else { "Téléchargement de l'audio" });
        match ytdlp::download(e, &url, work, video).await {
            Ok(p) => media = Some(p),
            Err(err) => {
                if transcript.is_none() && !youtube {
                    return Err(err);
                }
                eprintln!("[{id}] téléchargement impossible ({err}), on continue");
            }
        }
    }
    if duration <= 0.0 {
        if let Some(m) = &media {
            let bytes = tokio::fs::read(m).await.unwrap_or_default();
            match mp4_seconds(&bytes) {
                Some(d) => {
                    duration = d;
                    e.db.update(id, vec![("duration", real(d))]);
                    want_video = want_video && d <= st.video_max_seconds;
                }
                None => want_video = want_video && bytes.len() < 60_000_000, // illisible : seulement si elle est courte
            }
        }
    }

    let fresh = e.db.get(id).unwrap_or_else(|| item.clone());
    let tax = taxonomy::lists(&e.db);
    let system = analysis::system(&st.profile);
    let schema = analysis::schema();
    let mut uploaded: Option<String> = None;
    let part = if youtube && want_video {
        Some(Part::Url(url.clone()))
    } else if want_video {
        match &media {
            Some(m) => {
                step(e, id, "Envoi de la vidéo à l'IA");
                match e.ai.upload(&st.gemini_key, m).await {
                    Ok((name, uri, mime)) => {
                        uploaded = Some(name);
                        Some(Part::File { uri, mime })
                    }
                    Err(err) => {
                        eprintln!("[{id}] envoi impossible : {err}");
                        None
                    }
                }
            }
            None => None,
        }
    } else {
        None
    };
    step(e, id, if part.is_some() { "Analyse par l'IA (vidéo + texte)" } else { "Analyse par l'IA" });
    let want_tr = transcript.is_none();
    let first = if part.is_some() || transcript.is_some() {
        let prompt = analysis::prompt(&fresh, transcript.as_deref().unwrap_or(""), part.is_some(), want_tr && part.is_some(), &tax);
        Some(e.ai.generate(&st, &system, &prompt, Some(&schema), part.as_ref()).await)
    } else {
        None
    };
    let with_video = part.is_some();
    let mut parsed = match first {
        Some(Ok((text, model))) => analysis::parse(&text).map(|a| (a, if with_video { format!("{model} + vidéo") } else { model })).map_err(|err| Some(err)),
        Some(Err(err)) => Err(Some(err)),
        None => Err(None),
    };
    let chosen = s(&fresh, "space").to_string();
    // Les petits modèles rendent parfois la fiche en laissant la transcription vide, ou à peine commencée, surtout
    // sur une vidéo longue. Groq écoute alors la copie, et la fiche est refaite avec le texte complet.
    let missing = match &parsed {
        Ok((a, _)) if want_tr && chosen != EDIT && (!chosen.is_empty() || s(a, "rayon") != EDIT) => {
            let n = s(a, "transcription").trim().chars().count();
            (n < 40 || (duration >= 120.0 && (n as f64) < duration * 4.0)).then_some(n)
        }
        _ => None,
    };
    if let (Some(had), Some(m), false) = (missing, &media, st.groq_key.is_empty()) {
        step(e, id, "Transcription de secours (Groq)");
        match e.ai.transcribe_groq(&st.groq_key, m).await {
            Ok(text) if text.chars().count() >= 40 && text.chars().count() * 2 > had * 3 => {
                if text.chars().count() > 500 {
                    step(e, id, "Fiche refaite avec la transcription");
                    let prompt = analysis::prompt(&fresh, &text, with_video, false, &tax);
                    match e.ai.generate(&st, &system, &prompt, Some(&schema), part.as_ref()).await {
                        Ok((raw, model)) => match analysis::parse(&raw) {
                            Ok(a) => parsed = Ok((a, if with_video { format!("{model} + vidéo") } else { model })),
                            Err(err) => eprintln!("[{id}] deuxième fiche illisible, la première est gardée : {err}"),
                        },
                        Err(err) => eprintln!("[{id}] deuxième fiche impossible, la première est gardée : {err}"),
                    }
                }
                transcript = Some(text);
                source = "Whisper Groq".into();
            }
            Ok(_) => eprintln!("[{id}] rien de plus à transcrire (vidéo sans parole)"),
            Err(err) => eprintln!("[{id}] transcription de secours impossible : {err}"),
        }
    }
    if let Some(name) = &uploaded {
        e.ai.delete_file(&st.gemini_key, name).await;
    }
    let (mut a, model) = match parsed {
        Ok(x) => x,
        // Tu l'as rangée dans tes edits : seule la vidéo compte, pas besoin d'attendre l'IA.
        Err(err) if chosen == EDIT => {
            eprintln!("[{id}] edit gardé sans l'IA ({})", err.map(|x| x.to_string()).unwrap_or_default());
            (analysis::plain_edit(&fresh), String::new())
        }
        Err(first_err) => {
            if let Some(err) = &first_err {
                eprintln!("[{id}] première analyse impossible : {err}");
            }
            if transcript.is_none() {
                let m = media.as_ref().ok_or_else(|| anyhow!("Ni transcription ni vidéo exploitable"))?;
                if st.groq_key.is_empty() {
                    return Err(first_err.unwrap_or_else(|| anyhow!("Pas de transcription : ajoute une clé Groq pour la transcription de secours")));
                }
                step(e, id, "Transcription (Groq)");
                let text = e.ai.transcribe_groq(&st.groq_key, m).await?;
                source = "Whisper Groq".into();
                e.db.update(id, vec![("transcript", t(text.clone())), ("transcript_source", t(source.clone()))]); // gardée si l'analyse doit attendre
                transcript = Some(text);
            }
            step(e, id, "Analyse par l'IA");
            let prompt = analysis::prompt(&fresh, transcript.as_deref().unwrap_or(""), false, false, &tax);
            let (text, model) = e.ai.generate(&st, &system, &prompt, Some(&schema), None).await?;
            (analysis::parse(&text)?, model)
        }
    };
    analysis::settle(&mut a, &chosen);
    let space = s(&a, "rayon").to_string();
    if space == EDIT {
        if let Some(m) = analysis::music(&info) {
            a["musique"] = Value::String(m);
        }
        transcript = None; // des paroles de chanson : rien à lire ni à chercher
        source = String::new();
        // La copie de la vidéo est tout l'intérêt : on la garde même si les copies sont coupées dans les réglages.
        if media.is_none() || youtube {
            step(e, id, "Copie de l'edit en pleine qualité");
            match ytdlp::download_best(e, &url, &work.join("hd")).await {
                Ok(p) => media = Some(p),
                Err(err) => eprintln!("[{id}] pleine qualité impossible : {err}"),
            }
        }
    }
    if transcript.is_none() {
        let tr = s(&a, "transcription").trim().to_string();
        if !tr.is_empty() {
            transcript = Some(tr);
            source = "transcrite par Gemini".into();
        }
    }
    if let Some(obj) = a.as_object_mut() {
        obj.remove("transcription");
    }

    step(e, id, "Rangement");
    let tids = taxonomy::assign(&e.db, id, &a);
    // La boîte à outils est faite pour le travail.
    tools::upsert(&e.db, id, if space == TRAVAIL { &a } else { &Value::Null });
    let category = tids.first().and_then(|t0| taxonomy::topic_name(&e.db, t0));
    let mut fields = vec![
        ("analysis", js(&a)),
        ("analysis_model", t(model)),
        ("category", opt(category)),
        ("tags", js(&a["tags"])),
        ("relevance", int(a["pertinence"].as_i64().unwrap_or(3))),
        ("format", t(s(&a, "format"))),
        ("transcript", opt(transcript)),
        ("transcript_source", t(source)),
        ("status", t("done")),
        ("step", NULL),
        ("error", NULL),
        ("retry_at", NULL),
        ("gone", int(0)),
    ];
    if st.keep_media || space == EDIT {
        if let Some(m) = &media {
            if let Some((name, size)) = keep_copy(&st.videos_dir(), id, m).await {
                fields.push(("media", t(name)));
                fields.push(("media_bytes", int(size)));
            }
        }
    }
    e.db.update(id, fields);
    e.after_done(id);
    eprintln!("[{id}] terminé");
    Ok(())
}

/// Range la vidéo téléchargée dans data/videos. Renvoie (nom du fichier, taille).
pub async fn keep_copy(dir: &Path, id: &str, file: &Path) -> Option<(String, i64)> {
    let ext = file.extension().and_then(|x| x.to_str()).unwrap_or("mp4").to_string();
    let dest = dir.join(format!("{id}.{ext}"));
    if tokio::fs::rename(file, &dest).await.is_err() {
        tokio::fs::copy(file, &dest).await.ok()?;
    }
    let size = tokio::fs::metadata(&dest).await.map(|x| x.len() as i64).unwrap_or(0);
    Some((format!("{id}.{ext}"), size))
}
