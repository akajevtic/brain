# Brain

A small Windows window that runs work on a project from one rough sentence until the result is right.

You name a project and what you want. A stand-in that knows how you decide writes the order, a worker builds it in a separate git copy on its own branch, and the stand-in checks the real result: it runs the tests, opens the program, looks at screenshots, and sends the work back with what is wrong. The job is done when two reviews in a row, the second by someone who has not seen the work, find nothing to fix. You merge and push.

- **Alt+Q** opens the window anywhere, with the text, files or folder you had selected. Esc hides it.
- The **Folder** button picks the project you mean. It stays picked until you change it.
- Two modes: exactly by a specification, or improve until the goal is met.
- A job starts only if its estimate fits in the plan's limit. Work stops at 70% of the 5-hour limit and 80% of the weekly one, and goes on by itself after the reset.
- The worker uses the design, animation and writing skills you installed in Claude Code when they fit, and the job shows which. The list is in `src/skills.rs`.
- Stopping, closing the program or losing power does not lose the job.
- What it learns about you goes into `profile.md`, shown with an Undo button.
- Once a day it writes an overview of at most five lines.
- The phone gets its own "Brain" chat, through Claude Code remote control. It runs while you are away: from the moment the PC is locked, or after 3 minutes without mouse or keyboard. When you are back it stops, but not within 10 minutes of the last message. The tray can turn it off or keep it always on.

## Start

You need Windows 10 or 11, [Claude Code](https://code.claude.com/docs) signed in with a paid plan, [git](https://git-scm.com), and [Python](https://www.python.org) with Pillow (`pip install pillow`) for screenshots.

1. Download the zip from [Releases](https://github.com/akajevtic/brain/releases) and unpack it into a folder that stays where it is. Or build it, see below.
2. Start `Brain.exe`. The program is not signed, so Windows may ask once whether you trust it.
3. The first start makes two things:
   - `config.json` beside the program: `projects` are the folders that hold your projects, `home` is Brain's own folder. Correct them if needed, then quit Brain in the tray and start it again.
   - Brain's home, normally `Brain-home` in your user folder. Write a few lines about yourself in its `profile.md`: who you are, what you like, how you decide. Brain adds to it as it learns.
4. For the phone chat, run `claude` once in Brain's home and accept the question about trusting the folder. Then look for the chat "Brain" in the Claude app, under Code.

`CLAUDE.md` in the home holds the rules of the chat. It is yours to change, and Brain never writes over it. It names the place of `brainctl.exe` and your project folders, so correct it too when you move them.

## Good to know

- Everything runs on your PC through your own Claude Code, and uses your plan's limit. There is no other account and no server.
- Claude works in auto mode: it runs commands without asking about each one. The chat may not edit your projects, a job works on a copy, and pushing is blocked in both. These are rules for Claude Code, not a sandbox.
- The daily overview looks at the state of your repositories, and at your mail if you connected mail to Claude. It only reads.

## Parts

- `src/pilot.rs`: the loop. `src/job.rs`: a job and its state in `runs/<id>/`. `src/engine.rs`: one call of `claude -p`. `src/limits.rs`: the plan limits. `src/skills.rs`: which installed skills the worker gets.
- `src/ui.rs`, `ui/app.slint`: the window. `src/context.rs`: what was selected. `src/folders.rs`: the folder to work in. `src/phone.rs`: the phone server. `src/chat.rs`: the talk, its hard rules and the overview.
- `prompts/`: what the stand-in, the worker and the chat are told. `home/`: the first files of a new home.
- `src/bin/brainctl.rs`: lets a chat start and steer jobs.

## Build

Needs [Rust](https://rustup.rs).

```
cargo test
powershell -ExecutionPolicy Bypass -File build.ps1
```

`cargo run --example looks <folder>` draws every state of the window into pictures without showing it. `BRAIN_HOME` points a test copy to another home.

## License

[MIT](LICENSE). The window is made with [Slint](https://slint.dev), under its royalty-free license.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg)](https://slint.dev)
