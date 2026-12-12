use crate::{
    PoiseContext,
    PoiseError,
};
use anyhow::Context;
use poise::{
    self,
    Modal,
    ReplyHandle,
    reply::CreateReply,
};
use std::{
    io::{
        BufRead,
        BufReader,
        PipeReader,
    },
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::{
        Child,
        Command,
    },
    time::{
        Instant,
        MissedTickBehavior,
    },
};
use tracing::{
    error,
    info,
    warn,
};

#[derive(Debug)]
enum InterfaceMessage {
    WriteLine(String),
}

#[derive(Debug, poise::Modal)]
#[name = "Shell"]
struct ShellModal {
    #[paragraph]
    #[placeholder = "Enter shell command...."]
    command: String,
}

fn spawn_command(command: &str) -> anyhow::Result<(Child, PipeReader)> {
    let (pipe_reader, pipe_writer) = std::io::pipe()?;
    let child = if cfg!(target_os = "windows") {
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", command])
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(pipe_writer.try_clone()?)
            .stderr(pipe_writer)
            .spawn()
    } else {
        Command::new("sh")
            .args(["-c", command])
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(pipe_writer.try_clone()?)
            .stderr(pipe_writer)
            .spawn()
    }
    .context("Failed to spawn shell")?;

    Ok((child, pipe_reader))
}

async fn update_response(ctx: PoiseContext<'_>, reply_handle: &ReplyHandle<'_>, content: &str) {
    let message_content = format!("```\n{content}\n```");
    let create_reply = CreateReply::new().content(&message_content);
    if let Err(error) = reply_handle
        .edit(poise::Context::Application(ctx), create_reply)
        .await
        .context("Failed to edit response")
    {
        warn!("Error: {error:?}");
    }
}

#[poise::command(
    slash_command,
    description_localized("en-US", "Run a shell command."),
    owners_only
)]
pub async fn shell(ctx: PoiseContext<'_>, public: Option<bool>) -> Result<(), PoiseError> {
    let ephemeral = !public.unwrap_or(false);
    let shell_modal = match ShellModal::execute(ctx).await? {
        Some(data) => data,
        None => return Ok(()),
    };

    info!("Running \"{}\"", shell_modal.command);

    let create_reply = poise::reply::CreateReply::new()
        .content("-# Working...")
        .ephemeral(ephemeral);
    let mut reply_handle = ctx.send(create_reply).await?;

    let spawn_result = spawn_command(shell_modal.command.as_str());

    let (mut child, pipe_reader) = match spawn_result {
        Ok(data) => data,
        Err(error) => {
            ctx.say(format!("Error: {error}")).await?;
            return Ok(());
        }
    };

    let (interface_tx, mut interface_rx) = tokio::sync::mpsc::channel(10);

    {
        let interface_tx = interface_tx.clone();
        let handle = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            let mut reader = BufReader::new(pipe_reader);

            loop {
                let mut line = String::new();
                let n = match reader.read_line(&mut line).context("Failed to read line") {
                    Ok(n) => n,
                    Err(error) => {
                        error!("Error: {error:?}");
                        return;
                    }
                };
                if n == 0 {
                    break;
                }

                let _ = interface_tx
                    .blocking_send(InterfaceMessage::WriteLine(line))
                    .is_ok();
            }

            let wait = child.wait();
            let status = match handle.block_on(wait).context("Failed to wait") {
                Ok(status) => status,
                Err(error) => {
                    let _ = child.start_kill().is_ok();
                    warn!("Error: {error:?}");
                    return;
                }
            };

            let message = match status.code() {
                Some(code) => format!("Command exited with code {code:?}"),
                None => "Command exited without an exit code".to_string(),
            };
            let _ = interface_tx
                .blocking_send(InterfaceMessage::WriteLine("\n".to_string()))
                .is_ok();
            let _ = interface_tx
                .blocking_send(InterfaceMessage::WriteLine(message))
                .is_ok();
        });
    }

    let command_display = format!("$ {}", shell_modal.command.replace("\n", " "));
    let mut content = command_display.clone();
    let mut content_char_count = content.chars().count();
    let now = Instant::now();
    let period = Duration::from_millis(500);
    let mut update_interval = tokio::time::interval_at(now + period, period);
    update_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut dirty = false;
    loop {
        tokio::select! {
            message = interface_rx.recv() => {
                match message {
                    Some(InterfaceMessage::WriteLine(line)) => {
                        let line = line.trim_end();

                        let line_chars_count = line.chars().count();
                        let new_char_count = 1 + line_chars_count;
                        if content_char_count + new_char_count > 1_900 {
                            update_response(ctx, &reply_handle, &content).await;

                            content = format!("{command_display} (Continued)");
                            content_char_count = content.chars().count();
                            let create_reply = poise::reply::CreateReply::new()
                                .content(format!("```\n{content}\n```"))
                                .ephemeral(ephemeral);
                            reply_handle = ctx.send(create_reply).await?;
                        }

                        content.push('\n');
                        content.push_str(line);

                        content_char_count += new_char_count;
                        dirty = true;
                    }
                    None => break,
                }
            }
            _ = update_interval.tick() => {
                if dirty {
                    update_response(ctx, &reply_handle, &content).await;
                }
            }
        }
    }

    if dirty {
        update_response(ctx, &reply_handle, &content).await;
    }

    Ok(())
}
