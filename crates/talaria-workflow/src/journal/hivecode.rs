//! Optional evidence on completed calls in an approved Hyper run. The ordinary
//! journal reader can ignore these fields, including when reading older runs.
use super::{
    CallOutcome, JournalError, Manifest, Record, RecordLine, RunId, blobs, corrupt, keys, reader,
    replay::Index,
};
use crate::hivecode_plan::{HivecodePlan, KEPT_WORK, PlanNode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub(super) struct NodeEvidence {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    input_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output_digest: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct LineEvidence {
    #[serde(flatten)]
    pub(super) node: NodeEvidence,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    hivecode_reused: BTreeMap<String, NodeEvidence>,
}

fn digest(value: &Value) -> String {
    keys::sha(keys::canonical(value).as_bytes())
}

// Include the dependency outputs that fed the call as well as the full node
// definition (including its prompt, expected result and requested route).
fn input_digest(node: &PlanNode, outputs: &BTreeMap<String, String>) -> Option<String> {
    let parents: Option<Vec<_>> = node.depends_on.iter().map(|id| outputs.get(id)).collect();
    Some(digest(&json!([node, parents?])))
}

struct ApprovedPlan {
    plan: HivecodePlan,
    reused: BTreeMap<String, Value>,
}

impl ApprovedPlan {
    fn load(manifest: &Manifest) -> Result<Self, String> {
        if manifest.approval_policy["hivecode_plan"] != true {
            return Err("prior run has no approved Hyper plan".into());
        }
        let args = manifest
            .args
            .as_ref()
            .ok_or("missing approved plan arguments")?;
        let plan: HivecodePlan = serde_json::from_value(args["hivecode_plan"].clone())
            .map_err(|e| format!("invalid prior plan: {e}"))?;
        let reused = args
            .get("hivecode_reused")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| format!("invalid reused node outputs: {e}"))?
            .unwrap_or_default();
        let kept_work = args.get(KEPT_WORK).cloned().unwrap_or_else(|| json!({}));
        let kept_work = serde_json::from_value(kept_work)
            .map_err(|e| format!("invalid places of reused work: {e}"))?;
        // Only the generated script is authoritative. The manifest's copy of the
        // plan and any inherited results must reproduce those exact bytes, as this
        // version writes them or as those before `startFrom` did.
        let approved = |kept_work| {
            let source = plan.script_with_reused(&reused, kept_work)?;
            Ok::<_, String>(keys::sha(source.as_bytes()) == manifest.workflow.script_sha256)
        };
        if !approved(Some(&kept_work))? && !approved(None)? {
            return Err("cannot verify the prior plan against its approved script digest".into());
        }
        Ok(Self { plan, reused })
    }
}

pub(super) struct EvidenceWriter {
    by_title: BTreeMap<String, PlanNode>,
    inherited: BTreeMap<String, NodeEvidence>,
    outputs: BTreeMap<String, String>,
}

impl EvidenceWriter {
    pub(super) fn new(
        manifest: &Manifest,
        source_hash: &str,
        stored: &StoredEvidence,
    ) -> Option<Self> {
        if source_hash != manifest.workflow.script_sha256 {
            return None;
        }
        // Historical generated scripts may differ from this version. They can
        // still execute, but their completions cannot certify reusable outputs.
        let approved = ApprovedPlan::load(manifest).ok()?;
        let mut outputs: BTreeMap<_, _> = approved
            .reused
            .iter()
            .map(|(id, value)| (id.clone(), digest(value)))
            .collect();
        let mut inherited = BTreeMap::new();
        let mut by_title = BTreeMap::new();
        for node in approved.plan.nodes {
            if let Some(hash) = outputs.get(&node.id) {
                inherited.insert(
                    node.id.clone(),
                    NodeEvidence {
                        node_id: Some(node.id.clone()),
                        input_digest: input_digest(&node, &outputs),
                        output_digest: Some(hash.clone()),
                    },
                );
            }
            by_title.insert(node.title.clone(), node);
        }
        for proof in stored.finished.values() {
            if let (Some(id), Some(hash)) = (&proof.node_id, &proof.output_digest) {
                outputs.insert(id.clone(), hash.clone());
            }
        }
        Some(Self {
            by_title,
            inherited,
            outputs,
        })
    }

    pub(super) fn for_record(&self, record: &Record, index: &Index) -> Option<LineEvidence> {
        if matches!(record, Record::RunStarted { .. }) && !self.inherited.is_empty() {
            return Some(LineEvidence {
                hivecode_reused: self.inherited.clone(),
                ..Default::default()
            });
        }
        let Record::CallFinished {
            key,
            outcome:
                CallOutcome::Completed {
                    value: Some(value),
                    cut_short: None,
                    ..
                },
            ..
        } = record
        else {
            return None;
        };
        let (_, _, _, label) = index.calls.get(key)?.intent()?;
        let node = self.by_title.get(label)?;
        Some(LineEvidence {
            node: NodeEvidence {
                node_id: Some(node.id.clone()),
                input_digest: Some(input_digest(node, &self.outputs)?),
                output_digest: Some(digest(value)),
            },
            ..Default::default()
        })
    }

    pub(super) fn committed(&mut self, proof: &NodeEvidence) {
        if let (Some(id), Some(hash)) = (&proof.node_id, &proof.output_digest) {
            self.outputs.insert(id.clone(), hash.clone());
        }
    }
}

#[derive(Default)]
pub(super) struct StoredEvidence {
    finished: BTreeMap<u64, NodeEvidence>,
    inherited: BTreeMap<String, NodeEvidence>,
}

impl StoredEvidence {
    pub(super) fn read(&mut self, line: &RecordLine, value: &Value) -> Result<(), JournalError> {
        if matches!(line.record, Record::CallFinished { .. }) && value.get("node_id").is_some() {
            let proof = NodeEvidence::deserialize(value).map_err(|e| corrupt(line.seq, e))?;
            self.finished.insert(line.seq, proof);
        } else if matches!(line.record, Record::RunStarted { .. })
            && let Some(proofs) = value.get("hivecode_reused")
        {
            self.inherited = BTreeMap::deserialize(proofs).map_err(|e| corrupt(line.seq, e))?;
        }
        Ok(())
    }
}

/// Load an inactive run's required outputs under a shared lock. Verify their
/// durable hashes against both the approved edits and the actual stored values.
pub(crate) fn reusable_node_outputs(
    runs_dir: &Path,
    prior_run: &str,
    profile: &str,
    plan: &HivecodePlan,
    reuse_ids: &BTreeSet<String>,
) -> Result<BTreeMap<String, Value>, String> {
    let id = RunId::parse(prior_run).map_err(|e| e.to_string())?;
    let path = runs_dir.join(id.as_str());
    if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("prior run must be a local run directory".into());
    }
    let lock = crate::untrusted_file::open_read_only(&path.join("run.lock"))
        .map_err(|e| format!("cannot lock the prior run to verify node digests: {e}"))?;
    if !lock.metadata().is_ok_and(|m| m.is_file()) {
        return Err("invalid prior run lock".into());
    }
    lock.try_lock_shared()
        .map_err(|e| format!("cannot reuse an active prior run: {e}"))?;
    let bytes =
        reader::read_file_bytes(&path.join("manifest.json"), 0).map_err(|e| e.to_string())?;
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if manifest.v != 1 || manifest.run_id != id {
        return Err("prior run manifest has the wrong version or identity".into());
    }
    if manifest.profile != profile || manifest.workflow.name != plan.name {
        return Err("prior run belongs to a different profile or plan".into());
    }
    let prior = ApprovedPlan::load(&manifest)?;
    let (index, proofs) = prior_journal(&path, &manifest)?;
    verified_outputs(&path, &prior, &index, &proofs, plan, reuse_ids)
}

fn prior_journal(path: &Path, manifest: &Manifest) -> Result<(Index, StoredEvidence), String> {
    let bytes = reader::read_bytes(path, 0).map_err(|e| e.to_string())?;
    let mut proofs = StoredEvidence::default();
    let (records, _, warnings) =
        reader::parse_with(&bytes, true, |r, v| proofs.read(r, v)).map_err(|e| e.to_string())?;
    if records.is_empty() || !warnings.is_empty() {
        return Err("prior run journal is empty or has an incomplete record".into());
    }
    let mut index = Index::default();
    for line in records {
        match &line.record {
            Record::RunStarted {
                run_id,
                script_sha256,
                ..
            } if run_id != manifest.run_id.as_str()
                || *script_sha256 != manifest.workflow.script_sha256 =>
            {
                return Err("prior run journal identity or script digest changed".into());
            }
            Record::RunResumed { script_sha256, .. }
                if *script_sha256 != manifest.workflow.script_sha256 =>
            {
                return Err("prior run resumed a different script".into());
            }
            _ => {}
        }
        index.apply(line, path).map_err(|e| e.to_string())?;
    }
    Ok((index, proofs))
}

fn verified_outputs(
    path: &Path,
    prior: &ApprovedPlan,
    index: &Index,
    proofs: &StoredEvidence,
    plan: &HivecodePlan,
    reuse_ids: &BTreeSet<String>,
) -> Result<BTreeMap<String, Value>, String> {
    let mut entries = BTreeMap::new();
    for history in index.calls.values() {
        if let Some((_, _, _, label)) = history.intent()
            && entries.insert(label, history).is_some()
        {
            return Err(format!("ambiguous prior assignment: {label}"));
        }
    }
    let mut values = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    let mut evidence = BTreeMap::new();
    let mut total = 0usize;
    for node in prior
        .plan
        .nodes
        .iter()
        .filter(|n| reuse_ids.contains(&n.id))
    {
        let missing = || {
            format!(
                "{} lacks a verified completed output or digest in the prior run",
                node.id
            )
        };
        let (value, proof) = if let Some(value) = prior.reused.get(&node.id) {
            (
                value.clone(),
                proofs.inherited.get(&node.id).ok_or_else(missing)?,
            )
        } else {
            let line = entries
                .get(node.title.as_str())
                .and_then(|h| h.last())
                .ok_or_else(missing)?;
            let Record::CallFinished {
                outcome:
                    outcome @ CallOutcome::Completed {
                        cut_short: None, ..
                    },
                ..
            } = &line.record
            else {
                return Err(missing());
            };
            let proof = proofs.finished.get(&line.seq).ok_or_else(missing)?;
            if let CallOutcome::Completed {
                value_ref: Some(r), ..
            } = outcome
                && r.bytes > crate::runner::resolver::MAX_SCRIPT_BYTES
            {
                return Err(format!(
                    "{} output exceeds the resumed script size limit",
                    node.id
                ));
            }
            let crate::engine::AgentOutcome::Completed(value) =
                blobs::outcome(path, outcome, line.seq).map_err(|e| e.to_string())?
            else {
                return Err(missing());
            };
            (value, proof)
        };
        let encoded = keys::canonical(&value);
        total = total.saturating_add(encoded.len());
        if total > crate::runner::resolver::MAX_SCRIPT_BYTES as usize {
            return Err("reused outputs exceed the runner's script size limit".into());
        }
        let hash = keys::sha(encoded.as_bytes());
        if proof.node_id.as_ref() != Some(&node.id) || proof.output_digest.as_ref() != Some(&hash) {
            return Err(format!(
                "{} output digest differs from the prior journal",
                node.id
            ));
        }
        hashes.insert(node.id.clone(), hash);
        values.insert(node.id.clone(), value);
        evidence.insert(&node.id, (node, proof));
    }
    for node in plan.nodes.iter().filter(|n| reuse_ids.contains(&n.id)) {
        let verified = evidence.get(&node.id).is_some_and(|(prior_node, proof)| {
            *prior_node == node
                && input_digest(node, &hashes)
                    .is_some_and(|hash| proof.input_digest.as_ref() == Some(&hash))
        });
        if !verified {
            return Err(format!(
                "{} input digest changed or is missing; run this assignment again",
                node.id
            ));
        }
    }
    Ok(values)
}
