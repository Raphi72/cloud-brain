//! Ce qu'on demande à l'IA pour chaque vidéo, et comment on relit sa réponse.
use crate::taxonomy::{self, TaxLists, EDIT, PERSO, TRAVAIL};
use crate::util::{s, short};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

pub fn system(profile: &str) -> String {
    format!(
        "Tu es l'assistant de veille de l'utilisateur et tu alimentes son « second cerveau ».
Profil de l'utilisateur : {profile}
Tu reçois une vidéo courte ou longue (TikTok, Reels, YouTube…) : ses métadonnées, parfois sa transcription, parfois la vidéo elle-même.
Ta mission : extraire tout ce qui a de la valeur, de façon précise, dense et sans blabla.
Règles :
- Écris en français, même si la vidéo est dans une autre langue. Garde les noms propres, commandes et termes techniques exacts.
- Ne recopie pas la vidéo : synthétise. Pas de phrases creuses du type « la vidéo parle de… ».
- N'invente rien. Si une info n'est pas dans la vidéo, ne l'ajoute pas (sauf l'adresse officielle d'un outil très connu).
- Les commandes, raccourcis, prompts, extraits de code ou réglages doivent être reproduits à l'identique.
- Si la vidéo montre l'écran, décris ce qui est utile (interface, réglages, palette, typographie, mise en page).
- Sois critique : signale le contenu sponsorisé, les astuces dangereuses, obsolètes ou exagérées, et les chiffres invérifiables (nombre d'étoiles GitHub, statistiques).
- Sois exigeant sur la pertinence : la plupart des vidéos méritent 2 ou 3 ; garde 5 pour l'exceptionnel.
- Un outil, c'est un produit précis et nommé qu'on peut utiliser : un logiciel, une librairie, un framework, un service ou un site en ligne, une extension, un plugin, un skill, un serveur MCP. Ce n'est jamais une notion ou une technique (passkey, double authentification, SEO local), une fonctionnalité d'un autre produit, du matériel, une police d'écriture, une personne ou une description vague. Dans le doute, ne le mets pas.
- Pour chaque outil, ne donne son site officiel, son dépôt GitHub ou son paquet npm que si tu en es certain (jamais un lien de recherche), et relève le nombre d'étoiles annoncé s'il est cité.
- Range la vidéo dans les sujets et les idées qui existent déjà autant que possible ; n'en crée un nouveau que s'il manque vraiment.
- Les listes peuvent être vides si la vidéo ne contient rien de tel.

Commence par choisir le « rayon » de la vidéo :
- « travail » : tout ce qui sert à son métier ou à ses projets (développement, design, IA, outils, sécurité, SEO, vente, productivité au travail, matériel). C'est le cas le plus courant ; dans le doute, choisis-le.
- « perso » : développement personnel, des conseils pour lui en tant que personne : confiance en soi, discipline, habitudes, état d'esprit, émotions, relations, amour, sommeil, sport, santé, sens de la vie, motivation.
- « edit » : un montage fait pour être regardé et écouté, porté par la musique (funk, phonk, rap, électro…) : films, séries, anime, sport, voitures, voyages, ambiance. Il n'enseigne rien, et les paroles d'une chanson ne sont pas un conseil. Un tutoriel de montage, lui, est au rayon « travail ».
Une vidéo qui parle face caméra ou donne des conseils n'est jamais un « edit ».

Si le rayon est « perso » :
- Famille « Développement personnel », avec un sujet court et large, comme « Confiance en soi », « Discipline et habitudes », « Relations » ou « État d'esprit ». N'utilise jamais un sujet du travail.
- Ne ramène rien au code, au design ni au métier : « application » dit comment s'en servir dans sa vie de tous les jours, en le tutoyant, et « pertinence » mesure ce que ça lui apporte à lui.
- « outils » et « commandes » restent vides, sauf si la vidéo en montre vraiment.
- Reste critique : signale dans « a_verifier » les conseils simplistes, culpabilisants, ou risqués pour la santé.

Si le rayon est « edit », seule la vidéo compte, pas son texte :
- « titre » : court, ce qu'on voit (personnage, film, sport, voiture…) ; « resume » : une seule phrase sur l'ambiance.
- « tags » : style de musique, univers, ambiance.
- « musique » : titre et artiste, seulement s'ils sont écrits dans la description ou à l'écran. Ne devine jamais un morceau à l'oreille.
- Tout le reste est vide, « transcription » comprise, et « pertinence » vaut 3."
    )
}

fn obj(props: Value) -> Value {
    let required: Vec<String> = props.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    json!({"type": "OBJECT", "properties": props, "required": required})
}

fn txt(d: &str) -> Value {
    json!({"type": "STRING", "description": d})
}

fn list(item: Value, d: &str) -> Value {
    json!({"type": "ARRAY", "items": item, "description": d})
}

pub fn schema() -> Value {
    obj(json!({
        "rayon": {"type": "STRING", "enum": [TRAVAIL, PERSO, EDIT], "description": "travail : utile à son métier ou à ses projets ; perso : développement personnel, conseils pour lui-même ; edit : montage musical à regarder, sans rien à apprendre"},
        "musique": txt("Pour un edit : titre et artiste de la musique s'ils sont écrits dans la description ou à l'écran. Sinon chaîne vide"),
        "titre": txt("Titre clair et informatif, pas le titre accrocheur de la vidéo"),
        "resume": txt("Résumé en 2 à 4 phrases : ce qu'on apprend vraiment"),
        "format": {"type": "STRING", "enum": ["conseils", "outils", "methodes"], "description": "conseils : une liste de conseils ou de règles ; outils : la présentation d'un ou plusieurs outils ; methodes : une méthode pas à pas"},
        "tags": list(json!({"type": "STRING"}), "3 à 8 mots-clés en minuscules"),
        "points_cles": list(json!({"type": "STRING"}), "Les idées importantes, une par élément"),
        "astuces": list(obj(json!({"titre": txt("L'astuce en une phrase courte"), "detail": txt("Comment la mettre en œuvre")})), "Astuces concrètes et actionnables"),
        "outils": list(obj(json!({
            "nom": txt("Nom de l'outil"),
            "type": txt("site web, app, extension, librairie, logiciel, modèle IA, skill, plugin…"),
            "description": txt("À quoi il sert, en une phrase"),
            "url": txt("Site officiel (page d'accueil ou dépôt) si tu le connais avec certitude, jamais un lien de recherche ; sinon chaîne vide"),
            "prix": txt("gratuit, freemium, payant ou inconnu"),
            "depot": txt("Dépôt GitHub au format proprietaire/nom, seulement si tu en es certain, sinon chaîne vide"),
            "paquet": txt("Nom du paquet npm s'il y en a un, sinon chaîne vide"),
            "installation": txt("Commande d'installation exacte si elle est montrée ou certaine, sinon chaîne vide"),
            "etoiles_annoncees": {"type": "INTEGER", "description": "Nombre d'étoiles GitHub annoncé dans la vidéo, 0 si aucun"}
        })), "Outils précis, nommés et utilisables, cités ou montrés : logiciels, librairies, services, sites, extensions, plugins, skills. Jamais une notion, une technique, une fonctionnalité ou du matériel. Vide si aucun"),
        "commandes": list(obj(json!({"langage": txt("bash, powershell, css, python, raccourci clavier, prompt…"), "code": txt("Le code exact"), "explication": txt("À quoi il sert")})), "Commandes, code, raccourcis ou prompts exacts"),
        "visuel": txt("Ce qui est montré à l'écran et utile. Vide si non pertinent"),
        "application": txt("Comment appliquer ça concrètement : dans son travail, ou dans sa vie de tous les jours si le rayon est perso"),
        "niveau": txt("débutant, intermédiaire ou avancé"),
        "pertinence": {"type": "INTEGER", "description": "Valeur réelle pour l'utilisateur (son travail, ou lui-même si le rayon est perso), de 1 à 5. La plupart des vidéos méritent 2 ou 3."},
        "a_verifier": list(json!({"type": "STRING"}), "Affirmations douteuses, sponsorisées, obsolètes ou exagérées. Vide si rien"),
        "sujets": list(json!({"type": "STRING"}), "1 ou 2 sujets, le principal en premier, pris dans la liste fournie si possible"),
        "famille": txt("Famille du sujet principal, prise dans la liste fournie si possible"),
        "idees": list(json!({"type": "STRING"}), "0 à 4 idées de la liste fournie qui s'appliquent vraiment"),
        "nouvelles_idees": list(obj(json!({"nom": txt("Nom court de l'idée"), "definition": txt("Définition en une phrase")})), "Idées précises et réutilisables absentes de la liste. Le plus souvent vide"),
        "transcription": txt("Tout ce qui est dit, mot pour mot, dans la langue d'origine. Chaîne vide si on te dit qu'elle est déjà fournie")
    }))
}

pub fn prompt(item: &Value, transcript: &str, with_video: bool, want_transcript: bool, tax: &TaxLists) -> String {
    let mut out = vec![
        format!("Plateforme : {}", s(item, "platform")),
        format!("Titre d'origine : {}", s(item, "title")),
        format!("Auteur : {}", s(item, "author")),
        format!("Durée : {} s", item["duration"].as_f64().unwrap_or(0.0) as i64),
    ];
    let desc = s(item, "description").trim();
    if !desc.is_empty() {
        out.push(format!("Description : {}", short(desc, 3000)));
    }
    if !s(item, "user_note").is_empty() {
        out.push(format!("Note de l'utilisateur en partageant : {}", s(item, "user_note")));
    }
    if taxonomy::valid_space(s(item, "space")) {
        out.push(format!("Rayon choisi par l'utilisateur : « {} ». C'est son choix, respecte-le.", s(item, "space")));
    }
    out.push(String::new());
    out.push(format!("Familles existantes : {}", tax.families.iter().map(|f| f.1.as_str()).collect::<Vec<_>>().join(", ")));
    out.push("Sujets existants (famille) :".into());
    for (_, name, fam) in &tax.topics {
        out.push(format!("- {name} ({fam})"));
    }
    out.push("Idées existantes (notions qui relient plusieurs vidéos) :".into());
    for (_, name, def) in &tax.ideas {
        out.push(format!("- {name} : {}", short(def, 140)));
    }
    out.push(String::new());
    if with_video {
        out.push("La vidéo est jointe : regarde aussi ce qui est montré à l'écran (texte, code, interfaces).".into());
    }
    if want_transcript {
        out.push("Écris dans « transcription » tout ce qui est dit dans la vidéo, mot pour mot, dans la langue d'origine.".into());
    } else {
        out.push("Laisse « transcription » vide : elle est déjà fournie ci-dessous.".into());
    }
    let t: String = transcript.chars().take(180_000).collect();
    let t = if t.trim().is_empty() { "(aucune transcription fournie)".to_string() } else { t };
    out.push(format!("\nTranscription :\n\"\"\"\n{t}\n\"\"\"\n\nProduis l'analyse au format JSON demandé."));
    out.join("\n")
}

pub fn parse_json(text: &str) -> Result<Value> {
    let t = text.trim();
    let body = match (t.find('{'), t.rfind('}')) {
        (Some(a), Some(b)) if b > a => &t[a..=b],
        _ => t,
    };
    serde_json::from_str(body).map_err(|e| anyhow!("Réponse de l'IA illisible : {e}"))
}

/// Accorde l'analyse à son rayon (celui que tu as choisi l'emporte). Pour un edit, on ne garde que la vidéo :
/// ni points, ni conseils, ni outils, ni transcription.
pub fn settle(a: &mut Value, chosen: &str) {
    let ai = s(a, "rayon").to_string();
    let space = if taxonomy::valid_space(chosen) {
        chosen.to_string()
    } else if ai == TRAVAIL && taxonomy::family_space(s(a, "famille")) == PERSO {
        PERSO.to_string()
    } else if taxonomy::valid_space(&ai) {
        ai
    } else {
        TRAVAIL.to_string()
    };
    a["rayon"] = json!(space);
    if space != EDIT {
        a["musique"] = json!("");
        return;
    }
    for k in ["points_cles", "astuces", "outils", "commandes", "a_verifier", "idees", "nouvelles_idees"] {
        a[k] = json!([]);
    }
    for k in ["visuel", "application", "niveau", "transcription", "format"] {
        a[k] = json!("");
    }
    a["sujets"] = json!([taxonomy::FAM_EDITS]);
    a["famille"] = json!(taxonomy::FAM_EDITS);
    a["pertinence"] = json!(3);
}

/// La fiche d'un edit quand l'IA n'est pas disponible : son titre et ses hashtags suffisent, la vidéo est gardée quand même.
pub fn plain_edit(item: &Value) -> Value {
    let raw = if s(item, "title").trim().is_empty() { "Edit" } else { s(item, "title") };
    let title = raw.split_whitespace().filter(|w| !w.starts_with('#')).collect::<Vec<_>>().join(" ");
    let mut tags: Vec<String> = vec![];
    for w in format!("{} {}", raw, s(item, "description")).split_whitespace().filter(|w| w.starts_with('#') && w.chars().count() > 2) {
        let t = w.trim_matches('#').to_lowercase();
        if !tags.contains(&t) && tags.len() < 8 {
            tags.push(t);
        }
    }
    let mut a = json!({"rayon": EDIT, "titre": if title.is_empty() { "Edit".to_string() } else { short(&title, 90) }, "resume": "", "tags": tags, "musique": ""});
    settle(&mut a, EDIT);
    a
}

/// La musique donnée par la plateforme, sauf les « son original », qui ne disent rien.
pub fn music(info: &Value) -> Option<String> {
    let track = s(info, "track").trim();
    let low = track.to_lowercase();
    if track.is_empty() || ["original sound", "son original", "sonido original", "som original", "originalton", "original audio", "audio original", "suono originale"].iter().any(|k| low.starts_with(k)) {
        return None;
    }
    let artist = info["artists"].as_array().map(|x| x.iter().filter_map(|y| y.as_str()).collect::<Vec<_>>().join(", ")).filter(|x| !x.is_empty()).unwrap_or_else(|| s(info, "artist").to_string());
    Some(if artist.is_empty() { track.to_string() } else { format!("{track} · {artist}") })
}

pub fn parse(text: &str) -> Result<Value> {
    let mut v = parse_json(text)?;
    for k in ["tags", "points_cles", "astuces", "outils", "commandes", "a_verifier", "sujets", "idees", "nouvelles_idees"] {
        if !v[k].is_array() {
            v[k] = json!([]);
        }
    }
    for k in ["titre", "resume", "visuel", "application", "niveau", "famille", "transcription", "format", "rayon", "musique"] {
        if !v[k].is_string() {
            v[k] = json!("");
        }
    }
    let mut tags: Vec<String> = v["tags"]
        .as_array()
        .map(|a| a.iter().filter_map(|t| t.as_str()).map(|t| t.trim().trim_start_matches('#').to_lowercase()).filter(|t| !t.is_empty()).collect())
        .unwrap_or_default();
    tags.sort();
    tags.dedup();
    tags.truncate(10);
    v["tags"] = json!(tags);
    let p = v["pertinence"].as_i64().unwrap_or(3).clamp(1, 5);
    v["pertinence"] = json!(p);
    let f = match s(&v, "format") {
        "outils" => "outils",
        "methode" | "methodes" => "methodes",
        _ => "conseils",
    };
    v["format"] = json!(f);
    if v["titre"].as_str().unwrap_or("").trim().is_empty() {
        return Err(anyhow!("Réponse de l'IA incomplète (pas de titre)"));
    }
    Ok(v)
}
