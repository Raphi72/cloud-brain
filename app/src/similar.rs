//! Vidéos proches : sert aux « vidéos liées », à la carte et à l'alerte « rien de neuf ».
use crate::util::{arr, norm, s};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const STOP: &[&str] = &[
    "les", "des", "une", "dans", "sur", "pour", "par", "avec", "sans", "cet", "cette", "ces", "son", "ses", "leur", "leurs", "que", "qui", "quoi", "dont", "est",
    "sont", "etre", "plus", "moins", "pas", "elle", "tout", "tous", "toute", "toutes", "comme", "mais", "the", "and", "for", "are", "with", "this", "that", "your",
    "you", "from", "utiliser", "permet", "afin", "lors", "via", "entre", "chaque", "faire", "fait", "peut", "aussi", "tres", "bien", "ainsi", "donc", "video", "site", "web",
];
const GENERIC_TOOLS: &[&str] = &["claude", "claude code", "node js", "docker", "spotify", "pinterest", "paypal", "whatsapp", "chatgpt", "google", "github"];

pub type Edge = (String, String, f64, Vec<String>);

pub struct Doc {
    pub id: String,
    pub bag: HashMap<String, f64>,
    pub tools: HashMap<String, String>,
}

fn tool_key(name: &str) -> String {
    let n = norm(name).replace(['-', '.'], " ");
    if n.contains("playwright") { "playwright".into() } else { n.split_whitespace().collect::<Vec<_>>().join(" ") }
}

pub fn doc(item: &Value) -> Doc {
    let a = &item["analysis"];
    let mut bag: HashMap<String, f64> = HashMap::new();
    let mut add = |text: &str, w: f64| {
        for tok in norm(text).split(|c: char| !c.is_ascii_alphanumeric()) {
            if tok.len() > 2 && !STOP.contains(&tok) {
                *bag.entry(tok.to_string()).or_insert(0.0) += w;
            }
        }
    };
    add(s(a, "titre"), 4.0);
    add(&arr(item, "tags").iter().filter_map(|t| t.as_str()).collect::<Vec<_>>().join(" "), 4.0);
    add(s(a, "resume"), 2.0);
    add(&arr(a, "points_cles").iter().filter_map(|t| t.as_str()).collect::<Vec<_>>().join(" "), 1.0);
    for o in arr(a, "outils") {
        add(&format!("{} {}", s(o, "nom"), s(o, "description")), 1.5);
    }
    for x in arr(a, "astuces") {
        add(&format!("{} {}", s(x, "titre"), s(x, "detail")), 1.0);
    }
    let mut tools = HashMap::new();
    for o in arr(a, "outils") {
        let k = tool_key(s(o, "nom"));
        if !k.is_empty() && !GENERIC_TOOLS.contains(&k.as_str()) {
            let shown = if k == "playwright" { "Playwright".to_string() } else { s(o, "nom").to_string() };
            tools.insert(k, shown);
        }
    }
    Doc { id: s(item, "id").to_string(), bag, tools }
}

fn vectors(docs: &[&Doc]) -> Vec<HashMap<String, f64>> {
    let n = docs.len() as f64;
    let mut df: HashMap<&str, f64> = HashMap::new();
    for d in docs {
        for k in d.bag.keys() {
            *df.entry(k.as_str()).or_insert(0.0) += 1.0;
        }
    }
    docs.iter()
        .map(|d| {
            let mut v: HashMap<String, f64> = d.bag.iter().map(|(k, w)| (k.clone(), (1.0 + w.ln()) * ((n + 1.0) / (df[k.as_str()] + 0.5)).ln())).collect();
            let size = v.values().map(|x| x * x).sum::<f64>().sqrt().max(1e-9);
            v.values_mut().for_each(|x| *x /= size);
            v
        })
        .collect()
}

fn dot(a: &HashMap<String, f64>, b: &HashMap<String, f64>) -> f64 {
    let (small, big) = if a.len() < b.len() { (a, b) } else { (b, a) };
    small.iter().map(|(k, x)| x * big.get(k).copied().unwrap_or(0.0)).sum()
}

/// Les 3 liens les plus forts de chaque vidéo (contenu proche, ou même outil cité).
pub fn edges(docs: &[Doc]) -> Vec<Edge> {
    let refs: Vec<&Doc> = docs.iter().collect();
    let vec = vectors(&refs);
    let n = docs.len();
    let mut score: HashMap<(usize, usize), (f64, Vec<String>)> = HashMap::new();
    for i in 0..n {
        for j in 0..i {
            let sim = dot(&vec[i], &vec[j]);
            let mut shared: Vec<String> = docs[i].tools.iter().filter(|(k, _)| docs[j].tools.contains_key(*k)).map(|(_, v)| v.clone()).collect();
            shared.sort();
            score.insert((i, j), (sim + 0.25 * shared.len() as f64, shared));
        }
    }
    let mut keep: HashSet<(usize, usize)> = HashSet::new();
    for i in 0..n {
        let mut near: Vec<(f64, (usize, usize))> = score.iter().filter(|((a, b), _)| *a == i || *b == i).map(|(k, v)| (v.0, *k)).collect();
        near.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        for (sc, k) in near.into_iter().take(3) {
            if sc >= 0.05 {
                keep.insert(k);
            }
        }
    }
    let mut out: Vec<Edge> = keep
        .into_iter()
        .map(|(i, j)| {
            let (sc, shared) = score[&(i, j)].clone();
            (docs[i].id.clone(), docs[j].id.clone(), (sc * 1000.0).round() / 1000.0, shared)
        })
        .collect();
    out.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// La vidéo existante la plus proche (similarité de contenu pure).
pub fn nearest(docs: &[Doc], target: &Doc) -> Option<(String, f64)> {
    let mut refs: Vec<&Doc> = docs.iter().filter(|d| d.id != target.id).collect();
    if refs.is_empty() {
        return None;
    }
    refs.push(target);
    let vec = vectors(&refs);
    let last = vec.len() - 1;
    (0..last)
        .map(|i| (refs[i].id.clone(), dot(&vec[i], &vec[last])))
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
}
