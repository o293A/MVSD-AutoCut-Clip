# Décisions

| Sujet | Décision | Raison |
|---|---|---|
| Racine du workspace | Le dossier du projet lui-même, sans sous-dossier `mvsd-autocut/`. | Le cahier des charges demande de partir de la racine. |
| Tests d'intégration | Dans `crates/*/tests/`. | Cargo n'exécute pas un `tests/` à la racine d'un workspace virtuel. |
| Cache (jalon 2) | JSON compressé, pas `bincode`. | `bincode` est signalé non maintenu par RustSec. |
| `panic = "abort"` | Non activé. | Un profil ne peut pas le limiter à la CLI, et la GUI doit survivre à la panique d'un thread. |
| `*.autocut.json` (jalon 6) | Écrit à côté du clip. | Demandé en section 5 ; seule écriture hors sortie, config, cache et temp. |
| Version de Rust | 1.89 minimum. | `is_multiple_of`. |
| Presets | Les réglages de performance n'en font pas partie. | Ils dépendent de la machine. |
| Presets | Le nom du fichier fait foi. | Chargement et suppression restent cohérents. |
| ffprobe | `-protocol_whitelist file`, chemin rendu absolu. | Aucun accès réseau, aucun nom de fichier pris pour une option. |
| `PATH` | Les entrées relatives sont ignorées. | Évite d'exécuter un binaire du dossier courant. |
| Dépendances | `tempfile` dans `core`. | Écriture atomique des presets. |
| Recherche du motif | Demi-résolution, puis pleine résolution autour des 3 meilleurs points. | Environ 12 fois moins de temps qu'une recherche exhaustive. |
| `imageproc` | Non comparé ni ajouté. | La corrélation maison suffit : elle n'est plus le poste dominant. |
| Calage des échantillons | `fps=N:round=up:start_time=0`. | L'échantillon i est l'image affichée à i/N. |
| Test de référence | La vérité terrain est comparée aux montées échantillonnées. Les temps raffinés précèdent la montée de 0,31 s au plus. | Le raffinement à 0,6 date le kill au début de l'animation, jusqu'à 0,3 s avant la montée à 0,70. |
| Raffinement et cache | Les instants raffinés sont mis en cache par montée. | Un changement de seuil ne re-décode que pour une montée nouvelle. |
| Mode « ultra rapide » (`-skip_frame nokey`) | Non implémenté, réglage retiré. | Images clés toutes les 2,5 s dans les clips Medal, icône affichée environ 1,5 s : des kills seraient perdus. |
| `hwaccel` | Activé par défaut, comme demandé. | Plus lent que le décodage logiciel sur la machine de développement : à revoir. |
| `low_threshold` | 0,68 au lieu de 0,50, avec accord. | L'icône se relance souvent sans passer sous 0,50 : 5 des 18 clips `1vN` perdaient des kills. |
| Datation d'une relance | Dernier passage au-dessus de 0,6 avant la montée, sinon l'image qui suit le creux. | Le premier passage de la fenêtre tombait sur l'icône précédente. |
| Écart égal à `max_gap` | Tolérance de 1e-9 s. | `6.2 - 1.2` dépasse 5.0 en virgule flottante. |
| Passage de durée nulle | Élargi à 0,1 s. | Possible avec `pre_roll` et `post_roll` à 0, et inexportable. |
| Mode `best` | Choix glouton par rang ; un passage qui dépasserait la limite est sauté. Si aucun ne tient, le meilleur est gardé. | Simple et prévisible. |
| Date d'un clip | Date de création, sinon de modification. | Sur le dossier d'essai, la date de modification est celle de la copie. |
| `proptest` | Dépendance de test de `core`. | Demandé en section 3. |
| Assemblage de l'export | Morceaux avec son non compressé, vidéo copiée, AAC encodé une seule fois à l'assemblage. | Des morceaux en AAC séparés décalent le son. |
| Fenêtre | `eframe`, sans bordure, en gris. Remplace l'interface prévue aux jalons 5 à 7. | Style demandé. |
| Format | La fenêtre exporte à la taille des clips d'origine, sans 9:16. | Demandé. |
| Durée d'un montage | Clips entiers jusqu'à atteindre 60 s ; le clip en cours est terminé. | Demandé. |
| Dossier des clips utilisés | À la racine du dossier des clips, à côté de `sortie`. | Lecture de la demande. |
| Numéro | Un fichier dans la configuration, enregistré dès que la vidéo existe. Fichier abîmé : erreur. Numéro déjà pris : refus. | Jamais remis à zéro, jamais d'écrasement. |
| Déplacement des clips | Déroge à « les fichiers sources ne sont jamais modifiés » : ils sont déplacés, leur contenu est intact. | Demandé. |
| Date | `jiff` au lieu de `chrono`. | `chrono` est signalé non maintenu (RUSTSEC-2026-0543). |
| Licences | ISC, OFL-1.1 et Ubuntu-font-1.0 ajoutées. | Dépendances de la fenêtre et polices d'egui. |
| `MVSD_DATA_DIR` | Variable d'environnement de la fenêtre qui déplace configuration et cache. | Essayer sans consommer un vrai numéro. |
| Choix des clips | Tirage au hasard à chaque analyse ; ordre de passage = ordre du tirage. Le réglage `order` ne s'applique pas à la fenêtre. | Demandé. |
| Réservation du numéro | Enregistré avant l'export, sous verrou, rendu si l'export échoue. Remplace « dès que la vidéo existe ». | Un arrêt brutal laisse un trou au lieu de bloquer. |
| Formats ouverts | `-format_whitelist mov,matroska,avi` sur tout fichier de l'utilisateur. | Une liste de lecture déguisée en vidéo était acceptée. |
| Image de l'aperçu | Un `ffmpeg` par lecture ou par image fixe, 960x540 et 30 images/s au plus. | Réutilise le code des processus, sans bibliothèque vidéo. |
| Nom des corrections | `clip.mp4.autocut.json`, extension comprise. | `a.mp4` et `a.mov` ne se confondent pas. |
| Passages à la main | Ils remplacent ceux calculés ; un kill ajouté hors d'eux crée le sien. | Les ajustements ne sont pas perdus quand on corrige un kill. |
| Corrections et tirage | Une correction recalcule le montage avec le même tirage. | Le montage ne se mélange pas à chaque clic. |
| Coupure | Deux passages qui se touchent, exportés comme un seul. | Couper sans rogner ne change pas la vidéo. |
| Plein écran | 1920x1080 et 60 images/s au plus, sans fichier intermédiaire. | Voir le montage sans l'exporter. |
| Durée stricte | Clips entiers pris au hasard, un clip qui ne tient plus est sauté et le suivant essayé ; marge de 0,05 s par passage et 0,15 s au total. | Les images de sortie arrondissent chaque passage : 12 passages ont fait +0,12 s en mesure. |
| Son de l'aperçu | Un second ffmpeg décode le son en flottants stéréo 48 kHz, envoyé à la carte par `rodio` (lecture seule, sans décodeurs). L'image attend le premier son et celui-ci saute ~60 ms de latence. | Même filtre `volume` que l'export, vitesse par `atempo` ; pas de fichier intermédiaire. |
| Volume d'un clip | Dans `*.autocut.json`, de 0 à 2, défait avec les autres corrections. | Il suit le clip dans son dossier ; la ligne de commande le prend aussi. |
| Volume de l'application | Un simple niveau appliqué à la lecture, enregistré dans `window.txt`. | Travailler au calme sans toucher aux clips ni à l'export. |

| Ordre des clips | Une liste d'indices (`order`) donne l'ordre de prise : tirage au hasard au départ, ordre choisi pour une liste. Glisser une ligne la déplace dans cette liste. | Un seul mécanisme pour le tirage, la liste et le glisser-déposer ; un clip glissé dans la zone « montage » y entre. |
| Liste de clips | Dossier du montage = dossier du premier clip ; noms uniques, sans dossier « sortie ». | Les clips rangés dans `N` ne doivent pas s'écraser entre eux. |
| Projet gardé | `window.txt` (dossier ou « list ») et `project.txt` (fichiers d'une liste). | Reprendre là où on s'est arrêté ; le fichier est relu avec les mêmes contrôles. |
