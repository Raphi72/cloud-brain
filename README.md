# Cloud Brain : ton second cerveau vidéo

Tu vois une vidéo utile (TikTok, Reels, YouTube, X…), tu appuies sur **Partager → Cloud Brain**.
Ton PC la récupère et la fait analyser par une IA qui regarde la vidéo elle-même. Elle est ensuite
rangée dans un sujet, reliée aux idées qu'elle partage avec tes autres vidéos, et transformée en skill
pour Claude. Cloud Brain tient aussi ta **boîte à outils** dev & design : tes sites favoris, plus chaque
outil dont parle une vidéo. Le téléphone ne sert que de passerelle : tout se consulte sur le PC.

Android a son app ; sur iPhone, un raccourci fait le même travail ([tuto iPhone](docs/iphone.md)).

Le dépôt ne contient que le code. Ta bibliothèque et ta boîte à outils démarrent vides et restent sur ton PC.

## Installation

Il faut Windows 10 ou 11 et [Rust](https://rustup.rs) (avec les outils de compilation C++ de Visual Studio).
Pour l'app Android : le SDK Android et un JDK 17 ou plus récent. Pour un iPhone, rien de plus.

**1. Compiler le programme Windows** (dans PowerShell)

```powershell
cd app
cargo build --release
cd ..
New-Item -ItemType Directory -Force bin
Copy-Item app\target\release\CloudBrain.exe, app\target\release\cloudbrain-mcp.exe bin\
```

**2. L'installer** : double-clic sur `Installer Cloud Brain.cmd` (raccourcis Bureau et menu Démarrer), puis lance
**Cloud Brain**. Au premier lancement, autorise-le sur les réseaux privés quand Windows le demande.
yt-dlp se télécharge tout seul depuis sa page officielle.

**3. Donner une clé d'IA** : Réglages → colle une clé Gemini gratuite
([aistudio.google.com/apikey](https://aistudio.google.com/apikey)).

**4. Relier le téléphone**

- **Android** : compile l'app avec Android Studio, ou avec les commandes ci-dessous (la variable `ANDROID_HOME` doit
  indiquer ton SDK Android), puis installe `android\app\build\outputs\apk\debug\app-debug.apk` et
  [relie-la au PC](#relier-lapp-android-au-pc).

  ```powershell
  cd android
  .\gradlew.bat assembleDebug
  ```

- **iPhone** : suis le [tuto iPhone](docs/iphone.md), sans rien compiler.

**5. Brancher Claude** (facultatif) : Réglages → Claude → « Brancher », pour Claude Code comme pour l'app Claude.
Voir [Le serveur MCP pour Claude Code](#le-serveur-mcp-pour-claude-code).

## Comment ça marche

```
Téléphone ── Partager ──► app Android ──(Tailscale ou Wi-Fi)──► PC : CloudBrain.exe
   │  PC injoignable ? le lien passe par un relais (ntfy)       │
   │  et le PC le récupère dès que Cloud Brain y est ouvert     ├─ yt-dlp : la vidéo, sa miniature, ses sous-titres
   │                                                            ├─ Gemini regarde la vidéo et écrit la transcription
   └─ l'app garde la liste des liens envoyés et leur état       │   (secours : Groq, puis OpenRouter)
                                                                └─ SQLite + notes Obsidian (data/vault) + skills
```

- **Bibliothèque** : familles et sujets en haut, une rangée par sujet, recherche qui tolère les fautes.
  Chaque sujet a sa synthèse (à retenir, à faire, à vérifier), réécrite quand une vidéo le rejoint.
- **Trois rayons**, que l'IA choisit et que tu peux changer dans la fiche d'une vidéo : **Travail** ;
  **Perso** (des conseils pour toi, sans skill automatique ni boîte à outils) ; **Edit** (la vidéo en grand et sa
  musique, sans fiche, absente de la carte et du chat, toujours gardée en copie).
- **Chat** : une vraie conversation avec tes vidéos. La réponse s'écrit en direct et cite chaque vidéo utilisée.
- **Outils** : ta boîte à outils, rangée par catégorie. Ajoute tes sites avec « Ajouter » ou en les partageant depuis
  le téléphone ; chaque outil dont parle une vidéo la rejoint s'il est vérifié (un vrai produit nommé, dont le site
  officiel existe). Les recalés restent visibles, avec la raison. « Décris ce que tu veux faire » : l'IA choisit dans
  ta boîte et dit pourquoi.
- **Carte**, façon graphe d'Obsidian, en 2D ou en 3D : tes vidéos, les idées qui les relient, leurs sujets et tes outils.
- **Skills Claude** : chaque vidéo devient un skill complet, à copier dans Claude ou à installer dans Claude Code.
- **Serveur MCP** : Claude Code et l'app Claude consultent tes vidéos et ta boîte à outils
  ([détails](#le-serveur-mcp-pour-claude-code)).
- **Sauvegarde automatique** quotidienne, sur un autre disque quand il y en a un (dossier modifiable dans les réglages).
- **Quotas gratuits** : quand l'IA est saturée, la vidéo reste dans la file et repart toute seule. Avec une clé Gemini,
  les skills ne sont écrits que par lui : ils l'attendent, car les modèles de secours inventent des détails.
- **Instagram** demande souvent d'être connecté : exporte tes cookies (extension « Get cookies.txt LOCALLY »)
  et mets le chemin dans `YTDLP_COOKIES_FILE` (fichier `.env`).

Tous les réglages sont décrits dans [.env.example](.env.example).

## Du téléphone au PC

Sur le téléphone, Cloud Brain apparaît dans le menu **Partager** de TikTok, Instagram, YouTube ou du navigateur. Tu le
touches et c'est fini : le téléphone n'envoie que le **lien**. C'est le PC qui télécharge la vidéo et la fait analyser.

### Le trajet d'un lien

1. **Il est gardé.** L'app Android écrit le lien sur le téléphone avant tout envoi : même si le système la ferme juste
   après, rien n'est perdu.
2. **Il part directement au PC**, si le téléphone le joint.
3. **Sinon, il passe par le relais** : un canal de [ntfy.sh](https://ntfy.sh) que ton PC écoute quand Cloud Brain est
   ouvert. Le nom du canal est calculé à partir de ton jeton, des deux côtés : il n'y a rien à créer ni à régler.
4. **Le PC accuse réception**, et le lien sort de la file. Sans réponse, l'app réessaie toute seule, même fermée ou après un
   redémarrage du téléphone.

Le relais garde un lien 12 heures. Si le PC reste éteint plus longtemps, l'app Android le dépose à nouveau ; le raccourci
iPhone, lui, ne le fait pas.

### Quelle connexion, selon l'endroit

| Où tu es | Par où passe le lien | Ce qu'il faut |
|---|---|---|
| Même Wi-Fi que le PC | Direct | L'adresse du PC et le jeton |
| Ailleurs, avec [Tailscale](https://tailscale.com) sur le PC et le téléphone | Direct, chiffré par Tailscale | L'adresse Tailscale du PC et le jeton |
| Ailleurs, sans Tailscale | Relais | Le jeton suffit |
| PC éteint ou Cloud Brain fermé | Relais, récupéré à l'ouverture | Le jeton suffit |

Tailscale est donc facultatif. L'adresse Wi-Fi du PC peut changer avec le temps ; celle de Tailscale reste la même.

### Relier l'app Android au PC

1. Sur le PC : **Réglages → Ton téléphone** affiche l'adresse et le jeton.
2. Sur le téléphone, dans l'app Cloud Brain : ouvre **Relier à mon PC** et recopie-les.
3. Touche **Tester**, puis **Enregistrer**. « PC injoignable directement » n'est pas bloquant : tes liens passeront par le
   relais.

L'app liste tes liens envoyés, avec leur état :

| État | Ce que ça veut dire |
|---|---|
| Sur le PC | Arrivé directement |
| Reçu par le PC | Arrivé par le relais |
| Déjà sur le PC | Tu l'avais déjà partagé |
| Au relais | Le PC le récupère dès que Cloud Brain y est ouvert |
| En attente | Pas encore parti : l'app réessaie toute seule |
| Refusé | Aucun lien dans ce que tu as partagé |

### Et sur iPhone

Il n'y a pas d'app, mais un raccourci de l'app Raccourcis envoie le lien par le même relais. Le
[tuto iPhone](docs/iphone.md) le crée pas à pas, et dit ce qu'il ne fait pas par rapport à Android.

## Le serveur MCP pour Claude Code

`cloudbrain-mcp.exe` donne à Claude Code un accès à ta bibliothèque et à ta boîte à outils pendant que tu travailles.
Le bouton « Brancher » des réglages l'installe. Pour le faire à la main, depuis le dossier du projet, dans PowerShell :

```powershell
claude mcp add --scope user cloud-brain "$PWD\bin\cloudbrain-mcp.exe"
```

Redémarre Claude Code, puis vérifie avec `claude mcp get cloud-brain`. Pour le retirer :
`claude mcp remove cloud-brain -s user`.

| Outil | Ce qu'il fait |
|---|---|
| `sujets` | Liste tes sujets, avec un résumé de chacun |
| `sujet` | Lit la synthèse d'un sujet : à retenir, à faire, à vérifier |
| `chercher` | Cherche dans tes vidéos par mots-clés |
| `fiche` | Lit la fiche complète d'une vidéo |
| `outils` | Parcourt ta boîte à outils, par catégorie, besoin ou sujet |
| `ajouter` | Enregistre une vidéo ou un site |
| `marquer` | Change le statut d'une vidéo : à tester, testé, pas pour moi |
| `noter` | Ajoute une note datée à une vidéo ou à un outil |

Les cinq premiers lisent directement la base et marchent même quand Cloud Brain est fermé. Les trois derniers écrivent :
Claude a pour consigne de ne s'en servir que si tu le demandes, et Cloud Brain doit être ouvert. Aucun n'efface quoi que
ce soit. Exemples : « cherche dans mon cerveau ce que j'ai sur les animations au scroll », « ajoute ce lien à Cloud Brain ».

## Sécurité et vie privée

- **Tes clés et ton jeton** sont dans le fichier `.env`, ignoré par Git. Ne le partage jamais. Le dossier des
  sauvegardes en contient une copie (`reglages.env`).
- **Le serveur local écoute sur le réseau** (port 8765) pour que le téléphone puisse le joindre. Chaque appel demande le
  jeton, et les actions sensibles (clés, sauvegardes, branchement de Claude) ne sont acceptées que depuis le PC.
  Pour le fermer au réseau : `BRAIN_HOST=127.0.0.1` ; le téléphone passe alors par le relais.
- **La liaison téléphone → PC est en HTTP.** Sur un Wi-Fi que tu ne contrôles pas, passe par Tailscale, qui la chiffre.
  N'ouvre jamais ce port sur Internet.
- **Le relais ntfy.sh est un service public** : le nom du canal vient de ton jeton et ne se devine pas, mais les liens y
  sont lisibles par ntfy.sh pendant quelques heures. `BRAIN_RELAY_URL=off` le coupe côté PC : le téléphone continue
  toutefois d'y déposer les liens quand le PC est injoignable. Sur iPhone, le raccourci contient ce nom de canal : ne le
  partage pas.
- **Ce qui part chez les IA** : la vidéo, sa transcription, tes questions, tes fiches et ton profil sont envoyés à Gemini
  (ou à Groq et OpenRouter en secours), selon les conditions de ces services.
- **Relis un skill avant de l'installer.** Il est écrit par une IA à partir d'une vidéo publique, qui peut contenir de
  mauvais conseils ou des consignes piégées. L'installation automatique dans Claude Code est donc coupée au départ.
- **Droits d'auteur** : les copies de vidéos sont prévues pour ton usage personnel. Respecte les conditions des
  plateformes.

Pour signaler une faille : ouvre un ticket sans en donner les détails, on conviendra d'un échange privé.

## Structure

- `app/` : le programme Windows, son moteur et le serveur MCP (Rust, Tauri). Tests : `cargo test`.
  `app/src/toolbox_seed.json` est la collection d'outils de départ, vide ici : remplis-la avant de compiler si tu veux.
- `web/` : l'interface de l'app PC.
- `android/` : l'app Android, une simple passerelle (partage, file d'attente, relais, liste des liens envoyés).
- `desktop/` : les raccourcis Windows et l'icône.
- `docs/` : le [tuto iPhone](docs/iphone.md).
- `bin/` et `data/` : créés chez toi, jamais publiés.

## Licence

[MIT](LICENSE)
