//! The queue, and a pretence of downloading: each tick is a few megabytes.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use axum::http::Uri;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, watch};

const AT_ONCE: usize = 2;
const TICK: Duration = Duration::from_millis(250);
const MB_A_TICK: u32 = 4;

#[derive(Clone)]
pub struct Job {
    pub id: u32,
    pub link: String,
    pub name: String,
    pub state: State,
    /// None until its format is chosen.
    pub files: Vec<File>,
    /// What has happened to it, oldest first.
    pub history: Vec<String>,
    /// It has lost its connection once, which is as often as it will.
    dropped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Until somebody says which format.
    Choosing,
    Waiting,
    Running,
    Failed,
    Cancelled,
    Done,
}

/// A file, in megabytes.
#[derive(Clone)]
pub struct File {
    pub name: String,
    pub size: u32,
    pub got: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Epub,
    Pdf,
    Audio,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::Epub, Self::Pdf, Self::Audio];

    /// What a form sends for it.
    pub fn value(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Pdf => "pdf",
            Self::Audio => "audio",
        }
    }

    pub fn size(self) -> u32 {
        self.files("").iter().map(|file| file.size).sum()
    }

    fn files(self, name: &str) -> Vec<File> {
        let file = |name, size| File { name, size, got: 0 };
        match self {
            Self::Epub => vec![file(format!("{name}.epub"), 3)],
            Self::Pdf => vec![file(format!("{name}.pdf"), 90)],
            Self::Audio => (1..=12)
                .map(|part| file(format!("{name}, part {part}.mp3"), 28))
                .collect(),
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Epub => "EPUB",
            Self::Pdf => "PDF",
            Self::Audio => "Audiobook",
        })
    }
}

impl Job {
    /// A link to a file is that file. Any other is a book, in every format.
    fn new(id: u32, link: &str) -> Self {
        let path = link.split(['?', '#']).next().unwrap_or_default();
        let last = path.trim_end_matches('/').rsplit('/').next();
        let last = last.unwrap_or_default();
        let is_file = last.rsplit_once('.').is_some() && path.matches('/').count() > 2;
        let mut name = last.replace('-', " ");
        if !is_file && let Some(first) = name.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        let file = File {
            name: name.clone(),
            size: 240,
            got: 0,
        };
        Self {
            id,
            link: link.to_owned(),
            name,
            state: if is_file {
                State::Waiting
            } else {
                State::Choosing
            },
            files: if is_file { vec![file] } else { Vec::new() },
            history: vec!["Added".to_owned()],
            dropped: false,
        }
    }

    pub fn size(&self) -> u32 {
        self.files.iter().map(|file| file.size).sum()
    }

    pub fn got(&self) -> u32 {
        self.files.iter().map(|file| file.got).sum()
    }

    pub fn percent(&self) -> u32 {
        self.got() * 100 / self.size().max(1)
    }

    /// How it stands, in a few words.
    pub fn status(&self) -> String {
        match self.state {
            State::Choosing => "Which format?".to_owned(),
            State::Waiting => "Waiting for another to finish".to_owned(),
            State::Running => format!("{} of {} MB", self.got(), self.size()),
            State::Failed => self.history.last().cloned().unwrap_or_default(),
            State::Cancelled => "Cancelled".to_owned(),
            State::Done => format!("{} MB", self.size()),
        }
    }

    fn becomes(&mut self, state: State, what: impl Into<String>) {
        self.state = state;
        self.history.push(what.into());
    }

    fn advance(&mut self) {
        let next = self.files.iter_mut().find(|file| file.got < file.size);
        if let Some(file) = next {
            file.got = file.size.min(file.got + MB_A_TICK);
        }
        let (got, size) = (self.got(), self.size());
        if got == size {
            self.becomes(State::Done, "Finished");
        } else if self.files.len() > 1 && got * 2 >= size && !self.dropped {
            // So that there is something to retry.
            self.dropped = true;
            self.becomes(State::Failed, format!("Connection lost at {got} MB"));
        }
    }
}

/// Why a link cannot be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NotALink,
    /// It is this download's already.
    Listed(u32),
}

/// How many there are of what somebody might be waiting for.
pub struct Overall {
    pub under_way: usize,
    pub attention: usize,
}

/// The downloads, and word of every change to them.
#[derive(Clone, Default)]
pub struct Jobs {
    all: Arc<Mutex<All>>,
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct All {
    jobs: Vec<Job>,
    added: u32,
}

impl All {
    fn problem(&self, link: &str) -> Option<Problem> {
        let uri = link.parse::<Uri>().ok();
        if !uri.is_some_and(|uri| matches!(uri.scheme_str(), Some("http" | "https"))) {
            return Some(Problem::NotALink);
        }
        let listed = self.jobs.iter().find(|job| job.link == link);
        listed.map(|job| Problem::Listed(job.id))
    }
}

impl Jobs {
    async fn change(&self, id: u32, change: impl FnOnce(&mut Job)) {
        if let Some(job) = self
            .all
            .lock()
            .await
            .jobs
            .iter_mut()
            .find(|job| job.id == id)
        {
            change(job);
        }
        self.changed.send_replace(());
    }

    pub fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    pub async fn all(&self) -> Vec<Job> {
        self.all.lock().await.jobs.clone()
    }

    pub async fn get(&self, id: u32) -> Option<Job> {
        self.all
            .lock()
            .await
            .jobs
            .iter()
            .find(|job| job.id == id)
            .cloned()
    }

    pub async fn overall(&self) -> Overall {
        let all = self.all.lock().await;
        let count = |states: [State; 2]| {
            let of = all.jobs.iter().filter(|job| states.contains(&job.state));
            of.count()
        };
        Overall {
            under_way: count([State::Waiting, State::Running]),
            attention: count([State::Choosing, State::Failed]),
        }
    }

    pub async fn problem(&self, link: &str) -> Option<Problem> {
        self.all.lock().await.problem(link)
    }

    pub async fn add(&self, link: &str) -> Result<u32, Problem> {
        let mut all = self.all.lock().await;
        if let Some(problem) = all.problem(link) {
            return Err(problem);
        }
        all.added += 1;
        let id = all.added;
        all.jobs.push(Job::new(id, link));
        drop(all);
        self.changed.send_replace(());
        Ok(id)
    }

    // Each does nothing to a download that has moved on since the page asking for it was drawn.

    pub async fn choose(&self, id: u32, format: Format) {
        self.change(id, |job| {
            if job.state == State::Choosing {
                job.files = format.files(&job.name);
                job.becomes(State::Waiting, format!("{format} chosen"));
            }
        })
        .await;
    }

    pub async fn cancel(&self, id: u32) {
        self.change(id, |job| {
            if !matches!(job.state, State::Cancelled | State::Done) {
                job.becomes(State::Cancelled, "Cancelled");
            }
        })
        .await;
    }

    /// Carries on from what it has.
    pub async fn retry(&self, id: u32) {
        self.change(id, |job| match job.state {
            State::Cancelled if job.files.is_empty() => job.becomes(State::Choosing, "Retried"),
            State::Cancelled | State::Failed => job.becomes(State::Waiting, "Retried"),
            _ => {}
        })
        .await;
    }

    pub async fn remove(&self, id: u32) {
        self.all.lock().await.jobs.retain(|job| job.id != id);
        self.changed.send_replace(());
    }

    /// Moves on each that is running, and starts those there is now room for.
    pub async fn tick(&self) {
        let mut all = self.all.lock().await;
        let running = |job: &&mut Job| job.state == State::Running;
        let mut moved = 0;
        for job in all.jobs.iter_mut().filter(running) {
            job.advance();
            moved += 1;
        }
        let room = AT_ONCE.saturating_sub(all.jobs.iter_mut().filter(running).count());
        let waiting = all
            .jobs
            .iter_mut()
            .filter(|job| job.state == State::Waiting);
        for job in waiting.take(room) {
            job.becomes(State::Running, "Started");
            moved += 1;
        }
        drop(all);
        if moved > 0 {
            self.changed.send_replace(());
        }
    }

    pub async fn run(self) {
        let mut ticks = tokio::time::interval(TICK);
        loop {
            ticks.tick().await;
            self.tick().await;
        }
    }

    /// Some to start with.
    pub async fn sample() -> Self {
        let jobs = Self::default();
        let books = [
            ("dracula", Some(Format::Epub)),
            ("emma", Some(Format::Epub)),
            ("walden", Some(Format::Epub)),
            ("moby-dick", Some(Format::Audio)),
            ("frankenstein", Some(Format::Pdf)),
            ("the-time-machine", Some(Format::Pdf)),
            ("middlemarch", None),
        ];
        for (book, format) in books {
            let added = jobs.add(&format!("https://example.org/books/{book}")).await;
            if let (Ok(id), Some(format)) = (added, format) {
                jobs.choose(id, format).await;
            }
        }
        for _ in 0..12 {
            jobs.tick().await;
        }
        jobs
    }
}
