//! Searching the text of all documents in a project.

mod contents;
pub mod excerpt;
pub mod highlight;
mod matching;
mod office;
pub mod ui;

use std::collections::HashMap;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};
use std::{fs, thread};

use eframe::egui;

use super::files::ProjectFile;
use super::table::column_letter;
use contents::Section;
pub use contents::SectionKind;
pub use matching::Query;

/// Matches in one file beyond this only make the list longer.
pub const MAX_PER_FILE: usize = 50;
/// Reading datasheets takes the most time, and each is read by one thread.
const MAX_THREADS: usize = 4;
/// How long, in seconds, the user must pause before the files are read.
const DELAY: f64 = 0.15;
/// How long, in seconds, the previous results stay while new ones come in.
const PATIENCE: f64 = 0.3;

type Contents = Arc<Result<Vec<Section>, String>>;

/// A file with the query in it, or one that couldn't be searched.
struct Answer {
    /// The place of the file in the list, to keep that order.
    index: usize,
    result: Result<FileMatches, Unsearched>,
}

pub struct FileMatches {
    pub file: ProjectFile,
    pub matches: Vec<Match>,
    contents: Contents,
}

pub struct Unsearched {
    pub name: String,
    pub reason: String,
}

/// One place where the query was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    section: usize,
    /// In bytes of the section.
    pub range: Range<usize>,
    pub snippet: Snippet,
    /// Such as `Line 12`. Empty if there is nothing useful to say.
    pub place: String,
}

/// A match with the words around it, on one line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snippet {
    pub before: String,
    pub found: String,
    pub after: String,
}

impl FileMatches {
    pub fn section(&self, found: &Match) -> &Section {
        // Only files that could be read have matches.
        match &*self.contents {
            Ok(sections) => &sections[found.section],
            Err(_) => unreachable!("a match in a file without text"),
        }
    }
}

/// The search of one project. It remembers the text of files it has read.
#[derive(Default)]
pub struct Searcher {
    cache: Arc<Cache>,
    query: Option<Query>,
    /// When to read the files, if that is still to be done.
    start_at: Option<f64>,
    shown: Option<Search>,
    /// Takes the place of `shown` once it has something to show.
    next: Option<Search>,
}

/// The answers to one query.
pub struct Search {
    pub query: Query,
    pub files: Vec<(usize, FileMatches)>,
    pub unsearched: Vec<(usize, Unsearched)>,
    pub is_done: bool,
    started_at: f64,
    answers: Receiver<Answer>,
    is_cancelled: Arc<AtomicBool>,
}

impl Searcher {
    /// What was found, or `None` if nothing is being looked for.
    pub fn results(&self) -> Option<&Search> {
        self.shown.as_ref()
    }

    /// Whether there is something to look for.
    pub fn is_active(&self) -> bool {
        self.query.is_some()
    }

    /// Searches again, because files may have changed.
    pub fn refresh(&mut self) {
        if self.query.is_some() {
            self.start_at.get_or_insert(0.0);
        }
    }

    /// Call every frame, with what is typed and the files if they are known.
    pub fn update(&mut self, ctx: &egui::Context, typed: &str, files: Option<&[ProjectFile]>) {
        let now = ctx.input(|i| i.time);
        let query = Query::new(typed);
        if self.query != query {
            self.start_at = query.is_some().then_some(now + DELAY);
            if query.is_none() {
                self.shown = None;
            }
            self.next = None;
            self.query = query;
        }
        if let (Some(query), Some(files), Some(start_at)) = (&self.query, files, self.start_at) {
            if now >= start_at {
                self.start_at = None;
                let files = files.to_vec();
                self.next = Some(Search::start(ctx, query.clone(), files, &self.cache, now));
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(start_at - now));
            }
        }
        if let Some(shown) = &mut self.shown {
            shown.receive();
        }
        if let Some(next) = &mut self.next {
            next.receive();
            if next.is_done || self.shown.is_none() || now - next.started_at >= PATIENCE {
                self.shown = self.next.take();
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(PATIENCE));
            }
        }
    }
}

impl Search {
    fn start(
        ctx: &egui::Context,
        query: Query,
        files: Vec<ProjectFile>,
        cache: &Arc<Cache>,
        now: f64,
    ) -> Self {
        let (sender, answers) = mpsc::channel();
        let is_cancelled = Arc::new(AtomicBool::new(false));
        let work = Arc::new(Work {
            query: query.clone(),
            files,
            next: AtomicUsize::new(0),
            is_cancelled: is_cancelled.clone(),
            cache: cache.clone(),
        });
        let threads = thread::available_parallelism().map_or(1, |n| n.get().min(MAX_THREADS));
        for _ in 0..threads {
            let (work, sender, ctx) = (work.clone(), sender.clone(), ctx.clone());
            thread::spawn(move || {
                work.run(&sender, &ctx);
                drop(sender);
                // The last thread to end shows that everything was searched.
                ctx.request_repaint();
            });
        }
        Self {
            query,
            files: vec![],
            unsearched: vec![],
            is_done: false,
            started_at: now,
            answers,
            is_cancelled,
        }
    }

    fn receive(&mut self) {
        loop {
            match self.answers.try_recv() {
                Ok(Answer { index, result }) => match result {
                    Ok(file) => insert(&mut self.files, index, file),
                    Err(problem) => insert(&mut self.unsearched, index, problem),
                },
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.is_done = true;
                    return;
                }
            }
        }
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }
}

fn insert<T>(list: &mut Vec<(usize, T)>, index: usize, item: T) {
    let at = list.partition_point(|(other, _)| *other < index);
    list.insert(at, (index, item));
}

/// What the threads of one search share.
struct Work {
    query: Query,
    files: Vec<ProjectFile>,
    next: AtomicUsize,
    is_cancelled: Arc<AtomicBool>,
    cache: Arc<Cache>,
}

impl Work {
    fn run(&self, sender: &Sender<Answer>, ctx: &egui::Context) {
        while !self.is_cancelled.load(Ordering::Relaxed) {
            let index = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(file) = self.files.get(index) else {
                return;
            };
            if let Some(result) = self.search(file) {
                if sender.send(Answer { index, result }).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        }
    }

    /// `None` if the query isn't in the file.
    fn search(&self, file: &ProjectFile) -> Option<Result<FileMatches, Unsearched>> {
        let contents = self.cache.read(file);
        let sections = match &*contents {
            Ok(sections) => sections,
            Err(reason) => {
                return Some(Err(Unsearched {
                    name: file.name.clone(),
                    reason: reason.clone(),
                }));
            }
        };
        let mut matches = vec![];
        for (index, section) in sections.iter().enumerate() {
            let ranges = self.query.find(&section.text, MAX_PER_FILE - matches.len());
            let mut lines = LineCounter::default();
            matches.extend(ranges.into_iter().map(|range| Match {
                section: index,
                place: place(section, &range, &mut lines),
                snippet: snippet(section, &range),
                range,
            }));
            if matches.len() == MAX_PER_FILE {
                break;
            }
        }
        (!matches.is_empty()).then(|| {
            Ok(FileMatches {
                file: file.clone(),
                matches,
                contents,
            })
        })
    }
}

fn place(section: &Section, range: &Range<usize>, lines: &mut LineCounter) -> String {
    match &section.kind {
        SectionKind::Lines => format!("Line {}", lines.line_at(&section.text, range.start)),
        SectionKind::Page(page) => format!("Page {page}"),
        SectionKind::Row { row, cells } => {
            format!("{}{}", column_letter(column_at(cells, range)), row + 1)
        }
        SectionKind::Document | SectionKind::Drawing(_) => String::new(),
    }
}

/// The column in which a match starts.
pub fn column_at(cells: &[usize], range: &Range<usize>) -> usize {
    cells
        .partition_point(|start| *start <= range.start)
        .saturating_sub(1)
}

/// Counts lines without starting over for every match.
#[derive(Default)]
struct LineCounter {
    line: usize,
    at: usize,
}

impl LineCounter {
    /// Must be called with increasing places.
    fn line_at(&mut self, text: &str, at: usize) -> usize {
        self.line += text[self.at..at].matches('\n').count();
        self.at = at;
        self.line + 1
    }
}

fn snippet(section: &Section, range: &Range<usize>) -> Snippet {
    const BEFORE: usize = 30;
    const AFTER: usize = 80;
    let (before, after) = (&section.text[..range.start], &section.text[range.end..]);
    // The lines of a PDF are short pieces of sentences. Those of a note mean something.
    let stops = |c: char| c == '\n' && !matches!(section.kind, SectionKind::Page(_));

    let line = before.rfind(stops).map_or(0, |at| at + 1);
    let start = before[line..].char_indices().rev().nth(BEFORE);
    let start = start.map_or(line, |(at, _)| {
        // Starts with a whole word, if there is one.
        let at = line + at;
        before[at..].find(' ').map_or(at, |space| at + space)
    });
    let line = after.find(stops).unwrap_or(after.len());
    let end = after[..line].char_indices().nth(AFTER);
    let end = end.map_or(line, |(at, _)| at);
    let cut = if start > 0 && !before[..start].ends_with('\n') {
        "…"
    } else {
        ""
    };
    Snippet {
        before: format!("{cut}{}", tidy(&before[start..]).trim_start()),
        found: tidy(&section.text[range.clone()]),
        after: tidy(&after[..end]).trim_end().to_owned(),
    }
}

/// Puts a text on one line, and marks where a table cell or a value of a part ends.
fn tidy(text: &str) -> String {
    let mut tidy = String::new();
    for c in text.chars() {
        match c {
            '\t' => tidy.push_str(" · "),
            _ if !c.is_whitespace() => tidy.push(c),
            _ if !tidy.ends_with(' ') => tidy.push(' '),
            _ => {}
        }
    }
    tidy
}

/// The text of files that were read before, until they change.
#[derive(Default)]
struct Cache(Mutex<HashMap<PathBuf, Entry>>);

struct Entry {
    size: u64,
    modified: Option<SystemTime>,
    /// Filled by the first thread that needs it, while others wait.
    contents: Arc<OnceLock<Contents>>,
}

impl Cache {
    fn read(&self, file: &ProjectFile) -> Contents {
        let metadata = fs::metadata(&file.path).ok();
        // The file may have grown since the folder was listed.
        let size = metadata.as_ref().map_or(file.size, fs::Metadata::len);
        let modified = metadata.and_then(|m| m.modified().ok());
        let contents = {
            let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = entries.get(&file.path);
            match entry.filter(|entry| entry.size == size && entry.modified == modified) {
                Some(entry) => entry.contents.clone(),
                None => {
                    let contents = Arc::default();
                    let entry = Entry {
                        size,
                        modified,
                        contents: Arc::clone(&contents),
                    };
                    entries.insert(file.path.clone(), entry);
                    contents
                }
            }
        };
        let read = || {
            let file = ProjectFile {
                size,
                ..file.clone()
            };
            // One strange file must not stop the search of the others.
            let result = catch_unwind(AssertUnwindSafe(|| contents::read(&file)));
            Arc::new(result.unwrap_or_else(|_| Err("can't be read".to_owned())))
        };
        contents.get_or_init(read).clone()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::projects::files;

    fn search(folder: &Path, query: &str) -> Search {
        let files = files::scan(folder).unwrap().files;
        let ctx = egui::Context::default();
        let query = Query::new(query).unwrap();
        let mut search = Search::start(&ctx, query, files, &Arc::default(), 0.0);
        while !search.is_done {
            search.receive();
            thread::yield_now();
        }
        search
    }

    fn lines(search: &Search) -> Vec<String> {
        let mut lines = vec![];
        for (_, file) in &search.files {
            for found in &file.matches {
                let Snippet {
                    before,
                    found: hit,
                    after,
                } = &found.snippet;
                let (name, place) = (&file.file.name, &found.place);
                lines.push(format!("{name} {place}: {before}[{hit}]{after}"));
            }
        }
        lines
    }

    #[test]
    fn finds_text_in_every_kind_of_document() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(folder.path().join(name), text).unwrap();
        write("ideas.md", "# Fuzz\n\nTry a BC108 here,\nor two bc108s\n");
        write("bom.csv", "Ref,Value\nQ1,BC108\n");
        write("fuzz.ino", "// BC108\n");
        write(
            "fuzz.kicad_sch",
            r#"(kicad_sch (lib_symbols (symbol "BC108")) (symbol (at 1 2 0) (uuid "x")
               (property "Reference" "Q1") (property "Value" "BC108")))"#,
        );
        write("photo.png", "BC108");
        write("old.doc", "BC108");
        let search = search(folder.path(), "bc108");
        assert_eq!(
            lines(&search),
            [
                "ideas.md Line 3: Try a [BC108] here,",
                "ideas.md Line 4: or two [bc108]s",
                "fuzz.kicad_sch : Q1 · [BC108]",
                "bom.csv B2: Q1 · [BC108]",
                "fuzz.ino Line 1: // [BC108]",
            ]
        );
        assert_eq!(search.unsearched.len(), 1);
        assert_eq!(search.unsearched[0].1.name, "old.doc");
    }

    #[test]
    fn a_long_line_is_cut_around_the_match() {
        let text = format!("{}needle{}", "word ".repeat(50), " more".repeat(50));
        let section = Section {
            text,
            kind: SectionKind::Lines,
        };
        let snippet = snippet(&section, &(250..256));
        assert_eq!(snippet.before, "…word word word word word word ");
        assert_eq!(snippet.found, "needle");
        assert_eq!(snippet.after.len(), 80);
    }

    #[test]
    fn a_changed_file_is_read_again() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.md");
        let cache = Cache::default();
        let read = || {
            let files = files::scan(folder.path()).unwrap().files;
            cache.read(&files[0]).as_ref().as_ref().unwrap()[0]
                .text
                .clone()
        };
        fs::write(&path, "one").unwrap();
        assert_eq!(read(), "one");
        fs::write(&path, "three").unwrap();
        assert_eq!(read(), "three");
    }
}
