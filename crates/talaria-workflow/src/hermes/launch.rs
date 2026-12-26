//! Complete explicit launch requests before any transport operation.
use super::validate::check_schema;
use crate::engine::{AgentRequest, CallId, Effort, Isolation};
use crate::journal::LaunchResolver;
pub use crate::journal::ResolvedLaunch;
use crate::swarm::land::{Landed, Landing, Tell};
use futures::future::BoxFuture;
use std::{path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;
#[derive(Clone)]
pub struct LaunchDefaults {
    pub profile: String,
    pub cwd: PathBuf,
    pub toolsets: Option<Vec<String>>,
    pub worktrees: Option<Arc<dyn WorktreeProvider>>,
}
pub trait WorktreeProvider: Send + Sync + 'static {
    /// Make what `worktree_for` gives, when that takes long. It stops when the future is dropped.
    fn prepare(&self, _request: &AgentRequest) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn worktree_for(&self, request: &AgentRequest) -> Result<PathBuf, String>;
    /// Remove the worktree of a call that has just ended and will not run again, if nobody changed
    /// anything in it. The error says why it stays.
    fn remove_untouched(&self, _call: &CallId) -> Result<(), String> {
        Err("this provider removes no worktrees".into())
    }
    /// Whether the branch that this call worked on is still there. It counts as there when nobody
    /// can tell.
    fn has_branch(&self, _call: &CallId) -> bool {
        true
    }
    /// The commit that a worktree starts from when nothing else is said.
    fn base(&self) -> Result<String, String> {
        Err("this provider makes no worktrees".into())
    }
    /// Join the work of pieces of a swarm. It may block.
    fn land(
        &self,
        _landing: &Landing,
        _stop: &CancellationToken,
        _running: Tell<'_>,
    ) -> Result<Landed, String> {
        Err("this provider joins no work".into())
    }
    /// What the folder holds and lacks of the work the agent goes on from, for its first message.
    fn told_of_start(&self, _request: &AgentRequest) -> Option<String> {
        None
    }
}
#[derive(Clone)]
pub struct ExplicitLaunch {
    defaults: LaunchDefaults,
}
impl ExplicitLaunch {
    pub fn new(defaults: LaunchDefaults) -> Self {
        Self { defaults }
    }
    pub fn complete(
        &self,
        request: &AgentRequest,
        model: String,
        provider: String,
        effort: Option<Effort>,
    ) -> Result<ResolvedLaunch, String> {
        crate::worktree::validate_report_option(request)?;
        let toolsets = request
            .toolsets
            .clone()
            .or_else(|| self.defaults.toolsets.clone())
            .ok_or("name toolsets for this agent, or set a run default")?;
        let (cwd, start) = if request.isolation == Some(Isolation::Worktree) {
            let worktrees = self.defaults.worktrees.as_ref();
            let worktrees =
                worktrees.ok_or("worktree isolation needs a worktree provider (P5-07)")?;
            let folder = worktrees.worktree_for(request)?;
            (folder, worktrees.told_of_start(request))
        } else {
            (self.defaults.cwd.clone(), None)
        };
        if !cwd.is_absolute() || !cwd.is_dir() {
            return Err("cwd must be an absolute path to an existing directory".into());
        }
        if let Some(schema) = &request.schema {
            check_schema(schema)?;
        }
        Ok(ResolvedLaunch {
            profile: request
                .profile
                .clone()
                .unwrap_or_else(|| self.defaults.profile.clone()),
            model,
            provider: Some(provider),
            effort,
            toolsets,
            skills: request.skills.clone().unwrap_or_default(),
            max_turns: request.max_turns,
            isolation: request.isolation,
            start,
            cwd: Some(
                cwd.to_str()
                    .ok_or("cwd must be an absolute path to an existing directory")?
                    .into(),
            ),
        })
    }
}
impl LaunchResolver for ExplicitLaunch {
    fn worktrees(&self) -> Option<Arc<dyn WorktreeProvider>> {
        self.defaults.worktrees.clone()
    }
    fn prepare(&self, request: &AgentRequest) -> BoxFuture<'static, Result<(), String>> {
        let worktrees = self.defaults.worktrees.as_ref();
        match worktrees.filter(|_| request.isolation == Some(Isolation::Worktree)) {
            Some(worktrees) => worktrees.prepare(request),
            None => Box::pin(async { Ok(()) }),
        }
    }
    fn resolve(&self, request: &AgentRequest) -> Result<ResolvedLaunch, String> {
        let model=request.model.clone().ok_or_else(||match &request.tier {Some(tier)=>format!("tier '{tier}' needs the staffing table; name model and provider, or run with staffing"),None=>"no model: name model and provider, or run with staffing".into()})?;
        let provider = request
            .provider
            .clone()
            .ok_or_else(|| format!("model '{model}' needs a provider"))?;
        self.complete(request, model, provider, request.effort)
    }
}
