use clap::{Parser, Subcommand};
use std::process::ExitCode;
use std::time::Duration;
use teams_mcp::{BrowserChoice, OwnerCommand};

#[derive(Parser)]
#[command(
    version,
    about = "Local Microsoft Teams MCP server. Use the macOS menu to sign in and manage access."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(name = "menu-setup", hide = true)]
    Setup,
    #[command(name = "menu-status", hide = true)]
    Status,
    #[command(name = "menu-login", hide = true)]
    Login {
        #[arg(long)]
        browser: Option<BrowserChoice>,
    },
    #[command(name = "menu-verify", hide = true)]
    Verify,
    #[command(name = "menu-resume", hide = true)]
    Resume,
    #[command(name = "menu-stop", hide = true)]
    Stop,
    #[command(name = "menu-quit", hide = true)]
    Quit,
    #[command(name = "menu-reset-http", hide = true)]
    ResetHttp {
        #[arg(long, required = true)]
        confirm: bool,
    },
    #[command(name = "menu-http", hide = true)]
    Http {
        #[arg(long)]
        port: std::num::NonZeroU16,
    },
    #[command(name = "menu-token", hide = true)]
    Token {
        #[arg(long)]
        regenerate: bool,
    },
    #[command(name = "menu-remove", hide = true)]
    Remove {
        #[arg(long, required = true)]
        confirm: bool,
    },
    #[command(name = "menu-permissions", hide = true)]
    Permissions,
    #[command(name = "menu-directory", hide = true)]
    Directory,
    #[command(name = "menu-review", hide = true)]
    Review,
    #[command(name = "menu-preview", hide = true)]
    Preview,
    #[command(name = "menu-decision", hide = true)]
    Decision,
}

async fn execute(command: Command) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let owner = match command {
        Command::Setup => return Ok(teams_mcp::run_menu().await?),
        Command::Login { browser } => OwnerCommand::Login { browser },
        Command::Verify => OwnerCommand::Verify,
        Command::Resume => OwnerCommand::Resume,
        Command::Stop => return Ok(teams_mcp::stop().await?),
        Command::Remove { confirm: true } => OwnerCommand::Logout,
        Command::ResetHttp { confirm: true } => OwnerCommand::ResetHttp,
        Command::ResetHttp { confirm: false } | Command::Remove { confirm: false } => {
            return Err(teams_mcp::Failure::InvalidRequest.into());
        }
        Command::Http { port } => OwnerCommand::Start { port },
        Command::Quit => return Ok(teams_mcp::quit().await?),
        Command::Token { regenerate } => {
            println!("{}", teams_mcp::menu_token(regenerate).await?);
            return Ok(());
        }
        Command::Status => {
            println!("{}", serde_json::to_string(&teams_mcp::status().await?)?);
            return Ok(());
        }
        Command::Permissions | Command::Directory => {
            println!(
                "{}",
                teams_mcp::menu_permissions(matches!(command, Command::Directory)).await?
            );
            return Ok(());
        }
        Command::Review | Command::Preview | Command::Decision => {
            use teams_mcp::MenuReview;
            let review = match command {
                Command::Review => MenuReview::List,
                Command::Preview => MenuReview::Preview,
                _ => MenuReview::Decision,
            };
            println!("{}", teams_mcp::menu_review(review).await?);
            return Ok(());
        }
    };
    Ok(teams_mcp::owner_command(owner).await?)
}

fn main() -> ExitCode {
    let command = Cli::parse().command;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("Tokio runtime");
    let result = runtime.block_on(execute(command));
    // Tokio's stdin worker can still be waiting for a line after SIGTERM.
    runtime.shutdown_timeout(Duration::from_millis(200));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("teams-mcp: {error}");
            ExitCode::FAILURE
        }
    }
}
