# Cloud Brain sur iPhone

Il n'y a pas d'app Cloud Brain pour iPhone. L'app **Raccourcis** d'Apple, déjà installée, fait le même travail : tu
touches **Partager → Cloud Brain** et la vidéo arrive sur ton PC. Compte dix minutes, sans rien compiler.

```
iPhone ── Partager ──► raccourci « Cloud Brain » ──► relais ntfy.sh ──► PC : Cloud Brain
```

Le raccourci passe par le relais, qui marche partout : en 4G, sur un autre Wi-Fi, et même quand le PC est éteint
(jusqu'à 12 heures). Un [envoi direct au PC](#variante--envoyer-directement-au-pc) est possible, mais seulement quand le
PC est allumé et joignable.

Il te faut Cloud Brain installé sur ton PC ([README](../README.md#installation)), avec le relais actif, ce qui est le
réglage de départ (pas de `BRAIN_RELAY_URL=off` dans ton `.env`).

> **Ce raccourci n'a pas encore été essayé sur un vrai iPhone.** Le côté PC est testé, le côté iPhone est écrit d'après le
> guide d'Apple : voir [Ce qui a été testé](#ce-qui-a-été-testé). Si une IA t'aide à l'installer, fais-lui lire
> [cette partie](#si-une-ia-taide-à-linstaller).

Les noms des boutons sont ceux du [guide d'Apple](https://support.apple.com/fr-fr/guide/shortcuts/apd163eb9f95/ios). Ils
changent parfois un peu d'une version d'iOS à l'autre.

## 1. Sur le PC : trouver le nom de ton canal

Ton PC écoute un canal du relais dont le nom est calculé à partir de ton jeton. Ouvre PowerShell dans le dossier de
Cloud Brain, celui qui contient le fichier `.env`, et lance :

```powershell
$t = ((Get-Content .env) -match '^BRAIN_TOKEN=' -replace '^BRAIN_TOKEN=', '').Trim(); $h = [Security.Cryptography.SHA256]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes("cloudbrain:$t")); 'cb-' + (-join ($h | ForEach-Object { $_.ToString('x2') })).Substring(0, 32)
```

Tu obtiens un nom comme `cb-` suivi de 32 lettres et chiffres. Envoie-le-toi sur l'iPhone pour le copier.

> **Ce nom est un mot de passe.** Qui le connaît peut lire les liens que tu envoies et en ajouter. Ne le publie pas, et ne
> partage pas ton raccourci une fois qu'il le contient.

## 2. Sur l'iPhone : créer le raccourci

1. Ouvre **Raccourcis**, touche **+** et nomme le raccourci `Cloud Brain`.
2. Ouvre ses **Détails** (le bouton ⓘ), active **« Dans la feuille de partage »**, puis touche **OK**. Une action apparaît
   en haut : elle décrit ce que le raccourci accepte.
3. Dans cette action, touche **Tout**, puis **Effacer**, et ne garde que **URL** et **Texte**.
4. Dans la même action, touche **Continuer** et choisis **« Obtenir le presse-papiers »**. Tu pourras aussi copier un lien
   puis lancer le raccourci à la main.
5. Ajoute l'action qui écrit à la suite d'un fichier texte (cherche « fichier texte »). Texte : la variable
   **Entrée de raccourci**. Fichier : `Cloud Brain.txt`. C'est ta trace si un envoi échoue, donc elle passe **avant**
   l'envoi.
6. Ajoute l'action **« Obtenir le contenu de l'URL »**, touche **« En afficher plus »** et remplis :

   | Champ | Valeur |
   |---|---|
   | URL | `https://ntfy.sh/` |
   | Méthode | **POST** |
   | Demander le corps | **JSON** |
   | Nouveau champ, type Texte | clé `topic`, valeur : le nom de ton canal (`cb-…`) |
   | Nouveau champ, type Texte | clé `message`, valeur : la variable **Entrée de raccourci** |

   L'adresse reste `https://ntfy.sh/` : le nom du canal va dans `topic`, pas dans l'adresse.
7. Ajoute l'action **« Afficher la notification »** avec le texte `Envoyé à Cloud Brain`.

## 3. Essayer

1. Ouvre Cloud Brain sur le PC.
2. Dans TikTok, Instagram, YouTube ou Safari, touche **Partager**. Si tu ne vois que les boutons de l'app, touche
   **Plus** pour ouvrir la feuille de partage de l'iPhone.
3. Balaie vers le bas et touche **Cloud Brain**. La première fois, l'iPhone demande si le raccourci peut envoyer des
   données à ntfy.sh : accepte.
4. La vidéo apparaît dans la bibliothèque du PC en quelques secondes, puis l'IA l'analyse en une à deux minutes. Un site ou
   un dépôt GitHub rejoint la boîte à outils.

## Ce que l'iPhone ne fait pas

| | App Android | Raccourci iPhone |
|---|---|---|
| Marche en 4G, PC allumé ou non | oui | oui |
| Lien gardé avant l'envoi | oui | oui, dans `Cloud Brain.txt` |
| Nouvel essai automatique | oui, jusqu'à l'accusé du PC | **non** |
| État de chaque lien | oui | non : regarde dans la bibliothèque du PC |

> **Le relais garde un lien 12 heures.** Si Cloud Brain reste fermé plus longtemps sur ton PC, le lien est perdu : reprends-le
> dans `Cloud Brain.txt` et partage-le à nouveau. Partager deux fois la même vidéo ne crée pas de doublon.

« Envoyé à Cloud Brain » veut dire que le lien est parti de l'iPhone, pas que le PC l'a reçu.

## Variante : envoyer directement au PC

Le lien ne passe alors par aucun service extérieur. En échange, le PC doit être allumé, Cloud Brain ouvert, et l'iPhone sur
le même Wi-Fi, ou avec [Tailscale](https://tailscale.com) sur les deux appareils. Sinon le raccourci affiche une erreur et
n'envoie rien.

1. Sur le PC, ouvre **Réglages → Ton téléphone** et note l'adresse et le jeton.
2. Sur l'iPhone, ouvre `ADRESSE/api/health` dans Safari, par exemple `http://192.168.1.20:8765/api/health`. Tu dois voir
   `"ok":true`. Sinon, règle d'abord la connexion : le raccourci ne marchera pas mieux.
3. Duplique le raccourci et remplace les réglages de « Obtenir le contenu de l'URL » :

   | Champ | Valeur |
   |---|---|
   | URL | `ADRESSE/api/items` |
   | Méthode | **POST** |
   | En-têtes | clé `X-Brain-Token`, valeur : ton jeton |
   | Demander le corps | **JSON** |
   | Champ de type Texte | clé `url`, valeur : la variable **Entrée de raccourci** |

Si l'iPhone demande l'accès au réseau local, accepte. Sur un Wi-Fi que tu ne contrôles pas, passe par Tailscale : sans lui,
la liaison n'est pas chiffrée.

## Si ça ne marche pas

| Ce que tu vois | À vérifier |
|---|---|
| « Cloud Brain » absent de la feuille de partage | « Dans la feuille de partage » est activé, et l'action d'entrée accepte **URL** et **Texte**. Sinon, copie le lien et lance le raccourci à la main. |
| La notification s'affiche, mais rien sur le PC | Cloud Brain est ouvert, et `topic` contient exactement le nom donné par la commande, sans espace. |
| Toujours rien | Dans la notification, remplace le texte par la variable **Contenu de l'URL**. Si tu y lis `error`, le relais a refusé l'envoi et dit pourquoi. |
| Ça marchait, plus maintenant | Le jeton du PC a changé : relance la commande de l'étape 1 et remplace `topic`. |
| Envoi direct : `Jeton invalide` | Recopie le jeton depuis **Réglages → Ton téléphone**. |
| Envoi direct : le PC ne répond pas | Même Wi-Fi ou Tailscale allumé des deux côtés, et Cloud Brain autorisé sur les réseaux privés dans le pare-feu Windows. |

## Ce qui a été testé

**Testé, avec le vrai relais ntfy.sh et une base vide :**

- la commande de l'étape 1 donne le bon nom de canal ;
- une vidéo et un site envoyés dans le format du raccourci arrivent sur le PC ;
- un lien envoyé pendant que Cloud Brain est fermé arrive à sa réouverture ;
- la même vidéo envoyée deux fois ne crée qu'une fiche ;
- l'envoi direct marche, et un mauvais jeton est refusé.

**Pas testé, faute d'iPhone :**

- le raccourci lui-même, de sa création au partage depuis TikTok, Instagram ou YouTube ;
- le nom exact de l'action qui écrit à la suite d'un fichier texte ;
- l'envoi direct depuis un iPhone, en Wi-Fi ou par Tailscale.

Tu l'as essayé ? Ouvre un ticket avec ta version d'iOS et ce qui a marché ou coincé, sans y mettre ton jeton ni le nom de
ton canal.

## Si une IA t'aide à l'installer

Cette partie s'adresse à Claude, ou à toute autre IA qui aide quelqu'un à suivre ce tuto.

**L'installation n'est terminée qu'après un essai réussi sur l'iPhone de la personne.** Tu ne peux pas toucher son iPhone :
guide-la, demande-lui ce qu'elle voit, et ne dis pas que ça marche avant que le lien soit arrivé sur le PC.

1. **Teste d'abord le PC seul**, Cloud Brain ouvert, avec le nom de canal de l'étape 1 à la place de `cb-…`. « Example » doit
   apparaître dans la boîte à outils en quelques secondes ; tu peux ensuite le supprimer.

   ```powershell
   Invoke-RestMethod https://ntfy.sh/ -Method Post -ContentType 'application/json' -Body (@{ topic = 'cb-…'; message = 'https://example.com' } | ConvertTo-Json)
   ```

   Si rien n'arrive, le problème est sur le PC : inutile de toucher à l'iPhone.
2. **Fais créer le raccourci étape par étape**, en demandant une capture d'écran si un bouton ne porte pas le nom indiqué.
   N'invente pas un nom de menu : dis que tu n'en es pas sûr.
3. **Fais les essais sur l'iPhone**, et vérifie chacun sur le PC :
   - une vidéo partagée depuis chaque app que la personne utilise (TikTok, Instagram, YouTube…) ;
   - un partage en 4G, Wi-Fi coupé ;
   - un partage avec Cloud Brain fermé, puis rouvert ;
   - le lien est bien écrit dans `Cloud Brain.txt`.
4. **Dis ce qui n'a pas été essayé**, et rappelle la limite des 12 heures.

Le nom du canal et le jeton sont des secrets : ne les écris ni dans un ticket, ni dans un fichier publié, ni dans une capture
partagée.
