use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// One budget covers queued PTY output through UI handling and storage consumption.
#[derive(Default)]
pub struct Budget {
    used: Mutex<(usize, usize)>,
    available: Condvar,
}
pub struct Permit {
    budget: Arc<Budget>,
    bytes: usize,
}
impl Budget {
    pub fn global() -> Arc<Self> {
        static BUDGET: OnceLock<Arc<Budget>> = OnceLock::new();
        BUDGET.get_or_init(|| Arc::new(Self::default())).clone()
    }
    pub fn try_acquire(self: &Arc<Self>, bytes: usize) -> Option<Permit> {
        let mut used = self.used.lock().unwrap();
        if used.0 + bytes > 8 * 1024 * 1024 || used.1 >= 128 {
            return None;
        }
        used.0 += bytes;
        used.1 += 1;
        Some(Permit {
            budget: self.clone(),
            bytes,
        })
    }
    pub fn acquire(self: &Arc<Self>, bytes: usize) -> Permit {
        let mut used = self.used.lock().unwrap();
        while used.0 + bytes > 8 * 1024 * 1024 || used.1 >= 128 {
            used = self.available.wait(used).unwrap();
        }
        used.0 += bytes;
        used.1 += 1;
        Permit {
            budget: self.clone(),
            bytes,
        }
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        let mut used = self.budget.used.lock().unwrap();
        used.0 -= self.bytes;
        used.1 -= 1;
        self.budget.available.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_output_waits_for_consumption_and_dropped_payloads_release_capacity() {
        let budget = Arc::new(Budget::default());
        let mut permits: Vec<_> = (0..128).map(|_| budget.acquire(16)).collect();
        let (attempt_tx, attempt_rx) = std::sync::mpsc::channel();
        let (tx, rx) = std::sync::mpsc::channel();
        let producer = std::thread::spawn(move || {
            attempt_tx.send(()).unwrap();
            let permit = budget.acquire(16);
            tx.send(permit).unwrap();
        });
        attempt_rx.recv().unwrap();
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(30))
                .is_err()
        );
        permits.pop();
        drop(rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap());
        producer.join().unwrap();
    }
}
