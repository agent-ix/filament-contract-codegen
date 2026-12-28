// SPDX-License-Identifier: AGPL-3.0-or-later

//! Follow the ordinary Rust module declarations on a link's path.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use syn::{Attribute, Ident, Item, UseTree, Visibility};

use super::{read_source, ResolveCode, ResolveError};

pub(super) struct LibrarySource {
    root: PathBuf,
    entry: PathBuf,
}

pub(super) struct SelectedModule {
    pub source: String,
    pub items: Vec<Item>,
}

pub(super) fn error(code: ResolveCode, element: impl Into<String>) -> ResolveError {
    ResolveError {
        code,
        element: element.into(),
        stop: None,
    }
}

impl LibrarySource {
    pub fn from_crate(directory: &Path) -> Result<Self, ResolveError> {
        let root = directory
            .canonicalize()
            .map_err(|_| error(ResolveCode::SourceRead, directory.display().to_string()))?;
        let manifest = root.join("Cargo.toml");
        let invalid = || error(ResolveCode::SourceRead, manifest.display().to_string());
        let path = source_inside(&root, &manifest, "Cargo.toml")?;
        let cargo = read_source(&path)
            .map_err(|code| error(code, manifest.display().to_string()))?
            .parse::<toml::Table>()
            .map_err(|_| invalid())?;
        let package = cargo
            .get("package")
            .and_then(toml::Value::as_table)
            .ok_or_else(invalid)?;
        let entry = match cargo.get("lib") {
            Some(lib) => match lib.as_table().ok_or_else(invalid)?.get("path") {
                Some(path) => root.join(path.as_str().ok_or_else(invalid)?),
                None => root.join("src/lib.rs"),
            },
            None if package.get("autolib").and_then(toml::Value::as_bool) != Some(false) => {
                root.join("src/lib.rs")
            }
            None => return Err(invalid()),
        };
        Ok(Self { root, entry })
    }

    /// The Verus entry previously accepted a standalone source file.
    pub fn from_verus(path: &Path) -> Result<Self, ResolveError> {
        let invalid = || error(ResolveCode::SourceRead, path.display().to_string());
        if !path.is_absolute() {
            return Err(invalid());
        }
        let root = path
            .parent()
            .ok_or_else(invalid)?
            .canonicalize()
            .map_err(|_| invalid())?;
        Ok(Self {
            root,
            entry: path.to_owned(),
        })
    }

    pub fn select(
        &self,
        modules: &[String],
        verus_profile: bool,
    ) -> Result<SelectedModule, ResolveError> {
        let entry = self.entry.display().to_string();
        let mut selected = self.read(&self.entry, &entry)?;
        let mut directory = self
            .entry
            .parent()
            .ok_or_else(|| error(ResolveCode::SourceRead, &entry))?
            .to_owned();
        for (index, name) in modules.iter().enumerate() {
            let qualified = modules[..=index].join("::");
            let module = unique_module(&selected.items, name, &qualified)?;
            if !verus_profile {
                require_public(&module.vis, &qualified)?;
            }
            if let Some((_, children)) = &module.content {
                selected.items = children.clone();
                directory.push(module_file_name(name));
                continue;
            }
            if verus_profile {
                return Err(error(ResolveCode::OutOfLineVerusModule, qualified));
            }

            let file_name = module_file_name(name);
            let flat = directory.join(format!("{file_name}.rs"));
            directory.push(file_name);
            let nested = directory.join("mod.rs");
            let path = match (exists(&flat, &qualified)?, exists(&nested, &qualified)?) {
                (true, false) => flat,
                (false, true) => nested,
                (false, false) => return Err(error(ResolveCode::MissingModuleFile, qualified)),
                (true, true) => return Err(error(ResolveCode::AmbiguousModuleFile, qualified)),
            };
            selected = self.read(&path, &qualified)?;
        }
        Ok(selected)
    }

    fn read(&self, path: &Path, element: &str) -> Result<SelectedModule, ResolveError> {
        let path = source_inside(&self.root, path, element)?;
        let source = read_source(&path).map_err(|code| error(code, element))?;
        let parsed =
            syn::parse_file(&source).map_err(|_| error(ResolveCode::SourceRead, element))?;
        linked_attributes(&parsed.attrs, element)?;
        Ok(SelectedModule {
            source,
            items: parsed.items,
        })
    }
}

pub(super) fn select_expanded(
    expanded: &str,
    modules: &[String],
) -> Result<SelectedModule, ResolveError> {
    let parsed = syn::parse_file(expanded)
        .map_err(|_| error(ResolveCode::SourceRead, "compiler expansion"))?;
    let mut items = parsed.items;
    for (index, name) in modules.iter().enumerate() {
        let qualified = modules[..=index].join("::");
        let module = unique_module(&items, name, &qualified)?;
        require_public(&module.vis, &qualified)?;
        let Some((_, children)) = &module.content else {
            return Err(error(ResolveCode::MissingModuleFile, qualified));
        };
        items = children.clone();
    }
    Ok(SelectedModule {
        source: expanded.to_owned(),
        items,
    })
}

fn unique_module<'a>(
    items: &'a [Item],
    name: &str,
    qualified: &str,
) -> Result<&'a syn::ItemMod, ResolveError> {
    let mut declaration = None;
    for module in items.iter().filter_map(|item| match item {
        Item::Mod(module) if module.ident == name => Some(module),
        _ => None,
    }) {
        linked_attributes(&module.attrs, qualified)?;
        if declaration.replace(module).is_some() {
            return Err(error(ResolveCode::InvalidReceiver, qualified));
        }
    }
    declaration.ok_or_else(|| unresolved(items, name, qualified))
}

fn source_inside(root: &Path, path: &Path, element: &str) -> Result<PathBuf, ResolveError> {
    let path = path
        .canonicalize()
        .map_err(|_| error(ResolveCode::SourceRead, element))?;
    if !path.starts_with(root) {
        return Err(error(ResolveCode::SourceOutsideCrate, element));
    }
    if !path.is_file() {
        return Err(error(ResolveCode::SourceRead, element));
    }
    Ok(path)
}

fn exists(path: &Path, element: &str) -> Result<bool, ResolveError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(error(ResolveCode::SourceRead, element)),
    }
}

fn module_file_name(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

pub(super) fn linked_attributes(attrs: &[Attribute], element: &str) -> Result<(), ResolveError> {
    if attrs.iter().any(|attr| attr.path().is_ident("path")) {
        return Err(error(ResolveCode::PathAttribute, element));
    }
    if attrs
        .iter()
        .any(|attr| attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr"))
    {
        return Err(error(ResolveCode::ConditionalDeclaration, element));
    }
    Ok(())
}

pub(super) fn require_public(visibility: &Visibility, element: &str) -> Result<(), ResolveError> {
    if !matches!(visibility, Visibility::Public(_)) {
        return Err(error(ResolveCode::Inaccessible, element));
    }
    Ok(())
}

pub(super) fn unresolved(items: &[Item], name: &str, element: &str) -> ResolveError {
    let code = if items.iter().any(|item| matches!(item, Item::Use(item) if matches!(item.vis, Visibility::Public(_)) && import_may_supply(Some(items), item, name))) {
        ResolveCode::Reexport
    } else {
        ResolveCode::InvalidReceiver
    };
    error(code, element)
}

/// Test the name that appears in a selected ABI type. Globs in an ancestor module
/// are outside this lexical scope. For a local inline glob, only the already parsed
/// declarations can supply names. A glob whose target would require another file
/// or external crate cannot establish that an unqualified ABI name is unshadowed.
pub(super) fn can_shadow_type(items: &[Item], name: &Ident) -> bool {
    let name = name.to_string();
    items.iter().any(|item| {
        declares_type(item, &name).is_some()
            || matches!(item, Item::Use(item) if import_may_supply(Some(items), item, &name))
            || matches!(item, Item::Macro(item) if item.ident.is_none())
    })
}

fn declares_type<'a>(item: &'a Item, name: &str) -> Option<&'a Visibility> {
    let (ident, visibility) = match item {
        Item::Type(item) => (&item.ident, &item.vis),
        Item::Struct(item) => (&item.ident, &item.vis),
        Item::Enum(item) => (&item.ident, &item.vis),
        Item::Union(item) => (&item.ident, &item.vis),
        Item::Mod(item) => (&item.ident, &item.vis),
        Item::Trait(item) => (&item.ident, &item.vis),
        Item::TraitAlias(item) => (&item.ident, &item.vis),
        Item::ExternCrate(item) => (
            item.rename.as_ref().map_or(&item.ident, |(_, alias)| alias),
            &item.vis,
        ),
        _ => return None,
    };
    (module_file_name(&ident.to_string()) == module_file_name(name)).then_some(visibility)
}

fn import_may_supply(scope: Option<&[Item]>, item: &syn::ItemUse, name: &str) -> bool {
    let scope = scope.filter(|_| item.leading_colon.is_none());
    use_can_supply(scope, &item.tree, &mut Vec::new(), name)
}

fn use_can_supply<'a>(
    scope: Option<&[Item]>,
    tree: &'a UseTree,
    path: &mut Vec<&'a Ident>,
    name: &str,
) -> bool {
    match tree {
        UseTree::Path(item) => {
            path.push(&item.ident);
            let matches = use_can_supply(scope, &item.tree, path, name);
            path.pop();
            matches
        }
        UseTree::Name(item) if item.ident == "self" => {
            path.last().is_some_and(|ident| *ident == name)
        }
        UseTree::Name(item) => module_file_name(&item.ident.to_string()) == module_file_name(name),
        UseTree::Rename(item) => {
            module_file_name(&item.rename.to_string()) == module_file_name(name)
        }
        UseTree::Glob(_) => scope.is_none_or(|scope| inline_glob_may_supply(scope, path, name)),
        UseTree::Group(group) => group
            .items
            .iter()
            .any(|branch| use_can_supply(scope, branch, path, name)),
    }
}

fn inline_glob_may_supply(mut scope: &[Item], mut path: &[&Ident], name: &str) -> bool {
    if let [head, tail @ ..] = path {
        if *head == "self" {
            path = tail;
        }
    }
    if path.is_empty() {
        return true;
    }
    for segment in path {
        let mut candidates = scope.iter().filter_map(|item| match item {
            Item::Mod(module) if &module.ident == *segment => Some(module),
            _ => None,
        });
        let Some(module) = candidates.next() else {
            return true;
        };
        if candidates.next().is_some()
            || linked_attributes(&module.attrs, &module.ident.to_string()).is_err()
        {
            return true;
        }
        let Some((_, children)) = &module.content else {
            return true;
        };
        scope = children;
    }
    scope.iter().any(|item| {
        declares_type(item, name).is_some_and(|visibility| !matches!(visibility, Visibility::Inherited))
            // Secondary globs may refer outside this scope. Do not recurse.
            || matches!(item, Item::Use(item) if !matches!(item.vis, Visibility::Inherited) && import_may_supply(None, item, name))
            || matches!(item, Item::Macro(item) if item.ident.is_none())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    fn crate_files(root_source: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::create_dir(path.join("src")).unwrap();
        fs::write(
            path.join("Cargo.toml"),
            "[package]\nname = 'linked-test'\nversion = '0.0.0'\n",
        )
        .unwrap();
        fs::write(path.join("src/lib.rs"), root_source).unwrap();
        for (name, source) in files {
            let path = path.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        }
        root
    }

    fn select(root: &Path, path: &[&str]) -> Result<SelectedModule, ResolveError> {
        LibrarySource::from_crate(root)?.select(
            &path
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>(),
            false,
        )
    }

    fn assert_refusal(root: &Path, path: &[&str], code: ResolveCode, element: &str) {
        assert_eq!(select(root, path).err().unwrap(), error(code, element));
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn reads_flat_and_mod_files_without_opening_unlinked_files() {
        let root = crate_files(
            "pub mod flat; pub mod nested; #[cfg(test)] mod missing; mod broken;",
            &[
                ("src/flat.rs", "pub struct Flat;"),
                ("src/nested/mod.rs", "pub struct Nested;"),
                ("src/broken.rs", "not even Rust"),
            ],
        );
        assert!(select(root.path(), &["flat"])
            .unwrap()
            .source
            .contains("struct Flat"));
        assert!(select(root.path(), &["nested"])
            .unwrap()
            .source
            .contains("struct Nested"));
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn a_direct_module_takes_precedence_over_an_unrelated_public_glob() {
        let root = crate_files(
            "mod other { pub mod spare {} } pub use other::*; pub mod account;",
            &[("src/account.rs", "pub struct Account;")],
        );
        let selected = select(root.path(), &["account"]).unwrap();
        assert!(selected.source.contains("struct Account"));
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn names_a_module_available_only_through_a_public_glob() {
        let root = crate_files(
            "mod other { pub mod account { pub struct Account; } } pub use other::*;",
            &[],
        );
        assert_refusal(root.path(), &["account"], ResolveCode::Reexport, "account");
        assert_refusal(
            root.path(),
            &["missing"],
            ResolveCode::InvalidReceiver,
            "missing",
        );
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn nested_modules_use_the_crate_root_and_named_module_directories() {
        let root = crate_files(
            "unselected",
            &[
                ("library/root.rs", "pub mod outer;"),
                ("library/outer.rs", "pub mod inline { pub mod child; }"),
                ("library/outer/inline/child/mod.rs", "pub struct Model;"),
            ],
        );
        fs::write(
            root.path().join("Cargo.toml"),
            "[package]\nname = 'layout'\nversion = '0.0.0'\n[lib]\npath = 'library/root.rs'\n",
        )
        .unwrap();
        assert!(select(root.path(), &["outer", "inline", "child"])
            .unwrap()
            .source
            .contains("struct Model"));
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn follows_two_out_of_line_module_declarations() {
        let root = crate_files(
            "pub mod outer;",
            &[
                ("src/outer/mod.rs", "pub mod child;"),
                ("src/outer/child.rs", "pub struct Model;"),
            ],
        );
        assert!(select(root.path(), &["outer", "child"])
            .unwrap()
            .source
            .contains("struct Model"));
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn names_the_missing_and_ambiguous_module() {
        let root = crate_files(
            "pub mod missing; pub mod both;",
            &[("src/both.rs", ""), ("src/both/mod.rs", "")],
        );
        assert_refusal(
            root.path(),
            &["missing"],
            ResolveCode::MissingModuleFile,
            "missing",
        );
        assert_refusal(
            root.path(),
            &["both"],
            ResolveCode::AmbiguousModuleFile,
            "both",
        );
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn names_path_override_and_conditional_declarations() {
        let root = crate_files(
            r#"#[path = "unused.rs"] pub mod alternate; #[cfg(test)] pub mod test; #[cfg_attr(test, doc = "x")] pub mod attributed {}"#,
            &[],
        );
        assert_refusal(
            root.path(),
            &["alternate"],
            ResolveCode::PathAttribute,
            "alternate",
        );
        assert_refusal(
            root.path(),
            &["test"],
            ResolveCode::ConditionalDeclaration,
            "test",
        );
        assert_refusal(
            root.path(),
            &["attributed"],
            ResolveCode::ConditionalDeclaration,
            "attributed",
        );
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn names_reexports_and_private_modules() {
        let root = crate_files(
            "pub use inner::{self as alias, Model}; mod inner { pub struct Model; }",
            &[],
        );
        assert_refusal(root.path(), &["alias"], ResolveCode::Reexport, "alias");
        assert_refusal(root.path(), &["inner"], ResolveCode::Inaccessible, "inner");
        let model = select(root.path(), &[]).unwrap();
        assert_eq!(
            unresolved(&model.items, "Model", "Model"),
            error(ResolveCode::Reexport, "Model")
        );
    }

    #[cfg(unix)]
    #[trace("FR-015-AC-174")]
    #[test]
    fn names_a_module_whose_symlink_escapes_the_crate() {
        let root = crate_files("pub mod escape;", &[]);
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("src/escape.rs")).unwrap();
        assert_refusal(
            root.path(),
            &["escape"],
            ResolveCode::SourceOutsideCrate,
            "escape",
        );
    }

    #[trace("FR-015-AC-174")]
    #[test]
    fn verus_names_an_out_of_line_module_on_its_linked_path() {
        let root = crate_files(
            "mod outer { mod live; }",
            &[("src/outer/live.rs", "pub struct Model;")],
        );
        let library = LibrarySource::from_verus(&root.path().join("src/lib.rs")).unwrap();
        let path = ["outer".to_owned(), "live".to_owned()];
        assert_eq!(
            library.select(&path, true).err().unwrap(),
            error(ResolveCode::OutOfLineVerusModule, "outer::live")
        );
    }
}
