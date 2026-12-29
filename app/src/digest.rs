//! Le rendez-vous de la semaine : deux ou trois choses à tester, tirées de tes vidéos.
use crate::db::Db;
use crate::engine::Engine;
use crate::taxonomy;
use crate::util::{arr, now, s, short};
use chrono::{Datelike, Local, Timelike};
use serde_json::{json, Value};
use std::cmp::Ordering;

fn created(v: &Value) -> f64 {
    v["created_at"].as_f64().unwrap_or(0.0)
}

pub fn compute(db: &Db) -> Value {
    let items: Vec<Value> = db.done_items().into_iter().filter(|i| taxonomy::space(i) != taxonomy::EDIT).collect();
    let n = now();
    let week: Vec<&Value> = items.iter().filter(|i| created(i) > n - 7.0 * 86400.0).collect();
    let mut picks: Vec<&Value> = items.iter().filter(|i| s(i, "mark") == "a_tester").collect();
    picks.sort_by(|a, b| created(a).partial_cmp(&created(b)).unwrap_or(Ordering::Equal));
    let mut rest: Vec<&Value> = items
        .iter()
        .filter(|i| taxonomy::space(i) == taxonomy::TRAVAIL) // les vidéos perso n'y viennent que si tu les marques « À tester »
        .filter(|i| i["mark"].is_null() && created(i) > n - 30.0 * 86400.0)
        .filter(|i| !arr(&i["analysis"], "astuces").is_empty() || !arr(&i["analysis"], "outils").is_empty())
        .collect();
    rest.sort_by(|a, b| {
        let ra = a["relevance"].as_i64().unwrap_or(0);
        let rb = b["relevance"].as_i64().unwrap_or(0);
        rb.cmp(&ra).then(created(b).partial_cmp(&created(a)).unwrap_or(Ordering::Equal))
    });
    picks.extend(rest);
    picks.truncate(3);
    let items_out: Vec<Value> = picks
        .iter()
        .map(|i| {
            let a = &i["analysis"];
            let why = arr(a, "astuces")
                .first()
                .map(|x| s(x, "titre").to_string())
                .or_else(|| arr(a, "outils").first().map(|x| format!("Essayer {}", s(x, "nom"))))
                .unwrap_or_else(|| short(s(a, "resume"), 120));
            json!({"id": s(i, "id"), "title": s(a, "titre"), "why": why, "mark": i["mark"]})
        })
        .collect();
    let repeats: Vec<Value> = week.iter().filter(|i| i["novelty"]["level"] == "same").map(|i| json!({"id": s(i, "id"), "like": i["novelty"]["id"]})).collect();
    json!({"week_count": week.len(), "items": items_out, "repeats": repeats})
}

/// Notification sur le PC, le jour choisi à partir de 10 h (une fois par semaine).
pub fn maybe_notify(e: &Engine) {
    let st = e.settings();
    if !st.digest {
        return;
    }
    let now_l = Local::now();
    if now_l.weekday().num_days_from_sunday() != st.digest_day || now_l.hour() < st.digest_hour {
        return;
    }
    let key = now_l.format("%G-%V").to_string();
    if e.db.meta_get("digest_week").as_deref() == Some(key.as_str()) {
        return;
    }
    e.db.meta_set("digest_week", &key);
    let d = compute(&e.db);
    let items = arr(&d, "items");
    if items.is_empty() {
        return;
    }
    let title = if items.len() > 1 { format!("Ta semaine : {} choses à tester", items.len()) } else { "Ta semaine : 1 chose à tester".to_string() };
    let body = items.iter().map(|x| short(s(x, "title"), 70)).collect::<Vec<_>>().join("\n");
    (e.hooks.notify)(title, body);
}
