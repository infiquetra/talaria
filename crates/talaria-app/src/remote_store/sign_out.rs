//! Ending a saved login: first on the gateway that gave it out, then on this computer.
//!
//! Nothing here holds `remotes.lock` while it waits for a gateway or for another program that
//! renews a sign-in. What was read under one hold of the lock is checked again under the next.

use super::{
    RemoteConfig, RemoteName, Remotes, TokenStore, acquire_refresh_lock, acquire_remotes_lock,
    clear_legacy_tokens, owned_file_exists, private_dir_exists, remove_file_if_exists,
    retire_sign_in_folder, saved_gateway, sign_in_folder, unreferenced_sign_ins,
};
use hermes_client::remote::{TokenSet, native_auth};
use std::fs;
use std::path::Path;

/// What became of a login on its gateway. Its tokens on this computer are gone in every case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum SignedOut {
    /// There were no tokens.
    #[default]
    NotSignedIn,
    /// The login has ended on the gateway.
    Ended,
    /// The gateway did not say so, or nobody could ask it.
    Unconfirmed,
}

impl SignedOut {
    /// What the person who signs out has to know about the gateway.
    #[must_use]
    pub fn sentence(self) -> Option<&'static str> {
        match self {
            Self::NotSignedIn => None,
            Self::Ended => Some("The login has ended on the gateway too."),
            Self::Unconfirmed => Some(
                "The gateway did not confirm it, so the login may stay valid there until it expires.",
            ),
        }
    }

    /// The same for a login that a new sign-in or a new address took the place of. Everybody
    /// expects that it has ended, so only the other case needs words.
    #[must_use]
    pub fn sentence_about_the_previous_one(self) -> Option<&'static str> {
        (self == Self::Unconfirmed)
            .then_some("The previous login may stay valid on its gateway until it expires.")
    }
}

/// One sign-out, removal, change of address or new sign-in. It can have several logins to end.
#[derive(Default)]
pub(super) struct SignOut {
    pub outcome: SignedOut,
    /// Gateways that did not answer. Nobody waits for one of them twice.
    silent: Vec<url::Url>,
}

impl SignOut {
    /// End the login whose tokens are in the folder `id`, and delete the tokens.
    ///
    /// Both happen under the lock that a renewal takes. So the newest tokens are the ones that
    /// end, and no other program renews them in between. The gateway comes first: a program that
    /// is killed while it waits leaves a whole sign-in, and the next sign-out starts from there.
    fn end(&mut self, home: &Path, name: &RemoteName, id: &str) -> Result<(), String> {
        let Some(folder) = sign_in_folder(home, name, id)? else {
            return Ok(());
        };
        let tokens_dir = folder.join("remote-tokens");
        if !private_dir_exists(&tokens_dir, "remote-tokens")? {
            return Ok(());
        }
        let store = TokenStore::new(&folder, name.clone());
        let _lock = match acquire_refresh_lock(&store.lock_path()) {
            // Another program has just finished the same sign-out.
            Err(_) if !private_dir_exists(&tokens_dir, "remote-tokens")? => return Ok(()),
            lock => lock?,
        };
        if !owned_file_exists(&store.path())? {
            return Ok(());
        }
        // The address in `remotes.toml` may be another one by now. These tokens are for the one
        // beside them and are sent nowhere else.
        let ended = match (saved_gateway(&folder, name), store.load()) {
            (Ok(gateway), Ok(Some(tokens))) => self.ask(&gateway, &tokens),
            _ => false,
        };
        remove_file_if_exists(&store.path())?;
        self.outcome = self.outcome.max(if ended {
            SignedOut::Ended
        } else {
            SignedOut::Unconfirmed
        });
        Ok(())
    }

    /// Whether the login of `tokens` has ended on `gateway`, which gave them out.
    ///
    /// The request has a thread and a runtime of its own. Some callers are inside a runtime, and
    /// a name lookup that never returns must not hold up the end of that one.
    pub fn ask(&mut self, gateway: &url::Url, tokens: &TokenSet) -> bool {
        if self.silent.contains(gateway) {
            return false;
        }
        let answer = std::thread::scope(|scope| {
            let request = scope.spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .ok()?;
                let answer = runtime.block_on(native_auth::sign_out(gateway, tokens));
                runtime.shutdown_background();
                answer.ok()
            });
            request.join().ok().flatten()
        });
        if answer.is_none() {
            self.silent.push(gateway.clone());
        }
        answer == Some(true)
    }

    /// End and delete every sign-in of `remote` that is not in use any more: the one that
    /// `remotes.toml` records as replaced, those that a killed sign-in left at this address, and
    /// tokens of old releases, which did not note their gateway.
    ///
    /// The record of a replaced one goes last. When something fails, the next call tries again.
    pub fn finish(&mut self, home: &Path, remote: &RemoteConfig) -> Result<(), String> {
        let name = &remote.name;
        let (pending, orphans) = {
            let _lock = acquire_remotes_lock(home)?;
            let remotes = Remotes::load(home)?;
            let pending = remotes.pending_retirement(name)?.map(str::to_owned);
            (pending, unreferenced_sign_ins(home, remote, &remotes)?)
        };
        if let Some(id) = &pending {
            self.end(home, name, id)
                .map_err(|err| cleanup_pending(name, &err))?;
        }
        for id in &orphans {
            self.end(home, name, id)?;
        }
        if clear_legacy_tokens(home, name)? {
            self.outcome = SignedOut::Unconfirmed;
        }
        if pending.is_none() && orphans.is_empty() {
            return Ok(());
        }
        let _lock = acquire_remotes_lock(home)?;
        let mut remotes = Remotes::load(home)?;
        if pending.is_some() && pending.as_deref() == remotes.pending_retirement(name)? {
            remotes.retire_pending(home, name)?;
            remotes.save(home)?;
        }
        for id in &orphans {
            retire_sign_in_folder(home, name, id)?;
        }
        Ok(())
    }

    /// The registry under its lock, with room to record a sign-in of `remote` as replaced.
    pub fn lock_with_room(
        &mut self,
        home: &Path,
        remote: &RemoteConfig,
    ) -> Result<(fs::File, Remotes), String> {
        loop {
            let lock = acquire_remotes_lock(home)?;
            let remotes = Remotes::load(home)?;
            if remotes.pending_retirement(&remote.name)?.is_none() {
                return Ok((lock, remotes));
            }
            drop(lock);
            self.finish(home, remote)?;
        }
    }
}

pub(super) fn cleanup_pending(name: &RemoteName, err: &str) -> String {
    format!(
        "cleanup of the previous sign-in for {} is pending. {err}. Correct the problem and retry.",
        name.as_str()
    )
}

/// Sign out of a remote, and forget it as well when `remove` is set.
///
/// `remotes.toml` names the sign-in until its tokens are gone, so a sign-out that fails or is
/// killed can be done again.
pub(super) fn forget_remote(
    home: &Path,
    name: &str,
    snapshot: Option<&Remotes>,
    remove: bool,
) -> Result<SignedOut, String> {
    let (cfg, active) = {
        let _lock = acquire_remotes_lock(home)?;
        let remotes = Remotes::load(home)?;
        if let Some(snapshot) = snapshot {
            snapshot.verify_current(&remotes, name)?;
        }
        let active = remotes.sign_in_id(name).map(str::to_owned);
        (remotes.get(name)?, active)
    };
    let mut sign_out = SignOut::default();
    sign_out.finish(home, &cfg)?;
    if let Some(id) = &active {
        sign_out.end(home, &cfg.name, id)?;
    }

    let _lock = acquire_remotes_lock(home)?;
    let mut remotes = Remotes::load(home)?;
    // Another program may have signed in again since. That sign-in stays.
    if let Some(id) = active.filter(|id| remotes.sign_in_id(name) == Some(id)) {
        remotes.sign_ins.remove(name);
        remotes.pending_retirements.insert(name.to_owned(), id);
        remotes.save(home)?;
        remotes.retire_pending(home, &cfg.name)?;
        remotes.save(home)?;
    }
    if remove {
        if remotes.sign_ins.contains_key(name)
            || remotes.pending_retirements.contains_key(name)
            || remotes.get(name)?.base_url != cfg.base_url
        {
            return Err("This remote changed. Refresh the host list and try again.".into());
        }
        remotes.remove(name)?;
        remotes.save(home)?;
    }
    Ok(sign_out.outcome)
}
