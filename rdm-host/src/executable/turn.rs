//! Whose turn it is with each shared child process: a lock that is had in
//! the order it was asked for, waits no longer than it is told to, and
//! refuses a wait that could never end.
//!
//! A request runs on one thread from beginning to end, the calls it makes
//! through the host included, so the thread stands for the request: it holds
//! one turn for each extension it is in the middle of calling, and waits for
//! at most one more.
//!
//! One table, [`TABLE`], says for every lock of the process who holds it and
//! who waits for it. That is what a mutex per lock could not tell: before a
//! thread starts to wait, it follows the lock to its holder, that holder to
//! the lock it waits for in turn, and so on. When that leads back to the
//! thread itself, neither could ever go on, and it is refused at once. Only
//! a new wait can close such a ring, and the table is locked while one is
//! checked and begun, so of the requests that would close it exactly one is
//! refused, and the others go on. A thread that is only queued needs no
//! check of its own: it becomes the holder, or waits behind one that does.
//!
//! The table is locked for no longer than it takes to look something up or
//! change it. Nothing else is locked meanwhile, and nothing waits for it.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};
use std::time::Instant;

/// Every lock's holder and queue.
static TABLE: LazyLock<Mutex<Table>> = LazyLock::new(Mutex::default);

/// Told whenever a turn passes on.
static PASSED: Condvar = Condvar::new();

/// Who holds and who waits, by lock. A lock nobody holds is not in it.
#[derive(Default)]
struct Table {
    held: HashMap<u64, Held>,
    /// The lock each waiting thread waits for.
    waiting: HashMap<ThreadId, u64>,
}

/// One lock that is held.
struct Held {
    holder: ThreadId,
    /// Who waits, first come first.
    queue: VecDeque<ThreadId>,
}

impl Table {
    fn holds(&self, thread: ThreadId, lock: u64) -> bool {
        self.held
            .get(&lock)
            .is_some_and(|held| held.holder == thread)
    }

    /// Whether `thread`, waiting for `lock`, would wait for itself.
    fn closes_a_ring(&self, thread: ThreadId, lock: u64) -> bool {
        let mut lock = lock;
        while let Some(held) = self.held.get(&lock) {
            if held.holder == thread {
                return true;
            }
            match self.waiting.get(&held.holder) {
                Some(next) => lock = *next,
                None => return false,
            }
        }
        false
    }

    /// Gives `lock` to whoever has waited for it longest.
    fn pass_on(&mut self, lock: u64) {
        let Some(held) = self.held.get_mut(&lock) else {
            return;
        };
        match held.queue.pop_front() {
            Some(next) => {
                held.holder = next;
                self.waiting.remove(&next);
            }
            None => {
                self.held.remove(&lock);
            }
        }
    }
}

fn table() -> MutexGuard<'static, Table> {
    TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why a turn was not had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refused {
    /// The deadline passed.
    Deadline,
    /// The holder waits, itself or through others, for the caller.
    Crossed,
}

/// A value one thread has at a time, in turn.
pub(super) struct Turns<T> {
    lock: u64,
    /// Locked only by the thread whose turn it is, so never waited for.
    value: Mutex<T>,
}

impl<T> Turns<T> {
    pub(super) fn new(value: T) -> Turns<T> {
        static LOCKS: AtomicU64 = AtomicU64::new(0);
        Turns {
            lock: LOCKS.fetch_add(1, Ordering::Relaxed),
            value: Mutex::new(value),
        }
    }

    /// The caller's turn, waited for until `deadline`, or without limit.
    ///
    /// A holder that panicked passes its turn on like any other.
    pub(super) fn take(&self, deadline: Option<Instant>) -> Result<Turn<'_, T>, Refused> {
        let me = thread::current().id();
        let mut table = table();
        if table.closes_a_ring(me, self.lock) {
            return Err(Refused::Crossed);
        }
        let Table { held, waiting } = &mut *table;
        match held.entry(self.lock) {
            Entry::Vacant(free) => {
                free.insert(Held {
                    holder: me,
                    queue: VecDeque::new(),
                });
            }
            Entry::Occupied(taken) => {
                taken.into_mut().queue.push_back(me);
                waiting.insert(me, self.lock);
            }
        }
        while !table.holds(me, self.lock) {
            let left = deadline.map(|at| at.saturating_duration_since(Instant::now()));
            table = match left {
                Some(left) if left.is_zero() => {
                    table.waiting.remove(&me);
                    if let Some(held) = table.held.get_mut(&self.lock) {
                        held.queue.retain(|waiting| *waiting != me);
                    }
                    return Err(Refused::Deadline);
                }
                Some(left) => {
                    PASSED
                        .wait_timeout(table, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => PASSED.wait(table).unwrap_or_else(PoisonError::into_inner),
            };
        }
        drop(table);
        Ok(Turn {
            lock: self.lock,
            value: Some(self.value.lock().unwrap_or_else(PoisonError::into_inner)),
        })
    }

    /// How many threads wait for their turn.
    #[cfg(test)]
    fn queued(&self) -> usize {
        let table = table();
        table
            .held
            .get(&self.lock)
            .map_or(0, |held| held.queue.len())
    }
}

/// A turn, passed on when dropped.
pub(super) struct Turn<'a, T> {
    lock: u64,
    /// The value, until the turn is dropped.
    value: Option<MutexGuard<'a, T>>,
}

impl<T> Deref for Turn<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.value.as_ref().expect("the turn is not over")
    }
}

impl<T> DerefMut for Turn<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_mut().expect("the turn is not over")
    }
}

impl<T> Drop for Turn<'_, T> {
    fn drop(&mut self) {
        // Before the next one is told that it is theirs.
        self.value = None;
        table().pass_on(self.lock);
        PASSED.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use super::*;

    const WATCHDOG: Duration = Duration::from_secs(30);

    /// Waits until `count` threads wait for `turns`.
    fn until_queued<T>(turns: &Turns<T>, count: usize) {
        let start = Instant::now();
        while turns.queued() < count {
            assert!(start.elapsed() < WATCHDOG, "nobody came to wait");
            thread::yield_now();
        }
    }

    fn by_watchdog() -> Option<Instant> {
        Some(Instant::now() + WATCHDOG)
    }

    #[test]
    fn turns_are_had_in_the_order_they_were_asked_for() {
        let turns = Arc::new(Turns::new(Vec::new()));
        let first = turns.take(None).unwrap();
        let waiting: Vec<JoinHandle<()>> = (0..5)
            .map(|name| {
                let queue = turns.clone();
                let thread = thread::spawn(move || queue.take(by_watchdog()).unwrap().push(name));
                until_queued(&turns, name + 1);
                thread
            })
            .collect();
        drop(first);
        for thread in waiting {
            thread.join().unwrap();
        }
        assert_eq!(*turns.take(None).unwrap(), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn one_that_gives_up_leaves_the_queue() {
        let turns = Arc::new(Turns::new(()));
        let held = turns.take(None).unwrap();
        let (told, tell) = mpsc::channel();
        let queue = turns.clone();
        let gave_up = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_millis(50);
            told.send(queue.take(Some(deadline)).err()).unwrap();
        });
        assert_eq!(
            tell.recv_timeout(WATCHDOG).unwrap(),
            Some(Refused::Deadline)
        );
        gave_up.join().unwrap();
        assert_eq!(turns.queued(), 0);
        drop(held);
        assert!(turns.take(None).is_ok());
    }

    #[test]
    fn a_holder_that_panics_passes_its_turn_on() {
        let turns = Arc::new(Turns::new(()));
        let (go, wait) = mpsc::channel::<()>();
        let holder = turns.clone();
        let (taken, took) = mpsc::channel();
        let holder = thread::spawn(move || {
            let _turn = holder.take(None).unwrap();
            taken.send(()).unwrap();
            wait.recv().unwrap();
            panic!("on purpose");
        });
        took.recv_timeout(WATCHDOG).unwrap();
        let queue = turns.clone();
        let waiting = thread::spawn(move || queue.take(by_watchdog()).is_ok());
        until_queued(&turns, 1);
        go.send(()).unwrap();
        assert!(holder.join().is_err());
        assert!(waiting.join().unwrap());
    }

    #[test]
    fn a_thread_never_waits_for_itself() {
        let turns = Turns::new(());
        let _held = turns.take(None).unwrap();
        assert_eq!(turns.take(None).err(), Some(Refused::Crossed));
    }

    /// Each of three threads holds one lock and asks for the next one's. The
    /// last to ask is refused; the other two are not.
    #[test]
    fn a_ring_of_three_is_refused_where_it_closes() {
        let locks: Arc<Vec<Turns<()>>> = Arc::new((0..3).map(|_| Turns::new(())).collect());
        let (holds, held) = mpsc::channel();
        let threads: Vec<(mpsc::Sender<()>, JoinHandle<Option<Refused>>)> = (0..3)
            .map(|own| {
                let locks = locks.clone();
                let holds = holds.clone();
                let (ask, asked) = mpsc::channel();
                let thread = thread::spawn(move || {
                    let _own = locks[own].take(None).unwrap();
                    holds.send(()).unwrap();
                    asked.recv().unwrap();
                    locks[(own + 1) % 3].take(by_watchdog()).err()
                });
                (ask, thread)
            })
            .collect();
        for _ in 0..3 {
            held.recv_timeout(WATCHDOG).unwrap();
        }
        for (own, (ask, _)) in threads.iter().enumerate() {
            ask.send(()).unwrap();
            if own < 2 {
                until_queued(&locks[own + 1], 1);
            }
        }
        let refused: Vec<_> = threads
            .into_iter()
            .map(|(_, thread)| thread.join().unwrap())
            .collect();
        assert_eq!(refused, [None, None, Some(Refused::Crossed)]);
    }
}
