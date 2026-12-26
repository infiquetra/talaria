//! What a run's journal says of the work of its swarms: which of it a swarm joined itself, and where.

use std::{collections::BTreeMap, path::Path};

use crate::{
    engine::EngineEvent,
    join::SavedBecause,
    journal::{RecordLine, blobs},
    swarm::land::{End, Landed},
    worktree::{LandedWork, folder_call},
};

fn events<'a>(run_dir: &'a Path, records: &'a [RecordLine]) -> impl Iterator<Item = EngineEvent> {
    let event = |record: &RecordLine| blobs::event(run_dir, &record.record, record.seq);
    records.iter().filter_map(move |record| event(record).ok()?)
}

/// What landed of the folders of the run.
pub(crate) fn landed(run_dir: &Path, records: &[RecordLine]) -> LandedWork {
    let mut landed = LandedWork::new();
    for event in events(run_dir, records) {
        let EngineEvent::SwarmLanded { landed: one, .. } = event else {
            continue;
        };
        for piece in one.pieces {
            if let End::Landed { commit } = piece.end {
                landed.insert(piece.folder, (piece.all, commit));
            }
        }
    }
    landed
}

/// Why a join of the run leaves the work in the folders of a swarm alone, by the name of the
/// folder, and what each swarm joined itself.
pub(crate) fn of_swarms(
    run_dir: &Path,
    records: &[RecordLine],
) -> (BTreeMap<String, SavedBecause>, BTreeMap<u32, Landed>) {
    let mut why = BTreeMap::new();
    let mut last = BTreeMap::new();
    for event in events(run_dir, records) {
        match event {
            // One without a start was recorded before swarms joined their work. A person does that.
            EngineEvent::AgentStarted { request, .. } => {
                let Some(turn) = &request.swarm else { continue };
                let because = match turn.home {
                    None => SavedBecause::OnlyInvestigated,
                    Some(_) if turn.start.is_none() => continue,
                    Some(_) => SavedBecause::NotLanded,
                };
                let call = folder_call(&request);
                let folder = format!("{}-{}", call.digest, call.occurrence);
                why.entry(folder).or_insert(because);
            }
            EngineEvent::SwarmLanded { swarm, landed } => {
                for piece in &landed.pieces {
                    if matches!(piece.end, End::Landed { .. }) {
                        why.insert(
                            format!("{}-0", piece.folder),
                            SavedBecause::JoinedByItsSwarm,
                        );
                    }
                }
                last.insert(swarm, landed);
            }
            _ => {}
        }
    }
    (why, last)
}
