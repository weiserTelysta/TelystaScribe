//! Only original, disjoint chunk numbers may run in parallel. Retrying a
//! chunk always re-enters its disk-backed state machine, never a bare POST.
use crate::paddle;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

pub const DEFAULT_LIMIT: usize = 4;
pub const MAX_LIMIT: usize = 64;
const RETRIES: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Complete,
    Paused,
}

pub fn run(
    indices: impl IntoIterator<Item = usize>,
    limit: usize,
    pause: &AtomicBool,
    work: impl Fn(usize, usize) -> Result<(), String> + Sync,
    notice: impl Fn(String),
) -> Result<Outcome, String> {
    schedule(indices, limit, pause, work, notice, |delay| {
        for _ in 0..delay * 5 {
            if pause.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
    })
}

fn schedule(
    indices: impl IntoIterator<Item = usize>,
    limit: usize,
    pause: &AtomicBool,
    work: impl Fn(usize, usize) -> Result<(), String> + Sync,
    notice: impl Fn(String),
    wait: impl Fn(u64),
) -> Result<Outcome, String> {
    let mut pending: VecDeque<_> = indices.into_iter().map(|i| (i, 0u8)).collect();
    let limit = limit.clamp(1, MAX_LIMIT);
    let mut width = 1;
    let mut recovering = false;
    while !pending.is_empty() {
        if pause.load(Ordering::Acquire) {
            return Ok(Outcome::Paused);
        }
        let retries = pending
            .iter()
            .take_while(|(_, attempt)| *attempt > 0)
            .count();
        let count = width.min(if retries > 0 { retries } else { pending.len() });
        // Drain the current wave before backoff. A slow or failed request can
        // never cause a second worker to take the same page range.
        let completed = thread::scope(|scope| {
            let work = &work;
            let workers = pending
                .drain(..count)
                .map(|(index, attempt)| (index, attempt, scope.spawn(move || work(index, count))))
                .collect::<Vec<_>>();
            workers
                .into_iter()
                .map(|(index, attempt, worker)| {
                    (
                        index,
                        attempt,
                        worker
                            .join()
                            .unwrap_or_else(|_| Err("识别工作线程异常退出，已保留进度。".into())),
                    )
                })
                .collect::<Vec<_>>()
        });
        if pause.load(Ordering::Acquire) {
            return Ok(Outcome::Paused);
        }
        let mut delay = 0;
        let mut retries = Vec::new();
        for (index, attempt, result) in completed {
            if let Err(error) = result {
                if attempt == RETRIES {
                    return Err(format!("第 {} 批重试后仍失败。{error}", index + 1));
                }
                let Some(minimum) = paddle::retry_delay(&error) else {
                    return Err(format!("第 {} 批。{error}", index + 1));
                };
                delay = delay.max(minimum.max(2u64 << attempt));
                retries.push((index, attempt + 1));
            }
        }
        if retries.is_empty() {
            width = limit.min(if recovering { width + 1 } else { width * 2 });
        } else {
            width = (width / 2).max(1);
            recovering = true;
            notice(format!(
                "网络暂时不可用或服务繁忙，{delay} 秒后重试 {} 批，并发上限降至 {width}",
                retries.len()
            ));
            // Retry without submitting unrelated batches during recovery.
            for item in retries.into_iter().rev() {
                pending.push_front(item);
            }
            wait(delay);
        }
    }
    Ok(if pause.load(Ordering::Acquire) {
        Outcome::Paused
    } else {
        Outcome::Complete
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn doubles_then_backs_off_and_retries_only_the_failed_chunk() {
        let log = Mutex::new(Vec::new());
        let sleeps = Mutex::new(Vec::new());
        let result = schedule(
            0..12,
            4,
            &AtomicBool::new(false),
            |index, width| {
                let mut log = log.lock().unwrap();
                let first = !log.iter().any(|&(i, _)| i == index);
                log.push((index, width));
                if index == 5 && first {
                    return Err("Retry-After=9 Submit returned HTTP 429.".into());
                }
                Ok(())
            },
            |_| {},
            |n| sleeps.lock().unwrap().push(n),
        );
        assert_eq!(result, Ok(Outcome::Complete));
        let mut log = log.into_inner().unwrap();
        assert_eq!(log.len(), 13);
        assert_eq!(sleeps.into_inner().unwrap(), [9]);
        log.sort();
        assert_eq!(
            &log[..7],
            &[(0, 1), (1, 2), (2, 2), (3, 4), (4, 4), (5, 1), (5, 4)]
        );
        assert_eq!(log.iter().filter(|(_, n)| *n == 4).count(), 4);
    }

    #[test]
    fn stops_after_bounded_retries_and_never_retries_auth_errors() {
        for (message, expected) in [
            ("Status check timed out.", 4),
            ("Submit returned HTTP 401.", 1),
            ("Status check returned HTTP 503.", 4),
        ] {
            let calls = AtomicUsize::new(0);
            assert!(
                schedule(
                    0..4,
                    8,
                    &AtomicBool::new(false),
                    |_, _| {
                        calls.fetch_add(1, Ordering::Relaxed);
                        Err(message.into())
                    },
                    |_| {},
                    |_| {}
                )
                .is_err()
            );
            assert_eq!(calls.load(Ordering::Relaxed), expected);
        }
    }

    #[test]
    fn pause_stops_new_waves() {
        let paused = AtomicBool::new(false);
        let result = run(
            0..20,
            4,
            &paused,
            |i, _| {
                assert_eq!(i, 0);
                paused.store(true, Ordering::Release);
                Ok(())
            },
            |_| {},
        );
        assert_eq!(result, Ok(Outcome::Paused));
    }
}
