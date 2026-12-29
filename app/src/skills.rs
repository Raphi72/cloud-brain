//! Chaque vidéo devient un skill Claude (SKILL.md, format Agent Skills), complet : méthode, commandes exactes,
//! pièges. Même recette que la première version, créé juste après l'analyse pour ne pas la ralentir.
use crate::config::Settings;
use crate::db::{t, NULL};
use crate::engine::Engine;
use crate::taxonomy;
use crate::util::{s, short};
use anyhow::{anyhow, bail, Result};
use regex::{NoExpand, Regex};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

pub const STEP: &str = "Création du skill Claude";

const SYSTEM: &str = r#"Tu es un expert de la création de skills pour Claude (format Agent Skills : un dossier contenant un SKILL.md).
Tu transformes le savoir-faire extrait d'une vidéo en un skill réutilisable que Claude pourra appliquer pour aider l'utilisateur dans son travail.
Profil de l'utilisateur : {profile}

# Format exact du fichier
---
name: nom-en-kebab-case
description: ce que fait le skill et quand l'utiliser, en une ligne, sans chevrons
---

# Titre

Puis le corps, en Markdown.

# Règles d'écriture (issues du guide officiel skill-creator)
- name : identifiant court en anglais, kebab-case, minuscules, 64 caractères max, qui décrit la compétence (pas la vidéo). Ex : "docker-containerize-app", "windows-debloat", "figma-auto-layout".
- description : c'est LE mécanisme de déclenchement : Claude décide d'utiliser le skill uniquement à partir de name + description.
  Mets-y ce que fait le skill ET les contextes précis où l'utiliser (formulations que l'utilisateur pourrait employer, outils, mots-clés).
  Claude a tendance à sous-utiliser les skills : rends la description un peu insistante (« Utilise ce skill dès que l'utilisateur parle de X, Y ou Z, même s'il ne demande pas explicitement… »).
  Toute l'info « quand l'utiliser » va dans la description, pas dans le corps. Une seule ligne, 1024 caractères max (les apostrophes sont permises).
- Corps : écris à l'impératif, comme des instructions à Claude. Explique le POURQUOI de chaque étape plutôt que des MUST/JAMAIS en majuscules : un modèle qui comprend la raison s'adapte mieux aux cas imprévus.
- Sois TRÈS détaillé : le skill contient tout le savoir-faire de la vidéo, pas un résumé. Chaque conseil, étape, chiffre, nom d'outil, réglage, exemple et mise en garde qui y figure doit s'y retrouver.
- Reprends INTÉGRALEMENT chaque énumération de la vidéo : si elle donne 10 conseils, 20 clichés ou 5 étapes, le skill les contient tous, numérotés dans le même ordre, chacun avec son explication et son exemple. Ne fusionne pas deux éléments, n'en saute aucun, ne remplace jamais une liste par une phrase de synthèse. Si la vidéo annonce un nombre d'éléments, vérifie que ton skill en a autant.
- Généralise sans rien perdre : le skill doit servir dans des centaines de situations, pas seulement celle de la vidéo. Ne raconte pas la vidéo (« dans la vidéo, il… ») : transforme-la en méthode, en gardant chacun de ses détails.
- Reprends à l'identique les commandes, raccourcis, réglages, prompts et extraits de code utiles, dans des blocs de code.
- Structure conseillée (adapte selon le contenu) : contexte en 2-3 phrases → méthode / étapes → les listes de la vidéo, complètes → exemples (Entrée/Sortie si pertinent) → pièges et vérifications → source.
- Longueur : autant qu'il faut pour être complet (souvent 100 à 300 lignes), jamais plus de 500. Ne retire que le bavardage (introduction, autopromotion, appels à s'abonner), jamais un élément utile.
- Principe de non-surprise : aucun contenu malveillant. Les astuces risquées (registre, désactivation de sécurité, scripts trouvés en ligne) sont présentées avec leurs risques et une sauvegarde préalable, jamais comme une évidence.
- Ce qui est douteux, sponsorisé ou à vérifier va dans une section « Points de vigilance ».
- Termine par une section « Source » avec le lien de la vidéo.
- Écris le corps en français.

Réponds UNIQUEMENT avec le contenu du fichier SKILL.md, en commençant par la ligne ---, sans bloc de code autour."#;

fn prompt(e: &Engine, item: &Value) -> String {
    let a = &item["analysis"];
    let title = if s(a, "titre").is_empty() { s(item, "title") } else { s(a, "titre") };
    let names = taxonomy::names(&e.db, item);
    let mut lines = vec![
        format!("Vidéo : {title} ({}, {})", s(item, "platform"), s(item, "author")),
        format!("Lien : {}", s(item, "url")),
        format!("Sujets : {}", names.topics.join(", ")),
    ];
    if !s(item, "user_note").trim().is_empty() {
        lines.push(format!("Pourquoi l'utilisateur l'a gardée : {}", s(item, "user_note").trim()));
    }
    lines.push(format!("\nAnalyse déjà faite :\n{}", serde_json::to_string_pretty(a).unwrap_or_default()));
    let tr: String = s(item, "transcript").chars().take(60_000).collect();
    if !tr.trim().is_empty() {
        lines.push(format!("\nTranscription (pour les détails précis) :\n\"\"\"\n{tr}\n\"\"\""));
    }
    lines.push("\nÉcris maintenant le SKILL.md.".into());
    lines.join("\n")
}

fn kebab(v: &str) -> String {
    let low = crate::util::norm(v); // « clichés » donne « cliches », pas « clich-s »
    let k = Regex::new(r"[^a-z0-9]+").expect("re").replace_all(&low, "-").trim_matches('-').to_string();
    let k: String = k.chars().take(64).collect();
    let k = k.trim_matches('-').to_string();
    if k.is_empty() { "skill".into() } else { k }
}

/// L'IA recopie parfois la consigne du modèle (« <ce que fait le skill…> ») au début de la description.
fn no_hint(desc: &str) -> String {
    Regex::new(r"<[^<>\n]{3,160}>\s*").expect("re").replace_all(desc, "").trim().to_string()
}

/// Les skills déjà enregistrés avec ce bout de consigne sont nettoyés : base, fichier, et copie de Claude Code.
fn clean_hints(e: &Engine) {
    let st = e.settings();
    for item in e.db.items("WHERE status='done' AND skill LIKE '%<ce que fait%'", vec![]) {
        // Seulement la consigne : le reste de l'en-tête, déjà échappé, ne bouge pas.
        let md = Regex::new(r#"(?m)^(description:\s*"?)\s*<[^<>\n]{3,160}>\s*"#).expect("re").replace(s(&item, "skill"), "${1}").to_string();
        let name = s(&item, "skill_name");
        if !valid(name) || md.contains("<ce que fait") {
            continue;
        }
        let file = st.skills_dir.join(name).join("SKILL.md");
        if file.exists() && fs::write(&file, &md).is_err() {
            continue;
        }
        let auto = auto_installed(&item);
        e.db.update(s(&item, "id"), vec![("skill", t(md))]);
        if let Some(fresh) = e.db.get(s(&item, "id")).filter(installed) {
            if let Ok(dest) = install(&fresh) {
                if auto {
                    let _ = fs::write(dest.join(AUTO), "Installé tout seul par Cloud Brain (Réglages, Claude).");
                }
            }
        }
        eprintln!("skill {name} : consigne retirée de la description");
    }
}

/// Nettoie la réponse de l'IA et réécrit un en-tête propre. Renvoie (fichier, nom, description).
fn clean(text: &str) -> Result<(String, String, String)> {
    let t0 = Regex::new(r"^```(?:markdown|md|yaml)?\s*\n").expect("re").replace(text.trim(), "").to_string();
    let t0 = Regex::new(r"\n```\s*$").expect("re").replace(&t0, "").trim().to_string();
    let start = t0.find("---").ok_or_else(|| anyhow!("Pas d'en-tête dans le skill généré"))?;
    let t1 = &t0[start..];
    let c = Regex::new(r"(?s)^---\s*\n(.*?)\n---\s*\n?(.*)$").expect("re").captures(t1).ok_or_else(|| anyhow!("En-tête du skill mal formé"))?;
    let (fm, body) = (c.get(1).map_or("", |m| m.as_str()), c.get(2).map_or("", |m| m.as_str()).trim());
    let name = Regex::new(r"(?m)^name:\s*(.+)$").expect("re").captures(fm).map(|m| m[1].trim().trim_matches(['"', '\'']).to_string());
    let desc = Regex::new(r"(?m)^description:\s*(.+(?:\n[ \t]+.+)*)").expect("re").captures(fm).map(|m| m[1].split_whitespace().collect::<Vec<_>>().join(" "));
    let (Some(name), Some(desc)) = (name, desc) else { bail!("Nom ou description du skill manquant") };
    let name = kebab(&name);
    let desc = no_hint(&desc);
    let description: String = desc.trim().trim_matches(['"', '\'']).trim().chars().take(1024).collect();
    let safe = description.replace('\\', "\\\\").replace('"', "\\\"");
    Ok((format!("---\nname: {name}\ndescription: \"{safe}\"\n---\n\n{body}\n"), name, description))
}

/// Un autre skill (d'une autre vidéo, ou écrit à la main) n'est jamais écrasé : on prend un nom libre.
fn unique_name(st: &Settings, name: &str, id: &str) -> String {
    let mut cand = name.to_string();
    let mut n = 2;
    loop {
        let dir = st.skills_dir.join(&cand);
        let mine = fs::read_to_string(dir.join(".brain_id")).map(|x| x.trim() == id).unwrap_or(false);
        if !dir.exists() || mine {
            return cand;
        }
        cand = format!("{name}-{n}");
        n += 1;
    }
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.len() <= 80 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Dossier des skills de Claude Code.
pub fn claude_dir() -> Option<PathBuf> {
    std::env::var("USERPROFILE").ok().filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".claude").join("skills"))
}

/// Installé dans Claude Code par Cloud Brain (repéré par son fichier .brain_id) ?
pub fn installed(item: &Value) -> bool {
    let name = s(item, "skill_name");
    valid(name) && claude_dir().map(|d| fs::read_to_string(d.join(name).join(".brain_id")).map(|x| x.trim() == s(item, "id")).unwrap_or(false)).unwrap_or(false)
}

/// Copie le skill dans Claude Code. Refuse d'écraser un skill du même nom qui ne vient pas de Cloud Brain.
pub fn install(item: &Value) -> Result<PathBuf> {
    let (name, md, id) = (s(item, "skill_name"), s(item, "skill"), s(item, "id"));
    if !valid(name) || md.is_empty() {
        bail!("Pas de skill pour cette vidéo");
    }
    let dest = claude_dir().ok_or_else(|| anyhow!("Dossier de Claude Code introuvable"))?.join(name);
    let marker = dest.join(".brain_id");
    if dest.join("SKILL.md").exists() && fs::read_to_string(&marker).map(|x| x.trim() != id).unwrap_or(true) {
        bail!("Claude Code a déjà un autre skill nommé « {name} » : il n'a pas été remplacé");
    }
    fs::create_dir_all(&dest)?;
    fs::write(dest.join("SKILL.md"), md)?;
    fs::write(marker, id)?;
    Ok(dest)
}

/// Retire de Claude Code un skill installé par Cloud Brain (et lui seul).
pub fn uninstall(item: &Value) {
    if !installed(item) {
        return;
    }
    if let Some(dest) = claude_dir().map(|d| d.join(s(item, "skill_name"))) {
        let _ = fs::remove_file(dest.join("SKILL.md"));
        let _ = fs::remove_file(dest.join(".brain_id"));
        let _ = fs::remove_file(dest.join(AUTO));
        let _ = fs::remove_dir(&dest);
    }
}

/* ------------------------------------------------ installation automatique dans Claude Code */

/// Marque d'un skill installé tout seul (ceux que tu installes toi-même n'en ont pas, et ne bougent jamais).
const AUTO: &str = ".brain_auto";

/// Le skill de cette vidéo mérite-t-il d'être dans Claude Code ? « utiles » : marquée « À tester » ou « Testé »,
/// ou notée 5/5 par l'IA ; « toutes » : toutes sauf « Pas pour moi » ; « non » : aucune.
pub fn worth(st: &Settings, item: &Value) -> bool {
    if taxonomy::space(item) != taxonomy::TRAVAIL {
        return false; // Claude Code sert au travail : le perso et les edits n'y vont pas tout seuls
    }
    let mark = s(item, "mark");
    match st.skills_auto.as_str() {
        "toutes" => mark != "pas_pour_moi",
        "utiles" => mark == "a_tester" || mark == "teste" || (mark != "pas_pour_moi" && item["relevance"].as_i64().unwrap_or(0) >= 5),
        _ => false,
    }
}

fn auto_installed(item: &Value) -> bool {
    claude_dir().map(|d| d.join(s(item, "skill_name")).join(AUTO).exists()).unwrap_or(false)
}

/// Accorde Claude Code au réglage pour une vidéo : installe son skill s'il le mérite, retire ceux installés tout seuls
/// qui ne le méritent plus.
pub fn auto_sync(st: &Settings, item: &Value) {
    if s(item, "skill").is_empty() || !valid(s(item, "skill_name")) {
        return;
    }
    if worth(st, item) {
        if !installed(item) {
            if let Ok(dest) = install(item) {
                let _ = fs::write(dest.join(AUTO), "Installé tout seul par Cloud Brain (Réglages, Claude).");
            }
        }
    } else if installed(item) && auto_installed(item) {
        uninstall(item);
    }
}

/// Toutes les vidéos d'un coup : au démarrage, ou quand tu changes le réglage.
pub fn auto_all(e: &Engine) {
    let st = e.settings();
    for item in e.db.done_items() {
        auto_sync(&st, &item);
    }
}

/// Combien de skills de tes vidéos sont dans Claude Code.
pub fn installed_count(e: &Engine) -> usize {
    e.db.done_items().iter().filter(|i| installed(i)).count()
}

/// Un skill se fait avec Gemini : les modèles de secours inventent des étapes et des chiffres.
/// Sans clé Gemini, on fait avec ce qu'il y a.
fn writers(st: &Settings) -> Settings {
    let mut w = st.clone();
    if !w.gemini_key.is_empty() {
        w.groq_key.clear();
        w.openrouter_key.clear();
    }
    w
}

async fn generate(e: &Engine, id: &str) -> Result<()> {
    let st = e.settings();
    let item = e.db.get(id).ok_or_else(|| anyhow!("Vidéo introuvable"))?;
    let system = SYSTEM.replace("{profile}", &st.profile);
    let (text, model) = e.ai.generate(&writers(&st), &system, &prompt(e, &item), None, None).await?;
    let (md, name, _) = clean(&text)?;
    let name = unique_name(&st, &name, id);
    let md = Regex::new(r"(?m)^name: .*$").expect("re").replace(&md, NoExpand(&format!("name: {name}"))).to_string();
    let was_installed = installed(&item);
    let was_auto = was_installed && auto_installed(&item);
    let old = s(&item, "skill_name").to_string();
    if valid(&old) && old != name {
        if was_installed {
            uninstall(&item);
        }
        let dir = st.skills_dir.join(&old);
        if fs::read_to_string(dir.join(".brain_id")).map(|x| x.trim() == id).unwrap_or(false) {
            let _ = fs::remove_dir_all(dir);
        }
    }
    let dir = st.skills_dir.join(&name);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("SKILL.md"), &md)?;
    fs::write(dir.join(".brain_id"), id)?;
    e.db.update(id, vec![("skill", t(md)), ("skill_name", t(name)), ("skill_model", t(model)), ("skill_error", NULL), ("step", NULL)]);
    if let Some(fresh) = e.db.get(id) {
        if was_installed {
            // déjà dans Claude Code : la copie suit
            if let Ok(dest) = install(&fresh) {
                if was_auto {
                    let _ = fs::write(dest.join(AUTO), "Installé tout seul par Cloud Brain (Réglages, Claude).");
                }
            }
        }
        auto_sync(&st, &fresh); // un nouveau skill utile entre tout seul dans Claude Code
    }
    Ok(())
}

/// Crée (ou recrée) le skill d'une vidéo analysée.
pub async fn make(e: &Engine, id: &str) {
    e.db.update(id, vec![("step", t(STEP)), ("skill_error", NULL)]);
    if let Err(err) = generate(e, id).await {
        eprintln!("[{id}] skill impossible : {err}");
        let st = e.settings();
        if !st.gemini_key.is_empty() && !e.ai.gemini_ready(&st) {
            // Gemini est saturé : le skill reste à faire, il se crée tout seul dès qu'il répond à nouveau.
            e.db.update(id, vec![("step", NULL), ("skill_error", NULL)]);
            return;
        }
        e.db.update(id, vec![("step", NULL), ("skill_error", t(format!("Création du skill impossible : {}", short(&err.to_string(), 300))))]);
    } else {
        eprintln!("[{id}] skill créé");
    }
}

/// Tâche de fond : la prochaine vidéo analysée qui n'a pas encore de skill.
pub async fn next_missing(e: &Engine) {
    let st = e.settings();
    if !st.gemini_key.is_empty() && !e.ai.gemini_ready(&st) {
        return;
    }
    let min = st.skill_min_relevance;
    let Some(item) = e.db.items("WHERE status='done' AND COALESCE(skill,'')='' AND skill_error IS NULL AND step IS NULL ORDER BY created_at DESC LIMIT 1", vec![]).into_iter().next() else {
        return;
    };
    let id = s(&item, "id").to_string();
    let space = taxonomy::space(&item);
    if space != taxonomy::TRAVAIL {
        let why = if space == taxonomy::EDIT { "Un edit n'a pas de skill." } else { "Vidéo perso : pas de skill automatique. Le bouton « Créer le skill » en fait un quand même." };
        e.db.update(&id, vec![("skill_error", t(why))]);
        return;
    }
    if item["relevance"].as_i64().unwrap_or(5) < min {
        e.db.update(&id, vec![("skill_error", t("Vidéo jugée peu utile : pas de skill automatique. Le bouton « Créer le skill » en fait un quand même."))]);
        return;
    }
    make(e, &id).await;
}

/// Au démarrage : une création interrompue (app fermée) est reprise, une création ratée (quota) retentée.
pub fn reset(e: &Engine) {
    let _ = e.db.c().execute("UPDATE items SET step=NULL WHERE status='done' AND step IS NOT NULL", []);
    retry_failed(e);
    clean_hints(e);
}

/// Les skills ratés (quota atteint, clé manquante) repartent dans la file.
pub fn retry_failed(e: &Engine) {
    let _ = e.db.c().execute("UPDATE items SET skill_error=NULL WHERE COALESCE(skill,'')='' AND skill_error LIKE 'Création du skill impossible%'", []);
}
