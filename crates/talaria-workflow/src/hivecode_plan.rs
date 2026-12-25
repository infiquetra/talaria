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

/// The input of a run that says where the work of its kept assignments is.
pub(crate) const KEPT_WORK: &str = "hivecode_kept_work";
/// The input of a run that names those whose work its assignments start from, for the views.
pub(crate) const STARTS_FROM: &str = "hivecode_starts_from";

/// What an assignment waits for, and the work of which assignments its folder starts with.
pub fn dependencies(node: &PlanNode, starts_from: &[String]) -> String {
    let after = node.depends_on.join(", ");
    let whose = match starts_from {
        [] => return after,
        same if same != node.depends_on => format!("the work of {}", same.join(", ")),
        [_] => "its work".to_owned(),
        _ => "their work".to_owned(),
    };
    format!("{after} · starts from {whose}")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HivecodePlan {
    pub name: String,
    pub description: String,
    /// The shell command that runs on the joined work after the last assignment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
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

/// Whether `check` is one line that can be shown as it is.
fn one_command(check: &str) -> bool {
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    !check.is_empty() && check.trim() == check && !check.contains(breaks)
}

/// `command` for a person to read. Everything beside plain ASCII stands as its code, so no
/// invisible character, change of direction or look-alike letter can make it seem another one.
pub fn shown_command(command: &str) -> String {
    let show = |c: char| match c {
        ' '..='~' => c.to_string(),
        _ => format!("‹U+{:04X}›", u32::from(c)),
    };
    command.chars().map(show).collect()
}

/// What a person who approves a plan has to know of its check.
pub struct CheckNotice {
    pub before: &'static str,
    /// As [`shown_command`] writes it.
    pub command: Option<String>,
    pub after: &'static str,
    /// What the agents of dependent assignments start from. Empty when there are none, and in brief.
    pub starts: &'static str,
}
impl CheckNotice {
    pub fn lines(&self) -> Vec<String> {
        let command = self.command.iter().map(|command| format!("  {command}"));
        let after = (!self.after.is_empty()).then(|| self.after.to_owned());
        let starts = (!self.starts.is_empty()).then(|| self.starts.to_owned());
        starts
            .into_iter()
            .chain([self.before.to_owned()])
            .chain(command)
            .chain(after)
            .collect()
    }
}

impl PlanNode {
    /// Whether its agent works in a worktree of its own, and so can leave commits.
    pub(crate) fn has_worktree(&self) -> bool {
        self.toolsets.iter().any(|s| s == "terminal" || s == "file")
    }
}

impl HivecodePlan {
    /// The words about the check, the same wherever a plan is approved. The `brief` ones are for a
    /// screen with little room.
    pub fn check_notice(&self, brief: bool) -> CheckNotice {
        let command = self.check.as_deref().map(shown_command);
        let (before, after) = match (&command, brief) {
            (Some(_), false) => (
                "After the last assignment, this command runs on the joined work, at the top of the repository, as you, on this computer:",
                "It runs code the agents wrote, and nobody asks again.",
            ),
            (Some(_), true) => ("Then this runs, as you, on the agents' code:", ""),
            (None, false) => ("No check: the work is joined, and nothing tests it.", ""),
            (None, true) => ("No check: nothing tests the joined work.", ""),
        };
        let mut nodes = self.nodes.iter();
        let starts = if !brief && nodes.any(|node| !self.starts_from(node).is_empty()) {
            "An assignment starts from the committed work of those it depends on."
        } else {
            ""
        };
        CheckNotice {
            before,
            command,
            after,
            starts,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.execution_order().map(|_| ())
    }

    fn execution_order(&self) -> Result<Vec<usize>, String> {
        if !identifier(&self.name) || self.description.trim().is_empty() {
            return Err("give the workflow a script name and a description".into());
        }
        if self
            .check
            .as_deref()
            .is_some_and(|check| !one_command(check))
        {
            return Err(
                "the check must be one line without control characters or spaces around it; leave it out when there is none"
                    .into(),
            );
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

    /// The assignments whose committed work the agent of `node` starts from. One that has no folder
    /// passes on what it depends on.
    pub fn starts_from(&self, node: &PlanNode) -> Vec<&PlanNode> {
        self.before(node, PlanNode::has_worktree, false)
    }

    /// [`dependencies`] of a node, as its agent starts in a new run.
    pub fn dependencies(&self, node: &PlanNode) -> String {
        let from = self.starts_from(node).into_iter();
        dependencies(node, &from.map(|one| one.id.clone()).collect::<Vec<_>>())
    }

    /// For each assignment that starts from work of this run the ids of those that made it.
    pub(crate) fn starts(&self, reused: &BTreeMap<String, Value>) -> BTreeMap<&str, Vec<&str>> {
        let new = |one: &&PlanNode| !reused.contains_key(&one.id);
        let starts = self.nodes.iter().filter(new).map(|node| {
            let from = self.starts_from(node).into_iter().filter(new);
            (node.id.as_str(), from.map(|one| one.id.as_str()).collect())
        });
        starts
            .filter(|(_, from): &(_, Vec<_>)| !from.is_empty())
            .collect()
    }

    /// What `node` depends on, as far as it is `wanted`, and with `past` also what is before that.
    fn before(
        &self,
        node: &PlanNode,
        wanted: impl Fn(&PlanNode) -> bool,
        past: bool,
    ) -> Vec<&PlanNode> {
        if !node.has_worktree() {
            return Vec::new();
        }
        let nodes = self.nodes.iter().map(|one| (one.id.as_str(), one));
        let nodes: HashMap<&str, &PlanNode> = nodes.collect();
        let (mut seen, mut found) = (HashSet::new(), Vec::new());
        let mut open: Vec<&String> = node.depends_on.iter().rev().collect();
        while let Some(id) = open.pop() {
            let Some(&one) = nodes.get(id.as_str()).filter(|_| seen.insert(id)) else {
                continue;
            };
            if wanted(one) {
                found.push(one);
                if !past {
                    continue;
                }
            }
            open.extend(one.depends_on.iter().rev());
        }
        found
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
        self.script_with_reused(&BTreeMap::new(), Some(&BTreeMap::new()))
    }

    /// The script, with the answers in `reused` in place of their assignments. `kept_work` says of
    /// those where their work is, when the folders of this run do not have it. Without it the
    /// script is as older versions wrote it, where each assignment starts from the checkout.
    pub(crate) fn script_with_reused(
        &self,
        reused: &BTreeMap<String, Value>,
        kept_work: Option<&BTreeMap<String, String>>,
    ) -> Result<String, String> {
        let order = self.execution_order()?;
        let phases: Vec<_> = self
            .nodes
            .iter()
            .map(|n| json!({"title":n.title, "model":n.model}))
            .collect();
        let mut meta = json!({"name": self.name, "description":self.description, "phases": phases});
        if let Some(check) = &self.check {
            meta["check"] = json!(check);
        }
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
            if node.has_worktree() {
                options["isolation"] = json!("worktree");
            }
            let mut prompt = "prompt".to_owned();
            if let Some(kept_work) = kept_work {
                let before = self.starts_from(node).into_iter();
                let before = before.filter(|one| !reused.contains_key(&one.id));
                let before: Vec<&str> = before.map(|one| one.title.as_str()).collect();
                if !before.is_empty() {
                    options["startFrom"] = json!(before);
                }
                let kept = self.before(node, |one| reused.contains_key(&one.id), true);
                for told in kept.iter().filter_map(|one| kept_work.get(&one.id)) {
                    prompt.push_str(&format!(" + {}", json!(format!("\n{told}"))));
                }
            }
            // Rust emits only literal data and indices. The existing roster preflight
            // recognizes literal agent options and checks every route before any spend.
            script.push_str(&format!(
                "\nschedule(nodes[{i}], prompt => agent({prompt}, {options}));"
            ));
        }
        script.push_str("\nreturn await finishAssignments();\n");
        if script.len() as u64 > crate::runner::resolver::MAX_SCRIPT_BYTES {
            return Err("compiled plan exceeds the runner's 1 MiB script limit".into());
        }
        Ok(script)
    }
}
