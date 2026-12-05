# Changelog

## Non publié

### Logo

- Nouveau logo : fenêtre, barre de titre et exécutable.

### Ciseaux, plein écran et corrections de bugs

- Bouton aux ciseaux : coupe un passage en deux, chaque morceau se rogne à partir de la coupure.
- Montage entier en plein écran (muet), fermé par un double clic ou Échap.
- Corrigé : lecture en erreur à la fin d'un clip dont le son dépasse l'image.
- Corrigé : `ffprobe` bloqué bloquait l'analyse ; il est arrêté après 30 s.
- Corrigé : deux clics sur « Ajouter un kill » au même endroit comptaient deux kills.
- Corrigé : une correction faite pendant la lecture du montage revenait au début du clip.
- Corrigé : un bord tiré pendant que le montage changeait de clip pouvait modifier l'autre clip.
- Corrigé : la confirmation « Créer quand même » restait après des corrections.
- Corrigé : fenêtre trop haute sur un écran 1080p à 125 %.
- Le dossier « sortie » n'est plus accepté comme dossier de clips.

### Lecteur, timeline et corrections

- Aperçu d'un clip ou du montage prévu : lecture, image par image, vitesses 0,5x, 1x, 2x.
- Courbe de détection, ajout et retrait de kills, réglage et désactivation des passages, défaire et refaire.
- Corrections enregistrées dans `*.autocut.json`, prises en compte aussi par la ligne de commande.

### Tirage au hasard et corrections

- Les clips d'un montage sont tirés au hasard.
- Sécurité : une liste de lecture renommée en `.mp4` n'est plus ouverte.
- Deux fenêtres ne peuvent plus prendre le même numéro.
- Un arrêt brutal entre la vidéo et l'enregistrement du numéro ne bloque plus les montages suivants.
- Le dossier du montage est créé avant l'export, pour échouer avant le travail.
- Annuler une analyse n'ouvre plus tous les clips restants.
- Les erreurs de montage les plus probables sont en français.

### Fenêtre et montages numérotés

- Fenêtre sans bordure, thèmes sombre et clair gris.
- Choix du dossier de clips, liste des clips, création et annulation d'un montage.
- Montage d'environ une minute en clips entiers, numéroté, écrit dans `sortie`, clips utilisés déplacés dans un dossier du même numéro.

### Jalon 4 : export

- Export par passage puis assemblage, écriture dans un `.part` puis renommage, choix de l'encodeur, repli en décodage logiciel.
- CLI : commandes `export` et `preview`.
- Correction : le fond flou du format 9:16 virait au vert avec le décodage matériel.

### Jalon 3 : plan de découpe

- `plan()` pure : regroupement, bornes, fusion, minimum de kills, modes `split`, `best` et `all`.
- Ordre des clips par date de création ou par nom.
- CLI : commande `plan`, presets et valeurs de découpe.
- Tests unitaires, tests de propriétés et benchmark.

### Jalon 2 : détection

- Extraction de la zone de recherche par ffmpeg, corrélation normalisée (demi-résolution puis pleine résolution), hystérésis, datation à l'image près.
- Cache compressé des courbes de score, analyse de plusieurs clips en parallèle, annulation.
- CLI : commande `analyze`.
- Seuil bas par défaut à 0,68 pour compter les kills enchaînés.
- Mode « ultra rapide » abandonné.

### Jalon 1 : socle

- Workspace Cargo : `core`, `cli` et `gui` (ces deux derniers sont encore vides).
- Modèles de données, paramètres avec validation.
- Presets TOML : trois fournis, enregistrement, chargement, renommage, suppression, import et export.
- Recherche de ffmpeg et ffprobe, lecture des métadonnées vidéo.
