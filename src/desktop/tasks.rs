use super::*;
use crate::production::{Direction, Output};
use crate::queue::{Plan, Status, Task};
use slint::{ModelRc, VecModel};
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct Worker {
    index: usize,
    pause: Arc<AtomicBool>,
    detail: String,
}

impl Controller {
    fn direction(&self) -> Direction {
        match self.window().get_batch_direction() {
            1 => Direction::Vertical,
            2 => Direction::Both,
            _ => Direction::Horizontal,
        }
    }
    fn update_plan<T>(&self, edit: impl FnOnce(&mut Plan) -> T) -> Option<T> {
        let result = self.queue.as_ref()?.borrow_mut().update(edit);
        match result {
            Ok(value) => {
                self.refresh_queue();
                self.refresh_review();
                Some(value)
            }
            Err(error) => {
                self.status(format!("任务中心无法保存进度。{error}"), true);
                None
            }
        }
    }

    pub(super) fn restore_queue(&self, no_document: bool) -> bool {
        let Some(q) = &self.queue else { return false };
        let resume = q.borrow().plan.running;
        let show = resume || (no_document && !q.borrow().plan.tasks.is_empty());
        let ui = self.window();
        ui.set_batch_limit(q.borrow().plan.limit as i32 - 1);
        ui.set_show_queue(show);
        self.refresh_queue();
        if resume {
            self.status("正在恢复上次运行的队列。", false);
            self.start_next();
        }
        show
    }
    fn refresh_queue(&self) {
        let Some(q) = &self.queue else { return };
        let queue = q.borrow();
        let plan = &queue.plan;
        let current = self.worker.borrow();
        let ui = self.window();
        let mut published = 0;
        let mut failures = 0;
        let rows = plan
            .tasks
            .iter()
            .enumerate()
            .map(|(index, task)| {
                let active = current.as_ref().filter(|w| w.index == index);
                let (stage, detail) = match &task.status {
                    Status::Waiting => match active {
                        Some(w) => (
                            (if plan.running {
                                "处理中"
                            } else {
                                "正在暂停"
                            })
                            .to_string(),
                            w.detail.clone(),
                        ),
                        None => (
                            "待处理".to_string(),
                            if task.done == task.total {
                                "已识别，可离线排版".into()
                            } else {
                                "按原页顺序处理，保留已保存的识别结果".into()
                            },
                        ),
                    },
                    Status::Failed(error) => {
                        failures += 1;
                        ("未完成".into(), error.clone())
                    }
                    Status::Published(output) => {
                        published += 1;
                        let count = output.review_pages.len();
                        let detail = if count > 0 {
                            let pages = output
                                .review_pages
                                .iter()
                                .take(8)
                                .map(u32::to_string)
                                .collect::<Vec<_>>()
                                .join("、");
                            format!(
                                "已导出 · 建议复核原第 {pages} 页{}，详见校对清单",
                                if count > 8 { "等" } else { "" }
                            )
                        } else if output.warning {
                            "已导出，部分扫描检测未完成".into()
                        } else {
                            output.directory.display().to_string()
                        };
                        (
                            if count > 0 {
                                format!("{count} 页待复核")
                            } else {
                                "已导出".into()
                            },
                            detail,
                        )
                    }
                };
                QueueRow {
                    title: task.title.clone().into(),
                    detail: detail.into(),
                    stage: stage.into(),
                    done: task.done as i32,
                    total: task.total as i32,
                    active: active.is_some(),
                    failed: matches!(task.status, Status::Failed(_)),
                    finished: matches!(task.status, Status::Published(_)),
                    format: match task.direction {
                        Direction::Horizontal => "横排",
                        Direction::Vertical => "竖排",
                        Direction::Both => "横排及竖排",
                    }
                    .into(),
                }
            })
            .collect::<Vec<_>>();
        ui.set_task_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_queue_summary(
            format!(
                "共 {} 本　已导出 {published} 本　失败 {failures} 本",
                plan.tasks.len()
            )
            .into(),
        );
        ui.set_destination(plan.destination.to_string_lossy().as_ref().into());
        ui.set_processing(current.is_some());
        ui.set_queue_running(plan.running && current.is_some());
        ui.set_queue_ready(plan.next().is_some());
    }

    pub(super) fn pick_books(self: &Rc<Self>) {
        if self.worker.borrow().is_some() || !self.can_switch() {
            return;
        }
        let Some(q) = &self.queue else { return };
        let seen = q.borrow().plan.tasks.clone();
        let directory = self.data.join("projects");
        let direction = self.direction();
        let ui = self.window();
        let parent = ui.window().window_handle();
        let weak = Rc::downgrade(self);
        ui.set_busy(true);
        if let Err(error) = slint::spawn_local(async move {
            let files = AsyncFileDialog::new()
                .set_parent(&parent)
                .add_filter("PDF", &["pdf"])
                .pick_files()
                .await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            let Some(files) = files else {
                app.window().set_busy(false);
                return;
            };
            let paths = files.into_iter().map(|f| f.path().to_owned()).collect();
            app.status("正在读取页数和核对重复书稿。", false);
            let send = app.send.clone();
            std::thread::spawn(move || {
                let result = queue::import(paths, &directory, direction, seen);
                let _ = send.send(Event::Imported(result));
            });
        }) {
            ui.set_busy(false);
            self.status(format!("无法打开文件选择窗口。{error}"), true);
        }
    }
    pub(super) fn imported(&self, import: queue::Import) {
        self.window().set_busy(false);
        let Some(count) = self.update_plan(|plan| {
            import
                .tasks
                .into_iter()
                .map(|t| usize::from(plan.add(t)))
                .sum::<usize>()
        }) else {
            return;
        };
        let mut message = format!("已加入 {count} 本，跳过 {} 本重复书稿。", import.duplicates);
        if let Some(first) = import.errors.first() {
            message.push_str(&format!("{} 本无法导入。{first}", import.errors.len()));
        }
        self.status(message, !import.errors.is_empty());
    }
    pub(super) fn add_current(&self) {
        if self.worker.borrow().is_some() || !self.can_switch() {
            return;
        }
        let Some(book) = self.current_project() else {
            return;
        };
        let task = Task::new(&book, self.direction());
        if let Some(added) = self.update_plan(|p| p.add(task)) {
            self.status(
                if added {
                    "已加入当前项目，保留选页和校对稿。"
                } else {
                    "同一原稿和选页已在队列中。"
                },
                false,
            );
        }
    }
    pub(super) fn pick_destination(self: &Rc<Self>) {
        if self.worker.borrow().is_some() {
            return;
        }
        self.choose_file(
            |dialog| dialog.pick_folder(),
            |app, folder| {
                app.update_plan(|plan| plan.destination = folder);
            },
        );
    }

    pub(super) fn task_action(&self, index: i32, action: &str) {
        let Some(q) = &self.queue else { return };
        if action == "base" {
            self.reveal(&q.borrow().plan.destination, true);
            return;
        }
        let i = index as usize;
        let Some(task) = q.borrow().plan.tasks.get(i).cloned() else {
            return;
        };
        if action == "output" {
            if let Status::Published(output) = task.status {
                self.reveal(&output.directory, false);
            }
            return;
        }
        if self.worker.borrow().is_some() || !self.can_switch() {
            return;
        }
        match action {
            "open" => {
                self.window().set_show_queue(false);
                self.open_project(task.root);
            }
            "retry" => {
                if self
                    .update_plan(|plan| plan.tasks[i].status = Status::Waiting)
                    .is_some()
                {
                    self.status("已重新排队。开始队列后将沿用原排向，保留已有成品。", false);
                }
            }
            "remove" => {
                if self.update_plan(|plan| plan.tasks.remove(i)).is_some() {
                    self.status(
                        format!("已移出队列，项目保留在 {}", task.root.display()),
                        false,
                    );
                }
            }
            _ => {}
        }
    }
    fn reveal(&self, directory: &Path, create: bool) {
        let result = (|| -> std::io::Result<()> {
            if create {
                fs::create_dir_all(directory)?;
            }
            let dir = directory.canonicalize()?;
            let command = if cfg!(target_os = "macos") {
                "open"
            } else if cfg!(windows) {
                "explorer"
            } else {
                "xdg-open"
            };
            let mut child = std::process::Command::new(command).arg(dir).spawn()?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        })();
        if let Err(error) = result {
            self.status(format!("无法打开输出目录。{error}"), true);
        }
    }
    fn with_review<T>(&self, f: impl FnOnce(&Output, u32) -> T) -> Option<T> {
        let state = self.state.borrow();
        let doc = state.document.as_ref()?;
        let queue = self.queue.as_ref()?.borrow();
        let task = queue
            .plan
            .tasks
            .iter()
            .find(|task| task.root == doc.project.root)?;
        let Status::Published(output) = &task.status else {
            return None;
        };
        if output.review_pages.is_empty() {
            return None;
        }
        Some(f(output, doc.project.pages[doc.index]))
    }
    pub(super) fn refresh_review(&self) {
        let label = self
            .with_review(|output, page| {
                let total = output.review_pages.len();
                match output.review_pages.binary_search(&page) {
                    Ok(i) => format!(
                        "上次检查　{}/{}　{}",
                        i + 1,
                        total,
                        output
                            .reasons
                            .get(i)
                            .map(String::as_str)
                            .unwrap_or("请对照扫描页")
                    ),
                    Err(_) => format!("上次检查共标记 {total} 页，校对后重新排版可更新清单。"),
                }
            })
            .unwrap_or_default();
        self.window().set_review_label(label.into());
    }
    pub(super) fn review_step(&self, forward: bool) {
        let Some(page) = self.with_review(|output, current| {
            let pages = &output.review_pages;
            let index = if forward {
                pages.partition_point(|p| *p <= current) % pages.len()
            } else {
                (pages.partition_point(|p| *p < current) + pages.len() - 1) % pages.len()
            };
            pages[index]
        }) else {
            return;
        };
        self.goto_page(&page.to_string());
    }
    pub(super) fn queue_toggle(&self) {
        if let Some(current) = self.worker.borrow().as_ref() {
            if self.update_plan(|p| p.running = false).is_some() {
                current.pause.store(true, Ordering::Release);
                self.status("正在收尾，当前批次保存后暂停。", false);
            }
            return;
        }
        if !self.can_switch() {
            return;
        }
        let limit = (self.window().get_batch_limit() + 1)
            .clamp(1, crate::scheduler::MAX_LIMIT as i32) as usize;
        if self
            .update_plan(|p| {
                p.limit = limit;
                p.running = p.next().is_some();
            })
            .is_some()
        {
            self.window().set_show_credentials(false);
            self.start_next();
        }
    }
    fn start_next(&self) {
        let Some(q) = &self.queue else { return };
        let queue = q.borrow();
        let plan = &queue.plan;
        if !plan.running || self.worker.borrow().is_some() {
            return;
        }
        let Some(index) = plan.next() else {
            return;
        };
        let task = plan.tasks[index].clone();
        let limit = plan.limit;
        let base = plan.destination.clone();
        drop(queue);
        let pause = Arc::new(AtomicBool::new(false));
        *self.worker.borrow_mut() = Some(Worker {
            index,
            pause: pause.clone(),
            detail: "正在检查项目".into(),
        });
        self.refresh_queue();
        self.status(format!("正在处理《{}》。", task.title), false);
        let send = self.send.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| {
                task.execute(&base, limit, &pause, read_credential, |progress| {
                    let _ = send.send(Event::BatchProgress(progress));
                })
            })
            .unwrap_or_else(|_| Err("该书处理异常，已保留批次。".into()));
            let _ = send.send(Event::BatchFinished(result));
        });
    }

    pub(super) fn batch_progress(&self, progress: Progress) {
        let Some(q) = &self.queue else { return };
        if let Some(current) = self.worker.borrow_mut().as_mut() {
            current.detail = progress.message;
            let mut queue = q.borrow_mut();
            let task = &mut queue.plan.tasks[current.index];
            task.done = task.done.max(progress.done.min(task.total));
        }
        self.refresh_queue();
    }

    pub(super) fn batch_finished(&self, outcome: Result<Option<Output>, String>) {
        let Some(current) = self.worker.borrow_mut().take() else {
            return;
        };
        let Some(continuing) = self.update_plan(|plan| {
            plan.finish(current.index, outcome);
            plan.running
        }) else {
            self.refresh_queue();
            return;
        };
        if self.current_project().is_some() {
            self.refresh_progress(None);
        }
        if continuing {
            self.start_next();
            return;
        }
        let Some(q) = &self.queue else {
            return;
        };
        let waiting = q.borrow().plan.next().is_some();
        let failed = q
            .borrow()
            .plan
            .tasks
            .iter()
            .any(|t| matches!(t.status, Status::Failed(_)));
        self.status(
            if waiting {
                "队列已暂停。点击开始队列可继续。"
            } else if failed {
                "队列已结束。请检查未完成的项目，修复后点重试。"
            } else {
                "队列已完成。点击成品查看书稿和校对清单。"
            },
            failed,
        );
    }
}
