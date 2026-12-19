use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;

const PLANNED_CRATES: [&str; 7] = [
    "hermes-contract",
    "hermes-client",
    "talaria-core",
    "talaria-app",
    "talaria-tui",
    "talaria-workflow",
    "talaria-cli",
];

const DOMAIN_CRATES: [&str; 6] = [
    "flight-recorder",
    "hermes-contract",
    "hermes-client",
    "talaria-core",
    "talaria-app",
    "talaria-workflow",
];

const TERMINAL_LIBRARIES: [&str; 2] = ["ratatui", "crossterm"];
// The command line's only transport is the explicit release updater.
const HTTPS_OWNERS: &[&str] = &["hermes-client", "talaria-cli"];
const NETWORK_RULES: &[(&str, &[&str])] = &[
    ("http", HTTPS_OWNERS),
    ("http-body-util", HTTPS_OWNERS),
    ("hyper", HTTPS_OWNERS),
    ("hyper-util", HTTPS_OWNERS),
    ("rustls", HTTPS_OWNERS),
    ("rustls-native-certs", HTTPS_OWNERS),
    ("tokio-rustls", HTTPS_OWNERS),
    ("tokio-tungstenite", &["hermes-client"]),
    ("reqwest", &[]),
    ("ureq", &[]),
    ("curl", &[]),
];

const FORENSICS_CRATES: [&str; 5] = [
    "flight-sql",
    "flight-mcp",
    "rusqlite",
    "libsqlite3-sys",
    "duckdb",
];

const INHERITED_PACKAGE_LINES: [&str; 6] = [
    "version.workspace = true",
    "edition.workspace = true",
    "rust-version.workspace = true",
    "license.workspace = true",
    "repository.workspace = true",
    "publish.workspace = true",
];

fn workspace_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

struct Graph {
    edges: BTreeMap<String, BTreeSet<String>>,
}

impl Graph {
    /// A missing crate is not this graph's concern: tests 5 to 7 judge only crates that are present.
    fn path(&self, from: &str, to: &str) -> Option<Vec<String>> {
        self.path_outside(from, to, &[])
    }

    fn network_violations(&self, from: &str) -> Vec<String> {
        NETWORK_RULES
            .iter()
            .filter_map(|(name, owners)| {
                self.path_outside(from, name, owners)
                    .map(|path| path.join(" -> "))
            })
            .collect()
    }

    fn path_outside(&self, from: &str, to: &str, owners: &[&str]) -> Option<Vec<String>> {
        if !self.edges.contains_key(from) {
            return None;
        }
        let mut previous: BTreeMap<String, String> = BTreeMap::new();
        let mut queue = VecDeque::from([from.to_string()]);
        let mut seen = BTreeSet::from([from.to_string()]);
        let mut reached = false;
        while let Some(current) = queue.pop_front() {
            // Stop this branch only. A second path can bypass a permitted owner.
            if owners.contains(&current.as_str()) {
                continue;
            }
            if current == to {
                reached = true;
                break;
            }
            let Some(dependencies) = self.edges.get(&current) else {
                continue;
            };
            for dependency in dependencies {
                if seen.insert(dependency.clone()) {
                    previous.insert(dependency.clone(), current.clone());
                    queue.push_back(dependency.clone());
                }
            }
        }
        if !reached || from == to {
            return None;
        }
        let mut names = vec![to.to_string()];
        let mut cursor = to;
        while cursor != from {
            let parent = previous.get(cursor)?;
            names.push(parent.clone());
            cursor = parent;
        }
        names.reverse();
        Some(names)
    }
}

struct Member {
    name: String,
    manifest: String,
}

/// `--all-features` is required. Without it, an optional dependency that only a feature turns on
/// (for example a future feature of talaria-core that enables ratatui) is absent from the graph
/// and the layering tests would pass.
///
/// The cargo binary is the `CARGO` variable when cargo set it, otherwise `cargo` on `PATH`.
fn cargo_metadata(root: &Path) -> serde_json::Value {
    let program = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let output = Command::new(program)
        .current_dir(root)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--all-features",
            "--manifest-path",
            "Cargo.toml",
        ])
        .output()
        .unwrap_or_else(|_| panic!("cargo metadata could not run"));
    assert!(
        output.status.success(),
        "cargo metadata --locked failed with status {}",
        output.status
    );
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("cargo metadata returned JSON this test could not read"))
}

fn package_names(metadata: &serde_json::Value) -> BTreeMap<String, String> {
    let packages = metadata
        .get("packages")
        .and_then(|value| value.as_array())
        .unwrap_or_else(|| panic!("cargo metadata has no packages array"));
    let mut names = BTreeMap::new();
    for package in packages {
        let id = package
            .get("id")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("cargo metadata package has no id"));
        let name = package
            .get("name")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("cargo metadata package has no name"));
        names.insert(id.to_string(), name.to_string());
    }
    names
}

fn counts_as_edge(kind: &serde_json::Value) -> bool {
    kind.is_null() || kind.as_str() == Some("build")
}

fn workspace_graph(metadata: &serde_json::Value) -> Graph {
    let names = package_names(metadata);
    let nodes = metadata
        .get("resolve")
        .and_then(|value| value.get("nodes"))
        .and_then(|value| value.as_array())
        .unwrap_or_else(|| panic!("cargo metadata has no resolve.nodes array"));
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for node in nodes {
        let id = node
            .get("id")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("cargo metadata node has no id"));
        let name = names
            .get(id)
            .unwrap_or_else(|| panic!("cargo metadata node is not in packages"))
            .clone();
        let mut dependencies = BTreeSet::new();
        let deps = node
            .get("deps")
            .and_then(|value| value.as_array())
            .unwrap_or_else(|| panic!("cargo metadata node has no deps array"));
        for dep in deps {
            let kinds = dep
                .get("dep_kinds")
                .and_then(|value| value.as_array())
                .unwrap_or_else(|| panic!("cargo metadata dependency has no dep_kinds array"));
            if !kinds.iter().any(|kind| counts_as_edge(&kind["kind"])) {
                continue;
            }
            let pkg = dep
                .get("pkg")
                .and_then(|value| value.as_str())
                .unwrap_or_else(|| panic!("cargo metadata dependency has no pkg"));
            let dependency_name = names
                .get(pkg)
                .unwrap_or_else(|| panic!("cargo metadata dependency is not in packages"));
            dependencies.insert(dependency_name.clone());
        }
        edges.entry(name).or_default().extend(dependencies);
    }
    Graph { edges }
}

fn relative_manifest(manifest: &str, root: &Path) -> String {
    let manifest_path = std::fs::canonicalize(Path::new(manifest)).unwrap_or_else(|_| {
        panic!("a workspace member manifest could not be resolved inside the repository")
    });
    let root = std::fs::canonicalize(root)
        .unwrap_or_else(|_| panic!("the repository root could not be resolved"));
    match manifest_path.strip_prefix(&root) {
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        Err(_) => panic!("a workspace member manifest is outside the repository"),
    }
}

fn workspace_members(metadata: &serde_json::Value, root: &Path) -> Vec<Member> {
    let member_ids = metadata
        .get("workspace_members")
        .and_then(|value| value.as_array())
        .unwrap_or_else(|| panic!("cargo metadata has no workspace_members array"));
    let packages = metadata
        .get("packages")
        .and_then(|value| value.as_array())
        .unwrap_or_else(|| panic!("cargo metadata has no packages array"));
    let mut members = Vec::new();
    for member_id in member_ids {
        let id = member_id
            .as_str()
            .unwrap_or_else(|| panic!("cargo metadata workspace member id is not a string"));
        let package = packages
            .iter()
            .find(|package| package.get("id").and_then(|value| value.as_str()) == Some(id))
            .unwrap_or_else(|| panic!("cargo metadata workspace member is not in packages"));
        let name = package
            .get("name")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("cargo metadata package has no name"))
            .to_string();
        let manifest = package
            .get("manifest_path")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("cargo metadata package has no manifest_path"));
        members.push(Member {
            name,
            manifest: relative_manifest(manifest, root),
        });
    }
    members
}

fn section_lines<'a>(text: &'a str, header: &str) -> Vec<&'a str> {
    let mut lines = Vec::new();
    let mut collecting = false;
    for line in text.lines() {
        if line.trim_start().starts_with('[') {
            if collecting {
                break;
            }
            collecting = line.trim() == header;
            continue;
        }
        if collecting {
            lines.push(line);
        }
    }
    lines
}

fn has_line(lines: &[&str], expected: &str) -> bool {
    lines.iter().any(|line| line.trim() == expected)
}

fn has_header(text: &str, header: &str) -> bool {
    text.lines().any(|line| line.trim() == header)
}

fn quoted_assignment<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.trim().strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn parse_exact_release(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn version_requirement(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if let Some(brace) = trimmed.find('{') {
        let inside = &trimmed[brace + 1..];
        let key_at = inside.find("version")?;
        let after_key = inside[key_at + "version".len()..].trim_start();
        let after_eq = after_key.strip_prefix('=')?.trim_start();
        let quoted = after_eq.strip_prefix('"')?;
        let end = quoted.find('"')?;
        return Some(&quoted[..end]);
    }
    let after_eq = trimmed.split_once('=')?.1.trim_start();
    let quoted = after_eq.strip_prefix('"')?;
    let end = quoted.find('"')?;
    Some(&quoted[..end])
}

fn assert_no_path(graph: &Graph, from: &str, to: &str) {
    let path = graph.path(from, to);
    assert!(
        path.is_none(),
        "forbidden dependency path {}",
        path.as_ref()
            .map(|steps| steps.join(" -> "))
            .unwrap_or_default()
    );
}

#[test]
fn workspace_holds_the_seven_planned_crates() {
    let root = workspace_root();
    let metadata = cargo_metadata(&root);
    let members = workspace_members(&metadata, &root);
    let mut problems = Vec::new();
    for name in PLANNED_CRATES {
        let expected = format!("crates/{name}/Cargo.toml");
        let found = members
            .iter()
            .any(|member| member.name == name && member.manifest == expected);
        if !found {
            problems.push(format!("missing member {expected}"));
        }
    }
    for member in &members {
        if member.manifest.starts_with("crates/") {
            if !PLANNED_CRATES.contains(&member.name.as_str()) {
                problems.push(format!(
                    "unexpected member under crates/: {}",
                    member.manifest
                ));
            }
        } else if !member.manifest.starts_with("tools/") {
            problems.push(format!("member outside tools/: {}", member.manifest));
        }
    }
    let present = members
        .iter()
        .map(|member| member.manifest.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    assert!(
        problems.is_empty(),
        "unexpected workspace layout:\n{}\nmembers present: {present}",
        problems.join("\n")
    );
}

#[test]
fn flight_recorder_is_independent() {
    let root = workspace_root();
    let metadata = cargo_metadata(&root);
    let graph = workspace_graph(&metadata);
    assert!(graph.edges.contains_key("flight-recorder"));
    for member in workspace_members(&metadata, &root) {
        assert_ne!(member.name, "flight-recorder");
        assert_no_path(&graph, "flight-recorder", &member.name);
    }
    for name in TERMINAL_LIBRARIES
        .into_iter()
        .chain(FORENSICS_CRATES)
        .chain(["cc"])
    {
        assert_no_path(&graph, "flight-recorder", name);
    }
}

#[test]
fn workspace_members_never_reach_flight_forensics() {
    let root = workspace_root();
    let metadata = cargo_metadata(&root);
    let graph = workspace_graph(&metadata);
    for member in workspace_members(&metadata, &root) {
        for name in FORENSICS_CRATES {
            assert_no_path(&graph, &member.name, name);
        }
    }
}

#[test]
fn domain_crates_never_reach_a_terminal_library() {
    let graph = workspace_graph(&cargo_metadata(&workspace_root()));
    let mut violations = Vec::new();
    for domain in DOMAIN_CRATES {
        if !graph.edges.contains_key(domain) {
            continue;
        }
        for terminal in TERMINAL_LIBRARIES {
            if let Some(path) = graph.path(domain, terminal) {
                violations.push(path.join(" -> "));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "forbidden dependency path {}",
        violations.join("; ")
    );
}

#[test]
fn talaria_core_never_reaches_hermes_client() {
    let graph = workspace_graph(&cargo_metadata(&workspace_root()));
    assert_no_path(&graph, "talaria-core", "hermes-client");
    assert_no_path(&graph, "talaria-core", "talaria-workflow");
    assert_no_path(&graph, "talaria-core", "flight-recorder");
}

#[test]
fn network_dependencies_stay_with_the_gateway_and_the_explicit_updater() {
    let root = workspace_root();
    let metadata = cargo_metadata(&root);
    let graph = workspace_graph(&metadata);
    // The recorder is a pinned external package, so it is absent from workspace_members.
    let mut violations = graph.network_violations("flight-recorder");
    for member in workspace_members(&metadata, &root) {
        violations.extend(graph.network_violations(&member.name));
    }
    assert!(
        violations.is_empty(),
        "forbidden network paths:\n{}",
        violations.join("\n")
    );
}

#[test]
fn network_checks_reject_normal_and_build_paths_but_allow_the_gateway() {
    use serde_json::json;
    let packages = [
        "talaria-app",
        "hermes-client",
        "helper",
        "hyper",
        "rustls",
        "http",
        "tokio-tungstenite",
        "talaria-cli",
        "reqwest",
    ]
    .map(|name| json!({"id": name, "name": name}));
    let graph = workspace_graph(&json!({
        "packages": packages,
        "resolve": {"nodes": [
            {"id":"talaria-app","deps":[
                {"pkg":"hermes-client","dep_kinds":[{"kind":null}]},
                {"pkg":"hyper","dep_kinds":[{"kind":null}]},
                {"pkg":"helper","dep_kinds":[{"kind":"build"}]},
                {"pkg":"http","dep_kinds":[{"kind":"dev"}]}
            ]},
            {"id":"helper","deps":[{"pkg":"rustls","dep_kinds":[{"kind":null}]}]},
            {"id":"hermes-client","deps":[
                {"pkg":"http","dep_kinds":[{"kind":null}]},
                {"pkg":"tokio-tungstenite","dep_kinds":[{"kind":null}]}
            ]},
            {"id":"talaria-cli","deps":[
                {"pkg":"http","dep_kinds":[{"kind":null}]},
                {"pkg":"tokio-tungstenite","dep_kinds":[{"kind":null}]},
                {"pkg":"reqwest","dep_kinds":[{"kind":"build"}]}
            ]}
        ]}
    }));
    assert_eq!(
        graph.network_violations("talaria-app"),
        ["talaria-app -> hyper", "talaria-app -> helper -> rustls",]
    );
    assert!(graph.network_violations("hermes-client").is_empty());
    assert_eq!(
        graph.network_violations("talaria-cli"),
        ["talaria-cli -> tokio-tungstenite", "talaria-cli -> reqwest",]
    );
}

// Keep delimiters and identifiers, ignoring examples in comments and literals. Braces
// inside a string must not change where a test module ends.
fn rust_tokens(mut source: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    while !source.is_empty() {
        source = source.trim_start();
        let Some(first) = source.chars().next() else {
            break;
        };
        if source.starts_with("//") {
            source = source.split_once('\n').map_or("", |(_, tail)| tail);
        } else if let Some(mut comment) = source.strip_prefix("/*") {
            let mut depth = 1;
            while depth > 0 {
                let end = comment.find("*/").expect("unclosed block comment");
                if let Some(start) = comment[..end].find("/*") {
                    depth += 1;
                    comment = &comment[start + 2..];
                } else {
                    depth -= 1;
                    comment = &comment[end + 2..];
                }
            }
            source = comment;
        } else if first == '"'
            || source.starts_with("'\\")
            || (first == '\'' && source[1..].chars().nth(1) == Some('\''))
        {
            let mut chars = source[1..].chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    chars.next();
                } else if c == first {
                    break;
                }
            }
            source = chars.as_str();
        } else if first == '_' || first.is_alphanumeric() {
            let tail = source.trim_start_matches(|c: char| c == '_' || c.is_alphanumeric());
            let word = &source[..source.len() - tail.len()];
            let quoted = tail.trim_start_matches('#');
            if matches!(word, "r" | "br" | "cr")
                && let Some(body) = quoted.strip_prefix('"')
            {
                let end = format!("\"{}", &tail[..tail.len() - quoted.len()]);
                source = body.split_once(&end).expect("unclosed raw string").1;
            } else {
                tokens.push(word);
                source = tail;
            }
        } else {
            let (token, tail) = source.split_at(first.len_utf8());
            tokens.push(token);
            source = tail;
        }
    }
    tokens
}

// An outer test attribute applies to one item. An inner one applies to its enclosing module.
fn after_test_code<'a, 's>(tokens: &'a [&'s str], inner: bool) -> &'a [&'s str] {
    let mut depth = 0;
    for (index, token) in tokens.iter().enumerate() {
        match *token {
            "(" | "[" | "{" => depth += 1,
            // A final field or parameter can end without a trailing comma.
            ")" | "]" | "}" if depth == 0 => return &tokens[index + 1..],
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
        if !inner && depth == 0 && matches!(*token, ";" | "}" | ",") {
            return &tokens[index + 1..];
        }
    }
    &[]
}

fn production_network_imports<'a>(source: &'a str, names: &BTreeSet<String>) -> Vec<&'a str> {
    let tokens = rust_tokens(source);
    let mut rest = tokens.as_slice();
    let mut imports = Vec::new();
    let mut in_use = false;
    while let [word, tail @ ..] = rest {
        match rest {
            ["#", "[", "cfg", "(", "test", ")", "]", item @ ..] => {
                rest = after_test_code(item, false);
                continue;
            }
            ["#", "!", "[", "cfg", "(", "test", ")", "]", body @ ..] => {
                rest = after_test_code(body, true);
                continue;
            }
            ["use", ..] | ["extern", "crate", ..] => in_use = true,
            [";", ..] => in_use = false,
            _ if (in_use || tail.starts_with(&[":", ":"])) && names.contains(*word) => {
                imports.push(*word);
            }
            _ => {}
        }
        rest = tail;
    }
    imports
}

fn network_names() -> BTreeSet<String> {
    NETWORK_RULES
        .iter()
        .map(|(name, _)| name.replace('-', "_"))
        .collect()
}

#[test]
fn only_the_explicit_update_client_imports_network_crates_in_the_cli() {
    let root = workspace_root();
    let src = root.join("crates/talaria-cli/src");
    let mut names = network_names();
    // Cargo's import name can differ from the package name for a renamed dependency.
    let metadata = cargo_metadata(&root);
    let packages = package_names(&metadata);
    let cli = metadata["resolve"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| packages[node["id"].as_str().unwrap()] == "talaria-cli")
        .unwrap();
    for dep in cli["deps"].as_array().unwrap() {
        let package = &packages[dep["pkg"].as_str().unwrap()];
        if NETWORK_RULES.iter().any(|(name, _)| *name == package) {
            names.insert(dep["name"].as_str().unwrap().to_owned());
        }
    }
    let mut pending = vec![src.clone()];
    let mut violations = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && path != src.join("update_https.rs")
            {
                let source = std::fs::read_to_string(&path).unwrap();
                for name in production_network_imports(&source, &names) {
                    violations.push(format!(
                        "{} imports {name}",
                        path.strip_prefix(&root).unwrap().display()
                    ));
                }
            }
        }
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn network_imports_after_test_items_are_still_production_code() {
    let source = r##"
        #[cfg(test)]
        mod fixtures {
            use tokio_tungstenite::Message;
            fn nested() { let _ = r#"} /*"#; }
        }
        // use ureq::Agent;
        #[cfg(test)] use http::{Request, Response};
        #[cfg(test)] fn fixture() { let _ = '{'; }
        struct Options { #[cfg(test)] fixture: bool }
        const EXAMPLE: &str = "use curl::easy;";
        pub use hyper as transport;
        fn live() { let _ = rustls::RootCertStore::empty(); }
        use {
            http_body_util::BodyExt,
            tokio_rustls::TlsConnector,
        };
    "##;
    assert_eq!(
        production_network_imports(source, &network_names()),
        ["hyper", "rustls", "http_body_util", "tokio_rustls"]
    );
    assert!(
        production_network_imports(
            "#![cfg(test)]\nuse tokio_tungstenite::Message;",
            &network_names()
        )
        .is_empty()
    );
}

#[test]
fn talaria_workflow_never_reaches_talaria_tui() {
    let graph = workspace_graph(&cargo_metadata(&workspace_root()));
    assert_no_path(&graph, "talaria-workflow", "talaria-tui");
}

#[test]
fn workflow_progress_edges_are_present() {
    let graph = workspace_graph(&cargo_metadata(&workspace_root()));
    for (from, to) in [
        ("talaria-workflow", "hermes-contract"),
        ("talaria-workflow", "talaria-core"),
        ("talaria-app", "talaria-workflow"),
        ("talaria-tui", "talaria-workflow"),
    ] {
        assert!(
            graph.path(from, to).is_some(),
            "missing dependency {from} -> {to}"
        );
    }
}

#[test]
fn every_crate_inherits_the_workspace_settings() {
    // Text, not a TOML parser: cargo metadata does not report lint settings or whether a key was
    // inherited, and a toml dependency would be a new pin outside this unit's dependency set.
    let root = workspace_root();
    let metadata = cargo_metadata(&root);
    let root_text = std::fs::read_to_string(root.join("Cargo.toml"))
        .unwrap_or_else(|_| panic!("Cargo.toml could not be read"));
    let mut missing = Vec::new();
    if !has_line(
        &section_lines(&root_text, "[workspace.lints.rust]"),
        "unsafe_code = \"forbid\"",
    ) {
        missing.push(
            "Cargo.toml [workspace.lints.rust] is missing `unsafe_code = \"forbid\"`".to_string(),
        );
    }
    for member in workspace_members(&metadata, &root) {
        let text = std::fs::read_to_string(root.join(&member.manifest))
            .unwrap_or_else(|_| panic!("{} could not be read", member.manifest));
        if !has_line(&section_lines(&text, "[lints]"), "workspace = true") {
            missing.push(format!("{} is missing `workspace = true`", member.manifest));
        }
        let package = section_lines(&text, "[package]");
        for line in INHERITED_PACKAGE_LINES {
            if !has_line(&package, line) {
                missing.push(format!("{} is missing `{line}`", member.manifest));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "workspace settings are not inherited:\n{}",
        missing.join("\n")
    );
}

#[test]
fn toolchain_and_external_versions_are_pinned_exactly() {
    let root = workspace_root();
    let toolchain_rel = "rust-toolchain.toml";
    let toolchain_path = root.join(toolchain_rel);
    assert!(toolchain_path.is_file(), "{toolchain_rel} is absent");
    let toolchain = std::fs::read_to_string(&toolchain_path)
        .unwrap_or_else(|_| panic!("{toolchain_rel} could not be read"));
    let channel = toolchain
        .lines()
        .find_map(|line| quoted_assignment(line, "channel"))
        .unwrap_or_else(|| panic!("{toolchain_rel} has no channel pin"));
    let parsed = parse_exact_release(channel)
        .unwrap_or_else(|| panic!("{toolchain_rel} channel is not an exact x.y.z"));
    assert!(
        parsed >= (1, 98, 1),
        "{toolchain_rel} channel is older than 1.98.1"
    );

    let root_rel = "Cargo.toml";
    let root_text = std::fs::read_to_string(root.join(root_rel))
        .unwrap_or_else(|_| panic!("{root_rel} could not be read"));
    assert!(
        has_header(&root_text, "[workspace.package]"),
        "{root_rel} has no [workspace.package] section"
    );
    let rust_version = section_lines(&root_text, "[workspace.package]")
        .into_iter()
        .find_map(|line| quoted_assignment(line, "rust-version"))
        .unwrap_or_else(|| panic!("{root_rel} [workspace.package] has no rust-version"));
    assert_eq!(
        channel, rust_version,
        "{toolchain_rel} channel does not equal {root_rel} rust-version"
    );

    assert!(
        has_header(&root_text, "[workspace.dependencies]"),
        "{root_rel} has no [workspace.dependencies] section"
    );
    let mut unpinned = Vec::new();
    for line in section_lines(&root_text, "[workspace.dependencies]") {
        let trimmed = line.trim();
        let name = trimmed.split('=').next().unwrap_or(trimmed).trim();
        if name == "flight-recorder" {
            assert_eq!(
                trimmed,
                r#"flight-recorder = { git = "https://github.com/infiquetra/flight-recorder.git", tag = "v0.1.0" }"#
            );
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.contains("path =") {
            continue;
        }
        match version_requirement(trimmed) {
            Some(requirement) if requirement.starts_with('=') => {}
            _ => unpinned.push(name.to_string()),
        }
    }
    assert!(
        unpinned.is_empty(),
        "workspace dependency is not pinned with '=': {}",
        unpinned.join(", ")
    );
}
