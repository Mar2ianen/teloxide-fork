use mid::BotCommands;

#[derive(BotCommands, Debug)]
#[command(rename_rule = "lowercase")]
pub enum Cmd {
    Go,
}
