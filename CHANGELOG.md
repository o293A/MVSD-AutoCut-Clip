# Changelog

## 0.3.0

### Nouveau projet : page d'accueil, liste de clips, ordre

- Au lancement (sans projet gardé), une page d'accueil propose deux façons de choisir les clips : tirés au hasard dans un dossier, ou liste de clips choisis dans l'explorateur. Une seconde page demande la durée (mêmes choix que le bouton « Durée »), puis « Terminer » lance le projet.
- Le projet en cours est gardé (`window.txt`, et `project.txt` pour une liste) et repris au lancement suivant. « Nouveau projet » remplace « Choisir un dossier ».
- Le bouton « Durée » de la fenêtre n'existe plus qu'avec des clips tirés au hasard ; la demande de confirmation « seulement X sur Y » aussi.
- Liste : les clips sont pris dans l'ordre de la liste, jusqu'à la durée choisie ; la vidéo et le dossier du montage vont dans le dossier du premier clip. Deux clips de même nom, les fichiers qui ne sont pas des vidéos et ceux du dossier « sortie » sont refusés.
- Les clips de la liste de gauche se glissent vers le haut ou vers le bas pour choisir l'ordre (défilement automatique au bord). Le montage suit l'ordre de la liste, avec un tirage au hasard comme ordre de départ.
- Corrigé : un clic sur un bouton dont l'effet n'était pas une nouvelle analyse n'était dessiné qu'au mouvement suivant de la souris.
- Corrigé : Tab n'activait « Vert seul » qu'une fois sur plusieurs : egui prenait la touche pour changer le focus, et un bouton resté actif bloquait les raccourcis. Les raccourcis ne sont plus bloqués que pendant la saisie d'un nombre.
- Version 0.3.0.

## 0.2.0

### Durée du montage

- Bouton « Durée » en haut de la fenêtre : durée en h/min/s, en minutes seules ou en secondes seules, raccourcis 30 s, 1 min, 2 min, 3 min, 10 min.
- Règle « strictement inférieur ou égal » : seuls des clips entiers qui tiennent encore sont pris, avec une marge de sécurité (0,05 s par passage, 0,15 s au total) pour que le fichier exporté ne dépasse jamais ; vérifié sur des exports réels.
- Règle « à peu près » : comme avant, le dernier clip peut dépasser.
- Durée et règle enregistrées dans `window.txt`.

### Mode vert et corrections

- Bouton « Vert seul » et touche Tab : lecture des seuls passages verts du clip, trous sautés ; le bouton reste enfoncé tant que le mode est actif, Tab revient au clip entier.
- La lecture saute aussi les trous quand on lance la lecture depuis un trou de la timeline.
- Corrigé : un clip dont le son dépasse l'image avait une durée trop longue, un passage pris après la fin de l'image faisait échouer tout l'export.
- Corrigé : les touches Tab et Espace pouvaient atteindre un bouton sélectionné et agir deux fois ; une touche maintenue ne relance plus la lecture en boucle.
- Le cache d'analyse supprime les entrées de plus de deux mois.
- Moins d'allocations par image en plein écran.

### Son

- Le lecteur joue le son (clip, montage, plein écran), avec la vitesse choisie.
- Volume de chaque clip (0 à 200 %) ou muet, enregistré dans `*.autocut.json`, appliqué à l'aperçu, à l'export (`volume`, `alimiter` au-dessus de 100 %) et à la ligne de commande.
- Fenêtre « Audio du montage » : sélection multiple (clic, Ctrl+clic, Maj+clic, Ctrl+A) et réglage groupé, défait en une fois.
- Volume et muet de l'application, enregistrés ; ils ne touchent pas au son des clips ni à l'export.
- Nouvelle dépendance : `rodio` (sortie audio seulement).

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
