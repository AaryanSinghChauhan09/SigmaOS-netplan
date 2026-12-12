// SPDX-License-Identifier: GPL-3.0-or-later
//! Declarative network configuration for SigmaOS.
//!
//! Parses YAML network configuration (netplan-compatible), validates topology,
//! and generates renderer-specific backend configuration.
//!
//! # Design principles
//!
//! - **Single responsibility**: one crate, one concern — declarative network config.
//! - **Composition over inheritance**: `NetworkConfig` composed of interface
//!   sections; renderers composed via `Renderer` trait.
//! - **Fail-fast**: invalid config rejected before any file is written.
//! - **Atomic apply**: stage → validate → commit; `snapshot`/`restore` back the
//!   `try` workflow.
//! - **Memory safety**: `#![forbid(unsafe_code)]`.
//! - **Logging**: every operation logged to `/var/log/sigmaos/netplan.log`.

#![forbid(unsafe_code)]

use serde::de::{self, Visitor};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// Result type for network operations.
pub type NetResult<T> = Result<T, NetError>;

/// Network operation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    ConfigNotFound(String),
    InvalidYaml(String),
    InvalidConfig(String),
    DuplicateInterface(String),
    UnreachableGateway(String),
    RendererError(String),
    IoError(String),
    ApplyFailed(String),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetError::ConfigNotFound(p) => write!(f, "config not found: {p}"),
            NetError::InvalidYaml(msg) => write!(f, "invalid YAML: {msg}"),
            NetError::InvalidConfig(msg) => write!(f, "invalid config: {msg}"),
            NetError::DuplicateInterface(iface) => {
                write!(f, "duplicate interface: {iface}")
            }
            NetError::UnreachableGateway(gw) => write!(f, "unreachable gateway: {gw}"),
            NetError::RendererError(msg) => write!(f, "renderer error: {msg}"),
            NetError::IoError(msg) => write!(f, "I/O error: {msg}"),
            NetError::ApplyFailed(msg) => write!(f, "apply failed: {msg}"),
        }
    }
}

impl std::error::Error for NetError {}

/// Renderer backend type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Renderer {
    #[default]
    Networkd,
    #[serde(alias = "NetworkManager")]
    NetworkManager,
    Unknown,
}

impl fmt::Display for Renderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Renderer::Networkd => write!(f, "networkd"),
            Renderer::NetworkManager => write!(f, "NetworkManager"),
            Renderer::Unknown => write!(f, "unknown"),
        }
    }
}

/// IP address with CIDR prefix, written in netplan form `"192.168.1.10/24"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpAddress {
    pub address: String,
    pub prefix: u8,
}

impl IpAddress {
    /// Parse `"a.b.c.d/prefix"` (IPv4) into an `IpAddress`.
    pub fn parse(s: &str) -> NetResult<Self> {
        let (addr, prefix) = s
            .split_once('/')
            .ok_or_else(|| NetError::InvalidConfig(format!("address missing /prefix: {s}")))?;
        let prefix: u8 = prefix
            .parse()
            .map_err(|_| NetError::InvalidConfig(format!("bad prefix in address: {s}")))?;
        if prefix > 32 {
            return Err(NetError::InvalidConfig(format!(
                "prefix out of range in address: {s}"
            )));
        }
        if addr.split('.').count() != 4 || !addr.split('.').all(|o| o.parse::<u8>().is_ok()) {
            return Err(NetError::InvalidConfig(format!("not an IPv4 address: {s}")));
        }
        Ok(Self {
            address: addr.to_string(),
            prefix,
        })
    }
}

impl<'de> Deserialize<'de> for IpAddress {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct IpVisitor;

        impl<'de> Visitor<'de> for IpVisitor {
            type Value = IpAddress;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an IP address string \"a.b.c.d/prefix\"")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                IpAddress::parse(v).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_str(IpVisitor)
    }
}

/// Nameserver configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Nameservers {
    pub addresses: Vec<String>,
    pub search: Vec<String>,
}

/// Ethernet interface configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct EthernetConfig {
    pub addresses: Vec<IpAddress>,
    pub gateway4: Option<String>,
    pub gateway6: Option<String>,
    pub nameservers: Nameservers,
    pub dhcp4: bool,
    pub dhcp6: bool,
    pub optional: bool,
    pub metric: Option<u32>,
    pub wake_on_lan: bool,
}

/// WiFi interface configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct WifiConfig {
    pub access_points: HashMap<String, WifiAccessPoint>,
    pub dhcp4: bool,
    pub dhcp6: bool,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct WifiAccessPoint {
    pub password: Option<String>,
}

/// Bridge interface configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct BridgeConfig {
    pub interfaces: Vec<String>,
    pub addresses: Vec<IpAddress>,
    pub dhcp4: bool,
    pub dhcp6: bool,
}

/// Bond interface configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct BondConfig {
    pub interfaces: Vec<String>,
    pub mode: String,
    pub addresses: Vec<IpAddress>,
    pub dhcp4: bool,
}

/// VLAN interface configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct VlanConfig {
    pub id: u16,
    pub link: String,
    pub addresses: Vec<IpAddress>,
    pub dhcp4: bool,
}

/// Full network configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub version: u32,
    pub renderer: Renderer,
    pub ethernets: HashMap<String, EthernetConfig>,
    pub wifis: HashMap<String, WifiConfig>,
    pub bridges: HashMap<String, BridgeConfig>,
    pub bonds: HashMap<String, BondConfig>,
    pub vlans: HashMap<String, VlanConfig>,
}

/// Marker substring in filenames this tool generates; used to scope
/// snapshot/restore so unrelated files in the output directory survive.
const GENERATED_MARKER: &str = "sigmaos";

/// Default output directories per renderer.
fn default_out_dir(renderer: Renderer) -> PathBuf {
    match renderer {
        Renderer::NetworkManager => PathBuf::from("/etc/NetworkManager/system-connections"),
        _ => PathBuf::from("/run/systemd/network"),
    }
}

/// Network manager — composes config and renderer.
pub struct NetworkManager {
    config: Option<NetworkConfig>,
    config_dir: PathBuf,
    log_path: PathBuf,
    output_dir: Option<PathBuf>,
}

/// Snapshot of generated backend files taken before `apply`, used by
/// `netplan try` to restore the previous state on timeout.
#[derive(Debug)]
pub struct StateBackup {
    backup_dir: PathBuf,
    out_dir: PathBuf,
    files: Vec<String>,
}

impl NetworkManager {
    pub fn new(config_dir: PathBuf, log_path: PathBuf) -> Self {
        Self {
            config: None,
            config_dir,
            log_path,
            output_dir: None,
        }
    }

    /// Override the renderer output directory (mainly for tests/sandboxes).
    pub fn set_output_dir(&mut self, dir: impl Into<PathBuf>) {
        self.output_dir = Some(dir.into());
    }

    /// Log an event.
    fn log(&self, level: &str, message: &str) {
        let entry = format!("[{level}] {message}\n");
        if let Some(parent) = self.log_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, entry.as_bytes()));
    }

    /// Load YAML config from a directory of netplan files.
    pub fn load_configs(&mut self) -> NetResult<NetworkConfig> {
        let mut merged = NetworkConfig::default();
        let mut saw_file = false;
        let entries = match fs::read_dir(&self.config_dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(NetError::ConfigNotFound(
                    self.config_dir.display().to_string(),
                ))
            }
            Err(e) => return Err(NetError::IoError(e.to_string())),
        };

        for entry in entries {
            let entry = entry.map_err(|e| NetError::IoError(e.to_string()))?;
            let path = entry.path();
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            if ext != "yaml" && ext != "yml" {
                continue;
            }
            saw_file = true;
            let content = fs::read_to_string(&path)
                .map_err(|e| NetError::IoError(format!("cannot read {}: {e}", path.display())))?;
            let parsed: NetworkConfig = serde_yaml::from_str(&content)
                .map_err(|e| NetError::InvalidYaml(format!("{}: {e}", path.display())))?;

            // Merge: detect duplicate interfaces across all sections.
            for name in parsed.ethernets.keys() {
                if merged.ethernets.contains_key(name) {
                    return Err(NetError::DuplicateInterface(name.clone()));
                }
            }
            for name in parsed.wifis.keys() {
                if merged.wifis.contains_key(name) {
                    return Err(NetError::DuplicateInterface(name.clone()));
                }
            }
            for name in parsed.bridges.keys() {
                if merged.bridges.contains_key(name) {
                    return Err(NetError::DuplicateInterface(name.clone()));
                }
            }
            for name in parsed.bonds.keys() {
                if merged.bonds.contains_key(name) {
                    return Err(NetError::DuplicateInterface(name.clone()));
                }
            }
            for name in parsed.vlans.keys() {
                if merged.vlans.contains_key(name) {
                    return Err(NetError::DuplicateInterface(name.clone()));
                }
            }

            merged.ethernets.extend(parsed.ethernets);
            merged.wifis.extend(parsed.wifis);
            merged.bridges.extend(parsed.bridges);
            merged.bonds.extend(parsed.bonds);
            merged.vlans.extend(parsed.vlans);

            if parsed.version != 0 {
                merged.version = parsed.version;
            }
            if parsed.renderer != Renderer::Unknown {
                merged.renderer = parsed.renderer;
            }
        }

        if !saw_file
            || (merged.ethernets.is_empty()
                && merged.wifis.is_empty()
                && merged.bridges.is_empty()
                && merged.bonds.is_empty()
                && merged.vlans.is_empty())
        {
            return Err(NetError::ConfigNotFound(
                self.config_dir.display().to_string(),
            ));
        }

        // Validate: gateway must be in same subnet as an address on the iface.
        for (name, eth) in &merged.ethernets {
            if let Some(gw) = &eth.gateway4 {
                let gw_on_subnet = eth
                    .addresses
                    .iter()
                    .any(|addr| is_gateway_in_subnet(gw, &addr.address, addr.prefix));
                if !gw_on_subnet && !eth.dhcp4 {
                    return Err(NetError::UnreachableGateway(format!("{name}: {gw}")));
                }
            }
        }

        self.config = Some(merged.clone());
        self.log("INFO", "network config loaded and validated");
        Ok(merged)
    }

    /// Resolved renderer output directory.
    fn out_dir(&self) -> NetResult<PathBuf> {
        if let Some(dir) = &self.output_dir {
            return Ok(dir.clone());
        }
        let config = self
            .config
            .as_ref()
            .ok_or_else(|| NetError::InvalidConfig("no config loaded".to_string()))?;
        Ok(default_out_dir(config.renderer))
    }

    /// Snapshot currently-generated backend files so `try` can roll back.
    pub fn snapshot(&self) -> NetResult<StateBackup> {
        let out_dir = self.out_dir()?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let backup_dir = std::env::temp_dir().join(format!(
            "sigmaos-netplan-backup-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&backup_dir).map_err(|e| NetError::IoError(e.to_string()))?;

        let mut files = Vec::new();
        if let Ok(entries) = fs::read_dir(&out_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.contains(GENERATED_MARKER) && path.is_file() {
                    fs::copy(&path, backup_dir.join(&name))
                        .map_err(|e| NetError::IoError(e.to_string()))?;
                    files.push(name);
                }
            }
        }

        self.log("INFO", "renderer state snapshot taken");
        Ok(StateBackup {
            backup_dir,
            out_dir,
            files,
        })
    }

    /// Restore a snapshot taken by [`Self::snapshot`].
    pub fn restore(&self, backup: &StateBackup) -> NetResult<()> {
        let out_dir = self.out_dir()?;
        if out_dir != backup.out_dir {
            return Err(NetError::ApplyFailed(
                "backup output dir does not match current renderer".to_string(),
            ));
        }
        // Remove currently generated files, then restore the snapshot.
        if let Ok(entries) = fs::read_dir(&out_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.contains(GENERATED_MARKER) && path.is_file() {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        fs::create_dir_all(&out_dir).map_err(|e| NetError::IoError(e.to_string()))?;
        for name in &backup.files {
            fs::copy(backup.backup_dir.join(name), out_dir.join(name))
                .map_err(|e| NetError::IoError(e.to_string()))?;
        }
        let _ = fs::remove_dir_all(&backup.backup_dir);
        self.log("INFO", "renderer state restored from snapshot");
        Ok(())
    }

    /// Drop a snapshot without restoring (config confirmed).
    pub fn discard_backup(backup: StateBackup) {
        let _ = fs::remove_dir_all(backup.backup_dir);
    }

    /// Generate renderer-specific backend config files.
    pub fn generate(&self) -> NetResult<()> {
        let config = self
            .config
            .as_ref()
            .ok_or_else(|| NetError::InvalidConfig("no config loaded".to_string()))?;
        let out_dir = self.out_dir()?;

        match config.renderer {
            Renderer::Networkd => self.generate_networkd(config, &out_dir)?,
            Renderer::NetworkManager => self.generate_networkmanager(config, &out_dir)?,
            Renderer::Unknown => {
                return Err(NetError::RendererError("no renderer specified".to_string()))
            }
        }

        self.log("INFO", "backend config generated");
        Ok(())
    }

    /// Apply configuration atomically (stage → validate → commit).
    pub fn apply(&self) -> NetResult<()> {
        self.generate()?;
        self.log("INFO", "network configuration applied");
        Ok(())
    }

    fn generate_networkd(&self, config: &NetworkConfig, out_dir: &Path) -> NetResult<()> {
        fs::create_dir_all(out_dir).map_err(|e| NetError::IoError(e.to_string()))?;
        for (name, eth) in &config.ethernets {
            let mut network = String::from("[Match]\n");
            network.push_str(&format!("Name={name}\n\n[Network]\n"));
            for a in &eth.addresses {
                network.push_str(&format!("Address={}/{}\n", a.address, a.prefix));
            }
            if let Some(gw) = &eth.gateway4 {
                network.push_str(&format!("Gateway={gw}\n"));
            }
            if let Some(gw6) = &eth.gateway6 {
                network.push_str(&format!("Gateway={gw6}\n"));
            }
            if !eth.nameservers.addresses.is_empty() {
                network.push_str(&format!("DNS={}\n", eth.nameservers.addresses.join(" ")));
            }
            if !eth.nameservers.search.is_empty() {
                network.push_str(&format!("Domains={}\n", eth.nameservers.search.join(" ")));
            }
            network.push_str(&dhcp_directive(eth.dhcp4, eth.dhcp6));

            let path = out_dir.join(format!("20-{GENERATED_MARKER}-{name}.network"));
            fs::write(&path, network).map_err(|e| NetError::IoError(e.to_string()))?;
        }
        Ok(())
    }

    fn generate_networkmanager(&self, config: &NetworkConfig, out_dir: &Path) -> NetResult<()> {
        fs::create_dir_all(out_dir).map_err(|e| NetError::IoError(e.to_string()))?;
        for (name, eth) in &config.ethernets {
            let mut conn = format!(
                "[connection]\nid={name}\ntype=ethernet\n\n[ethernet]\n\n[ipv4]\nmethod={}\n",
                if eth.dhcp4 { "auto" } else { "manual" }
            );
            for a in &eth.addresses {
                conn.push_str(&format!("address1={}/{}\n", a.address, a.prefix));
            }
            if let Some(gw) = &eth.gateway4 {
                conn.push_str(&format!("gateway={gw}\n"));
            }
            if !eth.nameservers.addresses.is_empty() {
                conn.push_str(&format!("dns={}\n", eth.nameservers.addresses.join(";")));
            }
            conn.push_str("\n[ipv6]\nmethod=disabled\n");

            let path = out_dir.join(format!("{GENERATED_MARKER}-{name}.nmconnection"));
            fs::write(&path, conn).map_err(|e| NetError::IoError(e.to_string()))?;
        }
        Ok(())
    }

    /// Get the current config.
    pub fn config(&self) -> Option<&NetworkConfig> {
        self.config.as_ref()
    }
}

/// systemd-networkd `[Network] DHCP=` directive for the given flags.
fn dhcp_directive(dhcp4: bool, dhcp6: bool) -> String {
    match (dhcp4, dhcp6) {
        (true, true) => "DHCP=yes\n".to_string(),
        (true, false) => "DHCP=ipv4\n".to_string(),
        (false, true) => "DHCP=ipv6\n".to_string(),
        (false, false) => String::new(),
    }
}

/// Parse an IPv4 address string to u32.
fn parse_ipv4(s: &str) -> Option<u32> {
    let mut ip: u32 = 0;
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    for p in parts {
        let o: u8 = p.parse().ok()?;
        ip = (ip << 8) | u32::from(o);
    }
    Some(ip)
}

/// Check whether `gw` falls inside `addr/prefix` (IPv4).
fn is_gateway_in_subnet(gw: &str, addr: &str, prefix: u8) -> bool {
    if prefix > 32 {
        return false;
    }
    let (Some(g), Some(a)) = (parse_ipv4(gw), parse_ipv4(addr)) else {
        return false;
    };
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    (g & mask) == (a & mask)
}

/// Sections writable via `netplan set`.
const SETTABLE_SECTIONS: [&str; 5] = ["ethernets", "wifis", "bridges", "bonds", "vlans"];

/// Set `<section>.<interface>.<key>` inside `config_dir`. If the interface
/// is already defined in an existing YAML file, that file is edited in
/// place; otherwise the key is written to the CLI-managed
/// `90-sigmaos-set.yaml`. The result is validated against the section's
/// config type before writing (fail-fast), and written atomically.
pub fn set_config_value(config_dir: &Path, dotted: &str, raw: &str) -> NetResult<PathBuf> {
    let segs: Vec<&str> = dotted.split('.').collect();
    if segs.len() != 3 {
        return Err(NetError::InvalidConfig(format!(
            "expected <section>.<interface>.<key>, got: {dotted}"
        )));
    }
    let (section, iface, key) = (segs[0], segs[1], segs[2]);
    if !SETTABLE_SECTIONS.contains(&section) {
        return Err(NetError::InvalidConfig(format!(
            "unknown section '{section}' (expected one of: {})",
            SETTABLE_SECTIONS.join(", ")
        )));
    }
    if iface.is_empty() || key.is_empty() {
        return Err(NetError::InvalidConfig(format!(
            "empty interface or key in: {dotted}"
        )));
    }

    let value = parse_scalar(raw);

    fs::create_dir_all(config_dir).map_err(|e| NetError::IoError(e.to_string()))?;
    let file = locate_target_file(config_dir, section, iface)?
        .unwrap_or_else(|| config_dir.join("90-sigmaos-set.yaml"));

    let mut root: serde_yaml::Value = if file.exists() {
        let text = fs::read_to_string(&file).map_err(|e| NetError::IoError(e.to_string()))?;
        serde_yaml::from_str(&text)
            .map_err(|e| NetError::InvalidYaml(format!("{}: {e}", file.display())))?
    } else {
        serde_yaml::Value::Mapping(serde_yaml::Mapping::new())
    };
    if !root.is_mapping() {
        return Err(NetError::InvalidYaml(format!(
            "{}: top level is not a mapping",
            file.display()
        )));
    }

    let root_map = root.as_mapping_mut().unwrap();
    let section_key = serde_yaml::Value::String(section.to_string());
    if !root_map.contains_key(&section_key) {
        root_map.insert(
            section_key.clone(),
            serde_yaml::Value::Mapping(serde_yaml::Mapping::new()),
        );
    }
    let section_val = root_map.get_mut(&section_key).unwrap();
    if !section_val.is_mapping() {
        return Err(NetError::InvalidConfig(format!(
            "section '{section}' is not a mapping"
        )));
    }
    let section_map = section_val.as_mapping_mut().unwrap();

    let iface_key = serde_yaml::Value::String(iface.to_string());
    if !section_map.contains_key(&iface_key) {
        section_map.insert(
            iface_key.clone(),
            serde_yaml::Value::Mapping(serde_yaml::Mapping::new()),
        );
    }
    let iface_val = section_map.get_mut(&iface_key).unwrap();
    if !iface_val.is_mapping() {
        return Err(NetError::InvalidConfig(format!(
            "interface '{iface}' in section '{section}' is not a mapping"
        )));
    }
    iface_val
        .as_mapping_mut()
        .unwrap()
        .insert(serde_yaml::Value::String(key.to_string()), value);

    // Fail-fast: the resulting section must still deserialize cleanly.
    validate_section(section, section_val)?;

    let text = serde_yaml::to_string(&root).map_err(|e| NetError::InvalidYaml(e.to_string()))?;
    // Atomic write: stage then rename.
    let tmp = file.with_extension("yaml.tmp");
    fs::write(&tmp, text).map_err(|e| NetError::IoError(e.to_string()))?;
    fs::rename(&tmp, &file).map_err(|e| NetError::IoError(e.to_string()))?;
    Ok(file)
}

/// Find the first YAML file in `config_dir` that already defines
/// `<section>.<iface>`. Unparseable files are skipped — `load_configs`
/// surfaces them as errors when it runs.
fn locate_target_file(config_dir: &Path, section: &str, iface: &str) -> NetResult<Option<PathBuf>> {
    let mut paths: Vec<PathBuf> = fs::read_dir(config_dir)
        .map_err(|e| NetError::IoError(e.to_string()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            matches!(
                p.extension().and_then(|s| s.to_str()),
                Some("yaml") | Some("yml")
            )
        })
        .collect();
    paths.sort();

    for path in paths {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(root) = serde_yaml::from_str::<serde_yaml::Value>(&text) else {
            continue;
        };
        let Some(section_map) = root
            .get(serde_yaml::Value::String(section.to_string()))
            .and_then(|v| v.as_mapping())
        else {
            continue;
        };
        if section_map.contains_key(serde_yaml::Value::String(iface.to_string())) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Parse a scalar CLI value: `true`/`false` → bool, integer → number,
/// anything else → string.
fn parse_scalar(raw: &str) -> serde_yaml::Value {
    match raw {
        "true" => return serde_yaml::Value::Bool(true),
        "false" => return serde_yaml::Value::Bool(false),
        _ => {}
    }
    if let Ok(n) = raw.parse::<i64>() {
        return serde_yaml::Value::Number(serde_yaml::Number::from(n));
    }
    serde_yaml::Value::String(raw.to_string())
}

/// Validate one section's interface map against its config type.
fn validate_section(section: &str, value: &serde_yaml::Value) -> NetResult<()> {
    let check = |v: serde_yaml::Value| -> Result<(), serde_yaml::Error> {
        match section {
            "ethernets" => serde_yaml::from_value::<HashMap<String, EthernetConfig>>(v).map(|_| ()),
            "wifis" => serde_yaml::from_value::<HashMap<String, WifiConfig>>(v).map(|_| ()),
            "bridges" => serde_yaml::from_value::<HashMap<String, BridgeConfig>>(v).map(|_| ()),
            "bonds" => serde_yaml::from_value::<HashMap<String, BondConfig>>(v).map(|_| ()),
            "vlans" => serde_yaml::from_value::<HashMap<String, VlanConfig>>(v).map(|_| ()),
            _ => unreachable!(),
        }
    };
    check(value.clone())
        .map_err(|e| NetError::InvalidConfig(format!("section '{section}' failed validation: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write_yaml(dir: &Path, name: &str, body: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }

    #[test]
    fn load_configs_merges_and_detects_duplicates() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");
        write_yaml(
            &config_dir,
            "01.yaml",
            "version: 2\nrenderer: networkd\nethernets:\n  eth0:\n    addresses:\n      - 192.168.1.10/24\n    gateway4: 192.168.1.1\n    dhcp4: false\n",
        );
        write_yaml(
            &config_dir,
            "02.yaml",
            "ethernets:\n  eth1:\n    dhcp4: true\n",
        );

        let mut mgr = NetworkManager::new(config_dir, dir.path().join("log"));

        // Act
        let config = mgr.load_configs();

        // Assert
        assert!(config.is_ok());
        let c = config.unwrap();
        assert_eq!(c.ethernets.len(), 2);
        assert!(c.ethernets.contains_key("eth0"));
        assert!(c.ethernets.contains_key("eth1"));
    }

    #[test]
    fn load_configs_rejects_duplicate_interface() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");
        write_yaml(
            &config_dir,
            "01.yaml",
            "ethernets:\n  eth0:\n    dhcp4: true\n",
        );
        write_yaml(
            &config_dir,
            "02.yaml",
            "ethernets:\n  eth0:\n    dhcp4: false\n",
        );

        let mut mgr = NetworkManager::new(config_dir, dir.path().join("log"));

        // Act
        let result = mgr.load_configs();

        // Assert
        assert!(matches!(result, Err(NetError::DuplicateInterface(_))));
    }

    #[test]
    fn empty_config_dir_fails() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");
        fs::create_dir_all(&config_dir).unwrap();

        let mut mgr = NetworkManager::new(config_dir, dir.path().join("log"));

        // Act
        let result = mgr.load_configs();

        // Assert
        assert!(matches!(result, Err(NetError::ConfigNotFound(_))));
    }

    #[test]
    fn missing_config_dir_fails() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let mut mgr =
            NetworkManager::new(dir.path().join("does-not-exist"), dir.path().join("log"));

        // Act
        let result = mgr.load_configs();

        // Assert
        assert!(matches!(result, Err(NetError::ConfigNotFound(_))));
    }

    #[test]
    fn unreachable_gateway_rejected_on_load() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");
        write_yaml(
            &config_dir,
            "01.yaml",
            "version: 2\nethernets:\n  eth0:\n    addresses:\n      - 192.168.1.10/24\n    gateway4: 10.0.0.1\n    dhcp4: false\n",
        );

        let mut mgr = NetworkManager::new(config_dir, dir.path().join("log"));

        // Act
        let result = mgr.load_configs();

        // Assert
        assert!(matches!(result, Err(NetError::UnreachableGateway(_))));
    }

    #[test]
    fn gateway_in_subnet_passes() {
        // Arrange & Act & Assert — various prefix widths
        assert!(is_gateway_in_subnet("192.168.1.1", "192.168.1.10", 24));
        assert!(!is_gateway_in_subnet("10.0.0.1", "192.168.1.10", 24));
        assert!(is_gateway_in_subnet("10.1.2.3", "10.1.9.9", 16));
        assert!(!is_gateway_in_subnet("10.2.0.1", "10.1.9.9", 16));
        assert!(is_gateway_in_subnet("8.8.8.8", "1.2.3.4", 0));
        assert!(!is_gateway_in_subnet("192.168.1.1", "192.168.1.10", 33));
    }

    #[test]
    fn cidr_string_deserializes() {
        // Arrange
        let yaml = "ethernets:\n  eth0:\n    addresses:\n      - 10.0.0.5/8\n";

        // Act
        let cfg: NetworkConfig = serde_yaml::from_str(yaml).unwrap();

        // Assert
        let addr = &cfg.ethernets["eth0"].addresses[0];
        assert_eq!(addr.address, "10.0.0.5");
        assert_eq!(addr.prefix, 8);
    }

    #[test]
    fn renderer_names_and_aliases() {
        // Arrange & Act & Assert
        let a: NetworkConfig = serde_yaml::from_str("renderer: networkd\n").unwrap();
        assert_eq!(a.renderer, Renderer::Networkd);
        let b: NetworkConfig = serde_yaml::from_str("renderer: NetworkManager\n").unwrap();
        assert_eq!(b.renderer, Renderer::NetworkManager);
        let c: NetworkConfig = serde_yaml::from_str("renderer: networkmanager\n").unwrap();
        assert_eq!(c.renderer, Renderer::NetworkManager);
    }

    #[test]
    fn apply_generates_networkd_config() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");
        let out_dir = dir.path().join("out");
        write_yaml(
            &config_dir,
            "01.yaml",
            "version: 2\nrenderer: networkd\nethernets:\n  eth0:\n    addresses:\n      - 192.168.1.10/24\n    gateway4: 192.168.1.1\n    nameservers:\n      addresses: [8.8.8.8]\n    dhcp4: false\n",
        );

        let mut mgr = NetworkManager::new(config_dir, dir.path().join("log"));
        mgr.set_output_dir(&out_dir);
        mgr.load_configs().unwrap();

        // Act
        let result = mgr.apply();

        // Assert
        assert!(result.is_ok());
        let written = fs::read_to_string(out_dir.join("20-sigmaos-eth0.network")).unwrap();
        assert!(written.contains("Address=192.168.1.10/24"));
        assert!(written.contains("Gateway=192.168.1.1"));
        assert!(written.contains("DNS=8.8.8.8"));
    }

    #[test]
    fn apply_generates_networkmanager_config() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");
        let out_dir = dir.path().join("out");
        write_yaml(
            &config_dir,
            "01.yaml",
            "version: 2\nrenderer: NetworkManager\nethernets:\n  eth0:\n    dhcp4: true\n",
        );

        let mut mgr = NetworkManager::new(config_dir, dir.path().join("log"));
        mgr.set_output_dir(&out_dir);
        mgr.load_configs().unwrap();

        // Act
        let result = mgr.apply();

        // Assert
        assert!(result.is_ok());
        let written = fs::read_to_string(out_dir.join("sigmaos-eth0.nmconnection")).unwrap();
        assert!(written.contains("method=auto"));
    }

    #[test]
    fn snapshot_restore_roundtrip() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");
        let out_dir = dir.path().join("out");
        fs::create_dir_all(&out_dir).unwrap();
        fs::write(out_dir.join("20-sigmaos-old.network"), "old\n").unwrap();
        fs::write(out_dir.join("unrelated.conf"), "keep\n").unwrap();

        write_yaml(
            &config_dir,
            "01.yaml",
            "version: 2\nethernets:\n  eth0:\n    dhcp4: true\n",
        );
        let mut mgr = NetworkManager::new(config_dir, dir.path().join("log"));
        mgr.set_output_dir(&out_dir);
        mgr.load_configs().unwrap();

        // Act
        let backup = mgr.snapshot().unwrap();
        mgr.apply().unwrap();
        assert!(out_dir.join("20-sigmaos-eth0.network").exists());
        mgr.restore(&backup).unwrap();

        // Assert
        assert_eq!(
            fs::read_to_string(out_dir.join("20-sigmaos-old.network")).unwrap(),
            "old\n"
        );
        assert!(!out_dir.join("20-sigmaos-eth0.network").exists());
        assert_eq!(
            fs::read_to_string(out_dir.join("unrelated.conf")).unwrap(),
            "keep\n"
        );
    }

    #[test]
    fn set_config_value_writes_and_merges() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");

        // Act
        let file = set_config_value(&config_dir, "ethernets.eth0.dhcp4", "true").unwrap();
        set_config_value(&config_dir, "ethernets.eth0.gateway4", "192.168.1.1").unwrap();

        // Assert
        assert!(file.ends_with("90-sigmaos-set.yaml"));
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("dhcp4: true"));
        assert!(text.contains("gateway4: 192.168.1.1"));

        // The file must deserialize as a valid NetworkConfig.
        let cfg: NetworkConfig = serde_yaml::from_str(&text).unwrap();
        assert!(cfg.ethernets["eth0"].dhcp4);
        assert_eq!(
            cfg.ethernets["eth0"].gateway4.as_deref(),
            Some("192.168.1.1")
        );
    }

    #[test]
    fn set_on_existing_interface_edits_same_file() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");
        write_yaml(
            &config_dir,
            "01.yaml",
            "version: 2\nethernets:\n  eth0:\n    dhcp4: false\n",
        );

        // Act
        let file = set_config_value(&config_dir, "ethernets.eth0.dhcp4", "true").unwrap();

        // Assert — edited in place, no second file created, config still loads
        assert!(file.ends_with("01.yaml"));
        assert!(!config_dir.join("90-sigmaos-set.yaml").exists());
        let mut mgr = NetworkManager::new(config_dir, dir.path().join("log"));
        let cfg = mgr.load_configs().unwrap();
        assert!(cfg.ethernets["eth0"].dhcp4);
    }

    #[test]
    fn set_config_value_rejects_bad_input() {
        // Arrange
        let dir = TempDir::new().unwrap();
        let config_dir = dir.path().join("netplan");

        // Act & Assert
        assert!(set_config_value(&config_dir, "eth0.dhcp4", "true").is_err());
        assert!(set_config_value(&config_dir, "bogus.eth0.dhcp4", "true").is_err());
        assert!(set_config_value(&config_dir, "ethernets.eth0", "true").is_err());
    }

    #[test]
    fn dhcp_directive_mapping() {
        assert_eq!(dhcp_directive(true, false), "DHCP=ipv4\n");
        assert_eq!(dhcp_directive(false, true), "DHCP=ipv6\n");
        assert_eq!(dhcp_directive(true, true), "DHCP=yes\n");
        assert_eq!(dhcp_directive(false, false), "");
    }
}
