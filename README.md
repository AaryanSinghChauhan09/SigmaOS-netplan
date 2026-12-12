# SigmaOS-netplan

Declarative network configuration for SigmaOS — YAML netplan-compatible network setup.

## Overview

`SigmaOS-netplan` is a SigmaOS component repository. It provides a
`netplan`-compatible declarative network configuration parser and applier:
reads YAML network config, validates topology, generates renderer-specific
backend config, and applies atomically.

It follows the fleet-wide engineering principles: single responsibility,
fail-fast errors, secure defaults, AAA-tested code, and SigmaOS identity only.

## Build

```sh
cargo build --release
```

## Usage

```sh
# Generate backend config from YAML
netplan generate

# Apply configuration
netplan apply

# Try configuration (auto-reverts if not confirmed)
netplan try

# Show current config
netplan get
```

## Component Contract

See `COMPONENT.toml` for the machine-readable contract (`provides`,
`depends_on`, maturity). See `AGENTS.md` for agent/contributor rules.

## See Also

- [SigmaOS](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet connector and registry
- [SigmaOS-network-config](https://github.com/AaryanSinghChauhan09/SigmaOS-network-config) — network configuration
