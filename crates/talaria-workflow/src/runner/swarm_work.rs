//! What a swarm says of the work in its folders: what only investigated, what changed files that it
//! may not change, and which commit is joined.

use std::{collections::BTreeMap, path::Path};

use crate::{
    engine::{EngineEvent, OutcomeKind},
    join::{Looked, SavedBecause},
    journal::{RecordLine, blobs},
    swarm::board::{FILE, Post, read_from},
    worktree::folder_call,
};

/// By the name of the folder. Each piece that is done in it decides on all that is there by then.
pub(crate) fn looked_at(run_dir: &Path, records: &[RecordLine]) -> BTreeMap<String, Looked> {
    let (lines, _) = read_from(&run_dir.join(FILE), 0).unwrap_or_default();
    let (mut piece_of, mut kept_by) = (BTreeMap::new(), BTreeMap::new());
    for line in lines {
        match line.post {
            Post::Started { piece, call, .. } => {
                piece_of.insert(call, (line.swarm, piece));
            }
            Post::Result {
                piece,
                outside,
                in_doubt,
                unknown,
                ..
            } => {
                let kept = if !outside.is_empty() {
                    Some(SavedBecause::OutsideItsFiles)
                } else if unknown.is_some() {
                    Some(SavedBecause::ChangesUnknown)
                } else {
                    (!in_doubt.is_empty()).then_some(SavedBecause::InDoubt)
                };
                kept_by.insert((line.swarm, piece), kept);
            }
            _ => {}
        }
    }
    let (mut folders, mut looked) = (BTreeMap::new(), BTreeMap::new());
    for record in records {
        match blobs::event(run_dir, &record.record, record.seq) {
            Ok(Some(EngineEvent::AgentStarted { request, .. })) => {
                let Some(turn) = &request.swarm else { continue };
                let call = folder_call(&request);
                let folder = format!("{}-{}", call.digest, call.occurrence);
                let rest = match turn.home {
                    None => SavedBecause::OnlyInvestigated,
                    // Until a piece is done there.
                    Some(_) => SavedBecause::ChangesUnknown,
                };
                let first = || Looked { tip: None, rest };
                looked.entry(folder.clone()).or_insert_with(first);
                folders.insert(request.call_id, folder);
            }
            Ok(Some(EngineEvent::AgentFinished {
                call_id,
                outcome,
                end: Some(end),
                ..
            })) => {
                let (Some(folder), Some(changed)) = (folders.get(&call_id), end.changed) else {
                    continue;
                };
                let Some(looked) = looked.get_mut(folder) else {
                    continue;
                };
                if changed.gone {
                    // Its files are free, and somebody may do the work again in another folder.
                    (looked.tip, looked.rest) = (None, SavedBecause::ChangesUnknown);
                }
                if outcome != OutcomeKind::Completed {
                    continue;
                }
                // A board that says nothing of it is no proof that all is well.
                let piece = piece_of.get(&call_id.digest);
                let kept = match piece.and_then(|piece| kept_by.get(piece)) {
                    Some(None) if changed.unknown.is_none() => None,
                    Some(Some(why)) => Some(*why),
                    _ => Some(SavedBecause::ChangesUnknown),
                };
                // What was good before stays good, whatever came on top of it.
                looked.rest = kept.unwrap_or(SavedBecause::NotCheckedOut);
                if let (None, Some(end)) = (kept, changed.end) {
                    looked.tip = Some(end.head);
                }
            }
            _ => {}
        }
    }
    looked
}
