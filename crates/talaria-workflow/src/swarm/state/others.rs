//! What others changed while a piece was at work, for whoever has to mend that piece.

use std::collections::BTreeMap;

use super::*;

/// The files that other pieces changed, each with the pieces that did, in a stable order.
#[derive(Default)]
pub(in crate::swarm) struct Others {
    /// This piece changed them as well, or the check names them.
    pub likely: Vec<(String, Vec<String>)>,
    pub rest: Vec<(String, Vec<String>)>,
}

impl Swarm {
    /// What was joined while this piece did the work with which the check failed last.
    pub(in crate::swarm) fn changed_by_others(&self, piece: &Piece) -> Others {
        let mut files: BTreeMap<&String, Vec<String>> = BTreeMap::new();
        for &other in self.joined.get(piece.missed.clone()).unwrap_or_default() {
            for file in &self.pieces[other].changed {
                files
                    .entry(file)
                    .or_default()
                    .push(self.pieces[other].id.clone());
            }
        }
        let printed = piece.broke.last().map_or("", |failure| &failure.tail);
        let mut others = Others::default();
        for (file, by) in files {
            let is_likely = piece.changed.contains(file) || printed.contains(file.as_str());
            let list = if is_likely {
                &mut others.likely
            } else {
                &mut others.rest
            };
            list.push((file.clone(), by));
        }
        others
    }
}
