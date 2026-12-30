//! Reads and draws pages in the background, the most wanted first.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use eframe::egui::{self, TextureHandle, TextureOptions, Vec2};

use super::page_text::PageText;
use super::poppler;
use super::tiles::Tile;

const THREADS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Job {
    Sizes,
    Text(usize),
    Draw(Tile),
}

pub enum Done {
    Sizes(Result<Vec<Vec2>, String>),
    Text(usize, Result<PageText, String>),
    Drawn(Tile, Result<TextureHandle, String>),
}

impl Done {
    fn job(&self) -> Job {
        match self {
            Self::Sizes(_) => Job::Sizes,
            Self::Text(page, _) => Job::Text(*page),
            Self::Drawn(tile, _) => Job::Draw(*tile),
        }
    }
}

pub struct Loader {
    shared: Arc<Shared>,
    done: Receiver<Done>,
}

#[derive(Default)]
struct Shared {
    list: Mutex<List>,
    changed: Condvar,
}

#[derive(Default)]
struct List {
    wanted: Vec<Job>,
    /// Taken by a thread, until the answer was received.
    taken: HashSet<Job>,
    is_closed: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for something to do. `None` if the file was closed.
    fn next(&self) -> Option<Job> {
        let mut list = self.lock();
        loop {
            if list.is_closed {
                return None;
            }
            let List { wanted, taken, .. } = &mut *list;
            if let Some(next) = wanted.iter().position(|job| !taken.contains(job)) {
                let job = wanted.remove(next);
                taken.insert(job);
                return Some(job);
            }
            let changed = self.changed.wait(list);
            list = changed.unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Loader {
    pub fn new(ctx: &egui::Context, path: PathBuf) -> Self {
        let shared = Arc::<Shared>::default();
        let (sender, done) = mpsc::channel();
        for _ in 0..THREADS {
            let (shared, sender) = (shared.clone(), sender.clone());
            let (ctx, path) = (ctx.clone(), path.clone());
            thread::spawn(move || work(&shared, &sender, &ctx, &path));
        }
        Self { shared, done }
    }

    /// Replaces what is still to be done.
    pub fn want(&self, jobs: Vec<Job>) {
        let mut list = self.shared.lock();
        if list.wanted != jobs {
            list.wanted = jobs;
            self.shared.changed.notify_all();
        }
    }

    pub fn receive(&self) -> Vec<Done> {
        let done: Vec<Done> = self.done.try_iter().collect();
        if !done.is_empty() {
            let mut list = self.shared.lock();
            for done in &done {
                list.taken.remove(&done.job());
            }
        }
        done
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
    }
}

fn work(shared: &Shared, sender: &Sender<Done>, ctx: &egui::Context, path: &std::path::Path) {
    while let Some(job) = shared.next() {
        let done = match job {
            Job::Sizes => Done::Sizes(poppler::page_sizes(path)),
            Job::Text(page) => Done::Text(page, poppler::page_text(path, page + 1)),
            Job::Draw(tile) => {
                let picture = poppler::draw(path, tile.page + 1, tile.scale(), tile.area());
                let texture = picture
                    .map(|picture| ctx.load_texture("pdf-page", picture, TextureOptions::LINEAR));
                Done::Drawn(tile, texture)
            }
        };
        if sender.send(done).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
