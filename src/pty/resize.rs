//! A single pending resize, independent of input and of the UI thread.
use crate::terminal::Size;
use std::sync::{Arc, Condvar, Mutex};

#[derive(Default)]
struct State {
    latest: Option<Size>,
    closed: bool,
}

#[derive(Clone, Default)]
pub struct ResizeQueue(Arc<(Mutex<State>, Condvar)>);

impl ResizeQueue {
    pub fn send(&self, size: Size) {
        let (state, ready) = &*self.0;
        let mut state = state.lock().unwrap();
        if !state.closed {
            state.latest = Some(size);
            ready.notify_one();
        }
    }

    pub fn receive(&self) -> Option<Size> {
        let (state, ready) = &*self.0;
        let mut state = state.lock().unwrap();
        loop {
            if state.closed {
                return None;
            }
            if let Some(size) = state.latest.take() {
                return Some(size);
            }
            state = ready.wait(state).unwrap();
        }
    }

    pub fn close(&self) {
        let (state, ready) = &*self.0;
        let mut state = state.lock().unwrap();
        state.closed = true;
        state.latest = None;
        ready.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, thread, time::Duration};

    #[test]
    fn blocked_resize_never_blocks_enqueue_and_keeps_only_latest_size() {
        let queue = ResizeQueue::default();
        let worker_queue = queue.clone();
        let (started, start) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let worker = thread::spawn(move || {
            let first = worker_queue.receive().unwrap();
            started.send(first).unwrap();
            // Simulate ConPTY blocking. Producers must continue independently.
            released.recv_timeout(Duration::from_secs(5)).unwrap();
            worker_queue.receive().unwrap()
        });
        queue.send(Size { cols: 80, rows: 24 });
        assert_eq!(
            start.recv_timeout(Duration::from_secs(5)).unwrap(),
            Size { cols: 80, rows: 24 }
        );
        for cols in 81..=200 {
            queue.send(Size { cols, rows: 40 });
        }
        release.send(()).unwrap();
        assert_eq!(
            worker.join().unwrap(),
            Size {
                cols: 200,
                rows: 40
            }
        );
    }

    #[test]
    fn closing_wakes_waiter_and_discards_pending_work() {
        let queue = ResizeQueue::default();
        let waiting = queue.clone();
        let worker = thread::spawn(move || waiting.receive());
        queue.close();
        assert_eq!(worker.join().unwrap(), None);
        queue.send(Size {
            cols: 100,
            rows: 30,
        });
        assert_eq!(queue.receive(), None);
    }
}
