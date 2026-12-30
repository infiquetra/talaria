//! Keep the recovery action visible when the secondary hints do not fit.

use crate::tool_cell::{cut_to, text_width};

const SEPARATOR: &str = " · ";

/// Every hint whole or not at all, in the order they come: where they don't fit, the last ones go.
/// The way out with Esc always stays, wherever it stands.
pub(crate) fn whole(hints: &str, width: u16) -> String {
    let width = usize::from(width);
    let is_way_out = |hint: &str| {
        hint.split_whitespace()
            .next()
            .is_some_and(|key| key.eq_ignore_ascii_case("esc"))
    };
    let mut kept: Vec<&str> = hints.split(SEPARATOR).collect();
    loop {
        let line = kept.join(SEPARATOR);
        if text_width(&line) <= width {
            return line;
        }
        match kept.iter().rposition(|hint| !is_way_out(hint)) {
            Some(at) if kept.len() > 1 => {
                kept.remove(at);
            }
            _ => return cut_to(&line, width),
        }
    }
}

/// Keep the final hint while retaining as many complete leading hints as fit.
pub(crate) fn with_recovery(hints: &str, width: u16) -> String {
    let width = usize::from(width);
    if text_width(hints) <= width {
        return hints.to_owned();
    }
    let Some((actions, recovery)) = hints.rsplit_once(SEPARATOR) else {
        return cut_to(hints, width);
    };
    if text_width(recovery) > width {
        return cut_to(recovery, width);
    }

    let mut result = String::new();
    let mut left = width - text_width(recovery);
    for action in actions.split(SEPARATOR) {
        let needed = text_width(action) + text_width(SEPARATOR);
        if needed > left {
            break;
        }
        result.push_str(action);
        result.push_str(SEPARATOR);
        left -= needed;
    }
    result.push_str(recovery);
    result
}

#[cfg(test)]
mod tests {
    use super::whole;

    #[test]
    fn a_hint_is_whole_or_gone_and_the_way_out_stays() {
        let hints = "enter open \u{b7} x stop \u{b7} esc close \u{b7} o new pane";
        for (width, wanted) in [
            (44, hints),
            (43, "enter open \u{b7} x stop \u{b7} esc close"),
            (31, "enter open \u{b7} x stop \u{b7} esc close"),
            (30, "enter open \u{b7} esc close"),
            (21, "esc close"),
            (9, "esc close"),
            (6, "esc c\u{2026}"),
        ] {
            assert_eq!(whole(hints, width), wanted, "{width}");
        }
        assert_eq!(whole("y remove \u{b7} n keep", 12), "y remove");
    }
}
