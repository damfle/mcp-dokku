//! Shell-format helpers for parsing `config:export` lines.

/// Split a line that may hold several shell assignments (`A='1' B="two"`)
/// into separate assignment strings, respecting quotes. Lines starting with
/// `export ` are treated as a single assignment.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::split_shell_assignments;
///
/// assert_eq!(split_shell_assignments("export A='1'"), vec!["export A='1'"]);
/// assert_eq!(split_shell_assignments("A='1' B=\"two words\""), vec!["A='1'", "B=\"two words\""]);
/// ```
pub fn split_shell_assignments(line: &str) -> Vec<String> {
    if line.starts_with("export ") || format!(" {line}").contains(" export ") {
        return vec![line.to_string()];
    }
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    for ch in line.chars() {
        if ch == '\'' && !in_double {
            in_single = !in_single;
            current.push(ch);
        } else if ch == '"' && !in_single {
            in_double = !in_double;
            current.push(ch);
        } else if ch.is_whitespace() && !in_single && !in_double {
            if !current.is_empty() {
                parts.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    if parts.is_empty() {
        vec![line.to_string()]
    } else {
        parts
    }
}

/// Remove surrounding quotes from a shell-quoted value; double-quoted values
/// get common escape sequences resolved.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::unquote;
///
/// assert_eq!(unquote("'abc'"), "abc");
/// assert_eq!(unquote("\"a\\nb\""), "a\nb");
/// assert_eq!(unquote("plain"), "plain");
/// ```
pub fn unquote(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() >= 2 {
        let first = chars[0];
        let last = chars[chars.len() - 1];
        if first == last && (first == '\'' || first == '"') {
            let inner: String = chars[1..chars.len() - 1].iter().collect();
            return if first == '"' {
                unescape_double_quoted(&inner)
            } else {
                inner
            };
        }
    }
    value.to_string()
}

/// Resolve the common backslash escapes inside a double-quoted shell string.
fn unescape_double_quoted(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}
