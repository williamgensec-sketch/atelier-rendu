# Adaptive Look V2 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Use the Adaptive Look from the Mac app: Photo menu entries, a background run with progress and cancel, a review smart album, the in-app updater pointed at the fork's releases, and GitHub workflows that build the .dmg and propose the weekly upstream sync.

**Architecture:** `look.apply` is split into a Session-free job, so the CLI runs it inline and the app runs it on a worker thread, applying each finished chunk on the UI thread between frames (the `auto_settings.rs` / `export_task.rs` pattern). Menus come from the command registry (`cmd!` menu field). The updater is not removed: every entry to it is gated, as Nightly already does (`channel::is_nightly`). Workflows are a separate branch and PR (AGENTS rule 17).

**Tech Stack:** Rust (engine L4, ui-egui L5, egui), GitHub Actions (macOS runner, `packaging/macos/package.sh`, `gh`).

**Spec:** `docs/superpowers/specs/2026-12-12-rendu-adaptatif-design.md` (§5.6 interface, §5.8 updates and distribution, §5.9 phasing). V1 plan: `docs/superpowers/plans/2026-12-12-adaptive-look-v1.md`.

## Global Constraints

- Nothing is published or merged without the user's validation; PRs go to `williamgensec-sketch/atelier-rendu` only, never to `storytold/lightcraft`.
- Originals are never modified; photos edited by hand are never overwritten (`is_protected`, V1); the user's photos never go to GitHub.
- No new panel in V2 (spec §5.6). Progress goes in the activity stack only (`docs/background-tasks.md`): no progress window or toast of our own; a toast at the end is fine.
- Feature PRs do not touch `.github/workflows/` (AGENTS rule 17): Task 6 is its own branch and PR.
- User-visible text goes through the translation system with English as the key; add English only (AGENTS rule 16, which outranks the "add it to every catalog" line in `docs/background-tasks.md`).
- No `unwrap`/`expect`/`panic` outside tests; `[lints] workspace = true`; relational tests; `cargo xtask layers` stays green (ui-egui may use engine, not the reverse).
- Releases are unsigned (ad-hoc): `craft-update` only installs bundles signed by storytold's team, so the in-app updater must never offer the official build (spec §5.8, user's option A).
- Fork releases page: `https://github.com/williamgensec-sketch/atelier-rendu/releases`.

## Review Focus

1. The person edits a photo while a background run is going → that photo keeps the edit; the chunk applies the others (test in Task 1).
2. The person opens another library during a run → no chunk lands in the new library; the run stops (test in Task 4).
3. Cancel or Quit mid-run → chunks already applied stay applied and saved, `run.json` resumes the rest next time (tests in Tasks 1 and 4).
4. The drive is unplugged mid-run → its photos become pending, the run finishes the others (V1 test kept green through Task 1's refactor; Task 1 adds the Session-free path's own case).
5. Apply chosen twice, or while one runs → the second is refused with a message, not a second worker (test in Task 4).

---

### Task 1: Session-free apply job

**Files:**
- Create: `crates/engine/src/look_job.rs` (pub module `lightcraft_engine::look_job`)
- Modify: `crates/engine/src/lib.rs` (`pub mod look_job;`), `crates/engine/src/cmd/look/apply.rs` (becomes prepare + run + apply inline), `crates/engine/src/cmd/look/analyze.rs` (analysis from a loaded source without `&mut Session`)
- Test: `crates/engine/src/tests/look.rs`

**Interfaces:**
- Consumes: V1 `analyze`, `develop`, `harmonize_chunk`, `store::{Run, Entry}`, `is_protected`, `is_done`.
- Produces:
  - `pub struct ApplyJob` (Send; holds profile, threshold, chunk size, and per photo: id, `SourceRef` at `SourceLevel::Thumb`, `SourceInfo`, `Arc<DevelopSettings>` as read, `Meta`, captured).
  - `pub fn prepare(s: &mut Session, p: &Value) -> Result<(ApplyJob, Prepared)>` where `Prepared { skipped: Vec<(u64, String)>, library: u64 /* library_generation */, dir: PathBuf }`; prepare writes skipped entries to `run.json`.
  - `pub struct Chunk { pub photos: Vec<ChunkPhoto>, pub pending: Vec<(PhotoId, String)> }`, `ChunkPhoto { id, before: Arc<DevelopSettings>, settings: DevelopSettings, entry: store::Entry, keywords: Vec<String> }`.
  - `impl ApplyJob { pub fn len(&self) -> usize; pub fn run(self, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64), emit: &mut dyn FnMut(Chunk)) }` — pass 1 decodes in parallel batches of `BATCH` (rayon over `SourceRef::load_source`, `info_or`), then sequences, harmonizing and scores; emits one `Chunk` per `chunk` photos; stops between batches when `cancel` is set (chunks already emitted stand).
  - `pub fn apply_chunk(s: &mut Session, prep: &Prepared, chunk: Chunk) -> Result<ChunkOutcome>`, `ChunkOutcome { processed: usize, review: usize, changed: Vec<u64> }`: refuses (Err) when `library_generation() != prep.library`; skips each photo whose current settings `!=` `before` (entry `skipped`, reason `changed`); commits the rest as one `Op::Batch` labelled `LABEL`, `persist()`, then writes `run.json`.
  - `pub chunk: usize` on `ApplyJob` (default `CHUNK`), settable so tests use small chunks.

- [ ] **Step 1: Write the failing tests** in `tests/look.rs`:
  - `apply_job_leaves_photos_edited_during_the_run` — prepare on 3 demo targets (refs from `with_refs(3)`), then `develop.set` one target's `light.shadows` to 40, run, apply every chunk: that photo's shadows stay 40, its `run.json` entry is `skipped`/`changed`, the two others end with last history label `Adaptive Look`.
  - `apply_job_cancelled_keeps_applied_chunks_and_resumes` — `chunk = 2`, 6 targets, set `cancel` inside `emit` after the first chunk: exactly 2 photos `done`; a second `look.apply` processes the remaining 4 and skips the 2 as `done`.
  - `apply_job_chunk_from_another_library_is_refused` — prepare on the demo, replace `s` with a fresh `Session::with_demo()` whose generation differs (or call `library.open`-equivalent bump), `apply_chunk` returns Err and commits nothing.
  - `apply_job_unreadable_source_is_pending` — the V1 JPEG fixture renamed away before `run`: the chunk's `pending` holds it and `run.json` says `pending`.
- [ ] **Step 2: Run** `cargo test -p lightcraft-engine --lib tests::look::apply_job` — Expected: FAIL (`look_job` not found).
- [ ] **Step 3: Implement** `look_job.rs` and rewrite `look.apply` as `prepare` → `job.run(&never_cancel, &mut |_,_|{}, &mut |c| outcomes.push(apply_chunk(s, &prep, c)))`. `look.apply`'s reply stays `{processed, pending, skipped, review}`. The `Analysis` path in `analyze.rs` takes `(id, src, info, photo)` so both the job and `look.learn`/`look.validate` use it.
- [ ] **Step 4: Run** `cargo test -p lightcraft-engine --lib tests::look` — Expected: PASS, all 24 V1 tests plus the 4 new ones.
- [ ] **Step 5: Commit** `engine: Adaptive Look apply as a Session-free job, applied chunk by chunk`.

### Task 2: Review smart album and menus in the engine

**Files:**
- Modify: `crates/engine/src/cmd/look.rs`, `crates/engine/src/look_job.rs`
- Test: `crates/engine/src/tests/look.rs`

**Interfaces:**
- Produces: `pub const REVIEW_ALBUM: &str = "Adaptive Look – Review";` in `look_job`; `look.learn` with `refs` optional (default: the selection, master = the active photo when it is selected, else the first); menu entries.

- [ ] **Step 1: Write the failing tests:**
  - `apply_creates_the_review_smart_album_once` — two `look.apply` runs with `reviewThreshold: 1` on the V1 JPEG fixture: exactly one album named `REVIEW_ALBUM`, smart, and the flagged photo is in its result (`library.source` on it, `visible()` contains the photo).
  - `learn_defaults_to_the_selection` — `library.select` 3 edited demo photos, `look.learn {store}` with no `refs`: `references == 3`, `master` == the active photo.
  - `look_commands_are_in_the_photo_menu` — `command_specs()` entries `look.learn`, `look.apply`, `look.status` have `menu == ["Photo"]`; `look.validate` has none.
- [ ] **Step 2: Run** `cargo test -p lightcraft-engine --lib tests::look` — Expected: the 3 new tests FAIL.
- [ ] **Step 3: Implement.** The album is created by `apply_chunk` the first time a chunk flags a photo and no album has that name, through `album.createSmart` with one rule on the keyword field matching `Adaptive Look|Review` (take the field and operator names from `album.ruleFields`; the band keywords sit under that parent). Labels: `look.learn` "Learn Adaptive Look from Selection" (enabled: `has_selection`), `look.apply` "Apply Adaptive Look" (`has_selection`), `look.status` "Adaptive Look Status" (`always`). Each label also goes into the translation catalog the menus read, English only.
- [ ] **Step 4: Run** `cargo test -p lightcraft-engine --lib tests::look` — Expected: PASS.
- [ ] **Step 5: Commit** `engine: Adaptive Look in the Photo menu, learns from the selection, review smart album`.

### Task 3: Updater pointed at the fork's releases

**Files:**
- Create: `crates/ui-egui/src/fork.rs` (`pub const RELEASES_URL: &str`, `pub const UPDATES_FROM_FORK: bool = true;`)
- Modify: `crates/ui-egui/src/lib.rs` (`pub mod fork;`), `crates/ui-egui/src/dialogs/updates_ui.rs` (`check`, `tick`), `crates/ui-egui/src/menus/menubar.rs` (keep "app.checkForUpdates" shown)
- Test: `crates/ui-egui/src/dialogs/updates_fork_tests.rs` (declared next to `updates_external155_tests`)

**Interfaces:**
- Produces: `check(app)` → when `UPDATES_FROM_FORK`, opens `RELEASES_URL` through `crate::links::open` and returns `{url}`, never sets `check_requested`; `tick` returns before any updater call, so no startup check runs.

- [ ] **Step 1: Write the failing tests** (with a recording `open_url` service in `Services`):
  - `check_for_updates_opens_the_fork_releases` — `app.run("app.checkForUpdates", json!({}))` records exactly `RELEASES_URL` and leaves `updates_rt.check_requested == false`.
  - `startup_never_asks_the_official_feed` — `set_startup_update_check(true)`, `tick` a few frames: `updater.status()` stays `Status::Idle`.
- [ ] **Step 2: Run** `cargo test -p lightcraft-ui-egui updates_fork` — Expected: FAIL.
- [ ] **Step 3: Implement** the two gates beside the existing `is_nightly()` ones. Without an `open_url` service, `check` returns Err("Updates: see " + URL) so the person still learns where to look.
- [ ] **Step 4: Run** `cargo test -p lightcraft-ui-egui updates` — Expected: PASS (the existing update tests that drive the official feed: if any now fails because the gate is on, that is a ruling, not a deletion — gate them behind `!fork::UPDATES_FROM_FORK` only if they test a path the fork can no longer reach, and list them in the PR).
- [ ] **Step 5: Commit** `ui: updates come from the fork's releases page, never the official feed`.

### Task 4: Background run in the app

**Files:**
- Create: `crates/ui-egui/src/look_task.rs`
- Modify: `crates/ui-egui/src/lib.rs` (module, `pub(crate) look: Option<look_task::LookTask>` on the app), `crates/ui-egui/src/menus/run.rs` (route `look.apply` and `look.status`), `crates/ui-egui/src/app/frame.rs` (call `look_task::poll` where `export_task::poll` runs)
- Test: in `look_task.rs` (`#[cfg(test)] mod tests`, the `auto_settings.rs` style)

**Interfaces:**
- Consumes: Task 1 `prepare`, `ApplyJob::run`, `apply_chunk`, `ChunkOutcome`.
- Produces: `pub(crate) fn command(app, params) -> Result<Value, String>` returning `{"pending": true, "photos": n}`; `pub(crate) fn poll(app, ctx)`; `pub(crate) fn status(app, params) -> Result<Value, String>` (runs the engine `look.status` and toasts its counts).

- [ ] **Step 1: Write the failing tests:**
  - `apply_runs_in_the_background_and_commits_per_chunk` — demo app with a learnt profile (store in a temp dir), `app.run("look.apply", {ids, store})` returns `pending: true` with commits unchanged; after waiting (poll loop with a 60 s cap) every target is `done` and `app.look` is `None`.
  - `a_second_apply_while_one_runs_is_refused` — second `app.run("look.apply", …)` returns Err containing "already running".
  - `cancel_keeps_finished_chunks` — `chunk = 2` via a test hook, set the task's cancel flag after the first chunk is applied: some but not all targets are `done`; `run.json` agrees with the photos.
  - `opening_another_library_stops_the_run` — replace `app.session` mid-run: the next `poll` drops the task, toasts, and the new session has no `Adaptive Look` step.
- [ ] **Step 2: Run** `cargo test -p lightcraft-ui-egui look_task` — Expected: FAIL.
- [ ] **Step 3: Implement.** Worker: `std::thread::spawn` running `job.run`, sending `Chunk`s and progress over an `mpsc` channel. Activity row: `app.session.activity.start("look", "Applying Adaptive Look", Cancel::Flag(cancel))`, guard held by `LookTask`; `progress(done, total)`. `poll` drains the channel each frame and applies each chunk through `app.session.execute_fn("look.apply", |s| apply_chunk(s, &prep, chunk))` so sidecars and saving follow as for any edit; an Err from `apply_chunk` (another library) cancels the worker and ends the task. At the end one toast: "Adaptive Look: {processed} photos, {review} to review" (plus "{pending} offline" when any). Labels and toast text through `crate::i18n::tr`, English keys only.
- [ ] **Step 4: Run** `cargo test -p lightcraft-ui-egui look_task` then `cargo test -p lightcraft-ui-egui` — Expected: PASS (report any pre-existing failure by name, with the same failure on the base commit).
- [ ] **Step 5: Commit** `ui: Apply Adaptive Look runs in the background with progress and cancel`.

### Task 5: Guide for the app and the .dmg

**Files:**
- Modify: `docs/adaptive-look.md`

- [ ] **Step 1:** Add a section "Dans l'application": select references → Photo › Learn Adaptive Look from Selection; select the photos (Cmd+A) → Photo › Apply Adaptive Look; the activity row and its ✕; the "Adaptive Look – Review" album; Photo › Adaptive Look Status.
- [ ] **Step 2:** Add "Installer et mettre à jour": download the .dmg from the fork's Releases, drag to Applications; first launch of an unsigned app on macOS 15: System Settings › Privacy & Security › "Open Anyway" (the right-click Open bypass no longer exists on macOS 15); updates: GitHub "Watch › Custom › Releases", Help › Check for Updates opens the Releases page.
- [ ] **Step 3: Commit** `docs: Adaptive Look in the app, installing the fork's .dmg`.

### Task 6: Fork workflows (own branch `fork-workflows`, own PR)

**Files:**
- Create: `.github/workflows/fork-release.yml`, `.github/workflows/upstream-sync.yml`

**Interfaces:**
- Produces: a release tagged `rendu-<run_number>` holding `lightcraft-<version>-macos-universal.dmg`; a PR from `storytold:main` into the fork's `main` with a test report comment.

- [ ] **Step 1: `fork-release.yml`** — `on: push` to `main` and `workflow_dispatch`; `if: github.repository == 'williamgensec-sketch/atelier-rendu'`; `permissions: contents: write`; `runs-on: macos-15`; checkout, craft-fonts and craft-i18n through `storytold/craft-common-actions` (as `nightly-macos.yml`, same craft-fonts ref), Rust toolchain via `rust-channel` with both `aarch64-apple-darwin` and `x86_64-apple-darwin`; `bash packaging/macos/package.sh --arch universal` with no signing variables (ad-hoc); `gh release create "rendu-$GITHUB_RUN_NUMBER" "$DIST"/*.dmg --title "Atelier Rendu $GITHUB_RUN_NUMBER" --notes "<commit list since the previous tag>"`.
- [ ] **Step 2: `upstream-sync.yml`** — `on: schedule` weekly (Monday 05:17 UTC) and `workflow_dispatch`; same repository guard; `permissions: contents: read, pull-requests: write`; `ubuntu-latest`: checkout fork `main` with full history, fetch `https://github.com/storytold/lightcraft` `main`, `git merge --no-commit` (conflict → job fails and opens an issue "Upstream sync: merge conflict" listing the files, via `gh issue create`); on a clean merge run `cargo test -p lightcraft-look` and `cargo test -p lightcraft-engine --lib tests::look`; then `gh pr create --repo "$GITHUB_REPOSITORY" --head storytold:main --base main --title "Sync with LightCraft $(date +%F)"` (or update the open one) and post the test results as a comment. Nothing is merged or pushed by the workflow: no `workflows` permission is needed, since the PR's head is upstream's own branch.
- [ ] **Step 3: Verify** with `actionlint` (install the release binary from GitHub into the scratchpad) on both files — Expected: no findings. Ruling if actionlint cannot be installed: say so in the PR; a check that did not run is not reported as passed.
- [ ] **Step 4: Commit** on branch `fork-workflows` (from `adaptive-look-v1`'s base on the fork's `main`) `ci: fork release (.dmg) and weekly upstream sync`, push, open a draft PR on the fork.
- [ ] **Step 5: Fork settings the user must change** (listed in the PR and the final message, not done by us unless the API allows): enable Actions on the fork; Settings › Actions › "Allow GitHub Actions to create and approve pull requests"; disable the upstream-only workflows (`nightly*.yml`, `release.yml`, `sonarcloud.yml`, `notify-services.yml`, `house-rules.yml`, `windows-arm64.yml`, `freebsd.yml`, `nix.yml`) from the Actions tab, so the fork does not run storytold's release and notification jobs. Try `gh api -X PUT repos/williamgensec-sketch/atelier-rendu/actions/workflows/<file>/disable` first; if the proxy refuses, leave it to the user.

## Closing checks

- `cargo fmt`, `cargo clippy -p lightcraft-look -p lightcraft-engine -p lightcraft-ui-egui --all-targets -- -D warnings` (the pre-existing ui-egui test-file failures from V1: compare against the base commit and report, do not fix).
- `cargo test -p lightcraft-look -p lightcraft-engine -p lightcraft-ui-egui`.
- `cargo xtask layers`, `cargo xtask roots`.
- Push `adaptive-look-v1` (the V2 commits land on it: PR #1 becomes V1+V2) and `fork-workflows`; neither is merged by us.
