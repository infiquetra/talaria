use std::{collections::HashSet, sync::Arc};
use talaria_core::{
    models::{Catalog, DisplayZone, Effort, PickerView},
    session_yes::{Proposal, Size, propose},
};
use talaria_workflow::{
    hivecode_plan::{HivecodePlan, PlanNode, SharedFile},
    staffing::{Price, PriceBook, PriceValue, StaffingTable},
};

use super::graph::{PlanGraph, plan_graph};
use crate::app::{InputCode, InputKey};
use crate::drafts::{
    Answer, MAX_BYTES,
    checklist::{Checklist, ChecklistRow, toggle_toolset},
    effort::{EffortSelector, step_effort},
    limit::{LimitField, SessionKey},
    route_picker::{Chosen, RoutePicker, Scope},
    routes::{KnownRoutes, effort_on_route, route_text},
    text::{TextEdit, clean_text},
};
use crate::profiles_editor::RawEdit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Description,
    /// The command that runs on the joined work; empty when there is none.
    Check,
    Id,
    Title,
    Prompt,
    ExpectedResult,
    /// The model and the provider that serves it, chosen together.
    Route,
    Effort,
    Dependencies,
    Toolsets,
}

impl Field {
    const PLAN: &[Self] = &[Self::Name, Self::Description, Self::Check];
    const NODE: &[Self] = &[
        Self::Id,
        Self::Title,
        Self::Prompt,
        Self::ExpectedResult,
        Self::Route,
        Self::Effort,
        Self::Dependencies,
        Self::Toolsets,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Description => "Description",
            Self::Check => "Check",
            Self::Id => "Assignment ID",
            Self::Title => "Title",
            Self::Prompt => "Prompt",
            Self::ExpectedResult => "Expected result",
            Self::Route => "Route",
            Self::Effort => "Reasoning effort",
            Self::Dependencies => "Dependencies",
            Self::Toolsets => "Toolsets",
        }
    }

    pub fn multiline(self) -> bool {
        matches!(
            self,
            Self::Description | Self::Prompt | Self::ExpectedResult
        )
    }

    /// Whether Enter opens a text edit. The other rows open a picker, a selector or a checklist.
    pub fn is_text(self) -> bool {
        !matches!(
            self,
            Self::Route | Self::Effort | Self::Dependencies | Self::Toolsets
        )
    }
}

/// Which assignments a route chosen in the picker is applied to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatchScope {
    #[default]
    ThisAssignment,
    /// Every assignment that had the same route as this one before the change.
    MatchingRoute,
    AllAssignments,
}

impl BatchScope {
    pub const ALL: [Self; 3] = [
        Self::ThisAssignment,
        Self::MatchingRoute,
        Self::AllAssignments,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ThisAssignment => "This assignment",
            Self::MatchingRoute => "Matching route",
            Self::AllAssignments => "All assignments",
        }
    }
}

/// Text handed to the external editor, with what it was taken from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorHandoff {
    /// The assignment the text belongs to, or `None` for a field of the plan itself.
    pub node_id: Option<String>,
    pub field: Field,
    /// The saved-in-memory value of the field when the editor opened.
    pub original_text: String,
    /// What the editor opens: the value, or the unapplied text of an open edit.
    pub text: String,
}

pub enum Decision {
    None,
    Chat,
    Save,
    Approve,
    /// Approve it, and later ones of this session too, each with at most this many tokens.
    ApproveSession(u64),
    OpenEditor(EditorHandoff),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirmation {
    Approve,
    /// A yes for the whole session. The limit is asked for first.
    ApproveSession,
    RemoveAssignment,
}

pub struct Editor {
    pub(super) plan: HivecodePlan,
    pub(super) dirty: bool,
    pub(super) status: Option<String>,
    page: usize,
    field: usize,
    edit: Option<TextEdit>,
    overlay: Option<Overlay>,
    confirmation: Option<Confirmation>,
    session_key: SessionKey,
    limit: Option<LimitField>,
    /// Taken when the approval opens, so that drawing it reads no prompts.
    shared_files: Vec<SharedFile>,
    graph: Option<PlanGraph>,
    from_graph: bool,
    prices: Option<(String, Arc<PriceBook>)>,
    routes: KnownRoutes,
    /// The upper end of the rollup.
    most_tokens: u64,
    // Page zero holds the rollup. The remaining pages follow the plan's node order.
    estimates: Vec<String>,
}

enum Overlay {
    Route(Box<RoutePicker>),
    Effort(EffortSelector),
    Toolsets(Checklist),
    /// The checklist, with the assignment ID each row stands for.
    Dependencies(Checklist, Vec<String>),
}

#[derive(Clone, Copy, Default)]
struct Estimate {
    tokens: Option<(usize, usize)>,
    dollars: Option<(f64, f64)>,
    /// In a total: how many assignments `dollars` adds up.
    priced: usize,
    /// In a total: how many assignments have no price and are left out of `dollars`.
    unpriced: usize,
}

impl Estimate {
    fn node(node: &PlanNode, price: Option<&Price>) -> Self {
        let input = (node.prompt.len() + node.expected_result.len()).div_ceil(4);
        // Planning allowances, not provider limits or observed usage.
        let low_output = match node.effort.as_str() {
            "none" => 128,
            "minimal" => 256,
            "low" => 512,
            "medium" => 1024,
            "high" => 2048,
            "xhigh" => 4096,
            "max" => 8192,
            "ultra" => 16384,
            _ => return Self::default(),
        };
        let high_output = low_output * 2;
        let rate = |value: &PriceValue| match value {
            PriceValue::Usd(usd) => Some(*usd),
            PriceValue::Free => Some(0.0),
            PriceValue::Unknown => None,
        };
        let dollars = price.and_then(|price| {
            let prompt_cost = input as f64 / 1_000_000.0 * rate(&price.input)?;
            let output_rate = rate(&price.output)?;
            let cost = |tokens: usize| prompt_cost + tokens as f64 / 1_000_000.0 * output_rate;
            Some((cost(low_output), cost(high_output)))
        });
        Self {
            tokens: Some((input + low_output, input + high_output)),
            dollars,
            priced: 0,
            unpriced: 0,
        }
    }

    fn add(&mut self, node: Self) {
        self.tokens = self
            .tokens
            .zip(node.tokens)
            .map(|((lo, hi), (node_lo, node_hi))| (lo + node_lo, hi + node_hi));
        // An assignment without a price is counted, not allowed to hide the others' cost.
        match (&mut self.dollars, node.dollars) {
            (Some((lo, hi)), Some((node_lo, node_hi))) => {
                *lo += node_lo;
                *hi += node_hi;
                self.priced += 1;
            }
            _ => self.unpriced += 1,
        }
    }

    fn text(self) -> String {
        let Some((low, high)) = self.tokens else {
            return "estimate unavailable · check reasoning effort".into();
        };
        let amount = |value: f64| {
            if value > 0.0 && value < 0.0001 {
                "<$0.0001".into()
            } else {
                format!("${value:.4}")
            }
        };
        let money = match self.dollars {
            // A total says how many assignments its dollars leave out. With none priced
            // there is no figure to show at all.
            Some((lo, hi)) if hi.is_finite() && (self.unpriced == 0 || self.priced > 0) => {
                let range = format!("{}–{}", amount(lo), amount(hi));
                if self.unpriced == 0 {
                    range
                } else {
                    format!("{range} + {} unpriced", self.unpriced)
                }
            }
            _ => "unpriced / local".into(),
        };
        format!("estimate {money} · {low}–{high} tokens")
    }
}

impl Editor {
    pub fn new(plan: HivecodePlan) -> Self {
        let mut editor = Self {
            plan,
            dirty: false,
            status: None,
            page: 0,
            field: 0,
            edit: None,
            overlay: None,
            confirmation: None,
            session_key: SessionKey::default(),
            limit: None,
            shared_files: Vec::new(),
            graph: None,
            from_graph: false,
            prices: None,
            routes: KnownRoutes::new(),
            most_tokens: 0,
            estimates: Vec::new(),
        };
        editor.update_estimates();
        editor
    }

    pub(super) fn set_prices(&mut self, profile: &str, prices: Option<Arc<PriceBook>>) {
        self.prices = prices.map(|book| (profile.to_owned(), book));
        self.update_estimates();
    }

    /// Bind the draft to its profile's catalogue, prices and staffing tiers. A catalogue that
    /// lists no route counts as unavailable, so the picker falls back to a typed route.
    pub fn set_catalog(
        &mut self,
        profile: &str,
        catalog: Option<Catalog>,
        prices: Option<Arc<PriceBook>>,
        staffing: Option<StaffingTable>,
    ) {
        self.routes.learn(catalog, staffing);
        self.overlay = None;
        self.set_prices(profile, prices);
    }

    /// The zone rate-limit clocks in the Route picker are printed in.
    pub(super) fn set_zone(&mut self, zone: DisplayZone) {
        self.routes.zone = zone;
    }

    pub(super) fn has_catalog(&self) -> bool {
        self.routes.catalog.is_some()
    }

    fn update_estimates(&mut self) {
        self.estimates.clear();
        let mut total = Estimate {
            tokens: Some((0, 0)),
            dollars: Some((0.0, 0.0)),
            priced: 0,
            unpriced: 0,
        };
        self.estimates.push(String::new());
        for node in &self.plan.nodes {
            let price = self
                .prices
                .as_ref()
                .and_then(|(profile, book)| book.price(profile, &node.provider, &node.model));
            let estimate = Estimate::node(node, price);
            total.add(estimate);
            self.estimates.push(estimate.text());
        }
        self.estimates[0] = total.text();
        self.most_tokens = total.tokens.map_or(0, |(_, most)| most as u64);
    }

    pub fn cost_estimate(&self, page: usize) -> &str {
        &self.estimates[page]
    }

    pub(super) fn cost_lines(&self) -> Vec<String> {
        let mut lines = Vec::with_capacity(self.plan.nodes.len() + 1);
        for (index, node) in self.plan.nodes.iter().enumerate() {
            let after = if node.depends_on.is_empty() {
                String::new()
            } else {
                format!(" · after {}", self.plan.dependencies(node))
            };
            lines.push(format!(
                "{} ({}) · {} on {} · {} effort · tools: {}{after} · {}",
                node.title,
                node.id,
                node.model,
                node.provider,
                node.effort,
                node.toolsets.join(", "),
                self.cost_estimate(index + 1)
            ));
        }
        lines.push(format!("Total {}", self.cost_estimate(0)));
        lines
    }

    pub fn plan(&self) -> &HivecodePlan {
        &self.plan
    }

    pub fn graph(&self) -> Option<&PlanGraph> {
        self.graph.as_ref().filter(|_| !self.from_graph)
    }

    pub fn from_graph(&self) -> bool {
        self.from_graph
    }

    pub(super) fn open_graph(&mut self) {
        if self.page == 0
            && let Some(index) = self.field.checked_sub(Field::PLAN.len())
        {
            self.select_page(index + 1);
        }
        self.from_graph = false;
        if self
            .graph
            .as_ref()
            .is_none_or(|graph| graph.focused().piece != self.page)
        {
            self.graph = Some(plan_graph(&self.plan, self.page));
        }
        if let Err(error) = self.plan.validate() {
            self.status = Some(error);
        }
    }

    pub(super) fn select_graph_row(&mut self, row: usize) {
        if !self.from_graph
            && self.confirmation.is_none()
            && let Some(graph) = self.graph.as_mut()
        {
            graph.select(row);
            let page = graph.focused().piece;
            self.select_page(page);
        }
    }

    /// Page zero is the plan. Each remaining page is one assignment in plan order.
    pub fn page(&self) -> usize {
        self.page
    }

    pub fn fields(&self) -> &'static [Field] {
        if self.page == 0 {
            Field::PLAN
        } else {
            Field::NODE
        }
    }

    pub fn selected(&self) -> usize {
        self.field
    }

    pub fn field(&self) -> Option<Field> {
        self.fields().get(self.field).copied()
    }

    fn row_count(&self) -> usize {
        self.fields().len()
            + if self.page == 0 {
                self.plan.nodes.len()
            } else {
                0
            }
    }

    pub fn value(&self, field: Field) -> String {
        if self.page == 0 {
            return match field {
                Field::Name => self.plan.name.clone(),
                Field::Description => self.plan.description.clone(),
                Field::Check => self.plan.check.clone().unwrap_or_default(),
                _ => String::new(),
            };
        }
        let node = &self.plan.nodes[self.page - 1];
        match field {
            Field::Id => node.id.clone(),
            Field::Title => node.title.clone(),
            Field::Prompt => node.prompt.clone(),
            Field::ExpectedResult => node.expected_result.clone(),
            Field::Route => self.route_label(self.page),
            Field::Effort => self
                .routes
                .effort_label(&node.provider, &node.model, &node.effort),
            Field::Dependencies => node.depends_on.join(", "),
            Field::Toolsets => node.toolsets.join(", "),
            _ => String::new(),
        }
    }

    pub fn edit(&self) -> Option<(&str, usize)> {
        self.edit
            .as_ref()
            .map(|edit| (edit.text.as_str(), edit.caret))
    }

    /// `<model> on <provider>` for an assignment page, marked when the loaded catalogue does
    /// not list it. Nothing is marked while the catalogue is unavailable.
    pub fn route_label(&self, page: usize) -> String {
        page.checked_sub(1)
            .and_then(|index| self.plan.nodes.get(index))
            .map_or_else(String::new, |node| {
                self.routes.label(&node.model, &node.provider)
            })
    }

    /// Where an assignment runs: toolsets that change files need their own worktree.
    pub fn isolation_mode(&self, page: usize) -> &'static str {
        let needs_worktree = page
            .checked_sub(1)
            .and_then(|index| self.plan.nodes.get(index))
            .is_some_and(|node| {
                node.toolsets
                    .iter()
                    .any(|tool| tool == "file" || tool == "terminal")
            });
        if needs_worktree {
            "worktree"
        } else {
            "in-place"
        }
    }

    /// The open Route picker, in the shape the shared picker frame draws.
    pub fn route_picker_view(&self) -> Option<PickerView<'_>> {
        match &self.overlay {
            Some(Overlay::Route(picker)) => Some(picker.view()),
            _ => None,
        }
    }

    /// The scope a route chosen now would apply to.
    pub fn batch_scope(&self) -> BatchScope {
        match &self.overlay {
            Some(Overlay::Route(picker)) => BatchScope::ALL[picker.scope()],
            _ => BatchScope::default(),
        }
    }

    /// How many assignments the open Route picker would change, in words.
    pub fn route_scope_note(&self) -> Option<&str> {
        match &self.overlay {
            Some(Overlay::Route(picker)) => Some(picker.note()),
            _ => None,
        }
    }

    /// True while the Route picker has no catalogue and takes a route typed by hand.
    pub fn route_is_typed(&self) -> bool {
        matches!(self.overlay, Some(Overlay::Route(_))) && self.routes.catalog.is_none()
    }

    pub fn effort_selector(&self) -> Option<&EffortSelector> {
        match &self.overlay {
            Some(Overlay::Effort(selector)) => Some(selector),
            _ => None,
        }
    }

    pub fn toolsets_checklist(&self) -> Option<&Checklist> {
        match &self.overlay {
            Some(Overlay::Toolsets(list)) => Some(list),
            _ => None,
        }
    }

    pub fn dependencies_checklist(&self) -> Option<&Checklist> {
        match &self.overlay {
            Some(Overlay::Dependencies(list, _)) => Some(list),
            _ => None,
        }
    }

    pub fn confirmation(&self) -> Option<Confirmation> {
        self.confirmation
    }

    /// Whether the open approval takes a yes for the session.
    pub fn offers_session(&self) -> bool {
        self.session_key.is_offered()
    }

    /// The token limit that a yes for the session asks for.
    pub fn limit(&self) -> Option<&LimitField> {
        self.limit
            .as_ref()
            .filter(|_| self.confirmation == Some(Confirmation::ApproveSession))
    }

    /// How many agents the plan has, and the upper end of its estimate.
    pub(crate) fn size(&self) -> Size {
        Size {
            assignments: self.plan.nodes.len(),
            tokens: self.most_tokens,
        }
    }

    /// The limit to propose for each plan of a session that starts with this one.
    pub(crate) fn proposal(&self) -> Proposal {
        propose(Some(self.size()), self.routes.budget)
    }

    /// Files that assignments may both change at the same time, while the approval is open.
    pub fn shared_files(&self) -> &[SharedFile] {
        &self.shared_files
    }

    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    pub fn dirty(&self) -> bool {
        self.dirty
    }

    pub(super) fn refresh(&mut self, plan: HivecodePlan) {
        let selected = self
            .page
            .checked_sub(1)
            .map(|index| &self.plan.nodes[index].id);
        let overview_selection = (self.page == 0)
            .then(|| self.field.checked_sub(Field::PLAN.len()))
            .flatten()
            .map(|index| &self.plan.nodes[index].id);
        self.page = selected
            .and_then(|id| plan.nodes.iter().position(|node| &node.id == id))
            .map_or(0, |index| index + 1);
        self.field = overview_selection
            .and_then(|id| plan.nodes.iter().position(|node| &node.id == id))
            .map_or(self.field.min(self.fields().len() - 1), |index| {
                index + Field::PLAN.len()
            });
        self.plan = plan;
        self.update_estimates();
        if self.graph.is_some() {
            self.graph = Some(plan_graph(&self.plan, self.page));
        }
        self.dirty = false;
        self.status = None;
        self.edit = None;
        self.overlay = None;
        self.confirmation = None;
    }

    pub(super) fn paste(&mut self, text: &str) {
        if let Some(Overlay::Route(picker)) = self.overlay.as_mut() {
            picker.insert(&self.routes, text);
            return;
        }
        let multiline = self.field().is_some_and(Field::multiline);
        if let Some(edit) = self.edit.as_mut() {
            edit.insert(text, multiline);
        }
    }

    pub fn key(&mut self, key: InputKey) -> Decision {
        use InputCode::*;
        if key.alt || key.super_key || key.other {
            return Decision::None;
        }
        if self.confirmation == Some(Confirmation::ApproveSession)
            && let Some(limit) = self.limit.as_mut()
        {
            match limit.key(key) {
                Answer::Closed => self.confirmation = Some(Confirmation::Approve),
                Answer::Chosen(tokens) => {
                    self.confirmation = None;
                    return Decision::ApproveSession(tokens);
                }
                _ => {}
            }
        } else if let Some(confirmation) = self.confirmation {
            match (key.ctrl, key.code) {
                _ if confirmation == Confirmation::Approve && self.session_key.is(key) => {
                    self.limit = Some(LimitField::new(self.proposal()));
                    self.confirmation = Some(Confirmation::ApproveSession);
                }
                (false, Esc) => self.confirmation = None,
                (false, Enter) => {
                    self.confirmation = None;
                    if confirmation == Confirmation::Approve {
                        return Decision::Approve;
                    }
                    let graph_open = self.graph().is_some();
                    self.plan.nodes.remove(self.page - 1);
                    self.select_page(self.page.min(self.plan.nodes.len()));
                    self.changed();
                    if graph_open {
                        self.open_graph();
                    }
                }
                _ => {}
            }
        } else if self.overlay.is_some() {
            self.overlay_key(key);
        } else if let Some(field) = self.field().filter(|_| self.edit.is_some()) {
            match (key.ctrl, key.code) {
                (false, Esc) => self.edit = None,
                (false, Tab) => {
                    self.commit_field(field);
                }
                (false, Enter) if !field.multiline() => {
                    self.commit_field(field);
                }
                // Saving never approves: a refused edit keeps its reason and stays unsaved.
                (true, Char('s')) => {
                    if self.commit_field(field) {
                        return Decision::Save;
                    }
                }
                (true, Char('e')) if field.multiline() => return self.open_editor(field),
                (true, Char('e')) => self.status = Some(EDITOR_FIELDS.into()),
                _ => {
                    if let Some(edit) = self.edit.as_mut() {
                        edit.key(key, field.multiline());
                    }
                }
            }
        } else {
            match (key.ctrl, key.code) {
                (false, Esc) if self.from_graph => self.open_graph(),
                (false, Esc) => return Decision::Chat,
                (true, Char('s')) => return Decision::Save,
                (true, Char('a')) if self.dirty => {
                    self.status = Some("Save your edits with Ctrl+S before approval.".into());
                }
                (true, Char('a')) => {
                    self.shared_files = self.plan.shared_files();
                    self.session_key = SessionKey::default();
                    self.confirmation = Some(Confirmation::Approve);
                }
                (true, Char('n')) => {
                    self.from_graph |= self.graph.is_some();
                    self.add_assignment();
                }
                (true, Char('d')) if self.page > 0 => {
                    self.confirmation = Some(Confirmation::RemoveAssignment);
                }
                (true, Char('e')) if self.graph().is_none() => {
                    match self.field().filter(|field| field.multiline()) {
                        Some(field) => return self.open_editor(field),
                        None => self.status = Some(EDITOR_FIELDS.into()),
                    }
                }
                (false, Char('g' | 'G')) if self.graph().is_none() => self.open_graph(),
                (false, _) if self.graph().is_some() => self.graph_key(key.code),
                (false, Left | Right) if self.field() == Some(Field::Effort) => {
                    self.step_effort(key.code == Right);
                }
                (false, Left | PageUp | Char('[')) if self.page == 1 => self.overview(),
                (false, Left | PageUp | Char('[')) => {
                    self.select_page(self.page.saturating_sub(1));
                }
                (false, Right | PageDown | Char(']')) => {
                    self.select_page((self.page + 1).min(self.plan.nodes.len()));
                }
                (false, Home) if self.page > 0 => self.overview(),
                (false, Up) | (false, Tab) if key.shift || key.code == Up => {
                    self.field = self.field.checked_sub(1).unwrap_or(self.row_count() - 1);
                }
                (false, Down | Tab) => self.field = (self.field + 1) % self.row_count(),
                (false, Enter) => self.open_row(),
                (false, Char(' '))
                    if matches!(self.field(), Some(Field::Toolsets | Field::Dependencies)) =>
                {
                    self.open_row();
                }
                _ => {}
            }
        }
        Decision::None
    }

    fn graph_key(&mut self, code: InputCode) {
        let Some(graph) = self.graph.as_mut() else {
            return;
        };
        match code {
            InputCode::Up | InputCode::Down => graph.vertical(code == InputCode::Down),
            InputCode::Left | InputCode::Right => graph.horizontal(code == InputCode::Right),
            InputCode::Home => graph.select(0),
            InputCode::Enter => {
                self.from_graph = true;
                return;
            }
            InputCode::Char('g' | 'G' | 'p') => {
                self.graph = None;
                return;
            }
            _ => return,
        }
        let page = graph.focused().piece;
        self.select_page(page);
    }

    fn select_page(&mut self, page: usize) {
        if self.page != page {
            self.page = page;
            self.field = 0;
        }
    }

    fn overview(&mut self) {
        let previous = self.page;
        self.select_page(0);
        self.field = Field::PLAN.len() + previous - 1;
    }

    fn add_assignment(&mut self) {
        let model = self.plan.nodes.last();
        let id = (1..)
            .map(|number| format!("assignment-{number}"))
            .find(|id| self.plan.nodes.iter().all(|node| node.id != *id));
        let Some(id) = id else { return };
        self.plan.nodes.push(PlanNode {
            id,
            title: String::new(),
            prompt: String::new(),
            expected_result: String::new(),
            model: model.map_or_else(String::new, |node| node.model.clone()),
            provider: model.map_or_else(String::new, |node| node.provider.clone()),
            effort: model.map_or_else(String::new, |node| node.effort.clone()),
            depends_on: Vec::new(),
            toolsets: model.map_or_else(Vec::new, |node| node.toolsets.clone()),
        });
        self.select_page(self.plan.nodes.len());
        self.field = 1;
        self.edit = Some(TextEdit::new(String::new()));
        self.changed();
    }

    /// Apply the open text edit. False means the edit was refused and the reason is the status.
    fn commit_field(&mut self, field: Field) -> bool {
        let Some(edit) = self.edit.take() else {
            return true;
        };
        if edit.text == self.value(field) {
            return true;
        }
        let text = edit.text;
        match field {
            Field::Name => self.plan.name = text,
            Field::Description => self.plan.description = text,
            Field::Check => {
                let check = text.trim();
                self.plan.check = (!check.is_empty()).then(|| check.to_owned());
            }
            Field::Id if !self.rename_assignment(&text) => return false,
            Field::Id => {}
            Field::Title => self.plan.nodes[self.page - 1].title = text,
            Field::Prompt => self.plan.nodes[self.page - 1].prompt = text,
            Field::ExpectedResult => self.plan.nodes[self.page - 1].expected_result = text,
            Field::Route | Field::Effort | Field::Dependencies | Field::Toolsets => return false,
        }
        self.changed();
        true
    }

    /// Open the control of the selected row: a text edit, a picker, a selector or a checklist.
    fn open_row(&mut self) {
        match self.field() {
            Some(Field::Route) => self.open_route_picker(),
            Some(Field::Effort) => self.open_effort_selector(),
            Some(Field::Toolsets) => {
                let chosen = &self.plan.nodes[self.page - 1].toolsets;
                self.overlay = Some(Overlay::Toolsets(Checklist::toolsets(chosen, 0)));
            }
            Some(Field::Dependencies) => {
                let (list, ids) = self.dependency_rows(0);
                if list.rows.is_empty() {
                    self.status =
                        Some("Add another assignment before choosing dependencies.".into());
                } else {
                    self.overlay = Some(Overlay::Dependencies(list, ids));
                }
            }
            Some(field) => self.edit = Some(TextEdit::new(self.value(field))),
            None => self.select_page(self.field - Field::PLAN.len() + 1),
        }
    }

    fn open_editor(&mut self, field: Field) -> Decision {
        let original_text = self.value(field);
        let text = self
            .edit
            .as_ref()
            .map_or_else(|| original_text.clone(), |edit| edit.text.clone());
        Decision::OpenEditor(EditorHandoff {
            node_id: self
                .page
                .checked_sub(1)
                .map(|index| self.plan.nodes[index].id.clone()),
            field,
            original_text,
            text,
        })
    }

    /// What to say about an external edit that no draft can take: a lost edit, the editor's
    /// own failure, or nothing when the editor changed nothing.
    pub(crate) fn lost_edit_notice(result: RawEdit) -> Option<String> {
        match result {
            RawEdit::Changed(_) => Some(STALE_EDIT.into()),
            RawEdit::Failed(reason) => Some(reason),
            RawEdit::Unchanged => None,
        }
    }

    /// Apply what the external editor returned, unless the field moved on while it was open.
    /// The assignment is found by ID, never by page, because the draft may have been replaced.
    pub(super) fn editor_returned(
        &mut self,
        node_id: Option<&str>,
        field: Field,
        original_text: &str,
        result: RawEdit,
    ) {
        // A failed or untouched edit has nothing to apply, wherever the plan is now.
        let text = match result {
            RawEdit::Failed(reason) => {
                self.status = Some(reason);
                return;
            }
            RawEdit::Unchanged => {
                self.status = Some(NO_EDIT.into());
                return;
            }
            RawEdit::Changed(text) => clean_text(&text, true),
        };
        let index = node_id.map(|id| self.plan.nodes.iter().position(|node| node.id == id));
        // An open edit of the same field holds the text the editor was given, which the
        // returned text now replaces.
        let page = index.flatten().map_or(0, |index| index + 1);
        let open_here = self.page == page && self.field() == Some(field);
        let current = match (index, field) {
            (None, Field::Description) => Some(&mut self.plan.description),
            (Some(Some(index)), Field::Prompt) => Some(&mut self.plan.nodes[index].prompt),
            (Some(Some(index)), Field::ExpectedResult) => {
                Some(&mut self.plan.nodes[index].expected_result)
            }
            _ => None,
        };
        let Some(current) = current.filter(|current| current.as_str() == original_text) else {
            self.status = Some(STALE_EDIT.into());
            return;
        };
        if text == *current {
            // The editor handed back the committed text, so unfinished typing in the open
            // edit goes with it instead of staying on screen as if it were still pending.
            if open_here {
                self.edit = None;
            }
            self.status = Some(NO_EDIT.into());
            return;
        }
        if text.len() > MAX_BYTES as usize {
            self.status = Some("The edited text is larger than 1 MiB; nothing was applied.".into());
            return;
        }
        *current = text;
        if open_here {
            self.edit = None;
        }
        self.changed();
        self.status = Some("Applied the edit. Ctrl+S saves it.".into());
    }

    /// Step the selected assignment's effort along the levels its route offers, stopping at
    /// either end.
    fn step_effort(&mut self, up: bool) {
        let node = &self.plan.nodes[self.page - 1];
        let Some(levels) = self.routes.effort_levels(&node.provider, &node.model) else {
            self.status = Some(EFFORT_KEPT.into());
            return;
        };
        if let Some(level) = step_effort(&levels, &node.effort, up) {
            self.set_effort(level);
        }
    }

    fn set_effort(&mut self, level: Effort) {
        let node = &mut self.plan.nodes[self.page - 1];
        if node.effort != level.as_wire() {
            node.effort = level.as_wire().to_owned();
            self.changed();
        }
    }

    fn open_effort_selector(&mut self) {
        let node = &self.plan.nodes[self.page - 1];
        let levels = self.routes.effort_levels(&node.provider, &node.model);
        match EffortSelector::new(levels, &node.effort) {
            Some(selector) => self.overlay = Some(Overlay::Effort(selector)),
            None => self.status = Some(EFFORT_KEPT.into()),
        }
    }

    fn overlay_key(&mut self, key: InputKey) {
        match &mut self.overlay {
            Some(Overlay::Route(picker)) => match picker.key(&self.routes, key) {
                Answer::Open => {}
                Answer::Closed => self.overlay = None,
                Answer::Chosen(route) => self.apply_route(route),
                Answer::Refused(reason) => self.status = Some(reason.into()),
            },
            Some(Overlay::Effort(selector)) => match selector.key(key) {
                Answer::Closed => self.overlay = None,
                Answer::Chosen(level) => {
                    self.overlay = None;
                    self.set_effort(level);
                }
                Answer::Open | Answer::Refused(_) => {}
            },
            Some(Overlay::Toolsets(list)) => match list.key(key) {
                Answer::Closed => self.overlay = None,
                Answer::Chosen(row) => self.toggle_toolset(row),
                Answer::Open | Answer::Refused(_) => {}
            },
            Some(Overlay::Dependencies(list, _)) => match list.key(key) {
                Answer::Closed => self.overlay = None,
                Answer::Chosen(row) => self.toggle_dependency(row),
                Answer::Open | Answer::Refused(_) => {}
            },
            None => {}
        }
    }

    /// Toggle one toolset, keeping at least one.
    fn toggle_toolset(&mut self, row: usize) {
        let node = &mut self.plan.nodes[self.page - 1];
        let next = toggle_toolset(&node.toolsets, row);
        if next.is_empty() {
            self.status = Some("An assignment needs at least one toolset.".into());
            return;
        }
        self.overlay = Some(Overlay::Toolsets(Checklist::toolsets(&next, row)));
        node.toolsets = next;
        self.changed();
    }

    /// The other assignments, then any dependency that names none of them. An unchecked row
    /// is blocked when that assignment already waits for this one, directly or through others.
    fn dependency_rows(&self, selected: usize) -> (Checklist, Vec<String>) {
        let index = self.page - 1;
        let node = &self.plan.nodes[index];
        let mut dependents: std::collections::HashMap<&str, Vec<&str>> =
            std::collections::HashMap::new();
        for other in &self.plan.nodes {
            for dependency in &other.depends_on {
                dependents
                    .entry(dependency.as_str())
                    .or_default()
                    .push(other.id.as_str());
            }
        }
        let mut waiting = HashSet::new();
        let mut pending = vec![node.id.as_str()];
        while let Some(id) = pending.pop() {
            for dependent in dependents.get(id).into_iter().flatten() {
                if waiting.insert(*dependent) {
                    pending.push(dependent);
                }
            }
        }
        let mut rows = Vec::new();
        let mut ids = Vec::new();
        for (position, other) in self.plan.nodes.iter().enumerate() {
            if position == index {
                continue;
            }
            let checked = node.depends_on.contains(&other.id);
            rows.push(ChecklistRow {
                label: if other.title.is_empty() {
                    other.id.clone()
                } else {
                    format!("{} · {}", other.id, other.title)
                },
                checked,
                blocked: !checked && waiting.contains(other.id.as_str()),
            });
            ids.push(other.id.clone());
        }
        for dependency in &node.depends_on {
            if !ids.contains(dependency) {
                let reason = if *dependency == node.id {
                    "this assignment itself"
                } else {
                    "not in this plan"
                };
                rows.push(ChecklistRow {
                    label: format!("{dependency} · {reason}"),
                    checked: true,
                    blocked: false,
                });
                ids.push(dependency.clone());
            }
        }
        let selected = selected.min(rows.len().saturating_sub(1));
        (Checklist { rows, selected }, ids)
    }

    fn toggle_dependency(&mut self, row: usize) {
        let Some(Overlay::Dependencies(list, ids)) = &self.overlay else {
            return;
        };
        let (Some(entry), Some(id)) = (list.rows.get(row), ids.get(row)) else {
            return;
        };
        if entry.blocked {
            self.status = Some(format!(
                "{id} already waits for this assignment; adding it would create a cycle."
            ));
            return;
        }
        let (id, checked) = (id.clone(), entry.checked);
        let node = &mut self.plan.nodes[self.page - 1];
        if checked {
            node.depends_on.retain(|dependency| *dependency != id);
        } else {
            node.depends_on.push(id);
        }
        self.changed();
        let (list, ids) = self.dependency_rows(row);
        self.overlay = (!list.rows.is_empty()).then_some(Overlay::Dependencies(list, ids));
    }

    fn open_route_picker(&mut self) {
        let node = &self.plan.nodes[self.page - 1];
        let scopes = BatchScope::ALL.map(|scope| {
            let targets = self.route_targets(scope).len();
            let plural = if targets == 1 { "" } else { "s" };
            Scope {
                label: scope.label(),
                reach: format!("{targets} assignment{plural}"),
            }
        });
        self.overlay = Some(Overlay::Route(Box::new(RoutePicker::new(
            &self.routes,
            "plan",
            (&node.model, &node.provider),
            scopes.into(),
        ))));
    }

    /// The assignments a route chosen from this page would change.
    fn route_targets(&self, scope: BatchScope) -> Vec<usize> {
        let index = self.page - 1;
        let node = &self.plan.nodes[index];
        match scope {
            BatchScope::ThisAssignment => vec![index],
            BatchScope::MatchingRoute => self
                .plan
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, other)| other.model == node.model && other.provider == node.provider)
                .map(|(position, _)| position)
                .collect(),
            BatchScope::AllAssignments => (0..self.plan.nodes.len()).collect(),
        }
    }

    /// Set the route on every assignment in scope as one change. A tier's effort is applied
    /// first, then each effort moves to the nearest level its new route offers.
    fn apply_route(&mut self, route: Chosen) {
        let Chosen {
            model,
            provider,
            effort: tier_effort,
            scope,
        } = route;
        let levels = self.routes.effort_levels(&provider, &model);
        let mut changed = 0;
        for index in self.route_targets(BatchScope::ALL[scope]) {
            let node = &mut self.plan.nodes[index];
            let effort = effort_on_route(levels.as_deref(), tier_effort, &node.effort);
            if node.model != model || node.provider != provider || node.effort != effort {
                node.model.clone_from(&model);
                node.provider.clone_from(&provider);
                node.effort = effort;
                changed += 1;
            }
        }
        self.overlay = None;
        if changed == 0 {
            self.status = Some("The route is already set.".into());
            return;
        }
        self.changed();
        let plural = if changed == 1 { "" } else { "s" };
        self.status = Some(format!(
            "Set {} on {changed} assignment{plural}.",
            route_text(&model, &provider)
        ));
    }

    fn rename_assignment(&mut self, id: &str) -> bool {
        if id.is_empty() || self.plan.nodes.iter().any(|node| node.id == id) {
            self.status = Some("Choose a unique, nonempty assignment ID.".into());
            return false;
        }
        let previous = std::mem::replace(&mut self.plan.nodes[self.page - 1].id, id.to_owned());
        for dependency in self
            .plan
            .nodes
            .iter_mut()
            .flat_map(|node| &mut node.depends_on)
        {
            if *dependency == previous {
                id.clone_into(dependency);
            }
        }
        true
    }

    fn changed(&mut self) {
        self.update_estimates();
        self.graph = None;
        self.dirty = true;
        self.status = None;
    }
}

const EFFORT_KEPT: &str = "This route does not offer reasoning effort. The stored value is kept.";
const EDITOR_FIELDS: &str =
    "Ctrl+E opens the Description, Prompt or Expected result in your editor.";
const NO_EDIT: &str = "The editor made no changes.";
pub(super) const STALE_EDIT: &str =
    "The plan changed while the editor was open. The edit was not applied.";
