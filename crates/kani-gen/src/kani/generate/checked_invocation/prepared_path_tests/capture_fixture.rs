// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{
    fs,
    num::NonZeroU64,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use filament_codegen_user_source::{
    compiler::{capture_compilations, CaptureError, CaptureLimits, CapturedCompilations},
    UserSourceSnapshot,
};
use filament_exact::Cancel;
use ix_trace_rs::trace;

use super::super::compiler_receipt::{CompilerReceipt, CompilerReceiptError};

pub(super) const MODULE: &str = r#"
use dependency::amount;
#[derive(Clone)]
pub struct Account { pub balance: i64, pub audit: i64 }
macro_rules! operation {
    () => { increase() };
}
#[cfg(feature = "ordinary")]
fn increase() -> i64 { amount() + 2 }
#[cfg(not(feature = "ordinary"))]
fn increase() -> i64 { amount() - 99 }
impl Account { pub fn deposit(&mut self) { self.balance += operation!(); } }
pub struct Decoy;
impl Decoy { pub fn deposit(&mut self) {} }
"#;
pub(super) const DEPENDENCY: &str = "pub fn amount() -> i64 { 1 }";

fn write_user_crate(root: &Path, module: &str, dependency: Option<&str>) {
    fs::create_dir(root.join("src")).unwrap();
    let mut manifest = String::from(
        "[package]\nname = 'linked-bank'\nversion = '0.0.0'\nedition = '2021'\n\
         [features]\ndefault = ['ordinary']\nordinary = []\n",
    );
    let mut lock = String::from("version = 4\n");
    if let Some(dependency) = dependency {
        manifest.push_str("[dependencies]\ndependency = { path = 'local' }\n");
        lock.push_str("\n[[package]]\nname = 'dependency'\nversion = '0.0.0'\n");
        fs::create_dir_all(root.join("local/src")).unwrap();
        fs::write(
            root.join("local/Cargo.toml"),
            "[package]\nname = 'dependency'\nversion = '0.0.0'\nedition = '2021'\n",
        )
        .unwrap();
        fs::write(root.join("local/src/lib.rs"), dependency).unwrap();
    }
    lock.push_str("\n[[package]]\nname = 'linked-bank'\nversion = '0.0.0'\n");
    if dependency.is_some() {
        lock.push_str("dependencies = ['dependency']\n");
    }
    fs::write(root.join("Cargo.toml"), manifest).unwrap();
    fs::write(root.join("Cargo.lock"), lock).unwrap();
    fs::write(root.join("src/lib.rs"), "pub mod wallet;").unwrap();
    fs::write(root.join("src/wallet.rs"), module).unwrap();
}

fn standalone_module() -> String {
    MODULE.replace("use dependency::amount;", "fn amount() -> i64 { 1 }")
}

pub(super) fn selection() -> Vec<String> {
    ["wallet", "Account", "deposit"].map(str::to_owned).to_vec()
}

pub(super) fn capture<'a>(
    original: &'a UserSourceSnapshot,
    erased: &'a UserSourceSnapshot,
) -> Result<CapturedCompilations<'a>, CaptureError> {
    let rustc = Command::new("rustup")
        .args(["which", "rustc"])
        .output()
        .unwrap();
    assert!(rustc.status.success());
    let rustc = PathBuf::from(String::from_utf8(rustc.stdout).unwrap().trim());
    capture_compilations(
        original,
        erased,
        rustc.parent().unwrap().parent().unwrap(),
        CaptureLimits {
            deadline: Instant::now() + Duration::from_secs(180),
            memory: NonZeroU64::new(1_500_000_000).unwrap(),
            cancel: &Cancel::new(),
        },
    )
}

pub(super) fn package(module: &str, dependency: Option<&str>) -> UserSourceSnapshot {
    let temp = tempfile::tempdir().unwrap();
    write_user_crate(temp.path(), module, dependency);
    UserSourceSnapshot::capture(&temp.path().join("Cargo.toml")).unwrap()
}

#[test]
#[trace("FR-059-AC-12", "FR-059-AC-13")]
fn compiler_capture_refuses_changed_dependency_bytes() {
    let ordinary = package(MODULE, Some(DEPENDENCY));
    let erased = package(MODULE, Some("pub fn amount() -> i64 { 9 }"));
    let compilation = capture(&ordinary, &erased).unwrap();
    let comparison = CompilerReceipt::compare(&compilation, &selection());
    assert!(matches!(
        comparison,
        Err(CompilerReceiptError::Dependencies)
    ));
}

#[test]
#[trace("FR-059-AC-12")]
fn compiler_capture_refuses_changed_cross_package_input() {
    let snapshot = |amount| {
        let temp = tempfile::tempdir().unwrap();
        write_user_crate(
            temp.path(),
            MODULE,
            Some(r#"pub fn amount() -> i64 { include_str!("../../amount.txt").parse().unwrap() }"#),
        );
        fs::write(temp.path().join("amount.txt"), amount).unwrap();
        UserSourceSnapshot::capture(&temp.path().join("Cargo.toml")).unwrap()
    };
    let ordinary = snapshot("1");
    let candidate = snapshot("2");
    let compilation = capture(&ordinary, &candidate).unwrap();
    let comparison = CompilerReceipt::compare(&compilation, &selection());
    assert!(matches!(
        comparison,
        Err(CompilerReceiptError::Dependencies)
    ));
}

#[test]
#[trace("FR-059-AC-12")]
fn compiler_capture_requires_a_lock() {
    let temp = tempfile::tempdir().unwrap();
    write_user_crate(temp.path(), MODULE, Some(DEPENDENCY));
    fs::remove_file(temp.path().join("Cargo.lock")).unwrap();
    let missing_lock = UserSourceSnapshot::capture(&temp.path().join("Cargo.toml")).unwrap();
    assert!(matches!(
        capture(&missing_lock, &missing_lock),
        Err(CaptureError::MissingLock)
    ));
}

#[test]
#[trace("FR-059-AC-12")]
fn compiler_capture_refuses_unavailable_external_dependency() {
    let temp = tempfile::tempdir().unwrap();
    write_user_crate(temp.path(), MODULE, Some(DEPENDENCY));
    fs::write(
        temp.path().join("Cargo.toml"),
        "[package]\nname = 'linked-bank'\nversion = '0.0.0'\n[dependencies]\nexternal = '1'\n",
    )
    .unwrap();
    fs::write(temp.path().join("Cargo.lock"), "version = 4\n").unwrap();
    let external = UserSourceSnapshot::capture(&temp.path().join("Cargo.toml")).unwrap();
    let Err(error) = capture(&external, &external) else {
        panic!("capture admitted a package with an uncaptured external dependency");
    };
    assert!(
        matches!(&error, CaptureError::DependencyResolution(detail)
            if detail.contains("no matching package named") && detail.contains("external")),
        "expected Cargo to report the unavailable external package, got {error:?}"
    );
}

#[test]
#[trace("FR-059-AC-13")]
fn compiler_capture_refuses_changed_erased_body_and_callee() {
    let module = standalone_module();
    let ordinary = package(&module, None);
    for (from, to) in [
        ("+= operation!()", "-= operation!()"),
        ("amount() + 2", "amount() + 3"),
    ] {
        let erased = package(&module.replace(from, to), None);
        let receipts = capture(&ordinary, &erased).unwrap();
        assert!(matches!(
            CompilerReceipt::compare(&receipts, &selection()),
            Err(CompilerReceiptError::Tokens)
        ));
    }
}

#[test]
#[trace("FR-059-AC-13")]
fn compiler_capture_refuses_a_body_that_observes_the_introspection_profile() {
    let module = standalone_module().replace(
        "amount() + 2",
        "if option_env!(\"RUSTC_BOOTSTRAP\").is_some() { 4 } else { amount() + 2 }",
    );
    let ordinary = package(&module, None);
    let Err(error) = capture(&ordinary, &ordinary) else {
        panic!("capture admitted an implementation that observes the introspection profile");
    };
    assert!(
        matches!(&error, CaptureError::ExpansionProfile),
        "expected introspection profile refusal, got {error:?}"
    );
}
