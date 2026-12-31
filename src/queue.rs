use crate::{
    pdf,
    production::{self, Direction, Output},
    project::{self, Progress, Project},
    scheduler,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Serialize, Deserialize)]
pub enum Status {
    Waiting,
    Failed(String),
    Published(Output),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Task {
    pub root: PathBuf,
    pub title: String,
    pub total: u32,
    pub done: u32,
    pub direction: Direction,
    pub status: Status,
    #[serde(default)] pub engine:Option<crate::ocr::Selection>,
    key: String,
}

fn selection_key(book: &Project) -> String {
    let mut hash = Sha256::new();
    hash.update(&book.fingerprint);
    for page in &book.pages {
        hash.update(page.to_le_bytes());
    }
    format!("{:x}", hash.finalize())
}

impl Task {
    pub fn new(book: &Project, direction: Direction) -> Self {
        Self {
            root: book.root.clone(),
            title: book.title.clone(),
            total: book.pages.len() as u32,
            done: book.completed_pages(),
            direction,
            status: Status::Waiting,
            engine:crate::ocr::pinned(book).ok().flatten(),
            key: selection_key(book),
        }
    }

    pub fn execute(
        &self,
        base: &Path,
        limit: usize,
        paused: &AtomicBool,
        credential: impl FnOnce() -> Result<String, String>,
        report: impl Fn(Progress) + Sync,
    ) -> Result<Option<Output>, String> {
        let book = Project::open(&self.root)?;
        if selection_key(&book) != self.key {
            return Err("项目的原稿或选页已变化，请重新加入。".into());
        }
        if paused.load(Ordering::Acquire) {
            return Ok(None);
        }
        if book.completed_pages() < self.total {
            let data=project::default_data_dir()?;
            let choice=match &self.engine { Some(c)=>c.clone(),None=>crate::ocr::choose(&data,&book,None)? };
            if crate::ocr::run(&book,&data,&choice,limit,paused,credential,&report)? == scheduler::Outcome::Paused
            {
                return Ok(None);
            }
        }
        if paused.load(Ordering::Acquire) {
            return Ok(None);
        }
        report(Progress {
            done: self.total,
            total: self.total,
            message: "正在自动排版、校验并导出".into(),
        });
        production::publish(&book, base, self.direction).map(Some)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Plan {
    pub running: bool,
    pub destination: PathBuf,
    pub limit: usize,
    pub tasks: Vec<Task>,
}

impl Plan {
    pub fn next(&self) -> Option<usize> {
        self.tasks
            .iter()
            .position(|t| matches!(t.status, Status::Waiting))
    }
    pub fn add(&mut self, task: Task) -> bool {
        if self
            .tasks
            .iter()
            .any(|t| t.root == task.root || t.key == task.key)
        {
            return false;
        }
        self.tasks.push(task);
        true
    }
    pub fn finish(&mut self, i: usize, outcome: Result<Option<Output>, String>) {
        let task = &mut self.tasks[i];
        task.status = match outcome {
            Ok(Some(output)) => {
                task.done = task.total;
                Status::Published(output)
            }
            Ok(None) => {
                self.running = false;
                Status::Waiting
            }
            Err(error) => Status::Failed(error),
        };
        if self.next().is_none() {
            self.running = false;
        }
    }
}

pub struct Queue {
    file: PathBuf,
    _guard: File,
    pub plan: Plan,
}
impl Queue {
    pub fn open(data: &Path) -> Result<Self, String> {
        fs::create_dir_all(data).map_err(|e| e.to_string())?;
        let guard = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(data.join("queue.lock"))
            .map_err(|e| e.to_string())?;
        guard
            .try_lock()
            .map_err(|_| "另一客户端正在使用任务中心。")?;
        let file = data.join("queue.json");
        let mut plan: Plan = match fs::read(&file) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|_| "任务记录无效，原记录已保留。")?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Plan {
                running: false,
                destination: data.join("exports"),
                limit: scheduler::DEFAULT_LIMIT,
                tasks: Vec::new(),
            },
            Err(e) => return Err(e.to_string()),
        };
        plan.limit = plan.limit.clamp(1, scheduler::MAX_LIMIT);
        if plan.next().is_none() {
            plan.running = false;
        }
        Ok(Self {
            file,
            _guard: guard,
            plan,
        })
    }

    // A running task stays Waiting on disk until the entire output is published.
    // Page files and job receipts, not the displayed counters, are the checkpoint.
    pub fn update<T>(&mut self, edit: impl FnOnce(&mut Plan) -> T) -> Result<T, String> {
        let mut draft = self.plan.clone();
        let value = edit(&mut draft);
        let bytes = serde_json::to_vec_pretty(&draft).map_err(|e| e.to_string())?;
        project::write_atomic(&self.file, &bytes, true)?;
        self.plan = draft;
        Ok(value)
    }
}

pub struct Import {
    pub tasks: Vec<Task>,
    pub errors: Vec<String>,
    pub duplicates: usize,
}

pub fn import(
    paths: Vec<PathBuf>,
    directory: &Path,
    direction: Direction,
    mut seen: Vec<Task>,
) -> Import {
    let mut result = Import {
        tasks: Vec::new(),
        errors: Vec::new(),
        duplicates: 0,
    };
    for path in paths {
        let create = || -> Result<Option<Task>, String> {
            let count = pdf::page_count(&path)?;
            fs::create_dir_all(directory).map_err(|e| e.to_string())?;
            let folder = tempfile::Builder::new()
                .prefix("book-")
                .tempdir_in(directory)
                .map_err(|e| e.to_string())?;
            let title = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let book = Project::create(folder.path(), &path, count, (1..=count).collect(), title)?;
            let task = Task::new(&book, direction);
            if seen.iter().any(|t| t.key == task.key) {
                return Ok(None);
            }
            book.save_view_state(&project::ViewState {
                page: 1,
                vertical: direction == Direction::Vertical,
            })?;
            let _ = folder.keep();
            Ok(Some(task))
        };
        match create() {
            Ok(Some(task)) => {
                seen.push(task.clone());
                result.tasks.push(task);
            }
            Ok(None) => result.duplicates += 1,
            Err(error) => result.errors.push(format!(
                "{}　{error}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::write_atomic;
    fn book(base: &Path, name: &str) -> Project {
        let source = base.join(format!("{name}.pdf"));
        fs::write(&source, name).unwrap();
        let p = Project::create(&base.join(name), &source, 1, vec![1], "同名书".into()).unwrap();
        write_atomic(
            &p.root.join("pages/00001/ocr.md"),
            "正文".repeat(120).as_bytes(),
            false,
        )
        .unwrap();
        p
    }
    #[test]
    fn persists_run_intent_skips_duplicates_and_isolates_failure() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let first = book(root, "a");
        let second = book(root, "b");
        {
            let mut queue = Queue::open(root).unwrap();
            assert!(Queue::open(root).is_err());
            queue
                .update(|plan| {
                    assert!(plan.add(Task::new(&first, Direction::Horizontal)));
                    assert!(!plan.add(Task::new(&first, Direction::Vertical)));
                    assert!(plan.add(Task::new(&second, Direction::Both)));
                    plan.running = true;
                })
                .unwrap();
        }
        let mut queue = Queue::open(root).unwrap();
        assert!(queue.plan.running);
        assert_eq!(queue.plan.next(), Some(0));
        queue
            .update(|p| p.finish(0, Err("example".into())))
            .unwrap();
        assert_eq!(queue.plan.next(), Some(1));
        let run = || {
            queue.plan.tasks[1]
                .execute(
                    &queue.plan.destination,
                    2,
                    &AtomicBool::new(false),
                    || panic!("offline export requested a credential"),
                    |_| {},
                )
                .unwrap()
                .unwrap()
        };
        let a = run();
        let b = run();
        assert_ne!(a.directory, b.directory);
        assert!(a.directory.join("report.json").is_file());
        assert_eq!(fs::read_dir(&b.directory).unwrap().count(), 5);
        queue.update(|p| p.finish(1, Ok(Some(b)))).unwrap();
        drop(queue);
        let q = Queue::open(root).unwrap();
        assert!(!q.plan.running);
        assert_eq!(q.plan.next(), None);
        assert!(matches!(q.plan.tasks[0].status, Status::Failed(_)));
    }

    #[test]
    fn broken_state_is_not_overwritten_and_pause_persists() {
        let dir = tempfile::tempdir().unwrap();
        let p = book(dir.path(), "a");
        let mut q = Queue::open(dir.path()).unwrap();
        q.update(|plan| {
            plan.add(Task::new(&p, Direction::Both));
            plan.running = true;
            plan.finish(0, Ok(None));
        })
        .unwrap();
        drop(q);
        assert!(!Queue::open(dir.path()).unwrap().plan.running);
        let path = dir.path().join("queue.json");
        fs::write(&path, b"oops").unwrap();
        assert!(Queue::open(dir.path()).is_err());
        assert_eq!(fs::read(path).unwrap(), b"oops");
    }
}

#[cfg(test)]
mod replay {
    use super::*;
    // Optional, strictly offline replay of two or more existing full-book projects.
    // Only their saved job receipts and local JSONL are staged, never credentials.
    #[test]
    #[ignore = "set TELYSTA_REPLAY_ROOT to a directory of complete, unsplit full-book projects"]
    fn real_pdfs_multi_import_and_recover() {
        let root = PathBuf::from(std::env::var_os("TELYSTA_REPLAY_ROOT").unwrap());
        let old: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .filter_map(|e| Project::open(&e.ok()?.path()).ok())
            .collect();
        assert!(old.len() >= 2);
        let mut files: Vec<_> = old.iter().map(|p| p.source.clone()).collect();
        files.push(files[0].clone());
        let temp = tempfile::tempdir().unwrap();
        files.push(temp.path().join("missing.pdf"));
        let imported = import(files, temp.path(), Direction::Both, Vec::new());
        assert_eq!(imported.tasks.len(), old.len());
        assert_eq!(imported.duplicates, 1);
        assert_eq!(imported.errors.len(), 1);
        for (task, original) in imported.tasks.iter().zip(old) {
            let copy = Project::open(&task.root).unwrap();
            assert_eq!(copy.pages, original.pages);
            for entry in fs::read_dir(original.root.join("ocr")).unwrap() {
                let entry = entry.unwrap();
                if !entry.file_name().to_string_lossy().starts_with("chunk-") {
                    continue;
                }
                let dir = copy.root.join("ocr").join(entry.file_name());
                fs::create_dir_all(dir.join("result")).unwrap();
                for file in ["job.json", "result/result.jsonl"] {
                    fs::copy(entry.path().join(file), dir.join(file)).unwrap();
                }
            }
            let pause = AtomicBool::new(false);
            copy.run_ocr(None, 4, &pause, |p| {
                if p.done >= 24 {
                    pause.store(true, Ordering::Release)
                }
            })
            .unwrap();
            assert!(copy.completed_pages() < task.total);
            pause.store(false, Ordering::Release);
            let resumed = Project::open(&task.root).unwrap();
            task.execute(
                &temp.path().join("out"),
                4,
                &pause,
                || Err("offline".into()),
                |_| {},
            )
            .unwrap()
            .unwrap();
            for n in &original.pages {
                let old_text =
                    fs::read(original.root.join(format!("pages/{n:05}/ocr.md"))).unwrap();
                assert_eq!(
                    resumed.read_page(*n).unwrap().unwrap().as_bytes(),
                    old_text,
                    "page {n}"
                );
            }
            println!("{} 页已按原序恢复", task.total);
        }
    }
}
