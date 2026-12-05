mod mode;
mod output;

use clap::{Parser, Subcommand, ValueEnum};
use eqty_faucet_client::{
    CancellationToken, ClientError, Event, FaucetAsset, FaucetClient, MiningOptions, StateStore,
};
use eqty_faucet_protocol::{Address, Amount};
use output::Output;
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
    time::Duration,
};

#[derive(Clone, Copy, ValueEnum)]
enum AssetSelection {
    Eqty,
    Eth,
}
impl From<AssetSelection> for FaucetAsset {
    fn from(value: AssetSelection) -> Self {
        match value {
            AssetSelection::Eqty => Self::Eqty,
            AssetSelection::Eth => Self::Eth,
        }
    }
}

#[derive(Parser)]
#[command(
    version,
    about = "Earn test EQTY or Base Sepolia ETH through explicit, local CPU work."
)]
struct Arguments {
    #[arg(long, global = true)]
    endpoint: Option<String>,
    #[arg(long, global = true, value_enum, default_value = "eqty")]
    asset: AssetSelection,
    #[arg(
        long,
        global = true,
        help = "Private state directory. Use a separate directory per recipient/endpoint."
    )]
    state_dir: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        conflicts_with = "human",
        help = "Force newline-delimited JSON (automatic for agents and redirected output)"
    )]
    json: bool,
    #[arg(
        long,
        global = true,
        conflicts_with = "json",
        help = "Force readable output, including when piped or run by an agent"
    )]
    human: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Perform foreground CPU work, saving credit and unfinished requests for recovery.
    Mine {
        #[arg(long, default_value = "base-sepolia")]
        network: String,
        #[arg(long)]
        address: Address,
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u16).range(1..=256))]
        threads: u16,
        #[arg(long, value_parser = parse_duration, help = "Optional maximum run duration, e.g. 5m")]
        duration: Option<Duration>,
        #[arg(
            long,
            visible_alias = "until",
            required_unless_present = "duration",
            help = "Earn this amount of the selected asset in this run, excluding previous credit; payouts follow the service policy"
        )]
        amount: Option<String>,
    },
    /// Read balances and pending payouts for the saved session.
    Status,
    /// Request a payout or reconcile the existing request. Pending is never reported as confirmed.
    Payout {
        #[arg(
            long,
            help = "Amount in the selected asset (default: available credit, capped at the service maximum)"
        )]
        amount: Option<String>,
        #[arg(long, value_parser = parse_duration, help = "Poll for confirmation for at most this duration; pending state is retained")]
        wait: Option<Duration>,
    },
}

fn parse_duration(input: &str) -> Result<Duration, String> {
    let duration = humantime::parse_duration(input)
        .map_err(|_| "invalid duration; use e.g. 30s or 5m".to_string())?;
    if duration.is_zero() || duration > Duration::from_secs(86400) {
        return Err("duration must be positive and at most 24 hours".to_string());
    }
    Ok(duration)
}

#[tokio::main]
async fn main() {
    let arguments = Arguments::parse();
    let terminal = io::stdout().is_terminal();
    let json_output = mode::use_json(arguments.json, arguments.human, terminal, |key| {
        std::env::var_os(key)
    });
    let interactive = terminal
        && std::env::var("TERM").as_deref() != Ok("dumb")
        && mode::ansi_supported(cfg!(windows), |key| std::env::var_os(key));
    let color = interactive && std::env::var_os("NO_COLOR").is_none();
    let columns = std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(80);
    let output = Output::new(json_output, io::stdout(), interactive, color, columns);
    let result = {
        let operation = run(arguments, &output);
        tokio::pin!(operation);
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                result = &mut operation => break result,
                _ = interval.tick() => {
                    if let Err(error) = output.tick() { break Err(error); }
                }
            }
        }
    };
    if let Err(error) = result.and_then(|_| output.complete()) {
        output.error(&error);
        std::process::exit(error.exit_code());
    }
}

async fn run(arguments: Arguments, output: &Output<impl io::Write>) -> Result<(), ClientError> {
    output.start()?;
    let selection = FaucetAsset::from(arguments.asset);
    let directory = match arguments.state_dir {
        Some(path) => path,
        None => {
            let path = StateStore::default_directory()?;
            if selection == FaucetAsset::Eth {
                path.join("eth")
            } else {
                path
            }
        }
    };
    let mut client = FaucetClient::open(
        arguments
            .endpoint
            .as_deref()
            .unwrap_or(selection.endpoint()),
        &directory,
    )?;
    if let Ok(asset) = client.asset()
        && !selection.matches(asset)
    {
        return Err(ClientError::SessionMismatch);
    }
    let mut emit = |event: Event| output.event(event);
    match arguments.command {
        Command::Mine {
            network,
            address,
            threads,
            duration,
            amount,
        } => {
            let asset = client.prepare_asset(selection, &network, address).await?;
            let until = amount
                .as_deref()
                .map(|v| Amount::parse_tokens(v, asset.decimals))
                .transpose()
                .map_err(|_| {
                    ClientError::Configuration("invalid token target or excess decimal precision")
                })?;
            output.set_limits(until, duration);
            if !output.is_json() {
                output.set_balance(&client.status().await?.balance);
            }
            let cancel = CancellationToken::new();
            let signal_cancel = cancel.clone();
            let signal = tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    signal_cancel.cancel();
                }
            });
            let result = client
                .mine(
                    MiningOptions {
                        threads: threads.into(),
                        duration,
                        until,
                    },
                    cancel,
                    &mut emit,
                )
                .await;
            signal.abort();
            result?;
        }
        Command::Status => {
            let status = client.status().await?;
            output.status(&status)?;
            if !output.is_json() {
                for payout in status.pending_payouts {
                    let explorer_links = client.explorer_links(&payout)?;
                    emit(Event::Payout {
                        payout,
                        explorer_links,
                    })?;
                }
            }
        }
        Command::Payout { amount, wait } => {
            output.set_asset(client.asset()?);
            output.waiting_for_payout();
            let decimals = client.asset()?.decimals;
            let amount = amount
                .as_deref()
                .map(|v| Amount::parse_tokens(v, decimals))
                .transpose()
                .map_err(|_| {
                    ClientError::Configuration("invalid token amount or excess decimal precision")
                })?;
            let payout = client.payout(amount, &mut emit).await?;
            if let Some(wait) = wait {
                let cancel = CancellationToken::new();
                let signal_cancel = cancel.clone();
                let signal = tokio::spawn(async move {
                    if tokio::signal::ctrl_c().await.is_ok() {
                        signal_cancel.cancel();
                    }
                });
                let result = client.track_payout(payout, wait, cancel, &mut emit).await;
                signal.abort();
                result?;
            }
        }
    }
    Ok(())
}
