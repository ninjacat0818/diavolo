//! The `diavolo` command.

use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};
use color_eyre::eyre::{Result, WrapErr};
use diavolo_player::{Player, RawDialogueData};
use diavolo_tester::{App, CollectorLayer, LOG_COLLECTOR};
use tracing_subscriber::prelude::__tracing_subscriber_SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// JSON Schema of the dialogue file format.
const DIALOGUE_SCHEMA: &str = include_str!("../../dialogue/schema/dialogue.schema.json");

/// Tools for diavolo dialogue files.
#[derive(Debug, Parser)]
#[command(name = "diavolo", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Play a dialogue file interactively in the terminal.
    Play(PlayArgs),
    /// Print the JSON Schema of the dialogue file format.
    Schema,
}

#[derive(Debug, Args)]
struct PlayArgs {
    /// Path to the dialogue file (YAML or JSON).
    dialogue: PathBuf,

    /// Path to a JSON file with the actors (an array, e.g. `[{"name": "Alice"}]`).
    #[arg(long, value_name = "FILE")]
    actors: Option<PathBuf>,

    /// Path to a JSON file with the dialogue args (an object, e.g. `{"x": 42}`).
    #[arg(long, value_name = "FILE")]
    args: Option<PathBuf>,

    /// Enable the system actor.
    #[arg(long, value_name = "BOOL", default_value_t = true, action = clap::ArgAction::Set)]
    system_actor: bool,
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).wrap_err_with(|| format!("failed to read {}", path.display()))
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Play(args) => play(args).await,
        Command::Schema => {
            print!("{DIALOGUE_SCHEMA}");
            Ok(())
        }
    }
}

async fn play(cli: PlayArgs) -> Result<()> {
    // Logs are shown inside the TUI, so they go to the collector instead of the terminal.
    tracing_subscriber::registry()
        .with(CollectorLayer::new(LOG_COLLECTOR.clone()))
        .init();

    let data = RawDialogueData {
        raw_dialogue: read(&cli.dialogue)?,
        actors: cli.actors.as_deref().map(read).transpose()?,
        args: cli.args.as_deref().map(read).transpose()?,
        system_actor: Some(cli.system_actor),
    };

    // Start the dialogue before entering the TUI so that errors are printed to a normal terminal.
    let (mut player, session) = Player::new();
    player
        .play(data)
        .wrap_err_with(|| format!("failed to play {}", cli.dialogue.display()))?;

    App::new(player, session).run().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_is_well_formed() {
        Cli::command().debug_assert();
    }
}
