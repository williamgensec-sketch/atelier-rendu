//! Apply Adaptive Look in the background: the run decodes and measures on a worker thread
//! ([`lightcraft_engine::look_job`]) while the window keeps answering, and each finished chunk is
//! written on the UI thread between frames, one history step at a time. Progress and ✕ are in the
//! activity stack; a toast says what happened at the end.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use lightcraft_engine::activity::{Cancel, TaskGuard};
use lightcraft_engine::look_job::{self, Chunk, ChunkOutcome, Prepared};
use serde_json::{Value, json};

use crate::LightcraftApp;

enum Msg {
    Chunk(Chunk),
    Done,
    Failed(String),
}

/// A run in progress.
pub struct LookTask {
    rx: Receiver<Msg>,
    prep: Prepared,
    cancel: Arc<AtomicBool>,
    totals: ChunkOutcome,
    /// Photos the run tries; the row counts analysing them, then writing them (2 × photos).
    photos: u64,
    guard: TaskGuard,
}

impl LookTask {
    /// Asks the worker to stop between batches (as the activity row's ✕ does).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// `look.apply` from the app: starts the run and returns at once.
pub(crate) fn command(app: &mut LightcraftApp, params: &Value) -> Result<Value, String> {
    if app.look.is_some() {
        return Err(crate::i18n::tr("Apply Adaptive Look is already running").to_string());
    }
    let (job, prep) = look_job::prepare(&mut app.session, params).map_err(|e| e.to_string())?;
    let photos = job.len();
    let cancel = Arc::new(AtomicBool::new(false));
    let guard = app.session.activity.start("look", "Applying Adaptive Look", Cancel::Flag(cancel.clone()));
    let steps = 2 * photos as u64;
    guard.progress(0, steps);
    let row = guard.handle();
    let (tx, rx) = channel();
    let stop = cancel.clone();
    let work = move || {
        let chunks = tx.clone();
        // a panic is reported as a failure, not as a run that developed nothing
        let r = lightcraft_engine::guard::catch("Apply Adaptive Look", move || {
            job.run(&stop, &mut |done, _| row.progress(done, steps), &mut |chunk| {
                let _ = chunks.send(Msg::Chunk(chunk));
            });
        });
        let _ = tx.send(match r {
            Ok(()) => Msg::Done,
            Err(e) => Msg::Failed(e),
        });
    };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::Builder::new().name("adaptive-look".into()).spawn(work).map_err(|e| e.to_string())?;
    #[cfg(target_arch = "wasm32")]
    work();
    let skipped = prep.skipped().len();
    app.look = Some(LookTask { rx, prep, cancel, totals: ChunkOutcome::default(), photos: photos as u64, guard });
    if let Some(ctx) = &app.tasks.repaint {
        ctx.request_repaint();
    }
    Ok(json!({"pending": true, "photos": photos, "skipped": skipped}))
}

fn summary(t: &ChunkOutcome, cancelled: bool) -> String {
    let mut m = format!("{}: {} {}", crate::i18n::tr("Adaptive Look"), t.processed, crate::i18n::tr("photos developed"));
    if t.review > 0 {
        m += &format!(", {} {}", t.review, crate::i18n::tr("to review"));
    }
    if !t.pending.is_empty() {
        m += &format!(", {} {}", t.pending.len(), crate::i18n::tr("offline, tried again next time"));
    }
    if !t.changed.is_empty() {
        m += &format!(", {} {}", t.changed.len(), crate::i18n::tr("changed during the run, left as they are"));
    }
    if cancelled {
        m += &format!(" ({})", crate::i18n::tr("stopped"));
    }
    m
}

/// Per frame: writes at most one chunk the worker finished (a chunk is a commit, a save and its
/// sidecars: several in one frame would freeze the window); ends the task when it is done, fails,
/// or another library was opened.
pub(crate) fn poll(app: &mut LightcraftApp, ctx: &egui::Context) {
    {
        let Some(task) = &mut app.look else { return };
        if app.session.library_generation() != task.prep.library() {
            task.cancel();
            app.look = None;
            app.toast(ctx, crate::i18n::tr("Apply Adaptive Look stopped: another library was opened").to_string());
            return;
        }
        let msg = match task.rx.try_recv() {
            Ok(m) => m,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => Msg::Failed(crate::i18n::tr("Apply Adaptive Look stopped unexpectedly").to_string()),
        };
        match msg {
            Msg::Chunk(chunk) => {
                let mut outcome = None;
                let prep = &task.prep;
                // through the command wrapper, so sidecars and the durable save follow as for any edit
                let r = app.session.execute_fn("look.apply", |s| {
                    outcome = Some(look_job::apply_chunk(s, prep, chunk)?);
                    Ok(Value::Null)
                });
                match (r, outcome) {
                    (Ok(_), Some(o)) => {
                        let t = &mut task.totals;
                        t.processed += o.processed;
                        t.review += o.review;
                        t.pending.extend(o.pending);
                        t.changed.extend(o.changed);
                        let written = (t.processed + t.pending.len() + t.changed.len()) as u64;
                        task.guard.progress(task.photos + written.min(task.photos), 2 * task.photos);
                        ctx.request_repaint();
                    }
                    (Err(e), _) => {
                        task.cancel();
                        app.look = None;
                        app.toast(ctx, e.to_string());
                        return;
                    }
                    (Ok(_), None) => {}
                }
            }
            Msg::Done => {
                let cancelled = task.cancel.load(Ordering::Relaxed);
                let text = summary(&task.totals, cancelled);
                app.look = None;
                app.toast(ctx, text);
            }
            Msg::Failed(e) => {
                let text = format!("{} — {e}", summary(&task.totals, true));
                app.look = None;
                app.toast(ctx, text);
            }
        }
    }
}

/// `look.status` from the app: the engine's answer, and its counts in a toast.
pub(crate) fn status(app: &mut LightcraftApp, params: &Value) -> Result<Value, String> {
    let r = app.session.execute("look.status", params).map_err(|e| e.to_string())?;
    let n = |k: &str| r[k].as_u64().unwrap_or(0);
    let text = format!(
        "{}: {} {}, {} {}, {} {}",
        crate::i18n::tr("Adaptive Look"),
        n("done"),
        crate::i18n::tr("done"),
        n("review"),
        crate::i18n::tr("to review"),
        n("pending"),
        crate::i18n::tr("offline")
    );
    let ctx = app.tasks.repaint.clone().unwrap_or_default();
    app.toast(&ctx, text);
    Ok(r)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use lightcraft_catalog::PhotoId;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("lc-look-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// The demo app with a look learnt from 3 photos, and photos it may develop.
    fn app_with_look(tag: &str) -> (LightcraftApp, std::path::PathBuf, Vec<u64>) {
        let mut app = LightcraftApp::new(lightcraft_engine::Session::with_demo(), crate::Services::default());
        let ids: Vec<u64> = app.session.catalog.photos().map(|p| p.id.0).collect();
        for id in &ids[..3] {
            app.session.execute("develop.set", &json!({"ids": [id], "control": "light.exposure", "value": 0.3})).unwrap();
        }
        let store = dir(tag);
        app.session.execute("look.learn", &json!({"refs": ids[..3], "store": store})).unwrap();
        // photos the demo did not pre-edit
        let targets: Vec<u64> = ids[3..]
            .iter()
            .copied()
            .filter(|id| app.session.catalog.photo(PhotoId(*id)).is_some_and(|p| p.history.is_empty() && *p.develop == p.import_defaults()))
            .take(4)
            .collect();
        (app, store, targets)
    }

    fn wait(app: &mut LightcraftApp) {
        let ctx = egui::Context::default();
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while app.look.is_some() {
            assert!(std::time::Instant::now() < limit, "the run never finished");
            poll(app, &ctx);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn last_label(app: &LightcraftApp, id: u64) -> Option<String> {
        app.session.catalog.photo(PhotoId(id)).and_then(|p| p.history.last().map(|h| h.label.clone()))
    }

    #[test]
    fn apply_runs_in_the_background_and_commits_per_chunk() {
        let (mut app, store, t) = app_with_look("bg");
        let before = app.session.commits();
        let r = app.run("look.apply", json!({"ids": t, "store": store, "chunk": 2})).unwrap();
        assert_eq!(r["pending"], true);
        assert_eq!(app.session.commits(), before, "nothing written before the worker finishes a chunk");
        wait(&mut app);
        assert!(app.session.commits() >= before + 2, "one history step per chunk of two");
        for id in &t {
            assert_eq!(last_label(&app, *id).as_deref(), Some("Adaptive Look"));
        }
    }

    #[test]
    fn a_second_apply_while_one_runs_is_refused() {
        let (mut app, store, t) = app_with_look("twice");
        app.run("look.apply", json!({"ids": t, "store": store})).unwrap();
        let e = app.run("look.apply", json!({"ids": t, "store": store})).unwrap_err();
        assert!(e.contains("already running"), "{e}");
        wait(&mut app);
    }

    #[test]
    fn cancel_writes_nothing_and_the_next_run_does_it_all() {
        let (mut app, store, t) = app_with_look("cancel");
        app.run("look.apply", json!({"ids": t, "store": store})).unwrap();
        app.look.as_ref().unwrap().cancel();
        wait(&mut app);
        assert!(t.iter().all(|id| last_label(&app, *id).as_deref() != Some("Adaptive Look")), "cancelled before any chunk");
        app.run("look.apply", json!({"ids": t, "store": store})).unwrap();
        wait(&mut app);
        assert!(t.iter().all(|id| last_label(&app, *id).as_deref() == Some("Adaptive Look")));
    }

    #[test]
    fn another_library_ends_the_task_at_the_next_frame() {
        let (mut app, store, t) = app_with_look("library-frame");
        app.run("look.apply", json!({"ids": t, "store": store})).unwrap();
        app.session = lightcraft_engine::Session::with_demo();
        poll(&mut app, &egui::Context::default());
        assert!(app.look.is_none(), "the run belongs to the library that was closed");
        let e = app.run("look.apply", json!({"ids": t, "store": store}));
        assert!(e.as_ref().err().is_none_or(|e| !e.contains("already running")), "{e:?}");
    }

    #[test]
    fn opening_another_library_stops_the_run() {
        let (mut app, store, t) = app_with_look("library");
        app.run("look.apply", json!({"ids": t, "store": store})).unwrap();
        app.session = lightcraft_engine::Session::with_demo();
        wait(&mut app);
        assert!(app.session.catalog.photos().all(|p| p.history.iter().all(|h| h.label != "Adaptive Look")));
    }
}
