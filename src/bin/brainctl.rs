//! Lets the Brain chat, on the PC or on the phone, start and steer jobs.
use brain::{clock, job, limits::Usage};

const HELP: &str = "brainctl job <file.json>   start a job
brainctl status            the current or last job
brainctl usage             limits, and what earlier jobs really needed
brainctl answer <text>     answer the question the job waits on
brainctl stop | continue | close";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match go(&args) {
        Ok(text) => println!("{text}"),
        Err(text) => {
            eprintln!("{text}");
            std::process::exit(1);
        }
    }
}

fn go(args: &[String]) -> Result<String, String> {
    let current = || job::unfinished().ok_or("No job is running.".to_string());
    match args.first().map(String::as_str) {
        Some("job") => {
            let path = args.get(1).ok_or(HELP)?;
            let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let run = job::create(serde_json::from_slice(&bytes).map_err(|e| format!("{path}: {e}"))?)?;
            Ok(format!("Started \"{}\". The Brain app works on it now, or as soon as the app is open.", run.job.title))
        }
        Some("status") => {
            let run = job::unfinished().or_else(|| job::all().into_iter().next());
            Ok(run.map_or("There is no job yet.".into(), |r| r.status()))
        }
        Some("usage") => {
            let u = Usage::load();
            let mut text = format!(
                "5-hour limit: {:.0}% used, resets {}\nWeekly limit: {:.0}% used, resets {}\nBrain stops at 70% and 80%.",
                u.five.used * 100.0, clock::at(u.five.resets), u.week.used * 100.0, clock::at(u.week.resets)
            );
            for r in job::all().iter().filter(|r| r.state.phase == job::Phase::Done).take(8) {
                text += &format!(
                    "\n\"{}\": estimated {}%, used {:.0}% of a 5-hour window and {:.0}% of the week, {} rounds",
                    r.job.title, r.job.estimate, r.state.spent_five * 100.0, r.state.spent_week * 100.0, r.state.round
                );
            }
            Ok(text)
        }
        Some("answer") if args.len() > 1 => {
            let run = current()?;
            if run.state.question.is_empty() {
                return Err("The job is not waiting for an answer.".into());
            }
            run.command(&format!("answer {}", args[1..].join(" "))).map_err(|e| e.to_string())?;
            Ok("Passed on.".into())
        }
        Some(word @ ("stop" | "continue" | "close")) => {
            current()?.command(word).map_err(|e| e.to_string())?;
            Ok("Passed on.".into())
        }
        _ => Err(HELP.into()),
    }
}
