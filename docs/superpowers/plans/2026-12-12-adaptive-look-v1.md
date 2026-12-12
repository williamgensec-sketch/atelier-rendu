# Rendu adaptatif (Adaptive Look) — V1 — Plan de développement

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**But :** commandes `look.learn`, `look.apply`, `look.status`, `look.validate` utilisables en CLI, qui apprennent un rendu à partir de photos de référence et développent chaque photo avec ses propres réglages.

**Architecture :** un crate de logique pure `crates/look` (`lightcraft-look`, couche L2 : dépend de `develop`, `raster`, `serde`, `chrono`) contient les types, les mesures, la prédiction, les séquences et le score. Les commandes vivent dans `crates/engine/src/cmd/look.rs` (+ sous-modules) : elles chargent les aperçus, appellent `lightcraft_pipeline` (auto, rendu) et écrivent via `Session::develop_op` / `commit`. Aucune modification du catalogue. La progression dans la pile d'activités de l'app et les menus relèvent de la V2 (plan séparé) ; en V1 les commandes tournent en ligne, la reprise étant assurée par `run.json`.

**Tech :** Rust (toolchain du dépôt), `serde_json`, `chrono`, pipeline CPU de LightCraft.

**Spec :** `docs/superpowers/specs/2026-12-12-rendu-adaptatif-design.md` (à lire avant toute tâche).

## Contraintes globales

- Respecter `AGENTS.md` du dépôt : pas d'`unwrap`/`expect`/`panic` hors tests ; `#![forbid(unsafe_code)]` et l'en-tête `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]` à la racine du crate ; `[lints] workspace = true` ; dates via `chrono` uniquement ; tests « relationnels » ; tests d'intégration d'un crate dans `tests/it/main.rs`.
- Nom visible : « Adaptive Look » (anglais). Libellé d'historique exact : `Adaptive Look`.
- Mots-clés hiérarchiques (séparateur `|`, `lightcraft_catalog::keywords::SEP`) : `Adaptive Look|Review`, `Adaptive Look|Review|80-100`, `Adaptive Look|Review|60-79`.
- Dossier de données : `<bibliothèque>/adaptive-look/` (`profile.json`, `run.json`, `validation-<AAAAMMJJ-HHMMSS>.csv`). Si la bibliothèque n'est pas sur disque, paramètre `store` obligatoire (dossier), sinon erreur claire.
- Analyses sur `SourceLevel::Thumb` (512 px) ; rendus de mesure en `RenderRequest::fit(512, 512)`.
- Valeurs de départ (constantes nommées dans `crates/look/src/params.rs`) : `K = 3`, `EPS = 1e-3`, `MIN_REFS = 3`, `CHUNK = 200`, `SEQ_GAP_S = 90`, `SEQ_DIST_M = 200.0`, `HARMONIZE_FACTOR = 0.5`, `HARMONIZE_MAX_EV = 0.5`, `SCENE_CHANGE_DIST = 2.5`, `CLIP_MARGIN = 0.005`, `CLIP_STEP_EV = 0.15`, `CLIP_STEP_HIGHLIGHTS = 10.0`, `CLIP_MAX_ITERS = 4`, `REVIEW_THRESHOLD = 60`.
- Ne jamais modifier un original ; ne jamais écraser une photo protégée sans `force=true`.
- Commits : messages en anglais, terminés par les lignes d'attribution de la session.

## Points de vigilance (Review Focus)

1. **SSD débranché en cours de passage** : une photo dont la source est illisible devient `pending`, n'est ni notée ni modifiée ; une relance la traite. → test `apply_marks_unreadable_photos_pending_and_resumes` (Tâche 7).
2. **Photo sans données de prise de vue** (scan, capture d'écran, pas d'heure) : empreinte complétée par la moyenne des références, séquence à elle seule, composante « données manquantes » dans le score, pas de panique. → test `fingerprint_without_exif_is_imputed_not_nan` (Tâche 3) et `apply_handles_photo_without_capture_time` (Tâche 7).
3. **Nouveau passage avec un profil réappris** : les photos déjà traitées par `Adaptive Look` ne sont pas protégées, sont recalculées, et leurs anciens mots-clés de revue sont retirés. → test `reapply_with_new_profile_updates_and_clears_old_review_keywords` (Tâche 7).
4. **Références ou copies incluses dans la sélection** : les références sont ignorées (raison `reference`). → test `apply_skips_references` (Tâche 7).
5. **Écart prédit qui sort des bornes** : chaque réglage est borné par `lightcraft_develop::controls::find(id).clamp` ; température bornée 2000–50000 K, teinte ±150. → test `apply_delta_clamps_to_control_ranges` (Tâche 1).

---

### Tâche 1 : Mise en place du fork et crate `lightcraft-look` (réglages adaptatifs, style)

**Fichiers :**
- Créer : `crates/look/Cargo.toml`, `crates/look/src/lib.rs`, `crates/look/src/params.rs`, `crates/look/src/adaptive.rs`, `crates/look/src/style.rs`, `crates/look/tests/it/main.rs`, `crates/look/tests/it/adaptive.rs`
- Modifier : `Cargo.toml` (racine : membre + `lightcraft-look = { path = "crates/look" }` dans `[workspace.dependencies]`), `xtask/src/layers.rs` (`("look", Class::Layer(2))`)

**Interfaces :**
- Produit :
  - `pub struct Adaptive { exposure, contrast, highlights, shadows, whites, blacks, vibrance, saturation, mired, tint: f64 }` (`Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize`), avec `impl Add/Sub/Mul<f64>`.
  - `pub fn extract(s: &DevelopSettings) -> Adaptive` (mired = 1e6 / `s.wb.temp`).
  - `pub fn apply(s: &mut DevelopSettings, a: &Adaptive)` : écrit et borne (ids `light.exposure`, `light.contrast`, `light.highlights`, `light.shadows`, `light.whites`, `light.blacks`, `color.vibrance`, `color.saturation` via `controls::find(id).clamp` ; temp = 1e6/mired bornée 2000–50000 ; tint bornée ±150 ; `s.wb.mode = WbMode::Custom`). L'appelant moteur doit appeler `lightcraft_pipeline::local::normalize_wb(d, &info)` avant (`apply` ne le fait pas : `look` ne dépend pas de `pipeline`).
  - `pub fn copy_style(target: &mut DevelopSettings, master: &DevelopSettings)` : copie `profile, treatment, curve, mixer, point_colors, bw_mix, grading, effects, vignette, grain, detail, calibration, channel_mixer, disabled_sections` ; ne touche pas `version, process, wb, light, color, hdr, optics, geometry, crop, orientation, masks, spots, red_eye, lens_blur, enhance`.
  - `pub fn style_differences(a: &DevelopSettings, b: &DevelopSettings) -> Vec<&'static str>` : noms des champs de style qui diffèrent.

- [ ] **Étape 1 : Fork et branche.** `gh api -X POST repos/storytold/lightcraft/forks` (compte de l'utilisateur), ajouter le remote `fork`, créer la branche `adaptive-look-v1` depuis `main`, y copier la spec et ce plan sous `docs/superpowers/`, commit `docs: adaptive look design and V1 plan`.
- [ ] **Étape 2 : Tests en échec** dans `tests/it/adaptive.rs` :
  - `extract_then_apply_round_trips` : réglages arbitraires dans les bornes → `apply(extract(s))` sur des réglages par défaut redonne les mêmes valeurs (écart < 1e-6, température < 0,5 K).
  - `apply_delta_clamps_to_control_ranges` : `Adaptive { exposure: 9.0, highlights: -300.0, mired: 1.0, tint: 400.0, .. }` → exposition = 5, hautes lumières = -100, temp = 50000, tint = 150.
  - `copy_style_keeps_light_and_crop` : maîtresse avec grain et courbe, cible avec exposition 1,2 et recadrage → la cible a le grain et la courbe de la maîtresse, garde son exposition et son recadrage.
  - `style_differences_names_changed_groups` : deux réglages ne différant que par `grain` → `["grain"]`.
- [ ] **Étape 3 :** `cargo test -p lightcraft-look` → échec (symboles absents).
- [ ] **Étape 4 :** Implémenter `adaptive.rs`, `style.rs`, `params.rs` (toutes les constantes des Contraintes globales).
- [ ] **Étape 5 :** `cargo test -p lightcraft-look` → PASS ; `cargo xtask layers` et `cargo xtask roots` → OK.
- [ ] **Étape 6 :** Commit `look: adaptive settings and style copy`.

### Tâche 2 : Mesures (scène, rendu, ΔE2000)

**Fichiers :** Créer `crates/look/src/measure.rs`, `crates/look/tests/it/measure.rs`.

**Interfaces :**
- Produit :
  - `pub struct SceneStats { log_mean_ev: f64, range_ev: f64, clipped: f64, chroma: f64 }` — depuis une image linéaire `&Rgb32f` : luminance Rec.709 ; `log_mean_ev` = log2(moyenne géométrique / 0,18) ; `range_ev` = log2(p99/p1) (planchers à 1e-6) ; `clipped` = part de pixels dont un canal ≥ 0,99 ; `chroma` = moyenne de (max−min)/(max+1e-6).
  - `pub fn scene_stats(img: &Rgb32f) -> SceneStats`
  - `pub struct RenderStats { log_mean: f64, clipped: f64, sharpness: f64 }` — depuis `&Rgba8` (sRGB) : `log_mean` = log2 de la moyenne géométrique de la luminance linéarisée ; `clipped` = part de pixels avec un canal ≥ 254 ; `sharpness` = variance du laplacien 3×3 sur la luma.
  - `pub fn render_stats(img: &Rgba8) -> RenderStats`
  - `pub fn delta_e_2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64`, `pub fn srgb8_to_lab(px: [u8; 3]) -> [f64; 3]` (D65), `pub fn mean_delta_e(a: &Rgba8, b: &Rgba8) -> Option<f64>` (`None` si tailles différentes).

- [ ] **Étape 1 : Tests en échec :**
  - `delta_e_2000_matches_reference_pair` : (50, 2.6772, −79.7751) vs (50, 0, −82.7485) → 2.0425 ± 1e-4 (paire n°1 des données de test publiées de Sharma et al.).
  - `brighter_image_has_higher_log_mean` (scène et rendu), `blown_image_reports_more_clipping`, `blurred_image_is_less_sharp` (damier vs même damier flouté par moyenne 5×5), `identical_renders_have_zero_delta_e`.
- [ ] **Étape 2 :** `cargo test -p lightcraft-look measure` → échec.
- [ ] **Étape 3 :** Implémenter `measure.rs`.
- [ ] **Étape 4 :** `cargo test -p lightcraft-look` → PASS.
- [ ] **Étape 5 :** Commit `look: scene and render measurements, CIEDE2000`.

### Tâche 3 : Empreinte, profil, prédiction

**Fichiers :** Créer `crates/look/src/fingerprint.rs`, `crates/look/src/profile.rs`, `crates/look/tests/it/predict.rs`.

**Interfaces :**
- Consomme : `Adaptive` (T1), `SceneStats` (T2).
- Produit :
  - `pub struct Exif { iso: Option<u32>, exposure_s: Option<f64>, aperture: Option<f32>, captured: Option<String>, flash: Option<bool> }`
  - `pub struct Fingerprint { values: [Option<f64>; N], missing_exif: bool }` avec `pub const N: usize = 11` et l'ordre : log2 ISO, log2 pose, log2 ouverture, sin(heure), cos(heure), flash (0/1), `log_mean_ev`, `range_ev`, `clipped`, `chroma`, mired auto. Heure lue avec `chrono::NaiveDateTime::parse_from_str(captured, "%Y-%m-%dT%H:%M:%S")` (secondes optionnelles : essayer aussi `%Y-%m-%dT%H:%M`).
  - `pub fn fingerprint(exif: &Exif, scene: &SceneStats, auto_mired: f64) -> Fingerprint`
  - `pub struct Reference { id: u64, fingerprint: Fingerprint, delta: Adaptive }`
  - `pub struct Profile { version: u32 /* = 1 */, algorithm: u32 /* = 1 */, master: u64, style: DevelopSettings, references: Vec<Reference>, mean: [f64; N], std: [f64; N], k: usize }` (`Serialize, Deserialize`) ; `pub fn Profile::build(master: u64, style: DevelopSettings, refs: Vec<Reference>) -> Profile` (moyenne/écart-type par composante sur les références présentes ; écart-type nul ou absent → 1) ; `pub fn Profile::id(&self) -> String` (hash hexadécimal stable du JSON).
  - `pub fn Profile::standardize(&self, f: &Fingerprint) -> [f64; N]` (valeur absente → 0, i.e. la moyenne).
  - `pub struct Prediction { delta: Adaptive, nearest: f64 /* distance à la plus proche */ }` ; `pub fn Profile::predict(&self, f: &Fingerprint) -> Prediction` : k plus proches (distance euclidienne standardisée), poids 1/(d+EPS), moyenne pondérée des écarts.
  - `pub fn Profile::far_threshold(&self) -> f64` : 95ᵉ centile des distances entre paires de références (au moins 1 paire ; sinon `f64::INFINITY`).

- [ ] **Étape 1 : Tests en échec :**
  - `predict_returns_exact_delta_on_a_reference` : prédire l'empreinte d'une référence → son écart (±1e-3).
  - `predict_prefers_similar_references` : 3 références « nuit » (écart exposition −0,5) et 3 « jour » (+0,3) → une empreinte proche des nuits prédit un écart < 0.
  - `fingerprint_without_exif_is_imputed_not_nan` : `Exif` vide → `missing_exif == true`, `standardize` sans NaN, `predict` fini.
  - `profile_survives_json_round_trip` : `serde_json` aller-retour → égal, même `id()`.
- [ ] **Étape 2 :** lancer → échec. **Étape 3 :** implémenter. **Étape 4 :** `cargo test -p lightcraft-look` → PASS.
- [ ] **Étape 5 :** Commit `look: fingerprints, profile and k-nearest prediction`.

### Tâche 4 : Séquences et harmonisation

**Fichiers :** Créer `crates/look/src/sequence.rs`, `crates/look/tests/it/sequence.rs`.

**Interfaces :**
- Produit :
  - `pub struct SeqItem { id: u64, captured: Option<String>, gps: Option<(f64, f64)>, std_fp: [f64; N], log_mean: f64 }`
  - `pub fn sequences(items: &[SeqItem]) -> Vec<Vec<u64>>` : tri par heure ; nouvelle séquence si écart > `SEQ_GAP_S` ou distance haversine > `SEQ_DIST_M` (si les deux GPS existent) ; photo sans heure → séquence à elle seule.
  - `pub fn harmonize(items: &[SeqItem], seqs: &[Vec<u64>]) -> HashMap<u64, f64>` : correction d'exposition (EV) par photo ; dans une séquence ≥ 2, cible = médiane de `log_mean` ; correction = −`HARMONIZE_FACTOR`·(log_mean − médiane), bornée ±`HARMONIZE_MAX_EV` ; 0 si la distance de `std_fp` au médoïde de la séquence > `SCENE_CHANGE_DIST`.

- [ ] **Étape 1 : Tests en échec :** `photos_minutes_apart_split_into_sequences` (0 s, 30 s, 60 s, 10 min → 2 séquences) ; `far_gps_splits_sequence` ; `photo_without_time_is_alone` ; `harmonize_pulls_outlier_toward_median_but_not_past_it` (correction de signe opposé à l'écart, |correction| ≤ 0,5 et < |écart|) ; `harmonize_leaves_scene_change_alone`.
- [ ] **Étape 2 :** échec. **Étape 3 :** implémenter. **Étape 4 :** PASS.
- [ ] **Étape 5 :** Commit `look: capture sequences and exposure harmonization`.

### Tâche 5 : Score « à vérifier »

**Fichiers :** Créer `crates/look/src/score.rs`, `crates/look/tests/it/score.rs`.

**Interfaces :**
- Produit :
  - `pub enum Reason { BigCorrection, Clipped, MixedLight, Blurry, FarFromReferences, MissingExif }` (`Serialize` en camelCase) avec `pub fn text(&self) -> &'static str` (phrase anglaise courte, ex. « exposure corrected by more than 2 EV »).
  - `pub struct ScoreInput { final_exposure: f64, clipped: f64, auto_mired: f64, as_shot_mired: f64, sharpness: f64, seq_median_sharpness: Option<f64>, nearest: f64, far_threshold: f64, missing_exif: bool }`
  - `pub struct Score { value: u8, reasons: Vec<Reason> }` ; `pub fn score(i: &ScoreInput) -> Score` — poids : BigCorrection 35 (|final_exposure| > 2), Clipped 25 (clipped > 0,01), MixedLight 20 (|auto − as-shot| > 40 mireds), Blurry 30 (sharpness < 0,35 × médiane, séquence ≥ 3), FarFromReferences 25 (nearest > far_threshold), MissingExif 10 ; somme plafonnée à 100.
  - `pub fn review_keywords(score: u8) -> Vec<String>` : vide si < `REVIEW_THRESHOLD`, sinon `Adaptive Look|Review` + tranche (`80-100` ou `60-79`).

- [ ] **Étape 1 : Tests en échec :** `clean_photo_scores_low_with_no_reasons` ; `each_problem_adds_its_reason` ; `score_is_capped_at_100` ; `review_keywords_follow_bands` (59 → [], 60 → 2 mots-clés dont `…|60-79`, 85 → `…|80-100`).
- [ ] **Étape 2 :** échec. **Étape 3 :** implémenter. **Étape 4 :** PASS.
- [ ] **Étape 5 :** Commit `look: review score and keyword bands`.

### Tâche 6 : Moteur — analyse d'une photo, stockage, `look.learn`

**Fichiers :**
- Créer : `crates/engine/src/cmd/look.rs` (déclaration des commandes), `crates/engine/src/cmd/look/analyze.rs`, `crates/engine/src/cmd/look/store.rs`, `crates/engine/src/tests/look.rs`
- Modifier : `crates/engine/Cargo.toml` (dépendance `lightcraft-look`), `crates/engine/src/cmd.rs` (`mod look;` + `v.extend(look::specs());` à côté de `develop::specs()`), `crates/engine/src/tests.rs` ou `tests/mod` (déclarer `mod look;`)

**Interfaces :**
- Consomme : tout `lightcraft-look` ; `Session::source_now(id, SourceLevel::Thumb) -> Result<Arc<Rgb32f>, String>`, `Session::source_info(id)`, `Session::develop_of(id)`, `lightcraft_pipeline::auto::{auto_tone, auto_wb, current_wb}`, `lightcraft_pipeline::render(&src, &info, &s, &RenderRequest::fit(512, 512)) -> Rendered` (`.image: Rgba8`), `lightcraft_pipeline::local::normalize_wb`.
- Produit :
  - `pub(crate) struct Analysis { id: PhotoId, src: Arc<Rgb32f>, info: SourceInfo, base: DevelopSettings /* défaut + WB auto + tonalité auto */, base_adaptive: Adaptive, fingerprint: Fingerprint, base_render: RenderStats, as_shot_mired: f64, auto_mired: f64 }`
  - `pub(crate) fn analyze(s: &mut Session, id: PhotoId) -> Result<Analysis, String>` (Err = illisible/hors ligne). Base : `DevelopSettings::default()`, `normalize_wb`, WB = `auto_wb`, puis `auto_tone` sur ce réglage et recopie des 8 champs comme dans `develop.auto`.
  - `pub(crate) fn render_stats_of(a: &Analysis, d: &DevelopSettings) -> RenderStats`
  - `pub(crate) fn store_dir(s: &Session, p: &Value) -> Result<PathBuf>` : `store` si fourni (vérifié avec `check_write_target` sur le fichier visé), sinon `<library.dir>/adaptive-look` si `library.on_disk`, sinon `bad(.., "Adaptive Look needs a library saved on disk, or a `store` folder")`. Crée le dossier.
  - `pub(crate) fn read_profile / write_profile / read_run / write_run` (écriture atomique : fichier temporaire + renommage).
  - `pub(crate) fn is_protected(photo: &Photo) -> Option<&'static str>` : `Some("edited")` si l'historique contient une étape dont le libellé n'est ni `Import adjustments`, `Virtual Copy`, `Cleared History`, ni `Adaptive Look`.
  - Commande `look.learn {refs: [ids], master?: id, store?}` → `{profile, references: n, styleWarnings: [{id, fields}]}` ; refuse < `MIN_REFS` et toute référence illisible (liste des ids).

- [ ] **Étape 1 : Tests en échec** dans `crates/engine/src/tests/look.rs` (session avec photos de démo : `crate::demo::load(&mut s)`, stockage dans `std::env::temp_dir().join(format!("lc-look-{tag}-{}", std::process::id()))`) :
  - `learn_writes_profile_with_one_reference_per_ref` : 4 photos de démo retouchées (`develop.set light.exposure`, grain sur la maîtresse) → `profile.json` existe, 4 références, `master` = 1ʳᵉ.
  - `learn_refuses_fewer_than_three_references` → erreur, aucun fichier.
  - `learn_warns_when_reference_styles_differ` → `styleWarnings` non vide.
  - `learn_without_disk_library_or_store_is_refused`.
  - `is_protected_ignores_import_and_adaptive_steps` (photo avec étapes `Import adjustments` + `Adaptive Look` → None ; + `Exposure` → Some).
- [ ] **Étape 2 :** `cargo test -p lightcraft-engine look` → échec.
- [ ] **Étape 3 :** Implémenter `store.rs`, `analyze.rs`, `look.learn`.
- [ ] **Étape 4 :** `cargo test -p lightcraft-engine look` → PASS.
- [ ] **Étape 5 :** Commit `engine: look.learn and per-photo analysis`.

### Tâche 7 : `look.apply`

**Fichiers :** Créer `crates/engine/src/cmd/look/apply.rs` ; modifier `cmd/look.rs`, `tests/look.rs`.

**Interfaces :**
- Consomme : T1–T6.
- Produit : commande `look.apply {ids?, force?, store?}` (cibles = `s.targets(p)`, sélection par défaut) → `{processed, pending: [ids], skipped: [{id, reason: reference|edited|done}], review: n}`.
  - `run.json` : `{ profileId, photos: { "<id>": { status: done|pending|skipped, reason?, score?, reasons?: [Reason], sequence?: n } } }`.
  - Passe 1 (analyse, sans écriture) : pour chaque cible non ignorée → `analyze` ; Err → `pending`. Réglages = base + `predict().delta` (via `apply`) + `copy_style(profile.style)` en partant des réglages **actuels** de la photo pour les champs non copiés (recadrage, géométrie, optique conservés). Contrôle d'écrêtage : tant que `clipped > base_render.clipped + CLIP_MARGIN` et itérations < `CLIP_MAX_ITERS` → exposition −`CLIP_STEP_EV`, hautes lumières −`CLIP_STEP_HIGHLIGHTS`, re-mesure.
  - Passe 2 : `sequences` + `harmonize` (correction ajoutée à l'exposition, bornée), re-mesure si correction ≠ 0, puis `score`.
  - Passe 3 : par paquets de `CHUNK`, un `Op::Batch` avec libellé `Adaptive Look` (via `develop_op`) ; mots-clés via `photo.setMeta {ids, removeKeywords: [anciens Adaptive Look|Review*], addKeywords: review_keywords(score)}` ; `write_run` après chaque paquet.
  - « déjà faite » = `run.json` donne `done` pour le même `profileId` et `force` absent → `skipped: done`. Une photo dont la seule retouche est `Adaptive Look` n'est pas protégée.

- [ ] **Étape 1 : Tests en échec :**
  - `apply_gives_different_settings_to_differently_exposed_photos` : deux scènes de démo de luminance nettement différente (choisir par `scene_stats`) → expositions finales différentes, et l'écart de `RenderStats::log_mean` entre leurs rendus finaux est plus petit qu'entre leurs rendus « tels que pris » (réglages par défaut).
  - `apply_skips_references` ; `apply_skips_hand_edited_unless_forced`.
  - `apply_marks_unreadable_photos_pending_and_resumes` : photo `Source::File` vers un chemin inexistant → `pending`, aucune étape d'historique ; puis chemin rendu valide (fichier JPEG de test écrit dans le dossier temporaire) → relance → `done`.
  - `apply_is_one_history_step_per_chunk_and_undoable` : `edit.undo` remet les réglages d'avant.
  - `apply_handles_photo_without_capture_time`.
  - `reapply_with_new_profile_updates_and_clears_old_review_keywords`.
  - `apply_writes_review_keywords_for_high_scores` (photo forcée floue/écrêtée → mot-clé `Adaptive Look|Review` présent).
- [ ] **Étape 2 :** échec. **Étape 3 :** implémenter. **Étape 4 :** `cargo test -p lightcraft-engine look` → PASS.
- [ ] **Étape 5 :** Commit `engine: look.apply with sequences, review score and resume`.

### Tâche 8 : `look.status` et `look.validate`

**Fichiers :** Créer `crates/engine/src/cmd/look/report.rs` ; modifier `cmd/look.rs`, `tests/look.rs`.

**Interfaces :**
- Produit :
  - `look.status {store?}` (lecture seule) → `{profileId, done, pending, skipped, review, photos: [{id, score, reasons, sequence}] /* triées par score décroissant */}` + écrit `status.csv` (id, fichier, score, raisons) dans le dossier de données.
  - `look.validate {refs, holdout, store?}` (lecture seule sur le catalogue) → `{meanDeltaE, meanExposureGapEv, photos: [{id, deltaE, exposureGapEv, sliders: {exposure, contrast, …}}]}` + `validation-<AAAAMMJJ-HHMMSS>.csv`. Prédiction = réglages actuels de la photo cachée, dont seuls les 10 réglages adaptatifs sont remplacés par base + écart prédit (style de la photo cachée conservé). `exposureGapEv` = différence de `RenderStats::log_mean` entre rendu prédit et rendu de l'utilisateur.

- [ ] **Étape 1 : Tests en échec :** `status_sorts_by_score_descending` ; `validate_reports_lower_error_for_consistent_editor` (l'« utilisateur » simulé applique un écart constant +0,4 EV sur l'auto → ΔE moyen plus faible qu'avec un écart aléatoire ±1,5 EV) ; `validate_does_not_change_any_photo`.
- [ ] **Étape 2 :** échec. **Étape 3 :** implémenter. **Étape 4 :** PASS.
- [ ] **Étape 5 :** Commit `engine: look.status and look.validate`.

### Tâche 9 : Bout en bout en CLI, performance, vérifications, PR sur le fork

**Fichiers :** Créer `docs/adaptive-look.md` (mode d'emploi CLI en français et anglais : organisation SSD, commandes, protocole de validation) ; aucun code produit sauf correctifs.

- [ ] **Étape 1 :** `cargo build --release -p lightcraft-cli`, puis sur une bibliothèque de démo copiée en disque : `lightcraft-cli run --library <tmp> look.learn 'refs=[…]' look.apply look.status` → JSON sans erreur, `run.json` et `status.csv` présents.
- [ ] **Étape 2 :** Mesure de temps par photo (moyenne sur ≥ 20 photos) notée dans `docs/adaptive-look.md` avec la machine ; si l'extrapolation à 5 000 photos dépasse 30 min sur ce conteneur, le signaler (le Mac Apple Silicon sera plus rapide ; parallélisation = tâche de suivi).
- [ ] **Étape 3 :** `cargo xtask ci --quick` → vert (ou échecs préexistants sur `main` identifiés et cités).
- [ ] **Étape 4 :** Push `adaptive-look-v1` sur le fork ; ouvrir une **pull request en brouillon sur le fork** (base `main` du fork, jamais `storytold/lightcraft`) via `gh api repos/<fork>/pulls -f head=adaptive-look-v1 -f base=main -F draft=true`, description : ce qui a tourné, ce qui n'a pas tourné.
