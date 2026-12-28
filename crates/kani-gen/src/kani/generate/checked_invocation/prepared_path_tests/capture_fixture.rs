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

use super::super::{CompilerReceipt, CompilerReceiptError};

pub(super) const MODULE: &str = r#"
use dependency::amount;
#[derive(Clone)]
pub struct Account { pub balance: i64, pub audit: i64 }
macro_rules! operation {
    () => { pub fn deposit(&mut self) { self.balance += increase(); } };
}
#[cfg(feature = "ordinary")]
fn increase() -> i64 { amount() + 2 }
#[cfg(not(feature = "ordinary"))]
fn increase() -> i64 { amount() - 99 }
impl Account { operation!(); }
pub struct Decoy;
impl Decoy { pub fn deposit(&mut self) {} }
"#;
pub(super) const DEPENDENCY: &str = "pub fn amount() -> i64 { 1 }";

fn write_user_crate(root: &Path, module: &str, dependency: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::create_dir_all(root.join("local/src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = 'linked-bank'\nversion = '0.0.0'\nedition = '2021'\n\
         [dependencies]\ndependency = { path = 'local' }\n\
         [features]\ndefault = ['ordinary']\nordinary = []\n",
    )
    .unwrap();
    fs::write(
        root.join("local/Cargo.toml"),
        "[package]\nname = 'dependency'\nversion = '0.0.0'\nedition = '2021'\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = 'dependency'\nversion = '0.0.0'\n\n\
         [[package]]\nname = 'linked-bank'\nversion = '0.0.0'\ndependencies = ['dependency']\n",
    )
    .unwrap();
    fs::write(root.join("src/lib.rs"), "pub mod wallet;").unwrap();
    fs::write(root.join("src/wallet.rs"), module).unwrap();
    fs::write(root.join("local/src/lib.rs"), dependency).unwrap();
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

pub(super) fn package(module: &str, dependency: &str) -> UserSourceSnapshot {
    let temp = tempfile::tempdir().unwrap();
    write_user_crate(temp.path(), module, dependency);
    UserSourceSnapshot::capture(&temp.path().join("Cargo.toml")).unwrap()
}

#[test]
#[trace("FR-059-AC-12", "FR-059-AC-13")]
fn compiler_capture_refuses_changed_dependency_bytes() {
    let ordinary = package(MODULE, DEPENDENCY);
    let erased = package(MODULE, "pub fn amount() -> i64 { 9 }");
    let compilation = capture(&ordinary, &erased).unwrap();
    let comparison = CompilerReceipt::compare(&compilation, &selection());
    assert!(matches!(
        comparison,
        Err(CompilerReceiptError::Dependencies)
    ));
}

#[test]
#[trace("FR-059-AC-12")]
fn compiler_capture_requires_lock_and_refuses_unavailable_external_dependency() {
    let temp = tempfile::tempdir().unwrap();
    write_user_crate(temp.path(), MODULE, DEPENDENCY);
    fs::remove_file(temp.path().join("Cargo.lock")).unwrap();
    let missing_lock = UserSourceSnapshot::capture(&temp.path().join("Cargo.toml")).unwrap();
    assert!(matches!(
        capture(&missing_lock, &missing_lock),
        Err(CaptureError::MissingLock)
    ));
    fs::write(
        temp.path().join("Cargo.toml"),
        "[package]\nname = 'linked-bank'\nversion = '0.0.0'\n[dependencies]\nexternal = '1'\n",
    )
    .unwrap();
    fs::write(temp.path().join("Cargo.lock"), "version = 4\n").unwrap();
    let external = UserSourceSnapshot::capture(&temp.path().join("Cargo.toml")).unwrap();
    assert!(matches!(
        capture(&external, &external),
        Err(CaptureError::DependencyResolution(_))
    ));
}

#[test]
#[trace("FR-059-AC-13")]
fn compiler_capture_refuses_changed_erased_body_and_callee() {
    let ordinary = package(MODULE, DEPENDENCY);
    for (from, to) in [
        ("+= increase()", "-= increase()"),
        ("amount() + 2", "amount() + 3"),
    ] {
        let erased = package(&MODULE.replace(from, to), DEPENDENCY);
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
    let module = MODULE.replace(
        "amount() + 2",
        "if option_env!(\"RUSTC_BOOTSTRAP\").is_some() { 4 } else { amount() + 2 }",
    );
    let ordinary = package(&module, DEPENDENCY);
    assert!(matches!(
        capture(&ordinary, &ordinary),
        Err(CaptureError::ExpansionProfile)
    ));
}
