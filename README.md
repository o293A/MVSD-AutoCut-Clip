<div align="center">

<img src="assets/logo.png" alt="Logo MVSD AutoCut" width="140">

# MVSD AutoCut

**Des montages de kills prêts à publier, à partir d'un dossier de clips.**

Pour les clips de MVSD (Roblox) : l'application repère les kills, coupe les temps morts et assemble une vidéo à la durée voulue, avec des clips tirés au hasard ou choisis par vous, dans l'ordre que vous voulez (une minute par défaut, ou « 1 min maximum » pour TikTok).

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Rust](https://img.shields.io/badge/Rust-1.89%2B-orange)
![Licence](https://img.shields.io/badge/licence-MIT-green)
![Hors ligne](https://img.shields.io/badge/100%25-hors%20ligne-lightgrey)

[Télécharger](../../releases/latest) · [Utilisation](#utilisation) · [Ligne de commande](#ligne-de-commande) · [Compiler](#compiler-depuis-les-sources)

<img src="docs/images/fenetre-sombre.png" alt="Fenêtre de MVSD AutoCut en mode sombre" width="900">

</div>

## Sommaire

- [Fonctionnalités](#fonctionnalités)
- [Installation](#installation)
- [Utilisation](#utilisation)
- [Le lecteur et les corrections](#le-lecteur-et-les-corrections)
- [Sécurité et vie privée](#sécurité-et-vie-privée)
- [Ligne de commande](#ligne-de-commande)
- [Réglages et presets](#réglages-et-presets)
- [Performances](#performances)
- [Compiler depuis les sources](#compiler-depuis-les-sources)
- [Limites connues](#limites-connues)
- [Licence](#licence)

## Fonctionnalités

### Détection automatique

- Repère chaque kill grâce à l'icône de crâne affichée par le jeu, et le date à l'image près.
- Analyse plusieurs clips en parallèle et garde les résultats en cache : une seconde ouverture est quasi instantanée.
- Lit les formats `mp4`, `mov`, `mkv`, `webm` et `avi`.

### Montage automatique

- Au lancement, une **page d'accueil** demande comment choisir les clips : **tirés au hasard** dans un dossier, ou **liste de clips** que vous choisissez vous-même (plusieurs à la fois dans l'explorateur). Puis la **durée**, et c'est parti. Le projet en cours est retenu : il est repris au lancement suivant.
- Garde l'action : 2 s avant le premier kill d'un passage, 0,7 s après le dernier. Les longues attentes entre deux kills sont coupées.
- Tire les clips **au hasard** (ou prend votre liste dans l'ordre) jusqu'à atteindre la **durée choisie** (1 minute par défaut) après coupe. Au choix, le dernier clip est terminé (« à peu près ») ou la vidéo ne dépasse jamais la durée (« strictement inférieur ou égal »).
- Exporte la vidéo **à la taille des clips d'origine**, avec le son du jeu.
- **Numérote** les montages (1, 2, 3…) sans jamais revenir en arrière.
- **Range** les clips utilisés dans un dossier au numéro du montage : ils ne seront pas repris.

### Contrôle total

- Lecteur intégré : lecture, image par image, vitesses 0,5x, 1x et 2x.
- Montage complet **en plein écran** avant de l'exporter, avec le son.
- **Ordre des clips** : dans la liste de gauche, on **fait glisser** un clip vers le haut ou vers le bas ; le montage suit l'ordre de la liste. Un clip monté dans la zone « montage » y entre, un clip descendu en dessous en sort.
- **Durée du montage** : choisie à l'accueil ; avec des clips tirés au hasard, le bouton « Durée » en haut permet de la changer ensuite. Saisie en heures, minutes et secondes, en minutes seulement ou en secondes seulement, et au choix « strictement inférieur ou égal » (le fichier ne dépasse jamais, par exemple 1 min pour TikTok) ou « à peu près » (le dernier clip peut dépasser). Le choix est retenu.
- **Mode « Vert seul »** (bouton ou Tab) : joue le clip en ne gardant que les passages verts, les trous sont sautés comme dans le montage ; Tab revient au clip entier.
- **Son par clip** : baisser, monter (jusqu'à 200 %) ou couper le son de chaque clip, enregistré à côté du clip, entendu dans l'aperçu et dans la vidéo exportée.
- **Fenêtre « Audio du montage »** : tous les clips du montage, sélection (clic, Ctrl+clic, Maj+clic, Ctrl+A), puis couper, −10 %, +10 %, 100 % ou un niveau pour toute la sélection.
- **Son de l'application** : volume et muet pour travailler au calme ; il ne change ni le son des clips ni la vidéo exportée.
- Timeline avec la courbe de détection, les kills et les passages gardés.
- Ajout et retrait de kills, réglage des passages à la souris, **ciseaux** pour couper un passage en deux, désactivation d'un passage.
- Défaire et refaire, corrections sauvegardées à côté de chaque clip.

### Interface

- Fenêtre sans bordure, **mode sombre et mode clair**.
- Glisser-déposer du dossier, annulation à tout moment.
- Thème, dernier dossier, volume de l'application et durée choisie sont retenus d'un lancement à l'autre.

<div align="center">
<img src="docs/images/fenetre-accueil.png" alt="Page d'accueil : clips tirés au hasard ou liste de clips" width="900">
<br><em>La page d'accueil : on choisit comment les clips sont pris, puis la durée.</em>
<br><br>
<img src="docs/images/fenetre-claire.png" alt="Mode clair avec le mode Vert seul activé" width="900">
<br><em>Mode clair, avec « Vert seul » activé : seuls les passages verts sont joués.</em>
<br><br>
<img src="docs/images/fenetre-audio.png" alt="Fenêtre Audio du montage avec trois clips sélectionnés" width="900">
<br><em>« Audio du montage » : trois clips sélectionnés, baissés ensemble de 20 %, le dernier est coupé.</em>
<br><br>
<img src="docs/images/fenetre-duree.png" alt="Fenêtre Durée du montage" width="900">
<br><em>« Durée du montage » : saisie libre ou raccourcis, strictement inférieur ou égal, ou à peu près.</em>
</div>

## Installation

1. Télécharger le fichier `.zip` de la [dernière version](../../releases/latest).
2. Le décompresser où vous voulez.
3. Lancer `mvsd-autocut.exe`.

Gardez `ffmpeg.exe` et `ffprobe.exe` dans le même dossier que l'application. Aucune installation n'est nécessaire.

> L'exécutable n'est pas signé : au premier lancement, Windows SmartScreen peut afficher un avertissement (« Informations complémentaires » puis « Exécuter quand même »).

## Utilisation

1. **Choisir le projet** sur la page d'accueil, puis « Suivant » :
   - **Clips tirés au hasard** : choisir un dossier (ou le déposer sur la fenêtre) ; les clips à sa racine sont analysés.
   - **Liste de clips** : choisir les clips voulus dans l'explorateur (Ctrl ou Maj pour en prendre plusieurs). Ils doivent avoir des noms différents.
2. **Choisir la durée** (heures, minutes, secondes, « strictement inférieur ou égal » ou « à peu près »), puis « Terminer ». Avec des clips tirés au hasard, le bouton « Durée » de la fenêtre permet de la changer ensuite. **Vérifier** : la liste montre d'abord les clips du prochain montage, dans l'ordre de passage. « Actualiser » refait un tirage (ou relit la liste). « Nouveau projet » revient à l'accueil.
3. **Corriger** au besoin avec le lecteur et la timeline, **changer l'ordre** en glissant les clips de la liste, et régler le son des clips.
4. **Créer le montage**. S'il n'y a pas assez de clips pour atteindre la durée, l'application demande confirmation.

Avec une liste, la vidéo et le dossier du montage sont créés dans le dossier du premier clip de la liste. Résultat, pour le montage numéro 5 :

```
Mes clips\
  sortie\5.mp4     la vidéo finale
  5\               les clips utilisés, déplacés ici
  autre.mp4        les clips non utilisés restent à la racine
```

| État dans la liste | Signification |
|---|---|
| **montage** | Le clip est dans le prochain montage. |
| plus tard | Le clip a des kills, il servira une autre fois. |
| aucun kill | Rien à garder ; le clip n'est pas déplacé. |
| désactivé | Tous ses passages sont désactivés. |
| illisible | Fichier inutilisable ; la raison s'affiche au survol. |

Les règles à connaître :

- Les sous-dossiers ne sont jamais relus, et le dossier `sortie` ne peut pas être choisi comme dossier de clips.
- Le numéro vient de `%APPDATA%\mvsd-autocut\config\montages.txt`, commun à tous les dossiers. Supprimer un montage ne libère pas son numéro. Ne pas effacer ce fichier ; s'il est abîmé, y écrire le dernier numéro utilisé.

## Le lecteur et les corrections

La timeline montre la courbe de détection, les deux seuils (pointillés), les kills (rouge) et les passages gardés (vert). Le son est joué avec l'image, au volume réglé pour chaque clip ; la vidéo exportée a le même son.

| Action | Souris ou bouton | Clavier |
|---|---|---|
| Lecture, pause | « Lecture » | Espace |
| Image précédente, suivante | « ◀ Image », « Image ▶ » | ← → |
| Kill précédent, suivant | | Maj + ← → |
| Changer la vitesse | « Vitesse » | |
| Voir les passages enchaînés | « Voir le montage » | |
| Montage entier en plein écran | « Montage en plein écran » ; double clic pour fermer | Espace : pause, Échap : fermer, ↑ ↓ : volume de l'application, M : muet |
| Passages verts seuls | « Vert seul (Tab) » | Tab : entrer et sortir du mode |
| Son d'un clip | Curseur et bouton haut-parleur sous la timeline | Ctrl+Z défait aussi un réglage de son |
| Son de plusieurs clips | « Audio du montage » | Ctrl+A : tout, Maj+clic : de l'un à l'autre, Ctrl+clic : ajouter |
| Changer l'ordre des clips | glisser une ligne de la liste de gauche | |
| Se placer | clic ou glisser sur la timeline | |
| Ajouter un kill | clic droit, ou « Ajouter un kill » | |
| Retirer un kill | clic droit sur son trait, ou « Retirer le kill » | |
| Ajuster un passage | tirer un bord vert | |
| Couper un passage en deux | bouton aux ciseaux, à la position de lecture | |
| Désactiver, activer un passage | « Désactiver le passage » | Suppr |
| Défaire, refaire | « Défaire », « Refaire » | Ctrl + Z, Ctrl + Y |
| Revenir à la détection | « Réinitialiser » | |
| Arrêter l'analyse ou l'export | « Annuler » | Échap |

- Après une coupure, tirer le point de coupure vers la gauche rogne la fin du premier morceau, vers la droite le début du second. Deux morceaux qui se touchent encore sont exportés d'un seul tenant.
- Les corrections sont écrites aussitôt dans `nom.mp4.autocut.json`, à côté du clip, et suivent le clip quand il est déplacé. Un fichier abîmé rend le clip « illisible » : il n'est ni ignoré ni écrasé.
- Un passage ajusté à la main ne suit plus les réglages de découpe.
- « Défaire » ne remonte que jusqu'à la dernière analyse.

## Sécurité et vie privée

- **Aucune connexion réseau, aucune télémétrie.**
- Le contenu des clips n'est jamais modifié. Ils sont seulement déplacés, et uniquement après l'écriture réussie de la vidéo.
- La fenêtre **ne remplace aucune vidéo** : si le dossier ou la vidéo d'un numéro existe déjà, le montage est refusé.
- Les vidéos sont écrites dans un fichier temporaire puis renommées : pas de vidéo à moitié écrite sous son nom final.
- Seuls de vrais conteneurs vidéo sont ouverts : une liste de lecture renommée en `.mp4` est refusée.
- Code Rust sans bloc `unsafe`.

## Ligne de commande

Un second programme, `mvsd-autocut-cli`, se compile depuis les sources.

| Commande | Rôle |
|---|---|
| `analyze DOSSIER` | Liste les kills de chaque clip. |
| `plan DOSSIER` | Montre les passages et les vidéos qu'un export produirait. |
| `export DOSSIER -o SORTIE` | Écrit les vidéos. Ne numérote pas et ne déplace rien. |
| `preview DOSSIER -o planche.jpg` | Écrit une planche-contact avec une vignette par kill. |

```powershell
cargo run --release -p mvsd-autocut-cli -- export "C:\chemin\vers\mes\clips" -o "C:\chemin\de\sortie"
```

- Options communes : `--json`, `--preset NOM`, `--threads N`, `--no-hwaccel`, `--no-cache`, `--cache-dir D`, `--ffmpeg D`.
- Découpe (`plan`, `export`) : `--pre`, `--post`, `--gap`, `--mode split|best|all`, `--target`.
- Export : `--vertical` (9:16 avec fond flouté), `--mute`, `--encoder auto|nvenc|qsv|amf|x264`, `--jobs N`, `--overwrite`.
- Codes de sortie : 0 succès, 1 erreur d'usage, 2 ffmpeg introuvable, 3 au moins un clip en échec.

## Réglages et presets

La fenêtre utilise les réglages par défaut, sauf la durée (choisie à l'accueil). La ligne de commande permet de les changer, avec trois presets fournis (`pre_roll` / `post_roll` / `max_gap`) : « Comme l'exemple » (2 / 0.7 / 5), « Nerveux » (1.2 / 0.5 / 3) et « Large » (3 / 1.2 / 7). Un preset personnel est un fichier `.toml` ; les clés inconnues, les valeurs hors bornes et les fichiers de plus de 64 Kio sont refusés.

```toml
name = "Mon preset"

[cut]
pre_roll = 1.5
max_gap = 4.0
```

<details>
<summary><strong>Tous les paramètres</strong></summary>

### Détection

| Paramètre | Défaut | Bornes | Rôle |
|---|---|---|---|
| `high_threshold` | 0.70 | 0.05 à 0.99 | Score au-dessus duquel un kill est enregistré. |
| `low_threshold` | 0.68 | 0 à 0.98, sous `high_threshold` | Score sous lequel la détection se réarme. |
| `scan_fps` | 10 | 5 à 30 | Images analysées par seconde. |
| `template_scales` | 0.85, 1.00, 1.15 | 1 à 9 valeurs de 0.5 à 2.0 | Tailles de l'icône essayées. |
| `min_kill_gap` | 0.35 s | 0 à 5 | Deux kills plus proches n'en font qu'un. |
| `roi.half_width` | 0.111 | 0.02 à 0.5 | Demi-largeur de la zone cherchée, en fraction de la hauteur, centrée. |
| `roi.top`, `roi.bottom` | 0.037, 0.204 | 0 à 1 | Bords haut et bas de la zone, en fraction de la hauteur. |

### Découpe

| Paramètre | Défaut | Bornes | Rôle |
|---|---|---|---|
| `pre_roll` | 2.0 s | 0 à 30 | Temps gardé avant le premier kill d'un passage. |
| `post_roll` | 0.7 s | 0 à 30 | Temps gardé après le dernier kill. |
| `max_gap` | 5.0 s | 0 à 120 | Écart maximal entre deux kills d'un même passage. |
| `merge_gap` | 0.3 s | 0 à 30 | Deux passages plus proches sont fusionnés. |
| `min_kills_per_segment` | 1 | 1 à 100 | Les passages avec moins de kills sont ignorés. |
| `order` | `date` | `date`, `name`, `manual` | Ordre des clips. |

### Sortie

| Paramètre | Défaut | Valeurs | Rôle |
|---|---|---|---|
| `mode` | `split` | `split`, `best`, `all` | Plusieurs vidéos, les meilleurs passages, ou tout. |
| `target_duration` | 60 s | 5 à 3600 | Durée visée. |
| `tolerance` | 10 s | 0 à 600, sous la durée visée | Dépassement accepté. |
| `resolution` | `source` | `source`, `720p`, `1080p`, `1440p` | Résolution exportée. |
| `fps` | `source` | `source`, `30`, `60` | Images par seconde. |
| `format` | `16:9` | `16:9`, `9:16` | Horizontal ou vertical. |
| `encoder` | `auto` | `auto`, `nvenc`, `qsv`, `amf`, `x264` | Encodeur vidéo. |
| `quality` | 20 | 0 à 51 | CRF ou CQ, plus bas = meilleur. |
| `x264_preset` | `veryfast` | `ultrafast` à `slow` | Vitesse de x264. |
| `max_bitrate_kbps` | aucun | 500 à 200000 | Débit maximal. |
| `mute` | `false` | | Coupe le son du jeu. |
| `name_template` | `montage_{index}` | `{date}`, `{index}`, `{kills}`, `{duration}` | Nom des fichiers. |

### Performance (propre à la machine, hors presets)

| Paramètre | Défaut | Rôle |
|---|---|---|
| `analysis_threads` | 0 (auto) | Threads d'analyse. |
| `export_jobs` | 0 (auto) | Exports simultanés. |
| `hwaccel` | `true` | Décodage matériel. |

Modes de sortie : `split` remplit une vidéo jusqu'à `target_duration + tolerance` puis en commence une autre, sans couper un passage ; `best` prend les passages avec le plus de kills jusqu'à la durée visée, remis dans l'ordre ; `all` met tout dans une vidéo. L'ordre `date` utilise la date de création du fichier, puis le nom.

</details>

## Performances

Mesures sur un PC de bureau, ffmpeg 9.1, clips 1080p, décodage logiciel.

| Mesure | Résultat |
|---|---|
| Analyse de 35 clips (309 s à 60 images/s) | 16,7 s |
| Mêmes clips, depuis le cache | 0,5 s |
| Annulation | 60 à 160 ms |
| Recalcul du plan pour 10 000 kills | moins de 1 ms |

## Compiler depuis les sources

Prérequis : [Rust](https://rustup.rs) 1.89 ou plus récent, les outils C++ de Visual Studio, et [ffmpeg et ffprobe](https://ffmpeg.org/download.html) à côté de l'exécutable ou dans le `PATH`.

```powershell
cargo build --release
```

L'application est alors `target\release\mvsd-autocut.exe`.

```powershell
cargo test
```

Les tests utilisent le vrai ffmpeg. Ceux qui ont besoin de la vidéo de référence sont ignorés si `reference/edit_example.mp4` est absente. Pour les essayer sur des clips réels, qui sont seulement lus :

```powershell
$env:MVSD_CLIPS_DIR = "C:\chemin\vers\mes\clips"; cargo test --release -- --nocapture
```

| Dossier | Contenu |
|---|---|
| `crates/core` | Détection, découpe, montage, export. |
| `crates/gui` | La fenêtre. |
| `crates/cli` | La ligne de commande. |
| `assets` | Logo et icône du crâne cherchée dans l'image. |

Les choix techniques sont dans [DECISIONS.md](DECISIONS.md), l'historique dans [CHANGELOG.md](CHANGELOG.md).

## Limites connues

- La détection repose sur l'icône de kill du jeu : un changement de l'interface de MVSD peut la perturber.
- Le son de l'aperçu est calé sur l'image à environ 60 ms près, sans mesure possible à l'oreille dans les tests : un léger décalage peut subsister selon la carte son. Avancer image par image ou chercher dans la timeline est muet.
- Dans la fenêtre, seule la durée se règle ; la détection et la découpe se changent par la ligne de commande.
- Avec une liste, la durée limite le montage : les clips sont pris dans l'ordre jusqu'à la durée, les suivants restent pour un autre montage. Pour tout prendre, choisir une durée longue (jusqu'à 1 h).
- Le changement d'ordre ne se défait pas avec « Défaire ». L'ordre d'une liste est retenu ; celui d'un tirage au hasard ne l'est pas.
- L'encodeur NVIDIA (NVENC) de ffmpeg 9.1 demande un pilote 610.00 ou plus récent ; sinon l'encodage se fait sur le processeur (x264).
- Le seuil bas (0,68) est proche des scores de l'icône affichée (au-dessus de 0,70). Si un kill est compté deux fois, le baisser.
- L'ordre `name` est alphabétique : `skill10` passe avant `skill2`.

## Licence

Code sous [licence MIT](LICENSE). Les versions téléchargeables incluent [FFmpeg](https://ffmpeg.org) (build de [gyan.dev](https://www.gyan.dev/ffmpeg/builds/)), distribué sous GPLv3.

Projet personnel, non affilié à Roblox, aux auteurs de MVSD ni à Medal. Les images et l'icône issues du jeu appartiennent à leurs auteurs.
