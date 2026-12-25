use std::{collections::HashSet, sync::Arc};
use talaria_core::models::{
    BrowseCounts, BrowseView, Catalog, CatalogKind, DisplayZone, Effort, ListScope, PickerRow,
    PickerView, RowKey as RouteKey, browse_rows,
};
use talaria_workflow::{
    hivecode_plan::{HivecodePlan, PlanNode, SharedFile},
    staffing::{Price, PriceBook, PriceValue, StaffingTable},
};

use super::graph::{PlanGraph, plan_graph};
use crate::app::{InputCode, InputKey};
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

    fn step(self, backwards: bool) -> Self {
        let index = Self::ALL
            .iter()
            .position(|scope| *scope == self)
            .unwrap_or(0);
        Self::ALL[(index + if backwards { 2 } else { 1 }) % Self::ALL.len()]
    }
}

/// The toolsets a plan may name, in the order the checklist lists them.
pub const TOOLSETS: [&str; 4] = ["file", "terminal", "web", "todo"];

/// The keys of the Route picker, for its footer.
const ROUTE_HINTS: &str =
    "↑↓ Move · Enter Apply · Tab Scope · Type to filter\nCtrl+U Clear · Ctrl+B Scope · Esc Close";

/// The longest filter or typed route the picker keeps, in bytes.
const ROUTE_TEXT_MAX: usize = 256;

/// The bounded effort selector. `levels` holds only what the route offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffortSelector {
    pub levels: Vec<Effort>,
    pub selected: usize,
}

/// A checklist of toolsets or of the assignments this one can wait for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checklist {
    pub rows: Vec<ChecklistRow>,
    pub selected: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecklistRow {
    pub label: String,
    pub checked: bool,
    /// Checking this row would make the plan's dependencies circular.
    pub blocked: bool,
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
    OpenEditor(EditorHandoff),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirmation {
    Approve,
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
    /// Taken when the approval opens, so that drawing it reads no prompts.
    shared_files: Vec<SharedFile>,
    graph: Option<PlanGraph>,
    from_graph: bool,
    prices: Option<(String, Arc<PriceBook>)>,
    /// The catalogue of the profile this draft belongs to. `None` while it is unavailable.
    catalog: Option<Catalog>,
    /// Every `(provider, model)` the catalogue lists under a signed-in provider.
    listed: HashSet<(String, String)>,
    tiers: Vec<Tier>,
    zone: DisplayZone,
    // Page zero holds the rollup. The remaining pages follow the plan's node order.
    estimates: Vec<String>,
}

/// One `[tiers.<name>]` preset of the staffing table.
struct Tier {
    name: String,
    model: String,
    provider: String,
    effort: Option<Effort>,
}

enum Overlay {
    Route(RoutePicker),
    Effort(EffortSelector),
    Toolsets(Checklist),
    /// The checklist, with the assignment ID each row stands for.
    Dependencies(Checklist, Vec<String>),
}

struct RoutePicker {
    rows: Vec<PickerRow>,
    /// What Enter does on the row at the same index. `None` rows cannot be selected.
    choices: Vec<Option<RouteChoice>>,
    selected: Option<usize>,
    /// The filter while a catalogue is loaded, or the route typed by hand without one.
    text: String,
    scope: BatchScope,
    banner: Option<String>,
    details: Vec<String>,
    current: String,
    note: String,
    counts: BrowseCounts,
}

#[derive(Clone)]
enum RouteChoice {
    Route { model: String, provider: String },
    Tier(usize),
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
            shared_files: Vec::new(),
            graph: None,
            from_graph: false,
            prices: None,
            catalog: None,
            listed: HashSet::new(),
            tiers: Vec::new(),
            zone: DisplayZone { minutes_east: 0 },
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
        self.listed = catalog
            .iter()
            .flat_map(|catalog| catalog.rows(&[], self.zone))
            .filter(|row| row.kind == CatalogKind::Model)
            .map(|row| (row.provider_slug, row.model))
            .collect();
        self.catalog = catalog.filter(|_| !self.listed.is_empty());
        self.tiers = staffing
            .into_iter()
            .flat_map(|table| table.tiers)
            .map(|(name, tier)| Tier {
                name,
                model: tier.model,
                provider: tier.provider,
                effort: tier.effort.and_then(|effort| {
                    serde_json::to_value(effort)
                        .ok()
                        .and_then(|wire| wire.as_str().and_then(Effort::parse))
                }),
            })
            .collect();
        self.overlay = None;
        self.set_prices(profile, prices);
    }

    /// The zone rate-limit clocks in the Route picker are printed in.
    pub(super) fn set_zone(&mut self, zone: DisplayZone) {
        self.zone = zone;
    }

    pub(super) fn has_catalog(&self) -> bool {
        self.catalog.is_some()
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
            Field::Effort => match self.effort_levels(&node.provider, &node.model) {
                Some(_) => node.effort.clone(),
                None if node.effort.is_empty() => EFFORT_NOT_OFFERED.to_owned(),
                None => format!("{} · {EFFORT_NOT_OFFERED}", node.effort),
            },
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
        let Some(node) = page
            .checked_sub(1)
            .and_then(|index| self.plan.nodes.get(index))
        else {
            return String::new();
        };
        let route = route_text(&node.model, &node.provider);
        let unlisted = self.catalog.is_some()
            && !node.model.is_empty()
            && !node.provider.is_empty()
            && !self
                .listed
                .contains(&(node.provider.clone(), node.model.clone()));
        if unlisted {
            format!("{route} · not listed")
        } else {
            route
        }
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
        let Some(Overlay::Route(picker)) = &self.overlay else {
            return None;
        };
        Some(PickerView {
            browse: Some(BrowseView {
                scope: ListScope::Configured,
                counts: picker.counts,
                details: &picker.details,
                details_open: false,
                details_scroll: 0,
                current: Some(&picker.current),
            }),
            title: "Route",
            filter: &picker.text,
            effort: "",
            hints: ROUTE_HINTS,
            refreshing: false,
            rows: &picker.rows,
            selected: picker.selected,
            banner: picker.banner.as_deref(),
        })
    }

    /// The scope a route chosen now would apply to.
    pub fn batch_scope(&self) -> BatchScope {
        match &self.overlay {
            Some(Overlay::Route(picker)) => picker.scope,
            _ => BatchScope::default(),
        }
    }

    /// How many assignments the open Route picker would change, in words.
    pub fn route_scope_note(&self) -> Option<&str> {
        match &self.overlay {
            Some(Overlay::Route(picker)) => Some(&picker.note),
            _ => None,
        }
    }

    /// True while the Route picker has no catalogue and takes a route typed by hand.
    pub fn route_is_typed(&self) -> bool {
        matches!(self.overlay, Some(Overlay::Route(_))) && self.catalog.is_none()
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
        if matches!(self.overlay, Some(Overlay::Route(_))) {
            self.route_type(text);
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
        if let Some(confirmation) = self.confirmation {
            match (key.ctrl, key.code) {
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
            Some(Field::Toolsets) => self.overlay = Some(Overlay::Toolsets(self.toolset_rows(0))),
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
        if text.len() > super::MAX_BYTES as usize {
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

    /// The levels the route offers, low to high. `None` means the route takes no effort at
    /// all; a route the catalogue does not describe keeps the whole ladder.
    fn effort_levels(&self, provider: &str, model: &str) -> Option<Vec<Effort>> {
        let Some(caps) = self
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.capabilities(provider, model))
        else {
            return Some(Effort::ALL.to_vec());
        };
        if !caps.reasoning {
            return None;
        }
        let named: Vec<Effort> = caps
            .reasoning_efforts
            .iter()
            .flatten()
            .filter_map(|level| Effort::parse(level))
            .collect();
        Some(
            Effort::ALL
                .into_iter()
                .filter(|level| named.is_empty() || named.contains(level))
                .filter(|level| *level != Effort::None || caps.can_disable_reasoning != Some(false))
                .collect(),
        )
    }

    /// Step the selected assignment's effort along the levels its route offers, stopping at
    /// either end.
    fn step_effort(&mut self, up: bool) {
        let node = &self.plan.nodes[self.page - 1];
        let Some(levels) = self.effort_levels(&node.provider, &node.model) else {
            self.status = Some(EFFORT_KEPT.into());
            return;
        };
        let next = match Effort::parse(&node.effort) {
            Some(current) if up => levels.iter().copied().find(|level| *level > current),
            Some(current) => levels.iter().rev().copied().find(|level| *level < current),
            None => levels.first().copied(),
        };
        if let Some(level) = next {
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
        match self.effort_levels(&node.provider, &node.model) {
            Some(levels) if !levels.is_empty() => {
                let selected = Effort::parse(&node.effort)
                    .map(|effort| clamp_effort(&levels, effort))
                    .and_then(|effort| levels.iter().position(|level| *level == effort))
                    .unwrap_or(0);
                self.overlay = Some(Overlay::Effort(EffortSelector { levels, selected }));
            }
            _ => self.status = Some(EFFORT_KEPT.into()),
        }
    }

    fn overlay_key(&mut self, key: InputKey) {
        match self.overlay {
            Some(Overlay::Route(_)) => self.route_key(key),
            Some(Overlay::Effort(_)) => self.effort_key(key),
            Some(Overlay::Toolsets(_) | Overlay::Dependencies(..)) => self.checklist_key(key),
            None => {}
        }
    }

    fn effort_key(&mut self, key: InputKey) {
        use InputCode::*;
        let Some(Overlay::Effort(selector)) = &mut self.overlay else {
            return;
        };
        match (key.ctrl, key.code) {
            (false, Esc) => self.overlay = None,
            (false, Up | Left) => selector.selected = selector.selected.saturating_sub(1),
            (false, Down | Right) => {
                selector.selected = (selector.selected + 1).min(selector.levels.len() - 1);
            }
            (false, Enter) => {
                let level = selector.levels[selector.selected];
                self.overlay = None;
                self.set_effort(level);
            }
            _ => {}
        }
    }

    fn checklist_key(&mut self, key: InputKey) {
        use InputCode::*;
        let (list, dependencies) = match &mut self.overlay {
            Some(Overlay::Toolsets(list)) => (list, false),
            Some(Overlay::Dependencies(list, _)) => (list, true),
            _ => return,
        };
        match (key.ctrl, key.code) {
            (false, Esc | Enter) => self.overlay = None,
            (false, Up) => list.selected = list.selected.saturating_sub(1),
            (false, Down) => {
                list.selected = (list.selected + 1).min(list.rows.len().saturating_sub(1));
            }
            (false, Char(' ')) => {
                let row = list.selected;
                if dependencies {
                    self.toggle_dependency(row);
                } else {
                    self.toggle_toolset(row);
                }
            }
            _ => {}
        }
    }

    fn toolset_rows(&self, selected: usize) -> Checklist {
        let node = &self.plan.nodes[self.page - 1];
        Checklist {
            rows: TOOLSETS
                .iter()
                .map(|tool| ChecklistRow {
                    label: (*tool).to_owned(),
                    checked: node.toolsets.iter().any(|chosen| chosen == tool),
                    blocked: false,
                })
                .collect(),
            selected,
        }
    }

    /// Toggle one toolset, keeping the listed order and at least one toolset. Values the
    /// plan format does not know are dropped by the first change.
    fn toggle_toolset(&mut self, row: usize) {
        let Some(tool) = TOOLSETS.get(row).copied() else {
            return;
        };
        let node = &mut self.plan.nodes[self.page - 1];
        let chosen = |candidate: &str| node.toolsets.iter().any(|value| value == candidate);
        let was_chosen = chosen(tool);
        let next: Vec<String> = TOOLSETS
            .iter()
            .filter(|candidate| (**candidate == tool) != chosen(candidate))
            .map(|candidate| (*candidate).to_owned())
            .collect();
        if was_chosen && next.is_empty() {
            self.status = Some("An assignment needs at least one toolset.".into());
            return;
        }
        node.toolsets = next;
        self.changed();
        self.overlay = Some(Overlay::Toolsets(self.toolset_rows(row)));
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
        self.overlay = Some(Overlay::Route(RoutePicker {
            rows: Vec::new(),
            choices: Vec::new(),
            selected: None,
            text: String::new(),
            scope: BatchScope::default(),
            banner: None,
            details: Vec::new(),
            current: route_text(&node.model, &node.provider),
            note: String::new(),
            counts: BrowseCounts::default(),
        }));
        self.rebuild_route_rows(true);
    }

    /// Rebuild the picker's rows for its text: staffing tiers first, then the catalogue.
    /// `on_route` selects the assignment's own route; otherwise the first row Enter can choose.
    fn rebuild_route_rows(&mut self, on_route: bool) {
        let Some(Overlay::Route(mut picker)) = self.overlay.take() else {
            return;
        };
        let node = &self.plan.nodes[self.page - 1];
        let terms: Vec<String> = if self.catalog.is_some() {
            picker
                .text
                .split_whitespace()
                .map(str::to_lowercase)
                .collect()
        } else {
            Vec::new()
        };
        picker.rows.clear();
        picker.choices.clear();
        let tiers: Vec<_> = self
            .tiers
            .iter()
            .enumerate()
            .filter(|(_, tier)| {
                let text = format!("{} {} {}", tier.name, tier.model, tier.provider).to_lowercase();
                terms.iter().all(|term| text.contains(term))
            })
            .collect();
        if !tiers.is_empty() {
            picker.rows.push(PickerRow {
                key: None,
                text: "Staffing tiers".into(),
                badges: Vec::new(),
                price: None,
                effort: None,
                tags: Vec::new(),
                dim: false,
                header: true,
            });
            picker.choices.push(None);
        }
        for (index, tier) in tiers {
            // The shared frame highlights only keyed rows, and its keys have no tier. A tier
            // row borrows the starred-route key; `choices` holds what Enter really does.
            picker.rows.push(PickerRow {
                key: Some(RouteKey::Favourite {
                    provider: tier.provider.clone(),
                    model: tier.model.clone(),
                }),
                text: format!("   {} · {} on {}", tier.name, tier.model, tier.provider),
                badges: Vec::new(),
                price: None,
                effort: tier
                    .effort
                    .map(|effort| format!("effort {}", effort.as_wire())),
                tags: Vec::new(),
                dim: false,
                header: false,
            });
            picker.choices.push(Some(RouteChoice::Tier(index)));
        }
        picker.counts = BrowseCounts::default();
        if let Some(catalog) = &self.catalog {
            let open = self
                .listed
                .iter()
                .map(|(provider, _)| (provider.clone(), true))
                .collect();
            let listed = browse_rows(
                catalog,
                &[],
                self.zone,
                ListScope::Configured,
                &picker.text,
                &open,
                &[],
            );
            picker.counts = listed.counts;
            for mut row in listed.rows {
                let choice = if let Some(RouteKey::Model { provider, model }) = &row.key {
                    // The catalogue marks the session's route. Here the mark means the
                    // route this assignment has now.
                    let assigned = *provider == node.provider && *model == node.model;
                    row.text = format!(" {} {model}", if assigned { "●" } else { " " });
                    row.badges.retain(|badge| badge != "current");
                    if assigned && row.badges.is_empty() {
                        row.badges.push("current".into());
                    }
                    Some(RouteChoice::Route {
                        model: model.clone(),
                        provider: provider.clone(),
                    })
                } else {
                    if row.key.is_none() && row.text.starts_with("No models listed") {
                        row.text = "No models listed for this provider".into();
                    }
                    None
                };
                picker.rows.push(row);
                picker.choices.push(choice);
            }
        }
        let own = picker.choices.iter().position(|choice| {
            matches!(choice, Some(RouteChoice::Route { model, provider })
                if *model == node.model && *provider == node.provider)
        });
        picker.selected = own
            .filter(|_| on_route)
            .or_else(|| picker.choices.iter().position(Option::is_some));
        picker.banner = if self.catalog.is_none() {
            Some(
                "Offline: the model catalogue is unavailable. Routes already in the plan are \
                 kept. Type <model> on <provider> and press Enter to set one by hand."
                    .into(),
            )
        } else if picker.selected.is_some() {
            None
        } else if let Some((model, provider)) = parse_route(&picker.text) {
            Some(format!(
                "No listed route matches. Enter uses {model} on {provider} as typed."
            ))
        } else {
            Some(
                "No listed route matches. Type <model> on <provider> to use an unlisted route."
                    .into(),
            )
        };
        self.overlay = Some(Overlay::Route(picker));
        self.refresh_route_details();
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

    /// Describe the selected row and the scope for the picker's count line and details pane.
    fn refresh_route_details(&mut self) {
        let Some(Overlay::Route(mut picker)) = self.overlay.take() else {
            return;
        };
        let targets = self.route_targets(picker.scope).len();
        let plural = if targets == 1 { "" } else { "s" };
        picker.note = format!("Applies to {targets} assignment{plural} · Tab changes scope");
        let choice = picker
            .selected
            .and_then(|index| picker.choices[index].as_ref());
        let route = match choice {
            Some(RouteChoice::Route { model, provider }) => {
                Some((None, model.as_str(), provider.as_str(), None))
            }
            Some(RouteChoice::Tier(index)) => {
                let tier = &self.tiers[*index];
                Some((
                    Some(tier.name.as_str()),
                    tier.model.as_str(),
                    tier.provider.as_str(),
                    tier.effort,
                ))
            }
            None => None,
        };
        picker.details = match route {
            Some((tier, model, provider, tier_effort)) => {
                let mut lines = Vec::new();
                if let Some(tier) = tier {
                    lines.push(format!("Staffing tier: {tier}"));
                }
                lines.push(format!("Route: {model} on {provider}"));
                if let Some(price) = picker
                    .selected
                    .and_then(|index| picker.rows[index].price.as_ref())
                {
                    lines.push(format!("Price: {price} per million tokens, input/output"));
                }
                lines.push(match self.effort_levels(provider, model) {
                    None => "Reasoning effort: not offered; the stored value is kept".into(),
                    Some(levels) => {
                        let names: Vec<_> = levels.iter().map(|level| level.as_wire()).collect();
                        format!("Reasoning effort: {}", names.join(", "))
                    }
                });
                if let Some(effort) = tier_effort {
                    lines.push(format!("Tier effort: {}", effort.as_wire()));
                }
                lines.push(format!(
                    "Applies to: {} ({targets} assignment{plural})",
                    picker.scope.label().to_lowercase()
                ));
                lines.push(
                    "An effort the route does not offer moves to the nearest level it does.".into(),
                );
                lines
            }
            None => vec!["Type <model> on <provider>, then press Enter.".into()],
        };
        self.overlay = Some(Overlay::Route(picker));
    }

    fn route_key(&mut self, key: InputKey) {
        use InputCode::*;
        let Some(Overlay::Route(picker)) = &mut self.overlay else {
            return;
        };
        match (key.ctrl, key.code) {
            // With a catalogue the text is a filter, and Esc clears it before it closes.
            (false, Esc) if self.catalog.is_some() && !picker.text.is_empty() => {
                picker.text.clear();
                self.rebuild_route_rows(true);
            }
            (false, Esc) => self.overlay = None,
            (false, Enter) => self.choose_route(),
            (false, Tab) | (true, Char('b')) => {
                picker.scope = picker.scope.step(key.shift);
                self.refresh_route_details();
            }
            (false, Up | Down) => self.move_route(key.code == Down),
            (false, Backspace) => {
                picker.text.pop();
                let empty = picker.text.is_empty();
                self.rebuild_route_rows(empty);
            }
            (true, Char('u')) => {
                picker.text.clear();
                self.rebuild_route_rows(true);
            }
            (false, Char(character)) => self.route_type(character.encode_utf8(&mut [0; 4])),
            _ => {}
        }
    }

    fn route_type(&mut self, text: &str) {
        let Some(Overlay::Route(picker)) = &mut self.overlay else {
            return;
        };
        let text = clean_text(text, false);
        if picker.text.len() + text.len() <= ROUTE_TEXT_MAX {
            picker.text.push_str(&text);
            self.rebuild_route_rows(false);
        }
    }

    fn move_route(&mut self, down: bool) {
        let Some(Overlay::Route(picker)) = &mut self.overlay else {
            return;
        };
        let choosable: Vec<usize> = picker
            .choices
            .iter()
            .enumerate()
            .filter(|(_, choice)| choice.is_some())
            .map(|(index, _)| index)
            .collect();
        if choosable.is_empty() {
            return;
        }
        let at = picker
            .selected
            .and_then(|selected| choosable.iter().position(|index| *index == selected));
        let step = if down { 1 } else { choosable.len() - 1 };
        picker.selected = Some(choosable[at.map_or(0, |at| (at + step) % choosable.len())]);
        self.refresh_route_details();
    }

    /// Enter in the picker. Without a catalogue, typed text is the route. With one, a
    /// selected row wins, and typed text is used only when no listed route matches it.
    fn choose_route(&mut self) {
        let Some(Overlay::Route(picker)) = &self.overlay else {
            return;
        };
        let scope = picker.scope;
        let typed = parse_route(&picker.text);
        let by_hand = self.catalog.is_none() && !picker.text.trim().is_empty();
        let choice = picker
            .selected
            .and_then(|index| picker.choices[index].clone())
            .filter(|_| !by_hand);
        match (choice, typed) {
            (Some(RouteChoice::Route { model, provider }), _) => {
                self.apply_route(model, provider, None, scope);
            }
            (Some(RouteChoice::Tier(index)), _) => {
                let tier = &self.tiers[index];
                let (model, provider, effort) =
                    (tier.model.clone(), tier.provider.clone(), tier.effort);
                self.apply_route(model, provider, effort, scope);
            }
            (None, Some((model, provider))) => self.apply_route(model, provider, None, scope),
            (None, None) => {
                self.status = Some("Type the route as <model> on <provider>.".into());
            }
        }
    }

    /// Set the route on every assignment in scope as one change. A tier's effort is applied
    /// first, then each effort moves to the nearest level its new route offers.
    fn apply_route(
        &mut self,
        model: String,
        provider: String,
        tier_effort: Option<Effort>,
        scope: BatchScope,
    ) {
        let levels = self.effort_levels(&provider, &model);
        let mut changed = 0;
        for index in self.route_targets(scope) {
            let node = &mut self.plan.nodes[index];
            let mut effort = tier_effort
                .map_or_else(|| node.effort.clone(), |effort| effort.as_wire().to_owned());
            if let (Some(levels), Some(level)) = (&levels, Effort::parse(&effort)) {
                clamp_effort(levels, level)
                    .as_wire()
                    .clone_into(&mut effort);
            }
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

/// The words the shared catalogue uses for a model that takes no reasoning effort.
const EFFORT_NOT_OFFERED: &str = talaria_core::models::EFFORT_NOT_OFFERED;
const EFFORT_KEPT: &str = "This route does not offer reasoning effort. The stored value is kept.";
const EDITOR_FIELDS: &str =
    "Ctrl+E opens the Description, Prompt or Expected result in your editor.";
const NO_EDIT: &str = "The editor made no changes.";
pub(super) const STALE_EDIT: &str =
    "The plan changed while the editor was open. The edit was not applied.";

fn route_text(model: &str, provider: &str) -> String {
    if model.is_empty() && provider.is_empty() {
        "not set".into()
    } else {
        format!("{model} on {provider}")
    }
}

/// Read `<model> on <provider>`. The last ` on ` splits, so a model name may contain one.
fn parse_route(text: &str) -> Option<(String, String)> {
    let (model, provider) = text.trim().rsplit_once(" on ")?;
    let (model, provider) = (model.trim(), provider.trim());
    (!model.is_empty() && !provider.is_empty()).then(|| (model.to_owned(), provider.to_owned()))
}

/// The nearest offered level at or below `effort`, or the lowest one offered.
fn clamp_effort(levels: &[Effort], effort: Effort) -> Effort {
    if levels.contains(&effort) {
        return effort;
    }
    levels
        .iter()
        .rev()
        .copied()
        .find(|level| *level < effort)
        .or_else(|| levels.first().copied())
        .unwrap_or(effort)
}

/// Normalize line endings and drop control characters, keeping breaks and tabs when asked.
fn clean_text(text: &str, multiline: bool) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|character| {
            !character.is_control() || (multiline && matches!(character, '\n' | '\t'))
        })
        .collect()
}

struct TextEdit {
    text: String,
    caret: usize,
}

impl TextEdit {
    fn new(text: String) -> Self {
        Self {
            caret: text.len(),
            text,
        }
    }

    fn insert(&mut self, text: &str, multiline: bool) {
        let text = clean_text(text, multiline);
        if self.text.len() + text.len() <= super::MAX_BYTES as usize {
            self.text.insert_str(self.caret, &text);
            self.caret += text.len();
        }
    }

    fn key(&mut self, key: InputKey, multiline: bool) {
        use InputCode::*;
        let before = &self.text[..self.caret];
        let after = &self.text[self.caret..];
        let previous = before
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index);
        let next = self.caret + after.chars().next().map_or(0, char::len_utf8);
        match (key.ctrl, key.code) {
            (false, Char(character)) => self.insert(character.encode_utf8(&mut [0; 4]), multiline),
            (false, Enter) if multiline => self.insert("\n", true),
            (true, Char('u')) => {
                self.text.clear();
                self.caret = 0;
            }
            (false, Left) => self.caret = previous,
            (false, Right) => self.caret = next,
            (false, Backspace) => {
                self.text.drain(previous..self.caret);
                self.caret = previous;
            }
            (false, Delete) => {
                self.text.drain(self.caret..next);
            }
            (false, Home) => self.caret = before.rfind('\n').map_or(0, |index| index + 1),
            (false, End) => self.caret += after.find('\n').unwrap_or(after.len()),
            (true, Home) => self.caret = 0,
            (true, End) => self.caret = self.text.len(),
            (false, Up | Down) if multiline => self.move_line(key.code == Down),
            _ => {}
        }
    }

    fn move_line(&mut self, down: bool) {
        let before = &self.text[..self.caret];
        let start = before.rfind('\n').map_or(0, |index| index + 1);
        let column = self.text[start..self.caret].chars().count();
        let target = if down {
            let Some(end) = self.text[self.caret..].find('\n') else {
                return;
            };
            self.caret + end + 1
        } else if start == 0 {
            return;
        } else {
            self.text[..start - 1]
                .rfind('\n')
                .map_or(0, |index| index + 1)
        };
        let line = self.text[target..].split('\n').next().unwrap_or_default();
        self.caret = target
            + line
                .char_indices()
                .nth(column)
                .map_or(line.len(), |(index, _)| index);
    }
}
