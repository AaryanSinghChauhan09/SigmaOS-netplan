// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use std::process::Command;

#[test]
fn cli_help_and_isolated_set_get_flow() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_netplan");
    let dir = std::env::temp_dir().join(format!(
        "sigmaos-netplan-it-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("01-sigma.yaml"),
        "version: 2\nrenderer: networkd\nethernets:\n  eth0:\n    dhcp4: true\n",
    )
    .unwrap();

    // Act
    let help = Command::new(bin).arg("--help").output().expect("help");
    let no_args = Command::new(bin).output().expect("no args");
    let bad_flag = Command::new(bin).arg("--bogus").output().expect("bogus");
    let get = Command::new(bin)
        .args(["--config-dir", dir.to_str().unwrap(), "get", "eth0"])
        .output()
        .expect("get");

    // Assert
    assert!(help.status.success());
    assert_eq!(no_args.status.code(), Some(2));
    assert_eq!(bad_flag.status.code(), Some(2));
    assert!(
        get.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&get.stderr)
    );
    let stdout = String::from_utf8_lossy(&get.stdout);
    assert!(stdout.contains("networkd"), "stdout={stdout}");
    assert!(stdout.contains("ethernets.eth0:"), "stdout={stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
