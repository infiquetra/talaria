use std::sync::Arc;
use talaria_workflow::{
    hivecode_plan::{HivecodePlan, PlanNode},
    staffing::{Price, PriceBook, PriceValue},
};

use super::PlanGraph;
use crate::app::{InputCode, InputKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Description,
    Id,
    Title,
    Prompt,
    ExpectedResult,
    Model,
    Provider,
    Effort,
    Dependencies,
    Toolsets,
}

impl Field {
    const PLAN: &[Self] = &[Self::Name, Self::Description];
    const NODE: &[Self] = &[
        Self::Id,
        Self::Title,
        Self::Prompt,
        Self::ExpectedResult,
        Self::Model,
        Self::Provider,
        Self::Effort,
        Self::Dependencies,
        Self::Toolsets,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Description => "Description",
            Self::Id => "Assignment ID",
            Self::Title => "Title",
            Self::Prompt => "Prompt",
            Self::ExpectedResult => "Expected result",
            Self::Model => "Model",
            Self::Provider => "Provider",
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

    pub fn hint(self) -> Option<&'static str> {
        match self {
            Self::Dependencies => Some("Enter assignment IDs separated by commas."),
            Self::Toolsets => Some("Separate toolsets with commas: file, terminal, web, todo."),
            _ => None,
        }
    }
}

pub(super) enum Decision {
    None,
    Chat,
    Save,
    Approve,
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
    confirmation: Option<Confirmation>,
    graph: Option<PlanGraph>,
    from_graph: bool,
    prices: Option<(String, Arc<PriceBook>)>,
    // Page zero holds the rollup. The remaining pages follow the plan's node order.
    estimates: Vec<String>,
}

#[derive(Clone, Copy, Default)]
struct Estimate {
    tokens: Option<(usize, usize)>,
    dollars: Option<(f64, f64)>,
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
        }
    }

    fn add(&mut self, node: Self) {
        self.tokens = self
            .tokens
            .zip(node.tokens)
            .map(|((lo, hi), (node_lo, node_hi))| (lo + node_lo, hi + node_hi));
        self.dollars = self
            .dollars
            .zip(node.dollars)
            .map(|((lo, hi), (node_lo, node_hi))| (lo + node_lo, hi + node_hi));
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
            Some((lo, hi)) if hi.is_finite() => format!("{}–{}", amount(lo), amount(hi)),
            _ => "unpriced / local".into(),
        };
        format!("estimate {money} · {low}–{high} tokens")
    }
}

impl Editor {
    pub(super) fn new(plan: HivecodePlan) -> Self {
        let mut editor = Self {
            plan,
            dirty: false,
            status: None,
            page: 0,
            field: 0,
            edit: None,
            confirmation: None,
            graph: None,
            from_graph: false,
            prices: None,
            estimates: Vec::new(),
        };
        editor.update_estimates();
        editor
    }

    pub(super) fn set_prices(&mut self, profile: &str, prices: Option<Arc<PriceBook>>) {
        self.prices = prices.map(|book| (profile.to_owned(), book));
        self.update_estimates();
    }

    fn update_estimates(&mut self) {
        self.estimates.clear();
        let mut total = Estimate {
            tokens: Some((0, 0)),
            dollars: Some((0.0, 0.0)),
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
                format!(" · after {}", node.depends_on.join(", "))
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
            .is_none_or(|graph| graph.page() != self.page)
        {
            self.graph = Some(PlanGraph::new(&self.plan, self.page));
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
            let page = graph.page();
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
                _ => String::new(),
            };
        }
        let node = &self.plan.nodes[self.page - 1];
        match field {
            Field::Id => node.id.clone(),
            Field::Title => node.title.clone(),
            Field::Prompt => node.prompt.clone(),
            Field::ExpectedResult => node.expected_result.clone(),
            Field::Model => node.model.clone(),
            Field::Provider => node.provider.clone(),
            Field::Effort => node.effort.clone(),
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

    pub fn confirmation(&self) -> Option<Confirmation> {
        self.confirmation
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
            self.graph = Some(PlanGraph::new(&self.plan, self.page));
        }
        self.dirty = false;
        self.status = None;
        self.edit = None;
        self.confirmation = None;
    }

    pub(super) fn paste(&mut self, text: &str) {
        let multiline = self.field().is_some_and(Field::multiline);
        if let Some(edit) = self.edit.as_mut() {
            edit.insert(text, multiline);
        }
    }

    pub(super) fn key(&mut self, key: InputKey) -> Decision {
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
        } else if let Some(field) = self.field().filter(|_| self.edit.is_some()) {
            match (key.ctrl, key.code) {
                (false, Esc) => self.edit = None,
                (false, Tab) => self.commit_field(field),
                (false, Enter) if !field.multiline() => self.commit_field(field),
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
                (true, Char('a')) => self.confirmation = Some(Confirmation::Approve),
                (true, Char('n')) => {
                    self.from_graph |= self.graph.is_some();
                    self.add_assignment();
                }
                (true, Char('d')) if self.page > 0 => {
                    self.confirmation = Some(Confirmation::RemoveAssignment);
                }
                (false, Char('g' | 'G')) if self.graph().is_none() => self.open_graph(),
                (false, _) if self.graph().is_some() => self.graph_key(key.code),
                (false, Left) if self.page == 1 => self.overview(),
                (false, Left) => self.select_page(self.page.saturating_sub(1)),
                (false, Right) => self.select_page((self.page + 1).min(self.plan.nodes.len())),
                (false, Home) if self.page > 0 => self.overview(),
                (false, Up) | (false, Tab) if key.shift || key.code == Up => {
                    self.field = self.field.checked_sub(1).unwrap_or(self.row_count() - 1);
                }
                (false, Down | Tab) => self.field = (self.field + 1) % self.row_count(),
                (false, Enter) => match self.field() {
                    Some(field) => self.edit = Some(TextEdit::new(self.value(field))),
                    None => self.select_page(self.field - Field::PLAN.len() + 1),
                },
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
        let page = graph.page();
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

    fn commit_field(&mut self, field: Field) {
        let Some(edit) = self.edit.take() else { return };
        if edit.text == self.value(field) {
            return;
        }
        let text = edit.text;
        match field {
            Field::Name => self.plan.name = text,
            Field::Description => self.plan.description = text,
            Field::Id if !self.rename_assignment(&text) => return,
            Field::Id => {}
            _ => {
                let node = &mut self.plan.nodes[self.page - 1];
                match field {
                    Field::Title => node.title = text,
                    Field::Prompt => node.prompt = text,
                    Field::ExpectedResult => node.expected_result = text,
                    Field::Model => node.model = text,
                    Field::Provider => node.provider = text,
                    Field::Effort => node.effort = text,
                    Field::Dependencies => node.depends_on = comma_list(&text),
                    Field::Toolsets => node.toolsets = comma_list(&text),
                    _ => return,
                }
            }
        }
        self.changed();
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

fn comma_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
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
        let text: String = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .chars()
            .filter(|character| {
                !character.is_control() || (multiline && matches!(character, '\n' | '\t'))
            })
            .collect();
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
