//! Draws the window in memory, in every state, without showing it. `cargo run --example looks <folder>`
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, ModelRc, PhysicalSize, Rgb8Pixel, SharedString, StyledText, VecModel};
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

slint::include_modules!();

struct Memory(Rc<MinimalSoftwareWindow>, Instant);

impl Platform for Memory {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.1.elapsed()
    }
}

fn message(role: i32, raw: &str) -> Message {
    Message { role, raw: raw.into(), text: StyledText::from_markdown(raw).expect(raw) }
}

fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder for the pictures"));
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Memory(window.clone(), Instant::now()))).unwrap();
    let app = App::new().unwrap();
    app.show().unwrap();
    window.set_size(PhysicalSize::new(680, 700));
    app.invoke_appear();
    app.invoke_focus_input();
    app.set_five(0.43);
    app.set_week(0.82);
    let shot = |name: &str| {
        let until = Instant::now() + Duration::from_millis(1100);
        while Instant::now() < until {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            std::thread::sleep(Duration::from_millis(15));
        }
        let mut pixels = vec![Rgb8Pixel::default(); 680 * 700];
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut pixels, 680);
        });
        let mut file = std::fs::File::create(folder.join(format!("{name}.ppm"))).unwrap();
        file.write_all(b"P6 680 700 255\n").unwrap();
        file.write_all(&pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect::<Vec<_>>()).unwrap();
    };
    shot("1-empty");

    app.set_chips(ModelRc::new(VecModel::from(vec!["C:\\Projects\\focus".into(), "Selected: the text he had selected in the browser, which can be quite long and then it is cut".into()])));
    app.set_messages(ModelRc::new(VecModel::from(vec![
        message(0, "make the statistics in focus look better, and check that the timer works when the laptop sleeps"),
        message(1, "I am on it. **Statistics** and the **timer after sleep** go into one job, free mode.\n\n- the chart by day must be clear at first sight\n- after sleep the timer must not skip a break\n\nThe estimate is about 20% of the 5-hour limit, the branch is `brain/focus-statistics`."),
        message(3, "Remembered: Likes charts without a grid behind them."),
        message(2, "Copied. Paste it in a terminal when you want to merge."),
    ])));
    app.set_busy(true);
    app.set_activity("Read · C:\\Projects\\focus\\src\\stats.rs".into());
    shot("2-talk");

    // The folder list, by keyboard only: Tab goes from the text over "Add screen" to the button, Space opens the list.
    let press = |key: SharedString| {
        window.dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text: key });
        slint::platform::update_timers_and_animations();
    };
    let picked = Rc::new(RefCell::new(String::from("nothing")));
    let (weak, seen) = (app.as_weak(), picked.clone());
    app.on_list_folders(move || {
        let names = ["Brain", "notes", "weather", "Introduction to computer security and privacy", "recipes", "Parallel algorithms", "spreadsheet", "chess", "focus", "portfolio", "squares"];
        let folder = |n: &&str| Folder { name: (*n).into(), place: if n.contains(' ') { "Courses" } else { "Projects" }.into(), path: format!("C:\\{n}").into() };
        weak.unwrap().set_folders(ModelRc::new(VecModel::from_iter(names.iter().map(folder))));
    });
    app.on_pick_folder(move |path| *seen.borrow_mut() = path.into());
    app.set_busy(false);
    let open = || {
        app.set_folder("notes".into());
        app.set_folder_path("C:\\notes".into());
        app.invoke_focus_input();
        press(Key::Tab.into());
        press(Key::Tab.into());
        press(" ".into());
        assert!(app.get_open_folders(), "Space on the button opens the list");
    };
    open();
    press(Key::DownArrow.into());
    shot("6-folders");
    press(Key::Return.into());
    assert_eq!((picked.borrow().as_str(), app.get_open_folders()), ("C:\\notes", false));
    open();
    (0..9).for_each(|_| press(Key::DownArrow.into()));
    shot("7-folders-scrolled");
    press(Key::Escape.into());
    assert!(!app.get_open_folders(), "Esc closes only the list");
    press(" ".into());
    assert!(app.get_open_folders(), "and the button has the focus again");
    press(Key::End.into());
    press(Key::Return.into());
    assert_eq!(picked.borrow().as_str(), "", "the last line is No folder");
    let click = |x: f32, y: f32| {
        let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    };
    click(157.0, 657.0); // the button
    assert!(app.get_open_folders());
    click(500.0, 400.0); // beside the list
    assert!(!app.get_open_folders());
    click(157.0, 657.0);
    shot("8-folders-again");
    click(200.0, 359.0); // the third line
    assert_eq!((picked.borrow().as_str(), app.get_open_folders()), ("C:\\weather", false));
    app.set_folder("Introduction to computer security and privacy".into());
    app.invoke_focus_input();

    let texts = ["The chart by day is clear at first sight", "The timer goes on right after sleep", "Empty statistics have an explanation", "All tests pass", "The window works at 125% and 150% scaling, without cut text in any language that is supported", "No new dependencies"];
    let checks: Vec<Check> = texts.iter().enumerate().map(|(n, t)| Check { text: (*t).into(), ok: n % 2 == 0, why: if n == 1 { "After 10 minutes of sleep the timer showed 24:10 instead of a break.".into() } else { "".into() } }).collect();
    app.set_checks(ModelRc::new(VecModel::from(checks)));
    app.set_checks_ok(3);
    app.set_chips(ModelRc::default());
    app.set_busy(false);
    app.set_job(JobState::Working);
    app.set_job_title("Focus: statistics and timer".into());
    app.set_job_status("Building".into());
    app.set_job_note("The chart is good, the timer still skips the break after sleep.".into());
    app.set_worker_turn(true);
    app.set_round(2);
    app.set_job_skills("design-taste-frontend, gsap-core".into());
    shot("3-working");
    app.set_folder("".into());

    app.set_job(JobState::Question);
    app.set_job_status("Needs you".into());
    app.set_worker_turn(false);
    app.set_activity("".into());
    app.set_job_question("Signing the program needs a paid certificate. Should I leave the signature out?".into());
    shot("4-question");

    app.set_job(JobState::Done);
    app.set_job_status("Done".into());
    app.set_open_list(false);
    app.set_checks_ok(6);
    app.set_job_report("The statistics have a new chart by day.\nThe timer goes on after sleep where it stopped.\nTry it: open Focus and click Statistics.".into());
    shot("5-done");
}
