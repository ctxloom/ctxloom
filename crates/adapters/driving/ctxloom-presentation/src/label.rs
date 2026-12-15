//! A project's label: wherever a UI shows a project's name it shows the end
//! of its root's path beside it, because checkouts' leaves are often generic
//! (`main`) and a harp says nothing of where the project is.

/// The ellipsis a trimmed path begins with.
const ELLIPSIS: char = '\u{2026}';

/// What stands between the name and the path.
const GAP: &str = "  ";

/// `name`, then `root` with `home` shortened to `~`: `name  ~/a/b/main`.
///
/// Where `width` (in characters) is short, the PATH is trimmed from the left
/// (`name  …b/main`), so its end always shows; the name is never trimmed,
/// and with no room for any of the path the label is the name alone. A root
/// that is empty (no root recorded) leaves the name alone.
pub fn project_label(name: &str, root: &str, home: &str, width: Option<usize>) -> String {
    if root.is_empty() {
        return name.to_string();
    }
    let path = tilde(root, home);
    let whole = format!("{name}{GAP}{path}");
    let Some(width) = width.filter(|width| whole.chars().count() > *width) else {
        return whole;
    };
    let room = width.saturating_sub(name.chars().count() + GAP.len() + 1);
    if room == 0 {
        return name.to_string();
    }
    let chars: Vec<char> = path.chars().collect();
    let tail: String = chars[chars.len() - room..].iter().collect();
    format!("{name}{GAP}{ELLIPSIS}{tail}")
}

/// `path` with a leading `home` (whole components only) as `~`.
fn tilde(path: &str, home: &str) -> String {
    let home = home.trim_end_matches('/');
    if home.is_empty() {
        return path.to_string();
    }
    match path.strip_prefix(home) {
        Some("") => "~".to_string(),
        Some(under) if under.starts_with('/') => format!("~{under}"),
        _ => path.to_string(),
    }
}

#[cfg(test)]
#[path = "label.test.rs"]
mod tests;
