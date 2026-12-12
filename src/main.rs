// SPDX-License-Identifier: GPL-3.0-or-later
//! `netplan` — SigmaOS declarative network configuration CLI.
//!
//! Commands: generate, apply, try, get, set. See `netplan --help`.

#![forbid(unsafe_code)]

use sigmaos_netplan::{set_config_value, NetResult, NetworkConfig, NetworkManager};
use std::env;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

const DEFAULT_CONFIG_DIR: &str = "/etc/netplan";
const DEFAULT_LOG_PATH: &str = "/var/log/sigmaos/netplan.log";
const DEFAULT_TRY_TIMEOUT_SECS: u64 = 120;

struct Cli {
    command: String,
    args: Vec<String>,
    config_dir: PathBuf,
    log_path: PathBuf,
    timeout: Duration,
    debug: bool,
}

fn usage() -> ! {
    eprintln!("usage: netplan <command> [args] [options]");
    eprintln!();
    eprintln!("commands:");
    eprintln!("  generate                 Generate backend config from YAML");
    eprintln!("  apply                    Generate and apply backend config");
    eprintln!("  try [--timeout SECS]     Apply, then revert unless confirmed");
    eprintln!("                           (press Enter within timeout to keep)");
    eprintln!("  get [<iface>]            Show merged network configuration");
    eprintln!("  set <sec>.<iface>.<key> <value>");
    eprintln!("                           Set a scalar in 90-sigmaos-set.yaml");
    eprintln!("                           (e.g. ethernets.eth0.dhcp4 true)");
    eprintln!();
    eprintln!("options:");
    eprintln!("  -c, --config-dir DIR     Netplan YAML directory");
    eprintln!("                           (env SIGMAOS_NETPLAN_DIR, default {DEFAULT_CONFIG_DIR})");
    eprintln!(
        "  --timeout SECS           `try` confirmation window (default {DEFAULT_TRY_TIMEOUT_SECS})"
    );
    eprintln!("  -d, --debug              Print progress to stderr");
    eprintln!("  -h, --help               Show this help");
    std::process::exit(2);
}

fn parse_args() -> Cli {
    let mut it = env::args().skip(1).peekable();
    let mut positional = Vec::new();
    let mut config_dir = env::var("SIGMAOS_NETPLAN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_CONFIG_DIR));
    let mut timeout = Duration::from_secs(DEFAULT_TRY_TIMEOUT_SECS);
    let mut debug = false;

    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" | "help" => usage(),
            "-d" | "--debug" => debug = true,
            "-c" | "--config-dir" => {
                config_dir = PathBuf::from(it.next().unwrap_or_else(|| usage()))
            }
            "--timeout" => {
                let secs: u64 = it
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or_else(|| usage());
                if secs == 0 {
                    usage();
                }
                timeout = Duration::from_secs(secs);
            }
            _ if arg.starts_with('-') => usage(),
            _ => positional.push(arg),
        }
    }

    if positional.is_empty() {
        usage();
    }

    Cli {
        command: positional.remove(0),
        args: positional,
        config_dir,
        log_path: PathBuf::from(DEFAULT_LOG_PATH),
        timeout,
        debug,
    }
}

impl Cli {
    fn dbg(&self, msg: &str) {
        if self.debug {
            eprintln!("netplan: {msg}");
        }
    }

    fn manager(&self) -> NetworkManager {
        NetworkManager::new(self.config_dir.clone(), self.log_path.clone())
    }
}

fn fail(err: impl std::fmt::Display) -> ExitCode {
    eprintln!("netplan: error: {err}");
    ExitCode::FAILURE
}

fn cmd_generate(cli: &Cli) -> NetResult<()> {
    let mut mgr = cli.manager();
    cli.dbg(&format!(
        "loading configs from {}",
        cli.config_dir.display()
    ));
    mgr.load_configs()?;
    cli.dbg("generating backend config");
    mgr.generate()
}

fn cmd_apply(cli: &Cli) -> NetResult<()> {
    let mut mgr = cli.manager();
    mgr.load_configs()?;
    cli.dbg("applying network configuration");
    mgr.apply()
}

fn cmd_try(cli: &Cli) -> NetResult<()> {
    let mut mgr = cli.manager();
    mgr.load_configs()?;
    let backup = mgr.snapshot()?;
    mgr.apply()?;

    println!(
        "Configuration applied. Press Enter within {}s to keep it, \
         otherwise it will be reverted.",
        cli.timeout.as_secs()
    );
    io::stdout().flush().ok();

    // Wait for confirmation on a worker thread; stdin may block forever.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let stdin = io::stdin();
        let _ = stdin.lock().lines().next();
        let _ = tx.send(());
    });

    match rx.recv_timeout(cli.timeout) {
        Ok(()) => {
            println!("Configuration confirmed; keeping changes.");
            NetworkManager::discard_backup(backup);
            Ok(())
        }
        Err(_) => {
            println!("Confirmation timed out; reverting.");
            mgr.restore(&backup)
        }
    }
}

fn cmd_get(cli: &Cli) -> NetResult<()> {
    let mut mgr = cli.manager();
    let cfg = mgr.load_configs()?;
    print_config(&cfg, cli.args.first().map(String::as_str));
    Ok(())
}

fn print_config(cfg: &NetworkConfig, filter: Option<&str>) {
    println!("version: {}", cfg.version);
    println!("renderer: {}", cfg.renderer);
    let want = |name: &str| filter.is_none_or(|f| f == name);

    for (name, eth) in &cfg.ethernets {
        if !want(name) {
            continue;
        }
        println!("ethernets.{name}:");
        for a in &eth.addresses {
            println!("  address: {}/{}", a.address, a.prefix);
        }
        if let Some(gw) = &eth.gateway4 {
            println!("  gateway4: {gw}");
        }
        if let Some(gw6) = &eth.gateway6 {
            println!("  gateway6: {gw6}");
        }
        if eth.dhcp4 {
            println!("  dhcp4: true");
        }
        if eth.dhcp6 {
            println!("  dhcp6: true");
        }
        if !eth.nameservers.addresses.is_empty() {
            println!("  nameservers: {}", eth.nameservers.addresses.join(", "));
        }
    }
    for (name, wifi) in &cfg.wifis {
        if !want(name) {
            continue;
        }
        println!("wifis.{name}:");
        println!("  access-points: {}", wifi.access_points.len());
        if wifi.dhcp4 {
            println!("  dhcp4: true");
        }
    }
    for (name, br) in &cfg.bridges {
        if !want(name) {
            continue;
        }
        println!("bridges.{name}: interfaces={:?}", br.interfaces);
    }
    for (name, bond) in &cfg.bonds {
        if !want(name) {
            continue;
        }
        println!(
            "bonds.{name}: mode={} interfaces={:?}",
            bond.mode, bond.interfaces
        );
    }
    for (name, vlan) in &cfg.vlans {
        if !want(name) {
            continue;
        }
        println!("vlans.{name}: id={} link={}", vlan.id, vlan.link);
    }
}

fn cmd_set(cli: &Cli) -> NetResult<()> {
    if cli.args.len() != 2 {
        return Err(sigmaos_netplan::NetError::InvalidConfig(
            "usage: netplan set <section>.<interface>.<key> <value>".to_string(),
        ));
    }
    let file = set_config_value(&cli.config_dir, &cli.args[0], &cli.args[1])?;
    println!("{}: {} = {}", file.display(), cli.args[0], cli.args[1]);
    Ok(())
}

fn run(cli: &Cli) -> NetResult<()> {
    match cli.command.as_str() {
        "generate" => cmd_generate(cli),
        "apply" => cmd_apply(cli),
        "try" => cmd_try(cli),
        "get" => cmd_get(cli),
        "set" => cmd_set(cli),
        other => Err(sigmaos_netplan::NetError::InvalidConfig(format!(
            "unknown command '{other}'"
        ))),
    }
}

fn main() -> ExitCode {
    let cli = parse_args();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}
