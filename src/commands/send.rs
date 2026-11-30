use crate::error::Result;
use crate::identity::AgentId;
use crate::messaging::{Message, MessageKind, send_message};

use super::Ctx;

pub struct SendArgs {
    pub to: AgentId,
    pub body: String,
    pub kind: MessageKind,
}

pub async fn run(ctx: &Ctx, args: SendArgs) -> Result<()> {
    let mut message = Message::new_chat(ctx.config.agent_id.clone(), args.to, args.body);
    message.kind = args.kind;
    let id = message.id;
    let title = message.note_title();
    let from = message.from.clone();
    let to = message.to.clone();

    send_message(&ctx.client, &message).await?;

    println!("Pesan terkirim.");
    println!("  id     : {id}");
    println!("  judul  : {title}");
    println!("  dari   : {from}");
    println!("  ke     : {to}");
    Ok(())
}
