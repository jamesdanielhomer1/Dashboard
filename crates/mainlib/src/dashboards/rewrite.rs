//! Puts a changed layout into a file while keeping the person's own text: lines that did not
//! change stay as they are, and a comment moves along with its tile.
//!
//! Each part of the new layout says which part of the file it was (`Node::from`). Its lines
//! are cut out of the file, changed only where a setting changed, and put in their new place.
//! At the end the result is read again. If it does not say exactly what was asked, nothing is
//! changed and the person is told to edit the text instead.

use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
};

use serde_json::{Map, Value};
use yaml_edit::Document;

use super::{
    layout::{COMMON, Dashboard, Node, TILE_TYPES, check},
    yaml::{Item, Mistake, read},
};

/// Stands where a list or layout goes, while the lines around it are changed.
const HERE: &str = "THE-PARTS-GO-HERE";

/// The lines of one part, moved to the left edge.
struct Cut {
    /// Comments and empty lines above it.
    above: Vec<String>,
    lines: Vec<String>,
    /// Lines it covers in the file, counted from 0. The second one is not part of it.
    first: usize,
    end: usize,
    /// Spaces before its first letter.
    indent: usize,
    /// Spaces before its dash, if it is in a list.
    dash: Option<usize>,
}

struct Old<'a> {
    lines: Vec<&'a str>,
    nodes: HashMap<usize, &'a Node>,
    cuts: HashMap<usize, Cut>,
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

/// Takes up to `count` spaces off the front.
fn dedent(line: &str, count: usize) -> String {
    line[indent_of(line).min(count)..].to_string()
}

fn indented(line: &str, count: usize) -> String {
    if line.is_empty() {
        return String::new();
    }
    " ".repeat(count) + line
}

impl<'a> Old<'a> {
    fn new(text: &'a str, layout: Option<&'a Node>) -> Self {
        let mut old = Self {
            lines: text.lines().collect(),
            nodes: HashMap::new(),
            cuts: HashMap::new(),
        };
        if let Some(root) = layout {
            // The line with "layout:" is the last one above the root that is not a comment.
            let above = (0..root.line - 1)
                .rev()
                .find(|&i| !old.lines[i].trim().is_empty() && !is_comment(old.lines[i]));
            old.add(root, above.map_or(0, |line| line + 1));
        }
        old
    }

    /// Cuts out a part and everything in it. Lines from `from` on are free to belong to it.
    fn add(&mut self, node: &'a Node, from: usize) -> usize {
        let number = node.from.unwrap_or_default();
        self.nodes.insert(number, node);
        let Some(mut cut) = self.cut(node, from) else {
            for part in node.parts() {
                self.add(part, usize::MAX);
            }
            return from;
        };
        cut.above = self.lines[from..cut.first]
            .iter()
            .map(|line| dedent(line, cut.dash.unwrap_or(cut.indent)))
            .collect();
        let end = cut.end;
        self.cuts.insert(number, cut);
        let mut from = node.list_line;
        for part in node.parts() {
            from = self.add(part, from);
        }
        end
    }

    /// Finds the lines of a part. Nothing if it shares a line with another part.
    fn cut(&self, node: &Node, from: usize) -> Option<Cut> {
        let first = node.line - 1;
        if first < from {
            return None;
        }
        let line = self.lines.get(first)?;
        let indent = node.column - 1;
        let before = line.get(..indent)?;
        let dash = match before.trim_end() {
            "" => None,
            text if text.trim_start() == "-" => Some(text.len() - 1),
            _ => return None,
        };
        // Lines that start further right than the dash belong to it.
        let least = dash.map_or(indent, |dash| dash + 1);
        let mut end = first + 1;
        for (i, line) in self.lines.iter().enumerate().skip(first + 1) {
            if line.trim().is_empty() {
                continue;
            }
            if indent_of(line) < least {
                break;
            }
            end = i + 1;
        }
        let mut lines = vec![line[indent..].to_string()];
        lines.extend(self.lines[first + 1..end].iter().map(|l| dedent(l, indent)));
        Some(Cut {
            above: Vec::new(),
            lines,
            first,
            end,
            indent,
            dash,
        })
    }

    /// Whether this is still the old part with everything in it unchanged.
    fn untouched(&self, node: &Node) -> bool {
        node.from
            .and_then(|from| self.nodes.get(&from))
            .is_some_and(|old| {
                old.settings == node.settings
                    && old.list.as_ref().map(|l| l.0) == node.list.as_ref().map(|l| l.0)
                    && old.parts().len() == node.parts().len()
                    && old
                        .parts()
                        .iter()
                        .zip(node.parts())
                        .all(|(a, b)| a.from == b.from && self.untouched(b))
            })
    }
}

/// Writes a value on one line.
pub fn one_line(value: &Value) -> String {
    match value {
        Value::Array(list) => {
            let list: Vec<_> = list.iter().map(one_line).collect();
            format!("[{}]", list.join(", "))
        }
        Value::Object(map) => {
            // The order people write a condition in.
            let mut names: Vec<_> = map.keys().collect();
            names.sort_by_key(|name| ["metric", "is", "value"].iter().position(|n| n == name));
            let pairs: Vec<_> = names
                .iter()
                .map(|name| format!("{}: {}", quoted(name), one_line(&map[*name])))
                .collect();
            format!("{{{}}}", pairs.join(", "))
        }
        Value::String(text) => quoted(text),
        other => other.to_string(),
    }
}

/// Text as it is, or in quotes where YAML could read it as something else.
fn quoted(text: &str) -> String {
    let words = ["true", "false", "null", "yes", "no", "on", "off", "y", "n"];
    let number = text.starts_with(|c: char| c.is_ascii_digit());
    let plain = (text.starts_with(char::is_alphabetic) || number && text.contains(' '))
        && !text.ends_with(' ')
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || " _-/.%°".contains(c))
        && !words.contains(&text.to_lowercase().as_str());
    if plain {
        text.to_string()
    } else {
        // JSON text is YAML text too.
        Value::from(text).to_string()
    }
}

/// The comment at the end of a line, or the whole line if it is one.
fn comment_of(line: &str) -> Option<&str> {
    let mut quote = None;
    // Whether a quote mark here would open quoted text, and whether a # would open a comment
    let (mut opens, mut space) = (true, true);
    let mut chars = line.char_indices();
    while let Some((i, c)) = chars.next() {
        match quote {
            Some('"') if c == '\\' => {
                chars.next();
            }
            Some(mark) => {
                if c == mark {
                    quote = None;
                }
            }
            None if c == '#' && space => return Some(line[i..].trim_end()),
            None if opens && (c == '"' || c == '\'') => quote = Some(c),
            None => {}
        }
        space = c == ' ' || c == '\t';
        opens = (space && opens) || ":,[{-".contains(c);
    }
    None
}

fn odd() -> Mistake {
    Mistake::new(
        0,
        "this file is written in a way that cannot be changed safely from here; \
         change it as YAML instead",
    )
}

/// Changes a list that is written with a line for each item, so that the comments between them
/// stay. Nothing if the list is written in another way.
fn change_items(lines: &[String], name: &str, old: &[Value], new: &[Value]) -> Option<Vec<String>> {
    let key = lines.iter().position(|line| {
        let rest = line.strip_prefix(name).and_then(|l| l.strip_prefix(':'));
        rest.is_some_and(|rest| rest.trim().is_empty() || comment_of(rest) == Some(rest.trim()))
    })?;
    // Each item with the comments above it. What follows the last item stays where it is.
    let mut items: Vec<Vec<String>> = Vec::new();
    let mut waiting = Vec::new();
    let mut end = key + 1;
    let mut dash = None;
    for (i, line) in lines.iter().enumerate().skip(key + 1) {
        if line.trim().is_empty() || is_comment(line) {
            waiting.push(line.clone());
            continue;
        }
        let indent = indent_of(line);
        if !line[indent..].starts_with("- ") || dash.is_some_and(|dash| dash != indent) {
            break;
        }
        dash = Some(indent);
        waiting.push(line.clone());
        items.push(std::mem::take(&mut waiting));
        end = i + 1;
    }
    if items.len() != old.len() {
        return None;
    }
    let mut made = lines[..=key].to_vec();
    for value in new {
        match old.iter().position(|v| v == value) {
            Some(at) => made.append(&mut items[at]),
            None => made.push(indented(&format!("- {}", one_line(value)), dash?)),
        }
    }
    made.extend_from_slice(&lines[end..]);
    Some(made)
}

/// Changes the settings in the lines of one part, and leaves the other lines alone.
pub fn change(
    lines: &[String],
    old: &Map<String, Value>,
    new: &Map<String, Value>,
) -> Option<String> {
    if old == new {
        return Some(lines.join("\n"));
    }
    for (name, value) in new {
        if let (Some(Value::Array(before)), Value::Array(after)) = (old.get(name), value)
            && before != after
            && !after.is_empty()
            && let Some(lines) = change_items(lines, name, before, after)
        {
            let mut old = old.clone();
            old.insert(name.clone(), value.clone());
            return change(&lines, &old, new);
        }
    }
    let text = lines.join("\n");
    let document = Document::from_str(&text).ok()?;
    for name in old.keys().filter(|name| !new.contains_key(*name)) {
        document.remove(name.as_str())?;
    }
    for (name, value) in new {
        let before = old.get(name);
        if before == Some(value) {
            continue;
        }
        if let (Some(Value::Object(before)), Value::Object(after)) = (before, value)
            && before.keys().eq(after.keys())
        {
            let inner = document.get_mapping(name.as_str())?;
            for (name, value) in after.iter().filter(|(name, v)| before[*name] != **v) {
                let value = Document::from_str(&one_line(value)).ok()?;
                inner.set(name.as_str(), value.as_scalar()?);
            }
            continue;
        }
        let value = Document::from_str(&one_line(value)).ok()?;
        if let Some(list) = value.as_sequence() {
            document.set(name.as_str(), list);
        } else if let Some(map) = value.as_mapping() {
            document.set(name.as_str(), map);
        } else {
            document.set(name.as_str(), value.as_scalar()?);
        }
    }
    Some(document.to_string().trim_end_matches('\n').to_string())
}

/// Settings in the order they are easiest to read.
fn ordered(settings: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let own = settings
        .get("type")
        .and_then(|name| TILE_TYPES.iter().find(|t| *name == t.name))
        .map_or(&[][..], |tile| tile.settings);
    let mut order = vec!["size", "type", COMMON[0].name];
    order.extend(own.iter().map(|s| s.name));
    let mut list: Vec<_> = settings.iter().collect();
    list.sort_by_key(|(name, _)| {
        let place = order.iter().position(|n| n == name);
        place.unwrap_or(order.len())
    });
    list
}

struct Writer<'a> {
    old: Old<'a>,
    /// Old parts whose lines were already used, so that a copy does not repeat them.
    used: HashSet<usize>,
}

impl Writer<'_> {
    /// The lines above a part and its own lines, both at the left edge.
    fn part(&mut self, node: &Node) -> Result<(Vec<String>, Vec<String>), Mistake> {
        let known = node
            .from
            .filter(|n| self.old.cuts.contains_key(n) && self.used.insert(*n));
        let Some(number) = known else {
            return Ok((Vec::new(), self.fresh(node)?));
        };
        let above = self.old.cuts[&number].above.clone();
        if self.old.untouched(node) {
            self.used.extend(numbers(node));
            return Ok((above, self.old.cuts[&number].lines.clone()));
        }
        let before = self.old.nodes[&number];
        let lines = match (&before.list, &node.list) {
            (None, None) => {
                let lines = &self.old.cuts[&number].lines;
                let text = change(lines, &before.settings, &node.settings).ok_or_else(odd)?;
                text.lines().map(str::to_string).collect()
            }
            (Some((old_name, parts)), Some((name, _)))
                if parts[0].from.is_some_and(|n| {
                    self.old.cuts.get(&n).is_some_and(|cut| cut.dash.is_some())
                }) =>
            {
                self.list(number, old_name, name, node)?
            }
            _ => self.fresh(node)?,
        };
        Ok((above, lines))
    }

    /// Writes a list of parts again, with the lines around the parts kept.
    fn list(
        &mut self,
        number: usize,
        old_name: &str,
        name: &str,
        node: &Node,
    ) -> Result<Vec<String>, Mistake> {
        let before = self.old.nodes[&number];
        let cut = &self.old.cuts[&number];
        let cut_of = |part: &Node| part.from.and_then(|n| self.old.cuts.get(&n));
        let (Some(first), Some(last)) = (
            before.parts().first().and_then(cut_of),
            before.parts().last().and_then(cut_of),
        ) else {
            return Err(odd());
        };
        let dash = first.dash.unwrap_or_default().saturating_sub(cut.indent);
        let key_line = before.list_line - 1 - cut.first;
        let after = last.end - cut.first;
        let mut frame = cut.lines[..=key_line].to_vec();
        frame.extend_from_slice(&cut.lines[after..]);
        let key = &mut frame[key_line];
        let place = key.find(&format!("{old_name}:")).ok_or_else(odd)?;
        key.replace_range(place..=place + old_name.len(), &format!("{name}: {HERE}"));
        let text = change(&frame, &before.settings, &node.settings).ok_or_else(odd)?;
        let parts = self.parts(node.parts(), dash)?;
        fill(&text, parts)
    }

    fn parts(&mut self, parts: &[Node], dash: usize) -> Result<Vec<String>, Mistake> {
        let mut lines = Vec::new();
        for part in parts {
            let gap = part
                .from
                .and_then(|n| self.old.cuts.get(&n))
                .and_then(|cut| Some(cut.indent - cut.dash?))
                .unwrap_or(2);
            let (above, own) = self.part(part)?;
            lines.extend(above.iter().map(|line| indented(line, dash)));
            for (i, line) in own.iter().enumerate() {
                lines.push(if i == 0 {
                    format!("{}-{}{line}", " ".repeat(dash), " ".repeat(gap - 1))
                } else {
                    indented(line, dash + gap)
                });
            }
        }
        Ok(lines)
    }

    /// Writes a part that was not in the file.
    fn fresh(&mut self, node: &Node) -> Result<Vec<String>, Mistake> {
        let mut lines: Vec<_> = ordered(&node.settings)
            .into_iter()
            .map(|(name, value)| format!("{}: {}", quoted(name), one_line(value)))
            .collect();
        if let Some((name, parts)) = &node.list {
            lines.push(format!("{name}:"));
            lines.extend(self.parts(parts, 2)?);
        }
        Ok(lines)
    }

    /// Gives the comments above a list that is gone to the first part of it that is left.
    fn save_comments(&mut self, new: Option<&Node>) {
        let kept: HashSet<usize> = new.map(numbers).unwrap_or_default().into_iter().collect();
        let mut gone: Vec<_> = self.old.cuts.keys().copied().collect();
        gone.retain(|n| !kept.contains(n) && self.old.nodes[n].list.is_some());
        gone.sort_by(|a, b| b.cmp(a));
        for number in gone {
            let heir = numbers(self.old.nodes[&number])
                .into_iter()
                .find(|n| kept.contains(n) && self.old.cuts.contains_key(n));
            let mut above = self.old.cuts[&number].above.clone();
            above.retain(|line| is_comment(line));
            if let Some(heir) = heir.and_then(|n| self.old.cuts.get_mut(&n)) {
                heir.above.splice(0..0, above);
            }
        }
    }
}

/// The numbers of a part and of everything in it, from the top.
fn numbers(node: &Node) -> Vec<usize> {
    let mut list: Vec<_> = node.from.into_iter().collect();
    list.extend(node.parts().iter().flat_map(numbers));
    list
}

/// Puts `parts` below the line that is waiting for them.
fn fill(text: &str, parts: Vec<String>) -> Result<Vec<String>, Mistake> {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let place = lines.iter().position(|line| line.contains(HERE));
    let place = place.ok_or_else(odd)?;
    lines[place] = lines[place].replacen(&format!(" {HERE}"), "", 1);
    lines.splice(place + 1..place + 1, parts);
    Ok(lines)
}

/// The text of `base` changed to say `name` and `layout`.
pub fn rewrite(base: &str, name: &str, layout: &Value) -> Result<String, Mistake> {
    let wanted = check(&Item::from_json(
        &serde_json::json!({ "name": name, "layout": layout }),
    ))?;
    let windows = base.contains("\r\n");
    let base = base.replace("\r\n", "\n");
    let before = check(&read(&base)?)?;
    let mut text = write(&base, &before, &wanted)?;
    let result = check(&read(&text).map_err(|_| odd())?).map_err(|_| odd())?;
    let same = match (&result.layout, &wanted.layout) {
        (Some(a), Some(b)) => a.same(b),
        (a, b) => a.is_none() && b.is_none(),
    };
    if !same || result.name != wanted.name || loses_comments(&base, &text, &before, &wanted) {
        return Err(odd());
    }
    if windows {
        text = text.replace('\n', "\r\n");
    }
    Ok(text)
}

/// Whether a comment is gone that was not about something taken out.
fn loses_comments(base: &str, text: &str, before: &Dashboard, wanted: &Dashboard) -> bool {
    let mut left: Vec<_> = text.lines().filter_map(comment_of).collect();
    let mut gone = base.lines().enumerate().filter(|(_, line)| {
        let Some(comment) = comment_of(line) else {
            return false;
        };
        let at = left.iter().position(|other| *other == comment);
        at.map(|at| left.swap_remove(at)).is_none()
    });
    let old = Old::new(base, before.layout.as_ref());
    let mut new = HashMap::new();
    wanted
        .layout
        .iter()
        .for_each(|root| settings_of(root, &mut new));
    gone.any(|(line, _)| {
        // The innermost part that the line belongs to
        let part = old.cuts.iter().filter(|(_, cut)| {
            let above = cut.first - cut.above.len().min(cut.first);
            (above..cut.end).contains(&line)
        });
        let part = part.min_by_key(|(_, cut)| cut.end - cut.first);
        let Some((number, _)) = part else {
            return true;
        };
        let Some(new) = new.get(number) else {
            return false;
        };
        // In a part that is still there, only comments of a setting or item that went may go.
        !old.nodes[number]
            .settings
            .iter()
            .any(|(name, value)| match (value, new.get(name)) {
                (_, None) => true,
                (Value::Array(before), Some(Value::Array(after))) => {
                    before.iter().any(|item| !after.contains(item))
                }
                _ => false,
            })
    })
}

/// The settings of every part that was in the file, by its number.
fn settings_of<'a>(node: &'a Node, found: &mut HashMap<usize, &'a Map<String, Value>>) {
    if let Some(number) = node.from {
        found.insert(number, &node.settings);
    }
    node.parts()
        .iter()
        .for_each(|part| settings_of(part, found));
}

fn write(base: &str, before: &Dashboard, wanted: &Dashboard) -> Result<String, Mistake> {
    let old = Old::new(base, before.layout.as_ref());
    let settings = |name: &str| Map::from_iter([("name".to_string(), name.into())]);
    let (names, new_names) = (settings(&before.name), settings(&wanted.name));
    let untouched = match (&before.layout, &wanted.layout) {
        (Some(_), Some(new)) => new.from == Some(0) && old.untouched(new),
        (a, b) => a.is_none() && b.is_none(),
    };
    let lines: Vec<String> = old.lines.iter().map(|l| l.to_string()).collect();
    if untouched {
        let text = change(&lines, &names, &new_names).ok_or_else(odd)?;
        return Ok(text.trim_end().to_string() + "\n");
    }
    // The line of "layout:", and the lines that its value covers
    let key_line = lines
        .iter()
        .position(|line| line.starts_with("layout:"))
        .ok_or_else(odd)?;
    let root = old.cuts.get(&0).filter(|cut| cut.first > key_line);
    let end = root.map_or_else(
        || {
            let next = |line: &String| !line.is_empty() && !line.starts_with([' ', '-', '}', ']']);
            let rest = lines[key_line + 1..].iter().position(next);
            rest.map_or(lines.len(), |n| key_line + 1 + n)
        },
        |cut| cut.end,
    );
    let indent = root.map_or(2, |cut| cut.indent.max(1));
    let mut frame = lines[..=key_line].to_vec();
    if root.is_some() {
        frame[key_line] = lines[key_line].replacen("layout:", &format!("layout: {HERE}"), 1);
    } else {
        // A layout on one line is written anew, with its comments above it.
        frame.truncate(key_line);
        let comments = lines[key_line..end].iter().filter_map(|l| comment_of(l));
        frame.extend(comments.map(str::to_string));
        frame.push(format!("layout: {HERE}"));
    }
    frame.extend_from_slice(&lines[end..]);
    let mut writer = Writer {
        old,
        used: HashSet::new(),
    };
    writer.save_comments(wanted.layout.as_ref());
    let text = change(&frame, &names, &new_names).ok_or_else(odd)?;
    let lines = match &wanted.layout {
        Some(layout) => {
            let (above, own) = writer.part(layout)?;
            let parts = above.iter().chain(&own);
            fill(&text, parts.map(|line| indented(line, indent)).collect())?
        }
        None => vec![text.replacen(HERE, "{}", 1)],
    };
    Ok(lines.join("\n").trim_end().to_string() + "\n")
}

/// A new file.
pub fn fresh(name: &str, layout: &Value) -> Result<String, Mistake> {
    rewrite("version: 1\nname: x\nlayout: {}\n", name, layout)
}

/// The YAML of one tile. `yaml` is its text before, if it had any.
pub fn tile_text(tile: &Value) -> Result<String, Mistake> {
    let Some(node) = super::layout::layout_of(&Item::from_json(tile))? else {
        return Ok(String::new());
    };
    let mut settings = node.settings;
    settings.remove("size");
    let lines: Vec<_> = ordered(&settings)
        .into_iter()
        .map(|(name, value)| format!("{}: {}\n", quoted(name), one_line(value)))
        .collect();
    Ok(lines.concat())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const FILE: &str = "\
# My server
version: 1
name: Home # shown on the tab

layout:
  # Everything, from top to bottom
  rows:
    # The numbers
    - size: 25 # a quarter
      columns:
        - type: stat
          metric: cpu # the busy one
          title: 'Processor'

        # Memory is short here
        - {type: stat, metric: memp} # keep an eye on it
    - tabs:
        # Slow
        - type: chart
          metrics: [cpu, memp]
          # a day is enough
          history: 24 hours
          only_when:
            metric: cpu
            is: above
            value: 5 # percent
        - type: audit
      # not the log
      open_tab: 1
# The end
";

    fn layout(text: &str) -> Value {
        let layout = check(&read(text).unwrap()).unwrap().layout;
        layout.map_or(json!({}), |l| l.to_json())
    }

    /// Changes `FILE` and lists the lines that went and came.
    fn changed(edit: impl FnOnce(&mut Value)) -> Vec<String> {
        let mut new = layout(FILE);
        edit(&mut new);
        difference(FILE, &rewrite(FILE, "Home", &new).unwrap())
    }

    fn difference(old: &str, new: &str) -> Vec<String> {
        let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
        let gone = old.iter().filter(|l| !new.contains(l));
        let come = new.iter().filter(|l| !old.contains(l));
        gone.map(|l| format!("- {}", l.trim()))
            .chain(come.map(|l| format!("+ {}", l.trim())))
            .collect()
    }

    #[test]
    fn saving_without_a_change_keeps_every_byte() {
        for text in [
            FILE.to_string(),
            FILE.replace('\n', "\r\n"),
            "name: A\nlayout:\n rows:\n -   type: audit\n -   type: system # c\n".into(),
            "name: A\nlayout: {}\n".into(),
            "name: A\nlayout: {rows: [{type: audit}]}\n".into(),
            "layout:\n  type: audit\nname: A\n".into(),
        ] {
            let name = check(&read(&text).unwrap()).unwrap().name;
            assert_eq!(rewrite(&text, &name, &layout(&text)).unwrap(), text);
        }
    }

    #[test]
    fn a_setting_changes_one_line_and_keeps_its_comment() {
        let lines = changed(|l| l["rows"][0]["columns"][0]["metric"] = "temp".into());
        assert_eq!(
            lines,
            [
                "- metric: cpu # the busy one",
                "+ metric: temp # the busy one"
            ]
        );
        let lines = changed(|l| l["rows"][0]["size"] = 40.5.into());
        assert_eq!(
            lines,
            ["- - size: 25 # a quarter", "+ - size: 40.5 # a quarter"]
        );
        let lines = changed(|l| l["rows"][0]["columns"][1]["metric"] = "disk".into());
        assert_eq!(
            lines,
            [
                "- - {type: stat, metric: memp} # keep an eye on it",
                "+ - {type: stat, metric: disk} # keep an eye on it"
            ]
        );
        let lines = changed(|l| l["rows"][1]["tabs"][0]["only_when"]["value"] = 7.into());
        assert_eq!(lines, ["- value: 5 # percent", "+ value: 7 # percent"]);
        let lines = changed(|l| l["rows"][1]["tabs"][0]["metrics"] = json!(["rx"]));
        assert_eq!(lines, ["- metrics: [cpu, memp]", "+ metrics: [rx]"]);
        let lines = changed(|l| l["rows"][1]["open_tab"] = 2.into());
        assert_eq!(lines, ["- open_tab: 1", "+ open_tab: 2"]);
    }

    #[test]
    fn a_script_of_several_lines_stays_as_it_is() {
        let text = "name: A\nlayout:\n  rows:\n    # mine\n    - type: script\n      every: 30\n      script: |\n        #!/bin/sh\n        # a: comment\n        - no list\n        echo \"Up=$(ls | wc -l)\"\n    - type: audit\n";
        let mut new = layout(text);
        let script = new["rows"][0]["script"].as_str().unwrap().to_string();
        assert_eq!(script.lines().count(), 4);
        // It moves without a change.
        new["rows"].as_array_mut().unwrap().swap(0, 1);
        let moved = rewrite(text, "A", &new).unwrap();
        assert!(
            moved.contains("        # a: comment\n        - no list\n"),
            "{moved}"
        );
        assert_eq!(layout(&moved)["rows"][1]["script"], script);
        let changed = "one\n  two: \"3\" # four\n";
        new["rows"][1]["script"] = changed.into();
        let text = rewrite(&moved, "A", &new).unwrap();
        assert_eq!(layout(&text)["rows"][1]["script"], changed);
        assert!(text.contains("# mine"));
    }

    #[test]
    fn settings_come_and_go() {
        let lines = changed(|l| {
            let tile = l["rows"][1]["tabs"][0].as_object_mut().unwrap();
            tile.remove("history");
            tile.insert("title".into(), "CPU: now".into());
        });
        assert_eq!(lines, ["- history: 24 hours", "+ title: \"CPU: now\""]);
        let lines = changed(|l| {
            l["rows"][1]["tabs"][1]["only_when"] =
                json!({ "metric": "temp", "is": "below", "value": 9 });
        });
        assert_eq!(lines.len(), 1);
    }

    #[test]
    fn a_name_changes_only_its_line() {
        let text = rewrite(FILE, "Work: 1", &layout(FILE)).unwrap();
        assert_eq!(
            difference(FILE, &text),
            [
                "- name: Home # shown on the tab",
                "+ name: \"Work: 1\" # shown on the tab"
            ]
        );
    }

    #[test]
    fn comments_move_with_their_tile() {
        let mut new = layout(FILE);
        let memory = new["rows"][0]["columns"].as_array_mut().unwrap().remove(1);
        let chart = new["rows"][1]["tabs"][0].clone();
        new["rows"][1] =
            json!({ "columns": [chart, { "rows": [new["rows"][1]["tabs"][1], memory] }] });
        let text = rewrite(FILE, "Home", &new).unwrap();
        let expected = "\
    - columns:
        # Slow
        - type: chart
          metrics: [cpu, memp]
          # a day is enough
          history: 24 hours
          only_when:
            metric: cpu
            is: above
            value: 5 # percent
        - rows:
            - type: audit

            # Memory is short here
            - {type: stat, metric: memp} # keep an eye on it
# The end
";
        assert!(text.ends_with(expected), "{text}");
        assert!(text.starts_with(&FILE[..FILE.find("\n        # Memory").unwrap()]));
    }

    #[test]
    fn a_new_tile_beside_everything_moves_the_rest_in() {
        let new = json!({ "columns": [layout(FILE), { "type": "system", "title": "2" }] });
        let text = rewrite(FILE, "Home", &new).unwrap();
        for line in FILE.lines().filter(|l| l.contains('#')) {
            assert!(text.contains(line.trim()), "{line} is gone from\n{text}");
        }
        assert!(
            text.contains("    - type: system\n      title: \"2\"\n"),
            "{text}"
        );
        // And back again
        let mut back = layout(&text);
        let root = back["columns"][0].take();
        let back = rewrite(&text, "Home", &root).unwrap();
        assert_eq!(back, FILE);
    }

    #[test]
    fn rows_can_become_columns_and_everything_can_go() {
        let mut new = layout(FILE);
        let rows = new.as_object_mut().unwrap().remove("rows").unwrap();
        new["columns"] = rows;
        let text = rewrite(FILE, "Home", &new).unwrap();
        assert_eq!(difference(FILE, &text), ["- rows:", "+ columns:"]);
        let empty = rewrite(FILE, "Home", &json!({})).unwrap();
        let expected =
            "# My server\nversion: 1\nname: Home # shown on the tab\n\nlayout: {}\n# The end\n";
        assert_eq!(empty, expected);
        let one = rewrite(&empty, "Home", &json!({ "type": "audit" })).unwrap();
        assert_eq!(one, expected.replace(" {}", "\n  type: audit"));
    }

    #[test]
    fn files_in_unusual_styles_stay_right_or_are_refused() {
        for text in [
            "name: A\nlayout: {rows: [{type: audit, title: x}, {type: system}]}\n",
            "name: A\nlayout:\n  rows: [{type: audit, title: x},\n    {type: system}]\n",
            "name: A\nlayout:\n  rows:\n  - type: audit\n    title: x\n  - type: system\n",
            "name: A\nlayout:\n  rows:\n    -\n      type: audit\n      title: x\n    - type: system\n",
            "name: A\nlayout:\n  \"rows\":\n    - \"type\": audit\n      title: |-\n        x\n    - type: system\n",
            "{name: A, layout: {rows: [{type: audit, title: x}, {type: system}]}}\n",
            "name: A\nlayout:\n  rows:\n    - &a\n      type: audit\n      title: x\n    - *a\n",
        ] {
            let mut new = layout(text);
            new["rows"][0]["title"] = "y".into();
            match rewrite(text, "B", &new) {
                Ok(result) => {
                    assert_eq!(layout(&result)["rows"][0]["title"], "y");
                    assert!(result.contains("name: B"));
                }
                Err(mistake) => assert_eq!(mistake, odd(), "{text}"),
            }
        }
    }

    #[test]
    fn comments_are_found_behind_any_text() {
        for (line, comment) in [
            ("# all of it ", Some("# all of it")),
            ("a: b # c", Some("# c")),
            ("a: 'x # y' # c", Some("# c")),
            (r#"a: "\" # y""#, None),
            ("a: it's # c", Some("# c")),
            ("a: b#c", None),
            ("  - 'a': [\"#\", '#'] # c", Some("# c")),
        ] {
            assert_eq!(comment_of(line), comment, "{line}");
        }
    }

    #[test]
    fn comments_between_the_items_of_a_list_stay() {
        let list =
            "metrics: # these\n    - cpu # busy\n    # the slow one\n    - memp\n    # last\n";
        let text = format!("name: A\nlayout:\n  type: chart\n  {list}  history: 1 hour\n");
        let with = |metrics: Value| {
            let mut new = layout(&text);
            new["metrics"] = metrics;
            difference(&text, &rewrite(&text, "A", &new).unwrap())
        };
        assert_eq!(with(json!(["cpu", "memp", "temp"])), ["+ - temp"]);
        assert_eq!(with(json!(["cpu"])), ["- # the slow one", "- - memp"]);
        assert_eq!(with(json!(["rx", "memp"])), ["- - cpu # busy", "+ - rx"]);
        // A list over several lines in brackets cannot be changed without losing the comment.
        let text = "name: A\nlayout:\n  type: chart\n  metrics: [cpu, # busy\n    memp]\n";
        let mut new = layout(text);
        new["metrics"] = json!(["cpu", "memp", "temp"]);
        match rewrite(text, "A", &new) {
            Ok(text) => assert!(text.contains("# busy"), "{text}"),
            Err(mistake) => assert_eq!(mistake, odd()),
        }
    }

    #[test]
    fn a_comment_behind_a_layout_on_one_line_stays() {
        let text = "name: A\nlayout: {type: audit} # mine\n";
        let new = json!({ "from": 0, "type": "audit", "title": "Log" });
        let made = rewrite(text, "A", &new).unwrap();
        assert_eq!(
            made,
            "name: A\n# mine\nlayout:\n  type: audit\n  title: Log\n"
        );
    }

    #[test]
    fn new_files_are_easy_to_read() {
        let new = json!({ "columns": [
            { "type": "chart", "size": 60, "title": "On", "history": "1 hour", "metrics": ["cpu", "memp"] },
            { "tabs": [{ "type": "stat", "metric": "disk", "critical": 95.5 }] },
        ] });
        let text = "\
version: 1
name: Büro 2
layout:
  columns:
    - size: 60
      type: chart
      title: \"On\"
      metrics: [cpu, memp]
      history: 1 hour
    - tabs:
        - type: stat
          metric: disk
          critical: 95.5
";
        assert_eq!(fresh("Büro 2", &new).unwrap(), text);
        assert!(fresh("", &new).is_err());
        assert_eq!(
            tile_text(&new["columns"][0]).unwrap(),
            "type: chart\ntitle: \"On\"\nmetrics: [cpu, memp]\nhistory: 1 hour\n"
        );
    }

    /// Small repeatable random numbers.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % limit.max(1) as u64) as usize
        }
    }

    fn random_part(dice: &mut Dice, depth: usize) -> Value {
        let titles = [
            "A", "yes", "a: b", "# no", "it's", "\"q\"", "1", "-x", "é°", " x ",
        ];
        let kind = if depth > 3 { 0 } else { dice.below(5) };
        let mut part = match kind {
            0 | 1 => json!({ "type": "stat", "metric": "cpu", "title": titles[dice.below(10)] }),
            2 => json!({ "type": "chart", "metrics": ["rx", "tx"], "history": "1 hour" }),
            3 => {
                let count = 1 + dice.below(3);
                let parts: Vec<_> = (0..count).map(|_| random_part(dice, 9)).collect();
                json!({ "tabs": parts })
            }
            _ => {
                let count = 1 + dice.below(4);
                let parts: Vec<_> = (0..count).map(|_| random_part(dice, depth + 1)).collect();
                json!({ ["rows", "columns"][depth % 2]: parts })
            }
        };
        if depth > 0 && depth < 9 && dice.below(2) == 0 {
            part["size"] = (1 + dice.below(99)).into();
        }
        part
    }

    /// Writes a comment above every part, and one behind its first line.
    fn with_comments(text: &str) -> String {
        let mut lines = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("- ") {
                lines.push(format!("{}# above {i}", " ".repeat(indent_of(line))));
                lines.push(format!("{line} # beside {i}"));
            } else {
                lines.push(line.to_string());
            }
        }
        lines.join("\n") + "\n"
    }

    fn all_tiles(value: &Value, list: &mut Vec<Value>) {
        for name in ["rows", "columns", "tabs"] {
            for part in value[name].as_array().into_iter().flatten() {
                if part.get("type").is_some() {
                    list.push(part.clone());
                }
                all_tiles(part, list);
            }
        }
    }

    #[test]
    fn random_changes_keep_every_comment_of_the_tiles_that_stay() {
        let mut dice = Dice(88172645463325252);
        for _ in 0..200 {
            let old = json!({ "rows": [random_part(&mut dice, 1), random_part(&mut dice, 1)] });
            let text = with_comments(&fresh("A", &old).unwrap());
            let mut tiles = Vec::new();
            all_tiles(&layout(&text), &mut tiles);
            // Throw some away, change some, shuffle the rest, and put them in new lists.
            let mut kept = Vec::new();
            while !tiles.is_empty() {
                let mut tile = tiles.remove(dice.below(tiles.len()));
                match dice.below(6) {
                    0 => continue,
                    1 => tile["title"] = "new: title".into(),
                    2 => {
                        tile.as_object_mut().unwrap().remove("size");
                    }
                    _ => {}
                }
                kept.push(tile);
            }
            let half = kept.split_off(kept.len() / 2);
            let mut rows = vec![random_part(&mut dice, 2)];
            rows.extend(
                [kept.clone(), half.clone()]
                    .into_iter()
                    .filter_map(|list| (!list.is_empty()).then(|| json!({ "columns": list }))),
            );
            let result = rewrite(&text, "A", &json!({ "rows": rows })).unwrap();
            let lines: Vec<_> = text.lines().collect();
            // Finds a tile's comments through its line in the old file.
            let dashboard = check(&read(&text).unwrap()).unwrap();
            let root = dashboard.layout.unwrap();
            let old = Old::new(&text, Some(&root));
            for tile in kept.iter().chain(&half) {
                let from = tile["from"].as_u64().unwrap() as usize;
                let first = old.cuts[&from].first;
                let beside = lines[first].split_once('#').unwrap().1;
                let own = result
                    .lines()
                    .find(|l| l.ends_with(lines[first - 1].trim()));
                assert!(own.is_some(), "{}\n{text}\n{result}", lines[first - 1]);
                // The comment beside the first line can only go with the line itself.
                if tile.get("size").is_some() || !lines[first].contains("size:") {
                    assert!(result.contains(beside), "{beside}\n{text}\n{result}");
                }
            }
        }
    }

    #[test]
    fn a_comment_above_a_list_that_goes_stays_with_what_was_in_it() {
        let text = "\
name: A
layout:
  rows:
    - type: system
    # These two belong together
    - columns:
        # The log
        - type: audit
        - type: filesystems
";
        let mut layout = layout(text);
        // The columns go, and the log takes their place.
        let log = layout["rows"][1]["columns"][0].take();
        layout["rows"][1] = log;
        let new = rewrite(text, "A", &layout).unwrap();
        let expected = "\
name: A
layout:
  rows:
    - type: system
    # These two belong together
    # The log
    - type: audit
";
        assert_eq!(new, expected);
    }

    #[test]
    fn a_text_that_lost_a_comment_is_noticed() {
        let read = |text: &str| check(&read(text).unwrap()).unwrap();
        let base = "\
# Top
name: A
layout:
  rows:
    # The log
    - type: audit
    - type: chart
      metrics:
        - cpu # First
        - memp # Second
";
        let before = read(base);
        let wanted = |edit: &dyn Fn(&mut Value)| {
            let mut layout = layout(base);
            edit(&mut layout);
            check(&Item::from_json(&json!({ "name": "A", "layout": layout }))).unwrap()
        };
        let lost = |comment: &str, wanted: &Dashboard| {
            let text = base.replace(comment, "");
            assert_ne!(text, base);
            loses_comments(base, &text, &before, wanted)
        };
        let same = wanted(&|_| ());
        assert!(!loses_comments(base, base, &before, &same));
        for comment in ["# Top", "# The log", " # First", " # Second"] {
            assert!(lost(comment, &same), "{comment}");
        }
        // A comment may go together with what it is about, and no other comment may.
        let without_log = wanted(&|layout| {
            layout["rows"].as_array_mut().unwrap().remove(0);
        });
        assert!(!lost("# The log", &without_log));
        assert!(lost("# Top", &without_log));
        assert!(lost(" # First", &without_log));
        let one_metric = wanted(&|layout| layout["rows"][1]["metrics"] = json!(["memp"]));
        assert!(!lost(" # First", &one_metric));
        assert!(lost("# The log", &one_metric));
    }
}
