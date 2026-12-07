use std::process::Command;

/// Run the built binary and check its output.
#[test]
fn binary_prints_greeting() {
    let exe = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join(env!("CARGO_PKG_NAME"));
    let output = Command::new(exe).output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("Hello from {}!", env!("CARGO_PKG_NAME"))
    );
}
