# Rendu adaptatif pour LightCraft — document de conception

Date : 2026-12-12 · Statut : validé par l’utilisateur le 2026-12-12 · Base : fork de `storytold/lightcraft` (commit `bb23c0d`)

## 1. Intention

L'utilisateur a ~5 000 photos de voyage à développer. Elles ne sont pas exposées de la même façon :
appliquer les mêmes réglages (un preset) à toutes donne un résultat inégal. Il veut raisonner **en
rendu, pas en presets** : décrire le résultat voulu en retouchant quelques photos à la main, et que
le logiciel trouve, **pour chaque photo**, les réglages qui mènent à ce résultat. Son œil ne doit
passer que sur les photos où le logiciel n'est pas sûr de lui.

Succès = sur un échantillon retouché à la main et caché au système, les photos développées
automatiquement sont proches de ce que l'utilisateur aurait fait (mesuré, cf. §6), et le temps
total « import → photos prêtes à exporter » est dominé par la revue des cas signalés.

## 2. Objectifs, non-objectifs, anti-objectifs

**Objectifs**
- Apprendre un rendu à partir de 10–20 photos de référence retouchées par l'utilisateur.
- Développer automatiquement des milliers de photos vers ce rendu, avec des réglages propres à chacune.
- Harmoniser les photos d'une même séquence (même lieu, quelques minutes d'écart).
- Produire un score « à vérifier » 0–100 trié, avec la raison lisible pour chaque photo.
- Mesurer objectivement la qualité (commande de validation).
- Fonctionner avec photos + bibliothèque sur un SSD externe qui peut être débranché.
- Livrer une app Mac (.dmg) construite par GitHub ; mises à jour par téléchargement manuel depuis les releases du fork.

**Non-objectifs (V1)**
- Pas de modèle de vision / IA embarquée ; pas de reconnaissance de scène par l'image.
- Pas de masques locaux (ciel, visages) — prévus en V3.
- Pas de tri automatique (rejet) : le système signale, l'utilisateur décide.
- Pas de nuage, pas de compte ; tout reste local.

**Anti-objectifs (échec même si « ça marche »)**
- Un rendu uniforme et plat : nuits éclaircies, contre-jours bouchés, ambiances effacées.
- Écraser en silence une photo que l'utilisateur a déjà retouchée à la main.
- Modifier un original, ou perdre des retouches lors d'une mise à jour de l'app.
- Une liste « à vérifier » si longue qu'elle ne sert à rien, ou si courte qu'elle laisse passer des ratés.
- Une fourche (fork) si intrusive que les nouveautés de LightCraft ne peuvent plus être récupérées.

## 3. Contraintes

- **Code** : Rust, conventions du dépôt (`AGENTS.md` : couches, pas d'`unwrap`, commandes enregistrées,
  textes UI en anglais via i18n, pas de nom de produit tiers dans les noms de fonctions, tests « relationnels »).
  Le nom visible de la fonction est **« Adaptive Look »** (clé i18n anglaise) ; en français « Rendu adaptatif ».
- **Fork minimal** : la logique vit dans un crate séparé ; les fichiers existants ne sont touchés que pour
  l'enregistrement (liste des crates, registre de commandes, couches xtask, config de mise à jour).
- **Stockage** : originaux, bibliothèque, profil de rendu, état d'avancement et exports sur le SSD.
  Le Mac ne garde que l'app et, au plus, un cache plafonné.
- **Plateforme de développement** : conteneur Linux (build + tests ici) ; le .dmg est produit par GitHub Actions
  sur runner macOS, non signé par Apple (ouverture par clic droit → Ouvrir la première fois).
- **Performance** : 5 000 RAW traités en moins de ~30 min sur un Mac Apple Silicon avec SSD USB-C.
  Toutes les analyses se font sur l'aperçu `SourceLevel::Thumb` (512 px) ou `Preview` (≤ 2560 px), jamais en pleine résolution.

## 4. Approches envisagées

| Approche | Principe | Verdict |
|---|---|---|
| **A. Apprendre l'écart « auto → retouche »** | Pour chaque référence, mesurer ce que l'utilisateur a changé par rapport au réglage auto de LightCraft ; appliquer cet écart (pondéré par ressemblance) par-dessus l'auto de chaque photo, puis le style commun. | **Retenue.** Robuste avec peu d'exemples, explicable, réutilise l'auto existante. |
| B. Viser des statistiques cibles | Mesurer luminance/contraste/couleur des références et forcer chaque photo vers ces chiffres. | Rejetée : aplatit les scènes (anti-objectif n°1). |
| C. Modèle appris (réseau) | Entraîner un modèle « image → réglages » sur les retouches. | Rejetée pour V1 : 10–20 exemples trop peu ; lourd. Piste possible plus tard. |
| D. IA de vision par photo (MCP) | Un agent regarde chaque photo et règle les curseurs. | Rejetée en masse (coût/temps pour 5 000). Possible plus tard sur les seules photos signalées. |

L'utilisateur a validé l'approche A et le découpage V1/V2/V3 (conversation du 2026-12-12).

## 5. Conception

### 5.1 Vocabulaire

- **Base auto** d'une photo : le résultat de `auto_tone` + `auto_wb` (fonctions existantes de
  `lightcraft_pipeline::auto`) calculés sur l'aperçu de la photo.
- **Réglages adaptatifs** : exposition, contraste, hautes lumières, ombres, blancs, noirs, vibrance,
  saturation, température (traitée en mireds), teinte. Ce sont ceux qui varient d'une photo à l'autre.
- **Style** : tout le reste du développement (courbes, mélangeur de couleurs, étalonnage, effets, grain,
  vignettage, profil, N&B, netteté, réduction de bruit…), identique pour toutes les photos.
  Le recadrage, la géométrie, les retouches locales (masques, correcteurs) **ne font pas partie** du style et ne sont jamais copiés.
- **Écart** d'une référence : réglages adaptatifs de l'utilisateur − base auto de cette référence.
- **Empreinte** d'une photo : petit vecteur de caractéristiques normalisées servant à trouver les références qui lui ressemblent :
  - données de prise de vue : log2 ISO, log2 temps de pose, ouverture, heure locale (encodée en cercle), flash ;
  - mesures sur l'aperçu sous balance auto : luminance log-moyenne, plage dynamique (p1/p99 en EV), part écrêtée,
    chroma moyenne, température auto.

### 5.2 Le profil de rendu

Fichier JSON lisible, versionné (`"version": 1`), dans `<bibliothèque>/adaptive-look/profile.json`.
Il contient : l'identifiant des références, pour chacune son empreinte et son écart, le style
(réglages de la **référence maîtresse**), les paramètres (k, seuils), la version de l'algorithme.
La référence maîtresse est la première référence désignée par l'utilisateur (modifiable). Le fichier
est indépendant du binaire : une mise à jour de l'app le relit sans perte.

### 5.3 Commandes (crate engine, enregistrées comme les autres)

Toutes passent par le registre de commandes, donc disponibles à l'identique dans le menu de l'app,
en CLI (`lightcraft-cli run …`), sur le canal de contrôle et en MCP.

- `look.learn {refs, master?}` → lit les réglages des références, calcule base auto, écart et empreinte,
  écrit `profile.json`. Si les références n'ont pas le même style que la maîtresse, avertissement (liste des
  différences), pas d'erreur : le style de la maîtresse s'applique. Refuse s'il y a moins de 3 références, ou si une référence est hors ligne
  (message clair). Ne modifie aucune photo.
- `look.apply {ids?, force?}` → pour chaque photo ciblée (sélection par défaut) :
  1. **Ignorer** les références, et les photos déjà retouchées à la main, sauf `force=true`. Elles sont listées
     comme « ignorées » avec la raison. *Règle (choix du concepteur, prudente)* : l'historique d'une photo est une
     liste d'étapes à libellé libre (`HistoryStep { label, settings }`). Une photo est protégée dès qu'elle a une
     étape autre que « Import adjustments », « Virtual Copy », « Cleared History » ou une étape « Adaptive Look ».
     L'« Auto » manuel (Shift+A) protège aussi. Mieux vaut ignorer trop que d'écraser une retouche.
  2. Photo hors ligne (SSD débranché, fichier absent) → statut « en attente », jamais notée, reprise plus tard.
  3. Base auto + empreinte.
  4. Écart prédit = moyenne des écarts des k=3 références les plus proches (distance euclidienne sur
     l'empreinte standardisée), pondérée par 1/(d+ε).
  5. Réglages = base auto + écart prédit (bornés aux plages des curseurs) + style.
  6. **Contrôle de rendu** : rendu de l'aperçu (512 px) avec ces réglages ; si la part de hautes lumières
     écrêtées dépasse celle de la base auto d'un seuil, réduire l'exposition / augmenter la récupération par
     petites étapes (4 itérations max). C'est la seule boucle « calculer, mesurer, corriger » de la V1.
  7. Mémoriser luminance de sortie et indicateurs pour l'harmonisation et le score.
  Puis harmonisation par séquence (§5.4), score (§5.5), écriture.
  Les modifications sont validées par **paquets de 200 photos**, chacun en une étape d'historique
  « Adaptive Look » (annulable). L'avancement est écrit dans `<bibliothèque>/adaptive-look/run.json` :
  une relance reprend où elle s'était arrêtée (les photos déjà faites pour cette version du profil sont sautées).
  Le travail tourne dans la pile d'activités en arrière-plan existante (`docs/background-tasks.md`),
  avec progression et annulation.
- `look.status` → résumé du dernier passage : traitées, en attente (hors ligne), ignorées, à vérifier.
- `look.validate {refs, holdout}` → apprend sur `refs`, prédit `holdout` (photos que l'utilisateur a
  retouchées), **sans rien modifier**. *Choix du concepteur* : la prédiction reprend le **style de la photo cachée
  elle-même** et ne prédit que les réglages adaptatifs, pour mesurer la prédiction et non une différence de style.
  Elle rapporte par photo : ΔE2000 moyen entre le rendu de l'utilisateur
  et le rendu prédit (aperçu 512 px), écart d'exposition équivalent, écarts par curseur ; et la moyenne.
  Sortie JSON + CSV dans `<bibliothèque>/adaptive-look/validation-<date>.csv`.

### 5.4 Séquences

Photos triées par heure de prise de vue. Nouvelle séquence si l'écart dépasse 90 s ou si la distance GPS
(quand elle existe) dépasse 200 m. Dans une séquence de ≥ 2 photos : chaque photo dont la luminance de
sortie s'écarte de la médiane de la séquence voit cet écart réduit de moitié par l'exposition, au plus
±0,5 EV, **sauf** si son empreinte est très différente (changement de scène voulu, ex. intérieur/extérieur ;
seuil sur la distance d'empreinte). La séquence d'appartenance est enregistrée dans `run.json`.

### 5.5 Score « à vérifier »

Score 0–100 (100 = à regarder en priorité), somme plafonnée de composantes, chacune avec une raison
lisible stockée dans `run.json` :
- correction d'exposition totale > 2 EV par rapport aux réglages « tels que pris » ;
- hautes lumières encore écrêtées après le contrôle de rendu ;
- lumière mixte : désaccord fort entre balance auto et balance « telle que prise » ;
- flou : netteté (variance du laplacien sur l'aperçu) très inférieure à la médiane de la séquence ;
- éloignement : distance à la référence la plus proche au-delà du 95ᵉ centile des distances entre références ;
- données de prise de vue manquantes.
Les photos au-dessus du seuil (défaut 60) reçoivent le mot-clé hiérarchique `Adaptive Look › Review`
(mécanisme de mots-clés existant), plus un mot-clé de tranche (`Adaptive Look › Review › 80-100`, `60-79`).
*Choix du concepteur* : les albums intelligents ne savent pas trier sur un score personnalisé (`SortKey`,
`crates/catalog/src/query.rs`) ; plutôt que de modifier le catalogue ou de détourner les notes/étiquettes de
l'utilisateur, on filtre par tranche. Le tri exact par score est donné par `look.status` (JSON/CSV).
Les seuils exacts sont des valeurs de départ, ajustées avec la validation sur les photos de l'utilisateur.

### 5.6 Interface (V2)

- Menu Photo : « Set as Adaptive Look References », « Learn Adaptive Look », « Apply Adaptive Look »,
  « Adaptive Look Status » (générés depuis le registre de commandes).
- Progression et annulation dans la pile d'activités existante.
- Album intelligent « Adaptive Look › Review » créé au premier passage.
- La progression en arrière-plan demande un peu de code dans `ui-egui` (modèle de `auto_settings.rs` :
  préparer, calculer sur un fil de travail, appliquer) ; accepté.
- Pas de nouveau panneau en V2 (fork minimal). Un panneau dédié (score, raisons, avant/après) est une option V3.

### 5.7 Stockage sur SSD

Organisation recommandée : `SSD/Photos` (originaux, import « sur place »), `SSD/Bibliothèque`
(bibliothèque LightCraft + `adaptive-look/`), `SSD/Exports`. Les fichiers XMP sont écrits à côté des
originaux (fonction existante). Le cache de vignettes vit dans `<bibliothèque>/thumbs`
(`crates/engine/src/library.rs`) avec un plafond en octets : il est donc sur le SSD, aucun réglage à ajouter.
Débranchement en cours de passage : le passage se met en pause proprement, rien n'est corrompu
(écritures par paquets), reprise à la relance. Le nom de volume doit rester stable (`/Volumes/<nom>`) ;
sinon « Find Missing Photos… » existe déjà.

### 5.8 Mises à jour et distribution

- **Fork** sur le compte GitHub de l'utilisateur (privé ou public : au choix de l'utilisateur au moment du fork).
- **Mise à jour intégrée : désactivée dans le fork** (décision de l'utilisateur, option A). L'installateur de
  `craft-update` (rev `b2d2a1e`, `crates/update/src/install.rs`) n'accepte qu'un bundle signé Developer ID par
  l'équipe storytold (`TEAM_ID` codé en dur) : un .dmg du fork, non signé, serait toujours refusé. Et laissée
  active, la vérification proposerait la version officielle, sans le module. On coupe donc la vérification au
  démarrage et la commande manuelle (au plus près de `crates/ui-egui/src/dialogs/updates_ui.rs` /
  `UPDATE_APP`), et on remplace le texte affiché par un lien vers les releases du fork. L'utilisateur est prévenu
  des nouvelles versions par les notifications GitHub (« Watch → Releases ») et installe en glissant l'app.
- **Workflow « release fork »** (GitHub Actions, macOS) : construit le .dmg universel non signé et le publie
  comme release du fork. Déclenché manuellement et par le workflow de synchro.
- **Workflow « synchro hebdomadaire »** : fusionne `storytold/lightcraft` `main` dans une branche, lance la
  compilation et les tests (dont un test de non-régression du rendu adaptatif sur des données synthétiques —
  les photos de l'utilisateur ne sont jamais envoyées sur GitHub), ouvre une pull request. **Rien n'est publié
  ni fusionné sans validation de l'utilisateur** ; en cas d'échec, la PR reste ouverte avec le rapport.
- Nos propres évolutions suivent le même chemin : branche → PR → validation → release.
- Une nouvelle version de l'algorithme ne relance jamais un passage toute seule ; le numéro de version
  du profil permet de savoir quelles photos ont été traitées par quelle version.

### 5.9 Découpage

- **V1** : crate de logique + commandes `look.*` + tests, utilisable en CLI ; validation sur photos d'exemple
  ici, puis sur un échantillon (100–200 photos) de l'utilisateur sur son Mac.
- **V2** : menus dans l'app, redirection des mises à jour, workflows release et synchro, .dmg.
- **V3** (à rediscuter) : exposition pondérée par les visages, masque ciel automatique, reconnaissance de scène
  par modèle, panneau de revue dédié.

## 6. Mesure de la qualité

Protocole : l'utilisateur retouche ~40 photos variées ; 15 servent de références, 25 sont cachées ;
`look.validate` compare. Indicateurs : ΔE2000 moyen par photo, écart d'exposition équivalent.
Repères de départ : ΔE moyen < 5 et |écart d'exposition| < 0,3 EV sur la majorité des photos cachées
(à recalibrer après le premier essai réel). Le même protocole sert à régler k, les poids de l'empreinte et les seuils.

## 7. Décidé par l'utilisateur / laissé au constructeur

**Décidé** : approche A ; mises à jour manuelles (in-app désactivé) ; découpage V1/V2/V3 ; distribution par fork GitHub + .dmg construit par GitHub ;
pas de publication ni fusion sans sa validation ; données sur SSD externe ; les originaux ne sont jamais modifiés.

**Laissé au constructeur** : nom et place exacte du crate dans les couches (probablement entre `pipeline` et
`engine`) ; structure interne ; format exact de `run.json` ; valeurs initiales des seuils ; façon d'obtenir les
mesures de rendu (pipeline CPU sur aperçu) ; détails des workflows GitHub.
