//! Workspace-wide regression guard for Codegen-owned FSL E9 entry calls.

use std::{collections::BTreeSet, fs, path::Path, path::PathBuf};

use ix_trace_rs::trace;
use syn::{
    visit::{self, Visit},
    Attribute, Expr, ExprCall, Item, ItemFn, ItemImpl, ItemMod, UseTree,
};

const E9_ENTRIES: &[&str] = &[
    "replay",
    "replay_frame",
    "replay_state_clause",
    "derive_state_clause_witness",
];

#[derive(Debug)]
struct E9Call {
    file: String,
    item: String,
    entry: String,
    test_gated: bool,
}

fn test_gate(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        if !attribute.path().is_ident("cfg") {
            return false;
        }
        matches!(&attribute.meta, syn::Meta::List(list)
        if {
            let cfg = list.tokens.to_string();
            cfg.contains("test") || cfg.contains("test-support")
        })
    })
}

fn import_names(tree: &UseTree, prefix: &mut Vec<String>, imported: &mut BTreeSet<String>) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            import_names(&path.tree, prefix, imported);
            prefix.pop();
        }
        UseTree::Name(name) => {
            let name = name.ident.to_string();
            if prefix.first().is_some_and(|part| part == "fsl_replay")
                && E9_ENTRIES.contains(&name.as_str())
            {
                imported.insert(name);
            }
        }
        UseTree::Rename(rename) => {
            let original = rename.ident.to_string();
            if prefix.first().is_some_and(|part| part == "fsl_replay")
                && E9_ENTRIES.contains(&original.as_str())
            {
                imported.insert(rename.rename.to_string());
            }
        }
        UseTree::Group(group) => {
            for item in &group.items {
                import_names(item, prefix, imported);
            }
        }
        UseTree::Glob(_) => {}
    }
}

struct Calls<'a> {
    file: &'a str,
    imported: BTreeSet<String>,
    test_gated: bool,
    item: String,
    calls: Vec<E9Call>,
}

impl<'ast> Visit<'ast> for Calls<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        if !matches!(item, Item::Use(_)) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        let previous = self.test_gated;
        let previous_imported = self.imported.clone();
        self.test_gated |= test_gate(&module.attrs);
        if let Some((_, items)) = &module.content {
            for item in items {
                if let Item::Use(item_use) = item {
                    import_names(&item_use.tree, &mut Vec::new(), &mut self.imported);
                }
            }
            for item in items {
                self.visit_item(item);
            }
        }
        self.test_gated = previous;
        self.imported = previous_imported;
    }

    fn visit_item_fn(&mut self, function: &'ast ItemFn) {
        let previous_gate = self.test_gated;
        let previous_item = std::mem::replace(&mut self.item, function.sig.ident.to_string());
        self.test_gated |= test_gate(&function.attrs);
        visit::visit_item_fn(self, function);
        self.test_gated = previous_gate;
        self.item = previous_item;
    }

    fn visit_item_impl(&mut self, implementation: &'ast ItemImpl) {
        let previous_gate = self.test_gated;
        self.test_gated |= test_gate(&implementation.attrs);
        for item in &implementation.items {
            if let syn::ImplItem::Fn(function) = item {
                self.visit_impl_item_fn(function);
            } else {
                self.visit_impl_item(item);
            }
        }
        self.test_gated = previous_gate;
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        let previous_gate = self.test_gated;
        let previous_item = std::mem::replace(&mut self.item, function.sig.ident.to_string());
        self.test_gated |= test_gate(&function.attrs);
        visit::visit_impl_item_fn(self, function);
        self.test_gated = previous_gate;
        self.item = previous_item;
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(function) = call.func.as_ref() {
            let segments = function
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>();
            if let Some(entry) = segments.last() {
                let qualified = segments.first().is_some_and(|part| part == "fsl_replay");
                if E9_ENTRIES.contains(&entry.as_str())
                    && (qualified || (segments.len() == 1 && self.imported.contains(entry)))
                {
                    self.calls.push(E9Call {
                        file: self.file.to_owned(),
                        item: self.item.clone(),
                        entry: entry.clone(),
                        test_gated: self.test_gated,
                    });
                }
            }
        }
        visit::visit_expr_call(self, call);
    }
}

fn scan_source(source: &str, file: &str) -> Vec<E9Call> {
    let parsed = syn::parse_file(source).unwrap_or_else(|error| panic!("parse {file}: {error}"));
    let mut imported = BTreeSet::new();
    for item in &parsed.items {
        if let Item::Use(item_use) = item {
            import_names(&item_use.tree, &mut Vec::new(), &mut imported);
        }
    }
    let mut calls = Calls {
        file,
        imported,
        test_gated: false,
        item: "<module>".to_owned(),
        calls: Vec::new(),
    };
    calls.visit_file(&parsed);
    calls.calls
}

fn collect_source_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("read Rust source root") {
        let path = entry.expect("source directory entry").path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|name| matches!(name.to_str(), Some("tests" | "benches" | "target")))
            {
                continue;
            }
            collect_source_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs")
            && path.file_name().is_some_and(|name| {
                name != "tests.rs" && !name.to_string_lossy().ends_with("_tests.rs")
            })
        {
            files.push(path);
        }
    }
}

fn workspace_calls(workspace: &Path) -> Vec<E9Call> {
    let mut files = Vec::new();
    for source_root in [
        workspace.join("src"),
        workspace.join("crates"),
        workspace.join("process-runner/src"),
    ] {
        if source_root.is_dir() {
            collect_source_files(&source_root, &mut files);
        }
    }
    files.sort();
    files
        .into_iter()
        .flat_map(|path| {
            let source = fs::read_to_string(&path).expect("read Rust source");
            scan_source(&source, &path.display().to_string())
        })
        .collect()
}

fn violations(calls: &[E9Call]) -> Vec<String> {
    calls
        .iter()
        .filter(|call| !call.test_gated)
        .map(|call| {
            format!(
                "{}::{} calls {} without a cfg on an enclosing item",
                call.file, call.item, call.entry
            )
        })
        .collect()
}

#[test]
#[trace("FR-024-AC-79", "FR-015-AC-33", "FR-024-AC-11")]
fn every_shipped_e9_call_is_cfg_gated_and_the_guard_rejects_regressions() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("replay crate is inside the workspace");
    let calls = workspace_calls(workspace);
    assert!(!calls.is_empty(), "enumerate actual shipped E9 calls");
    let escaped = violations(&calls);
    assert!(
        escaped.is_empty(),
        "shipped E9 calls escaped cfg: {escaped:#?}"
    );

    let added_production_call = scan_source(
        "fn new_route() { fsl_replay::replay_frame(request, packages, envelope, limits); }",
        "<added-production-call>",
    );
    assert!(!violations(&added_production_call).is_empty());

    let correctly_gated_impl = scan_source(
        "#[cfg(feature = \"test-support\")] impl Adapter { fn route(&self) { fsl_replay::replay(request); } }",
        "<enclosing-impl-cfg>",
    );
    assert!(violations(&correctly_gated_impl).is_empty());

    let misplaced_cfg = scan_source(
        "#[cfg(any(test, feature = \"test-support\"))] fn neighbor() {} fn route() { fsl_replay::replay(request); }",
        "<misplaced-cfg>",
    );
    assert!(!violations(&misplaced_cfg).is_empty());
}
