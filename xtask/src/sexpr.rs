//! The text form of KiCad's files: S-expressions.
//!
//! A KiCad schematic, board, library, library table or rules file is a
//! sequence of lists. An element of a list is another list, a string in double
//! quotes or a bare word. In a string, a backslash escapes the character after
//! it. A line whose first character other than white space is `#`, outside a
//! string, is a comment.

/// An element, with the line it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub line: usize,
    pub value: Value,
}

/// What an element is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A bare word.
    Word(String),
    /// A string in double quotes, with its escapes resolved.
    Text(String),
    /// A list.
    List(Vec<Node>),
}

impl Node {
    /// The elements of a list; none for a word or a string.
    pub fn items(&self) -> &[Node] {
        match &self.value {
            Value::List(items) => items,
            Value::Word(_) | Value::Text(_) => &[],
        }
    }

    /// The content of a word or a string.
    pub fn text(&self) -> Option<&str> {
        match &self.value {
            Value::Word(text) | Value::Text(text) => Some(text),
            Value::List(_) => None,
        }
    }

    /// The word that a list starts with, which names what the list holds.
    pub fn name(&self) -> Option<&str> {
        match &self.items().first()?.value {
            Value::Word(name) => Some(name),
            Value::Text(_) | Value::List(_) => None,
        }
    }

    /// The first element after the name of a list, if it is a word or a
    /// string.
    pub fn argument(&self) -> Option<&str> {
        self.items().get(1)?.text()
    }

    /// Calls `visit` with this element and every element inside it, in the
    /// order of the text.
    pub fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a Node)) {
        let mut open = vec![self];
        while let Some(node) = open.pop() {
            visit(node);
            open.extend(node.items().iter().rev());
        }
    }
}

/// The elements at the top level of `text`. An error starts with the line it
/// refers to.
pub fn parse(text: &str) -> Result<Vec<Node>, String> {
    // The lists that are open, each with its line and the elements it has so
    // far, below the elements at the top level.
    let mut open: Vec<(usize, Vec<Node>)> = Vec::new();
    let mut top = Vec::new();
    let mut line = 1;
    let mut line_start = true;
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let at_line_start = line_start;
        if c == '\n' {
            line += 1;
            line_start = true;
            continue;
        }
        if c.is_whitespace() {
            continue;
        }
        line_start = false;
        let node = match c {
            '#' if at_line_start => {
                while rest.peek().is_some_and(|&c| c != '\n') {
                    rest.next();
                }
                continue;
            }
            '(' => {
                open.push((line, Vec::new()));
                continue;
            }
            ')' => {
                let (line, items) = open
                    .pop()
                    .ok_or_else(|| format!("{line}: `)` closes no list"))?;
                Node {
                    line,
                    value: Value::List(items),
                }
            }
            '"' => {
                let start = line;
                let mut string = String::new();
                loop {
                    match rest.next() {
                        None => return Err(format!("{start}: the string is not closed")),
                        Some('"') => break,
                        Some('\\') => match rest.next() {
                            None => return Err(format!("{start}: the string is not closed")),
                            Some('n') => string.push('\n'),
                            Some('r') => string.push('\r'),
                            Some('t') => string.push('\t'),
                            Some(c) => string.push(c),
                        },
                        Some(c) => {
                            if c == '\n' {
                                line += 1;
                            }
                            string.push(c);
                        }
                    }
                }
                Node {
                    line: start,
                    value: Value::Text(string),
                }
            }
            _ => {
                let mut word = String::from(c);
                while let Some(&c) = rest.peek() {
                    if c.is_whitespace() || matches!(c, '(' | ')' | '"') {
                        break;
                    }
                    word.push(c);
                    rest.next();
                }
                Node {
                    line,
                    value: Value::Word(word),
                }
            }
        };
        match open.last_mut() {
            Some((_, items)) => items.push(node),
            None => top.push(node),
        }
    }
    match open.first() {
        Some((line, _)) => Err(format!("{line}: the list is not closed")),
        None => Ok(top),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lists_strings_words_and_comments() {
        let text = "# a comment (\n(version 1)\n(rule \"a \\\"b\\\"\\\\\"\n  # another )\n  (x#1 -0.35))\n";
        let nodes = parse(text).unwrap();
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].name(), Some("version"));
        assert_eq!(nodes[0].argument(), Some("1"));
        let rule = &nodes[1];
        assert_eq!((rule.line, rule.name()), (3, Some("rule")));
        assert_eq!(rule.argument(), Some("a \"b\"\\"));
        let last = &rule.items()[2];
        assert_eq!((last.line, last.name()), (5, Some("x#1")));
        assert_eq!(last.argument(), Some("-0.35"));
        let mut words = Vec::new();
        rule.walk(&mut |node| words.extend(node.text()));
        assert_eq!(words, ["rule", "a \"b\"\\", "x#1", "-0.35"]);
        assert_eq!(parse(""), Ok(Vec::new()));
    }

    #[test]
    fn a_string_may_hold_lines_and_parentheses() {
        let nodes = parse("(a \"one)\ntwo\" b)\n(c)").unwrap();
        assert_eq!(nodes[0].argument(), Some("one)\ntwo"));
        assert_eq!(nodes[0].items()[2].line, 2);
        assert_eq!(nodes[1].line, 3);
        // A list whose first element is a string has no name.
        assert_eq!(parse("(\"a\" b)").unwrap()[0].name(), None);
    }

    #[test]
    fn rejects_unbalanced_text() {
        for (text, problem) in [
            ("(a\n(b)", "1: the list is not closed"),
            ("(a)\n)", "2: `)` closes no list"),
            ("(a\n\"b)", "2: the string is not closed"),
            ("(a \"b\\", "1: the string is not closed"),
        ] {
            assert_eq!(parse(text), Err(problem.to_string()), "{text:?}");
        }
    }
}
