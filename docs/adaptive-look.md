# Adaptive Look (Rendu adaptatif)

*English summary below.*

## Le principe

Vous retouchez à la main quelques photos de référence (10 à 20, de scènes variées). LightCraft retient,
pour chacune, **ce que vous avez changé par rapport à ses réglages automatiques** (exposition, contraste,
hautes lumières, ombres, blancs, noirs, vibrance, saturation, balance des blancs), et le **style** de la
première référence (courbes, couleurs, étalonnage, grain, netteté…). Chaque autre photo reçoit ses propres
réglages automatiques, l'écart moyen des 3 références qui lui ressemblent le plus, puis le style.

Conseil : partez de **Réglages auto (Maj+A)** pour retoucher vos références. L'écart appris sera plus
régulier d'une référence à l'autre, donc mieux transposable.

## Installer et mettre à jour l'app

1. Ouvrez la page **Releases** de votre copie GitHub (`atelier-rendu`) et téléchargez le dernier
   `lightcraft-…-macos-universal.dmg`.
2. Ouvrez le .dmg et glissez **LightCraft** dans **Applications** (remplacez l'ancienne version si besoin ;
   vos bibliothèques et réglages ne sont pas touchés).
3. Premier lancement : l'app n'est pas signée par Apple, macOS la bloque. Allez dans
   **Réglages Système › Confidentialité et sécurité**, en bas : **« Ouvrir quand même »**, puis confirmez.
   À refaire une fois par nouvelle version. (Sur macOS 15, le clic droit › Ouvrir ne suffit plus.)
4. Mises à jour : sur la page GitHub de la copie, **Watch › Custom › Releases** pour être prévenu par
   e-mail. Dans l'app, **Aide › Rechercher des mises à jour…** ouvre la page Releases : la mise à jour
   automatique de LightCraft est coupée dans cette version, elle installerait la version officielle, sans
   le rendu adaptatif.

## Dans l'application

1. **Apprendre** : sélectionnez vos photos de référence retouchées (au moins 3, idéalement 10 à 20),
   cliquez celle dont le style (courbes, couleurs, grain…) doit servir à toutes pour qu'elle soit la photo
   active, puis **Photo › Learn Adaptive Look from Selection**.
2. **Appliquer** : sélectionnez les photos à développer (**Cmd+A** pour toutes), puis
   **Photo › Apply Adaptive Look**. Le travail se fait en arrière-plan : une ligne « Applying Adaptive Look »
   apparaît en haut à gauche avec la progression et une **✕** pour arrêter. Vous pouvez continuer à trier ;
   une photo que vous retouchez pendant le passage garde votre retouche. Le passage a deux temps : il
   analyse d'abord toutes les photos (première moitié de la barre), puis les écrit par paquets de 200
   (seconde moitié). Arrêté ou interrompu pendant l'écriture, il garde les paquets déjà écrits et reprend
   la suite la fois suivante ; arrêté pendant l'analyse, il n'a encore rien écrit et repart du début.
3. **Vérifier** : l'album intelligent **« Adaptive Look – Review »** (créé au premier passage) réunit les
   photos à regarder. **Photo › Adaptive Look Status** affiche le bilan.

Les mêmes commandes existent en ligne de commande, ci-dessous.

## Contraste et profondeur

En plus des écarts de curseurs, l'apprentissage relève l'**effet** de tes retouches sur chaque
référence : la répartition des tons (noirs, ombres, tons moyens, hautes lumières, blancs) et le
contraste local à deux échelles (détails fins, grands volumes). À l'application, l'app peut ajuster
photo par photo **Contraste, Noirs, Blancs, Clarté, Correction du voile** et l'**intensité de la
courbe des tonalités** pour retrouver cet effet, plutôt que de recopier les mêmes valeurs :

- la courbe garde toujours la forme de celle de la photo maître ; seule son intensité varie, de
  ±15 % au plus (chaque point s'éloigne ou se rapproche de la diagonale dans la même proportion) ;
- chaque curseur reste à ±30 de la prédiction (±25 pour le voile) ; exposition, ombres et hautes
  lumières restent celles de la prédiction ;
- un pas n'est gardé que s'il ne brûle pas plus les hautes lumières ni ne bouche plus les noirs que
  le réglage automatique (plus une petite marge) ;
- une photo qui reste loin de l'effet visé va dans l'album « à revoir » (raison : contraste ou
  profondeur encore loin des références).

**L'ajustement ne s'active que s'il aide.** À l'apprentissage, l'app prédit chaque référence à partir
des autres, avec et sans ajustement, et compare les rendus à tes vraies retouches. Elle ne l'active
que s'il rapproche d'au moins 3 %. La réponse de `look.learn` l'indique (`contrastFit.on`, et les
écarts `deltaEWithout` / `deltaEWith`). `look.validate` donne aussi `meanDeltaEWithoutContrastFit`
pour comparer. Si tu retouches surtout avec les mêmes mouvements de curseurs d'une photo à l'autre,
les écarts appris suffisent déjà et l'ajustement reste éteint ; il sert quand tu règles le contraste
photo par photo pour obtenir la même intensité.

Un profil appris avant cette version n'a pas ces mesures : relance l'apprentissage pour en profiter.

## Organisation recommandée sur le SSD

```
SSD/Photos/          originaux (import « Ajouter sur place »)
SSD/Bibliothèque/    bibliothèque LightCraft ; le rendu adaptatif écrit dans adaptive-look/
SSD/Exports/
```

## Les commandes

```sh
CLI=lightcraft-cli
LIB=/Volumes/MonSSD/Bibliothèque

# 1. apprendre (ids des références ; la première donne le style)
$CLI run --library "$LIB" look.learn 'refs=[12,57,203,411,980]'

# 2. tester sur des photos retouchées à la main mais cachées au système
$CLI run --library "$LIB" look.validate 'refs=[12,57,203]' 'holdout=[411,980]'

# 3. appliquer (sans ids : la sélection ; ici une liste)
$CLI run --library "$LIB" look.apply 'ids=[1,2,3,4]'

# 4. bilan : photos à vérifier, triées par score (écrit aussi status.csv)
$CLI run --library "$LIB" look.status
```

- Les photos **déjà retouchées à la main** ne sont jamais modifiées (`force=true` pour passer outre), y compris celles dont les réglages viennent d’un fichier XMP, d’un historique effacé ou d’une copie virtuelle. Les copies virtuelles d’une référence sont ignorées.
- Les photos **illisibles** (SSD débranché) sont « en attente » : relancez `look.apply`, seules elles
  et les nouvelles sont traitées.
- Chaque paquet de 200 photos est **une étape d'historique « Adaptive Look »**, annulable.
- Les photos à vérifier reçoivent le mot-clé `Adaptive Look|Review` (+ `…|80-100` ou `…|60-79`).
  `reviewThreshold=…` change le seuil (60 par défaut).

## Fichiers (`<bibliothèque>/adaptive-look/`)

| Fichier | Contenu |
|---|---|
| `profile.json` | le rendu appris : références, écarts, style |
| `run.json` | état de chaque photo : `done`, `pending`, `skipped`, score, raisons, séquence |
| `status.csv` | bilan trié par score |
| `validation-AAAAMMJJ-HHMMSS.csv` | résultats de `look.validate` (ΔE2000, écart d'exposition) |

## Mesure de vitesse

Conteneur Linux, 4 cœurs, rendu CPU, bibliothèque de démonstration (scènes procédurales) :
`look.apply` sur 20 photos en 5,5 s, soit **≈ 0,28 s par photo, ≈ 23 min pour 5 000**.
À remesurer sur Mac avec de vrais RAW sur SSD (le décodage RAW change la donne).

---

## English summary

`look.learn {refs, master?, store?}` learns, from photos developed by hand, how each differs from its
automatic settings, plus the master's style. `look.apply {ids?, force?, reviewThreshold?, store?}`
develops each photo with its own automatic settings plus the deltas of its 3 nearest references (by a
fingerprint of capture data and scene measures), harmonizes exposure within capture sequences (90 s /
200 m), checks highlights, scores photos for review and writes one undoable history step per 200
photos; unreadable photos stay pending for the next run. `look.status` lists results by score;
`look.validate {refs, holdout}` measures prediction error against the person's own edits without
changing anything. Data lives in `<library>/adaptive-look/` (or `store`).
