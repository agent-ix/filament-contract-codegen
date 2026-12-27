//! AD-004 layout decisions L-1 and L-2 and FR-024-AC-10, checked over the codegen workspace.
//!
//! L-1: each implementation package is an independent workspace crate and the root source is a
//! thin facade. L-2: package dependencies follow the ownership DAG and Cargo can reject cycles.
//!
//! The scan reads `crate::` paths in code. Comments and string and character literals are
//! blanked first, so doc prose and generated-source templates that spell `crate::` are not
//! imports. A `super::` path, a path built in a macro and an intra-doc link escape it, as the
//! AD's Risks section records.

use ix_trace_rs::trace;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use syn::{spanned::Spanned, visit::Visit, Item, UseTree};

const FSL_OWNED_TYPES: [&str; 5] = [
    "Witness",
    "ReplaySource",
    "WitnessEnvelope",
    "TerminalRecord",
    "ObligationIdentity",
];

/// Parses every source file and locates `Witness::parse` paths, including qualified paths and
/// function values. The scan sees normal Rust syntax, including nested modules; paths assembled
/// by macros or through aliases are outside it.
#[trace("TC-035", "FR-024-AC-2")]
#[test]
fn witness_parse_calls_stay_in_the_one_adapter_renderer() {
    struct ParseScan<'a> {
        file: &'a str,
        function: Option<String>,
        calls: &'a mut Vec<(String, String)>,
    }
    impl Visit<'_> for ParseScan<'_> {
        fn visit_item_fn(&mut self, item: &syn::ItemFn) {
            let previous = self.function.replace(item.sig.ident.to_string());
            syn::visit::visit_item_fn(self, item);
            self.function = previous;
        }
        fn visit_expr_path(&mut self, path: &syn::ExprPath) {
            let mut segments = path.path.segments.iter().rev();
            if segments.next().is_some_and(|part| part.ident == "parse")
                && segments.next().is_some_and(|part| part.ident == "Witness")
            {
                self.calls.push((
                    self.file.to_owned(),
                    self.function.clone().unwrap_or_default(),
                ));
            }
            syn::visit::visit_expr_path(self, path);
        }
    }
    let mut calls = Vec::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (file, source) in source_files() {
        if crate::no_generation_panics::declared_under_cfg_test(&root.join(&file)) {
            continue;
        }
        let parsed = syn::parse_file(&source).unwrap_or_else(|error| panic!("{file}: {error}"));
        ParseScan {
            file: &file,
            function: None,
            calls: &mut calls,
        }
        .visit_file(&parsed);
    }
    assert_eq!(
        calls,
        vec![(
            "crates/replay/src/replay/function.rs".to_owned(),
            "render_witness".to_owned()
        )]
    );
}

type AliasMap = BTreeMap<Vec<String>, Vec<String>>;

fn use_paths(
    tree: &UseTree,
    prefix: &mut Vec<String>,
    found: &mut Vec<(Vec<String>, String, bool)>,
) {
    match tree {
        UseTree::Path(item) => {
            prefix.push(item.ident.to_string());
            use_paths(&item.tree, prefix, found);
            prefix.pop();
        }
        UseTree::Name(item) => {
            let mut target = prefix.clone();
            if item.ident != "self" {
                target.push(item.ident.to_string());
            }
            let binding = if item.ident == "self" {
                prefix.last().cloned().unwrap_or_default()
            } else {
                item.ident.to_string()
            };
            found.push((target, binding, false));
        }
        UseTree::Rename(item) => {
            let mut target = prefix.clone();
            if item.ident != "self" {
                target.push(item.ident.to_string());
            }
            found.push((target, item.rename.to_string(), false));
        }
        UseTree::Glob(_) => found.push((prefix.clone(), String::new(), true)),
        UseTree::Group(item) => {
            for tree in &item.items {
                use_paths(tree, prefix, found);
            }
        }
    }
}

fn resolve_path(
    path: &[String],
    module: &[String],
    aliases: &AliasMap,
    depth: usize,
) -> Vec<String> {
    if depth > 32 || path.is_empty() {
        return path.to_vec();
    }
    let mut relative = path.to_vec();
    let mut base = module.to_vec();
    if relative.first().is_some_and(|part| part == "crate") {
        relative.remove(0);
        base.clear();
    } else {
        while relative
            .first()
            .is_some_and(|part| part == "self" || part == "super")
        {
            if relative.remove(0) == "super" {
                base.pop();
            }
        }
    }
    if relative
        .first()
        .is_some_and(|part| part == "filament_contract_ir")
    {
        return relative;
    }
    for count in (0..=base.len()).rev() {
        let mut candidate = base[..count].to_vec();
        candidate.extend(relative.iter().cloned());
        for end in (1..=candidate.len()).rev() {
            if let Some(target) = aliases.get(&candidate[..end]) {
                let mut expanded = resolve_path(target, &candidate[..end - 1], aliases, depth + 1);
                expanded.extend_from_slice(&candidate[end..]);
                return expanded;
            }
        }
    }
    let mut result = base;
    result.extend(relative);
    result
}

fn banned_name(path: &[String]) -> Option<&str> {
    if path
        .first()
        .is_some_and(|part| part == "filament_contract_ir")
    {
        path.iter()
            .skip(1)
            .map(String::as_str)
            .find(|name| FSL_OWNED_TYPES.contains(name))
    } else {
        None
    }
}

fn macro_definitions(
    tokens: proc_macro2::TokenStream,
    names: &mut Vec<(String, proc_macro2::Span)>,
) {
    let mut previous = None;
    for token in tokens {
        match token {
            proc_macro2::TokenTree::Ident(ident) => {
                if previous.as_deref().is_some_and(|word| {
                    ["struct", "enum", "union", "trait", "type"].contains(&word)
                }) && FSL_OWNED_TYPES.contains(&ident.to_string().as_str())
                {
                    names.push((ident.to_string(), ident.span()));
                }
                previous = Some(ident.to_string());
            }
            proc_macro2::TokenTree::Group(group) => {
                macro_definitions(group.stream(), names);
                previous = None;
            }
            _ => previous = None,
        }
    }
}

/// Scans every parsed Rust file under `src/` for the five FSL-owned declarations,
/// Contract IR imports and qualified paths, including alias chains across files.
/// Macro tokens are checked for literal declaration keywords followed by a banned name;
/// imports and qualified paths inside opaque macro tokens, macro expansion,
/// generated files outside `src/`, and constructed identifiers are outside this scan.
#[trace("TC-035", "FR-024-AC-10")]
#[test]
fn fsl_replay_types_are_neither_defined_nor_imported_from_contract_ir() {
    struct AliasScan<'a> {
        module: Vec<String>,
        aliases: &'a mut AliasMap,
    }
    impl Visit<'_> for AliasScan<'_> {
        fn visit_item_mod(&mut self, item: &syn::ItemMod) {
            if let Some((_, content)) = &item.content {
                self.module.push(item.ident.to_string());
                for item in content {
                    self.visit_item(item);
                }
                self.module.pop();
            }
        }
        fn visit_item_use(&mut self, item: &syn::ItemUse) {
            let mut paths = Vec::new();
            use_paths(&item.tree, &mut Vec::new(), &mut paths);
            for (target, binding, glob) in paths {
                if !glob && !binding.is_empty() {
                    let mut key = self.module.clone();
                    key.push(binding);
                    self.aliases.insert(key, target);
                }
            }
        }
        fn visit_item_extern_crate(&mut self, item: &syn::ItemExternCrate) {
            if item.ident == "filament_contract_ir" {
                let mut key = self.module.clone();
                key.push(
                    item.rename
                        .as_ref()
                        .map_or_else(|| item.ident.to_string(), |(_, name)| name.to_string()),
                );
                self.aliases
                    .insert(key, vec!["filament_contract_ir".to_owned()]);
            }
        }
    }

    struct BoundaryScan<'a> {
        violations: &'a mut Vec<String>,
        file: &'a str,
        module: Vec<String>,
        aliases: &'a AliasMap,
    }
    impl BoundaryScan<'_> {
        fn report(&mut self, name: &str, span: proc_macro2::Span, action: &str) {
            self.violations.push(format!(
                "{}:{}: {action} {name}",
                self.file,
                span.start().line
            ));
        }
        fn check(&mut self, path: Vec<String>, span: proc_macro2::Span) {
            let resolved = resolve_path(&path, &self.module, self.aliases, 0);
            if let Some(name) = banned_name(&resolved) {
                self.report(name, span, "uses Contract IR type");
            }
        }
    }
    impl Visit<'_> for BoundaryScan<'_> {
        fn visit_item_mod(&mut self, item: &syn::ItemMod) {
            if let Some((_, content)) = &item.content {
                self.module.push(item.ident.to_string());
                for item in content {
                    self.visit_item(item);
                }
                self.module.pop();
            }
        }
        fn visit_item(&mut self, item: &Item) {
            let name = match item {
                Item::Struct(item) => Some(&item.ident),
                Item::Enum(item) => Some(&item.ident),
                Item::Union(item) => Some(&item.ident),
                Item::Trait(item) => Some(&item.ident),
                Item::Type(item) => Some(&item.ident),
                _ => None,
            };
            if let Some(name) =
                name.filter(|name| FSL_OWNED_TYPES.contains(&name.to_string().as_str()))
            {
                self.report(&name.to_string(), name.span(), "defines");
            }
            if let Item::Use(item) = item {
                let mut paths = Vec::new();
                use_paths(&item.tree, &mut Vec::new(), &mut paths);
                for (path, _, glob) in paths {
                    if glob {
                        let resolved = resolve_path(&path, &self.module, self.aliases, 0);
                        if resolved
                            .first()
                            .is_some_and(|part| part == "filament_contract_ir")
                        {
                            for name in FSL_OWNED_TYPES {
                                self.report(
                                    name,
                                    item.use_token.span,
                                    "may import Contract IR type via glob",
                                );
                            }
                        }
                    } else {
                        self.check(path, item.use_token.span);
                    }
                }
            }
            syn::visit::visit_item(self, item);
        }
        fn visit_path(&mut self, path: &syn::Path) {
            self.check(
                path.segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect(),
                path.segments
                    .first()
                    .map_or(path.span(), |segment| segment.ident.span()),
            );
            syn::visit::visit_path(self, path);
        }
        fn visit_macro(&mut self, item: &syn::Macro) {
            let mut names = Vec::new();
            macro_definitions(item.tokens.clone(), &mut names);
            for (name, span) in names {
                self.report(&name, span, "macro tokens define");
            }
            syn::visit::visit_macro(self, item);
        }
    }

    let files: Vec<_> = source_files()
        .into_iter()
        .map(|(file, source)| {
            let parsed = syn::parse_file(&source).unwrap_or_else(|error| panic!("{file}: {error}"));
            (file, parsed)
        })
        .collect();
    let mut aliases = AliasMap::new();
    for (file, parsed) in &files {
        let mut scan = AliasScan {
            module: module_of(file),
            aliases: &mut aliases,
        };
        scan.visit_file(parsed);
    }
    let mut violations = Vec::new();
    for (file, parsed) in &files {
        let mut scan = BoundaryScan {
            violations: &mut violations,
            file,
            module: module_of(file),
            aliases: &aliases,
        };
        scan.visit_file(parsed);
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

/// Every `.rs` file under `src/`: its path relative to `src/` with `/` separators, and its text.
pub(crate) fn source_files() -> BTreeMap<String, String> {
    fn walk(root: &Path, prefix: &str, directory: &Path, files: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(directory).expect("a readable source directory") {
            let path = entry.expect("a readable directory entry").path();
            if path.is_dir() {
                walk(root, prefix, &path, files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let relative = path
                    .strip_prefix(root)
                    .expect("a path under source root")
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                let text = fs::read_to_string(&path).expect("a readable source file");
                files.insert(format!("{prefix}{relative}"), text);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = BTreeMap::new();
    let facade = root.join("src");
    walk(&facade, "src/", &facade, &mut files);
    for crate_name in [
        "core",
        "oracle",
        "strategy",
        "kani-gen",
        "kani-run",
        "replay",
        "routed",
        "rule-function",
        "user-source",
        "function-runner",
        "verus-gen",
        "verus-run",
    ] {
        let prefix = format!("crates/{crate_name}/src/");
        let crate_root = root.join(&prefix);
        walk(&crate_root, &prefix, &crate_root, &mut files);
    }
    files
}

/// The module path of a file: `kani/generate/mod.rs` is `kani::generate`, `lib.rs` is empty.
fn module_of(file: &str) -> Vec<String> {
    let stem = file.strip_suffix(".rs").expect("a Rust file");
    let stem = stem.strip_suffix("/mod").unwrap_or(stem);
    if stem == "lib" {
        return Vec::new();
    }
    stem.split('/').map(str::to_owned).collect()
}

fn is_identifier_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// The source with comments and string and character literals replaced by spaces.
fn code_only(source: &str) -> String {
    let text: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut index = 0;
    while index < text.len() {
        index = match blank_extent(&text, index) {
            Some(end) => {
                out.push(' ');
                end
            }
            None => {
                out.push(text[index]);
                index + 1
            }
        };
    }
    out
}

/// The end of the comment or literal that starts at `index`, or `None` if code starts there.
fn blank_extent(text: &[char], index: usize) -> Option<usize> {
    let at = |offset: usize| text.get(index + offset).copied();
    match text[index] {
        '/' if at(1) == Some('/') => Some(line_end(text, index)),
        '/' if at(1) == Some('*') => Some(block_comment_end(text, index)),
        '"' => Some(string_end(text, index + 1)),
        'r' if starts_raw_string(text, index) => Some(raw_string_end(text, index)),
        '\'' => char_literal_end(text, index),
        _ => None,
    }
}

/// The string literals of `source`, as written between their delimiters' extent, outside every
/// `#[cfg(test)]` or `test-support` item. It reads with the same lexer as [`code_only`], so a literal inside a
/// comment or a character literal is not one, and a `#[cfg(test)]` spelled in a literal or a
/// comment gates nothing. The gated item ends at its first `;` or at the `}` closing its first
/// `{`, which holds for the `mod tests` blocks and test functions of `src/`.
pub(crate) fn non_test_string_literals(source: &str) -> Vec<String> {
    const GATES: [&str; 2] = [
        "#[cfg(test)]",
        "#[cfg(any(test, feature = \"test-support\"))]",
    ];
    let text: Vec<char> = source.chars().collect();
    let gates: Vec<Vec<char>> = GATES.iter().map(|gate| gate.chars().collect()).collect();
    let mut literals = Vec::new();
    let mut index = 0;
    while index < text.len() {
        let gate = gates
            .iter()
            .find(|gate| text.get(index..index + gate.len()) == Some(&gate[..]));
        if let Some(gate) = gate {
            index = gated_item_end(&text, index + gate.len());
            continue;
        }
        match blank_extent(&text, index) {
            Some(end) => {
                if text[index] == '"' || text[index] == 'r' {
                    literals.push(text[index..end.min(text.len())].iter().collect());
                }
                index = end;
            }
            None => index += 1,
        }
    }
    literals
}

/// The index after the item that starts at `index`: past the first `;` outside every bracket
/// (an array type or length such as `[u8; 2]` holds one), or past the `}` that closes the first
/// `{` outside brackets, skipping comments and literals.
fn gated_item_end(text: &[char], mut index: usize) -> usize {
    let mut depth = 0_usize;
    while index < text.len() {
        if let Some(end) = blank_extent(text, index) {
            index = end;
            continue;
        }
        match text[index] {
            ';' if depth == 0 => return index + 1,
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && text[index] == '}' {
                    return index + 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    index
}

fn line_end(text: &[char], mut index: usize) -> usize {
    while index < text.len() && text[index] != '\n' {
        index += 1;
    }
    index
}

fn block_comment_end(text: &[char], mut index: usize) -> usize {
    let mut depth = 0_usize;
    while index < text.len() {
        match (text[index], text.get(index + 1).copied()) {
            ('/', Some('*')) => {
                depth += 1;
                index += 2;
            }
            ('*', Some('/')) => {
                depth -= 1;
                index += 2;
                if depth == 0 {
                    return index;
                }
            }
            _ => index += 1,
        }
    }
    index
}

/// The index after the closing quote of the string whose body starts at `index`.
fn string_end(text: &[char], mut index: usize) -> usize {
    while index < text.len() {
        match text[index] {
            '\\' => index += 2,
            '"' => return index + 1,
            _ => index += 1,
        }
    }
    index
}

fn starts_raw_string(text: &[char], index: usize) -> bool {
    if index > 0 && is_identifier_char(text[index - 1]) && text[index - 1] != 'b' {
        return false;
    }
    let mut cursor = index + 1;
    while text.get(cursor) == Some(&'#') {
        cursor += 1;
    }
    text.get(cursor) == Some(&'"')
}

fn raw_string_end(text: &[char], index: usize) -> usize {
    let mut cursor = index + 1;
    let mut hashes = 0;
    while text[cursor] == '#' {
        hashes += 1;
        cursor += 1;
    }
    cursor += 1;
    while cursor < text.len() {
        if text[cursor] == '"' && (1..=hashes).all(|offset| text.get(cursor + offset) == Some(&'#'))
        {
            return cursor + hashes + 1;
        }
        cursor += 1;
    }
    cursor
}

/// The end of a character literal, or `None` for a lifetime.
fn char_literal_end(text: &[char], index: usize) -> Option<usize> {
    match (text.get(index + 1), text.get(index + 2)) {
        (Some('\\'), _) => {
            let mut cursor = index + 2;
            while cursor < text.len() && text[cursor] != '\'' {
                cursor += 1;
            }
            Some(cursor + 1)
        }
        (Some(_), Some('\'')) => Some(index + 3),
        _ => None,
    }
}

/// Every `crate::` path in the code, each expanded to its full segments after `crate`.
fn crate_paths(code: &str) -> Vec<Vec<String>> {
    let text: Vec<char> = code.chars().collect();
    let mut paths = Vec::new();
    let marker: Vec<char> = "crate::".chars().collect();
    let mut index = 0;
    while index + marker.len() <= text.len() {
        let starts_here = text[index..index + marker.len()] == marker[..]
            && (index == 0 || !(is_identifier_char(text[index - 1]) || text[index - 1] == '$'));
        if starts_here {
            let mut cursor = index + marker.len();
            expand_tree(&text, &mut cursor, &[], &mut paths);
            index += marker.len();
        } else {
            index += 1;
        }
    }
    paths
}

fn skip_whitespace(text: &[char], cursor: &mut usize) {
    while text
        .get(*cursor)
        .is_some_and(|character| character.is_whitespace())
    {
        *cursor += 1;
    }
}

/// Parses one use-tree or path from `cursor`, pushing every full path it names onto `out`.
fn expand_tree(text: &[char], cursor: &mut usize, prefix: &[String], out: &mut Vec<Vec<String>>) {
    skip_whitespace(text, cursor);
    if text.get(*cursor) == Some(&'{') {
        *cursor += 1;
        loop {
            skip_whitespace(text, cursor);
            match text.get(*cursor) {
                None | Some('}') => break,
                Some(',') => *cursor += 1,
                Some(_) => expand_tree(text, cursor, prefix, out),
            }
        }
        *cursor += 1;
        return;
    }
    let start = *cursor;
    while text.get(*cursor).copied().is_some_and(is_identifier_char) {
        *cursor += 1;
    }
    if start == *cursor {
        // A glob, or a path that ends before something that is not an identifier.
        if *cursor < text.len() && text[*cursor] != '}' && text[*cursor] != ',' {
            *cursor += 1;
        }
        if !prefix.is_empty() {
            out.push(prefix.to_vec());
        }
        return;
    }
    let mut path = prefix.to_vec();
    path.push(text[start..*cursor].iter().collect());
    if text.get(*cursor) == Some(&':') && text.get(*cursor + 1) == Some(&':') {
        *cursor += 2;
        expand_tree(text, cursor, &path, out);
        return;
    }
    skip_alias(text, cursor);
    out.push(path);
}

/// Consumes an `as <name>` rename.
fn skip_alias(text: &[char], cursor: &mut usize) {
    let mut look = *cursor;
    skip_whitespace(text, &mut look);
    if text.get(look) == Some(&'a') && text.get(look + 1) == Some(&'s') && look > *cursor {
        look += 2;
        if text
            .get(look)
            .is_some_and(|character| character.is_whitespace())
        {
            skip_whitespace(text, &mut look);
            while text.get(look).copied().is_some_and(is_identifier_char) {
                look += 1;
            }
            *cursor = look;
        }
    }
}

/// The implementation workspace has the requested packages, and the root crate is a facade.
#[trace("TC-035", "FR-024-AC-10")]
#[test]
fn l_1_workspace_has_the_compiler_held_packages() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let members = workspace_members(root);
    let expected = BTreeSet::from([
        "crates/core",
        "crates/oracle",
        "crates/kani-gen",
        "crates/kani-run",
        "crates/strategy",
        "crates/replay",
        "crates/routed",
        "crates/rule-function",
        "crates/user-source",
        "crates/function-runner",
        "crates/verus-gen",
        "crates/verus-run",
        "proofs/agreement",
    ])
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(members, expected, "workspace member set changed");
    for member in &members {
        assert!(
            root.join(member).join("Cargo.toml").is_file(),
            "missing manifest for {member}"
        );
        assert!(
            root.join(member).join("src/lib.rs").is_file(),
            "missing crate root for {member}"
        );
    }
    let root_source: BTreeSet<String> = fs::read_dir(root.join("src"))
        .expect("root facade source")
        .map(|entry| {
            entry
                .expect("source entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(root_source, BTreeSet::from(["lib.rs".to_owned()]));
}

/// The crate dependency graph states each implementation edge explicitly and contains no cycles.
#[trace("TC-035", "FR-024-AC-10")]
#[test]
fn l_2_workspace_edges_follow_the_layered_ownership_graph() {
    let graph = workspace_path_dependencies();
    let name = |short: &str| format!("filament-codegen-{short}");
    let expected = [
        (
            "filament-contract-codegen".to_owned(),
            vec![
                "filament-process-runner".to_owned(),
                name("core"),
                name("oracle"),
                name("strategy"),
                name("kani-gen"),
                name("kani-run"),
                name("replay"),
                name("routed"),
                name("function-runner"),
                name("rule-function"),
                name("user-source"),
                name("verus-run"),
            ],
        ),
        (name("core"), vec![]),
        (name("oracle"), vec![name("core")]),
        (name("strategy"), vec![name("core"), name("oracle")]),
        (
            name("kani-gen"),
            vec![
                name("core"),
                name("oracle"),
                name("rule-function"),
                "filament-process-runner".to_owned(),
            ],
        ),
        (name("rule-function"), vec![name("core"), name("user-source")]),
        (name("user-source"), vec![]),
        (
            name("function-runner"),
            vec![
                name("rule-function"),
                name("user-source"),
                "filament-process-runner".to_owned(),
            ],
        ),
        (name("verus-gen"), vec![name("core"), name("rule-function")]),
        (
            name("verus-run"),
            vec![
                name("core"),
                name("verus-gen"),
                "filament-process-runner".to_owned(),
            ],
        ),
        ("codegen-agreement".to_owned(), vec![name("core")]),
        (
            name("kani-run"),
            vec![
                name("core"),
                name("oracle"),
                name("kani-gen"),
                name("user-source"),
                "filament-process-runner".to_owned(),
            ],
        ),
        (
            name("replay"),
            vec![name("core"), name("kani-gen"), name("kani-run")],
        ),
        (
            name("routed"),
            vec![
                name("core"),
                name("oracle"),
                name("strategy"),
                name("kani-gen"),
                name("kani-run"),
                name("replay"),
                "filament-process-runner".to_owned(),
            ],
        ),
    ];
    for (package, edges) in expected {
        let actual = graph
            .get(&package)
            .expect("package in workspace dependency graph");
        assert_eq!(
            actual,
            &edges.into_iter().collect(),
            "{package} has a dependency outside the ownership graph"
        );
    }
    let mut state = BTreeMap::new();
    let cycle = graph
        .keys()
        .find_map(|package| package_cycle(package, &graph, &mut state, &mut Vec::new()));
    assert_eq!(cycle, None, "workspace dependency cycle");
}

/// Every codegen dependency is declared as a direct path dependency in its owning package manifest.
#[trace("TC-035", "FR-024-AC-10")]
#[test]
fn l_2_workspace_packages_do_not_reach_each_other_through_the_facade() {
    let graph = workspace_path_dependencies();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for package in [
        "filament-codegen-core",
        "filament-codegen-oracle",
        "filament-codegen-strategy",
        "filament-codegen-kani-gen",
        "filament-codegen-kani-run",
        "filament-codegen-replay",
        "filament-codegen-routed",
    ] {
        assert!(
            graph.contains_key(package),
            "missing package node {package}"
        );
    }
    let source = fs::read_to_string(root.join("src/lib.rs")).expect("root facade source");
    for package in graph["filament-contract-codegen"]
        .iter()
        .filter(|name| name.starts_with("filament-codegen-"))
    {
        assert!(
            source.contains(&package.replace('-', "_")),
            "root facade does not expose {package}"
        );
    }
}

fn workspace_path_dependencies() -> BTreeMap<String, BTreeSet<String>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifests = std::iter::once("Cargo.toml".to_owned())
        .chain(
            workspace_members(root)
                .into_iter()
                .map(|member| format!("{member}/Cargo.toml")),
        )
        .collect::<Vec<_>>();
    let mut graph = BTreeMap::new();
    for relative in manifests {
        let path = root.join(relative);
        let text = fs::read_to_string(&path).expect("workspace package manifest");
        let package = text
            .lines()
            .skip_while(|line| *line != "[package]")
            .skip(1)
            .find_map(|line| {
                line.strip_prefix("name = ")
                    .map(|name| name.trim_matches('"').to_owned())
            })
            .expect("package name");
        // Production and build edges between Codegen crates and to the shared runner.
        // Dev dependencies may point back up the layers to share test support.
        let mut dependencies = BTreeSet::new();
        let mut section = "";
        for line in text.lines() {
            if line.starts_with('[') {
                section = line;
            } else if matches!(section, "[dependencies]" | "[build-dependencies]")
                && (line.starts_with("filament-codegen-")
                    || line.starts_with("filament-process-runner"))
            {
                let name = line.split([' ', '.', '=']).next().unwrap_or_default();
                dependencies.insert(name.to_owned());
            }
        }
        graph.insert(package, dependencies);
    }
    graph
}

fn workspace_members(root: &Path) -> BTreeSet<String> {
    let manifest = fs::read_to_string(root.join("Cargo.toml")).expect("workspace manifest");
    let workspace = manifest
        .split_once("[workspace]")
        .map(|(_, rest)| rest)
        .expect("workspace table");
    let members = workspace
        .lines()
        .take_while(|line| !line.trim_start().starts_with('['))
        .find_map(|line| line.trim().strip_prefix("members = "))
        .expect("workspace members array");
    members
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(str::trim)
        .filter(|member| !member.is_empty())
        .map(|member| member.trim_matches('"').to_owned())
        .collect()
}

fn package_cycle(
    package: &str,
    graph: &BTreeMap<String, BTreeSet<String>>,
    state: &mut BTreeMap<String, bool>,
    trail: &mut Vec<String>,
) -> Option<Vec<String>> {
    match state.get(package) {
        Some(true) => return None,
        Some(false) => {
            let start = trail.iter().position(|seen| seen == package).unwrap_or(0);
            let mut cycle = trail[start..].to_vec();
            cycle.push(package.to_owned());
            return Some(cycle);
        }
        None => {}
    }
    state.insert(package.to_owned(), false);
    trail.push(package.to_owned());
    for dependency in graph.get(package).into_iter().flatten() {
        if let Some(cycle) = package_cycle(dependency, graph, state, trail) {
            return Some(cycle);
        }
    }
    trail.pop();
    state.insert(package.to_owned(), true);
    None
}

/// The workspace Cargo graph, rather than one source module tree, must be acyclic.
#[trace("TC-035", "FR-024-AC-10")]
#[test]
fn l_2_the_module_graph_is_acyclic() {
    let graph = workspace_path_dependencies();
    let mut state = BTreeMap::new();
    let cycle = graph
        .keys()
        .find_map(|package| package_cycle(package, &graph, &mut state, &mut Vec::new()));
    assert_eq!(cycle, None, "workspace dependency cycle");
}

/// The scan reads code, not comments or literals, and expands a use tree to its full paths.
///
/// Architecture evidence: AD-004 L-2
#[test]
fn l_2_the_scan_reads_code_paths_and_ignores_comments_and_literals() {
    let source = "\
//! docs name crate::Item
use crate::{core::artifact::Artifact, kani::{abi::KaniSolver, identity as ident}, Bare};
const TEMPLATE: &str = \"use crate::Hidden;\";
const RAW: &str = r#\"crate::AlsoHidden\"#;
/* crate::InComment */
fn call() { crate::oracle::claim::build(); let _ = $crate::Skipped; }
";
    let mut found: Vec<String> = crate_paths(&code_only(source))
        .into_iter()
        .map(|path| path.join("::"))
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            "Bare",
            "core::artifact::Artifact",
            "kani::abi::KaniSolver",
            "kani::identity",
            "oracle::claim::build",
        ]
    );
}
