# Adaptive Look (Rendu adaptatif) — V1, command line

*English summary below.*

## Le principe

Vous retouchez à la main quelques photos de référence (10 à 20, de scènes variées). LightCraft retient,
pour chacune, **ce que vous avez changé par rapport à ses réglages automatiques** (exposition, contraste,
hautes lumières, ombres, blancs, noirs, vibrance, saturation, balance des blancs), et le **style** de la
première référence (courbes, couleurs, étalonnage, grain, netteté…). Chaque autre photo reçoit ses propres
réglages automatiques, l'écart moyen des 3 références qui lui ressemblent le plus, puis le style.

Conseil : partez de **Réglages auto (Maj+A)** pour retoucher vos références. L'écart appris sera plus
régulier d'une référence à l'autre, donc mieux transposable.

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
