//! The window: what it shows and what its buttons do.
use crate::context::{self, Item};
use crate::phone::When;
use crate::{App, Check, Folder, JobState, Message, PHONE, chat, folders, tray};
use brain::engine::{End, Said};
use brain::job::{self, Phase, Run};
use brain::limits::Usage;
use brain::pilot::News;
use brain::{clock, home};
use serde::{Deserialize, Serialize};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, SharedString, StyledText, VecModel, Weak};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};

/// Older messages leave the window; the log of a job stays in its folder.
const KEEP: usize = 120;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub phone: When,
    /// The day of the last overview.
    pub overview: String,
    /// The folder he picked to work in.
    pub folder: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { phone: When::Away, overview: String::new(), folder: None }
    }
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read(brain::runs().join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// None when the folder is gone. The choice itself stays, in case the folder comes back.
    fn folder(&self) -> Option<PathBuf> {
        self.folder.clone().filter(|f| f.is_dir())
    }
}

/// What the chat gets: his words, the folder he picked, and what he attached.
fn prompt(text: String, folder: Option<&Path>, items: &[Item]) -> String {
    let mut prompt = text;
    if let Some(folder) = folder {
        prompt += &format!("\n\nFOLDER\n{}", folder.display());
    }
    if !items.is_empty() {
        prompt += "\n\nATTACHED\n";
        prompt += &items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\n\n");
    }
    prompt
}

fn handle(window: &slint::winit_030::winit::window::Window) -> Option<HWND> {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

#[derive(Default)]
struct Shared {
    items: Mutex<Vec<Item>>,
    session: Mutex<Option<String>>,
    settings: Mutex<Settings>,
    /// The job on the card.
    run: Mutex<Option<Run>>,
    /// Lines of profile.md as last seen.
    profile: Mutex<Vec<String>>,
    busy: AtomicBool,
    stop: AtomicBool,
    visible: AtomicBool,
    /// He may move the window, so only the first time puts it in the middle.
    placed: AtomicBool,
    tray: AtomicIsize,
}

#[derive(Clone)]
pub struct Ui {
    app: Weak<App>,
    shared: Arc<Shared>,
}

fn profile() -> Vec<String> {
    std::fs::read_to_string(home().join("profile.md")).unwrap_or_default().lines().map(String::from).collect()
}

fn feed(app: &App) -> ModelRc<Message> {
    app.get_messages()
}

impl Ui {
    pub fn new(app: &App) -> Self {
        app.set_messages(ModelRc::new(VecModel::default()));
        app.set_chips(ModelRc::new(VecModel::default()));
        let shared = Shared { settings: Mutex::new(Settings::load()), profile: Mutex::new(profile()), ..Shared::default() };
        let ui = Self { app: app.as_weak(), shared: Arc::new(shared) };
        ui.usage(Usage::load());
        ui.show_folder();
        let last = job::unfinished().or_else(|| job::all().into_iter().next()).filter(|r| !r.state.closed);
        if let Some(run) = last {
            ui.card(&run);
        }
        ui.wire(app);
        ui
    }

    fn on(&self, change: impl FnOnce(&App) + Send + 'static) {
        let _ = self.app.upgrade_in_event_loop(move |app| change(&app));
    }

    fn wire(&self, app: &App) {
        macro_rules! act {
            ($set:ident, |$ui:ident $(, $arg:ident)*| $body:expr) => {{
                let $ui = self.clone();
                app.$set(move |$($arg),*| $body);
            }};
        }
        act!(on_send, |ui, text| ui.send(text.trim().to_string()));
        act!(on_stop_chat, |ui| ui.shared.stop.store(true, Relaxed));
        act!(on_dismiss, |ui| ui.hide());
        act!(on_command, |ui, word| ui.command(&word));
        act!(on_undo, |ui, index| ui.undo(index as usize));
        act!(on_drag, |ui| ui.on(|app| {
            app.window().with_winit_window(|w| w.drag_window());
        }));
        act!(on_copied, |ui| ui.note("Copied. Paste it in a terminal when you want to merge.".into()));
        act!(on_drop_chip, |ui, index| {
            let mut items = ui.shared.items.lock().unwrap();
            if (index as usize) < items.len() {
                items.remove(index as usize);
            }
            ui.show_items(&items);
        });
        act!(on_list_folders, |ui| if let Some(app) = ui.app.upgrade() {
            let folder = |path: PathBuf| Folder {
                name: folders::name(&path).into(),
                place: path.parent().map(folders::name).unwrap_or_default().into(),
                path: path.to_string_lossy().as_ref().into(),
            };
            app.set_folders(ModelRc::new(VecModel::from_iter(folders::list().into_iter().map(folder))));
        });
        act!(on_pick_folder, |ui, path| ui.pick(Some(path.as_str()).filter(|p| !p.is_empty()).map(PathBuf::from)));
        act!(on_browse, |ui| {
            let window = ui.app.upgrade().and_then(|app| app.window().with_winit_window(handle).flatten()).unwrap_or_default().0 as isize;
            let ui = ui.clone();
            std::thread::spawn(move || match folders::browse(window) {
                Ok(Some(folder)) => ui.pick(Some(folder)),
                Ok(None) => {}
                Err(e) => ui.note(format!("The folder could not be picked: {e}")),
            });
        });
        act!(on_paste, |ui| {
            let files = context::clipboard_has_files();
            if files {
                let ui = ui.clone();
                std::thread::spawn(move || match context::clipboard() {
                    Some(item) => ui.attach(vec![item]),
                    None => ui.note("The clipboard could not be read.".into()),
                });
            }
            files
        });
        act!(on_screenshot, |ui| {
            ui.hide();
            let ui = ui.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300)); // until the window is really gone from the screen
                ui.appear(context::screen().into_iter().collect());
            });
        });
    }

    // ---- the window

    pub fn appear(&self, items: Vec<Item>) {
        self.attach(items);
        self.show_folder(); // it may be gone since the last time
        self.shared.visible.store(true, Relaxed);
        let first = !self.shared.placed.swap(true, Relaxed);
        self.on(move |app| {
            let _ = app.show();
            app.window().with_winit_window(|w| {
                if first && let Some(screen) = w.current_monitor() {
                    let (all, own) = (screen.size(), w.outer_size());
                    let middle = |all: u32, own: u32| (all.saturating_sub(own) / 2) as i32;
                    let (x, y) = (screen.position().x + middle(all.width, own.width), screen.position().y + middle(all.height, own.height));
                    w.set_outer_position(slint::winit_030::winit::dpi::PhysicalPosition::new(x, y));
                }
                if let Some(window) = handle(w) {
                    let round = DWMWCP_ROUND;
                    unsafe {
                        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
                    }
                }
                w.set_minimized(false);
                w.focus_window();
            });
            app.invoke_appear();
            app.invoke_focus_input();
        });
    }

    pub fn hide(&self) {
        self.shared.visible.store(false, Relaxed);
        self.on(|app| {
            app.set_shown(0.0);
            let _ = app.hide();
        });
    }

    /// The shortcut: opens the window with what he had selected, or hides it when it is in front.
    pub fn toggle(&self) {
        let ui = self.clone();
        self.on(move |app| {
            let front = app.window().with_winit_window(|w| w.has_focus()).unwrap_or(false);
            if front && ui.shared.visible.load(Relaxed) {
                return ui.hide();
            }
            std::thread::spawn(move || ui.appear(context::grab()));
        });
    }

    pub fn set_tray(&self, window: isize) {
        self.shared.tray.store(window, Relaxed);
    }

    fn notify(&self, title: &str, text: &str) {
        if !self.shared.visible.load(Relaxed) {
            tray::notify(self.shared.tray.load(Relaxed), title, text);
        }
    }

    pub fn quit(&self) {
        self.shared.stop.store(true, Relaxed);
        PHONE.quit.store(true, Relaxed);
        self.hide();
        // The phone server needs a moment to sign off. A job goes on at the next start.
        std::thread::spawn(|| {
            for _ in 0..150 {
                if PHONE.gone.load(Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = slint::invoke_from_event_loop(|| {
                let _ = slint::quit_event_loop();
            });
        });
    }

    pub fn keep_setting(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.shared.settings.lock().unwrap();
        change(&mut settings);
        let _ = std::fs::create_dir_all(brain::runs());
        let _ = std::fs::write(brain::runs().join("settings.json"), serde_json::to_vec_pretty(&*settings).unwrap_or_default());
    }

    pub fn phone_when(&self) -> When {
        self.shared.settings.lock().unwrap().phone
    }

    // ---- the talk

    fn message(&self, role: i32, raw: String) {
        self.on(move |app| {
            // The parser refuses some Markdown (tables, pictures). Plain text always works.
            let text = StyledText::from_markdown(&raw).unwrap_or_else(|_| StyledText::from_plain_text(&raw));
            let feed = feed(app);
            let feed = feed.as_any().downcast_ref::<VecModel<Message>>().expect("set in new");
            if feed.row_count() >= KEEP {
                feed.remove(0);
            }
            feed.push(Message { role, text, raw: raw.into() });
        });
    }

    pub fn note(&self, text: String) {
        self.message(2, text);
    }

    fn activity(&self, text: String) {
        self.on(move |app| app.set_activity(text.into()));
    }

    pub fn new_chat(&self) {
        if !self.shared.busy.load(Relaxed) {
            *self.shared.session.lock().unwrap() = None;
            self.on(|app| app.set_messages(ModelRc::new(VecModel::default())));
        }
        self.appear(Vec::new());
    }

    fn attach(&self, new: Vec<Item>) {
        let mut items = self.shared.items.lock().unwrap();
        for item in new {
            if !items.iter().any(|i| i.text == item.text) {
                items.push(item);
            }
        }
        self.show_items(&items);
    }

    fn show_items(&self, items: &[Item]) {
        let labels: Vec<SharedString> = items.iter().map(|i| i.label.as_str().into()).collect();
        self.on(move |app| app.set_chips(ModelRc::new(VecModel::from(labels))));
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.shared.settings.lock().unwrap().folder()
    }

    fn pick(&self, folder: Option<PathBuf>) {
        self.keep_setting(|s| s.folder = folder);
        chat::guard(self.folder().as_deref()); // also for the chat on the phone
        self.show_folder();
    }

    fn show_folder(&self) {
        let folder = self.folder();
        self.on(move |app| {
            app.set_folder(folder.as_deref().map(folders::name).unwrap_or_default().into());
            app.set_folder_path(folder.unwrap_or_default().to_string_lossy().as_ref().into());
        });
    }

    fn send(&self, text: String) {
        if text.is_empty() {
            return;
        }
        self.message(0, text.clone());
        let run = self.shared.run.lock().unwrap().clone();
        if let Some(run) = run.filter(|r| r.state.phase != Phase::Done && !r.state.question.is_empty()) {
            if let Err(e) = run.command(&format!("answer {text}")) {
                self.note(format!("The answer could not be passed on: {e}"));
            }
            return;
        }
        if self.shared.busy.swap(true, Relaxed) {
            return;
        }
        let items = std::mem::take(&mut *self.shared.items.lock().unwrap());
        self.show_items(&[]);
        let folder = self.folder();
        let prompt = prompt(text, folder.as_deref(), &items);
        self.show_folder();
        self.shared.stop.store(false, Relaxed);
        self.on(|app| app.set_busy(true));
        self.activity("Thinking".into());
        let ui = self.clone();
        std::thread::spawn(move || ui.talk(prompt, folder));
    }

    fn talk(&self, prompt: String, folder: Option<PathBuf>) {
        let resume = self.shared.session.lock().unwrap().clone();
        let mut last = String::new();
        let end = chat::talk(prompt, folder.as_deref(), resume, &|| self.shared.stop.load(Relaxed), &mut |said| match said {
            Said::Session(id) => *self.shared.session.lock().unwrap() = Some(id),
            Said::Text(text) => {
                last = text.clone();
                self.message(1, text);
            }
            Said::Step(text) => self.activity(text),
            Said::Skill(_) => {}
            Said::Usage(usage) => self.usage(usage),
        });
        match end {
            End::Done { .. } => self.notify("Brain", &last),
            End::Stopped => self.note("Stopped.".into()),
            End::Limit(until) => self.note(format!("The plan's limit is used up until {}.", clock::at(until))),
            End::Failed(e) => self.note(format!("It did not work: {e}")),
        }
        self.shared.busy.store(false, Relaxed);
        self.activity(String::new());
        self.on(|app| app.set_busy(false));
    }

    // ---- the job

    pub fn usage(&self, usage: Usage) {
        self.on(move |app| {
            app.set_five(usage.five.used as f32);
            app.set_week(usage.week.used as f32);
        });
    }

    pub fn news(&self, news: News) {
        match news {
            News::Usage(usage) => self.usage(usage),
            News::Step(_, text) => self.activity(text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(140).collect()),
            News::Moved(run) => {
                if !self.shared.busy.load(Relaxed) {
                    self.activity(String::new());
                }
                let before = self.shared.run.lock().unwrap().clone().filter(|r| r.id == run.id).map(|r| r.state).unwrap_or_default();
                if run.state.phase == Phase::Done && before.phase != Phase::Done {
                    self.notify(&format!("{} is right", run.job.title), &run.state.report);
                    let list = |title: &str, lines: &[String]| {
                        if !lines.is_empty() {
                            self.message(1, format!("**{title}**\n\n- {}", lines.join("\n- ")));
                        }
                    };
                    list("Decided for you", &run.state.decisions);
                    list("Ideas, not done", &run.state.ideas);
                }
                if !run.state.question.is_empty() && before.question != run.state.question {
                    self.notify("Brain needs you", &run.state.question);
                }
                self.card(run);
            }
        }
    }

    fn card(&self, run: &Run) {
        *self.shared.run.lock().unwrap() = Some(run.clone());
        let (s, title, merge) = (run.state.clone(), run.job.title.clone(), run.merge_command());
        // Before the first review the list has no results yet.
        let checks = if s.checks.is_empty() {
            run.job.checklist.iter().map(|c| Check { text: c.into(), ..Check::default() }).collect()
        } else {
            s.checks.iter().map(|c| Check { text: c.item.as_str().into(), ok: c.ok, why: c.why.as_str().into() }).collect::<Vec<_>>()
        };
        self.on(move |app| {
            let worker = s.phase == Phase::Work;
            let (state, status) = if s.closed {
                (JobState::None, String::new())
            } else if s.phase == Phase::Done {
                (JobState::Done, "Done".into())
            } else if !s.question.is_empty() {
                (JobState::Question, "Needs you".into())
            } else if s.stopped {
                (JobState::Stopped, "Stopped".into())
            } else if let Some(until) = s.until {
                (JobState::Waiting, format!("Goes on at {}", clock::at(until)))
            } else {
                let doing = match s.phase {
                    Phase::Plan => "Planning",
                    Phase::Work => "Building",
                    Phase::Confirm => "Second look",
                    _ => "Checking",
                };
                (JobState::Working, doing.into())
            };
            app.set_job(state);
            app.set_job_status(status.into());
            app.set_job_title(title.into());
            app.set_job_note(s.note.into());
            app.set_job_question(s.question.into());
            app.set_job_report(s.report.into());
            app.set_merge_command(merge.into());
            app.set_worker_turn(worker);
            app.set_round(s.round as i32);
            app.set_job_skills(s.skills.join(", ").into());
            app.set_checks_ok(checks.iter().filter(|c| c.ok).count() as i32);
            app.set_checks(ModelRc::new(VecModel::from(checks)));
        });
    }

    fn command(&self, word: &str) {
        let Some(mut run) = self.shared.run.lock().unwrap().clone() else { return };
        if run.state.phase == Phase::Done {
            run.state.closed = true; // the pilot is not on it any more
            run.save();
            self.card(&run);
        } else if let Err(e) = run.command(word) {
            self.note(format!("That did not reach the job: {e}"));
        }
    }

    // ---- what Brain learns

    /// Shows every line that appears in profile.md, whoever wrote it: this chat, the phone or a job.
    pub fn watch_profile(&self) {
        let now = profile();
        let mut known = self.shared.profile.lock().unwrap();
        if now.is_empty() || now == *known {
            return;
        }
        for line in now.iter().filter(|l| l.starts_with("- ") && !known.contains(l)) {
            self.message(3, format!("Remembered: {}", &line[2..]));
        }
        *known = now;
    }

    fn undo(&self, index: usize) {
        let Some(app) = self.app.upgrade() else { return };
        let Some(message) = feed(&app).row_data(index) else { return };
        let line = format!("- {}", message.raw.trim_start_matches("Remembered: "));
        let mut known = self.shared.profile.lock().unwrap();
        let kept: Vec<String> = profile().into_iter().filter(|l| *l != line).collect();
        if std::fs::write(home().join("profile.md"), kept.join("\n") + "\n").is_ok() {
            *known = kept;
            feed(&app).set_row_data(index, Message { role: 2, text: message.text, raw: format!("Forgotten: {}", &line[2..]).into() });
        }
    }

    // ---- once a day

    pub fn overview(&self) {
        let today = clock::date(clock::now());
        if self.shared.settings.lock().unwrap().overview == today || Usage::load().wait_until().is_some() {
            return;
        }
        self.keep_setting(|s| s.overview = today);
        if let Some(text) = chat::overview() {
            self.message(1, format!("**Today**\n\n{text}"));
            self.notify("Today", &text);
        }
        self.usage(Usage::load());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_before_the_folder_still_load() {
        let mut settings: Settings = serde_json::from_str(r#"{"phone": false, "overview": "2026-12-25"}"#).unwrap();
        assert_eq!((settings.phone, &settings.folder), (When::Off, &None));
        settings.folder = Some(std::env::temp_dir());
        settings = serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(settings.folder(), Some(std::env::temp_dir()));
        settings.folder = Some(std::env::temp_dir().join("brain-no-such-folder"));
        assert_eq!(settings.folder(), None, "a folder that is gone counts as no folder");
    }

    #[test]
    fn the_folder_goes_with_the_message() {
        let item = Item { label: "x".into(), text: "material".into() };
        assert_eq!(prompt("fix it".into(), None, &[]), "fix it");
        let all = prompt("fix it".into(), Some(Path::new(r"C:\Projects\demo")), &[item]);
        assert_eq!(all, "fix it\n\nFOLDER\nC:\\Projects\\demo\n\nATTACHED\nmaterial");
    }
}
