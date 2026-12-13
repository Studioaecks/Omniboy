//! Copying the cartridge in a USB cartridge reader into the games folder:
//! from the command line, and in the background for the start screen.

use omniboy::reader::{self, Operator, Reader, Step};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

/// What copying a cartridge came to.
pub struct Outcome {
    /// The game file, now in the games folder.
    pub game: PathBuf,
    /// What the reader said the cartridge is.
    pub cartridge: String,
    /// What happened, in sentences for the player.
    pub lines: Vec<String>,
}

/// Where the search for the reader and the conversation with it are
/// written down.
pub fn log_file(data: &Path) -> PathBuf {
    data.join("reader-log.txt")
}

/// What is being copied, for a progress line.
pub fn words(step: Step) -> &'static str {
    match step {
        Step::Game => "Copying the game",
        Step::GameAgain => "Copying the game once more to be sure",
        Step::Save => "Copying the save",
    }
}

/// Finds the reader, copies its cartridge and puts the game and the save
/// in `games`. `port` names the reader's serial port when the player did.
pub fn read(
    games: &Path,
    data: &Path,
    port: Option<&Path>,
    progress: &mut dyn FnMut(Step, usize, usize),
) -> Result<Outcome, String> {
    // The log is kept however it goes. When no reader is found, how the
    // search went is all there is to go by. On a reader Omniboy has not
    // met, the conversation shows where the two misunderstood each other.
    let mut log = format!(
        "Omniboy {} looking for the reader\n",
        env!("CARGO_PKG_VERSION")
    );
    let mut search = Vec::new();
    let found = Operator::find(port, &mut search);
    for note in &search {
        log.push_str(note);
        log.push('\n');
    }
    let mut operator = match found {
        Ok(operator) => operator,
        Err(problem) => {
            log.push_str(&format!("{problem}\n"));
            let _ = std::fs::write(log_file(data), log);
            return Err(problem.to_string());
        }
    };
    log.push_str(&format!("At the reader on {}\n", operator.path.display()));
    let mut reader = Reader::new(&mut operator);
    let copied = reader.copy(progress);

    for note in &reader.notes {
        log.push_str(note);
        log.push('\n');
    }
    if let Err(problem) = &copied {
        log.push_str(&format!("{problem}\n"));
    }
    let _ = std::fs::write(log_file(data), log);

    let copied = copied.map_err(|problem| problem.to_string())?;
    let kept = reader::keep(&copied, games).map_err(|e| {
        format!(
            "The game was copied but could not be put in {}: {e}",
            games.display()
        )
    })?;
    let name = kept
        .game
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut lines = vec![if kept.new_game {
        format!("{name} is in your games.")
    } else {
        format!("{name} was in your games already.")
    }];
    match (&kept.save, kept.save_in_use) {
        (None, _) => {}
        (Some(_), true) => {
            // Omniboy plays from its own copy of a save once it has one.
            let own = data.join("saves").join(format!("{name}.sav"));
            lines.push(if own.exists() {
                "Omniboy keeps the save it already has for this game.".into()
            } else if kept.new_game {
                "Its save came along.".into()
            } else {
                "Its save is beside it.".into()
            });
        }
        (Some(save), false) => lines.push(format!(
            "Another save was beside the game, so the cartridge's is kept as \"{}\".",
            save.file_name().unwrap_or_default().to_string_lossy()
        )),
    }
    if copied.doubtful {
        lines.push(
            "Its own check sum does not match, though two copies agree. If the game \
             misbehaves, clean the cartridge and read it again."
                .into(),
        );
    }
    let cartridge = format!(
        "{}, game {} KB, {}",
        copied.cartridge.chip(),
        copied.cartridge.game_size / 1024,
        match copied.cartridge.save_size {
            0 => "no save".into(),
            size if size < 1024 => format!("save {size} bytes"),
            size => format!("save {} KB", size / 1024),
        }
    );
    Ok(Outcome {
        game: kept.game,
        cartridge,
        lines,
    })
}

/// `omniboy --read-cartridge`: copies the cartridge and says what
/// happened. True when a game came out of it.
pub fn run(games: &Path, data: &Path, port: Option<&Path>) -> bool {
    eprintln!("Looking for the reader and its cartridge.");
    let mut shown = None;
    let outcome = read(games, data, port, &mut |step, got, of| {
        let tenth = got * 10 / of.max(1);
        if shown != Some((step, tenth)) {
            shown = Some((step, tenth));
            eprintln!("{}: {}%", words(step), tenth * 10);
        }
    });
    match outcome {
        Ok(outcome) => {
            println!("Cartridge: {}", outcome.cartridge);
            for line in &outcome.lines {
                println!("{line}");
            }
            println!("{}", outcome.game.display());
            true
        }
        Err(problem) => {
            println!("{problem}");
            if log_file(data).exists() {
                println!("How it went is written in {}", log_file(data).display());
            }
            false
        }
    }
}

/// News from a cartridge being copied in the background.
pub enum News {
    /// What is being copied, and how many percent of it are done.
    Progress(Step, usize),
    Done(Result<Outcome, String>),
}

/// A cartridge being copied in the background, so the window stays alive.
pub struct Reading(Receiver<News>);

impl Reading {
    pub fn start(games: PathBuf, data: PathBuf, port: Option<PathBuf>) -> Reading {
        let (tell, news) = mpsc::channel();
        std::thread::spawn(move || {
            let mut shown = None;
            let outcome = read(&games, &data, port.as_deref(), &mut |step, got, of| {
                let percent = got * 100 / of.max(1);
                if shown != Some((step, percent)) {
                    shown = Some((step, percent));
                    let _ = tell.send(News::Progress(step, percent));
                }
            });
            let _ = tell.send(News::Done(outcome));
        });
        Reading(news)
    }

    /// The newest news since the last look, if there is any. The end of
    /// the copying is never skipped.
    pub fn latest(&self) -> Option<News> {
        let mut latest = None;
        loop {
            match self.0.try_recv() {
                Ok(done @ News::Done(_)) => return Some(done),
                Ok(progress) => latest = Some(progress),
                Err(TryRecvError::Empty) => return latest,
                Err(TryRecvError::Disconnected) => {
                    return Some(News::Done(Err(
                        "Copying the cartridge stopped unexpectedly.".into(),
                    )));
                }
            }
        }
    }
}
