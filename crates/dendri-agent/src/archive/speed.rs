/*!
    How long the archive takes once it holds years of use: 20,000 tasks, ten a
    day for more than five years, and 5,000 notes. Run it with
    `cargo test --release -p dendri-agent years_of_use -- --ignored --nocapture`.
*/

use std::time::{Duration, Instant, SystemTime};

use super::tasks::{Action, Ended, Source, Task, Tasks, Wanted};
use super::test_support::Folder;
use super::{Archive, EarlierFiles};
use crate::past::{Past, Question};
use crate::{History, Memory};

const TASKS: usize = 20_000;
const NOTES: usize = 5_000;
const TASKS_A_DAY: usize = 10;
/// How often each thing is measured.
const ROUNDS: usize = 200;
/// The longest anything the user waits for may take, half the time of its rounds.
const LIMIT: Duration = Duration::from_millis(50);

const SYLLABLES: [&str; 16] = [
    "ba", "re", "mi", "to", "lu", "sa", "ne", "ko", "pi", "da", "vu", "ha", "ge", "ri", "mo", "xe",
];
const COMMON: [&str; 12] = [
    "open", "save", "file", "send", "folder", "report", "photo", "email", "budget", "notes",
    "music", "page",
];

/// The same made-up numbers every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as usize
    }

    /// One in three words is common; the others are among 4,096.
    fn word(&mut self) -> String {
        if self.below(3) == 0 {
            return COMMON[self.below(COMMON.len())].to_owned();
        }
        (0..3).map(|_| SYLLABLES[self.below(16)]).collect()
    }

    fn sentence(&mut self, words: usize) -> String {
        (0..words)
            .map(|_| self.word())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn made_up(dice: &mut Dice, at: i64) -> Task {
    Task {
        at,
        took: 20,
        source: Source::Asked,
        asked: Some(dice.sentence(9)),
        model: "Sonnet".into(),
        actions: (0..8)
            .map(|_| Action {
                tool: "click".into(),
                what: Some(format!("Click \"{}\"", dice.sentence(3))),
                problem: None,
            })
            .collect(),
        reply: Some(dice.sentence(25)),
        ended: Ended::Finished,
    }
}

/// Half the rounds of `work` take no longer than this.
fn measure(name: &str, mut work: impl FnMut(usize)) -> Duration {
    let mut times: Vec<Duration> = (0..ROUNDS)
        .map(|round| {
            let started = Instant::now();
            work(round);
            started.elapsed()
        })
        .collect();
    times.sort();
    let (half, most) = (times[ROUNDS / 2], times[ROUNDS * 95 / 100]);
    println!("{name:<34} half within {half:>10.1?}   95 of 100 within {most:>10.1?}");
    half
}

#[test]
#[ignore = "fills a large file and measures it; run it in a release build"]
fn years_of_use_answer_at_once() {
    let folder = Folder::new("speed");
    let file = folder.file("dendri.db");
    let archive = Archive::open(&file, &EarlierFiles::none()).expect("the archive opens");
    let mut dice = Dice(0x2545_F491_4F6C_DD1D);
    let tasks = Tasks::new(archive.clone());
    let memory = Memory::new(archive.clone());
    let started = Instant::now();
    let gap = 24 * 60 * 60 / TASKS_A_DAY;
    for index in 0..TASKS {
        tasks
            .add(&made_up(&mut dice, (index * gap) as i64))
            .expect("kept");
    }
    for index in 0..NOTES {
        let note = format!("{} {index}", dice.sentence(8));
        memory.remember(&note).expect("kept");
    }
    println!(
        "{TASKS} tasks and {NOTES} notes, {:.1} MB, made in {:.1?}",
        archive.size().expect("a size") as f64 / 1_048_576.0,
        started.elapsed()
    );
    drop((archive, tasks, memory));

    let started = Instant::now();
    let archive = Archive::open(&file, &EarlierFiles::none()).expect("the archive opens");
    println!("{:<34} {:.1?}", "open it at start", started.elapsed());
    let tasks = Tasks::new(archive.clone());
    let memory = Memory::new(archive.clone());
    let past = Past::new(&archive, true);
    let history = History::new(archive);
    let requests: Vec<String> = (0..ROUNDS).map(|_| dice.sentence(8)).collect();

    let waits = [
        measure("notes for a request", |round| {
            memory.context_for(&requests[round]);
        }),
        measure("look something up", |round| {
            let question = Question {
                about: requests[round].clone(),
                ..Question::default()
            };
            past.look_up(&question).expect("an answer");
        }),
        measure("search the history page", |round| {
            let words = Wanted {
                words: requests[round][..12].to_owned(),
                ..Wanted::default()
            };
            tasks.newest(&words, 40).expect("a list");
            tasks.count(&words.words).expect("a count");
        }),
        measure("show the newest 40 tasks", |_| {
            tasks.newest(&Wanted::default(), 40).expect("a list");
        }),
        measure("count the tasks and notes", |_| {
            tasks.count("").expect("a count");
            memory.count();
        }),
        measure("keep a finished task", |round| {
            let task = made_up(&mut dice, (TASKS * gap + round) as i64);
            tasks.add(&task).expect("kept");
        }),
        measure("keep the conversation", |round| {
            history.remember(&requests[round], &requests[round], SystemTime::now());
        }),
        measure("delete one task", |round| {
            tasks.delete(round as i64 * 7 + 1).expect("deleted");
        }),
    ];
    assert!(waits.iter().all(|half| *half < LIMIT));
}
