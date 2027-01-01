# SigmaOS-netplan

Declarative network configuration for SigmaOS — YAML netplan-compatible network setup

**Status:** Implemented · stability `beta` · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `netplan`, `sigmaos-netplan`
- **Depends on:** none declared
- **Test evidence:** `cargo test`
- **Next milestone:** systemd-networkd backend + NetworkManager renderer

## Overview

`netplan`-compatible declarative network configuration for SigmaOS —
parses YAML network config, validates topology, renders backend
configs, and applies atomically.

- **Category:** System
- **Language:** Rust
- **Provides:** `netplan`, `sigmaos-netplan`

## Model

`NetworkConfig` (serde_yaml) covers `ethernets`, `wifis` (with
`access-points`), `bridges`, `bonds`, and `vlans` sections; per-device
fields include `addresses`, `gateway4`/`routes`, `nameservers`,
`dhcp4`/`dhcp6`, `optional`, and `metric`. `Renderer` selects the
backend output (`networkd` → systemd-networkd `.network` files,
`NetworkManager` → keyfile). `NetworkManager` loads `*.yaml`/`*.yml`
from the config dir (`/etc/netplan` by default, `-c`/`--config-dir`
override), validates (duplicate interfaces, malformed CIDRs,
unreachable gateways rejected before anything is written), then
generates or applies.

`apply` stages writes then commits; `try` snapshots state
(`StateBackup`), applies, and reverts automatically unless Enter is
pressed within `--timeout` seconds (default 120). `set` edits
`90-sigmaos-set.yaml` via dotted keys (`ethernets.eth0.dhcp4  yes`).
Operations log to `/var/log/sigmaos/netplan.log`; `-d`/`--debug` traces
to stderr.

## CLI

```
netplan generate                     # render backend configs
netplan apply                        # apply now
netplan try [--timeout SECS]         # apply with auto-revert
netplan get [section[.iface[.key]]]  # dump effective config
netplan set <section>.<iface>.<key> <value>
netplan -c <dir> -d <command>        # config dir / debug
```

## Build & Test

```sh
cargo build --release
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

Part of the SigmaOS multi-repository component ecosystem.

## What's next

- Declared next milestone: systemd-networkd backend + NetworkManager renderer
- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

## See Also

- [SigmaOS-network](https://github.com/AaryanSinghChauhan09/SigmaOS-network) — runtime network manager
- [SigmaOS-network-config](https://github.com/AaryanSinghChauhan09/SigmaOS-network-config) — network configuration
- [SigmaOS-network-manager](https://github.com/AaryanSinghChauhan09/SigmaOS-network-manager) — NetworkManager integration
- [SigmaOS-ISO](https://github.com/AaryanSinghChauhan09/SigmaOS-ISO) — Debian live image + installer

## Links

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-netplan)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
