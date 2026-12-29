use super::*;

pub(super) fn with_paths(
    kind: CapText,
    args: &TextArgs,
    hermes_home: &str,
    user_home: &str,
) -> String {
    let mut a = args.clone();
    let redact = |s: &str| redact_paths(s, hermes_home, user_home);
    for s in [
        &mut a.profile,
        &mut a.name,
        &mut a.label,
        &mut a.key,
        &mut a.message,
        &mut a.source,
        &mut a.trust,
        &mut a.verdict,
        &mut a.reason,
        &mut a.query,
        &mut a.repository,
        &mut a.from,
        &mut a.to,
    ] {
        *s = redact(s);
    }
    for list in [
        &mut a.sources,
        &mut a.warnings,
        &mut a.missing_env,
        &mut a.known_issues,
        &mut a.activation.live_servers,
        &mut a.activation.live_skills,
    ] {
        for s in list {
            *s = redact(s);
        }
    }
    for (_, list) in &mut a.activation.deferred {
        for s in list {
            *s = redact(s);
        }
    }
    a.sha = a.sha.as_deref().map(redact);
    a.session_line = a
        .session_line
        .map(|line| line.map(|s| redact(&s)).map_err(|s| redact(&s)));
    format_text(kind, &a)
}

/// Single-line display text. Fold only line breaks and the padding around them,
/// preserving intentional horizontal spacing elsewhere.
pub fn clean(text: &str) -> String {
    let folded;
    let text = if text.contains(['\r', '\n']) {
        folded = text
            .split(['\r', '\n'])
            .map(|s| s.trim_matches([' ', '\t']))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        &folded
    } else {
        text
    };
    let clean = crate::text::sanitize(text);
    if clean.chars().nth(300).is_some() {
        clean.chars().take(299).chain(['…']).collect()
    } else {
        clean.into_owned()
    }
}

pub(super) fn long_text(text: &str) -> Vec<String> {
    let end = text.floor_char_boundary(256 * 1024);
    let mut lines: Vec<_> = text[..end]
        .lines()
        .map(|line| crate::text::sanitize(line).into_owned())
        .collect();
    if end < text.len() {
        lines.push(format_text(CapText::Truncated, &TextArgs::default()));
    }
    lines
}

/// Only remove a header when the metadata rows account for every declaration.
/// A skill can request host credentials in fields outside that summary.
pub(super) fn skill_preview(mut lines: Vec<String>) -> (SkillMetadata, Vec<String>) {
    if let Some((first, rest)) = lines.split_first()
        && first.trim_end() == "---"
        && let Some(end) = rest.iter().position(|line| line.trim_end() == "---")
        && let Some((mut metadata, fully_rendered)) = frontmatter(&rest[..end])
    {
        if fully_rendered {
            lines.drain(..end + 2);
        } else {
            metadata.retained_frontmatter_lines = end + 2;
        }
        return (metadata, lines);
    }
    (SkillMetadata::default(), lines)
}

fn frontmatter(lines: &[String]) -> Option<(SkillMetadata, bool)> {
    let rows: Vec<_> = lines
        .iter()
        .map(|s| s.trim_end())
        .filter(|s| !s.is_empty() && !s.trim_start().starts_with('#'))
        .collect();
    let mut metadata = SkillMetadata::default();
    if rows.first()?.starts_with(' ') {
        return None;
    }
    let fully_rendered = mapping(&rows, &mut Vec::new(), &mut metadata)?;
    Some((metadata, fully_rendered))
}

// The subset used by skill headers: indented mappings, scalar sequences and
// folded descriptions. Never follow aliases or interpret arbitrary YAML tags.
fn mapping<'a>(
    mut rows: &[&'a str],
    path: &mut Vec<&'a str>,
    metadata: &mut SkillMetadata,
) -> Option<bool> {
    if path.len() > 8 {
        return None;
    }
    let indent = |s: &str| s.len() - s.trim_start_matches(' ').len();
    let level = indent(rows.first()?);
    let mut keys = std::collections::BTreeSet::new();
    let mut fully_rendered = true;
    while let Some((&line, rest)) = rows.split_first() {
        let (key, raw) = line.trim_start().split_once(':')?;
        if indent(line) != level
            || key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            || !keys.insert(key)
            || (!raw.is_empty() && !raw.starts_with(' '))
        {
            return None;
        }
        let raw = raw.trim_start();
        let raw = if raw.starts_with('#') { "" } else { raw };
        let count = rest
            .iter()
            .take_while(|s| {
                indent(s) > level || (indent(s) == level && s.trim_start().starts_with("- "))
            })
            .count();
        let (children, tail) = rest.split_at(count);
        rows = tail;
        let indicator = raw.split_once(" #").map_or(raw, |(s, _)| s.trim_end());
        let values = if matches!(indicator, ">" | ">-" | ">+" | "|" | "|-" | "|+") {
            vec![clean(
                &children
                    .iter()
                    .map(|s| s.trim())
                    .collect::<Vec<_>>()
                    .join(" "),
            )]
        } else if children.is_empty() {
            values(raw)?
        } else if !raw.is_empty() {
            // YAML folds indented continuations of a plain scalar, too.
            if raw.starts_with(['[', '{', '"', '\''])
                || children.iter().any(|s| {
                    let s = s.trim_start();
                    s.contains(": ") || s.ends_with(':') || s.starts_with("- ")
                })
            {
                return None;
            }
            let value = std::iter::once(raw)
                .chain(children.iter().map(|s| s.trim_start()))
                .collect::<Vec<_>>()
                .join(" ");
            vec![scalar(&value)?]
        } else if children[0].trim_start().starts_with("- ") {
            let item_indent = indent(children[0]);
            children
                .iter()
                .map(|s| {
                    if indent(s) != item_indent {
                        return None;
                    }
                    scalar(s.trim_start().strip_prefix("- ")?)
                })
                .collect::<Option<Vec<_>>>()?
        } else {
            path.push(key);
            fully_rendered &= mapping(children, path, metadata)?;
            path.pop();
            continue;
        };
        if values.is_empty()
            || values.iter().any(String::is_empty)
            || !matches!(path.as_slice(), [] | ["metadata"] | ["metadata", "hermes"])
        {
            fully_rendered = false;
            continue;
        }
        let one = || (values.len() == 1).then(|| values[0].clone());
        // A second declaration at a different nesting level also needs the source.
        fully_rendered &= match key {
            "version" => metadata.version.replace(one()?).is_none(),
            "author" => metadata.author.replace(one()?).is_none(),
            "license" => metadata.license.replace(one()?).is_none(),
            "category" => metadata.category.replace(one()?).is_none(),
            "platforms" => std::mem::replace(&mut metadata.platforms, values).is_empty(),
            "tags" if metadata.tags.is_empty() || path.as_slice() == ["metadata", "hermes"] => {
                std::mem::replace(&mut metadata.tags, values).is_empty()
            }
            _ => false,
        };
    }
    Some(fully_rendered)
}

pub(super) fn scalar(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.starts_with('"') {
        let mut stream = serde_json::Deserializer::from_str(raw).into_iter::<String>();
        let value = stream.next()?.ok()?;
        let tail = &raw[stream.byte_offset()..];
        return (tail.is_empty() || tail.trim_start().starts_with('#')).then(|| clean(&value));
    }
    if let Some(quoted) = raw.strip_prefix('\'') {
        let end = quoted.rfind('\'')?;
        let tail = quoted[end + 1..].trim_start();
        return ((tail.is_empty() || tail.starts_with('#'))
            && !quoted[..end].replace("''", "").contains('\''))
        .then(|| clean(&quoted[..end].replace("''", "'")));
    }
    let value = raw.split_once(" #").map_or(raw, |(s, _)| s).trim_end();
    (!value.is_empty()
        && !value.starts_with(['[', ']', '{', '}', '!', '&', '*'])
        && !value.contains(": "))
    .then(|| clean(value))
}

pub(super) fn values(raw: &str) -> Option<Vec<String>> {
    if raw.is_empty() {
        return Some(Vec::new());
    }
    let Some(list) = raw.strip_prefix('[') else {
        return Some(vec![scalar(raw)?]);
    };
    let (list, tail) = list.rsplit_once(']')?;
    if !tail.trim().is_empty() && !tail.trim_start().starts_with('#') {
        return None;
    }
    let mut fields = Vec::new();
    let mut quote = None;
    let mut start = 0;
    let mut chars = list.char_indices();
    while let Some((i, c)) = chars.next() {
        match quote {
            Some('"') if c == '\\' => {
                chars.next()?;
            }
            Some(q) if q == c => quote = None,
            None if matches!(c, '"' | '\'') && list[start..i].trim().is_empty() => quote = Some(c),
            None if matches!(c, '[' | ']' | '{' | '}') => return None,
            None if c == ',' => {
                fields.push(scalar(&list[start..i])?);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !list[start..].trim().is_empty() {
        fields.push(scalar(&list[start..])?);
    }
    quote.is_none().then_some(fields)
}

fn activation(a: &TextArgs) -> Vec<String> {
    let mut lines = Vec::new();
    let live: Vec<_> = a
        .activation
        .live_servers
        .iter()
        .chain(&a.activation.live_skills)
        .map(|s| clean(s))
        .collect();
    if !live.is_empty() {
        lines.push(format!("Live now: {}.", live.join(", ")));
    }
    let next: Vec<_> = a
        .activation
        .deferred
        .iter()
        .flat_map(|(_, list)| list)
        .map(|s| clean(s))
        .collect();
    if !next.is_empty() {
        lines.push(format!("From the next session: {}.", next.join(", ")));
    }
    if a.restart_required {
        lines.push("Restart the gateway for this to take effect.".into());
    }
    lines
}

fn listed(names: &[String]) -> String {
    names
        .iter()
        .map(|s| clean(s))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What the person must know before a plugin is updated. The first line holds the keys, so that
/// it is on the screen however small the window is.
fn confirm_plugin_update(a: &TextArgs) -> String {
    let n = clean(&a.name);
    let mut lines = vec![format!(
        "Update plugin {n} in profile {} from {} to {}? Press y to update, any other key to keep what you have.",
        clean(&a.profile),
        clean(&a.from),
        clean(&a.to)
    )];
    if a.from_catalog {
        lines.push(if a.asks_for_rights {
            "It comes from the Hermes catalog. If the new version wants more rights, Hermes asks before it changes anything.".into()
        } else {
            "Hermes does not ask about new rights here: it takes the new version as it is, also with more rights.".into()
        });
        lines.push("It does not ask if its scan finds something doubtful.".into());
        lines.push(
            "Files of the plugin that you changed are replaced. Hermes keeps a copy of them."
                .into(),
        );
    } else {
        lines.push(
            "It comes from an address, not from the Hermes catalog, so nobody has reviewed it."
                .into(),
        );
        lines.push("Hermes takes the new version as it is, also with more rights. It asks only if its scan finds something doubtful.".into());
        lines.push(
            "Files of the plugin that you changed can be replaced. Hermes then keeps a copy of them."
                .into(),
        );
    }
    lines.join("\n")
}

fn updated_plugin(a: &TextArgs) -> String {
    let mut lines = vec![format!(
        "Updated plugin {} in profile {}: {} is now {}.",
        clean(&a.name),
        clean(&a.profile),
        clean(&a.from),
        clean(&a.to)
    )];
    if a.reason == "copies" {
        lines.push(
            "Hermes replaced files that you changed and kept a copy of them in its plugins-backup folder."
                .into(),
        );
    }
    for warning in &a.warnings {
        lines.push(format!("Warning: {}", clean(warning)));
    }
    lines.extend(activation(a));
    lines.join("\n")
}

pub fn format_text(kind: CapText, a: &TextArgs) -> String {
    let p = clean(&a.profile);
    let n = clean(&a.name);
    let label = clean(&a.label);
    let key = clean(&a.key);
    let message = clean(&a.message);
    let source = clean(&a.source);
    let trust = clean(&a.trust);
    let on = if a.enabled { "on" } else { "off" };
    match kind {
        CapText::FilterPrompt => "Filter: ".into(),
        CapText::SearchPrompt => "Search: ".into(),
        CapText::InstallPrompt => "Install: ".into(),
        CapText::Loading => match a.tab {CapTab::Skills=>"Loading skills...",CapTab::Hub=>"Loading the skill hub...",CapTab::Toolsets=>"Loading toolsets...",CapTab::Plugins=>"Loading plugins..."}.into(),
        CapText::EmptySkills=>format!("No skills are installed in profile {p}. Press Tab to open the skill hub."),
        CapText::EmptyToolsets=>format!("Hermes reported no configurable toolsets for profile {p}."),
        CapText::EmptyPlugins=>format!("You have not installed any plugins in profile {p}. Press a to show the {} that ship with Hermes, or i to install one.",a.number),
        CapText::EmptyHub=>"The skill hub returned nothing. Check the network, then press r.".into(),
        CapText::NoSearchResults=>format!("No hub skills match \"{}\".",clean(&a.query)),
        CapText::SlowSources=>format!("Some hub sources did not answer in time: {}.",a.sources.iter().map(|s|clean(s)).collect::<Vec<_>>().join(", ")),
        CapText::SkillChanged=>format!("Turned {on} skill {n} in profile {p}. New sessions use this."),
        CapText::ToolsetChanged=>format!("{label} {on} · new sessions; some on resume or next turn"),
        CapText::PostSetup=>format!("Hermes is installing what {label} needs ({key}) in the background."),
        CapText::PluginChanged=>{let mut lines=vec![format!("Turned {on} plugin {n}.")];lines.extend(activation(a));lines.join("\n")},
        CapText::Mismatch=>format!("Hermes did not keep the change to {n}: it now reads {on}. Press r to refresh."),
        CapText::Busy=>"Wait for the current change to finish.".into(),
        CapText::LostAnswer=>"Talaria lost the answer to this change. Refreshing to see what Hermes did.".into(),
        CapText::ConfirmSkill=>format!("Install {n} into profile {p}? Source: {source} ({trust}). Scan: {}; {} critical, {} high, {} medium, {} low. Press y to install, any other key to cancel.",clean(&a.verdict),a.counts[0],a.counts[1],a.counts[2],a.counts[3]),
        CapText::DeniedSkill=>format!("Hermes will not install {n} from Talaria: {}",clean(&a.reason)),
        CapText::InstallingSkill=>format!("Installing {n}... Hermes fetches and scans it; this can take a minute."),
        CapText::InstalledSkill=>{let mut s=format!("Installed {n} into profile {p}.");if let Some(line)=&a.session_line {s.push('\n');s.push_str(&match line {Ok(s)=>format!("This session: {}.",clean(s)),Err(s)=>format!("This session could not reload its skills: {}.",clean(s))});}s},
        CapText::InstallFailed=>format!("Hermes did not install {n}: {message}"),
        CapText::Unsupported=>format!("This gateway does not answer {key} on Talaria's connection."),
        CapText::Refused=>format!("Hermes refused this request: {message}"),
        CapText::HubUnavailable=>"The skill hub did not answer. Press r to try again.".into(),
        CapText::ConfirmCatalog=>format!("Install plugin {n} from the Hermes catalog ({}, {}) into profile {p}? Press y to install, any other key to cancel.",clean(&a.repository),a.sha.as_ref().map(|s|format!("commit {}",clean(&s.chars().take(7).collect::<String>()))).unwrap_or_else(||"commit unknown".into())),
        CapText::ConfirmRepository=>format!("Install the plugin at {} into profile {p}? It is not from the Hermes catalog, so nobody has reviewed it. Press y to install, any other key to cancel.",clean(&a.repository)),
        CapText::InvalidInput=>"Type a catalog name (lowercase letters, digits, _ or -) or an https:// repository address.".into(),
        CapText::UnknownPlugin=>format!("The Hermes plugin catalog has no plugin named {n}."),
        CapText::CatalogUnavailable=>"Hermes could not read its plugin catalog. Try again later, or install from an https:// repository address.".into(),
        CapText::InstalledPlugin=>{let mut lines=vec![format!("Installed plugin {n}.")];for w in &a.warnings {lines.push(format!("Warning: {}",clean(w)));}if !a.missing_env.is_empty(){lines.push(format!("It needs these settings before it works: {}.",a.missing_env.iter().map(|s|clean(s)).collect::<Vec<_>>().join(", ")));}for k in &a.known_issues {lines.push(format!("Known issue: {}",clean(k)));}lines.extend(activation(a));if !a.enabled{lines.push("It is turned off; press Space to turn it on.".into());}lines.join("\n")},
        CapText::ConfirmRemove=>format!("Remove plugin {n} from profile {p}? Press y to remove, any other key to cancel.\nThis deletes its folder, also what you changed in it."),
        CapText::RemovedPlugin=>format!("Removed plugin {n}.{}",if a.cleared_memory_provider {"\nIt was the memory provider; Hermes now uses its built-in memory."}else{""}),
        CapText::BundledRemove=>format!("{n} ships with Hermes and cannot be removed; turn it off instead."),
        CapText::ReadOnly=>format!("Talaria shows {n} read-only: the gateway listed it without a key or with a status Talaria does not know."),
        CapText::ProfileUnavailable=>format!("Profile {p} is not served by the gateway, so its capabilities cannot be read or changed."),
        CapText::Truncated=>"(showing the first 256 KiB)".into(),
        CapText::CatalogListUnavailable=>"The plugin catalog list is not available from this gateway; type a catalog name instead.".into(),
        CapText::Unauthorized=>"Hermes refused Talaria's sign-in for this request. Press r to retry.".into(),
        CapText::Unreachable=>"Talaria could not reach the gateway. Press r to retry.".into(),
        CapText::MissingInstall=>format!("Hermes reported {n} installed, but profile {p} does not list it. Press r to refresh."),
        CapText::ReadTimeout=>"Hermes did not answer in time. Press r to try again.".into(),
        CapText::ReadBackFailed=>format!("Hermes accepted the change to {n}, but Talaria could not read it back. Press r to refresh."),
        CapText::MissingContent=>format!("Hermes has no skill {n} with a SKILL.md in profile {p}. Press r to refresh."),
        CapText::MissingHubItem=>format!("The skill hub has no skill {key}."),
        CapText::PackageRemove=>format!("{n} is a Python package; remove its package outside Talaria."),
        CapText::UnchangedPlugin=>format!("Plugin {n} was already {on}."),
        CapText::AmbiguousRemove=>format!("More than one installed plugin is named {n}, so Talaria cannot tell which one Hermes would remove."),
        CapText::MissingChangedRow=>format!("Hermes did not keep the change to {n}: it is no longer installed. Press r to refresh."),
        CapText::BadCommand=>"Use /capabilities skills, hub, toolsets or plugins.".into(),
        CapText::TooSmall=>"Capabilities needs at least 40 by 10.".into(),
        CapText::FindingsTail=>format!("and {} more",a.number),
        CapText::EmptyFilter=>format!("Nothing matches \"{}\".",clean(&a.query)),
        CapText::EmptyLog=>"(Hermes sent no install log)".into(),
        CapText::ConfirmRemoveSkill=>{let mut s=format!("Remove skill {n} from profile {p}? Press y to remove, any other key to cancel.\nThis deletes its folder, also what you changed in it.");if !key.is_empty(){s.push_str(&format!(" The folder is named {key}."));}
            if !a.reason.is_empty(){s.push('\n');s.push_str(&clean(&a.reason));}s},
        CapText::RemovingSkill=>format!("Removing skill {n}... Hermes does this in the background."),
        CapText::RemovedSkill=>format!("Removed skill {n} from profile {p}. New sessions no longer have it."),
        CapText::NotRemoved=>format!("Hermes did not remove {n}: {message}"),
        CapText::StillListed=>format!("Hermes did not remove {n} from the list: profile {p} still has a {label} of that name. Hermes said: {message}"),
        CapText::RemovalUnknown=>format!("Talaria lost the answer: {label} {n} may or may not have been removed. Reading the list again."),
        CapText::RemovalUnknownListed=>format!("Talaria lost the answer: {label} {n} may or may not have been removed. The list still has it; press r to read it again."),
        CapText::RemovalUnread=>format!("Talaria could not read the list again: {label} {n} may or may not have been removed. Press r to refresh."),
        CapText::RemovedAnswerLost=>"Talaria lost the answer of Hermes, but the list no longer has it.".into(),
        CapText::LearnedRemove=>format!("{n} did not come from the skill hub: it was learned or made in this profile. Talaria removes only skills from the hub; turn it off instead."),
        CapText::ExternalRemove=>format!("{n} comes from a folder outside the profile. Talaria removes only skills from the hub; turn it off instead."),
        CapText::UnknownRemove=>format!("Hermes does not say that {n} came from the skill hub. Talaria removes only skills from the hub; turn it off instead."),
        CapText::NothingFromHub=>match a.tab {CapTab::Skills=>format!("Profile {p} has no skill from the hub, so there is nothing to look up."),_=>format!("You have not installed any plugins in profile {p}, so there is nothing to look up.")},
        CapText::LookingForUpdates=>format!("Looking for updates of your {}... Hermes asks each source; this can take a minute.",if a.tab==CapTab::Skills {"hub skills"}else{"plugins"}),
        CapText::SkillUpdates=>{let mut s=if a.sources.is_empty(){format!("Hermes reports no update for your {} hub {}. It does not say if it could not reach a source.",a.number,if a.number==1 {"skill"}else{"skills"})}else{format!("Hermes reports an update for {}. Press u on one to update it.",listed(&a.sources))};if !a.warnings.is_empty(){s.push_str(&format!("\nIt also names {}, which the list does not show under that name.",listed(&a.warnings)));}s},
        CapText::PluginUpdates=>{let mut parts=Vec::new();if a.counts[0]>0{parts.push(format!("{} with an update",a.counts[0]));}
            if a.counts[1]>0{parts.push(format!("{} up to date",a.counts[1]));}
            if a.counts[2]>0{parts.push(format!("{} that Hermes can't tell about",a.counts[2]));}format!("Your plugins: {}.{}",parts.join(", "),if a.counts[0]>0{" Press u on one with an update to update it."}else{""})},
        CapText::ConfirmUpdateSkill=>format!("Update skill {n} in profile {p}? Press y to update, any other key to keep what you have.\nHermes does not ask if its scan finds something doubtful: it takes the new version as it is.\nIf you changed this skill, Hermes leaves it as it was."),
        CapText::UpdatingSkill=>format!("Updating skill {n}... Hermes fetches and scans it; this can take a minute."),
        CapText::UpdatedSkill=>format!("Updated skill {n} in profile {p}. Hermes reports no update for it any more."),
        CapText::KeptSkill=>format!("Hermes left {n} as it was, because you changed it."),
        CapText::NotUpdated=>format!("Hermes did not update {n}: {message}"),
        CapText::UpdateStillReported=>format!("Hermes still reports an update for {n}, so it was not updated. Hermes said: {message}"),
        CapText::UpdateUnread=>format!("Talaria could not check if {n} was updated. Press u to look again."),
        CapText::UpdateUnknown=>format!("Talaria lost the answer: {label} {n} may or may not have been updated. Looking again."),
        CapText::UpdateUnknownAfter=>format!("Talaria lost the answer: {label} {n} may or may not have been updated. {message}"),
        CapText::NoSingleUpdate=>"This gateway cannot update one skill alone from here. Update it at the computer of the gateway with `hermes skills update`.".into(),
        CapText::ConfirmUpdatePlugin=>confirm_plugin_update(a),
        CapText::ConfirmRights=>format!("The new version of {n} ({}) wants more rights. Press y to allow them and update, any other key to keep what you have.",clean(&a.to)),
        CapText::ConfirmScan=>format!("The scan of Hermes rates the new version of {n} as {}. Press y to update anyway, any other key to keep what you have.",clean(&a.verdict)),
        CapText::DangerousScan=>format!("Hermes did not update {n}: its scan rates the new version as {}, and a yes cannot change that.",clean(&a.verdict)),
        CapText::QuestionWaits=>format!("Hermes has a question before it updates {n}. Nothing was changed. Press u on it in the list of plugins to see the question."),
        CapText::UpdatingPlugin=>format!("Updating plugin {n}... Hermes fetches and scans it; this can take a minute."),
        CapText::UpdatedPlugin=>updated_plugin(a),
        CapText::UnchangedUpdate=>format!("Hermes left {n} as it was, at {}: it found nothing newer.",clean(&a.from)),
        CapText::MoreRights=>format!("{n} can now do more than {}: {}. {}",if a.asks_for_rights {"you saw"}else{"before"},a.sources.iter().map(|s|clean(s)).collect::<Vec<_>>().join("; "),if a.enabled{"Press Space on it to turn it off."}else{"It is turned off; Space would turn it on."}),
        CapText::RightsUnread=>format!("Talaria could not read what the new version of {n} may do. {}",if a.enabled{"Press Space on it to turn it off if you are not sure."}else{"It is turned off."}),
        CapText::AlreadyUpdated=>format!("{n} is still at {}. Press u to look again.",clean(&a.from)),
        CapText::LookFailed=>format!("Talaria could not look for updates: {message}. Press u to try again."),
        CapText::NewerCommit=>format!("Hermes installed another version than the one it asked about: {} instead of {}.",clean(&a.to),clean(&a.from)),
        CapText::RightsMoveOnThere=>"If the catalog has a newer version by then, Hermes takes that one.".into(),
        CapText::RightsMoveOn=>"If the catalog has a newer version by then, Hermes takes that one. Talaria reads the rights again afterwards.".into(),
        CapText::NoSources=>"This gateway does not list the sources of its skill hub, so a search goes to all of them.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_collapses_multiline_newlines_into_single_spaces_without_emitting_u240a() {
        assert_eq!(
            clean("keyboard,\nscroll, drag\r\nor\nSpace\n"),
            "keyboard, scroll, drag or Space"
        );
        assert_eq!(
            clean("\r the \t\r\n \n  computer_use\r\t"),
            "the computer_use"
        );
        assert_eq!(clean("a  b\tc\x07\x0b\x1b\u{202e}"), "a  b    c␇␋␛‹U+202E›");
        assert_eq!(clean(&"a\n".repeat(151)).chars().count(), 300);
    }

    #[test]
    fn skill_preview_extracts_yaml_frontmatter_metadata_and_markdown_body() {
        let source = "---\r\nversion: '1.2.3'\nauthor: \"Ada: Team #1\" # comment\nlicense: MIT\nplatforms: [macos, 'linux']\nmetadata:\n  hermes:\n    category: desktop\n    tags:\n      - automation\n      - \"one, two\"\n---\r\n# Heading\n\x1b\u{202e}";
        let (metadata, body) = skill_preview(long_text(source));
        assert_eq!(metadata.version.as_deref(), Some("1.2.3"));
        assert_eq!(metadata.author.as_deref(), Some("Ada: Team #1"));
        assert_eq!(metadata.license.as_deref(), Some("MIT"));
        assert_eq!(metadata.platforms, ["macos", "linux"]);
        assert_eq!(metadata.category.as_deref(), Some("desktop"));
        assert_eq!(metadata.tags, ["automation", "one, two"]);
        assert_eq!(body, ["# Heading", "␛‹U+202E›"]);

        let (metadata, body) = skill_preview(long_text(
            "---\ntags: [one, two]\ncategory: example\n---\nBody",
        ));
        assert_eq!(metadata.tags, ["one", "two"]);
        assert_eq!(metadata.category.as_deref(), Some("example"));
        assert_eq!(body, ["Body"]);
    }

    #[test]
    fn skill_preview_keeps_declarations_missing_from_the_metadata_header() {
        for declaration in [
            "required_environment_variables: [AWS_SECRET_ACCESS_KEY, GITHUB_TOKEN]",
            "required_credential_files: [google_token.json]",
            "metadata:\n  hermes:\n    requires_toolsets: [terminal]",
            "metadata:\n  hermes:\n    condition: enabled",
            "description: Include this in the prompt\x07\u{202e}",
            "unknown_field:",
            "metadata:\n  other:\n    category: unrelated",
            "tags: [first]\nmetadata:\n  hermes:\n    tags: [second]",
        ] {
            let source = format!("---\nversion: 2\n{declaration}\n---\n# Guide");
            let safe = long_text(&source);
            let (metadata, body) = skill_preview(safe.clone());
            assert_eq!(metadata.version.as_deref(), Some("2"), "{declaration}");
            assert_eq!(body, safe, "{declaration}");
        }
    }

    #[test]
    fn optional_fields_and_wrapped_descriptions_allow_other_metadata() {
        for description in [
            ">- # folded\n  A normal skill.",
            "Plain text\n  on two lines.",
        ] {
            let source =
                format!("---\ndescription: {description}\nauthor:\nlicense: MIT\n---\nBody");
            let (metadata, body) = skill_preview(long_text(&source));
            assert_eq!(metadata.author, None);
            assert_eq!(metadata.license.as_deref(), Some("MIT"));
            assert_eq!(body, long_text(&source));
        }
    }

    #[test]
    fn malformed_or_missing_frontmatter_retains_the_entire_safe_document() {
        for source in [
            "# Heading\n---\nversion: later\n---",
            "---\nversion: 1\n# Heading",
            "---\nnot a mapping\n---\n# Heading",
            "---\nversion: 1\ntags: [unclosed\n---\n# Heading",
            "---\nversion: 1\ntags: [macos] invalid]\n---\n# Heading",
            "---\nversion: 1\nauthor: 'Ada' Extra 'Team'\n---\n# Heading",
            "---\nversion: 1\nauthor: \"unterminated\n---\n# Heading",
            "---\nlicense: MIT\nlicense: Apache\n---\n# Heading",
            "---\nversion: 1\n  : invalid\n---\n\u{202e}\x07",
            "---\n# Horizontal rule\n---\nBody",
        ] {
            let safe = long_text(source);
            let (metadata, body) = skill_preview(safe.clone());
            assert_eq!(metadata, SkillMetadata::default(), "{source:?}");
            assert_eq!(body, safe, "{source:?}");
        }
    }
}
