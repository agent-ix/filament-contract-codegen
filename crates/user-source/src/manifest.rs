// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admit the Cargo inputs that can be used from a private library snapshot.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::File,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

use toml::{Table, Value};

use crate::{SnapshotCode, SnapshotError};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MANIFEST: &str = "Cargo.toml";

#[derive(Debug)]
pub(crate) struct LibraryPackage {
    pub(crate) name: String,
    pub(crate) edition: String,
}

pub(crate) fn package_directory(manifest: &Path) -> Result<PathBuf, SnapshotError> {
    let wrong_path = || {
        SnapshotError::new(
            SnapshotCode::Manifest,
            manifest,
            "expected a path to Cargo.toml",
        )
    };
    if manifest.file_name() != Some(OsStr::new(MANIFEST)) {
        return Err(wrong_path());
    }
    let parent = manifest.parent().ok_or_else(wrong_path)?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    parent
        .canonicalize()
        .map_err(|error| wrong_path().with_source(error))
}

pub(crate) fn read(root: &Path) -> Result<LibraryPackage, SnapshotError> {
    let path = root.join(MANIFEST);
    let manifest = parse(&path)?;
    let package = package_table(&manifest, &path)?;
    let manifest_error = || invalid_manifest(&path);
    let name = package
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        .ok_or_else(manifest_error)?;
    let edition = match package.get("edition") {
        None => "2015",
        Some(Value::String(edition))
            if matches!(edition.as_str(), "2015" | "2018" | "2021" | "2024") =>
        {
            edition
        }
        Some(_) => return Err(manifest_error()),
    };
    let result = LibraryPackage {
        name: name.to_owned(),
        edition: edition.to_owned(),
    };
    validate_library(root, &path, &manifest, package)?;
    validate_local_inputs(root, manifest)?;
    Ok(result)
}

fn invalid_manifest(path: &Path) -> SnapshotError {
    SnapshotError::new(
        SnapshotCode::Manifest,
        path,
        "expected a valid Cargo package manifest",
    )
}

fn parse(path: &Path) -> Result<Table, SnapshotError> {
    let mut contents = String::new();
    File::open(path)
        .and_then(|file| {
            file.take(MAX_MANIFEST_BYTES + 1)
                .read_to_string(&mut contents)
        })
        .map_err(|error| invalid_manifest(path).with_source(error))?;
    if contents.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(SnapshotError::new(
            SnapshotCode::Limit,
            path,
            "manifest exceeds 1 MiB",
        ));
    }
    contents.parse().map_err(|error| {
        invalid_manifest(path).with_source(io::Error::new(io::ErrorKind::InvalidData, error))
    })
}

fn package_table<'a>(manifest: &'a Table, path: &Path) -> Result<&'a Table, SnapshotError> {
    let package = manifest
        .get("package")
        .and_then(Value::as_table)
        .ok_or_else(|| invalid_manifest(path))?;
    if package.contains_key("workspace")
        || package
            .values()
            .any(|field| field.get("workspace").and_then(Value::as_bool) == Some(true))
    {
        return Err(external(path, "package inherits workspace settings"));
    }
    Ok(package)
}

fn validate_library(
    root: &Path,
    path: &Path,
    manifest: &Table,
    package: &Table,
) -> Result<(), SnapshotError> {
    let unsupported = || {
        SnapshotError::new(
            SnapshotCode::LibraryTarget,
            path,
            "expected one Rust library usable as a dependency",
        )
    };
    let library_path = match manifest.get("lib") {
        Some(Value::Table(lib)) => {
            if lib.get("proc-macro").and_then(Value::as_bool) == Some(true) {
                return Err(unsupported());
            }
            if let Some(kinds) = lib.get("crate-type") {
                let kinds = kinds.as_array().ok_or_else(unsupported)?;
                if !kinds
                    .iter()
                    .any(|kind| matches!(kind.as_str(), Some("lib" | "rlib")))
                {
                    return Err(unsupported());
                }
            }
            match lib.get("path") {
                None => "src/lib.rs",
                Some(path) => path.as_str().ok_or_else(unsupported)?,
            }
        }
        None if package.get("autolib").and_then(Value::as_bool) != Some(false) => "src/lib.rs",
        None | Some(_) => return Err(unsupported()),
    };
    let relative = inside(Path::new(""), library_path)
        .ok_or_else(|| external(path, "library path lies outside the package"))?;
    if !root.join(relative).is_file() {
        return Err(unsupported());
    }
    Ok(())
}

fn validate_local_inputs(root: &Path, first: Table) -> Result<(), SnapshotError> {
    let mut visited = BTreeSet::from([PathBuf::new()]);
    let mut pending = vec![(PathBuf::new(), first)];
    while let Some((package_dir, manifest)) = pending.pop() {
        let path = root.join(&package_dir).join(MANIFEST);
        let package = package_table(&manifest, &path)?;
        if manifest.contains_key("patch") || manifest.contains_key("replace") {
            return Err(external(
                &path,
                "the isolated proof package cannot inherit dependency overrides",
            ));
        }
        if let Some(build) = package.get("build").and_then(Value::as_str) {
            if !inside(&package_dir, build).is_some_and(|file| root.join(file).is_file()) {
                return Err(external(
                    &path,
                    "build script is outside the copy or missing",
                ));
            }
        }
        if let Some(library) = manifest
            .get("lib")
            .and_then(|lib| lib.get("path"))
            .and_then(Value::as_str)
        {
            if !inside(&package_dir, library).is_some_and(|file| root.join(file).is_file()) {
                return Err(external(
                    &path,
                    "library path is outside the copy or missing",
                ));
            }
        }
        check_dependencies(&manifest, &package_dir, &path, |directory| {
            if visited.insert(directory.clone()) {
                let dependency = root.join(&directory).join(MANIFEST);
                if !dependency.is_file() {
                    return Err(external(
                        &path,
                        "local dependency manifest is missing from the copy",
                    ));
                }
                pending.push((directory, parse(&dependency)?));
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn check_dependencies(
    manifest: &Table,
    package_dir: &Path,
    path: &Path,
    mut visit: impl FnMut(PathBuf) -> Result<(), SnapshotError>,
) -> Result<(), SnapshotError> {
    let targets = manifest.get("target").and_then(Value::as_table);
    let sections = std::iter::once(manifest).chain(
        targets
            .into_iter()
            .flat_map(Table::values)
            .filter_map(Value::as_table),
    );
    for section in sections {
        for key in [
            "dependencies",
            "dev-dependencies",
            "build-dependencies",
            "dev_dependencies",
            "build_dependencies",
        ] {
            let Some(dependencies) = section.get(key).and_then(Value::as_table) else {
                continue;
            };
            for dependency in dependencies.values() {
                if dependency.get("workspace").and_then(Value::as_bool) == Some(true) {
                    return Err(external(path, "dependency inherits workspace settings"));
                }
                if let Some(local) = dependency.get("path") {
                    let local = local.as_str().ok_or_else(|| invalid_manifest(path))?;
                    let directory = inside(package_dir, local).ok_or_else(|| {
                        external(path, "local dependency path lies outside the copy")
                    })?;
                    visit(directory)?;
                }
            }
        }
    }
    Ok(())
}

fn inside(base: &Path, relative: &str) -> Option<PathBuf> {
    let mut result = base.to_owned();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(name) => result.push(name),
            Component::CurDir => {}
            Component::ParentDir if result.pop() => {}
            _ => return None,
        }
    }
    Some(result)
}

fn external(path: &Path, detail: &'static str) -> SnapshotError {
    SnapshotError::new(SnapshotCode::ExternalInput, path, detail)
}
