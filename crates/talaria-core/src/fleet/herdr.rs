//! Sanitization helper retained for peek panels after legacy Herdr polling retirement.

/// Sanitize each line while retaining line boundaries for the peek panel.
pub fn sanitize_visible(text: &str) -> String {
    text.split('\n')
        .map(|line| crate::text::sanitize(line).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}
