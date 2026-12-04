use crate::{
    PoiseContext,
    PoiseError,
};

#[poise::command(
    slash_command,
    description_localized("en-US", "Send a message to an LLM.")
)]
pub async fn chat(ctx: PoiseContext<'_>, message: String) -> Result<(), PoiseError> {
    let chat_task = &ctx.data().chat_task;

    ctx.defer().await?;

    let response = chat_task.chat(message).await?;
    ctx.reply(response.as_str()).await?;
    Ok(())
}
