use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

pub struct BackgroundTask<T> {
    pub rx: mpsc::Receiver<T>,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    worker: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> BackgroundTask<T> {
    pub fn spawn(
        work: impl FnOnce(mpsc::Sender<T>, Arc<AtomicBool>, Arc<Mutex<Option<Child>>>) + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let child = Arc::new(Mutex::new(None));
        let stop_worker = Arc::clone(&stop);
        let child_worker = Arc::clone(&child);
        let worker = thread::spawn(move || work(tx, stop_worker, child_worker));
        Self {
            rx,
            stop,
            child,
            worker: Some(worker),
        }
    }
}

impl<T> Drop for BackgroundTask<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut child) = self.child.lock()
            && let Some(mut process) = child.take()
        {
            let _ = process.kill();
            let _ = process.wait();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
