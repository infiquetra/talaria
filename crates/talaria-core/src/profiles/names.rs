//! New profile name checks, in Hermes's order. Issue #253.

/// Why a typed name was refused. Checked in variant order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    /// The trimmed input is empty.
    Empty,
    /// The normalised name misses the allowed shape.
    BadShape,
    /// The normalised name is reserved by Hermes.
    Reserved(String),
    /// The normalised name is already known.
    Exists(String),
}

impl std::fmt::Display for NameError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => formatter.write_str("Enter a name."),
            Self::BadShape => formatter.write_str("Use lower-case letters, digits, - or _, starting with a letter or digit, up to 64 characters."),
            Self::Reserved(name) => write!(formatter, "{name} is reserved by Hermes. Choose another name."),
            Self::Exists(name) => write!(formatter, "A profile named {name} already exists."),
        }
    }
}

/// Check a stored profile slug exactly as supplied. Existing profiles can have
/// reserved names such as `default`; whitespace and uppercase are invalid.
#[must_use]
pub fn is_profile_slug(name: &str) -> bool {
    let alphanumeric = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    name.len() <= 64
        && name.bytes().next().is_some_and(alphanumeric)
        && name
            .bytes()
            .all(|b| alphanumeric(b) || matches!(b, b'-' | b'_'))
}

/// Validate a typed name against the known names. Returns the normalised name.
/// Nothing is sent. Issue #253.
pub fn validate_new_name(input: &str, known: &[String]) -> Result<String, NameError> {
    let name = super::normalize_profile_name(input);
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if !is_profile_slug(&name) {
        return Err(NameError::BadShape);
    }
    if ["hermes", "default", "test", "tmp", "root", "sudo"].contains(&name.as_str()) {
        return Err(NameError::Reserved(name));
    }
    if known
        .iter()
        .any(|value| super::normalize_profile_name(value) == name)
    {
        return Err(NameError::Exists(name));
    }
    Ok(name)
}
