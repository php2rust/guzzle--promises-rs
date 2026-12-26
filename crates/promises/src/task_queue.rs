//! Port of TaskQueue.php and TaskQueueInterface.php: the queue that runs
//! promise callbacks.
//!
//! PHP keeps one queue for the process (`Utils::queue()`); here each thread
//! has its own ([`crate::utils::queue`]), as a PHP request has its own.
//! PHP runs the queue at shutdown (`register_shutdown_function`); Rust has
//! no shutdown hook, so `with_shutdown` only records whether that is wanted
//! and [`TaskQueue::disable_shutdown`] clears it.
//!
//! Upstream: guzzlehttp/promises src/TaskQueue.php src/TaskQueueInterface.php

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Thrown};

use crate::exception::Throws;
use crate::non_serializable_trait;

/// A task: a callable that takes no argument. It is shared, as PHP's
/// closures are, so a cloned queue holds the same tasks.
#[expect(
    clippy::disallowed_types,
    reason = "a PHP closure is an object that a cloned queue shares"
)]
pub type Task = Arc<dyn Fn() -> Throws<()> + Send + Sync>;

/// A task from a closure.
pub fn task(f: impl Fn() -> Throws<()> + Send + Sync + 'static) -> Task {
    #[expect(
        clippy::disallowed_types,
        reason = "a PHP closure is an object that a cloned queue shares"
    )]
    Arc::new(f)
}

/// `GuzzleHttp\Promise\TaskQueueInterface`.
pub trait TaskQueueInterface: Send + Sync {
    /// `isEmpty()`.
    fn is_empty(&self) -> bool;

    /// `add($task)`: adds a task to the queue.
    fn add(&self, task: Task);

    /// `run()`: executes all of the tasks in the queue. A task that throws
    /// stops the run; the tasks after it stay queued.
    fn run(&self) -> Throws<()>;
}

/// `GuzzleHttp\Promise\TaskQueue`.
pub struct TaskQueue {
    enable_shutdown: AtomicBool,
    queue: Mutex<VecDeque<Task>>,
}

impl fmt::Debug for TaskQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskQueue").finish_non_exhaustive()
    }
}

impl Default for TaskQueue {
    fn default() -> Self {
        Self::new(true)
    }
}

impl Clone for TaskQueue {
    /// `clone $queue`: a queue with the same tasks.
    fn clone(&self) -> Self {
        Self {
            enable_shutdown: AtomicBool::new(self.shutdown_enabled()),
            queue: Mutex::new(
                self.queue
                    .lock()
                    .map_or_else(|_| VecDeque::new(), |q| q.clone()),
            ),
        }
    }
}

impl TaskQueue {
    /// `GuzzleHttp\Promise\TaskQueue`.
    pub const CLASS: &'static str = "GuzzleHttp\\Promise\\TaskQueue";

    /// `new TaskQueue($withShutdown)`.
    pub const fn new(with_shutdown: bool) -> Self {
        Self {
            enable_shutdown: AtomicBool::new(with_shutdown),
            queue: Mutex::new(VecDeque::new()),
        }
    }

    /// `disableShutdown()`: the queue is not run at shutdown.
    pub fn disable_shutdown(&self) {
        self.enable_shutdown.store(false, Ordering::Relaxed);
    }

    /// Whether the queue would run at shutdown.
    pub fn shutdown_enabled(&self) -> bool {
        self.enable_shutdown.load(Ordering::Relaxed)
    }

    fn dequeue(&self) -> Option<Task> {
        self.queue.lock().ok()?.pop_front()
    }
}

impl TaskQueueInterface for TaskQueue {
    fn is_empty(&self) -> bool {
        self.queue.lock().map_or(true, |q| q.is_empty())
    }

    fn add(&self, task: Task) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.push_back(task);
        }
    }

    fn run(&self) -> Throws<()> {
        while let Some(task) = self.dequeue() {
            task()?;
        }
        Ok(())
    }
}

impl PhpObject for TaskQueue {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn serialize_exception(&self) -> Option<Thrown> {
        Some(non_serializable_trait::serialize_exception(Self::CLASS))
    }

    fn instance_of(&self, class: &str) -> bool {
        matches!(
            class.trim_start_matches('\\'),
            Self::CLASS | "GuzzleHttp\\Promise\\TaskQueueInterface"
        )
    }
}
