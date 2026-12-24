use super::HivecodePlan;
use talaria_core::work_map::{Piece, WorkMap};

/// The plan is the root and its assignments follow in plan order, so the number of a
/// piece is its page. Only the plan has no ID, and no dependency can name it.
pub type PlanGraph = WorkMap<Option<String>>;

pub(super) fn plan_graph(plan: &HivecodePlan, page: usize) -> PlanGraph {
    let root = Piece {
        key: None,
        title: plan.name.clone(),
        state: format!("{} assignments", plan.nodes.len()),
        foot: String::new(),
        parents: Vec::new(),
        is_new: false,
    };
    let assignments = plan.nodes.iter().map(|node| Piece {
        key: Some(node.id.clone()),
        title: node.id.clone(),
        state: node.title.clone(),
        foot: String::new(),
        parents: node.depends_on.iter().cloned().map(Some).collect(),
        is_new: false,
    });
    PlanGraph::new(root, assignments, page)
}
