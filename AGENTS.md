# AGENTS.md — SigmaOS-netplan

## Build & Test

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

## Rules

- No unsafe code (`#![forbid(unsafe_code)]`).
- No hardcoded secrets — env vars or secret manager only.
- GPL-3.0-or-later. SigmaOS identity only; no upstream project references.
- Single `main` branch; feature branches only for work needing tests.
- Tests follow AAA pattern.
- Component manifest: `COMPONENT.toml`. Interconnect: `tools-sigmaos.sh`.
- NO DEMO & NO STUB — real working code only.

## Component notes

- `netplan`-compatible declarative network configuration parser and applier.
- Reads YAML network config (`/etc/netplan/*.yaml`), validates topology,
  generates renderer-specific backend config (systemd-networkd, NetworkManager).
- Network abstraction: `NetworkConfig` with `ethernets`, `wifis`, `bridges`,
  `bonds`, `vlans` sections; each with `addresses`, `gateway4`, `nameservers`,
  `dhcp4`, `dhcp6`, `optional`, `metric`.
- Fail-fast: invalid YAML, unreachable gateways, duplicate interfaces rejected
  before any config is written.
- Atomic apply: write to staging, validate, then `netplan apply` equivalent.
- CLI: `netplan generate`, `netplan apply`, `netplan try`, `netplan get`,
  `netplan set`, `netplan --debug`.
- Logging: all operations logged to `/var/log/sigmaos/netplan.log`.

## Repository Skill

- Read `.agents/skills/sigmaos-netplan-maintenance/SKILL.md` before changing code, tests, manifests, or documentation.
- Also load `~/.agents/skills/sigmaos-universal-component-maintenance/SKILL.md` (universal rules for all SigmaOS repos).
- Also load `~/.agents/skills/sigmaos-engineering-principles-extended/SKILL.md` (domain-specific rules).
- Also load `.agents/skills/sigmaos-debian-mint-parity/SKILL.md`, `.agents/skills/sigmaos-testing-and-verification/SKILL.md`, and `.agents/skills/sigmaos-docs-wiki-and-security/SKILL.md`.
