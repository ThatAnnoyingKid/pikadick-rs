use anyhow::{
    Context,
    bail,
    ensure,
};
use camino::{
    Utf8Path,
    Utf8PathBuf,
};
use nd_litert_lm::{
    Conversation,
    ConversationConfig,
    ConversationMessage,
    ConversationMessageContent,
    ConversationMessageRole,
    Engine,
    EngineSettings,
    EngineSettingsBackend,
};
use std::{
    collections::HashMap,
    io::Write,
    sync::{
        Arc,
        atomic::{
            AtomicU8,
            Ordering,
        },
    },
    thread::JoinHandle,
};
use tracing::{
    debug,
    error,
};
use url::Url;

const STATUS_INIT: u8 = 0;
const STATUS_DOWNLOADING: u8 = 1;
const STATUS_LOADING: u8 = 2;
const STATUS_READY: u8 = 3;
const STATUS_SHUTDOWN: u8 = 4;
const STATUS_ERROR: u8 = 5;

const MODEL_URL: &str = "https://huggingface.co/litert-community/gemma-4-E2B-it-litert-lm/resolve/main/gemma-4-E2B-it.litertlm?download=true";

fn get_file_name_from_url(url: &str) -> anyhow::Result<String> {
    let url = Url::parse(url).context("Failed to parse url")?;
    let path = url
        .path_segments()
        .context("Url missing path")?
        .next_back()
        .context("Missing file name")?;
    Ok(path.to_string())
}

fn task_download_model(
    cache_dir: &Utf8Path,
    tokio_rt_handle: tokio::runtime::Handle,
) -> anyhow::Result<Utf8PathBuf> {
    crate::util::try_create_dir_blocking(cache_dir)?;

    let model_file_name = get_file_name_from_url(MODEL_URL)?;
    let model_path = cache_dir.join(&model_file_name);
    if model_path.try_exists()? {
        return Ok(model_path);
    }

    let mut response = tokio_rt_handle
        .block_on(reqwest::get(MODEL_URL))?
        .error_for_status()?;
    let content_length = response
        .content_length()
        .context("Missing content-length")?;

    let temp_model_path = model_path.with_added_extension("part");
    let mut temp_file = std::fs::File::create(&temp_model_path)?;

    let mut current = 0;
    let mut last_percent = 0u64;
    while let Some(chunk) = tokio_rt_handle.block_on(response.chunk())? {
        temp_file.write_all(&chunk)?;

        let chunk_len = u64::try_from(chunk.len())?;
        current += chunk_len;

        let percent = current * 100 / content_length;

        if percent > last_percent {
            debug!("Downloading llm model \"{model_file_name}\", {percent}%");
            last_percent = percent;
        }
    }
    temp_file.flush()?;
    temp_file.sync_all()?;
    std::fs::rename(temp_model_path, &model_path)?;
    drop(temp_file);

    Ok(model_path)
}

fn task_load_model(model_path: &Utf8Path) -> anyhow::Result<Engine> {
    debug!("Loading model from \"{model_path}\"...");

    let engine_settings = EngineSettings::new(
        model_path,
        EngineSettingsBackend::Cpu,
        Some(EngineSettingsBackend::Cpu),
        Some(EngineSettingsBackend::Cpu),
    )
    .context("Failed to create engine settings")?;

    let engine = Engine::new(&engine_settings).context("Failed to create engine")?;

    Ok(engine)
}

fn task_chat(engine: &Engine, message: String) -> anyhow::Result<String> {
    let conversation_config =
        ConversationConfig::new().context("Failed to create conversation config")?;
    let conversation =
        Conversation::new(engine, &conversation_config).context("Failed to create conversation")?;

    let response = conversation
        .send_message(
            &ConversationMessage {
                role: ConversationMessageRole::User,
                content: vec![ConversationMessageContent::Text { text: message }],
                tool_calls: Vec::new(),
                channels: HashMap::new(),
            },
            None,
        )
        .context("Failed to send message")?;
    let parsed = response.get_string_parsed()?;

    let mut response = None;
    for content in parsed.content.into_iter() {
        match content {
            ConversationMessageContent::Text { text } => {
                ensure!(response.is_none());
                response = Some(text);
            }
            ConversationMessageContent::Image { .. } => {
                bail!("Model unexpectedly generated an image.");
            }
            ConversationMessageContent::Audio { .. } => {
                bail!("Model unexpectedly generated audio.");
            }
            ConversationMessageContent::ToolResponse { .. } => {
                bail!("Model unexpectedly generated a tool response.");
            }
        }
    }

    response.context("Model did not return text")
}

enum Message {
    Close {
        tx: tokio::sync::oneshot::Sender<()>,
    },
    Chat {
        tx: tokio::sync::oneshot::Sender<anyhow::Result<String>>,
        message: String,
    },
}

fn task_impl(
    status: Arc<AtomicU8>,
    cache_dir: Utf8PathBuf,
    tokio_rt_handle: tokio::runtime::Handle,
    mut rx: tokio::sync::mpsc::Receiver<Message>,
) {
    status.store(STATUS_DOWNLOADING, Ordering::SeqCst);

    let model_path = match task_download_model(&cache_dir, tokio_rt_handle)
        .context("Failed to download model")
    {
        Ok(model_path) => model_path,
        Err(error) => {
            error!("{error:?}");

            status.store(STATUS_ERROR, Ordering::SeqCst);
            return;
        }
    };

    status.store(STATUS_LOADING, Ordering::SeqCst);
    let engine = match task_load_model(&model_path).context("Failed to load model") {
        Ok(engine) => engine,
        Err(error) => {
            error!("{error:?}");

            status.store(STATUS_ERROR, Ordering::SeqCst);
            return;
        }
    };

    status.store(STATUS_READY, Ordering::SeqCst);
    while let Some(message) = rx.blocking_recv() {
        match message {
            Message::Close { tx } => {
                status.store(STATUS_SHUTDOWN, Ordering::SeqCst);
                rx.close();

                let _ = tx.send(()).is_ok();
                break;
            }
            Message::Chat { tx, message } => {
                let result = task_chat(&engine, message);
                let _ = tx.send(result).is_ok();
            }
        }
    }
    drop(rx);
    drop(engine);
}

#[derive(Debug, PartialEq, Eq, Copy, Clone, Hash)]
enum Status {
    Init,
    Downloading,
    Loading,
    Ready,
    Shutdown,
    Error,
}

#[derive(Debug)]
pub struct ChatTask {
    handle: std::sync::Mutex<Option<JoinHandle<()>>>,
    status: Arc<AtomicU8>,
    tx: tokio::sync::mpsc::Sender<Message>,
}

impl ChatTask {
    pub fn new(cache_dir: Utf8PathBuf) -> anyhow::Result<Self> {
        let cache_dir = cache_dir.join("llm-models");

        let status = Arc::new(AtomicU8::new(STATUS_INIT));
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        let handle = {
            let status = status.clone();
            let tokio_rt_handle = tokio::runtime::Handle::try_current()?;
            std::thread::spawn(move || task_impl(status, cache_dir, tokio_rt_handle, rx))
        };

        Ok(Self {
            handle: std::sync::Mutex::new(Some(handle)),
            status,
            tx,
        })
    }

    fn status(&self) -> anyhow::Result<Status> {
        let value = self.status.load(Ordering::SeqCst);
        match value {
            STATUS_INIT => Ok(Status::Init),
            STATUS_DOWNLOADING => Ok(Status::Downloading),
            STATUS_LOADING => Ok(Status::Loading),
            STATUS_READY => Ok(Status::Ready),
            STATUS_SHUTDOWN => Ok(Status::Shutdown),
            STATUS_ERROR => Ok(Status::Error),
            _ => bail!("Unknown status {value}"),
        }
    }

    pub async fn chat(&self, message: String) -> anyhow::Result<String> {
        let status = self.status()?;
        match status {
            Status::Init => bail!("The chat thread is initializing. Try again later"),
            Status::Downloading => bail!("Downloading model. Try again later"),
            Status::Loading => bail!("Loading model. Try again later"),
            Status::Ready => {}
            Status::Shutdown => bail!("The chat thread has shutdown"),
            Status::Error => bail!("An error occured in the chat thread"),
        }

        let (tx, rx) = tokio::sync::oneshot::channel();

        self.tx
            .try_send(Message::Chat { tx, message })
            .ok()
            .context("Chat thread is busy")?;
        let response = rx.await??;

        Ok(response)
    }

    /// Send a close request.
    async fn close(&self) -> anyhow::Result<()> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.tx.send(Message::Close { tx }).await?;
        rx.await?;
        Ok(())
    }

    pub async fn shutdown(&self) -> anyhow::Result<()> {
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
            .context("shutdown already called")?;

        if let Err(error) = self.close().await.context("Failed to request close") {
            // Should only occur if the thread died.
            error!("{error:?}");
        }

        tokio::task::spawn_blocking(|| {
            handle.join().ok().context("Thread panicked")?;
            anyhow::Ok(())
        })
        .await??;

        Ok(())
    }
}
