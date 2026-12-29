//! Relais de secours via ntfy.sh : quand le téléphone ne peut pas joindre le PC, il y dépose le lien.
//! Même protocole que la version Python : rien à changer sur le téléphone.
use crate::config::Settings;
use crate::engine::Engine;
use crate::{links, toolbox};
use futures_util::StreamExt;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

pub fn topic(token: &str) -> String {
    format!("cb-{}", &hex::encode(Sha256::digest(format!("cloudbrain:{token}").as_bytes()))[..32])
}

fn base(url: &str) -> String {
    url.trim_end_matches('/').to_string()
}

pub async fn run(e: Arc<Engine>) {
    loop {
        let st = e.settings();
        if !st.relay_on() {
            tokio::time::sleep(Duration::from_secs(60)).await;
            continue;
        }
        let state = st.data_dir.join("relay_since.txt");
        let since = std::fs::read_to_string(&state).map(|x| x.trim().to_string()).ok().filter(|x| !x.is_empty()).unwrap_or_else(|| "12h".into());
        let url = format!("{}/{}/json?since={}", base(&st.relay_url), topic(&st.token), since);
        match e.http_relay.get(&url).timeout(Duration::from_secs(95)).send().await {
            Ok(resp) if resp.status().is_success() => {
                let mut stream = resp.bytes_stream();
                let mut buf: Vec<u8> = vec![];
                while let Some(chunk) = stream.next().await {
                    let Ok(bytes) = chunk else { break };
                    buf.extend_from_slice(&bytes);
                    while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = buf.drain(..=pos).collect();
                        let Ok(msg) = serde_json::from_slice::<Value>(&line) else { continue };
                        if msg["event"] != "message" {
                            continue;
                        }
                        handle(&e, &st, &msg).await;
                        if let Some(mid) = msg["id"].as_str() {
                            let _ = std::fs::write(&state, mid);
                        }
                    }
                }
            }
            _ => tokio::time::sleep(Duration::from_secs(5)).await,
        }
    }
}

async fn handle(e: &Arc<Engine>, st: &Settings, msg: &Value) {
    let text = msg["message"].as_str().unwrap_or("").trim().to_string();
    let Some(url) = links::extract(&text) else { return };
    let note = text.replace(&url, "").trim().to_string();
    let note = if note.is_empty() { None } else { Some(note) };
    let real = links::resolve(&e.http_noredirect, &url).await;
    if !links::is_video(&real) {
        // Un site, un dépôt : il rejoint la boîte à outils.
        match toolbox::add_link(&e.db, &url, note, false) {
            Ok((_, created)) => {
                eprintln!("relais : {url} (boîte à outils, {})", if created { "ajouté" } else { "déjà là" });
                if created {
                    toolbox::spawn_classify(e);
                }
            }
            Err(err) => eprintln!("relais : {err}"),
        }
    } else {
        match e.db.create(&url, &links::key(&real), &links::platform(&url), note) {
            Ok((_, created)) => {
                eprintln!("relais : {url} ({})", if created { "ajoutée" } else { "déjà là" });
                e.wake.notify_one();
            }
            Err(err) => eprintln!("relais : {err}"),
        }
    }
    let _ = e
        .http_relay
        .post(format!("{}/{}-ack", base(&st.relay_url), topic(&st.token)))
        .header("Title", "ack")
        .body(text)
        .timeout(Duration::from_secs(15))
        .send()
        .await;
}
