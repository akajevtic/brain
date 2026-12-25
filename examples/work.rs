//! Works on the open job without the window and prints what happens. For trying Brain out.
use brain::pilot::{News, drive};

fn main() {
    let mut run = brain::job::unfinished().expect("no open job");
    drive(&mut run, &mut |news| match news {
        News::Moved(run) => println!("== {}", run.status()),
        News::Step(_, text) => println!("   {}", text.chars().take(200).collect::<String>().replace('\n', " ")),
        News::Usage(u) => println!("   [{:.0}% / {:.0}%]", u.five.used * 100.0, u.week.used * 100.0),
    });
}
