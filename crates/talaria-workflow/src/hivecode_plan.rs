//! A reviewed Hyper assignment graph and its translation to ordinary runner calls.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    path::Path,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::engine::Effort;

mod shared_files;
pub use shared_files::SharedFile;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HivecodePlan {
    pub name: String,
    pub description: String,
    pub nodes: Vec<PlanNode>,
}

/// Interactive drafts identify the chat that requested them. A standalone draft
/// checked at the command line can omit that field.
#[derive(Deserialize)]
pub struct PlanDocument {
    pub session_id: Option<String>,
    #[serde(flatten)]
    pub plan: HivecodePlan,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanNode {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub expected_result: String,
    pub model: String,
    pub provider: String,
    pub effort: String,
    pub depends_on: Vec<String>,
    pub toolsets: Vec<String>,
}

pub fn is_plan_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.ends_with(".plan.json"))
}

pub fn revision(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn read(path: &Path) -> Result<(HivecodePlan, String), String> {
    let text = crate::runner::resolver::read_script(path).map_err(|e| e.to_string())?;
    let document: PlanDocument =
        serde_json::from_str(&text).map_err(|e| format!("invalid Hyper plan: {e}"))?;
    document.plan.validate()?;
    Ok((document.plan, revision(text.as_bytes())))
}

pub(crate) fn identifier(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && !s.starts_with('.')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

impl HivecodePlan {
    pub fn validate(&self) -> Result<(), String> {
        self.execution_order().map(|_| ())
    }

    fn execution_order(&self) -> Result<Vec<usize>, String> {
        if !identifier(&self.name) || self.description.trim().is_empty() {
            return Err("give the workflow a script name and a description".into());
        }
        if self.nodes.is_empty() || self.nodes.len() > 1000 {
            return Err("a plan must contain 1 to 1000 assignments".into());
        }
        let mut ids = HashMap::new();
        let mut titles = HashSet::new();
        for (index, n) in self.nodes.iter().enumerate() {
            if !identifier(&n.id) || ids.insert(&n.id, index).is_some() {
                return Err(format!("invalid or duplicate node id: {}", n.id));
            }
            if n.title.trim().is_empty()
                || n.title.trim() != n.title
                || n.title.chars().count() > 120
                || !titles.insert(&n.title)
            {
                return Err(format!(
                    "{} needs a unique title of 1 to 120 characters",
                    n.id
                ));
            }
            if [&n.prompt, &n.expected_result, &n.model, &n.provider]
                .iter()
                .any(|v| v.trim().is_empty())
            {
                return Err(format!(
                    "{} needs an assignment, expected result, model and provider",
                    n.id
                ));
            }
            serde_json::from_value::<Effort>(json!(n.effort))
                .map_err(|_| format!("{} has invalid reasoning effort {}", n.id, n.effort))?;
            let mut tools = HashSet::new();
            if n.toolsets.is_empty()
                || n.toolsets.iter().any(|s| {
                    !matches!(s.as_str(), "file" | "terminal" | "web" | "todo") || !tools.insert(s)
                })
            {
                return Err(format!(
                    "{} needs distinct toolsets from file, terminal, web and todo",
                    n.id
                ));
            }
        }
        let mut ready = VecDeque::new();
        let mut dependents = vec![Vec::new(); self.nodes.len()];
        let mut waiting = Vec::with_capacity(self.nodes.len());
        for (index, n) in self.nodes.iter().enumerate() {
            waiting.push(n.depends_on.len());
            if n.depends_on.is_empty() {
                ready.push_back(index);
            }
            let mut seen = HashSet::new();
            for dep in &n.depends_on {
                let Some(&parent) = ids.get(dep) else {
                    return Err(format!("{} has an unknown dependency: {dep}", n.id));
                };
                if !seen.insert(parent) {
                    return Err(format!("{} repeats the dependency {dep}", n.id));
                }
                dependents[parent].push(index);
            }
        }
        let mut order = Vec::with_capacity(self.nodes.len());
        while let Some(index) = ready.pop_front() {
            order.push(index);
            for &child in &dependents[index] {
                waiting[child] -= 1;
                if waiting[child] == 0 {
                    ready.push_back(child);
                }
            }
        }
        if order.len() != self.nodes.len() {
            return Err("plan dependencies contain a cycle".into());
        }
        Ok(order)
    }

    /// The manifest freezes these inputs for both replay and the running workflow view.
    pub fn arguments(&self) -> Value {
        json!({"hivecode_plan": self})
    }

    /// Select everything outside the chosen assignment and its transitive dependents.
    pub(crate) fn reuse_ids(&self, from_node: &str) -> Result<BTreeSet<String>, String> {
        let order = self.execution_order()?;
        if !self.nodes.iter().any(|node| node.id == from_node) {
            return Err(format!("unknown Hyper assignment: {from_node}"));
        }
        let mut reuse = BTreeSet::new();
        for index in order {
            let node = &self.nodes[index];
            if node.id != from_node && node.depends_on.iter().all(|id| reuse.contains(id)) {
                reuse.insert(node.id.clone());
            }
        }
        Ok(reuse)
    }

    pub fn script(&self) -> Result<String, String> {
        self.script_with_reused(&BTreeMap::new())
    }

    pub(crate) fn script_with_reused(
        &self,
        reused: &BTreeMap<String, Value>,
    ) -> Result<String, String> {
        let order = self.execution_order()?;
        let phases: Vec<_> = self
            .nodes
            .iter()
            .map(|n| json!({"title":n.title, "model":n.model}))
            .collect();
        let meta = json!({"name": self.name, "description":self.description, "phases": phases});
        let mut script = format!("export const meta = {meta};\n");
        // Keep the approved inputs inside the same hashed source as the runner calls. The
        // manifest's copy is for display and cannot change the inputs on detach or resume.
        let nodes = serde_json::to_string(&self.nodes).map_err(|e| e.to_string())?;
        script.push_str(&format!("const nodes = {nodes};\n"));
        script.push_str(include_str!("hivecode_plan.js"));
        for i in order {
            let node = &self.nodes[i];
            if let Some(result) = reused.get(&node.id) {
                // Parse serialized JSON as data, including objects with a "__proto__" key.
                let literal =
                    serde_json::to_string(&result.to_string()).map_err(|e| e.to_string())?;
                script.push_str(&format!(
                    "\ntasks.set(nodes[{i}].id, Promise.resolve([nodes[{i}].id, JSON.parse({literal})]));"
                ));
                continue;
            }
            let mut options = json!({"label":node.title,"phase":node.title,"model":node.model,"provider":node.provider,"effort":node.effort,"toolsets":node.toolsets});
            if node.toolsets.iter().any(|s| s == "terminal" || s == "file") {
                options["isolation"] = json!("worktree");
            }
            // Rust emits only literal data and indices. The existing roster preflight
            // recognizes literal agent options and checks every route before any spend.
            script.push_str(&format!(
                "\nschedule(nodes[{i}], prompt => agent(prompt, {options}));"
            ));
        }
        script.push_str("\nreturn await finishAssignments();\n");
        if script.len() as u64 > crate::runner::resolver::MAX_SCRIPT_BYTES {
            return Err("compiled plan exceeds the runner's 1 MiB script limit".into());
        }
        Ok(script)
    }
}
