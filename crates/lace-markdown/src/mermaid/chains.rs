//! Flowchart chains with labels, one edge per statement.
//!
//! The renderer reads `A --> B --> C` as two edges, but as soon as one arrow
//! of the line has a label (`A -->|yes| B --> C`, or `A -- yes --> B --> C`)
//! it keeps a single edge and loses the rest. Such a line is rewritten here as
//! the statements it stands for. Whatever is not plainly understood stays as
//! it was written.

use std::borrow::Cow;

/// *source* with its labelled flowchart chains split into single edges.
pub(super) fn split_labelled_chains(source: &str) -> Cow<'_, str> {
    if !is_flowchart(source) {
        return Cow::Borrowed(source);
    }
    let mut changed = false;
    let mut out = String::with_capacity(source.len() + 64);
    for line in source.lines() {
        match split_line(line) {
            Some(statements) => {
                changed = true;
                for statement in statements {
                    out.push_str(&statement);
                    out.push('\n');
                }
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(source)
    }
}

/// Whether the first line that says something opens a flowchart.
fn is_flowchart(source: &str) -> bool {
    let mut in_front_matter = false;
    for (ix, line) in source.trim_start().lines().enumerate() {
        let line = line.trim();
        if line == "---" && (ix == 0 || in_front_matter) {
            in_front_matter = !in_front_matter;
            continue;
        }
        if in_front_matter || line.is_empty() || line.starts_with("%%") {
            continue;
        }
        let word = line.split([' ', '\t', ';']).next().unwrap_or_default();
        return word == "graph" || word == "flowchart" || word == "flowchart-elk";
    }
    false
}

/// The statements of *line*, if it holds a labelled chain.
fn split_line(line: &str) -> Option<Vec<String>> {
    if line.trim_start().starts_with("%%") {
        return None;
    }
    let indent = &line[..line.len() - line.trim_start().len()];
    let mut changed = false;
    let mut out = Vec::new();
    for statement in statements(line)? {
        match split_chain(statement) {
            Some(edges) => {
                changed = true;
                out.extend(edges.into_iter().map(|edge| format!("{indent}{edge}")));
            }
            None => out.push(format!("{indent}{statement}")),
        }
    }
    changed.then_some(out)
}

/// Follows brackets and quotes through a line.
#[derive(Default)]
struct Nesting {
    open: Vec<char>,
    quoted: bool,
}

impl Nesting {
    /// Read *c*. `None` if it closes what was never opened.
    fn read(&mut self, c: char) -> Option<()> {
        match c {
            '"' => self.quoted = !self.quoted,
            _ if self.quoted => {}
            '[' => self.open.push(']'),
            '(' => self.open.push(')'),
            '{' => self.open.push('}'),
            ']' | ')' | '}' => {
                // `[/text\]` and its like pair as plain brackets do.
                if self.open.pop()? != c {
                    return None;
                }
            }
            _ => {}
        }
        Some(())
    }

    fn is_outside(&self) -> bool {
        self.open.is_empty() && !self.quoted
    }
}

/// *line* at its semicolons, without the empty ones.
fn statements(line: &str) -> Option<Vec<&str>> {
    let mut nesting = Nesting::default();
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_label = false;
    for (at, c) in line.char_indices() {
        if nesting.is_outside() && c == '|' {
            in_label = !in_label;
        }
        if in_label {
            continue;
        }
        if nesting.is_outside() && c == ';' {
            out.push(line[start..at].trim());
            start = at + 1;
        }
        nesting.read(c)?;
    }
    out.push(line[start..].trim());
    out.retain(|statement| !statement.is_empty());
    (nesting.is_outside() && !in_label).then_some(out)
}

/// The run of arrow characters at the start of *text*, with the `x` or `o`
/// that ends one.
fn arrow_run(text: &str) -> &str {
    let mut len = text.find(|c| !matches!(c, '-' | '=' | '.' | '<' | '>')).unwrap_or(text.len());
    let run = &text[..len];
    if run.len() >= 2 && run.ends_with(['-', '=']) {
        let mut rest = text[len..].chars();
        if matches!(rest.next(), Some('x' | 'o'))
            && rest.next().is_none_or(|c| c.is_whitespace() || c == '|')
        {
            len += 1;
        }
    }
    &text[..len]
}

/// Whether *run* is an arrow by itself.
fn is_arrow(run: &str) -> bool {
    let body = run.trim_start_matches('<').trim_end_matches(['>', 'x', 'o']);
    let ended = run.ends_with(['>', 'x', 'o']);
    let solid = |c: char| body.chars().all(|b| b == c) && (body.len() >= 3 || (body.len() == 2 && ended));
    let dotted = body.len() >= 3
        && body.starts_with('-')
        && body.ends_with('-')
        && body[1..body.len() - 1].chars().all(|b| b == '.');
    solid('-') || solid('=') || dotted
}

/// The edges of *statement*, if it has at least two and one with a label.
fn split_chain(statement: &str) -> Option<Vec<String>> {
    let mut nodes: Vec<&str> = Vec::new();
    let mut arrows: Vec<String> = Vec::new();
    let mut labelled = false;
    let mut nesting = Nesting::default();
    let mut node_start = 0;
    let mut at = 0;
    while at < statement.len() {
        let rest = &statement[at..];
        let c = rest.chars().next()?;
        if !nesting.is_outside() || !matches!(c, '-' | '=' | '<') {
            nesting.read(c)?;
            at += c.len_utf8();
            continue;
        }
        let run = arrow_run(rest);
        if run == "-" {
            // A hyphen in a name.
            at += 1;
            continue;
        }
        let node = statement[node_start..at].trim();
        at += run.len();
        let arrow = if is_arrow(run) {
            // `-->|label|`
            let after = statement[at..].trim_start();
            match after.strip_prefix('|') {
                Some(label) => {
                    let end = label.find('|')?;
                    at = statement.len() - label.len() + end + 1;
                    labelled = true;
                    format!("{run}|{}|", &label[..end])
                }
                None => run.to_string(),
            }
        } else if matches!(run, "--" | "==" | "-." | "<--" | "<==" | "<-.") {
            // `-- label -->`
            let (label, end, close) = label_until_arrow(&statement[at..])?;
            at += end;
            labelled = true;
            let closed = if run.ends_with('.') { format!("-{close}") } else { close.to_string() };
            let arrow = if run.starts_with('<') { format!("<{closed}") } else { closed };
            if !is_arrow(&arrow) {
                return None;
            }
            format!("{arrow}|{label}|")
        } else {
            return None;
        };
        nodes.push(node);
        arrows.push(arrow);
        node_start = at;
    }
    nodes.push(statement[node_start..].trim());
    if !nesting.is_outside() || !labelled || arrows.len() < 2 || !nodes.iter().all(|n| are_nodes(n)) {
        return None;
    }
    Some(
        arrows
            .iter()
            .enumerate()
            .map(|(ix, arrow)| {
                // A shape is said once: a node written again is the same node.
                let from = if ix == 0 { nodes[0].to_string() } else { names(nodes[ix]) };
                format!("{from} {arrow} {}", nodes[ix + 1])
            })
            .collect(),
    )
}

/// The label before the arrow that ends *text*'s first edge: its text, where
/// the arrow ends, and the arrow.
fn label_until_arrow(text: &str) -> Option<(&str, usize, &str)> {
    let mut quoted = false;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let c = rest.chars().next()?;
        if c == '"' {
            quoted = !quoted;
        }
        if !quoted && matches!(c, '-' | '=' | '.') {
            let run = arrow_run(rest);
            if run.len() >= 2 && (is_arrow(run) || is_arrow(&format!("-{run}"))) {
                let label = text[..at].trim();
                return (!label.is_empty() && !label.contains('|')).then_some((label, at + run.len(), run));
            }
            at += run.len().max(1);
            continue;
        }
        at += c.len_utf8();
    }
    None
}

/// How long the name at the start of *text* is.
fn name_len(text: &str) -> usize {
    text.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '*'))).unwrap_or(text.len())
}

/// *text* at its `&` signs outside brackets.
fn ampersands(text: &str) -> Vec<&str> {
    let mut nesting = Nesting::default();
    let mut out = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        if nesting.is_outside() && c == '&' {
            out.push(text[start..at].trim());
            start = at + 1;
        }
        let _ = nesting.read(c);
    }
    out.push(text[start..].trim());
    out
}

/// Whether *text* is one node, or several joined with `&`: a name, with or
/// without a shape and a class.
fn are_nodes(text: &str) -> bool {
    ampersands(text).into_iter().all(|node| {
        let len = name_len(node);
        if len == 0 {
            return false;
        }
        let rest = &node[len..];
        let rest = rest.strip_prefix('@').unwrap_or(rest);
        let shape = if rest.starts_with(['[', '(', '{']) {
            let mut nesting = Nesting::default();
            let mut end = rest.len();
            for (at, c) in rest.char_indices() {
                if nesting.read(c).is_none() {
                    return false;
                }
                if nesting.is_outside() {
                    end = at + c.len_utf8();
                    break;
                }
            }
            end
        } else {
            0
        };
        let class = &rest[shape..];
        class.is_empty()
            || class.strip_prefix(":::").is_some_and(|c| !c.is_empty() && name_len(c) == c.len())
    })
}

/// The bare names in *text*, joined as they were.
fn names(text: &str) -> String {
    let names: Vec<&str> = ampersands(text).into_iter().map(|node| &node[..name_len(node)]).collect();
    names.join(" & ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(line: &str) -> String {
        let source = format!("flowchart LR\n{line}\n");
        let out = split_labelled_chains(&source).into_owned();
        out.trim_start_matches("flowchart LR\n").trim_end().to_string()
    }

    #[test]
    fn a_labelled_chain_becomes_its_edges() {
        assert_eq!(
            split("You -->|asks| Prompt --> Agent"),
            "You -->|asks| Prompt\nPrompt --> Agent"
        );
        assert_eq!(
            split("  A[One; two] --> B{Is it - so?} -- yes --> C(Go):::ok -.->|later| D & E;"),
            "  A[One; two] --> B{Is it - so?}\n  B -->|yes| C(Go):::ok\n  C -.->|later| D & E"
        );
        assert_eq!(split("a-b == big ==> c -. no .-> d"), "a-b ==>|big| c\nc -.->|no| d");
        assert_eq!(split("A --x|cut| B <--> C"), "A --x|cut| B\nB <--> C");
    }

    #[test]
    fn everything_else_is_left_alone() {
        for line in [
            "A --> B --> C",
            "A -->|x| B",
            "A -- text --> B",
            "A[-->|x| -->] --> B",
            "A -->|x| B ??? --> C",
            "A -->|x| B[open --> C",
            "A -->|x --> B --> C",
            "style A fill:#fff",
            "%% A -->|x| B --> C",
            "A -->|x| --> C",
            "é[ü] ~~~ B",
        ] {
            assert_eq!(split(line), line);
        }
        let sequence = "sequenceDiagram\nA -->|x| B --> C\n";
        assert_eq!(split_labelled_chains(sequence), sequence);
    }

    #[test]
    fn front_matter_and_comments_may_come_first() {
        let source = "---\ntitle: T\n---\n%% note\ngraph TD\nA -->|x| B --> C\n";
        assert!(split_labelled_chains(source).ends_with("graph TD\nA -->|x| B\nB --> C\n"));
    }
}
