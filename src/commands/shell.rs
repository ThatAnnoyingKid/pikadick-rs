use crate::{
    PoiseContext,
    PoiseError,
};
use anyhow::Context;
use poise::{
    self,
    reply::CreateReply,
};
use serenity::builder::CreateAttachment;
use std::{
    fmt::Write as _,
    io::Read,
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;
use tracing::info;

async fn run_command(command: &str) -> anyhow::Result<String> {
    let (mut reader, writer) = std::io::pipe()?;

    let command_status_future = if cfg!(target_os = "windows") {
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", command])
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .status()
    } else {
        Command::new("sh")
            .args(["-c", command])
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .status()
    };

    let output_task = tokio::task::spawn_blocking(move || {
        let mut output = String::new();
        reader.read_to_string(&mut output)?;
        anyhow::Ok(output)
    });

    let command_status_future =
        tokio::time::timeout(Duration::from_mins(5), command_status_future).await;
    let command_status = match command_status_future {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => return Err(error).context("Failed to run command"),
        Err(error) => return Err(error).context("Timeout while executing command"),
    };

    let mut output = output_task.await??;

    output.push('\n');
    match command_status.code() {
        Some(status) => write!(&mut output, "Command exited with status code {status}")?,
        None => write!(&mut output, "Command exited without a status code")?,
    }

    Ok(output)
}

#[poise::command(
    slash_command,
    description_localized("en-US", "Run a shell command."),
    owners_only
)]
pub async fn shell(
    ctx: PoiseContext<'_>,
    command: String,
    ephemeral: Option<bool>,
) -> Result<(), PoiseError> {
    let ephemeral = ephemeral.unwrap_or(true);

    if ephemeral {
        ctx.defer_ephemeral().await?;
    } else {
        ctx.defer().await?;
    }

    info!("Running \"{command}\"");

    let output = run_command(&command).await?;

    let create_reply = CreateReply::new()
        .ephemeral(ephemeral)
        .attachment(CreateAttachment::bytes(output, "output.txt"));
    ctx.send(create_reply).await?;

    Ok(())
}
