use super::{InstallInputError, InstallTarget};

pub fn classify_install_input(input: &str) -> Result<InstallTarget, InstallInputError> {
    let input = input.trim();
    if (1..=64).contains(&input.len())
        && input
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Ok(InstallTarget::CatalogName(input.to_owned()));
    }
    let rest = input.strip_prefix("https://").ok_or(InstallInputError)?;
    if !rest.bytes().all(|b| (b'!'..=b'~').contains(&b))
        || rest.contains(['@', '?', '#', '\\', '[', ']'])
    {
        return Err(InstallInputError);
    }
    let (authority, path) = rest.split_once('/').ok_or(InstallInputError)?;
    if path.is_empty() {
        return Err(InstallInputError);
    }
    let host = if let Some((host, port)) = authority.split_once(':') {
        if !(1..=5).contains(&port.len()) || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(InstallInputError);
        }
        match port.parse::<u16>() {
            Ok(n) if n > 0 => {}
            _ => return Err(InstallInputError),
        }
        host
    } else {
        authority
    };
    if host.split('.').any(|label| {
        label.is_empty()
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }) {
        return Err(InstallInputError);
    }
    Ok(InstallTarget::Repository(input.to_owned()))
}

pub fn redact_paths(text: &str, hermes_home: &str, user_home: &str) -> String {
    let mut result = text.to_owned();
    for (home, replacement) in [(hermes_home, "$HERMES_HOME"), (user_home, "~")] {
        if !home.is_empty() && home != "/" {
            result = result.replace(home, replacement);
        }
    }
    result
}

/// Replace every full path in a sentence of Hermes with its last part.
///
/// [`redact_paths`] knows only the folders of this computer. A gateway on another one names
/// folders that Talaria cannot know, and a person needs neither.
pub fn hide_paths(text: &str) -> String {
    let full = |word: &str| {
        let word = word.trim_start_matches(['(', '"', '\'', '`', '[', '<']);
        let rest = word
            .strip_prefix('/')
            .or_else(|| word.strip_prefix("~/"))
            .or_else(|| word.strip_prefix("$HERMES_HOME/"))
            .or_else(|| {
                let bytes = word.as_bytes();
                (bytes.len() > 3
                    && bytes[0].is_ascii_alphabetic()
                    && bytes[1] == b':'
                    && matches!(bytes[2], b'\\' | b'/'))
                .then(|| &word[3..])
            });
        rest.is_some_and(|rest| {
            word.starts_with(['~', '$'])
                || !word.starts_with('/')
                || rest.trim_end_matches('/').contains('/')
        })
    };
    let mut out: Vec<String> = Vec::new();
    let mut in_path = false;
    for word in text.split(' ') {
        // A folder name with a space goes on in the next word: `/home/a b/plugins`.
        let goes_on = in_path && word.contains(['/', '\\']) && !word.contains("://");
        if !full(word) && !goes_on {
            in_path = false;
            out.push(word.to_owned());
            continue;
        }
        let start = word.len()
            - word
                .trim_start_matches(['(', '"', '\'', '`', '[', '<'])
                .len();
        let body = &word[start..];
        let end = body
            .trim_end_matches(['.', ',', ';', ':', ')', '"', '\'', '`', ']', '>', '/', '\\'])
            .len();
        let (path, tail) = body.split_at(end);
        let last = path.rsplit(['/', '\\']).next().unwrap_or_default();
        let shown = format!("…/{last}{}", tail.trim_start_matches(['/', '\\']));
        if goes_on && let Some(previous) = out.last_mut() {
            let kept = previous.find('…').unwrap_or(0);
            previous.truncate(kept);
            previous.push_str(&shown);
        } else {
            out.push(format!("{}{shown}", &word[..start]));
        }
        in_path = tail.is_empty();
    }
    out.join(" ")
}
