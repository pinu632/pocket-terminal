use super::SavedClient;
use anyhow::{Context, Result};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread::JoinHandle,
};

enum Message {
    Save(SavedClient, Option<mpsc::Sender<Result<(), String>>>),
    Stop,
}
pub struct Storage {
    sender: mpsc::SyncSender<Message>,
    worker: Option<JoinHandle<()>>,
    error: Arc<Mutex<Option<String>>>,
}
impl Storage {
    pub fn open(root: PathBuf) -> Result<(Self, Option<SavedClient>)> {
        let path = root.join("api-client.json");
        let saved = match fs::File::open(&path) {
            Ok(file) => {
                anyhow::ensure!(
                    // JSON escaping can expand every input byte up to sixfold.
                    file.metadata()?.len() <= 96 * 1024 * 1024,
                    "Saved API workspace is too large"
                );
                let saved: SavedClient =
                    serde_json::from_reader(file).context("Reading API request tabs")?;
                saved.validate()?;
                Some(saved)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let (sender, receiver) = mpsc::sync_channel(1);
        let error = Arc::new(Mutex::new(None));
        let worker_error = error.clone();
        let worker = std::thread::Builder::new()
            .name("api-client-storage".into())
            .spawn(move || {
                while let Ok(message) = receiver.recv() {
                    match message {
                        Message::Save(saved, reply) => {
                            let result = (|| -> Result<()> {
                                saved.validate()?;
                                fs::create_dir_all(&root)?;
                                let pending = root
                                    .join(format!("api-client.{}.pending", uuid::Uuid::new_v4()));
                                let result = (|| -> Result<()> {
                                    let mut file = fs::File::create(&pending)?;
                                    serde_json::to_writer(&mut file, &saved)?;
                                    file.flush()?;
                                    file.sync_all()?;
                                    drop(file);
                                    fs::rename(&pending, &path)?;
                                    Ok(())
                                })();
                                if result.is_err() {
                                    let _ = fs::remove_file(&pending);
                                }
                                result
                            })();
                            let result =
                                result.map_err(|e| format!("Could not save API tabs: {e:#}"));
                            *worker_error.lock().unwrap() = result.as_ref().err().cloned();
                            if let Some(reply) = reply {
                                let _ = reply.send(result);
                            }
                        }
                        Message::Stop => break,
                    }
                }
            })?;
        Ok((
            Self {
                sender,
                worker: Some(worker),
                error,
            },
            saved,
        ))
    }
    pub fn check(&self) -> Result<()> {
        if let Some(error) = self.error.lock().unwrap().as_ref() {
            anyhow::bail!("{error}");
        }
        Ok(())
    }
    pub fn save(&self, saved: SavedClient, force: bool) -> Result<bool> {
        if force {
            let (sender, receiver) = mpsc::channel();
            self.sender.send(Message::Save(saved, Some(sender)))?;
            receiver.recv()?.map_err(anyhow::Error::msg)?;
            return Ok(true);
        }
        match self.sender.try_send(Message::Save(saved, None)) {
            Ok(()) => Ok(true),
            Err(mpsc::TrySendError::Full(_)) => Ok(false),
            Err(_) => anyhow::bail!("API storage worker stopped"),
        }
    }
}
impl Drop for Storage {
    fn drop(&mut self) {
        let _ = self.sender.send(Message::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
