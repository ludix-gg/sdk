use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{anyhow, bail, Result};
use clap::{Args, Parser, Subcommand};
use ludix_cli::api::{token_info, Api};
use ludix_cli::config::{
    credentials_path, current_credentials, current_project, save_credentials, Credentials,
};
use ludix_cli::launcher::{self, parse_pair, LauncherPush};
use ludix_cli::push::{push, PushArgs};
use ludix_cli::syncing::{run_sync, run_verify, RemoteArgs};

#[derive(Parser)]
#[command(name = "ldx", version, about = "Ludix update service CLI")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check an API token and store it with its project (LUDIX_PROJECT / LUDIX_TOKEN override them).
    Login {
        #[arg(long)]
        token: String,
    },
    /// Upload a directory or zip as a new release.
    Push {
        input: PathBuf,
        #[arg(long)]
        version: String,
        #[arg(long)]
        channel: Option<String>,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    Releases {
        #[command(subcommand)]
        cmd: ReleasesCmd,
    },
    Channels {
        #[command(subcommand)]
        cmd: ChannelsCmd,
    },
    /// Point a channel at the release with the given version.
    Rollback {
        channel: String,
        #[arg(long)]
        to: String,
    },
    /// Bring a local folder up to date with a channel.
    Sync {
        dir: PathBuf,
        #[command(flatten)]
        remote: RemoteOpts,
        /// Hash every file instead of trusting size and mtime.
        #[arg(long)]
        repair: bool,
    },
    /// Hash a local folder against a channel and report mismatches; downloads nothing.
    Verify {
        dir: PathBuf,
        #[command(flatten)]
        remote: RemoteOpts,
    },
    Launcher {
        #[command(subcommand)]
        cmd: LauncherCmd,
    },
}

#[derive(Args)]
struct RemoteOpts {
    /// Defaults to the logged-in project.
    #[arg(long)]
    project: Option<String>,
    #[arg(long)]
    public_key: String,
    #[arg(long, default_value = "live")]
    channel: String,
}

#[derive(Subcommand)]
enum ReleasesCmd {
    List,
    Pin {
        rid: String,
        #[arg(long)]
        unpin: bool,
    },
}

#[derive(Subcommand)]
enum ChannelsCmd {
    List,
    Set { channel: String, release_id: String },
}

#[derive(Subcommand)]
enum LauncherCmd {
    Push {
        #[arg(long)]
        version: String,
        #[arg(long)]
        channel: String,
        #[arg(long, default_value = "")]
        notes: String,
        /// target=path (repeatable)
        #[arg(long = "file", value_parser = parse_pair)]
        files: Vec<(String, PathBuf)>,
        /// target=path to the signature file (repeatable)
        #[arg(long = "sig", value_parser = parse_pair)]
        sigs: Vec<(String, PathBuf)>,
    },
    Republish {
        lrid: String,
        #[arg(long)]
        version: String,
    },
    List,
}

fn api() -> Result<Api> {
    let c = current_credentials()?;
    Ok(Api::new(&c.project, &c.token))
}

fn remote_args(o: RemoteOpts) -> Result<RemoteArgs> {
    let project = current_project(o.project)?;
    Ok(RemoteArgs {
        project,
        public_key: o.public_key,
        channel: o.channel,
    })
}

async fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Cmd::Login { token } => {
            let info = token_info(&token).await?;
            let path = credentials_path()?;
            let creds = Credentials {
                project: info.project_id.clone(),
                token,
            };
            save_credentials(&path, &creds)?;
            println!(
                "logged in to {} ({}) with token {}; credentials saved to {}",
                info.project_name,
                info.project_id,
                info.token_name,
                path.display()
            );
        }
        Cmd::Push {
            input,
            version,
            channel,
            config,
        } => {
            push(
                &api()?,
                PushArgs {
                    input,
                    version,
                    channel,
                    config,
                },
            )
            .await?
        }
        Cmd::Releases { cmd } => match cmd {
            ReleasesCmd::List => {
                for r in api()?.list_releases().await? {
                    println!(
                        "{}  {}  {}{}  {}",
                        r.release_id,
                        r.version,
                        r.status,
                        if r.pinned { "  pinned" } else { "" },
                        r.published_at.or(r.created_at).unwrap_or_default()
                    );
                }
            }
            ReleasesCmd::Pin { rid, unpin } => {
                api()?.pin(&rid, !unpin).await?;
                println!("{} {}", if unpin { "unpinned" } else { "pinned" }, rid);
            }
        },
        Cmd::Channels { cmd } => match cmd {
            ChannelsCmd::List => {
                for c in api()?.list_channels().await? {
                    println!(
                        "{}  seq {}  {}  {}",
                        c.name,
                        c.seq,
                        c.release_id,
                        c.version.unwrap_or_default()
                    );
                }
            }
            ChannelsCmd::Set {
                channel,
                release_id,
            } => {
                let r = api()?.set_channel(&channel, &release_id).await?;
                println!("channel {} -> {} (seq {})", r.channel, r.release_id, r.seq);
            }
        },
        Cmd::Rollback { channel, to } => {
            let api = api()?;
            let rel = api
                .list_releases()
                .await?
                .into_iter()
                .find(|r| r.version == to)
                .ok_or_else(|| anyhow!("no published release with version {to}"))?;
            let r = api.set_channel(&channel, &rel.release_id).await?;
            println!(
                "channel {} rolled back to {} ({}), seq {}",
                r.channel, to, r.release_id, r.seq
            );
        }
        Cmd::Sync {
            dir,
            remote,
            repair,
        } => {
            run_sync(&remote_args(remote)?, &dir, repair).await?;
        }
        Cmd::Verify { dir, remote } => {
            let bad = run_verify(&remote_args(remote)?, &dir).await?;
            if bad > 0 {
                bail!("verification failed");
            }
        }
        Cmd::Launcher { cmd } => match cmd {
            LauncherCmd::Push {
                version,
                channel,
                notes,
                files,
                sigs,
            } => {
                launcher::push(
                    &api()?,
                    LauncherPush {
                        version,
                        channel,
                        notes,
                        files,
                        sigs,
                    },
                )
                .await?
            }
            LauncherCmd::Republish { lrid, version } => {
                launcher::republish(&api()?, &lrid, &version).await?
            }
            LauncherCmd::List => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&api()?.launcher_list().await?)?
                )
            }
        },
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(1)
        }
    }
}
